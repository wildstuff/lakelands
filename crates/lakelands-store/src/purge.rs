//! Purging a source: every live record one source brought in, retired as
//! one act (`docs/decisions/039-a-source-is-retracted-as-one.md`), in
//! parts beside the writer (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`).
//!
//! Who brought a record in is read from its per-field provenance, over
//! the fields that hold a value: a record belongs to the purge when one
//! of them came from the source. It is co-owned when another hand made it,
//! or when a field that holds a value came from another hand, a
//! principal's authored write or another source; a derived or system
//! value (a computed field, a backed output, an aging move) is the lake's
//! own and makes no owner, and neither does a field that declares an
//! `initial` value on a record the source made: the report's `moved`
//! counts the records taken with an author's write in one. Who made a
//! record is read from the write at its `made` position, as removing
//! values and forgetting read it. One co-owned record refuses the whole
//! purge, and nothing is appended. A type that keeps no
//! per-field provenance cannot be read this way; it is not searched, and
//! the report names it.
//!
//! A purge may name one type. It then reads that type and the link types
//! of the relations it declares, and judges co-ownership there alone: the
//! unit that is never split is the record, not the source. A type it
//! cannot purge from is refused, where the purge of a source whole passes
//! over it.
//!
//! **The act.** The walk judges on a view off the writer; the first turn
//! folds the tail past that view into the walk's selection under the
//! writer — what the source made since is taken in, and what another hand
//! has come to hold refuses the act — and appends the `source_purged`,
//! recording the act's position. The parts that follow take at most
//! `part_events` of the records still to retire, read again at their live
//! version as the part takes them, and append their retirements; an append
//! holds no more than `part_events` events, the last one's `act_whole`
//! among them, but for one record's retirements, which are never split.
//! The list [`PURGED`] says which acts are whole, so a writer's open finds
//! a purge a failure left and takes it up again: from the act's position,
//! retiring what of its selection is still live and appending the
//! `act_whole`.
//!
//! **The report's position.** A preflight's report names no head: its
//! `report_id` is the position the report was read at, then a digest of
//! the selection the purge would take, by the `made` position of each
//! record, up to that position. The act reads its selection again at that
//! position and digests it the same way; a selection that differs is a
//! report the log has moved past, and the purge is refused stale. What the
//! source made after that position is taken in — it is what the source
//! brought in — so the act is the source's purge as the log reads it when
//! the sentence begins. A write elsewhere names none of the selection and
//! leaves the digest as it was.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use lakelands_api::engine::ProjectionView;
use lakelands_api::error::{Case, RecordName};
use lakelands_api::event::{ChangeKind, Digest, Event, EventBody};
use lakelands_api::ontology::TypeDecl;
use lakelands_api::record::{Origin, StoredRecord, Value};
use lakelands_api::write::{PurgeMoved, PurgeReference, PurgeReport, RecordRef, TypeRetired};
use lakelands_api::{
    Error, FieldMeta, FieldName, Position, Principal, RecordKey, RelationName, Result, SourceId,
    Timestamp, TypeName, WriteContext,
};

use lakelands_core::links;
use lakelands_core::sight::{Door, Sight};

use crate::exec::Turn;
use crate::lake::{Lake, PAGE, Staged, Writer, every, owing_now};
use crate::log::Draft;
use crate::ontology::Ontology;
use crate::preflight::{self, Act, Window};
use crate::road::{Job, Logged, Reach, Turned};
use crate::writes;

/// How many co-owned records a refusal names, and how many referring
/// records a report names per relation.
const NAMED: usize = 10;

/// The list of purges, by the position of the act's first event: whether
/// each is whole, and what it is of. A list the writer keeps for itself,
/// under the `sys.` namespace as every such list is.
pub(crate) const PURGED: &str = "sys:purged";

/// One purge, as [`PURGED`] keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PurgedAct {
    pub source: SourceId,
    pub ty: Option<TypeName>,
    /// Whether the act's `act_whole` is in the log.
    pub whole: bool,
}

/// The digest [`PURGED`] is kept under.
pub(crate) fn purged_at() -> Digest {
    crate::backed::digest(&Value::from("purged"))
}

/// [`PURGED`] as it stands at `view`, with what this append wrote before
/// it.
pub(crate) fn purged_list(
    view: &dyn ProjectionView,
    staged: &Staged,
) -> Result<BTreeMap<Position, PurgedAct>> {
    let at = (PURGED.to_owned(), purged_at());
    let list = match staged.outputs.get(&at).and_then(|l| l.last()) {
        Some((_, v)) => Some(v.clone()),
        None => view.output(&at.0, &at.1)?.map(|(_, v)| v),
    };
    let all = list
        .as_ref()
        .and_then(Value::as_object)
        .into_iter()
        .flatten();
    Ok(all
        .filter_map(|(p, v)| {
            let at = Position(p.parse().ok()?);
            let fields = v.as_object()?;
            let source = SourceId::from(fields.get("source")?.as_str()?);
            // A purge of the source whole names no type, and the list
            // leaves the field out: that is no entry to drop.
            let ty = fields
                .get("type")
                .and_then(Value::as_str)
                .map(TypeName::from);
            let whole = fields.get("whole")?.as_bool()?;
            Some((at, PurgedAct { source, ty, whole }))
        })
        .collect())
}

/// [`PURGED`] as a value.
pub(crate) fn purged_value(list: &BTreeMap<Position, PurgedAct>) -> Value {
    let all = list.iter().map(|(at, a)| {
        let mut fields = serde_json::Map::new();
        fields.insert("source".to_owned(), Value::from(a.source.as_str()));
        if let Some(ty) = &a.ty {
            fields.insert("type".to_owned(), Value::from(ty.as_str()));
        }
        fields.insert("whole".to_owned(), Value::Bool(a.whole));
        (at.0.to_string(), Value::Object(fields))
    });
    Value::Object(all.collect())
}

/// The fields of a type that name a record, each with the type named.
type Names<'a> = Vec<(&'a FieldName, &'a TypeName, Option<&'a FieldName>)>;

/// Whether `r` came in, at least in part, from `source`: a field that
/// holds a value came from it. A record whose values from the source were
/// all cleared since holds none of it.
pub(crate) fn brought_by(r: &StoredRecord, source: &SourceId) -> bool {
    came_from(&r.fields, &r.meta, source)
}

/// [`brought_by`] over fields and provenance as a reader is shown them.
pub(crate) fn came_from(
    fields: &BTreeMap<FieldName, Value>,
    meta: &BTreeMap<FieldName, FieldMeta>,
    source: &SourceId,
) -> bool {
    fields.keys().any(|f| {
        meta.get(f)
            .is_some_and(|m| m.origin == Origin::Source && m.source.as_ref() == Some(source))
    })
}

