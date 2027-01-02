//! Fields computed by a function whose backing reaches outside the lake.
//!
//! The fold never calls a backing. It decides, from the log alone, when
//! such a field is *due*: its record was written and the function's
//! inputs changed (a record written for the first time included), or what
//! computes it was declared again. A due field whose call has an output
//! recorded in the lake is filled from it in the same event; otherwise it
//! is cleared, and the append leaves its record [`Owed`]: the record, or
//! for a declaration every record of the type, as one sweep. After the
//! append, [`settle`] reads the calls from the records as they are then,
//! makes them a batch at a time per lake, and records each answer as
//! `output_recorded`, whose fold fills the field
//! (`docs/decisions/022-functions-are-declarations.md`, extended;
//! `docs/log-format.md` §2.5).
//!
//! **The call** is `{ "function", "inputs", "config" }`: every declared
//! input by name with the record's value of that field (`null` where the
//! record holds none), and the declared configuration (`null` when none).
//! Its digest is the SHA-256 of its canonical bytes; with the seam
//! `function:<kind>:<function>` it keys the recorded output.
//!
//! **An embedding** (`FieldDecl::embed`) is computed the same way, by the
//! bound [`EmbedBackend`](lakelands_api::seam::EmbedBackend): its call is
//! `{"texts": [text]}`, the text its `from` fields join to, under the seam
//! `embed:<model>`. With no text, the field is cleared and keeps its
//! metadata without an `error`, and nothing is due. The drain sends the
//! due texts of one model in batches of at most [`EMBED_BATCH`], and
//! records the batch's vectors in one writer job, as base64 of little-endian
//! `f32`s held as that reads back (log format 31). A batch the backend refuses
//! for what it carries is asked again in halves: a text it refuses fails alone.
//!
//! **Failure.** A backing that fails is recorded as `{"error": "<why>"}`,
//! and so is one whose output holds an integer beyond ±(2^53 − 1), which
//! the log does not write. A failure the backend reports as permanent, a
//! refusal of input it can never take (`Refusal::Invalid`), is recorded
//! with a second member, `{"error": "<why>", "refused": true}` (log format
//! 30); a settle forced by a declaration does not ask again for an input
//! so recorded: the input's digest is its content, and changed content has
//! another.
//! That output, or one that is not a value of the field's type, clears the
//! field and puts the reason in its metadata's `error`. A cleared field
//! without `error` and without metadata is one whose output is not
//! recorded yet. A settle forced by a declaration calls again for an input
//! whose recorded output is a failure; the later output holds. One forced
//! by a value type's rename does not: it makes the calls the rename moved.
//!
//! **Left behind.** A field that reads, directly or through what those
//! depend on, a value sealed under a key the host left behind (129) reads
//! as that value does: no value and its metadata marked `left_behind`. The
//! mark is the field's metadata, as a plain field's is, carried by no row
//! or event of its own. Settling sets it, calls nothing (the call would
//! carry `null`) and keeps it until the input holds a value again; the
//! fold names the fields the event leaves behind in [`Outputs::left`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};

use lakelands_api::engine::{After, ProjectionView, Scan};
use lakelands_api::error::{Case, Exchange, Flaw, Part, Remote, Situation, damaged, lock};
use lakelands_api::event::{Digest, Event, EventBody, Procedure};
use lakelands_api::ontology::{EmbedDecl, FieldDecl, StorageKind, TypeDecl};
use lakelands_api::record::{FieldMeta, Origin, Patch, StoredRecord};
use lakelands_api::seam::{Accepted, CallCause, EmbedBackend, FunctionCall};
use lakelands_api::write::{FunctionDecl, ProposalFilter, ProposalState, ProposedWrite};
use lakelands_api::{
    Error, FieldName, LakeId, Position, ProposalId, RecordKey, Result, SourceId, Timestamp,
    TypeName, Value, WriteContext,
};
use lakelands_core::log::{VECTOR_SINCE, vector_read, vector_text};
use serde_json::json;

use crate::backing::EXPR;
use crate::exec::{self, Turn};
use crate::lake::Lake;
use crate::log::Draft;
use crate::ontology::{Entry, Ontology};

/// At most this many calls go into one batch, and at most this many texts
/// to the embedding backend in one request; a sweep reads this many
/// records a page. The drain holds one batch at a time, however many
/// records a backfill makes due, so its memory stays bounded; the backend
/// may split a batch further.
pub(crate) const EMBED_BATCH: usize = 64;

/// What a due call asks of which seam.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// A function backing of this kind, with the call it receives.
    Function {
        /// The backing kind.
        kind: String,
        /// The call, as the backing receives it.
        call: Box<FunctionCall>,
    },
    /// The embedding backend, which must name this model and make vectors
    /// of these dimensions.
    Embed {
        /// The model.
        model: String,
        /// The field's dimensions.
        dimensions: u32,
        /// The text to embed.
        text: String,
    },
}

/// One call a record makes due: a field cleared because no output is
/// recorded for the call its record makes now.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    /// The record's type.
    pub ty: TypeName,
    /// The record's key.
    pub key: RecordKey,
    /// The write that made the record ([`on_record`]).
    pub made: Position,
    /// The field the output fills.
    pub field: FieldName,
    /// What computes it, as the log names its procedure.
    pub procedure: Procedure,
    /// The seam the output is recorded under.
    pub seam: String,
    /// The call's digest; of a function above `low`, on its record
    /// ([`on_record`]).
    pub input: Digest,
    /// The key its output is sealed under, where the call reads a source's
    /// erasable values (058).
    pub sealed: Option<lakelands_api::event::Sealed>,
    /// The call.
    pub call: Call,
    /// Whether a recorded failure for the call is called again: the
    /// settle was forced by a declaration.
    pub retry: bool,
    /// The event that made it due.
    pub cause: Position,
    /// That event's context, which the output and what it causes carry.
    pub context: WriteContext,
}

/// Where the fold looks for recorded outputs, and hands out the calls it
/// makes due. The write path, which sees the record a write will produce
/// before it appends, looks in the same place and hands out nothing.
pub(crate) struct Outputs<'a> {
    /// The projection before the append.
    pub view: &'a dyn ProjectionView,
    /// Outputs recorded earlier in the same fold, not in the view yet.
    pub staged: Option<&'a Recorded>,
    /// The position the reader reads before: a recomputation kept as a
    /// step reads what was recorded before its own event, whenever it is
    /// asked. `None` for every other reader, which reads the last.
    pub before: Option<Position>,
    /// The calls made due, when the caller keeps them.
    pub due: Option<&'a mut Vec<Due>>,
    /// Whether a field that a recorded output changes is handed out too:
    /// the drain reads a record so, and records that output for it.
    pub waiting: bool,
    /// The plans the records are computed by.
    pub plans: &'a crate::record::Plans,
    /// The sources' keys, where the reader has the writer's: a call that
    /// reads a source's erasable values is digested under its key (058).
    pub keys: Option<&'a crate::sealing::Keys>,
    /// The keys apart read from the log so far, and those a plan staged
    /// for its own events: none where each call reads its own.
    pub apart: Option<&'a crate::sealing::Apart>,
    /// The fields the folded event erases, and those it leaves behind,
    /// each marked after settling.
    pub gone: (&'a [FieldName], &'a [FieldName]),
}

/// The outputs one transaction recorded, by seam and input: every
/// recording with its position, in the order of the log.
pub(crate) type Recorded = BTreeMap<(String, Digest), Vec<(Position, Value)>>;

impl Outputs<'_> {
    /// The outputs a plan reads: what `view` holds, and no call made due.
    pub(crate) fn planning<'a>(
        view: &'a dyn ProjectionView,
        plans: &'a crate::record::Plans,
        keys: &'a crate::sealing::Keys,
    ) -> Outputs<'a> {
        Outputs {
            view,
            staged: None,
            before: None,
            due: None,
            waiting: false,
            plans,
            keys: Some(keys),
            apart: None,
            gone: (&[], &[]),
        }
    }

    /// The list [`crate::sealing::USED`] keeps for `source`: the
    /// transaction's last the reader may read, else the view's, read once
    /// a position where the reader has the keys ([`Keys::listed`]).
    ///
    /// [`Keys::listed`]: crate::sealing::Keys::listed
    fn used(&self, source: &lakelands_api::SourceId) -> Result<Option<Arc<crate::sealing::List>>> {
        use crate::sealing::{List, USED, used_by};
        let input = used_by(source);
        if let Some(v) = self.staged(USED, &input) {
            return Ok(Some(Arc::new(List::of(v.clone()))));
        }
        match self.keys {
            Some(keys) => keys.listed(self.view, source),
            None => Ok((self.view.output(USED, &input)?).map(|(_, v)| Arc::new(List::of(v)))),
        }
    }

    /// What the lake recorded for a call, if anything: the transaction's
    /// last recording the reader may read, else the view's.
    fn recorded(&self, seam: &str, input: &Digest) -> Result<Option<Value>> {
        match self.staged(seam, input) {
            Some(v) => Ok(Some(v.clone())),
            None => Ok(self.view.output(seam, input)?.map(|(_, v)| v)),
        }
    }

    /// The transaction's last recording the reader may read.
    fn staged(&self, seam: &str, input: &Digest) -> Option<&Value> {
        let all = self.staged?.get(&(seam.to_owned(), input.clone()))?;
        let read = |(at, _): &&(Position, Value)| self.before.is_none_or(|before| *at < before);
        all.iter().rev().find(read).map(|(_, v)| v)
    }
}

/// True for a function computed outside the store.
pub(crate) fn is_backed(f: &FunctionDecl) -> bool {
    f.backing != EXPR
}

/// Whether a type has a field computed outside the lake: an embedding, or
/// a field computed by a function with a backing. Such a type is settled
/// again at every `declared` of it (022, extended).
pub(crate) fn computed_outside(o: &crate::ontology::Ontology, t: &TypeDecl) -> bool {
    let backed = |n: &str| o.functions.get(n).is_some_and(|f| is_backed(&f.decl));
    (t.fields.iter()).any(|f| f.embed.is_some() || f.function.as_deref().is_some_and(backed))
}

/// Whether declaring `new` over `old` settles a type computed outside the
/// lake again: only a declaration equal to the one in force, which the
/// write plan drops and only the `recompute` door appends, as an operator
/// retries a recorded failure. A declaration that differs settles it again
/// only through what it computes differently, which the fold asks of the
/// two declarations (`computing_changed`):
/// an edit of the description, or of what no field computes, derives no
/// record again.
pub(crate) fn settled_again(o: &crate::ontology::Ontology, old: &TypeDecl, new: &TypeDecl) -> bool {
    old == new && computed_outside(o, new)
}

/// The seam a function's outputs are recorded under.
pub fn seam(f: &FunctionDecl) -> String {
    format!("function:{}:{}", f.backing, f.name)
}

/// The call a record's fields make of a function: `{ "function",
/// "inputs", "config" }`.
pub fn call_of(f: &FunctionDecl, fields: &BTreeMap<FieldName, Value>) -> Value {
    let value = |n| fields.get(n).cloned().unwrap_or(Value::Null);
    let inputs = (f.inputs.iter()).map(|i| (i.name().to_string(), value(i.name())));
    let inputs: serde_json::Map<String, Value> = inputs.collect();
    json!({ "function": f.name, "inputs": inputs, "config": f.config })
}

/// The digest of a call: SHA-256 over its canonical bytes.
pub fn digest(call: &Value) -> Digest {
    Digest(lakelands_core::canonical::sha256_hex(call))
}

/// The digest of a call that waits for a decision, on the record that
/// makes it: SHA-256 over the canonical bytes of `{ "call", "record":
/// [type, key], "made" }`, where `made` is the position of the write that
/// made the record ([`StoredRecord::made`](lakelands_api::record::StoredRecord::made)).
/// Such a call is its record's, so its proposal, its decision and its
/// output reach no other record that makes the same call, a record made
/// again at a retired key included (064).
pub(crate) fn on_record(
    call: &Digest,
    ty: &TypeName,
    (key, made): (&RecordKey, Position),
) -> Digest {
    digest(&json!({ "call": call, "record": [ty, key], "made": made }))
}