/// Whether `r` is a record a purge took: retired, by a purge at or before
/// its last change of a source that brought it, of its type or whole. A
/// constraint reading it through a reference reads it as not there (128);
/// a record retired otherwise is read as it is stored.
pub(crate) fn purged_away(view: &dyn ProjectionView, r: &StoredRecord) -> Result<bool> {
    if !r.retired {
        return Ok(false);
    }
    let list = purged_list(view, &Staged::default())?;
    Ok(list.iter().any(|(at, a)| {
        *at <= r.position && a.ty.as_ref().is_none_or(|t| t == &r.ty) && brought_by(r, &a.source)
    }))
}

/// Whether the value `meta` tells of is a state move's: its field declares
/// `state_move` and a type's verb, an author's write naming its
/// procedure, wrote it last
/// (`docs/decisions/114-a-field-may-belong-to-a-state-move.md`).
pub(crate) fn moved(decl: &TypeDecl, f: &FieldName, meta: Option<&FieldMeta>) -> bool {
    let by_verb = meta.is_some_and(|m| m.origin == Origin::Authored && m.procedure.is_some());
    by_verb && decl.fields.iter().any(|d| &d.name == f && d.state_move)
}

/// Whether `f` is declared a stamp: the one place the stamp rule is read.
fn is_stamp(decl: &TypeDecl, f: &FieldName) -> bool {
    decl.fields.iter().any(|d| &d.name == f && d.stamp)
}

/// Whether a take-back counts `f`'s value as no owner's: its field declares
/// an `initial` value, whoever wrote it last, as it is there because the
/// record is (`docs/decisions/050-a-field-declares-its-initial-value.md`);
/// the value is a state move's ([`moved`]); or its field declares `stamp`,
/// which says which hand wrote the record and is no value of it, whoever
/// wrote it (`docs/decisions/121-a-stamp-makes-no-owner.md`).
pub(crate) fn no_owner(decl: &TypeDecl, f: &FieldName, meta: Option<&FieldMeta>) -> bool {
    moved(decl, f, meta)
        || is_stamp(decl, f)
        || decl
            .fields
            .iter()
            .any(|d| &d.name == f && d.initial.is_some())
}

/// Whether a field of `r` that holds a value came from another hand than
/// the sources of `set`: a principal's write, or another source. A field
/// cleared since holds no value and co-owns nothing, and neither does one
/// whose value is [`no_owner`]'s. Who made the record is [`made_by`]'s to
/// say.
pub(crate) fn co_owned(decl: &TypeDecl, r: &StoredRecord, set: &[SourceId]) -> bool {
    r.fields
        .keys()
        .filter(|f| !no_owner(decl, f, r.meta.get(*f)))
        .any(|f| {
            r.meta.get(f).is_some_and(|m| match m.origin {
                Origin::Authored => true,
                Origin::Source => !m.source.as_ref().is_some_and(|s| set.contains(s)),
                _ => false,
            })
        })
}

/// The `made` positions of those of `records` the sources of `set` made:
/// the write there was an ingest of one of them (069). A value one wrote
/// there that still stands says so without a read; the rest are read from
/// the log in one pass, a page at a time. A record another hand made is
/// never retired by taking a source back, whatever it holds now.
pub(crate) fn made_by(
    lake: &Lake,
    records: &[&StoredRecord],
    set: &[SourceId],
) -> Result<BTreeSet<Position>> {
    let ours = |s: Option<&SourceId>| s.is_some_and(|s| set.contains(s));
    let (mut made, mut unread) = (BTreeSet::new(), BTreeSet::new());
    for r in records {
        let wrote = |m: &FieldMeta| {
            m.position == r.made && m.origin == Origin::Source && ours(m.source.as_ref())
        };
        match r.meta.values().any(wrote) {
            true => {
                made.insert(r.made);
            }
            false => {
                unread.insert(r.made);
            }
        }
    }
    let unread: Vec<Position> = unread.into_iter().collect();
    for page in unread.chunks(PAGE as usize) {
        for e in lake.read_these(page)? {
            if matches!(e.body, EventBody::RecordIngested { .. }) && ours(e.source.as_ref()) {
                made.insert(e.position);
            }
        }
    }
    Ok(made)
}

/// The types a purge from `ty` reads: `ty` and the link types of the
/// relations of it that link records carry, whose records are nothing
/// without its own. A relation by a `via` field or derived has no link
/// type (044), and one that stands under its name from before is not
/// read. A type that holds no records, or cannot say who brought them
/// in, is refused.
fn named(ontology: &Ontology, ty: &TypeName) -> Result<BTreeSet<TypeName>> {
    let decl = ontology.ty(ty)?;
    if decl.view.is_some() {
        return Err(Error::invalid(Case::IsAView { ty: ty.clone() }));
    }
    if !decl.field_meta {
        return Err(Error::invalid(Case::NoProvenance { ty: ty.clone() }));
    }
    let carried = decl.relations.iter().filter(|r| r.carried_by_links());
    let links = carried.map(|r| links::link_type_name(ty, &r.name));
    Ok(links.chain([ty.clone()]).collect())
}

/// The types a purge reads and can take records from: those [`named`]
/// names, where one is named, and every type that keeps its provenance
/// otherwise. A write about a record of one of them is what the tail can
/// move.
fn scope_of(ontology: &Ontology, ty: Option<&TypeName>) -> Result<BTreeSet<TypeName>> {
    let only = ty.map(|t| named(ontology, t)).transpose()?;
    Ok(ontology
        .types
        .iter()
        .filter(|(name, entry)| {
            entry.decl.view.is_none()
                && entry.decl.field_meta
                && only.as_ref().is_none_or(|o| o.contains(*name))
        })
        .map(|(name, _)| name.clone())
        .collect())
}

/// A record the window's selection would have had, and the position of
/// the write that made it: at or before a report's position, which makes
/// the report stale, or after it, which is the act's own selection grown
/// and answers shared as a purge without an id does.
#[derive(Clone, Debug)]
struct Lost {
    name: RecordName,
    made: Position,
}

/// What a purge takes at a view: the records, the types it could not
/// search, and the records the window's selection would have had but
/// that another hand now holds.
struct Settled {
    taken: Vec<StoredRecord>,
    unsearched: Vec<TypeName>,
    /// The `made` positions of the records taken that were made inside
    /// the window.
    made: BTreeSet<Position>,
    /// The records a report's selection held at its position, which its
    /// digest is of; none outside a report's window.
    past: Vec<StoredRecord>,
    /// The records the report named that another hand now holds or that
    /// have gone.
    lost: Vec<Lost>,
    /// The records the source made after the report's position that
    /// another hand has come to hold: they are not the report's, and the
    /// act's selection is shared.
    shared: Vec<RecordName>,
}

impl Lost {
    fn of(r: &StoredRecord) -> Lost {
        Lost {
            name: RecordName::Of {
                ty: r.ty.clone(),
                key: r.key.clone(),
            },
            made: r.made,
        }
    }
}

/// What a purge takes at `view`, in type then key order, judged in
/// `window`.
///
/// A report's window is judged twice: the selection the report named is
/// read from the log as of the report's position, which is what its
/// digest is of, and the selection the act takes is read at the act's
/// view, which holds what the source made since and what another hand
/// has come to hold. A record the report named that is now shared, or
/// gone, makes the report stale; a record the source made since is taken
/// in.
fn settled(
    lake: &Lake,
    view: &dyn ProjectionView,
    ontology: &Ontology,
    (source, ty): (&SourceId, Option<&TypeName>),
    window: &Window,
) -> Result<Settled> {
    if let Some(through) = &preflight::through(window, view.position(), Act::Purge)? {
        let at = preflight::then(lake, *through, Act::Purge)?;
        let past = settle_at(lake, at.as_ref(), ontology, (source, ty), &|_: Position| {
            true
        })?;
        let now = settle_at(lake, view, ontology, (source, ty), &|_: Position| true)?;
        let live: BTreeSet<(&TypeName, &RecordKey)> =
            now.taken.iter().map(|r| (&r.ty, &r.key)).collect();
        let mut lost = past.lost.clone();
        lost.extend(now.lost.iter().filter(|l| l.made <= *through).cloned());
        lost.extend(
            past.taken
                .iter()
                .filter(|r| !live.contains(&(&r.ty, &r.key)))
                .map(Lost::of),
        );
        let shared = (now.lost.into_iter())
            .filter(|l| l.made > *through)
            .map(|l| l.name)
            .collect();
        return Ok(Settled {
            taken: now.taken,
            unsearched: now.unsearched,
            made: past.made,
            past: past.taken,
            lost,
            shared,
        });
    }
    let inside = |at: Position| match window {
        Window::Whole => true,
        // Not an act's, where the act is in the log.
        Window::Act { at: act } => at < *act,
        Window::Report { .. } => true,
    };
    settle_at(lake, view, ontology, (source, ty), &inside)
}

/// What a purge takes at `view`, in type then key order, of the records
/// whose `made` position `inside` admits.
fn settle_at(
    lake: &Lake,
    view: &dyn ProjectionView,
    ontology: &Ontology,
    (source, ty): (&SourceId, Option<&TypeName>),
    inside: &dyn Fn(Position) -> bool,
) -> Result<Settled> {
    let only = ty.map(|t| named(ontology, t)).transpose()?;
    let mut out = Settled {
        taken: Vec::new(),
        unsearched: Vec::new(),
        made: BTreeSet::new(),
        past: Vec::new(),
        lost: Vec::new(),
        shared: Vec::new(),
    };
    for (name, entry) in &ontology.types {
        let decl = &entry.decl;
        if decl.view.is_some() || only.as_ref().is_some_and(|o| !o.contains(name)) {
            continue;
        }
        if !decl.field_meta {
            out.unsearched.push(name.clone());
            continue;
        }
        let set = std::slice::from_ref(source);
        let brought: Vec<StoredRecord> = (view.scan(name, &every(false))?.into_iter())
            .filter(|r| brought_by(r, source))
            .collect();
        let alone: Vec<&StoredRecord> =
            brought.iter().filter(|r| !co_owned(decl, r, set)).collect();
        let made = made_by(lake, &alone, set)?;
        for r in brought {
            let takeable = !co_owned(decl, &r, set) && made.contains(&r.made);
            match (inside(r.made), takeable) {
                (true, true) => {
                    out.made.insert(r.made);
                    out.taken.push(r);
                }
                (true, false) => out.lost.push(Lost::of(&r)),
                (false, _) => {}
            }
        }
    }
    Ok(out)
}

/// The refusal a purge's judgement owes at `window`, and the digest of
/// the selection for a report.
fn judged(
    out: &Settled,
    (source, ty): (&SourceId, Option<&TypeName>),
    window: &Window,
) -> Result<()> {
    match window {
        Window::Whole => {
            let mut first: Vec<RecordName> = (out.lost.iter().map(|l| l.name.clone())).collect();
            first.extend(out.shared.iter().cloned());
            if first.is_empty() {
                Ok(())
            } else {
                let count = first.len();
                first.truncate(NAMED);
                Err(Error::invalid(Case::PurgeShared {
                    source: source.clone(),
                    ty: ty.cloned(),
                    count,
                    first,
                }))
            }
        }
        Window::Report { .. } => {
            preflight::same(window, &selected(source, ty, &out.past), Act::Purge)?;
            if !out.lost.is_empty() {
                return Err(Act::Purge.stale());
            }
            if out.shared.is_empty() {
                return Ok(());
            }
            shared(source, ty, out.shared.clone())
        }
        Window::Act { .. } => Ok(()),
    }
}

/// The refusal of a purge whose selection another hand holds too.
fn shared(source: &SourceId, ty: Option<&TypeName>, mut first: Vec<RecordName>) -> Result<()> {
    let count = first.len();
    first.truncate(NAMED);
    Err(Error::invalid(Case::PurgeShared {
        source: source.clone(),
        ty: ty.cloned(),
        count,
        first,
    }))
}

/// What a report of a purge digests: the act, and the rows it selected.
fn selected(source: &SourceId, ty: Option<&TypeName>, rows: &[StoredRecord]) -> serde_json::Value {
    let rows = preflight::rows(rows.iter().map(|r| (r, true)));
    serde_json::json!({"purge": source, "type": ty, "rows": rows})
}