/// What a recorded output makes of a field: its value, or why it holds
/// none. `{"error": "<why>"}` is a failure, and `{"error": "<why>",
/// "refused": true}` is a permanent one; so is an output that is not a
/// value of the field's type.
pub(crate) fn read_output(
    ontology: &Ontology,
    decl: &TypeDecl,
    field: &FieldDecl,
    function: &str,
    output: &Value,
) -> std::result::Result<Value, String> {
    if let Some(why) = failure_of(output) {
        return Err(why.to_owned());
    }
    let patch: Patch = [(field.name.clone(), output.clone())].into();
    let checked = crate::writes::check_values(ontology, decl, &patch, std::slice::from_ref(field))
        .map_err(|e| {
            let (function, field, cause) = (function.to_owned(), field.name.clone(), Box::new(e));
            Case::OutputNotValue {
                function,
                field,
                cause,
            }
            .to_string()
        })?;
    match checked.into_iter().next() {
        Some((_, v)) if !v.is_null() => Ok(v),
        _ => Err(Case::NoOutputValue {
            function: function.to_owned(),
        }
        .to_string()),
    }
}

/// The reason of a recorded failure: `{"error": "<why>"}`, or `{"error":
/// "<why>", "refused": true}`. Any other object is a value. A format before
/// 30 holds no second member (`lakelands_core::log::misplaced`), so the one
/// rule reads every format.
fn failure_of(output: &Value) -> Option<&str> {
    let Value::Object(m) = output else {
        return None;
    };
    let Some(Value::String(why)) = m.get("error") else {
        return None;
    };
    match m.len() {
        1 => Some(why),
        2 if m.get("refused") == Some(&Value::Bool(true)) => Some(why),
        _ => None,
    }
}

/// Whether a recorded output is a vector of other than `dimensions`, which
/// is no output of an embedding call of them. A failure is no vector, and a
/// function has no dimensions.
fn other_dimensions(dimensions: Option<u32>, output: &Value) -> bool {
    let vector = output.as_array();
    vector.is_some_and(|v| dimensions.is_some_and(|d| v.len() != d as usize))
}

/// Whether a recorded output is a failure.
fn is_failure(output: &Value) -> bool {
    failure_of(output).is_some()
}

/// Whether a recorded output is a failure for good: `{"error": "<why>",
/// "refused": true}`.
fn is_refused(output: &Value) -> bool {
    is_failure(output) && output.as_object().is_some_and(|m| m.len() == 2)
}

/// Whether a settle asks the backend again for an input whose recorded
/// output is `recorded`: only a settle forced by a declaration, not one
/// that renames, and only for a failure that is not one for good.
fn retries(force: bool, renames: bool, recorded: Option<&Value>) -> bool {
    force && !renames && recorded.is_some_and(|o| is_failure(o) && !is_refused(o))
}

/// The output of a backing that failed with `e`: `{"error": "<why>"}`,
/// and `"refused": true` where the backend refuses what it never takes.
fn failed(e: &lakelands_api::Error) -> Value {
    use lakelands_api::{Error, Refusal};
    match e {
        Error::Refused {
            reason: Refusal::Invalid(_),
            ..
        } => json!({ "error": e.said(), "refused": true }),
        _ => json!({ "error": e.said() }),
    }
}

/// Whether the field `name` of `ty` is a `vector`.
fn vector_field(ontology: &Ontology, ty: &TypeName, name: &FieldName) -> bool {
    let field = ontology.types.get(ty).and_then(|t| t.decl.field(name));
    field.is_some_and(|f| f.ty.kind == StorageKind::Vector)
}

/// The numbers an `output_recorded` of format `v` writes as base64 for
/// the `vector` field it fills (`field`); `None` where it carries its
/// output as it is held.
pub(crate) fn recorded_vector(
    ontology: &Ontology,
    v: u32,
    field: Option<(&TypeName, &FieldName)>,
    output: &Value,
) -> Option<Value> {
    let vector = v >= VECTOR_SINCE && field.is_some_and(|(t, n)| vector_field(ontology, t, n));
    vector.then(|| vector_read(output)).flatten()
}

/// The seam an embedding's vectors are recorded under.
pub fn embed_seam(model: &str) -> String {
    format!("embed:{model}")
}

/// The text an embedding's `from` fields join to: their values in the
/// declared order, one blank line between them, empty ones left out.
/// `None` when no field holds any.
pub(crate) fn embed_text(e: &EmbedDecl, fields: &BTreeMap<FieldName, Value>) -> Option<String> {
    let parts: Vec<&str> = e
        .from
        .iter()
        .filter_map(|f| fields.get(f)?.as_str())
        .filter(|t| !t.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// The call an embedding makes of the backend for one text.
pub fn embed_call(text: &str) -> Value {
    json!({ "texts": [text] })
}

/// What computes a field outside the fold: a backed function, or an
/// embedding declared by the type at a version.
#[derive(Clone, Copy)]
enum Computer<'o> {
    Function(&'o Entry<FunctionDecl>),
    Embed(&'o EmbedDecl, u32),
}

impl Computer<'_> {
    /// Its name as a message and the log's procedure give it: the
    /// function's, or the model's.
    fn name(&self) -> &str {
        match self {
            Computer::Function(f) => &f.decl.name,
            Computer::Embed(e, _) => &e.model,
        }
    }

    /// The version of the declaration that computes it.
    fn version(&self) -> String {
        match self {
            Computer::Function(f) => f.version.to_string(),
            Computer::Embed(_, v) => v.to_string(),
        }
    }

    /// Whether a field's metadata comes from this declaration. A
    /// function's version is its own; an embedding's is the type's, which
    /// moves with every declaration of the type, so an embedding's value
    /// under the same seam and call is the same whatever the version, and
    /// its metadata keeps the version that produced it.
    fn same_version(&self, m: &FieldMeta) -> bool {
        match self {
            Computer::Function(_) => m.procedure_version.as_deref() == Some(&*self.version()),
            Computer::Embed(..) => m.procedure_version.is_some(),
        }
    }

    fn seam(&self) -> String {
        match self {
            Computer::Function(f) => seam(&f.decl),
            Computer::Embed(e, _) => embed_seam(&e.model),
        }
    }

    /// Whether its call waits for a decision: a function above `low`.
    fn decided(&self) -> bool {
        matches!(self, Computer::Function(f) if !f.decl.risk.is_low())
    }

    /// The fields its call names.
    fn inputs(&self) -> Vec<&FieldName> {
        match self {
            Computer::Function(f) => f.decl.inputs.iter().map(|i| i.name()).collect(),
            Computer::Embed(e, _) => e.from.iter().collect(),
        }
    }

    /// The call a record's fields make; `None` for an embedding with no
    /// text, which calls nothing.
    fn call(&self, fields: &BTreeMap<FieldName, Value>) -> Option<Value> {
        match self {
            Computer::Function(f) => Some(call_of(&f.decl, fields)),
            Computer::Embed(e, _) => embed_text(e, fields).map(|t| embed_call(&t)),
        }
    }
}

/// The fields of a type computed outside the fold, each with what
/// computes it.
fn backed_fields<'o>(
    ontology: &'o Ontology,
    decl: &'o TypeDecl,
) -> impl Iterator<Item = (&'o FieldDecl, Computer<'o>)> + 'o {
    let version = ontology.types.get(&decl.name).map_or(0, |t| t.version);
    decl.fields.iter().filter_map(move |f| {
        if let Some(e) = &f.embed {
            return Some((f, Computer::Embed(e, version)));
        }
        let func = ontology.functions.get(f.function.as_deref()?)?;
        is_backed(&func.decl).then_some((f, Computer::Function(func)))
    })
}

/// What a call's digest is (058).
enum Input {
    /// SHA-256 of its canonical bytes: it reads no erasable value.
    Plain(Digest),
    /// HMAC under the key of the one source whose erasable values it
    /// reads, and that key's version, which seals its output.
    Sealed(Digest, lakelands_api::event::Sealed),
    /// It reads erasable values of two sources: no output is recorded.
    Two,
    /// It reads a source's erasable values and the reader holds no keys.
    Keyless,
}

/// Why a field computed from two sources' erasable values holds none.
const TWO_SOURCES: &str = "its inputs hold erasable values of two sources, and an output is sealed under one source's key";