/// The report of a purge that takes `purged`: what it retires per type,
/// and per relation the live records it does not take that refer into it,
/// by a `via` field or as a link record with an end inside. Each type
/// that can refer is read once, a page at a time. Asked by a principal,
/// it names only what that principal is shown and answered (116).
pub(crate) fn report(
    view: &dyn ProjectionView,
    ontology: &Ontology,
    (source, ty, sees): (&SourceId, Option<&TypeName>, Option<&Sight>),
    purged: &[StoredRecord],
    unsearched: Vec<TypeName>,
) -> Result<PurgeReport> {
    let mut types: Vec<TypeRetired> = Vec::new();
    for r in purged {
        match types.last_mut() {
            Some(t) if t.ty == r.ty => t.retired += 1,
            _ => types.push(TypeRetired {
                ty: r.ty.clone(),
                retired: 1,
            }),
        }
    }
    // What an author wrote in a record the purge takes is a field with an
    // `initial` value: any other would have refused the purge. A state
    // move's value is no author's, and a stamp is no value's: neither is
    // named.
    let mut taken_moved: BTreeMap<(&TypeName, &FieldName), PurgeMoved> = BTreeMap::new();
    for r in purged {
        let decl = ontology.ty(&r.ty)?;
        let authored = |f: &&FieldName| {
            let m = r.meta.get(*f);
            m.is_some_and(|m| m.origin == Origin::Authored)
                && !moved(decl, f, m)
                && !is_stamp(decl, f)
        };
        for f in r.fields.keys().filter(authored) {
            let m = taken_moved.entry((&r.ty, f)).or_insert_with(|| PurgeMoved {
                ty: r.ty.clone(),
                field: f.clone(),
                records: 0,
                first: Vec::new(),
            });
            m.records += 1;
            if m.first.len() < NAMED {
                m.first.push(r.key.clone());
            }
        }
    }
    let (references, _) = referring(view, ontology, purged, sees, false)?;
    let (_, mut quarantined) = closes(view, source, ty)?;
    let mut moved: Vec<PurgeMoved> = taken_moved.into_values().collect();
    let mut unsearched = unsearched;
    if let Some(s) = sees {
        moved.retain(|m| s.reads(&m.ty, &m.field));
        unsearched.retain(|t| s.ty(t).is_ok());
        quarantined.retain(|q| s.ty(&q.ty).is_ok());
    }
    Ok(PurgeReport {
        source: source.clone(),
        ty: ty.cloned(),
        retired: purged.len() as u32,
        types,
        unsearched,
        position: view.position().unwrap_or(Position::GENESIS),
        references,
        moved,
        report_id: String::new(),
        set_off: 0,
        max_set_changes: 0,
        quarantined,
        beyond_sight: false,
        breaches: Vec::new(),
    })
}

/// Per relation, the live records `purged` leaves that refer into it, by a
/// `via` field or as a link record with an end inside, over every relation
/// or, where `holding`, those that hold their target (131); and whether a
/// record was left out. Each type that can refer is read once, a page at a
/// time. Asked by a principal, an entry keeps only the records it is
/// answered, of a type and over a relation it is shown (116); one it is
/// not is left out, and only its being there is said.
fn referring<'a>(
    view: &dyn ProjectionView,
    ontology: &'a Ontology,
    purged: &[StoredRecord],
    sees: Option<&Sight>,
    holding: bool,
) -> Result<(Vec<PurgeReference>, bool)> {
    let taken: BTreeSet<(&TypeName, &RecordKey)> = purged.iter().map(|r| (&r.ty, &r.key)).collect();
    // A field names a record the purge takes alone, as any element of its
    // array, or under the relation's member of any object element (134),
    // and its record is counted once however many it names.
    let inside = |target: &TypeName, v: Option<&Value>, member: Option<&FieldName>| {
        let keys = v.map(|v| lakelands_core::engines::keys_of(v, member));
        keys.unwrap_or_default()
            .into_iter()
            .any(|k| taken.contains(&(target, &RecordKey::from(k))))
    };
    let reached = |target: &TypeName| purged.iter().any(|r| &r.ty == target);
    let holds = |owner: &TypeName, relation: &RelationName| {
        let d = ontology.ty(owner).ok();
        d.is_some_and(|d| d.relations.iter().any(|r| &r.name == relation && r.holds))
    };
    let shown = |s: &Sight, f: &PurgeReference| {
        let d = s.ty(&f.ty).ok();
        d.is_some_and(|d| (d.relations.iter()).any(|r| r.name == f.relation && s.relation(d, r)))
    };
    let (mut references, mut unshown) = (Vec::new(), false);
    for (name, entry) in &ontology.types {
        // What names a record here: a relation's `via` field, or, in a
        // link type, the link's two ends. Only what can name a record
        // the purge takes is read.
        let decl = &entry.decl;
        let mut found: Vec<(PurgeReference, Names<'a>, bool)> = Vec::new();
        let mut names = |ty: TypeName, relation: RelationName, fields: Names<'a>| {
            if fields.iter().any(|(_, target, _)| reached(target)) {
                let at = PurgeReference {
                    ty,
                    relation,
                    records: 0,
                    first: Vec::new(),
                };
                let told = sees.is_none_or(|s| shown(s, &at));
                found.push((at, fields, told));
            }
        };
        if let Some((owner, relation)) = links::link_type_parts(name)
            && (!holding || holds(&owner, &relation))
        {
            let ends = (decl.fields.iter())
                .filter(|f| [links::FROM, links::TO].contains(&f.name.as_str()))
                .filter_map(|f| Some((&f.name, f.ty.target.as_ref()?, None)));
            names(owner, relation, ends.collect());
        }
        for r in decl.relations.iter().filter(|r| !holding || r.holds) {
            if let Some(via) = &r.via {
                names(
                    name.clone(),
                    r.name.clone(),
                    vec![(via, &r.target, r.member.as_ref())],
                );
            }
        }
        // A type the asker is not shown is read only where what it holds
        // may refuse the act.
        let seen = sees.is_none_or(|s| s.ty(name).is_ok());
        if found.is_empty() || !(seen || holding) {
            continue;
        }
        writes::live(view, name, |r| {
            if taken.contains(&(name, &r.key)) {
                return Ok(());
            }
            let mut answered = None;
            for (at, fields, told) in &mut found {
                if !(fields.iter()).any(|(f, t, m)| inside(t, r.fields.get(*f), *m)) {
                    continue;
                }
                let answered = match (answered, sees) {
                    (Some(a), _) => a,
                    (None, None) => true,
                    (None, Some(s)) => {
                        let a = seen && crate::reads::answered_rows(view, s, decl, &[r])?[0];
                        *answered.insert(a)
                    }
                };
                if !(answered && *told) {
                    unshown = true;
                    continue;
                }
                at.records += 1;
                if at.first.len() < NAMED {
                    let (ty, key) = (r.ty.clone(), r.key.clone());
                    at.first.push(RecordRef { ty, key });
                }
            }
            Ok(())
        })?;
        references.extend(found.into_iter().map(|f| f.0).filter(|f| f.records > 0));
    }
    references.sort_by(|a, b| (&a.ty, &a.relation).cmp(&(&b.ty, &b.relation)));
    Ok((references, unshown))
}

/// Refuse a purge of `source` taking `purged` that would leave a live
/// record naming one it takes over a relation that holds its target,
/// judged over every live record whoever asks: the act's own judgement,
/// and both preflights'. Asked by a principal, the refusal counts and
/// names only what that principal is shown and answered, and says of the
/// rest only that there is some (131).
pub(crate) fn strands(
    view: &dyn ProjectionView,
    ontology: &Ontology,
    (source, ty, sees): (&SourceId, Option<&TypeName>, Option<&Sight>),
    purged: &[StoredRecord],
) -> Result<()> {
    let (held, unshown) = referring(view, ontology, purged, sees, true)?;
    if held.is_empty() && !unshown {
        return Ok(());
    }
    let (source, ty) = (source.clone(), ty.cloned());
    let case = Case::PurgeStrands {
        source,
        ty,
        held,
        unshown,
    };
    Err(Error::invalid(case))
}

/// The closes of the open quarantined records of `source`, of `ty` alone
/// where one is named, every one of which a purge closes (085), and their
/// count per type.
fn closes(
    view: &dyn ProjectionView,
    source: &SourceId,
    ty: Option<&TypeName>,
) -> Result<(
    Vec<EventBody>,
    Vec<lakelands_api::quarantine::TypeQuarantined>,
)> {
    let why = lakelands_api::quarantine::ClosedWhy::Purged;
    crate::quarantine::act_closes(view, (source, ty), why, &mut |_| Ok(true))
}

/// The types a purge of `source` naming no type can take a record of, by
/// the declaration alone: those [`scope_of`] searches with a field the
/// source may write, a source's or a shared field or an authored one that
/// admits it (069). What the source holds is not read, so a judgment over
/// these says nothing of its rows, and a type no field of which admits it
/// is one the act cannot touch. A value a field took under an earlier
/// declaration is still judged by the record it is taken from.
pub(crate) fn may_bring(ontology: &Ontology, source: &SourceId) -> Result<BTreeSet<TypeName>> {
    let scope = scope_of(ontology, None)?;
    let brings = |t: &TypeName| {
        let fields = ontology.types.get(t).map(|e| e.decl.fields.iter());
        fields.is_some_and(|mut f| f.any(|f| Door::Source.admits(f, Some(source))))
    };
    Ok(scope.into_iter().filter(|t| brings(t)).collect())
}

/// The types [`may_bring`] names for `source` that the principal of `s` is
/// shown: the one reach both principal-asked preflights judge before their
/// rows. A type it is not shown is passed over, so no refusal names one
/// (116).
pub(crate) fn shown_reach(
    s: &Sight<'_>,
    ontology: &Ontology,
    source: &SourceId,
) -> Result<Vec<TypeName>> {
    let reach = may_bring(ontology, source)?;
    Ok(reach.into_iter().filter(|t| s.ty(t).is_ok()).collect())
}

/// Refuse, before a row is taken, a preflight asked by the principal of
/// `s` of a type its grant narrows and answers only as a whole set, or by
/// key or listing: the report counts what the source brought into the type
/// whoever holds it, a count over the set it is refused
/// (`Sight::check_whole_set`). The named type, or every type [`may_bring`]
/// names that `s` is shown, as a removal's selection names none; the grant
/// and the declaration alone decide, so the refusal says nothing of the
/// rows, and a narrowing on a type the act cannot touch refuses nothing.
/// The one rule both principal-asked preflights judge whole sets by (116).
pub(crate) fn whole_sets(
    s: &Sight<'_>,
    ontology: &Ontology,
    (source, ty): (&SourceId, Option<&TypeName>),
) -> Result<()> {
    let Some(t) = ty else {
        let shown = shown_reach(s, ontology, source)?;
        return shown.iter().try_for_each(|t| s.check_whole_set(t));
    };
    s.check_whole_set(t)
}

/// The sight a principal-asked preflight reads by: `who`'s read sight, as
/// `find`'s. A preflight's report is a read of what its act takes, so it
/// is narrowed by this sight, and [`readable`] refuses what it reaches
/// that `who` may not read (092, 116).
pub(crate) fn read_sight<'o>(who: &Principal, ontology: &'o Ontology) -> Sight<'o> {
    Sight::reading(who.clone(), &[], None, ontology)
}

/// Refuse, before a row is counted, a preflight whose act reaches a type
/// the principal of `r`, its [`read_sight`], may not read, as `find`
/// refuses it: not found. A type that principal may only write is neither
/// counted nor named to it. The one rule both principal-asked preflights,
/// a purge's and a removal's, judge their reach by (092, 116).
pub(crate) fn readable<'t>(
    r: &Sight<'_>,
    ontology: &Ontology,
    reached: impl IntoIterator<Item = &'t TypeName>,
) -> Result<()> {
    for ty in reached.into_iter().collect::<BTreeSet<_>>() {
        if ontology.ty(ty).is_ok() {
            r.ty(ty)?;
        }
    }
    Ok(())
}