/// The digest of `call`, as `computer` makes it from `fields`: by the sources
/// of the erasable values it reads, through the fields it reads and those they
/// are derived from. One source's are digested under the keys `version` names,
/// a recorded output's own, else under the oldest of those that sealed the
/// values it reads: the last first used at or before each value's position
/// ([`crate::sealing::USED`]). A value written in plaintext, before its field
/// was erasable, counts as sealed by the version in force at its position,
/// which only ever makes an output die sooner, and as none before any; where no
/// value names one, the first is taken. That version is composed with every key
/// of a delivery sealed apart that sealed a value it reads (065). So the digest
/// is a function of the log, whatever the key store holds now, and the output
/// lives as long as the oldest key period and every delivery sealed apart it
/// read. A source that sealed nothing has no key to digest under.
fn input_of(
    (decl, computer): (&TypeDecl, &Computer<'_>),
    (fields, metas): (&BTreeMap<FieldName, Value>, &BTreeMap<FieldName, FieldMeta>),
    (outputs, event): (&Outputs<'_>, &Event),
    version: Option<&lakelands_api::event::Sealed>,
    call: &Value,
) -> Result<Input> {
    let mut todo = computer.inputs();
    let (mut seen, mut sources, mut read) = (BTreeSet::new(), BTreeSet::new(), Vec::new());
    while let Some(n) = todo.pop() {
        let Some(f) = (decl.fields.iter()).find(|f| &f.name == n && seen.insert(n)) else {
            continue;
        };
        if f.erasable && fields.contains_key(n) {
            let m = metas.get(n).filter(|m| m.source.is_some());
            sources.extend(m.and_then(|m| m.source.clone()));
            read.extend(m.map(|m| m.position));
        }
        todo.extend(&f.depends_on);
    }
    let mut sources = sources.into_iter();
    let (source, two) = (sources.next(), sources.next().is_some());
    let Some(source) = source.filter(|_| !two) else {
        return Ok(if two {
            Input::Two
        } else {
            Input::Plain(digest(call))
        });
    };
    let list = outputs.used(&source)?;
    let firsts = list.as_ref().map_or(&[][..], |l| &l.firsts[..]);
    let sealing = (event.sealed.as_ref())
        .filter(|_| matches!(event.body, EventBody::RecordIngested { .. }))
        .filter(|s| s.source.as_ref().or(event.source.as_ref()) == Some(&source))
        .map(|s| &s.key);
    let rank = |k: &&lakelands_api::id::KeyId| firsts.iter().position(|(f, _)| f == *k);
    let oldest = (read.iter())
        .filter_map(|p| crate::sealing::sealed_at(firsts, *p))
        .min_by_key(rank);
    let first = firsts.first().map(|(k, _)| k);
    let named = version.map(|s| &s.key);
    let Some(key) = named.or(oldest).or(first).or(sealing).cloned() else {
        return Ok(Input::Plain(digest(call)));
    };
    let Some(keys) = outputs.keys else {
        return Ok(Input::Keyless);
    };
    // With every key of a delivery sealed apart that sealed a value it
    // reads, so the output dies with any of them (065).
    let apart = match version {
        Some(s) => s.apart.clone(),
        None => apart_of((outputs, event, keys), (&source, list.as_deref()), &read)?,
    };
    let mut sealed = lakelands_api::event::Sealed {
        key,
        source: None,
        fields: Vec::new(),
        apart,
        boxed: None,
    };
    let k = keys.sealed(&source, &sealed)?;
    sealed.source = Some(source);
    Ok(Input::Sealed(crate::sealing::digest(&k, call), sealed))
}

/// The keys of deliveries sealed apart that sealed `source`'s values
/// written at `read`, in id order: `event`'s own where it wrote one, else
/// as the event at the value's position names them in the log
/// ([`crate::sealing::Keys::apart_named`]), read only at a value whose version
/// `list` marks as sealing one, so a source that never sealed apart costs
/// no read.
fn apart_of(
    (outputs, event, keys): (&Outputs<'_>, &Event, &crate::sealing::Keys),
    (source, list): (&lakelands_api::SourceId, Option<&crate::sealing::List>),
    read: &[Position],
) -> Result<Vec<lakelands_api::id::KeyId>> {
    let mut apart = BTreeSet::new();
    let own = crate::sealing::Apart::default();
    let known = outputs.apart.unwrap_or(&own);
    let (firsts, marked) = list.map_or((&[][..], &[][..]), |l| (&l.firsts[..], &l.apart[..]));
    let marks =
        |p: Position| crate::sealing::sealed_at(firsts, p).is_some_and(|k| marked.contains(k));
    for p in read {
        let own = (event.sealed.as_ref())
            .filter(|_| *p == event.position && event.source.as_ref() == Some(source))
            .filter(|_| matches!(event.body, EventBody::RecordIngested { .. }));
        match own {
            Some(s) => apart.extend(s.apart.iter().cloned()),
            None if marks(*p) => apart.extend(keys.apart_named(known, source, *p)?),
            None => {}
        }
    }
    Ok(apart.into_iter().collect())
}

/// Whether `computer` reads, directly or through what those depend on, a
/// field with no value that is erased or left behind, as its metadata or
/// the event says: `Some(true)` for erased, which stands over left behind.
fn reads_gone(
    (decl, computer): (&TypeDecl, &Computer<'_>),
    (fields, metas): (&BTreeMap<FieldName, Value>, &BTreeMap<FieldName, FieldMeta>),
    (erased, left): (&[FieldName], &[FieldName]),
) -> Option<bool> {
    let (mut todo, mut seen) = (computer.inputs(), BTreeSet::new());
    let mut gone = None;
    while let Some(n) = todo.pop() {
        let Some(f) = (decl.fields.iter()).find(|f| &f.name == n && seen.insert(n)) else {
            continue;
        };
        let m = metas.get(n);
        let is_erased = erased.contains(n) || m.is_some_and(|m| m.erased);
        let is_left = left.contains(n) || m.is_some_and(|m| m.left_behind);
        if (is_erased || is_left) && fields.get(n).is_none_or(Value::is_null) {
            gone = gone.max(Some(is_erased));
        }
        todo.extend(&f.depends_on);
    }
    gone
}

/// The metadata of a value an output filled, or of a field it cleared.
fn meta(event: &Event, computer: &Computer, error: Option<String>, refused: bool) -> FieldMeta {
    FieldMeta {
        upstream: None,
        procedure: Some(computer.name().to_owned()),
        procedure_version: Some(computer.version()),
        error,
        refused,
        ..crate::record::meta_of(event, Origin::Derived)
    }
}

/// Put an output into a record's field: its value, or no value and the
/// reason. Answers whether anything changed.
#[allow(clippy::too_many_arguments)]
fn put(
    ontology: &Ontology,
    decl: &TypeDecl,
    field: &FieldDecl,
    computer: Computer<'_>,
    output: &Value,
    event: &Event,
    fields: &mut BTreeMap<FieldName, Value>,
    metas: &mut BTreeMap<FieldName, FieldMeta>,
) -> bool {
    let answer = read_output(ontology, decl, field, computer.name(), output);
    let old = metas.get(&field.name);
    // The field holds the value and no error, or no value and this error.
    let (value, error) = (answer.as_ref().ok(), answer.as_ref().err());
    let refused = error.is_some() && is_refused(output);
    let same = fields.get(&field.name) == value
        && old.is_some_and(|m| {
            m.error.as_ref() == error && m.refused == refused && computer.same_version(m)
        });
    if same {
        return false;
    }
    let error = match answer {
        Ok(v) => {
            fields.insert(field.name.clone(), v);
            None
        }
        Err(why) => {
            fields.remove(&field.name);
            Some(why)
        }
    };
    metas.insert(field.name.clone(), meta(event, &computer, error, refused));
    true
}

/// The fields a computed field reads: a derived expression's reads, the
/// inputs of its function, or the fields an embedding is made from. `None`
/// for a field the fold does not compute, and for an expression whose
/// reads cannot be told. A derived expression is read as its declaration
/// is checked, where `previous` and `changed` read the field they name.
pub(crate) fn computed_reads(o: &Ontology, f: &FieldDecl) -> Option<BTreeSet<FieldName>> {
    if let Some(e) = &f.embed {
        return Some(e.from.iter().cloned().collect());
    }
    if let Some(func) = f.function.as_deref().and_then(|n| o.functions.get(n)) {
        return Some(func.decl.inputs.iter().map(|i| i.name().clone()).collect());
    }
    let e = f.derived.as_ref()?;
    let e = crate::declare::condition(e, crate::declare::computed_at(f), &[]).ok()?;
    Some(lakelands_core::derive::reads(&e))
}

/// A type's computed fields in the order the fold settles them, each
/// after every computed field it reads, declaration order among the rest;
/// with the computed fields each reads. One graph for derived expressions
/// and function-computed fields alike: a cycle in it is an error naming
/// its fields, and the declaration that would close it is refused.
pub(crate) fn computed_order(
    o: &Ontology,
    t: &TypeDecl,
) -> std::result::Result<Vec<(FieldName, BTreeSet<FieldName>)>, Case> {
    let computed = |f: &FieldDecl| Some((f.name.clone(), computed_reads(o, f)?));
    let mut waiting: Vec<_> = t.fields.iter().filter_map(computed).collect();
    if let Some((n, _)) = waiting.iter().find(|(n, reads)| reads.contains(n)) {
        return Err(Case::ComputedReadsItself { field: n.clone() });
    }
    let computed: BTreeSet<FieldName> = waiting.iter().map(|(n, _)| n.clone()).collect();
    for (_, reads) in &mut waiting {
        reads.retain(|r| computed.contains(r));
    }
    let mut done: BTreeSet<FieldName> = BTreeSet::new();
    let mut out = Vec::new();
    while !waiting.is_empty() {
        let Some(i) = waiting.iter().position(|(_, reads)| reads.is_subset(&done)) else {
            let fields = waiting.iter().map(|(n, _)| n).collect();
            return Err(Case::ComputedCycle { fields });
        };
        let (n, reads) = waiting.remove(i);
        done.insert(n.clone());
        out.push((n, reads));
    }
    Ok(out)
}

/// One pass of the fold over a record's backed fields, in the order of
/// [`computed_order`]. A backed field is settled when its call changed
/// since `before` (`None`: a record written for the first time), with
/// `force` (what computes it was declared again), or when it holds
/// neither a value nor an error (it was waiting). Settling fills it from a
/// recorded output, or clears it and makes the call due. With `force`, a
/// recorded failure does not fill it: the call is made due again, unless
/// `event` is a value type's rename, which retries nothing.
///
/// A backed field that reads, directly or through derived fields, one that is
/// waiting waits too: it is cleared and not called, since its call would carry
/// an input not computed yet and record an output under that input for good. It
/// is settled by the fill's own pass. Answers the fields it changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn settle_fields(
    ontology: &Ontology,
    lake: &LakeId,
    decl: &TypeDecl,
    (key, made): (&RecordKey, Position),
    before: Option<&BTreeMap<FieldName, Value>>,
    fields: &mut BTreeMap<FieldName, Value>,
    metas: &mut BTreeMap<FieldName, FieldMeta>,
    event: &Event,
    force: bool,
    outputs: &mut Outputs<'_>,
) -> Result<Vec<FieldName>> {
    let backed: BTreeMap<FieldName, (&FieldDecl, Computer<'_>)> = backed_fields(ontology, decl)
        .map(|(f, c)| (f.name.clone(), (f, c)))
        .collect();
    let mut changed = Vec::new();
    if backed.is_empty() {
        return Ok(changed);
    }
    let plan = outputs.plans.get(ontology, decl);
    let order = plan.settled.as_ref().map_err(|why| {
        let (ty, cause) = (decl.name.clone(), Box::new(Error::invalid(why.clone())));
        damaged(Part::Projection, None, Flaw::CannotOrder { ty, cause })
    })?;
    let mut waiting: BTreeSet<FieldName> = BTreeSet::new();
    for (name, reads) in order {
        let name = name.clone();
        let reads_waiting = reads.iter().any(|r| waiting.contains(r));
        let Some((field, computer)) = backed.get(&name).copied() else {
            if reads_waiting {
                waiting.insert(name);
            }
            continue;
        };
        if reads_waiting {
            if fields.remove(&name).is_some() | metas.remove(&name).is_some() {
                changed.push(name.clone());
            }
            waiting.insert(name);
            continue;
        }
        let by = (decl, &computer);
        // One that reads a value erased or left behind takes its mark, uncalled.
        if let Some(erased) = reads_gone(by, (fields, metas), outputs.gone) {
            let mark = (erased, !erased);
            let marked = |m: &FieldMeta| (m.erased, m.left_behind) == mark;
            if fields.contains_key(&name) || !metas.get(&name).is_some_and(marked) {
                fields.remove(&name);
                let mut m = meta(event, &computer, None, false);
                (m.erased, m.left_behind) = mark;
                metas.insert(name.clone(), m);
                changed.push(name.clone());
            }
            continue;
        }
        let call = computer.call(fields);
        let moved = before.is_none_or(|b| computer.call(b) != call);
        let unsettled =
            !fields.contains_key(&name) && metas.get(&name).is_none_or(|m| m.error.is_none());
        if !force && !moved && !unsettled {
            continue;
        }
        let Some(call) = call else {
            // An embedding with no text: no value, and metadata without an
            // error, which says there is nothing to embed.
            let empty = |m: &FieldMeta| m.error.is_none() && computer.same_version(m);
            if fields.contains_key(&name) || !metas.get(&name).is_some_and(empty) {
                fields.remove(&name);
                metas.insert(name.clone(), meta(event, &computer, None, false));
                changed.push(name.clone());
            }
            continue;
        };
        let seam = computer.seam();
        let input = input_of(by, (fields, metas), (outputs, event), None, &call)?;
        let (input, sealed) = match input {
            Input::Plain(input) => (input, None),
            Input::Sealed(input, sealed) => (input, Some(sealed)),
            two @ (Input::Two | Input::Keyless) => {
                fields.remove(&name);
                let error = matches!(two, Input::Two).then(|| TWO_SOURCES.to_owned());
                metas.insert(name.clone(), meta(event, &computer, error, false));
                changed.push(name.clone());
                continue;
            }
        };
        // A call that waits for a decision is its record's (064). An output
        // recorded under the call alone, while the function was `low`, is
        // read for a record whose value stands on it, and for no record
        // that makes the call anew: that would tell of another that made it.
        let (input, plain) = match computer.decided() {
            true => (on_record(&input, &decl.name, (key, made)), Some(input)),
            false => (input, None),
        };
        let mut recorded = outputs.recorded(&seam, &input)?;
        if let (None, Some(plain), false, false) = (&recorded, &plain, moved, unsettled) {
            recorded = outputs.recorded(&seam, plain)?;
        }
        let dimensions = match computer {
            Computer::Embed(..) => field.ty.dimensions,
            Computer::Function(_) => None,
        };
        let recorded = recorded.filter(|o| !other_dimensions(dimensions, o));
        // A value type's rename is forced so that a call it moved is
        // seen, and calls no recorded failure again: that call is as it was.
        // A failure for good is no call's retry: this input, the digest of
        // this content, is one the backend can never take.
        let renames = matches!(event.body, EventBody::ValueTypeMigrated { .. });
        let retry = retries(force, renames, recorded.as_ref());
        if let (Some(output), false) = (recorded, retry) {
            let filled = put(
                ontology, decl, field, computer, &output, event, fields, metas,
            );
            if filled {
                changed.push(name.clone());
            }
            if !(filled && outputs.waiting) {
                continue;
            }
        } else {
            // No output yet (or a failure a declaration retries): the field
            // is cleared, without an error, until one is recorded.
            if fields.remove(&name).is_some() | metas.remove(&name).is_some() {
                changed.push(name.clone());
            }
            waiting.insert(name.clone());
        }
        if let Some(due) = outputs.due.as_deref_mut() {
            let call = match computer {
                Computer::Function(f) => Call::Function {
                    kind: f.decl.backing.clone(),
                    call: Box::new(FunctionCall {
                        lake: lake.clone(),
                        function: f.decl.name.clone(),
                        inputs: call["inputs"].clone(),
                        config: f.decl.config.clone(),
                        cause: None,
                    }),
                },
                Computer::Embed(e, _) => Call::Embed {
                    model: e.model.clone(),
                    dimensions: field.ty.dimensions.unwrap_or(0),
                    text: call["texts"][0].as_str().unwrap_or_default().to_owned(),
                },
            };
            due.push(Due {
                ty: decl.name.clone(),
                key: key.clone(),
                made,
                field: name,
                procedure: Procedure {
                    name: computer.name().to_owned(),
                    version: computer.version(),
                },
                seam,
                input,
                sealed,
                call,
                retry,
                cause: event.position,
                context: event.context.clone(),
            });
        }
    }
    Ok(changed)
}

/// Put a recorded output into the field it names, when the field is
/// still computed by what the seam names and the record's call has the
/// recorded digest now, on the record `key` made at `made` where the call
/// waits for a decision ([`on_record`]). Answers whether the field changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn put_output(
    ontology: &Ontology,
    decl: &TypeDecl,
    (key, made, field): (&RecordKey, Position, &FieldName),
    seam_name: &str,
    input: &Digest,
    output: &Value,
    event: &Event,
    fields: &mut BTreeMap<FieldName, Value>,
    metas: &mut BTreeMap<FieldName, FieldMeta>,
    outputs: &Outputs<'_>,
) -> Result<bool> {
    let Some((f, computer)) = backed_fields(ontology, decl).find(|(f, _)| &f.name == field) else {
        return Ok(false);
    };
    let Some(call) = computer
        .call(fields)
        .filter(|_| computer.seam() == seam_name)
    else {
        return Ok(false);
    };
    // Digested under the keys the output names, as it was recorded.
    let version = event.sealed.as_ref();
    let now = match input_of(
        (decl, &computer),
        (fields, metas),
        (outputs, event),
        version,
        &call,
    )? {
        Input::Plain(d) | Input::Sealed(d, _) => d,
        Input::Two | Input::Keyless => return Ok(false),
    };
    if matches!(computer, Computer::Embed(..)) && other_dimensions(f.ty.dimensions, output) {
        return Ok(false);
    }
    let decided = computer
        .decided()
        .then(|| on_record(&now, &decl.name, (key, made)));
    if &now != input && decided.as_ref() != Some(input) {
        return Ok(false);
    }
    Ok(put(
        ontology, decl, f, computer, output, event, fields, metas,
    ))
}

/// What an append left owed to the backings, until the drain has recorded
/// it: one record, or every record of a type. It holds no call: the drain
/// makes the calls from the record as it is then.
#[derive(Clone, Debug, PartialEq)]
pub struct Owed {
    /// The records' type.
    pub ty: TypeName,
    /// The event behind it, or the one that event names as its cause, as
    /// a recorded output's fill names the write the output answers. A
    /// write waits for the entries of its own causes.
    pub cause: Position,
    /// That event's context, which the outputs and what they cause carry.
    pub context: WriteContext,
    /// The record, or the sweep over the type.
    pub of: Of,
    /// How often a migration moved it: a batch read before leaves it as
    /// the migration did.
    pub moved: u32,
    /// The event that set the calls off, as a backing is told of it.
    pub by: By,
    /// A reviewer's decision this entry carries out: the calls of one
    /// function above `low` it makes, or records as rejected (064).
    pub decided: Option<Decided>,
    /// Of a sweep: the calls of each function above `low` it found owed,
    /// which it proposes as one when it ends: by function, how many and
    /// the first keys.
    pub proposing: BTreeMap<String, (u64, Vec<RecordKey>)>,
}

/// The event that set an entry's calls off, as it names itself.
#[derive(Clone, Debug, PartialEq)]
pub struct By {
    /// Its position.
    pub at: Position,
    /// Its writer.
    pub writer: String,
    /// Its source, where it came from one.
    pub source: Option<SourceId>,
}

/// A reviewer's decision on a proposed call of a function above `low`.
#[derive(Clone, Debug, PartialEq)]
pub struct Decided {
    /// The function.
    pub function: String,
    /// The one call it decides; `None` for every call of a sweep.
    pub only: Option<Digest>,
    /// The decision's position.
    pub position: Position,
    /// Who decided.
    pub reviewer: String,
    /// The reason, where it rejected the calls.
    pub rejected: Option<String>,
}

/// How many keys a sweep's proposal names, the first in key order.
pub(crate) const FIRST_KEYS: usize = 10;

/// What an [`Owed`] entry names.
#[derive(Clone, Debug, PartialEq)]
pub enum Of {
    /// The record at this key.
    Record(RecordKey),
    /// Every record of the type, a page at a time in key order. After a
    /// declaration it is settled as the declaration settles it: a recorded
    /// failure is called again, once in the sweep.
    Sweep {
        /// The last key whose calls are recorded; `None` before the first.
        after: Option<RecordKey>,
        /// The calls whose failure it called again; `None` after a value
        /// type's rename, whose sweep makes the waiting calls and no other.
        retried: Option<BTreeSet<(String, Digest)>>,
        /// Whether it reads only the records an embedding of the bound
        /// backend's model and dimensions is empty on, and makes those
        /// embeddings' waiting calls alone: what fell due while no backend
        /// made it, and those whose recorded output is a failure that is
        /// not a refusal ([`make_waiting`]).
        waiting: bool,
    },
}

impl Owed {
    /// What the event `e` leaves owed of the type `ty`.
    pub(crate) fn new(e: &Event, ty: TypeName, of: Of) -> Owed {
        let (cause, mut context) = (e.cause.unwrap_or(e.position), e.context.clone());
        // The envelope holds whom the write was for; the deferred writes
        // it leaves owed are made for the same principal.
        context.on_behalf_of = e.on_behalf_of.clone();
        let by = By {
            at: e.position,
            writer: e.writer.clone(),
            source: e.source.clone(),
        };
        Owed {
            ty,
            cause,
            context,
            of,
            moved: 0,
            by,
            decided: None,
            proposing: BTreeMap::new(),
        }
    }

    /// What the decision `e` on a proposed call leaves owed: the call, made
    /// or recorded as rejected, set off by the event `by`, the one the
    /// proposal names as its cause. Of a `compute` its record alone, since
    /// a decision holds for its record; of a sweep every record of its type
    /// the sweep owes a call. None for any other proposal (064).
    pub(crate) fn decided(e: &Event, write: &ProposedWrite, by: &Event) -> Option<Owed> {
        let (ty, function, only, of) = match write {
            ProposedWrite::Compute {
                ty,
                key,
                function,
                input,
                ..
            } => (ty, function, Some(input.clone()), Of::Record(key.clone())),
            ProposedWrite::ComputeSweep { ty, function, .. } => {
                let of = Of::Sweep {
                    after: None,
                    retried: Some(BTreeSet::new()),
                    waiting: false,
                };
                (ty, function, None, of)
            }
            _ => return None,
        };
        let rejected = match &e.body {
            EventBody::WriteRejected { reason, .. } => Some(reason.clone()),
            _ => None,
        };
        let mut o = Owed::new(e, ty.clone(), of);
        o.by = By {
            at: by.position,
            writer: by.writer.clone(),
            source: by.source.clone(),
        };
        o.decided = Some(Decided {
            function: function.clone(),
            only,
            position: e.position,
            reviewer: e.writer.clone(),
            rejected,
        });
        Some(o)
    }

    /// Whether this entry carries out a decision on the call `d`.
    fn decides(&self, d: &Due) -> Option<&Decided> {
        let decided = self.decided.as_ref()?;
        let called =
            matches!(&d.call, Call::Function { call, .. } if call.function == decided.function);
        let one = decided.only.as_ref().is_none_or(|i| *i == d.input);
        (called && one).then_some(decided)
    }
}

/// The calls a record makes now, by the field each fills, made or not:
/// what an accept or a rejection compares a proposed call with (064). A
/// retired record makes none.
pub(crate) fn call_now(
    lake: &Lake,
    w: &crate::lake::Writer,
    view: &dyn ProjectionView,
    ty: &TypeName,
    record: Option<&StoredRecord>,
) -> Result<Vec<(FieldName, Digest)>> {
    let (Some(r), Ok(decl)) = (record, w.ontology.ty(ty)) else {
        return Ok(Vec::new());
    };
    if r.retired || r.is_ended() {
        return Ok(Vec::new());
    }
    let draft = Draft::system(Timestamp(0), EventBody::LakeCreated { format: 0 });
    let event = crate::writes::provisional(lake, r.position, &draft);
    let (mut fields, mut metas) = (r.fields.clone(), r.meta.clone());
    // Its computed fields settled from nothing, so a call whose output the
    // record holds already is listed as one that waits.
    for (f, _) in backed_fields(&w.ontology, decl) {
        fields.remove(&f.name);
        metas.remove(&f.name);
    }
    let due = due_now(lake, w, view, decl, (r, fields, metas), &event, true)?;
    Ok(due.into_iter().map(|d| (d.field, d.input)).collect())
}

/// The calls [`settle_fields`] makes due over `r`, its fields and their
/// metadata taken as given, at `event`.
fn due_now(
    lake: &Lake,
    w: &crate::lake::Writer,
    view: &dyn ProjectionView,
    decl: &TypeDecl,
    (r, mut fields, mut metas): (
        &StoredRecord,
        BTreeMap<FieldName, Value>,
        BTreeMap<FieldName, FieldMeta>,
    ),
    event: &Event,
    force: bool,
) -> Result<Vec<Due>> {
    let mut due = Vec::new();
    settle_fields(
        &w.ontology,
        &lake.id,
        decl,
        (&r.key, r.made),
        Some(&r.fields),
        &mut fields,
        &mut metas,
        event,
        force,
        &mut Outputs {
            due: Some(&mut due),
            waiting: true,
            ..Outputs::planning(view, &w.plans, &lake.keys)
        },
    )?;
    Ok(due)
}

/// The seam and digest an output is recorded under.
type Key = (String, Digest);

fn key(d: &Due) -> Key {
    (d.seam.clone(), d.input.clone())
}

/// The embedding backend bound here, when it makes the call's model and
/// dimensions.
fn embedder(lake: &Lake, call: &Call) -> Option<Arc<dyn EmbedBackend>> {
    let e = lake.embed()?;
    (model(call) == Some((e.model(), e.dimensions()))).then_some(e)
}

/// Whether a backing bound here makes the call.
fn bound(lake: &Lake, call: &Call) -> bool {
    match call {
        Call::Function { kind, .. } => lake.seams.backings.iter().any(|b| b.kind() == kind),
        Call::Embed { .. } => embedder(lake, call).is_some(),
    }
}

/// The records the next page of an entry holds, by key, each with the
/// calls it owes and the output the lake holds for each; and whether the
/// page ends the entry. Read under the writer taken for a write. A record
/// owes what [`settle_fields`] makes due over it as it stands, forced in a
/// sweep, and a waiting field whose output is recorded; a waiting sweep
/// reads only the records an embedding of the bound backend is empty on,
/// and owes those embeddings alone. An entry whose type is gone ends.
#[allow(clippy::type_complexity)]
pub fn page(
    lake: &Turn<'_>,
    o: &Owed,
) -> Result<(Vec<(RecordKey, Vec<(Due, Option<Value>)>)>, bool)> {
    let w = lake.for_write()?;
    let view = lake.engine.view(None)?;
    let Ok(decl) = w.ontology.ty(&o.ty) else {
        return Ok((Vec::new(), true));
    };
    let made = match o.of {
        Of::Sweep { waiting: true, .. } => made_here(lake, decl),
        _ => Vec::new(),
    };
    let (rows, end) = match &o.of {
        Of::Record(key) => (view.get(&o.ty, key)?.into_iter().collect(), true),
        Of::Sweep { waiting: true, .. } if made.is_empty() => (Vec::new(), true),
        Of::Sweep { after, waiting, .. } if *waiting => {
            let keys = view.unvectored(&o.ty, &made, after.as_ref(), EMBED_BATCH as u32)?;
            let end = keys.len() < EMBED_BATCH;
            (view.get_many(&o.ty, &keys)?, end)
        }
        Of::Sweep { after, .. } => {
            let after = after.clone().map(|key| After {
                values: vec![],
                key,
            });
            let scan = Scan {
                limit: EMBED_BATCH as u32,
                after,
                ..crate::lake::every(false)
            };
            let rows = view.scan(&o.ty, &scan)?;
            let end = rows.len() < EMBED_BATCH;
            (rows, end)
        }
    };
    let draft = Draft {
        context: o.context.clone(),
        ..Draft::system(Timestamp(0), EventBody::LakeCreated { format: 0 })
    };
    let event = crate::writes::provisional(lake, o.cause, &draft);
    let sweep = matches!(&o.of, Of::Sweep { retried, .. } if retried.is_some());
    let mut out = Vec::new();
    for r in rows {
        let mut due = Vec::new();
        if !r.retired && !r.is_ended() {
            let own = (&r, r.fields.clone(), r.meta.clone());
            due = due_now(lake, &w, view.as_ref(), decl, own, &event, sweep)?;
            if !made.is_empty() {
                due.retain(|d| made.contains(&d.field));
            }
        }
        let mut owes = Vec::new();
        for mut d in due {
            let dimensions = model(&d.call).map(|(_, dimensions)| dimensions);
            let recorded = view.output(&d.seam, &d.input)?.map(|(_, v)| v);
            let recorded = recorded.filter(|o| !other_dimensions(dimensions, o));
            let accepted = o.decides(&d).filter(|x| x.rejected.is_none());
            let accepted = accepted.map(|x| Accepted {
                position: x.position,
                reviewer: x.reviewer.clone(),
            });
            if let Call::Function { call, .. } = &mut d.call {
                call.cause = Some(CallCause {
                    position: o.by.at,
                    writer: o.by.writer.clone(),
                    ty: d.ty.clone(),
                    key: d.key.clone(),
                    source: o.by.source.clone(),
                    context: o.context.clone(),
                    accepted,
                });
            }
            owes.push((d, recorded));
        }
        out.push((r.key, owes));
    }
    Ok((out, end))
}

/// What a batch took of one entry: where it stood in the list and as it
/// was read, and as the batch leaves it once recorded.
struct Took {
    at: usize,
    read: Owed,
    left: Owed,
    done: bool,
    /// The calls of a function above `low` it proposes, one record's.
    propose: Vec<Due>,
}

/// One batch: calls of one model and dimensions, at most [`EMBED_BATCH`],
/// or one function call; each with the entry it came from and the output
/// the lake held for it when read.
#[derive(Default)]
struct Batch {
    took: Vec<Took>,
    calls: Vec<(usize, Due, Option<Value>)>,
}

/// The model and dimensions of an embedding's call; `None` for a function's.
fn model(c: &Call) -> Option<(&str, u32)> {
    match c {
        Call::Embed {
            model, dimensions, ..
        } => Some((model, *dimensions)),
        Call::Function { .. } => None,
    }
}

impl Batch {
    /// Whether a call joins the batch.
    fn fits(&self, d: &Due) -> bool {
        let room = self.calls.len() < EMBED_BATCH;
        (self.calls.first()).is_none_or(|(_, f, _)| {
            // A call under the batch's one call's own key (the same seam
            // and input, another field it fills) is that call: its answer
            // fills both, so it joins where another call would not.
            let same = self.calls.iter().all(|(_, c, _)| key(c) == key(d));
            room && (same || model(&f.call).is_some() && model(&f.call) == model(&d.call))
        })
    }

    /// The records' entries it took no call from and leaves owed.
    fn uncalled(&self) -> impl Iterator<Item = Aside> + '_ {
        let called: BTreeSet<usize> = self.calls.iter().map(|(t, _, _)| *t).collect();
        (self.took.iter().enumerate())
            .filter(move |(t, took)| !took.done && !called.contains(t))
            .filter_map(|(_, took)| aside_of(&took.read))
    }

    /// Whether no call joins it any more.
    fn full(&self) -> bool {
        (self.calls.first())
            .is_some_and(|(_, d, _)| model(&d.call).is_none() || self.calls.len() >= EMBED_BATCH)
    }
}

/// The embedding fields of `decl` the backend bound now makes.
fn made_here(lake: &Lake, decl: &TypeDecl) -> Vec<FieldName> {
    let Some(e) = lake.embed() else {
        return Vec::new();
    };
    let makes = |f: &&FieldDecl| {
        f.embed.as_ref().is_some_and(|m| m.model == e.model())
            && f.ty.dimensions == Some(e.dimensions())
    };
    let made = decl.fields.iter().filter(makes);
    made.map(|f| f.name.clone()).collect()
}

/// Make what fell due to the embedding backend bound now while none made it: on
/// a writer, each type with an embedding of its model and dimensions that a
/// live record holds none of is owed a sweep of those records, unless one is
/// owed already (one that waits reads from the first record again, for the
/// backend bound now), and [`apart`] makes the waiting calls. An embedding
/// whose recorded output for its input is a failure that is not a refusal is
/// asked again by that sweep; one refused for good never is, and another backed
/// function that failed is made again by `recompute` alone. A retry that fails
/// again records nothing. The next failure, a retry's too, starts the timer over
/// ([`arm`]): the sweep finds what failed, so nothing more is read here.
pub(crate) fn make_waiting(lake: &Arc<Lake>, turn: &Turn<'_>) {
    if let Ok(own) = owe_waiting(turn) {
        apart(lake, own);
    }
    lock(&turn.retrying).2 = true;
}

/// A call failed for an outage: where no timer runs, or an open or bind came
/// since it started, one starts in its place and asks again: first
/// `limits.embed_retry_first_ms` after this failure, then after twice the wait
/// before, at most `limits.embed_retry_max_ms`, until nothing failed is left.
fn arm(lake: &Lake, weak: Weak<Lake>) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let mut retrying = lock(&lake.retrying);
    if let (_, true, false) = *retrying {
        return;
    }
    *retrying = (retrying.0 + 1, true, false);
    let timer = retrying.0;
    let ms = |n: u32| std::time::Duration::from_millis(n.into());
    let mut wait = ms(lake.limits.embed_retry_first_ms);
    let longest = ms(lake.limits.embed_retry_max_ms);
    runtime.spawn(async move {
        loop {
            tokio::time::sleep(wait.min(longest)).await;
            let Some(lake) = weak.upgrade() else {
                return;
            };
            let owe = exec::write(&lake, move |t: &Turn<'_>| match goes_on(t, timer) {
                true => Ok(Some(owe_waiting(t).unwrap_or_default())),
                false => Ok(None),
            });
            let owed = owe.await;
            drop(lake);
            match owed {
                Ok(Some(own)) => drain(&weak, own).await,
                Ok(None) => return,
                // A turn that answered an error says nothing: ask next round.
                Err(_) => {}
            }
            let Some(lake) = weak.upgrade() else {
                return;
            };
            let on = exec::write(&lake, move |t: &Turn<'_>| Ok(goes_on(t, timer)));
            if !on.await.unwrap_or(true) {
                return;
            }
            wait = wait.saturating_mul(2).min(longest);
        }
    });
}

/// Whether `timer` is the one running and has something to ask for; one that
/// has nothing is over, and the next failure starts another.
fn goes_on(lake: &Turn<'_>, timer: u64) -> bool {
    let failed = any_failed(lake).unwrap_or(true);
    let mut retrying = lock(&lake.retrying);
    if retrying.0 != timer {
        return false;
    }
    retrying.1 = failed;
    failed
}

/// Whether an embedding the backend bound now makes failed for an outage,
/// asked with or without the lease: a lost one leaves the failure standing.
fn any_failed(lake: &Turn<'_>) -> Result<bool> {
    if lake.embed().is_none() {
        return Ok(false);
    }
    let view = lake.engine.view(None)?;
    for entry in lake.writer().ontology.types.values() {
        let made = made_here(lake, &entry.decl);
        let failed = |m: Option<&FieldMeta>| m.is_some_and(|m| m.error.is_some() && !m.refused);
        if !made.is_empty() && any_unmade(&*view, &entry.decl, &made, failed)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a live record of `decl` has a text for a field of `made` it holds no
/// vector in, and `also` holds of that field's meta.
fn any_unmade(
    view: &dyn ProjectionView,
    decl: &TypeDecl,
    made: &[FieldName],
    also: impl Fn(Option<&FieldMeta>) -> bool,
) -> Result<bool> {
    let unmade = |r: &StoredRecord| {
        (decl.fields.iter().filter(|f| made.contains(&f.name))).any(|f| {
            r.fields.get(&f.name).is_none_or(Value::is_null)
                && also(r.meta.get(&f.name))
                && (f.embed.as_ref()).is_some_and(|e| embed_text(e, &r.fields).is_some())
        })
    };
    let mut after: Option<RecordKey> = None;
    loop {
        let keys = view.unvectored(&decl.name, made, after.as_ref(), EMBED_BATCH as u32)?;
        let got = view.get_many(&decl.name, &keys)?;
        if (got.iter()).any(|r| !r.retired && !r.is_ended() && unmade(r)) {
            return Ok(true);
        }
        match keys.last() {
            Some(last) if keys.len() == EMBED_BATCH => after = Some(last.clone()),
            _ => return Ok(false),
        }
    }
}

/// Make what `own` owes as [`settle`] does, but in a task of its own that
/// no caller waits for, a batch at a time, while the lake is open: a
/// write made with `defer_computed_fields`, and [`make_waiting`]. Outside
/// a runtime, or once a batch fails, what is left stays owed, made as
/// orphans by the writes after. A handle the host drops gives its lease
/// up once the batch in flight is recorded.
pub(crate) fn apart(lake: &Arc<Lake>, own: BTreeSet<Position>) {
    if own.is_empty() {
        return;
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    let weak = Arc::downgrade(lake);
    runtime.spawn(async move { drain(&weak, own).await });
}

/// Make what `own` owes, a batch at a time, while the lake is open.
async fn drain(weak: &Weak<Lake>, own: BTreeSet<Position>) {
    if own.is_empty() {
        return;
    }
    while let Some(lake) = weak.upgrade() {
        let _waits = Waits::new(&lake, &own);
        let _lane = lake.calls.lock().await;
        let Ok(Some(batch)) = take(&lake, Whose::Mine(own.clone())).await else {
            return;
        };
        if make(&lake, batch, own.clone()).await.is_err() {
            return;
        }
    }
}

/// The sweeps [`make_waiting`] owes, each caused by its type's
/// declaration in force, and those causes.
fn owe_waiting(lake: &Turn<'_>) -> Result<BTreeSet<Position>> {
    let mut own = BTreeSet::new();
    if !lake.is_writer() || lake.embed().is_none() {
        return Ok(own);
    }
    let view = lake.engine.view(None)?;
    let mut w = lake.writer();
    let mut owed = Vec::new();
    let w = &mut *w;
    for (ty, entry) in &w.ontology.types {
        let made = made_here(lake, &entry.decl);
        let mut swept = false;
        for o in w.owed.iter_mut().filter(|o| o.ty == *ty) {
            if let Of::Sweep {
                after,
                retried,
                waiting,
            } = &mut o.of
            {
                swept = true;
                if *waiting {
                    (*after, *retried) = (None, Some(BTreeSet::new()));
                    own.insert(o.cause);
                }
            }
        }
        if made.is_empty() || swept || !any_unmade(&*view, &entry.decl, &made, |_| true)? {
            continue;
        }
        let by = By {
            at: entry.since,
            writer: "system:lakelands".to_owned(),
            source: None,
        };
        owed.push(Owed {
            ty: ty.clone(),
            cause: entry.since,
            context: WriteContext::default(),
            of: Of::Sweep {
                after: None,
                retried: Some(BTreeSet::new()),
                waiting: true,
            },
            moved: 0,
            by,
            decided: None,
            proposing: BTreeMap::new(),
        });
        own.insert(entry.since);
    }
    w.owed.extend(owed);
    Ok(own)
}

/// Call the backings for what the write behind `own` owes, and record each
/// answer, a batch at a time, until no entry of its causes is left; then
/// make one batch of orphans, the entries no write waits for any more (as
/// a failed drain or a write whose caller went away leaves them), so they
/// advance by a batch with each write that owes something. The lane is
/// held for one batch: a write waits for the batch in flight, its own and
/// one more, not for the backlog another write waits for. A batch takes
/// those entries first, then the others in the order they were handed
/// out. An entry leaves the list once its batch is recorded, so a drain
/// that fails or is dropped loses nothing, and an answer is held until it
/// is recorded, so no input is sent to a backing twice by one handle. The
/// calls a fill makes due are owed to the same write; they end, since
/// computed fields read one another without a cycle (refused at declare).
///
/// `own` is what [`crate::lake::owing`] answered for the write. Answers
/// the lake's head read once nothing of it is left, whoever recorded the
/// computed fields; `None` when it owed nothing.
pub(crate) async fn settle(lake: &Arc<Lake>, own: &BTreeSet<Position>) -> Result<Option<Position>> {
    wait(lake, own, false).await
}

/// [`settle`], or with `functions` the same wait for function calls alone:
/// an embedding of a record's entry is left out of the batches and stays
/// owed, and an entry a batch found no call in is set aside, so the wait
/// ends once no entry of the write holds a function call a bound backing
/// makes. It reads the write's own entries and no orphan's.
async fn wait(
    lake: &Arc<Lake>,
    own: &BTreeSet<Position>,
    functions: bool,
) -> Result<Option<Position>> {
    if own.is_empty() {
        return Ok(None);
    }
    let _waits = Waits::new(lake, own);
    let mut aside = Arc::new(BTreeSet::new());
    loop {
        let _lane = lake.calls.lock().await;
        let whose = match functions {
            true => Whose::Functions(own.clone(), aside.clone()),
            false => Whose::Mine(own.clone()),
        };
        if let Some(batch) = take(lake, whose).await? {
            if functions {
                Arc::make_mut(&mut aside).extend(batch.uncalled());
            }
            let refused = make(lake, batch, BTreeSet::new()).await?;
            if let Some((_, e)) = refused.into_iter().find(|(c, _)| own.contains(c)) {
                return Err(e);
            }
            continue;
        }
        // The write's own calls are recorded, and visible from this head.
        // The orphans' batch is the drain's: its failure is not the write's.
        let head = lake.head();
        if !functions && let Ok(Some(batch)) = take(lake, Whose::Orphans).await {
            let _ = make(lake, batch, BTreeSet::new()).await;
        }
        return Ok(Some(head));
    }
}

/// What a write that hands no verb out waits for before it answers, of what
/// it owes.
#[derive(Clone, Copy)]
pub(crate) enum Awaited {
    /// Every call.
    All,
    /// The function calls (`defer_embeddings`).
    Functions,
    /// None (`defer_computed_fields`, which holds where both are set).
    Nothing,
}

impl Awaited {
    /// What a write made with these two options waits for.
    pub(crate) fn of(defer_computed_fields: bool, defer_embeddings: bool) -> Awaited {
        match (defer_computed_fields, defer_embeddings) {
            (true, _) => Awaited::Nothing,
            (false, true) => Awaited::Functions,
            (false, false) => Awaited::All,
        }
    }
}

/// [`settle_after`] for the part of `own` the write waits for; a task of the
/// lake's own makes the rest ([`apart`]), also where the wait failed.
pub(crate) async fn awaited(
    lake: &Arc<Lake>,
    own: BTreeSet<Position>,
    what: Awaited,
) -> Result<Option<Position>> {
    match what {
        Awaited::All => settle_after(lake, &own).await,
        Awaited::Functions => {
            let waited = answered_as_itself(wait(lake, &own, true).await);
            apart(lake, own);
            waited
        }
        Awaited::Nothing => {
            apart(lake, own);
            Ok(None)
        }
    }
}

/// An entry a wait for function calls sets aside: its cause, the event that
/// left it owed, and its record.
type Aside = (Position, Position, TypeName, RecordKey);

fn aside_of(o: &Owed) -> Option<Aside> {
    match &o.of {
        Of::Record(key) => Some((o.cause, o.by.at, o.ty.clone(), key.clone())),
        Of::Sweep { .. } => None,
    }
}

/// Whose entries a batch takes first.
#[derive(Clone)]
enum Whose {
    /// A write's: the entries of its causes.
    Mine(BTreeSet<Position>),
    /// A write's that waits for its function calls alone: the entries of its
    /// causes but those set aside, and no other.
    Functions(BTreeSet<Position>, Arc<BTreeSet<Aside>>),
    /// The orphans: the entries no write waits for any more.
    Orphans,
}

impl Whose {
    /// Whether the entry of `cause` is this write's own.
    fn owns(&self, cause: &Position) -> bool {
        matches!(self, Whose::Mine(own) | Whose::Functions(own, _) if own.contains(cause))
    }
}

/// A write waiting in [`settle`] for its causes, until it ends or is
/// dropped: while it waits, their entries are no orphans.
struct Waits<'a>(&'a Lake, &'a BTreeSet<Position>);

impl<'a> Waits<'a> {
    fn new(lake: &'a Lake, own: &'a BTreeSet<Position>) -> Waits<'a> {
        let mut waiting = lock(&lake.waiting);
        for p in own {
            *waiting.entry(*p).or_default() += 1;
        }
        Waits(lake, own)
    }
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        let mut waiting = lock(&self.0.waiting);
        for p in self.1 {
            waiting.entry(*p).and_modify(|n| *n -= 1);
        }
        waiting.retain(|_, n| *n > 0);
    }
}

/// [`settle`] after a write that is folded: a drain that fails is not that
/// write's failure. The write is answered as itself, its computed fields
/// waiting. The failure is not lost: where a recording's fold failed the
/// writer is behind, and the next write catches up first or is answered
/// `unavailable`; what was not recorded stays owed, its answer held.
///
/// A key refusal is the one failure answered: an output sealed under a source's
/// key asks the key store again before it is recorded, and a key it no longer
/// gives, or gives as other bytes, records nothing, and no other answer says
/// why the write's computed fields stop arriving. So the write whose own entry
/// it stopped is answered `key_missing` or `key_other`, as an ingest under that
/// key is; [`make`] stops that entry alone, so a refusal of another write's
/// entry that shares the batch is not this write's. Its own events stand; the
/// entry stays owed as it was, its answer held until the key is given back.
pub(crate) async fn settle_after(
    lake: &Arc<Lake>,
    own: &BTreeSet<Position>,
) -> Result<Option<Position>> {
    answered_as_itself(settle(lake, own).await)
}

/// A wait's outcome as the write is answered: a key refusal alone is its
/// failure ([`settle_after`]).
fn answered_as_itself(waited: Result<Option<Position>>) -> Result<Option<Position>> {
    match waited {
        Err(e) if refused_key(&e) => Err(e),
        last => Ok(last.unwrap_or(None)),
    }
}

/// Whether `e` is the key store's refusal of a source's key: one it no
/// longer gives, or gives as other bytes.
fn refused_key(e: &Error) -> bool {
    let key =
        |s: &Situation| matches!(s, Situation::KeyMissing { .. } | Situation::KeyOther { .. });
    e.situation().is_some_and(key)
}

/// Read the next batch: the entries `ours` holds first, then the others,
/// a page each, until it is full. A record whose calls do not all join
/// stops its entry there. A call no backing bound here makes is left out,
/// unless its output is recorded and not a failure to call again: its
/// field waits. `None` where `whose` has no entry. The pages are read in
/// one job, as many as a batch holds, so the queue is entered once. A page of
/// another write's entry the key store refuses leaves that entry out, owed
/// as it was: the refusal is that write's, never this one's.
async fn take(lake: &Arc<Lake>, whose: Whose) -> Result<Option<Batch>> {
    let mine = whose.clone();
    // One job lists the entries and reads their pages, up to what a batch
    // holds: a function call is a batch of its own, and a batch of
    // embeddings ends at `EMBED_BATCH` calls.
    let job = move |l: &Turn<'_>| {
        let Some((entries, risky)) = listed(l, &whose) else {
            return Ok(None);
        };
        let (mut pages, mut calls) = (Vec::new(), 0);
        for (at, read) in entries {
            let rows = page(l, &read);
            if let Ok((rows, _)) = &rows {
                let due = rows.iter().flat_map(|(_, c)| c.iter());
                let (n, call) = due.fold((0, false), |(n, f), (d, _)| {
                    (n + 1, f || matches!(d.call, Call::Function { .. }))
                });
                // A wait for functions leaves a record's embeddings out:
                // its page counts as one, so a job reads a batch of pages.
                calls += match (call, &whose) {
                    (true, _) => EMBED_BATCH,
                    (false, Whose::Functions(..)) => 1,
                    (false, _) => n,
                };
            }
            pages.push((at, read, rows));
            if calls >= EMBED_BATCH {
                break;
            }
        }
        Ok(Some((pages, risky)))
    };
    let Some((pages, risky)) = exec::write(lake, job).await? else {
        return Ok(None);
    };
    let mut batch = Batch::default();
    for (at, read, rows) in pages {
        let (rows, end) = match rows {
            Err(e) if refused_key(&e) && !mine.owns(&read.cause) => continue,
            r => r?,
        };
        let (t, mut left, mut whole) = (batch.took.len(), read.clone(), true);
        let mut propose = Vec::new();
        for (key, calls) in rows {
            for (d, recorded) in calls {
                let function = match &d.call {
                    Call::Function { call, .. } => Some(&call.function),
                    Call::Embed { .. } => None,
                };
                // A decision is carried out on the calls it decides alone.
                if read.decided.is_some() && read.decides(&d).is_none() {
                    continue;
                }
                // A call of a function above `low` that is not made yet is
                // proposed, unless a decision on it is carried out (064).
                let asks = recorded.is_none() || d.retry;
                if asks && function.is_some_and(|f| risky.contains(f)) && read.decides(&d).is_none()
                {
                    let f = function.cloned().unwrap_or_default();
                    match &read.of {
                        Of::Record(_) => propose.push(d),
                        Of::Sweep { .. } => {
                            let (count, first) = left.proposing.entry(f).or_default();
                            *count += 1;
                            if first.len() < FIRST_KEYS && !first.contains(&d.key) {
                                first.push(d.key.clone());
                            }
                        }
                    }
                    continue;
                }
                if asks && !bound(lake, &d.call) {
                    continue;
                }
                // Left owed for the drain after the answer.
                if matches!(mine, Whose::Functions(..))
                    && matches!(read.of, Of::Record(_))
                    && function.is_none()
                {
                    whole = false;
                    continue;
                }
                match batch.fits(&d) {
                    true => batch.calls.push((t, d, recorded)),
                    false => whole = false,
                }
            }
            if !whole {
                break;
            }
            if let Of::Sweep { after, .. } = &mut left.of {
                *after = Some(key);
            }
        }
        let done = end && whole;
        batch.took.push(Took {
            at,
            read,
            left,
            done,
            propose,
        });
        if batch.full() {
            break;
        }
    }
    Ok(Some(batch))
}

/// The entries a batch reads, those of `whose` first, then the others in
/// the order they were handed out, each with where it stands in the list;
/// and the functions above `low`. `None` where `whose` has no entry.
#[allow(clippy::type_complexity)]
fn listed(lake: &Turn<'_>, whose: &Whose) -> Option<(Vec<(usize, Owed)>, BTreeSet<String>)> {
    let waited = match whose {
        Whose::Mine(_) | Whose::Functions(..) => BTreeMap::new(),
        Whose::Orphans => lock(&lake.waiting).clone(),
    };
    let ours = |o: &Owed| match whose {
        Whose::Mine(own) => own.contains(&o.cause),
        Whose::Functions(own, aside) => {
            own.contains(&o.cause) && !aside_of(o).is_some_and(|a| aside.contains(&a))
        }
        Whose::Orphans => !waited.contains_key(&o.cause),
    };
    let w = lake.writer();
    if !w.owed.iter().any(ours) {
        return None;
    }
    let all = w.owed.iter().cloned().enumerate();
    let (mine, mut rest): (Vec<_>, Vec<_>) = all.partition(|(_, o)| ours(o));
    if matches!(whose, Whose::Functions(..)) {
        rest.clear();
    }
    let risky = (w.ontology.functions.iter())
        .filter(|(_, f)| !f.decl.risk.is_low())
        .map(|(name, _)| name.clone())
        .collect();
    Some((mine.into_iter().chain(rest).collect(), risky))
}

/// Make a batch's calls and record each answer, then leave its entries as
/// it took them, unless a migration moved one meanwhile. A call is
/// answered by the answer held for it, else by the output recorded, else
/// by its backing; a sweep calls a failure again once, and notes the call
/// in its entry before it is made. Every answer is held before the first
/// is recorded. What takes the writer is a job of its own in the lake's
/// queue; the backings are asked between them, holding no turn.
///
/// A recording the key store refuses stops its entry alone, owed as read;
/// the others go on. Any other failure to record an entry of `alone` (a
/// drain's own) or an orphan is recorded as the call's failure (136), except
/// a waiting sweep's where one already stands; one a caller or another drain
/// waits for ends the batch: the rest owed, held.
/// Answers the refusals, by the cause of the entry each stopped.
async fn make(
    lake: &Arc<Lake>,
    batch: Batch,
    alone: BTreeSet<Position>,
) -> Result<Vec<(Position, Error)>> {
    let job = move |l: &Turn<'_>| Ok(answered(l, batch));
    let Answered {
        took,
        calls,
        mut answers,
        mut known,
        ask,
    } = exec::write(lake, job).await?;
    let ask: Vec<&Due> = ask.iter().map(|i| &calls[*i].1).collect();
    let asked: Vec<(Key, Value)> = match ask.first().map(|d| &d.call) {
        None => Vec::new(),
        Some(c @ Call::Embed { .. }) => {
            let backend = embedder(lake, c);
            let texts: Vec<String> = (ask.iter())
                .filter_map(|d| match &d.call {
                    Call::Embed { text, .. } => Some(text.clone()),
                    Call::Function { .. } => None,
                })
                .collect();
            match backend {
                Some(b) => (ask.iter().map(|d| key(d)))
                    .zip(embed_each(b.as_ref(), &texts).await)
                    .collect(),
                None => Vec::new(),
            }
        }
        Some(Call::Function { kind, call }) => {
            match lake.seams.backings.iter().find(|b| b.kind() == kind) {
                Some(b) => {
                    let output = (b.call(call).await).unwrap_or_else(|e| failed(&e));
                    vec![(key(ask[0]), output)]
                }
                None => Vec::new(),
            }
        }
    };
    let asked: Vec<(Key, Value)> = asked.into_iter().map(|(k, v)| (k, written(v))).collect();
    // Held by the recording job, before it records.
    let hold = asked.clone();
    answers.extend(asked);
    // One job records the batch and settles its entries: a key the store
    // refuses stops its entry alone; any other failure is recorded where no
    // caller waits, else leaves what is not recorded owed, answers held.
    let weak = Arc::downgrade(lake);
    exec::write(lake, move |l| {
        l.writer().held.extend(hold);
        let mut refused: BTreeMap<usize, Error> = BTreeMap::new();
        for (t, d, recorded) in &calls {
            let k = key(d);
            if refused.contains_key(t) {
                continue;
            }
            let Some(output) = answers.get(&k) else {
                continue;
            };
            // A waiting sweep that asks again for a failure and fails again
            // records nothing: the failure recorded stands.
            let waits = matches!(took[*t].read.of, Of::Sweep { waiting: true, .. });
            if waits
                && retries(true, false, recorded.as_ref())
                && retries(true, false, Some(output))
            {
                drop(l.writer().held.remove(&k));
                arm(l, weak.clone());
                continue;
            }
            let c = took[*t].read.cause;
            let lone = alone.contains(&c) || !lock(&l.waiting).contains_key(&c);
            let mut outage = retries(true, false, Some(output));
            match record(l, d.clone(), output.clone(), known.contains(&k)) {
                Ok(_) => drop(l.writer().held.remove(&k)),
                Err(e) if refused_key(&e) => drop(refused.insert(*t, e)),
                // A failure standing is not recorded again (136).
                Err(_) if lone && waits && retries(true, false, recorded.as_ref()) => outage = true,
                Err(e) if lone => {
                    record(l, d.clone(), json!({ "error": e.said() }), false)?;
                    outage = true;
                }
                Err(e) => return Err(e),
            }
            if outage && !refused.contains_key(t) && matches!(d.call, Call::Embed { .. }) {
                arm(l, weak.clone());
            }
            known.insert(k);
        }
        let stopped = (refused.iter()).map(|(t, e)| (took[*t].read.cause, e.clone()));
        let stopped: Vec<(Position, Error)> = stopped.collect();
        let mut took: Vec<Took> = (took.into_iter().enumerate())
            .filter(|(i, _)| !refused.contains_key(i))
            .map(|(_, t)| t)
            .collect();
        propose(l, &took)?;
        let mut w = l.writer();
        took.sort_by_key(|t| std::cmp::Reverse(t.at));
        for t in took {
            if w.owed.get(t.at) != Some(&t.read) {
                continue;
            }
            match t.done {
                true => drop(w.owed.remove(t.at)),
                false => w.owed[t.at] = t.left,
            }
        }
        Ok(stopped)
    })
    .await
}

/// A batch as [`make`] asks it: the answers the lake holds or keeps for
/// its calls, by call, those of them it holds recorded, and the calls left
/// to ask, by their place in `calls`.
struct Answered {
    took: Vec<Took>,
    calls: Vec<(usize, Due, Option<Value>)>,
    answers: BTreeMap<Key, Value>,
    known: BTreeSet<Key>,
    ask: Vec<usize>,
}

/// What of `batch` is answered before a backing is asked, read under the
/// writer, with the calls a sweep makes again noted in its entry.
fn answered(lake: &Turn<'_>, batch: Batch) -> Answered {
    let Batch { mut took, calls } = batch;
    let mut w = lake.writer();
    let mut answers: BTreeMap<Key, Value> = BTreeMap::new();
    // The calls whose answer the lake holds already.
    let mut known: BTreeSet<Key> = BTreeSet::new();
    let mut ask: Vec<usize> = Vec::new();
    for (i, (t, d, recorded)) in calls.iter().enumerate() {
        let k = key(d);
        if answers.contains_key(&k) || ask.iter().any(|a| key(&calls[*a].1) == k) {
            continue;
        }
        // A rejected call is answered so, and no backing is asked (064).
        if let Some(why) = took[*t].read.decides(d).and_then(|x| x.rejected.as_ref()) {
            let output = rejected(why);
            // A sweep that has recorded this rejection holds it for the
            // call: it counts as retried, as a failure does, so the sweep
            // does not ask the call, nor record it, a second time.
            if let Of::Sweep {
                retried: Some(r), ..
            } = &mut took[*t].left.of
                && !r.insert(k.clone())
                && recorded.as_ref() == Some(&output)
            {
                known.insert(k.clone());
            }
            answers.insert(k, output);
            continue;
        }
        let retried = match &mut took[*t].left.of {
            Of::Sweep { retried, .. } => retried.as_mut(),
            Of::Record(_) => None,
        };
        let again = retried.as_ref().is_some_and(|r| !r.contains(&k));
        // The settle's rule, not a second statement of it: a sweep asks
        // again only for the failure a declaration retries.
        let usable = |v: &&Value| !retries(again, false, Some(v));
        let answer = w.held.get(&k).filter(usable);
        match answer.or(recorded.as_ref().filter(usable)) {
            Some(v) => {
                if recorded.as_ref() == Some(v) {
                    known.insert(k.clone());
                }
                answers.insert(k, v.clone());
            }
            None => {
                if let (true, Some(r)) = (again, retried) {
                    r.insert(k);
                }
                ask.push(i);
            }
        }
    }
    for t in &mut took {
        let Of::Sweep { retried, .. } = &t.left.of else {
            continue;
        };
        if let Some(o) = w.owed.get_mut(t.at).filter(|o| **o == t.read)
            && let Of::Sweep { retried: noted, .. } = &mut o.of
        {
            noted.clone_from(retried);
            t.read = o.clone();
        }
    }
    Answered {
        took,
        calls,
        answers,
        known,
        ask,
    }
}

/// The output a rejected call is recorded with (064).
pub(crate) fn rejected(why: &str) -> Value {
    json!({ "error": format!("rejected: {why}") })
}

/// The `write_rejected` of each pending proposal of the calls `inputs`
/// under `seam`, by the system, caused by `at`: an output recorded for a
/// call decides it, made or rejected, so none of them waits on. A call that
/// waits for a decision is digested on its record ([`on_record`]), so
/// only that record's proposal is closed (064).
pub(crate) fn closed(
    view: &dyn ProjectionView,
    (seam, inputs): (&str, &[Digest]),
    (now, at): (Timestamp, Position),
) -> Result<Vec<Draft>> {
    if !seam.starts_with("function:") {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for p in view.proposals(&pending_computes())? {
        let call =
            matches!(&p.write, Some(ProposedWrite::Compute { input: i, .. }) if inputs.contains(i));
        if call {
            out.push(closing(p.id, "its call's output is recorded", (now, at)));
        }
    }
    Ok(out)
}

/// The pending proposals of records' calls, by record: what a record's
/// retirement, or its move by a re-key, closes ([`closing`]).
pub(crate) fn pending_calls(
    view: &dyn ProjectionView,
) -> Result<BTreeMap<(TypeName, RecordKey), Vec<ProposalId>>> {
    let mut out: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for p in view.proposals(&pending_computes())? {
        if let Some(ProposedWrite::Compute { ty, key, .. }) = p.write {
            out.entry((ty, key)).or_default().push(p.id);
        }
    }
    Ok(out)
}

/// What [`closed`] and [`pending_calls`] read: the pending `compute`s.
fn pending_computes() -> ProposalFilter {
    ProposalFilter {
        state: Some(ProposalState::Pending),
        kind: Some(lakelands_api::write::ProposalKind::Compute),
        ..Default::default()
    }
}

/// The system's `write_rejected` of `proposal`, caused by `at`. A
/// retired record's pending calls, and a moved record's, are closed by it
/// in the append of the event that ends them: a record made again at the
/// key is another, whose calls are its own ([`on_record`]), and a moved
/// record's calls are digested on its new key (064).
pub(crate) fn closing(
    proposal: ProposalId,
    reason: &str,
    (now, at): (Timestamp, Position),
) -> Draft {
    let reason = reason.to_owned();
    let body = EventBody::WriteRejected { proposal, reason };
    Draft {
        cause: Some(at),
        ..Draft::system(now, body)
    }
}

/// Propose what a batch found of functions above `low`, in one append:
/// each record's call that no pending proposal holds already, and a
/// sweep's calls as one once it ends (064). The proposer is the writer
/// that set them off, and the proposal is caused by its event.
fn propose(lake: &Turn<'_>, took: &[Took]) -> Result<()> {
    let ends = |t: &&Took| t.done && !t.left.proposing.is_empty();
    if took.iter().all(|t| t.propose.is_empty()) && !took.iter().any(|t| ends(&t)) {
        return Ok(());
    }
    proposed(lake, took.iter().map(Took::proposals).collect())
}

impl Took {
    /// What it proposes: the writes, each with the entry it came from, and
    /// a record's call with the write that made the record.
    fn proposals(&self) -> (Owed, Vec<Proposing>) {
        let mut out = Vec::new();
        for d in &self.propose {
            if let Call::Function { call, .. } = &d.call {
                let write = ProposedWrite::Compute {
                    ty: d.ty.clone(),
                    key: d.key.clone(),
                    field: d.field.clone(),
                    function: call.function.clone(),
                    inputs: None,
                    input: d.input.clone(),
                };
                out.push((write, Some(d.made)));
            }
        }
        for (function, (count, first)) in self.left.proposing.iter().filter(|_| self.done) {
            let write = ProposedWrite::ComputeSweep {
                ty: self.left.ty.clone(),
                function: function.clone(),
                count: *count,
                first: first.clone(),
            };
            out.push((write, None));
        }
        (self.read.clone(), out)
    }
}

/// A write to propose, and for a record's call the write that made the record.
type Proposing = (ProposedWrite, Option<Position>);

fn proposed(lake: &Turn<'_>, took: Vec<(Owed, Vec<Proposing>)>) -> Result<()> {
    let mut w = lake.for_write()?;
    let view = lake.engine.view(None)?;
    // A record's call a pending proposal holds is not proposed again; the
    // same call on another record is (064).
    let call = |w: &ProposedWrite| match w {
        ProposedWrite::Compute {
            ty,
            key,
            field,
            input,
            ..
        } => Some((ty.clone(), key.clone(), field.clone(), input.clone())),
        _ => None,
    };
    let mut held = BTreeSet::new();
    for p in view.proposals(&pending_computes())? {
        held.extend(p.write.as_ref().and_then(call));
    }
    let now = lake.clock(&mut w);
    let first = Position(w.tip.as_ref().map_or(0, |t| t.0.0 + 1));
    let mut drafts = Vec::new();
    for (o, writes) in took {
        for (write, made) in writes {
            if call(&write).is_some_and(|c| !held.insert(c)) {
                continue;
            }
            // A record retired since its call was read, or made again, is
            // proposed nothing: its retirement closed what it had (064).
            // Defensive: no conformance check reaches it; it holds for a record
            // retired or made again between the drain's page and its append.
            if let (ProposedWrite::Compute { ty, key, .. }, Some(made)) = (&write, made) {
                let there = view.get(ty, key)?;
                if there.is_none_or(|r| r.retired || r.made != made) {
                    continue;
                }
            }
            let function = match &write {
                ProposedWrite::Compute { function, .. }
                | ProposedWrite::ComputeSweep { function, .. } => function.clone(),
                _ => continue,
            };
            let risk = (w.ontology.functions.get(&function)).map(|f| f.decl.risk);
            let why = format!(
                "`{function}` is declared {} risk; its call is made when accepted",
                crate::writes::risk_word(risk.unwrap_or_default())
            );
            let at = Position(first.0 + drafts.len() as u64);
            let proposal = lakelands_core::log::positional_id(&lake.id, at);
            drafts.push(Draft {
                writer: o.by.writer.clone(),
                origin: lakelands_api::record::Origin::Authored,
                context: o.context.clone(),
                cause: Some(o.by.at),
                ..Draft::system(
                    now,
                    EventBody::WriteProposed {
                        proposal: lakelands_api::ProposalId::from(proposal.0.as_str()),
                        write,
                        why,
                        pinned: false,
                    },
                )
            });
        }
    }
    drop(view);
    if !drafts.is_empty() {
        lake.append(&mut w, drafts)?;
    }
    Ok(())
}

/// An output as it is recorded. It is written as the seam gave it, so one that
/// holds an integer beyond ±(2^53 − 1), a function's value or an embedding's
/// vector, is recorded as its call's failure (`docs/log-format.md` §1.2): no
/// event holds a number a reader would read as another.
fn written(output: Value) -> Value {
    match lakelands_core::canonical::integer_too_large(&output) {
        Some(n) => json!({ "error": Case::IntegerTooLarge { n: n.clone() }.to_string() }),
        None => output,
    }
}

/// The output of each text, in order. A request of several texts that the
/// backend refuses for what it carries (`Invalid`) is asked again as two
/// halves, the first first, so only a text refused alone records the
/// refusal. Any other failure, and an answer with the wrong number of
/// vectors or a vector of another length than the backend declares, is
/// weather: it ends the asking and is the output of every text not
/// answered yet.
async fn embed_each(backend: &dyn EmbedBackend, texts: &[String]) -> Vec<Value> {
    use lakelands_api::{Error, Refusal};
    let mut out: Vec<Option<Value>> = vec![None; texts.len()];
    // The spans still to ask, the next on top.
    let mut spans: Vec<_> = std::iter::once(0..texts.len()).collect();
    let mut weather = Value::Null;
    while let Some(span) = spans.pop() {
        let (from, to) = (span.start, span.end);
        let answer = backend.embed(&texts[span.clone()]).await.and_then(|v| {
            let (answered, asked) = (v.len() as u64, (to - from) as u64);
            let want = u64::from(backend.dimensions());
            let odd = v.iter().map(|v| v.len() as u64).find(|n| *n != want);
            let exchange = match odd {
                _ if answered != asked => Exchange::Vectors { answered, asked },
                Some(answered) => Exchange::Dimensions { answered, want },
                None => return Ok(v),
            };
            let remote = Remote::Embedding {
                model: backend.model().to_owned(),
            };
            Err(Error::unavailable(Situation::Remote { remote, exchange }))
        });
        match answer {
            Ok(vectors) => {
                for (slot, v) in out[span].iter_mut().zip(vectors) {
                    *slot = Some(serde_json::to_value(v).expect("a vector serialises"));
                }
            }
            Err(
                e @ Error::Refused {
                    reason: Refusal::Invalid(_),
                    ..
                },
            ) => {
                let half = from + (to - from) / 2;
                if half == from {
                    out[from] = Some(failed(&e));
                } else {
                    spans.extend([half..to, from..half]);
                }
            }
            Err(e) => {
                weather = json!({ "error": e.said() });
                break;
            }
        }
    }
    out.into_iter()
        .map(|o| o.unwrap_or_else(|| weather.clone()))
        .collect()
}

/// Record one output for the field it fills, with what the fill causes:
/// the triggers it fires and the object sets its record joins or leaves,
/// judged on the record as the fold will leave it, as for any write.
///
/// An output the lake already holds (`known`) is recorded again only when
/// it fills something. Where it is the call's latest output, and no
/// failure, the fill names it by `output_at` instead of carrying it again
/// (`docs/decisions/053-a-recorded-output-is-recorded-once.md`).
///
/// A vector of other dimensions than its field has now is not recorded: it
/// would stand as its text's latest output before the vector of a field of
/// the same model that has its dimensions. The declaration moved while the
/// backend was asked: a field removed or renamed since has no dimensions,
/// counted as 0, so no vector is recorded for it.
fn record(lake: &Turn<'_>, d: Due, output: Value, known: bool) -> Result<Option<Position>> {
    let mut w = lake.for_write()?;
    // A sealed output asks its version of the key store again, as an
    // ingest's window does, never sealing under a key held from before.
    let _window = lake.keys.window();
    let now = lake.clock(&mut w);
    let view = lake.engine.view(None)?;
    let at = Position(w.tip.as_ref().map_or(0, |t| t.0.0 + 1));
    // A vector is written as base64, and held as that reads back: what a
    // replay of the log holds.
    let written = vector_field(&w.ontology, &d.ty, &d.field)
        .then(|| vector_text(&output))
        .flatten()
        .map(Value::String);
    let output = written.as_ref().and_then(vector_read).unwrap_or(output);
    // The declaration may have moved while the backend was asked: `w` holds
    // it as it stands until the append, and no migration comes between.
    let field = (w.ontology.types.get(&d.ty)).and_then(|t| t.decl.field(&d.field));
    let dimensions = field.and_then(|f| f.ty.dimensions).unwrap_or(0);
    if model(&d.call).is_some() && other_dimensions(Some(dimensions), &output) {
        return Ok(None);
    }
    let latest = view.output(&d.seam, &d.input)?;
    let output_at = latest
        .filter(|(_, v)| *v == output && !is_failure(v))
        .map(|(p, _)| p);
    let carried = (output_at.is_none()).then(|| written.unwrap_or_else(|| output.clone()));
    let context = d.context;
    // An output computed from a source's erasable values is sealed under
    // that source's key, as they are (058).
    let sealed = d.sealed.clone().filter(|_| output_at.is_none());
    let draft = Draft {
        cause: Some(d.cause),
        procedure: Some(d.procedure.clone()),
        context: context.clone(),
        sealed,
        ..Draft::system(
            now,
            EventBody::OutputRecorded {
                seam: d.seam.clone(),
                input: d.input.clone(),
                output: carried,
                output_at,
                field: Some((d.ty.clone(), d.key.clone(), d.field.clone())),
            },
        )
    };
    let mut drafts = Vec::new();
    let mut fills = false;
    if let Some(before) = view.get(&d.ty, &d.key)? {
        let event = crate::writes::provisional(lake, at, &draft);
        let staged: Recorded = [(
            (d.seam.clone(), d.input.clone()),
            vec![(at, output.clone())],
        )]
        .into();
        let after = crate::record::fill(
            &w.ontology,
            &before,
            &d.field,
            &d.seam,
            &d.input,
            &output,
            &event,
            &w.settings,
            &mut Outputs {
                staged: Some(&staged),
                ..Outputs::planning(view.as_ref(), &w.plans, &lake.keys)
            },
        )?;
        if let Some(after) = after {
            fills = true;
            let host = lake.system("lakelands");
            let call = crate::writes::Call {
                lake,
                who: &host,
                context: context.clone(),
                followed: None,
                shown: None,
            };
            let mut d = call.decide(&w, view.as_ref(), now, 0);
            let filled = lakelands_api::event::ChangeKind::Recomputed;
            drafts = d.reactions(filled, Some(&before), &after)?;
        }
    }
    if known && !fills {
        return Ok(None);
    }
    // A call made without a decision, the function `low` now, decides the
    // record's proposal of it from when it was above `low`.
    let low = (w.ontology.functions.get(&d.procedure.name)).is_some_and(|f| f.decl.risk.is_low());
    let decided = (low && matches!(d.call, Call::Function { .. }))
        .then(|| on_record(&d.input, &d.ty, (&d.key, d.made)));
    let inputs: Vec<Digest> = [d.input.clone()].into_iter().chain(decided).collect();
    drafts.extend(closed(view.as_ref(), (&d.seam, &inputs), (now, at))?);
    drop(view);
    drafts.insert(0, draft);
    let events = lake.append(&mut w, drafts)?;
    Ok(events.last().map(|e| e.position))
}

#[cfg(test)]
mod tests;