/// What [`start`] would do, appending nothing: under the `report_id` a
/// purge may repeat, with what its retirements would set off across an
/// edge, past the ceiling too, so a host learns before the act that it
/// must narrow a set or open the lake with a higher `max_set_changes`.
/// Asked by `who`, it is refused where `who` may not retire a record the
/// purge takes, as its retire would be, and where the purge reaches a type
/// `who` may not read, as [`readable`] refuses it; it names only what
/// `who` reads. A record of a type `who` is not shown is passed over, and
/// a preflight naming no type raises `beyond_sight` where the source may
/// bring a value into such a type, so the answer is the same whatever the
/// rows (092, 116).
pub fn preflight(
    lake: &Lake,
    source: &SourceId,
    ty: Option<&TypeName>,
    who: Option<&Principal>,
) -> Result<PurgeReport> {
    let view = lake.engine.view(None)?;
    let w = lake.reading(view.as_ref())?;
    let sees = who.map(|p| Sight::held(p, &w.ontology));
    let reads = who.map(|p| read_sight(p, &w.ontology));
    // The rights come before the rows: a type named and closed to `who` is
    // refused though the purge would take nothing of it. A purge naming no
    // type has its read right and whole sets judged before its rows, over
    // the types the source may bring a value into that `who` is shown, and
    // its write right by the records it takes (092, 116).
    if let (Some(s), Some(t)) = (&sees, ty) {
        let decl = s.ty(t)?;
        writes::retires(s, Door::Authored, &w.ontology, decl).map_err(|_| Error::not_granted())?;
    }
    if let (Some(s), Some(r)) = (&sees, &reads) {
        match ty {
            Some(_) => readable(r, &w.ontology, ty)?,
            None => {
                let shown = shown_reach(s, &w.ontology, source)?;
                readable(r, &w.ontology, &shown)?;
            }
        }
        whole_sets(s, &w.ontology, (source, ty))?;
    }
    let window = Window::Whole;
    let mut out = settled(lake, view.as_ref(), &w.ontology, (source, ty), &window)?;
    // A record of a type `who` is not shown is passed over: neither judged
    // nor counted, so the answer does not change with whether the source
    // brought one; the report says only that the act may reach such a type
    // (116, lakelands#1892). A type named is shown, or refused above.
    let shown: Vec<&StoredRecord> = (out.taken.iter())
        .filter(|r| sees.as_ref().is_none_or(|s| s.ty(&r.ty).is_ok()))
        .collect();
    for (s, r) in sees.iter().flat_map(|s| shown.iter().map(move |r| (s, *r))) {
        let decl = s.ty(&r.ty)?;
        let held = crate::reads::answered_rows(view.as_ref(), s, decl, &[r])?[0];
        let reach = || held.then(|| r.clone()).ok_or_else(Error::not_granted);
        let at = (s, Door::Authored, &w.ontology);
        writes::judge_retire(at, decl, &r.key, reach).map_err(|_| Error::not_granted())?;
    }
    if let Some(r) = &reads {
        readable(r, &w.ontology, shown.iter().map(|t| &t.ty))?;
    }
    // So is one of those another hand shares: the act still refuses it.
    if let Some(s) = &sees {
        let seen = |n: &RecordName| match n {
            RecordName::Of { ty, .. } | RecordName::FieldOf { ty, .. } => s.ty(ty).is_ok(),
            RecordName::Unknown(_) => true,
        };
        out.lost.retain(|l| seen(&l.name));
        out.shared.retain(seen);
    }
    judged(&out, (source, ty), &window)?;
    // Stranding is judged over every live record, whoever asks: only what
    // the refusal says is cut to the asker (131).
    strands(
        view.as_ref(),
        &w.ontology,
        (source, ty, reads.as_ref()),
        &out.taken,
    )?;
    let shown_only: Vec<StoredRecord>;
    let rows = if shown.len() == out.taken.len() {
        &out.taken[..]
    } else {
        shown_only = shown.into_iter().cloned().collect();
        &shown_only[..]
    };
    let asked = (source, ty, reads.as_ref());
    let mut report = report(view.as_ref(), &w.ontology, asked, rows, out.unsearched)?;
    if let (Some(s), None) = (&sees, ty) {
        let at = (s, &w.ontology, view.as_ref());
        report.beyond_sight = preflight::beyond_sight(lake, at, source, None)?;
    }
    let through = view.position().unwrap_or(Position::GENESIS);
    // A principal's id is of the rows it is shown; the act's digest is of
    // its whole, so an id never takes a row it was not shown (116).
    report.report_id = preflight::id(through, &selected(source, ty, rows));
    let now = w.last_known_at;
    report.breaches = breaches(&w, view.as_ref(), &out.taken)?;
    // A principal is told what retiring the rows it is shown sets off; the
    // act counts its own whole (116).
    let taken = if who.is_some() {
        rows.to_vec()
    } else {
        out.taken
    };
    let (_, set_off) = retirements(lake, (&w, view.as_ref()), taken, now, false)?;
    (report.set_off, report.max_set_changes) = (set_off, lake.limits.max_set_changes);
    if let Some(s) = &reads {
        let told =
            |b: &lakelands_api::write::Breach| s.ty(&b.ty).is_ok() && writes::breach_told(s, b);
        report.breaches.retain(told);
    }
    Ok(report)
}

/// The constraints that read through a reference which retiring `purged`
/// leaves breaking, each record it takes read as not there (128).
fn breaches(
    w: &Writer,
    view: &dyn ProjectionView,
    purged: &[StoredRecord],
) -> Result<Vec<lakelands_api::write::Breach>> {
    let left: writes::Left = (purged.iter())
        .map(|r| ((r.ty.clone(), r.key.clone()), None))
        .collect();
    writes::steps_left(w, view, &left)
}

/// The drafts that retire `purged`, each with what it sets off, as the
/// system writes them, and how many memberships and firings they set off
/// across an edge; held to `max_set_changes` where `bound`.
fn retirements(
    lake: &Lake,
    (w, view): (&Writer, &dyn ProjectionView),
    purged: Vec<StoredRecord>,
    now: Timestamp,
    bound: bool,
) -> Result<(Vec<Draft>, u32)> {
    let system = lake.system("lakelands");
    let asked = writes::Asked {
        lake,
        who: &system,
        context: &WriteContext::default(),
    };
    let mut d = asked.decide(w, view, now, 0);
    d.bound = bound;
    d.retiring_as = ChangeKind::Purged;
    let mut drafts = Vec::new();
    for before in purged {
        let body = writes::retirement(&before.ty, &before.key, before.version);
        drafts.extend(d.retiring(&before, Draft::system(now, body))?);
    }
    Ok((drafts, d.pending.across as u32))
}

/// The purges the log and [`PURGED`] leave owed: every act that is not
/// whole, taken up again by the next writer's open.
pub(crate) fn owed(_lake: &Lake, view: &dyn ProjectionView) -> Result<Vec<Box<dyn Job>>> {
    let owing: Vec<Box<dyn Job>> = (purged_list(view, &Staged::default())?.into_iter())
        .filter(|(_, act)| !act.whole)
        .map(|(at, act)| {
            Box::new(Purge {
                source: act.source,
                ty: act.ty,
                report_id: None,
                window: Window::Act { at },
                scope: BTreeSet::new(),
                taken: BTreeMap::new(),
                moved: BTreeSet::new(),
                named: BTreeSet::new(),
                closes: VecDeque::new(),
                closed: false,
                lost: Vec::new(),
                shared: Vec::new(),
                report: None,
                act: Some(at),
                position: at,
                own: BTreeSet::new(),
                logged: Logged::default(),
                answer: None,
            }) as Box<dyn Job>
        })
        .collect();
    Ok(owing)
}

/// What a purge answers its caller: the report of the act, and the
/// positions it wrote, whose backed fields settle after it.
pub(crate) type Reported = Result<(PurgeReport, BTreeSet<Position>)>;

/// One purge on the road: [`preflight`]'s report repeated under `report_id`,
/// or the act of a purge that names none, or an act [`owed`] found.
pub(crate) struct Purge {
    source: SourceId,
    ty: Option<TypeName>,
    report_id: Option<String>,
    window: Window,
    /// The types the act reads: a write about a record of one of them is
    /// what the tail can move.
    scope: BTreeSet<TypeName>,
    /// The records the walk judged takeable and still to retire, in type
    /// then key order, as they stood at the walk.
    taken: BTreeMap<(TypeName, RecordKey), StoredRecord>,
    /// The keys the tail moved past the walk, read again under the writer
    /// in the first turn.
    moved: BTreeSet<(TypeName, RecordKey)>,
    /// The `made` positions of the records the report's selection held,
    /// which its digest is of: a loss of one of them stales the report.
    named: BTreeSet<Position>,
    /// The closes the act owes, in the order the walk found them.
    closes: VecDeque<EventBody>,
    /// Whether the act's closes were sought under the writer: a resume
    /// finds the source's open quarantines where the act left them.
    closed: bool,
    /// What the tail took from the walk's selection: the records the
    /// report named that went or another hand now holds or shares.
    lost: Vec<Lost>,
    /// What the source made after the report's position that another hand
    /// has come to hold: shared records of the act's own selection.
    shared: Vec<RecordName>,
    report: Option<PurgeReport>,
    /// The position of the act's first event; `None` until it is in the log.
    act: Option<Position>,
    /// The last position the act wrote.
    position: Position,
    own: BTreeSet<Position>,
    logged: Logged,
    answer: Option<tokio::sync::oneshot::Sender<Reported>>,
}

impl Job for Purge {
    /// What of the tail reaches the act: its source's writes, and every
    /// write about a record of a type it reads, which another hand's
    /// write on one of its records is.
    fn reach(&self) -> Reach {
        Reach {
            sources: vec![self.source.clone()],
            types: self.scope.iter().cloned().collect(),
            keys: BTreeSet::new(),
        }
    }

    /// The walk, off the writer: judge the selection at the view, and hold
    /// it away from the projection's own.
    fn walk(&mut self, lake: &Lake, view: &dyn ProjectionView) -> Result<()> {
        // An act the log already began, for this purge, is taken up
        // again, whatever report the caller names.
        if let Some(at) = self.owing(view)? {
            self.window = Window::Act { at };
            self.act = Some(at);
        } else if let Some(id) = &self.report_id {
            self.window = preflight::window_of(id, Act::Purge)?;
        }
        self.judge(lake, view)
    }

    /// The keys of the records the tail wrote about, which the first turn
    /// reads again under the writer and folds into the walk's selection
    /// (099, "The tail moves the keys").
    fn fold(&mut self, tail: &[Event]) -> Result<()> {
        for e in tail {
            for about in lakelands_core::feed::about(&e.body) {
                if let (Some(ty), Some(key)) = (about.ty, about.key)
                    && self.scope.contains(&ty)
                {
                    self.moved.insert((ty, key));
                }
            }
        }
        Ok(())
    }

    fn turn(&mut self, t: &Turn<'_>, w: &mut Writer) -> Result<Turned> {
        let turned = self.one_turn(t, w)?;
        // What the turn's append and the catch-up the writer took before
        // it left owed, which its caller settles.
        self.own.extend(owing_now());
        Ok(turned)
    }

    fn end(&mut self, ended: Result<()>) {
        let Some(answer) = self.answer.take() else {
            return;
        };
        let answered = self.logged.answer(ended).map(|()| {
            let report = self.report.take().expect("a whole purge has its report");
            (report, std::mem::take(&mut self.own))
        });
        let _ = answer.send(answered);
    }
}

impl Purge {
    /// An act the log began for this purge and has not ended, if there is
    /// one: the walk and the first turn both look, since a projection the
    /// writer had not caught up yet hides it from the walk.
    fn owing(&self, view: &dyn ProjectionView) -> Result<Option<Position>> {
        Ok(purged_list(view, &Staged::default())?
            .into_iter()
            .find(|(_, act)| !act.whole && act.source == self.source && act.ty == self.ty)
            .map(|(at, _)| at))
    }

    /// Judge the selection in `self.window` at `view`; the report and the
    /// records to retire follow. Off the writer, as the walk is: the
    /// ceiling over the selection is judged here, and each part is held to
    /// it as any append is.
    fn judge(&mut self, lake: &Lake, view: &dyn ProjectionView) -> Result<()> {
        let ontology = Ontology::at(view)?;
        self.scope = scope_of(&ontology, self.ty.as_ref())?;
        let out = settled(
            lake,
            view,
            &ontology,
            (&self.source, self.ty.as_ref()),
            &self.window,
        )?;
        judged(&out, (&self.source, self.ty.as_ref()), &self.window)?;
        let mut report = report(
            view,
            &ontology,
            (&self.source, self.ty.as_ref(), None),
            &out.taken,
            out.unsearched.clone(),
        )?;
        if !out.taken.is_empty() {
            // What the retirements set off across an edge, all of it, is
            // judged before anything is appended: past the ceiling the act
            // is refused whole, naming the field that crossed it.
            let reading = lake.reading(view)?;
            let now = reading.last_known_at;
            let (_, set_off) = retirements(lake, (&reading, view), out.taken.clone(), now, true)?;
            (report.set_off, report.max_set_changes) = (set_off, lake.limits.max_set_changes);
            report.breaches = breaches(&reading, view, &out.taken)?;
        }
        self.report = Some(report);
        self.taken = (out.taken.into_iter())
            .map(|r| ((r.ty.clone(), r.key.clone()), r))
            .collect();
        self.named = out.made;
        self.lost.clear();
        self.shared.clear();
        Ok(())
    }

    /// The tail past the walk's view, folded into its selection under the
    /// writer: the keys it wrote are read again as they stand. What the
    /// source made since is taken in; a record the report named that went,
    /// or that another hand now holds, stales the report; one the source
    /// made after it and another hand now holds is shared.
    fn see_the_tail(
        &mut self,
        lake: &Lake,
        view: &dyn ProjectionView,
        ontology: &Ontology,
    ) -> Result<()> {
        for (ty, key) in std::mem::take(&mut self.moved) {
            let before = self.taken.remove(&(ty.clone(), key.clone()));
            let live = view.get(&ty, &key)?;
            let named = match (&self.window, &before) {
                (Window::Report { .. }, Some(b)) => self.named.contains(&b.made).then_some(b.made),
                _ => None,
            };
            let Some(live) = live else {
                // Gone since the walk. One the report named has gone, so
                // the report is stale; what a hand made at the key since
                // is nothing to the act.
                if named.is_some() {
                    self.lost.extend(before.as_ref().map(Lost::of));
                }
                continue;
            };
            if let (Some(made), Some(b)) = (named, &before)
                && live.made != made
            {
                // The record the report named went, and a new one stands
                // at its key.
                self.lost.push(Lost::of(b));
                continue;
            }
            let decl = ontology.ty(&ty)?;
            let set = std::slice::from_ref(&self.source);
            let takeable = brought_by(&live, &self.source)
                && !co_owned(decl, &live, set)
                && (made_by(lake, std::slice::from_ref(&&live), set)?.contains(&live.made));
            let inside = match &self.window {
                Window::Act { at } => live.made < *at,
                Window::Whole | Window::Report { .. } => true,
            };
            if !inside {
                // Past an act's first event: not what the act takes up.
                continue;
            }
            if takeable {
                self.taken.insert((ty, key), live);
                continue;
            }
            let ours = before.is_some() || brought_by(&live, &self.source);
            if !ours {
                continue;
            }
            match &self.window {
                Window::Whole => self.lost.push(Lost::of(&live)),
                Window::Report { .. } if named.is_some() => self.lost.push(Lost::of(&live)),
                Window::Report { .. } => {
                    let name = RecordName::Of {
                        ty: live.ty.clone(),
                        key: live.key.clone(),
                    };
                    self.shared.push(name);
                }
                Window::Act { .. } => {}
            }
        }
        Ok(())
    }

    /// The refusal the tail's losses and shares owe, before anything is
    /// appended.
    fn refuse(&self) -> Result<()> {
        match &self.window {
            Window::Report { .. } => {
                if !self.lost.is_empty() {
                    return Err(Act::Purge.stale());
                }
                if self.shared.is_empty() {
                    Ok(())
                } else {
                    shared(&self.source, self.ty.as_ref(), self.shared.clone())
                }
            }
            Window::Whole if !self.lost.is_empty() || !self.shared.is_empty() => {
                let mut first: Vec<RecordName> =
                    (self.lost.iter().map(|l| l.name.clone())).collect();
                first.extend(self.shared.iter().cloned());
                shared(&self.source, self.ty.as_ref(), first)
            }
            Window::Whole | Window::Act { .. } => Ok(()),
        }
    }

    /// One part of the act, by the rule a removal's parts share with it
    /// ([`crate::parts::part`]).
    fn part(
        &mut self,
        lake: &Lake,
        (w, view): (&Writer, &dyn ProjectionView),
        now: Timestamp,
        room: usize,
    ) -> Result<(Vec<Draft>, bool)> {
        let act = self.act.expect("a part follows the act's beginning");
        let held = (&mut self.closes, &mut self.taken);
        let kind = (ChangeKind::Purged, act);
        crate::parts::part(lake, (w, view), now, room, Vec::new(), held, kind)
    }

    /// One turn beside the writer, as [`Job::turn`] describes: the act's
    /// beginning, a part of its retirements, or its end.
    fn one_turn(&mut self, t: &Turn<'_>, w: &mut Writer) -> Result<Turned> {
        let lake = t;
        let view = lake.engine.view(None)?;
        // The writer's catch-up may have left the projection holding an act
        // the walk off it did not see: take that act up before beginning
        // another.
        if self.act.is_none()
            && let Some(at) = self.owing(view.as_ref())?
        {
            self.window = Window::Act { at };
            self.act = Some(at);
            self.judge(lake, view.as_ref())?;
        }
        if self.act.is_none() {
            // The first turn: fold the tail the walk did not see into its
            // selection, judge what it moved, and append the act's
            // beginning. A purge that takes nothing appends nothing.
            self.see_the_tail(lake, view.as_ref(), &w.ontology)?;
            self.refuse()?;
            // What strands is judged here alone, at the head under the
            // writer, not in the walk: a reference written since the
            // report or the walk refuses the act, not stales it (131).
            let taken: Vec<StoredRecord> = self.taken.values().cloned().collect();
            let asked = (&self.source, self.ty.as_ref(), None);
            strands(view.as_ref(), &w.ontology, asked, &taken)?;
            let now = lake.clock(w);
            let (shut, _) = closes(view.as_ref(), &self.source, self.ty.as_ref())?;
            self.closes.extend(shut);
            self.closed = true;
            if self.taken.is_empty() && self.closes.is_empty() {
                // Nothing to retire and nothing to close: nothing to
                // append, and the report stands at the head.
                let mut report = self.report.take().expect("the walk made the report");
                report.position = view.position().unwrap_or(Position::GENESIS);
                self.report = Some(report);
                return Ok(Turned::Whole);
            }
            let room = usize::try_from(lake.limits.part_events.max(1)).unwrap_or(usize::MAX);
            let act = writes::position_after(w, 0);
            let mut drafts = vec![Draft::system(
                now,
                EventBody::SourcePurged {
                    source: self.source.clone(),
                    ty: self.ty.clone(),
                },
            )];
            let fit = crate::parts::take_closes(&mut self.closes, room);
            drafts.extend(fit.into_iter().map(|c| Draft::system(now, c)));
            let ends = self.taken.is_empty() && self.closes.is_empty();
            let whole = ends && drafts.len() < room;
            if whole {
                drafts.push(Draft::system(now, EventBody::ActWhole { act }));
            }
            drop(view);
            self.logged.append(lake, w, drafts)?;
            self.position = w.tip.as_ref().map_or(Position::GENESIS, |t| t.0);
            self.act = Some(act);
            if whole {
                let mut report = self.report.take().expect("the walk made the report");
                report.position = self.position;
                self.report = Some(report);
                return Ok(Turned::Whole);
            }
            return Ok(Turned::More);
        }
        // Another job of the same lake may have finished the act while this
        // one waited: then it appends nothing.
        if let Some(at) = self.act
            && purged_list(view.as_ref(), &Staged::default())?
                .get(&at)
                .is_some_and(|act| act.whole)
        {
            let mut report = self.report.take().expect("a whole purge has its report");
            report.position = view.position().unwrap_or(Position::GENESIS);
            self.report = Some(report);
            self.taken.clear();
            return Ok(Turned::Whole);
        }
        // An act taken up again — owed in the log, or handed over by the
        // writer's catch-up — closes what its source still has open: its
        // first append carried only the closes that fit, and a writer that
        // stopped took the rest with it.
        if !self.closed {
            let (shut, _) = closes(view.as_ref(), &self.source, self.ty.as_ref())?;
            self.closes.extend(shut);
            self.closed = true;
        }
        // The part in hand: the closes still owed and the selection's next
        // records, read again as the part takes them, in one append of at
        // most `part_events`.
        let now = lake.clock(w);
        let room = usize::try_from(lake.limits.part_events.max(1)).unwrap_or(usize::MAX);
        let (drafts, whole) = self.part(lake, (w, view.as_ref()), now, room)?;
        drop(view);
        self.logged.append(lake, w, drafts)?;
        self.position = w.tip.as_ref().map_or(Position::GENESIS, |t| t.0);
        if whole {
            let mut report = self.report.take().expect("an act's part has its report");
            report.position = self.position;
            self.report = Some(report);
            return Ok(Turned::Whole);
        }
        Ok(Turned::More)
    }
}

/// Send a purge of `source`, of `ty` alone where one is named, along the
/// lake's road, answering `answer` where the caller waits: the store's
/// door, which holds no writer lock while the act runs.
pub(crate) fn start(
    lake: &std::sync::Arc<Lake>,
    source: SourceId,
    ty: Option<TypeName>,
    report_id: Option<String>,
    answer: Option<tokio::sync::oneshot::Sender<Reported>>,
) {
    let job = Purge {
        source,
        ty,
        report_id,
        window: Window::Whole,
        scope: BTreeSet::new(),
        taken: BTreeMap::new(),
        moved: BTreeSet::new(),
        named: BTreeSet::new(),
        closes: VecDeque::new(),
        closed: false,
        lost: Vec::new(),
        shared: Vec::new(),
        report: None,
        act: None,
        position: Position::GENESIS,
        own: BTreeSet::new(),
        logged: Logged::default(),
        answer,
    };
    crate::road::send(lake, Box::new(job));
}
