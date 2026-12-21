//! A view the fold keeps (lakelands#575): its records are records in the
//! projection, one for each group, put by the fold under a name of the
//! store's own that no type can bear, and a read of the view answers
//! them where the view's state says they are the computation's own. A
//! kept record is exactly what the read would compute, or the state says
//! at that position that it is not, and the read computes.

use std::collections::{BTreeMap, BTreeSet};

use std::ops::Bound::{Excluded, Included, Unbounded};
use std::rc::Rc;

use lakelands_api::canonical::hex;
use lakelands_api::engine::{Declared, ProjectionStore, ProjectionView};
use lakelands_api::event::{Event, EventBody};
use lakelands_api::expr::{Condition, Expr, zone};
use lakelands_api::ontology::{Measure, TypeDecl, ViewDecl};
use lakelands_api::record::{StoredRecord, Value};
use lakelands_api::seam::{SETTING_TYPE, VIEW_KEPT_SETTING as SETTING, kept_name, order_name};
use lakelands_api::write::{Declaration, ObjectSetDecl};
use lakelands_api::{FieldName, Position, RecordKey, Result, Timestamp, TypeName};
use lakelands_core::engines::declaration_key;
use lakelands_core::expr::aggregate::{Entry, Folds, Grouping, Keeping, KeptFolds, Row, key_value};
use lakelands_core::expr::{self, Place};
use serde::{Deserialize, Serialize};

use crate::declare::condition;
use crate::lake::Staged;
use crate::ontology::Ontology;

/// The seam name a kept view's state is recorded under, one output for
/// each view: the store's own, which no seam records under.
pub(crate) const KEPT: &str = "sys:kept";

/// The field of a kept record that holds its folds, for each face, and
/// the whole face's fields where they differ from the record's own, or
/// that the whole face has none. An object, so the engines keep no text
/// row for it; never answered.
pub(crate) const FOLDS: &str = "sys:folds";

/// The field that marks a kept record whose whole face reads otherwise
/// than its own fields: a text, so the lookup finds the members of a view
/// over this one that a group has on the whole face alone.
pub(crate) const DIFFERS: &str = "sys:differs";

/// The member of [`FOLDS`] that holds the whole face's fields.
pub(crate) const WHOLE: &str = "whole";

/// The member of [`FOLDS`] that says the group is on the open face alone.
pub(crate) const ALONE: &str = "alone";

/// The member of [`FOLDS`] that says a stranded group has no member on
/// either face: its record holds the mark alone, and no reader is shown it.
const BARE: &str = "bare";

/// The entries of one view's orders as a transaction leaves them, by key:
/// an entry's JSON text, none for one ended. Each extreme of each source
/// has an order for each group, whose entries begin [`within`]; after
/// that, a member's place in it and its key. On the open face every
/// member has an entry under `o`. On the whole face a member has one under
/// `w`, unless its `o` entry is the same: a source's record is the same
/// member on both faces but where it is restricted, and a view's record
/// may read otherwise on its whole face, so it has both. Where the
/// transaction ended the name as a whole, the engine's entries are not
/// read, and these are all it holds.
#[derive(Default)]
pub(crate) struct Orders {
    ended: bool,
    entries: Entries,
}

/// Entries by key: an entry's JSON text, none for one ended.
type Entries = BTreeMap<Box<str>, Option<Box<str>>>;

/// Where the entries of the `j`th call of the source `i` begin, for the
/// group at `group` and one face's letter: its key's digest, so that an
/// entry's key is short whatever the group's is.
fn within(i: usize, j: usize, group: &RecordKey, letter: char) -> String {
    format!("{i}.{j}.{}.{letter}.", digest(group))
}

/// The part of an entry's key that names its group.
fn digest(group: &RecordKey) -> String {
    let digest = crate::backed::digest(&Value::from(group.as_str())).0;
    digest[..32].to_owned()
}

/// A view the fold is building, a part at a time
/// (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Building {
    /// The key of the last record folded, for each of the view's sources
    /// in the order they are declared: none for a source no part has
    /// reached.
    pub cursors: Vec<Option<RecordKey>>,
}

/// What the store records of a kept view at a position: counters, and
/// nothing that grows with the view.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    /// Whether the view's records are whole: made, and brought up to date
    /// by every event since.
    pub whole: bool,
    /// The build the view's records are being made by, if one is: its
    /// sources' cursors. A read computes the view until the build's
    /// `Keep`, as it does for a view no fold keeps ([`State::whole`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building: Option<Building>,
    /// The view's setting was taken back: its kept records stay until the
    /// chunks that clear them, a key range a turn, and no read looks at
    /// them meanwhile. A setting set again cancels what is left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropping: bool,
    /// The groups that are not exact, on the open face and on the whole
    /// one: a measure that fails, a sum outside what is exact, a member
    /// that does not fold.
    pub not_exact: [u64; 2],
    /// The groups whose whole face reads otherwise than their open one,
    /// a bare stranded group among them: no face shows its record.
    pub differ: u64,
    /// The groups stranded on the open face and on the whole one: a
    /// version of a member a thinning took was a member there
    /// (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`).
    #[serde(default, skip_serializing_if = "none_stranded")]
    pub stranded: [u64; 2],
    /// The copy of the time-zone database that cut the view's records,
    /// for a view whose expressions cut a zone's local calendar
    /// ([`zone::copy`]): a writer that opens the lake under another copy
    /// folds the view again, and until then no read takes its records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tzdb: Option<String>,
}

fn none_stranded(n: &[u64; 2]) -> bool {
    *n == [0, 0]
}

impl State {
    /// Whether the fold's records were cut under a copy of the time-zone
    /// database other than the binary's, so that none of them is read. A
    /// build that names no copy cannot be shown to hold the one recorded,
    /// so it reads them as cut elsewhere too.
    pub(crate) fn cut_elsewhere(&self) -> bool {
        self.tzdb
            .as_deref()
            .is_some_and(|c| !zone::named() || c != zone::copy())
    }
}

/// The state of `view` at the position `at` reads, if the fold kept one.
pub(crate) fn state(at: &dyn ProjectionView, view: &TypeName) -> Result<Option<State>> {
    let input = crate::backed::digest(&Value::from(view.as_str()));
    let recorded = at.output(KEPT, &input)?.map(|(_, v)| v);
    Ok(recorded.and_then(|s| serde_json::from_value(s).ok()))
}

/// A kept record as the view's own, for a reader of the open face or, when
/// `whole`, of the whole one: under the view's name, without what the
/// store keeps beside the group's fields. None for the whole face's reader
/// where the group is on the open face alone.
pub(crate) fn shown(mut r: StoredRecord, view: &TypeName, whole: bool) -> Option<StoredRecord> {
    let folds = r.fields.remove(FOLDS);
    r.fields.remove(DIFFERS);
    if folds.as_ref().and_then(|f| f.get(BARE)) == Some(&Value::Bool(true)) {
        return None;
    }
    let folds = folds.as_ref().filter(|_| whole);
    if folds.and_then(|f| f.get(ALONE)) == Some(&Value::Bool(true)) {
        return None;
    }
    let face = folds.and_then(|f| f.get(WHOLE));
    if let Some(fields) = face.and_then(|f| serde_json::from_value(f.clone()).ok()) {
        r.fields = fields;
    }
    (r.ty, r.restricted) = (view.clone(), false);
    Some(r)
}

/// [`shown`] to a reader: a stranded group's record says so on the
/// reader's face, and names the copy of the time-zone database that cut
/// it where a make carried it under another (lakelands#1746).
pub(crate) fn told(r: StoredRecord, view: &TypeName, whole: bool) -> Option<StoredRecord> {
    let mark = mark(&r, usize::from(whole));
    let mut r = shown(r, view, whole)?;
    if let Some(cut) = mark {
        let marked = cut.map_or(Value::Bool(true), Value::String);
        r.fields
            .insert(lakelands_api::seam::STRANDED.into(), marked);
    }
    Some(r)
}

/// Whether the kept record `r` is stranded on `face`, and if so the copy
/// of the time-zone database a make carried it under, where one did.
pub(crate) fn mark(r: &StoredRecord, face: usize) -> Option<Option<String>> {
    let c = carried(r);
    c.stranded[face].then_some(c.cut)
}

/// One source of a kept view as the fold reads it: its own or a merged
/// one, with its `where`, its grouping and the calls its measures make.
struct Src {
    ty: TypeName,
    /// Whether the source is itself a view: its members are its kept
    /// records.
    view: bool,
    filter: Option<Expr>,
    /// What each of the view's group values is of a member: its field's
    /// value, or a term's over it, as the computation groups.
    group_by: Vec<(FieldName, Option<Expr>)>,
    measures: Vec<(FieldName, Expr)>,
    keeping: Keeping,
}

/// A view as the fold keeps it under the declarations in force.
struct Kept {
    /// The view's declaration, keyed by its group fields: the one key
    /// rule makes a group's key from its values.
    decl: TypeDecl,
    /// Its own source first, then the merged ones as declared.
    sources: Vec<Src>,
    /// The settings its expressions name, each by a text: a declared
    /// expression names one no other way.
    settings: BTreeSet<String>,
    /// Whether an expression of it cuts a zone's local calendar.
    zoned: bool,
}

impl Kept {
    /// `decl` as the fold would keep it; none for what is no view, or
    /// one `keepable` refuses.
    fn of(o: &Ontology, decl: &TypeDecl) -> Option<Kept> {
        let v = decl.view.as_deref()?;
        lakelands_api::expr::keepable(v, |t| o.ty(t).ok()).ok()?;
        let mut settings = BTreeSet::new();
        let mut source = |ty: &TypeName, filter: Option<&Condition>, by: Vec<_>, m: &[Measure]| {
            let filter = filter.map(|w| condition(w, Place::View, &[]));
            let filter = filter.transpose().ok()?;
            let measured =
                |m: &Measure| Ok((m.name.clone(), condition(&m.expr, Place::Group, &[])?));
            let measures: Result<Vec<(FieldName, Expr)>> = m.iter().map(measured).collect();
            let measures = measures.ok()?;
            let read = filter.iter().chain(measures.iter().map(|(_, e)| e));
            read.for_each(|e| lakelands_core::derive::settings(e, &mut settings));
            Some(Src {
                ty: ty.clone(),
                view: o.ty(ty).is_ok_and(|t| t.view.is_some()),
                filter,
                group_by: by,
                keeping: Keeping::of(&measures).over(o.ty(ty).ok()),
                measures,
            })
        };
        let by = lakelands_core::expr::aggregate::group_keys(&v.group_by).ok()?;
        let own = source(&v.source, v.r#where.as_ref(), by, &v.measures)?;
        let mut sources = vec![own];
        for m in &v.merge {
            let by = m.group_by.iter().map(|f| (f.clone(), None)).collect();
            let merged = source(&m.source, m.r#where.as_ref(), by, &m.measures)?;
            sources.push(merged);
        }
        let key = v.group_names();
        let decl = TypeDecl {
            key,
            ..decl.clone()
        };
        let zoned = sources.iter().any(|s| {
            let terms = s.group_by.iter().filter_map(|(_, t)| t.as_ref());
            let exprs = s.filter.iter().chain(s.measures.iter().map(|(_, e)| e));
            exprs.chain(terms).any(Expr::zoned)
        });
        Some(Kept {
            decl,
            sources,
            settings,
            zoned,
        })
    }

    fn view(&self) -> &ViewDecl {
        self.decl.view.as_deref().expect("a kept view is a view")
    }

    /// The key of the group with the values `by`, under the view's own
    /// group fields: the reserved one for a view without any, none for a
    /// null value or for values the key rule makes no key from, as the
    /// computation has it.
    fn key(&self, by: &Row) -> Option<RecordKey> {
        if self.view().group_by.is_empty() {
            return Some(RecordKey::from(lakelands_api::key::UNGROUPED));
        }
        lakelands_api::key::record_key(&self.decl, by)
    }
}

/// Whether the computation of the view `decl` names a setting, kept as
/// the fold would keep it.
pub(crate) fn names_settings(o: &Ontology, decl: &TypeDecl) -> bool {
    Kept::of(o, decl).is_some_and(|k| !k.settings.is_empty())
}

/// The settings the computation of the view `decl` names, kept as the
/// fold would keep it.
pub(crate) fn settings_read(o: &Ontology, decl: &TypeDecl) -> BTreeSet<String> {
    Kept::of(o, decl).map(|k| k.settings).unwrap_or_default()
}

/// Whether the fold would keep the view `decl` under `o`.
pub(crate) fn keeps(o: &Ontology, decl: &TypeDecl) -> bool {
    Kept::of(o, decl).is_some()
}

/// The views `settings` asks to keep that hold a stranded group at the
/// head of `view`.
pub(crate) fn stranded(
    view: &dyn ProjectionView,
    settings: &BTreeMap<String, Value>,
) -> Result<Vec<TypeName>> {
    let mut out = Vec::new();
    for name in asking(settings).map(TypeName::from) {
        if state(view, &name)?.is_some_and(|s| s.stranded != [0, 0]) {
            out.push(name);
        }
    }
    Ok(out)
}

/// The keys the view `decl`, kept as the fold would keep it, reads as
/// `setting('<key>')`, without a date.
pub(crate) fn undated(o: &Ontology, decl: &TypeDecl) -> BTreeSet<String> {
    let Some(k) = Kept::of(o, decl) else {
        return BTreeSet::new();
    };
    let read = k.sources.iter();
    let read = read.flat_map(|s| s.filter.iter().chain(s.measures.iter().map(|(_, e)| e)));
    read.flat_map(|e| e.settings_read(false))
        .map(str::to_owned)
        .collect()
}

/// The first view `settings` keeps, then the first set of `o` decided at
/// the write, that reads `key` without a date: what holds what it decided
/// until a write moves it, so a period's start would make it drift
/// (`docs/decisions/090-a-setting-value-may-hold-from-a-date.md`).
pub(crate) fn reading_undated(
    o: &Ontology,
    settings: &BTreeMap<String, Value>,
    key: &str,
) -> Option<String> {
    let kept = asking(settings)
        .filter(|v| lakelands_api::seam::view_kept(settings.get(&format!("{SETTING}{v}"))));
    let mut views = kept.filter_map(|v| o.ty(&TypeName::from(v)).ok());
    if let Some(v) = views.find(|d| undated(o, d).contains(key)) {
        return Some(v.name.to_string());
    }
    let mut sets = o.object_sets.values().map(|e| &e.decl);
    sets.find(|s| set_undated(o, s).contains(key))
        .map(|s| s.name.clone())
}

/// The keys the set `s` reads without a date, where it is decided at the
/// write; none where it is decided at the read.
pub(crate) fn set_undated(o: &Ontology, s: &ObjectSetDecl) -> BTreeSet<String> {
    let filter = crate::declare::set_filter(&|n| o.set(n), s, &[]).ok();
    let filter = filter.filter(|_| !s.at_read());
    let read = filter.iter().flat_map(|e| e.settings_read(false));
    read.map(str::to_owned).collect()
}

/// What a kept record carries beside its group's fields, in [`FOLDS`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Carried {
    /// The open face's folds, one for each source.
    open: Vec<KeptFolds>,
    /// The whole face's, where a restricted member makes them differ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    all: Option<Vec<KeptFolds>>,
    /// Whether the open face and the whole one are not exact.
    #[serde(default)]
    flagged: [bool; 2],
    /// The whole face's fields, where both faces have a record and they
    /// differ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    whole: Option<Row>,
    /// Whether the group is on the open face alone: a member of a source
    /// that is a view can be one there and none on the whole face, where
    /// its `where` reads another record of the same group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    alone: bool,
    /// Whether the group is stranded on the open face and on the whole one.
    #[serde(default, skip_serializing_if = "is_unmarked")]
    stranded: [bool; 2],
    /// Whether the group is stranded and has no member on either face.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bare: bool,
    /// The copy of the time-zone database a stranded group was cut under,
    /// where a make under another copy carried it: its members are gone
    /// to cut again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cut: Option<String>,
}

fn is_unmarked(marks: &[bool; 2]) -> bool {
    *marks == [false; 2]
}

impl Carried {
    /// Whether the whole face reads the group otherwise than the open one,
    /// or the group is bare: its record is held for its mark alone.
    fn differs(&self) -> bool {
        self.whole.is_some() || self.alone || self.bare
    }
}

/// One group of a kept view while a transaction works on it.
struct Group {
    by: Row,
    /// The folds of the open face and of the whole one, each one for each
    /// source.
    folds: [Vec<KeptFolds>; 2],
    /// The group's record as the transaction found it or last put it.
    stored: Option<StoredRecord>,
    /// Whether it is stranded on each face: the mark stays.
    stranded: [bool; 2],
    /// The copy it was cut under, where a make under another carried it.
    cut: Option<String>,
}

/// One kept view while a transaction works on it.
struct Work {
    kept: Kept,
    /// The entries the event's notes ended or put, written at its flush.
    entries: Entries,
    state: State,
    groups: BTreeMap<RecordKey, Group>,
    touched: BTreeSet<RecordKey>,
    /// The groups a make carried from the view it ended, whose members
    /// the make does not note again.
    carried: BTreeSet<RecordKey>,
}

/// The stranded groups' records of a view an event ends, and their order
/// entries, carried into the view it makes again.
#[derive(Default)]
struct Carry {
    records: Vec<StoredRecord>,
    entries: Vec<(String, String)>,
}

/// What a transaction holds of the views the lake keeps: each view named
/// by a `view_kept.` setting whose state says its records are whole.
#[derive(Default)]
pub(crate) struct Views {
    /// The views the transaction has looked at, kept or not, and the
    /// types whose readers it has looked at: a view is read in when a
    /// record it reads is written, and all of them at a setting's write
    /// or a declaration. What an append does not write costs it nothing.
    looked: BTreeSet<TypeName>,
    noted: BTreeSet<TypeName>,
    views: BTreeMap<TypeName, Work>,
    /// Views whose state says whole and that the lake would not keep as
    /// it stands: ended by the first event the transaction settles.
    orphans: Vec<TypeName>,
    /// The groups put or ended, where the write path asks ([`step`]).
    moved: Option<Moved>,
    /// What the views an event ended carry into their make, by view.
    carry: BTreeMap<TypeName, Carry>,
}

/// The groups of kept views a run of the hooks put or ended, by view.
pub(crate) type Moved = BTreeSet<(TypeName, RecordKey)>;

/// What a run of the hooks in the write path overwrote in its [`Staged`],
/// oldest first: put back where its write is refused, so that the next
/// write runs over the writes accepted before it (lakelands#1185).
#[derive(Default)]
pub(crate) struct Undo(Vec<Undone>);

/// One thing overwritten, as it was: none where there was nothing.
enum Undone {
    Record((TypeName, RecordKey), Option<StoredRecord>),
    Output(
        (String, lakelands_api::event::Digest),
        Option<Vec<(Position, Value)>>,
    ),
    Orders(TypeName, Option<Orders>),
    Entry(TypeName, Box<str>, Option<Option<Box<str>>>),
}

impl Undo {
    /// The record at `at` was `was` before the run put one there.
    pub(crate) fn record(&mut self, at: (TypeName, RecordKey), was: Option<StoredRecord>) {
        self.0.push(Undone::Record(at, was));
    }

    /// How many things it holds.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }
}

/// Whether the group at `key` of `view` was flagged, or is flagged, as not
/// exact on the whole face (049), where a measure that fails is among it,
/// after the run since `staged`'s undo began. A flag that stays says not
/// whether the failure it stands for cleared, which a read of the face
/// answers from the members, so a group flagged at either end is decided
/// again, with every group of the sets' views that read it.
pub(crate) fn reflagged(
    at: &At<'_>,
    staged: &Staged,
    (view, key): (&TypeName, &RecordKey),
) -> Result<bool> {
    let place = (kept_name(view), key.clone());
    let Some(was) = was(at, staged, &place)? else {
        return Ok(false);
    };
    let flagged = |r: Option<&StoredRecord>| {
        r.filter(|r| !r.is_ended())
            .is_some_and(|r| carried(r).flagged[1])
    };
    Ok(flagged(was.as_ref()) || flagged(staged.records.get(&place)))
}

/// The record the run since `staged`'s undo began found at `place`
/// before it put one there; `None` where it put none there.
fn was(
    at: &At<'_>,
    staged: &Staged,
    place: &(TypeName, RecordKey),
) -> Result<Option<Option<StoredRecord>>> {
    let Some(Undo(done)) = &staged.undo else {
        return Ok(None);
    };
    let first = done.iter().find_map(|u| match u {
        Undone::Record(p, was) if p == place => Some(was),
        _ => None,
    });
    Ok(match first {
        None => None,
        Some(Some(r)) => Some(Some(r.clone())),
        Some(None) => Some(staged.before(at.view, &place.0, &place.1)?),
    })
}

/// The group at `key` of `view` as the run since `staged`'s undo began
/// found it: whether it had a record on the whole face, and that face,
/// which a trigger on the view reads as the row before (lakelands#1185).
/// The face is none where the fold had flagged the group as not exact, or
/// where a view it reads through holds such a group (049): a read
/// computes that face from members the run has moved since.
pub(crate) fn before(
    at: &At<'_>,
    staged: &Staged,
    (view, key): (&TypeName, &RecordKey),
) -> Result<(bool, Option<StoredRecord>)> {
    let place = (kept_name(view), key.clone());
    let was = match was(at, staged, &place)? {
        Some(was) => was,
        None => staged.record(at.view, &place.0, key)?,
    };
    let Some(was) = was.filter(|r| !r.is_ended()) else {
        return Ok((false, None));
    };
    let flagged = carried(&was).flagged[1];
    let Some(face) = shown(was, view, true) else {
        return Ok((false, None));
    };
    let kept = (at.ontology.ty(view).ok()).and_then(|d| Kept::of(at.ontology, d));
    let below = match &kept {
        Some(kept) => inexact_below(at, staged, kept)?,
        None => false,
    };
    Ok((true, (!flagged && !below).then_some(face)))
}

/// Put back what the run since `staged`'s undo began overwrote, newest
/// first, and keep no more. The views as the run worked on them go too: each is read again
/// from what stays, on first use, as the next transaction reads it.
pub(crate) fn undo(staged: &mut Staged) {
    undo_to(staged, 0);
    staged.undo = None;
}

/// [`undo`], of what the run overwrote after its first `from` entries;
/// the undo stays open.
pub(crate) fn undo_to(staged: &mut Staged, from: usize) {
    let Some(Undo(done)) = staged.undo.as_mut() else {
        return;
    };
    for undone in done.split_off(from).into_iter().rev() {
        match undone {
            Undone::Record(at, Some(r)) => drop(staged.records.insert(at, r)),
            Undone::Record(at, None) => drop(staged.records.remove(&at)),
            Undone::Output(at, Some(o)) => drop(staged.outputs.insert(at, o)),
            Undone::Output(at, None) => drop(staged.outputs.remove(&at)),
            Undone::Orders(name, Some(o)) => drop(staged.orders.insert(name, o)),
            Undone::Orders(name, None) => drop(staged.orders.remove(&name)),
            Undone::Entry(name, key, was) => {
                let orders = staged.orders.get_mut(&name).expect("an entry's orders");
                match was {
                    Some(e) => orders.entries.insert(key, e),
                    None => orders.entries.remove(&key),
                };
            }
        }
    }
    staged.kept = Views::default();
}

/// What the fold's hooks are handed: the transaction's view of the
/// projection, the projection it writes, and the lake at the event. The
/// write path runs the hooks over no projection ([`step`]): what they put
/// is held in its [`Staged`] alone.
pub(crate) struct At<'a> {
    pub view: &'a dyn ProjectionView,
    pub projection: Option<&'a dyn ProjectionStore>,
    pub ontology: &'a Ontology,
    pub settings: &'a BTreeMap<String, Value>,
}

/// A member of one source on one face: its group's key and values, and the
/// key, the fields and the provenance it is folded with, a view's record
/// with none.
struct Member {
    group: RecordKey,
    by: Row,
    key: RecordKey,
    fields: Row,
    meta: Option<BTreeMap<FieldName, lakelands_api::FieldMeta>>,
}

impl Member {
    fn keyed(&self) -> (&RecordKey, lakelands_core::expr::aggregate::Member<'_>) {
        (&self.key, (&self.fields, self.meta.as_ref()))
    }
}

impl At<'_> {
    /// The state of `ty` as the transaction leaves it so far.
    fn state(&self, staged: &Staged, ty: &TypeName) -> Result<State> {
        let input = crate::backed::digest(&Value::from(ty.as_str()));
        let held = staged.outputs.get(&(KEPT.to_owned(), input));
        let held = held.and_then(|all| all.last());
        let state = held.and_then(|(_, s)| serde_json::from_value(s.clone()).ok());
        Ok(match state {
            Some(state) => state,
            None => staged.kept_state(self.view, ty)?.unwrap_or_default(),
        })
    }

    /// Put `r` into the projection, where there is one.
    fn put(&self, r: &StoredRecord) -> Result<()> {
        self.projection.map_or(Ok(()), |p| p.put_record(r))
    }

    /// Put (or, with none, delete) an entry of the order `name` into the
    /// projection, where there is one.
    fn put_order(&self, name: &TypeName, key: &RecordKey, entry: Option<&[u8]>) -> Result<()> {
        self.projection
            .map_or(Ok(()), |p| p.put_order(name, key, entry))
    }

    /// End every entry of the order `name` in the projection, where there
    /// is one.
    fn end_order(&self, name: &TypeName) -> Result<()> {
        self.projection.map_or(Ok(()), |p| p.end_order(name))
    }

    /// Record `state` for `ty` at `at`.
    fn put_state(
        &self,
        staged: &mut Staged,
        ty: &TypeName,
        state: &State,
        at: Position,
    ) -> Result<()> {
        let input = crate::backed::digest(&Value::from(ty.as_str()));
        let state = serde_json::json!(state);
        if let Some(p) = self.projection {
            p.put_output(KEPT, &input, &state, at)?;
        }
        let key = (KEPT.to_owned(), input);
        let was = (staged.outputs).insert(key.clone(), vec![(at, state)]);
        if let Some(undo) = &mut staged.undo {
            undo.0.push(Undone::Output(key, was));
        }
        Ok(())
    }

    /// Whether `r`, a record of the source `src`, is a member on `face`,
    /// and of which group: live, on the open face unrestricted, its
    /// `where` holding. A source that is a view gives its kept record's
    /// face as it stands: where that face is not exact the inner view's
    /// state says so, and a read through it computes.
    fn member(&self, kept: &Kept, src: &Src, r: &StoredRecord, face: usize) -> Option<Member> {
        if r.retired || (face == 0 && r.restricted) {
            return None;
        }
        let (fields, meta) = match src.view {
            false => (r.fields.clone(), Some(&r.meta)),
            true => (shown(r.clone(), &src.ty, face == 1)?.fields, None),
        };
        let decl = self.ontology.ty(&src.ty).ok();
        let filter = src.filter.as_ref();
        if !filter.is_none_or(|w| crate::reads::holds(w, &fields, meta, self.settings, EPOCH, decl))
        {
            return None;
        }
        let value = |k| key_value(k, (&fields, meta), Some(self.settings), EPOCH, decl);
        let own = &kept.decl.key;
        let by: Row = (own.iter().zip(&src.group_by))
            .map(|(to, from)| (to.clone(), value(from)))
            .collect();
        Some(Member {
            group: kept.key(&by)?,
            by,
            key: r.key.clone(),
            fields,
            meta: meta.cloned(),
        })
    }
}

/// The clock a kept view's expressions are handed: none reads it.
const EPOCH: Timestamp = Timestamp(0);

/// What a kept record carries; nothing for a record without it.
fn carried(r: &StoredRecord) -> Carried {
    let held = r.fields.get(FOLDS).cloned();
    held.and_then(|c| serde_json::from_value(c).ok())
        .unwrap_or_default()
}

/// The group at `key` of the view `kept`, read from its record on first
/// use and marked as touched.
fn group<'g>(
    (groups, touched): (&'g mut BTreeMap<RecordKey, Group>, &mut BTreeSet<RecordKey>),
    kept: &Kept,
    (at, staged): (&At<'_>, &Staged),
    key: &RecordKey,
    by: &Row,
) -> Result<&'g mut Group> {
    if !groups.contains_key(key) {
        let stored = staged.record(at.view, &kept_name(&kept.decl.name), key)?;
        let stored = stored.filter(|r| !r.is_ended());
        let carried = stored.as_ref().map(carried).unwrap_or_default();
        let none = || {
            kept.sources
                .iter()
                .map(|s| s.keeping.none())
                .collect::<Vec<_>>()
        };
        let lined = |folds: Vec<KeptFolds>| match folds.len() == kept.sources.len() {
            true => folds,
            false => none(),
        };
        let open = lined(carried.open);
        let all = carried.all.map_or_else(|| open.clone(), lined);
        let group = Group {
            by: by.clone(),
            folds: [open, all],
            stored,
            stranded: carried.stranded,
            cut: carried.cut,
        };
        groups.insert(key.clone(), group);
    }
    touched.insert(key.clone());
    Ok(groups.get_mut(key).expect("the group was put"))
}

impl Work {
    /// Whether a build of the view has not reached `r`, a record of the
    /// source `i`: a record whose key the build's cursor has not passed is
    /// the build's to fold, and nothing is counted for it here.
    fn unreached(&self, i: usize, r: Option<&StoredRecord>) -> bool {
        let Some(building) = &self.state.building else {
            return false;
        };
        let Some(r) = r else {
            return false;
        };
        match building.cursors.get(i).and_then(Option::as_ref) {
            Some(cursor) => r.key > *cursor,
            None => true,
        }
    }

    /// A record of the source `i` was `before` and is `after`: it leaves
    /// the group it was a member of, arrives in the one it is a member of,
    /// or changes within it, on each face.
    fn note(
        &mut self,
        at: &At<'_>,
        staged: &Staged,
        i: usize,
        before: Option<&StoredRecord>,
        after: Option<&StoredRecord>,
    ) -> Result<()> {
        // A build has folded the source only up to its cursor: a record
        // past it is counted when the build reaches it, its state then,
        // so that each member is counted once, at its head.
        if self.unreached(i, after.or(before)) {
            return Ok(());
        }
        self.apply(at, staged, i, before, after)
    }

    /// A record of the source `i` a part of the build folds, `r` as it
    /// stands: no cursor is asked, since the part is the build.
    fn folded(&mut self, at: &At<'_>, staged: &Staged, i: usize, r: &StoredRecord) -> Result<()> {
        self.apply(at, staged, i, None, Some(r))
    }

    /// [`Self::note`], past the build's cursor.
    fn apply(
        &mut self,
        at: &At<'_>,
        staged: &Staged,
        i: usize,
        before: Option<&StoredRecord>,
        after: Option<&StoredRecord>,
    ) -> Result<()> {
        let Work {
            kept,
            groups,
            touched,
            entries,
            carried: made,
            ..
        } = self;
        let (src, settings, cx) = (&kept.sources[i], Some(at.settings), (at, staged));
        // A group a make carried holds every member the fold has seen.
        let member = |r: &StoredRecord, face| {
            at.member(kept, src, r, face)
                .filter(|m| !made.contains(&m.group))
        };
        for face in 0..2 {
            let was = before.and_then(|r| member(r, face));
            let is = after.and_then(|r| member(r, face));
            // A view's record stranded on the face strands the group it is
            // a member of there.
            if let (Some(n), Some(r)) = (&is, after.filter(|_| src.view))
                && carried(r).stranded[face]
            {
                let g = group((&mut *groups, &mut *touched), kept, cx, &n.group, &n.by)?;
                g.stranded[face] = true;
            }
            let placed = |m: &Option<Member>, r: Option<&StoredRecord>| {
                let letter = match face {
                    0 => Some('o'),
                    _ => r.filter(|r| src.view || r.restricted).map(|_| 'w'),
                };
                let (Some(m), Some(letter)) = (m, letter) else {
                    return Vec::new();
                };
                let of = src.keeping.entries(m.keyed(), settings).into_iter();
                let key = |j, place: &[u8]| {
                    format!("{}{}.{}", within(i, j, &m.group, letter), hex(place), m.key)
                };
                let entry = |e: Entry| serde_json::to_string(&e).expect("an entry serialises");
                of.map(|(j, place, e)| (key(j, &place), entry(e))).collect()
            };
            let (gone, put) = (placed(&was, before), placed(&is, after));
            for (key, _) in gone.iter().filter(|e| !put.contains(e)) {
                entries.insert(key.as_str().into(), None);
            }
            for (key, e) in put.into_iter().filter(|e| !gone.contains(e)) {
                entries.insert(key.into(), Some(e.into()));
            }
            match (was, is) {
                (None, None) => {}
                (Some(w), Some(n)) if w.group == n.group => {
                    let g = group((&mut *groups, &mut *touched), kept, cx, &n.group, &n.by)?;
                    let folds = &mut g.folds[face][i];
                    src.keeping.change(folds, w.keyed(), n.keyed(), settings);
                }
                (was, is) => {
                    if let Some(w) = was {
                        let g = group((&mut *groups, &mut *touched), kept, cx, &w.group, &w.by)?;
                        src.keeping.take(&mut g.folds[face][i], w.keyed(), settings);
                    }
                    if let Some(n) = is {
                        let g = group((&mut *groups, &mut *touched), kept, cx, &n.group, &n.by)?;
                        src.keeping.put(&mut g.folds[face][i], n.keyed(), settings);
                    }
                }
            }
        }
        Ok(())
    }

    /// One face of a group as the view's record would hold it: its group
    /// values and its measures, each landed in the kind the view declares
    /// for it; the error of a measure that fails over the group.
    fn measured(
        &self,
        g: &Group,
        face: usize,
        settings: &BTreeMap<String, Value>,
    ) -> expr::eval::Result<Row> {
        let (kept, folds) = (&self.kept, &g.folds[face]);
        let own = &kept.decl.key;
        let mut given = Row::new();
        for (src, folds) in kept.sources.iter().zip(folds).skip(1) {
            let by: Row = (src.group_by.iter().zip(own))
                .map(|((to, _), from)| (to.clone(), g.by[from].clone()))
                .collect();
            given.extend(src.keeping.measures(
                folds,
                &by,
                &src.measures,
                Row::new(),
                Some(settings),
            )?);
        }
        let first = &kept.sources[0];
        let values =
            first
                .keeping
                .measures(&folds[0], &g.by, &first.measures, given, Some(settings))?;
        crate::reads::landed(&kept.decl, g.by.clone(), values).map_err(|(_, why)| why)
    }

    /// The record a group has after the event at `at`, and the counters
    /// it moves: none for a group with no member on either face.
    fn record(
        &mut self,
        key: &RecordKey,
        settings: &BTreeMap<String, Value>,
        at: Position,
    ) -> Option<StoredRecord> {
        let g = &self.groups[key];
        let ungrouped = self.kept.view().group_by.is_empty();
        let has = |face: usize| ungrouped || g.folds[face].iter().any(|f| !f.is_empty());
        let mut flagged = [false; 2];
        let mut faces = [None, None];
        for face in (0..2).filter(|f| has(*f)) {
            let measured = self.measured(g, face, settings);
            flagged[face] = measured.is_err() || !g.folds[face].iter().all(KeptFolds::exact);
            faces[face] = Some(measured.unwrap_or_else(|_| g.by.clone()));
        }
        let [open, all] = faces;
        let was = g.stored.as_ref().map(carried).unwrap_or_default();
        let whole = match (&open, &all) {
            (Some(open), Some(all)) if open != all => Some(all.clone()),
            _ => None,
        };
        let stranded = g.stranded;
        let bare = open.is_none() && all.is_none() && stranded != [false; 2];
        let carried = Carried {
            open: g.folds[0].clone(),
            all: (g.folds[0] != g.folds[1]).then(|| g.folds[1].clone()),
            flagged,
            whole,
            alone: open.is_some() && all.is_none(),
            stranded,
            bare,
            cut: g.cut.clone(),
        };
        let count = |n: &mut u64, was: bool, is: bool| {
            *n = (*n + u64::from(is)).saturating_sub(u64::from(was))
        };
        // A stranded group is exact: it is counted stranded, not flagged.
        for (face, is) in stranded.into_iter().enumerate() {
            let flags = |c: &Carried| c.flagged[face] && !c.stranded[face];
            count(
                &mut self.state.not_exact[face],
                flags(&was),
                flags(&carried),
            );
            count(&mut self.state.stranded[face], was.stranded[face], is);
        }
        count(&mut self.state.differ, was.differs(), carried.differs());
        let restricted = open.is_none();
        let mut fields = match open.or(all) {
            Some(fields) => fields,
            // Its record holds its mark, which no reader is shown.
            None if bare => g.by.clone(),
            None => return None,
        };
        if carried.differs() {
            fields.insert(DIFFERS.into(), Value::from("1"));
        }
        fields.insert(FOLDS.into(), serde_json::json!(carried));
        Some(StoredRecord {
            ty: kept_name(&self.kept.decl.name),
            key: key.clone(),
            version: lakelands_api::Version(1),
            fields,
            meta: BTreeMap::new(),
            position: at,
            made: at,
            retired: false,
            restricted,
        })
    }
}

impl Views {
    /// Whether the transaction has looked at no view yet.
    pub(crate) fn idle(&self) -> bool {
        self.looked.is_empty() && self.noted.is_empty()
    }

    /// Read in, once for the transaction, the views a `view_kept.` setting
    /// names that read records of `reading`, or all of them with none;
    /// and `also`, whose state says whole.
    fn load(
        &mut self,
        at: &At<'_>,
        staged: &Staged,
        reading: Option<&TypeName>,
        also: Option<&TypeName>,
    ) -> Result<()> {
        let reads = |view: &TypeName| {
            let v = at.ontology.ty(view).ok().and_then(|d| d.view.as_deref());
            let merged = v
                .into_iter()
                .flat_map(|v| v.merge.iter().map(|m| &m.source));
            let mut sources = v.map(|v| &v.source).into_iter().chain(merged);
            reading.is_none_or(|ty| sources.any(|s| s == ty))
        };
        let named = asking(at.settings).map(TypeName::from).filter(reads);
        for ty in named.chain(also.cloned()) {
            if !self.looked.insert(ty.clone()) {
                continue;
            }
            let state = at.state(staged, &ty)?;
            let kept = (at.ontology.ty(&ty).ok()).and_then(|d| Kept::of(at.ontology, d));
            // A view a build is making is read in as one: a write beside
            // the build is folded into the groups it has reached.
            let making = state.whole || state.building.is_some();
            match kept {
                Some(kept) if making => self.insert(kept, state),
                None if making => self.orphans.push(ty),
                _ => {}
            }
        }
        Ok(())
    }

    fn insert(&mut self, kept: Kept, state: State) {
        self.looked.insert(kept.decl.name.clone());
        let work = Work {
            kept,
            entries: Entries::new(),
            state,
            groups: BTreeMap::new(),
            touched: BTreeSet::new(),
            carried: BTreeSet::new(),
        };
        self.views.insert(work.kept.decl.name.clone(), work);
    }

    /// How many kept views `ty` reads through, itself counted: a view is
    /// put after those it reads.
    fn depth(&self, ty: &TypeName) -> usize {
        let Some(work) = self.views.get(ty) else {
            return 0;
        };
        let inner = work.kept.sources.iter().map(|s| self.depth(&s.ty));
        1 + inner.max().unwrap_or(0)
    }

    /// The views that read records of `ty`, each with the source it is.
    fn readers(&self, ty: &TypeName) -> Vec<(TypeName, usize)> {
        let reads = |w: &Work| {
            let sources = w.kept.sources.iter().enumerate();
            let of = sources
                .filter(|(_, s)| &s.ty == ty)
                .map(|(i, _)| (w.kept.decl.name.clone(), i));
            of.collect::<Vec<_>>()
        };
        self.views.values().flat_map(reads).collect()
    }

    /// [`strand`]: `r` is asked by every rule in force over `[r, next)`
    /// ([`Past::marks`]): each make in that span folded it by its own.
    fn strand(
        &mut self,
        at: &At<'_>,
        staged: &Staged,
        (r, next): (&StoredRecord, Option<Position>),
        past: &mut Past,
    ) -> Result<()> {
        if !self.noted.contains(&r.ty) {
            self.load(at, staged, Some(&r.ty), None)?;
            self.noted.insert(r.ty.clone());
        }
        for (view, _) in self.readers(&r.ty) {
            let marks = past.marks(at, &view, r, next)?;
            let Work {
                kept,
                groups,
                touched,
                ..
            } = self.views.get_mut(&view).expect("a reader is a kept view");
            for (face, m) in marks {
                let cx = (at, staged);
                let g = group((&mut *groups, &mut *touched), kept, cx, &m.group, &m.by)?;
                g.stranded[face] = true;
            }
        }
        Ok(())
    }

    /// Tell every kept view that reads `ty` what one of its records was
    /// and is.
    fn note(
        &mut self,
        at: &At<'_>,
        staged: &Staged,
        ty: &TypeName,
        before: Option<&StoredRecord>,
        after: Option<&StoredRecord>,
    ) -> Result<()> {
        if !self.noted.contains(ty) {
            self.load(at, staged, Some(ty), None)?;
            self.noted.insert(ty.clone());
        }
        for (view, i) in self.readers(ty) {
            let work = self.views.get_mut(&view).expect("a reader is a kept view");
            work.note(at, staged, i, before, after)?;
        }
        Ok(())
    }

    /// Put every group the event touched, once, at its position, in the
    /// order of the views' sources: a view's record that changes is noted
    /// for the views that read it, which are put after it.
    fn flush(&mut self, at: &At<'_>, staged: &mut Staged, position: Position) -> Result<()> {
        loop {
            // The innermost touched view: a view that reads it is touched
            // by its notes and comes after it.
            let touched = self.views.values().filter(|w| !w.touched.is_empty());
            let named = touched.map(|w| w.kept.decl.name.clone());
            let Some((_, view)) = named.map(|v| (self.depth(&v), v)).min() else {
                return Ok(());
            };
            let work = self.views.get_mut(&view).expect("a touched view is kept");
            let before = work.state.clone();
            let mut changed = Vec::new();
            // The event's entries first: the seeks read them.
            let name = order_name(&view);
            if let Some(undo) = staged
                .undo
                .as_mut()
                .filter(|_| !staged.orders.contains_key(&name))
            {
                undo.0.push(Undone::Orders(name.clone(), None));
            }
            let orders = staged.orders.entry(name.clone()).or_default();
            for (key, entry) in std::mem::take(&mut work.entries) {
                let key = RecordKey::from(&*key);
                at.put_order(&name, &key, entry.as_deref().map(str::as_bytes))?;
                let was = orders.entries.insert(key.as_str().into(), entry);
                if let Some(undo) = &mut staged.undo {
                    undo.0
                        .push(Undone::Entry(name.clone(), key.as_str().into(), was));
                }
            }
            for key in std::mem::take(&mut work.touched) {
                // An extreme whose holder the event took is read from its
                // order before its group is put: nothing waits past its
                // event.
                work.seat(at.view, staged.orders.get(&name), &key)?;
                let was = work.groups[&key].stored.clone();
                let is = work.record(&key, at.settings, position);
                let same = |a: &StoredRecord, b: &StoredRecord| {
                    (&a.fields, a.restricted) == (&b.fields, b.restricted)
                };
                let put = match (&was, &is) {
                    (None, None) => None,
                    (Some(a), Some(b)) if same(a, b) => None,
                    (_, Some(is)) => Some(is.clone()),
                    (Some(_), None) => {
                        Some(StoredRecord::ended(kept_name(&view), key.clone(), position))
                    }
                };
                if let Some(put) = put {
                    at.put(&put)?;
                    staged.put(put);
                    if let Some(moved) = &mut self.moved {
                        moved.insert((view.clone(), key.clone()));
                    }
                    changed.push((was, is.clone()));
                }
                // A group with no member leaves the transaction: one that
                // returns in it starts from nothing, as in the next one.
                match is {
                    None => drop(work.groups.remove(&key)),
                    is => work.groups.get_mut(&key).expect("a touched group").stored = is,
                }
            }
            if work.state != before {
                let state = work.state.clone();
                at.put_state(staged, &view, &state, position)?;
            }
            for (was, is) in changed {
                self.note(at, staged, &view, was.as_ref(), is.as_ref())?;
            }
        }
    }

    /// End every record of `view` and say that it is kept no more, and the
    /// same for every view that reads it, outermost first.
    fn unmake(
        &mut self,
        at: &At<'_>,
        staged: &mut Staged,
        view: &TypeName,
        position: Position,
    ) -> Result<()> {
        for (reader, _) in self.readers(view) {
            self.unmake(at, staged, &reader, position)?;
        }
        self.views.remove(view);
        // A view a build has started holds the groups it has reached: they
        // end with the build's mark, as a whole view's do, and so do the
        // records a take-back has not cleared yet.
        let state = at.state(staged, view)?;
        if !state.whole && state.building.is_none() && !state.dropping {
            return Ok(());
        }
        // A stranded group's record and entries are carried into the make
        // that follows: its members are gone to fold again.
        let (mut keys, mut carry) = (Vec::new(), Carry::default());
        // A zoned group keeps the name of the copy that first cut it.
        staged.each(at.view, &kept_name(view), |r| {
            let mut c = carried(&r);
            if state.stranded != [0, 0] && c.stranded != [false; 2] {
                let mut r = r.clone();
                c.cut = c.cut.or_else(|| state.tzdb.clone());
                r.fields.insert(FOLDS.into(), serde_json::json!(c));
                carry.records.push(r);
            }
            keys.push(r.key);
            Ok(())
        })?;
        if !carry.records.is_empty() {
            let groups = carry.records.iter().map(|r| digest(&r.key)).collect();
            let name = order_name(view);
            carry.entries = entries_of(at.view, staged.orders.get(&name), &name, &groups)?;
            self.carry.insert(view.clone(), carry);
        }
        for key in keys {
            let ended = StoredRecord::ended(kept_name(view), key.clone(), position);
            at.put(&ended)?;
            staged.put(ended);
            if let Some(moved) = &mut self.moved {
                moved.insert((view.clone(), key));
            }
        }
        // The entries end as a whole, whatever their number: a seek in the
        // transaction reads only those put after.
        let name = order_name(view);
        at.end_order(&name)?;
        let ended = Orders {
            ended: true,
            ..Orders::default()
        };
        let was = staged.orders.insert(name.clone(), ended);
        if let Some(undo) = &mut staged.undo {
            undo.0.push(Undone::Orders(name, was));
        }
        at.put_state(staged, view, &State::default(), position)
    }

    /// Make `view` whole: every record of its sources noted from nothing,
    /// then one flush. No source is read otherwise.
    fn make(
        &mut self,
        at: &At<'_>,
        staged: &mut Staged,
        kept: Kept,
        position: Position,
    ) -> Result<()> {
        let view = kept.decl.name.clone();
        let whole = State {
            whole: true,
            tzdb: kept.zoned.then(|| zone::copy().to_owned()),
            ..State::default()
        };
        let carry = self.carry.remove(&view).unwrap_or_default();
        self.insert(kept, whole);
        let work = self.views.get_mut(&view).expect("the view was put");
        // A carried group is put from its folds as the ended view held
        // them, and none of its members is noted again.
        let entries = carry.entries.into_iter();
        (work.entries).extend(entries.map(|(k, e)| (k.into(), Some(e.into()))));
        for r in carry.records {
            let c = carried(&r);
            let all = c.all.unwrap_or_else(|| c.open.clone());
            let own = work.kept.decl.key.iter();
            let by = own.filter_map(|f| Some((f.clone(), r.fields.get(f)?.clone())));
            let group = Group {
                by: by.collect(),
                folds: [c.open, all],
                stored: None,
                stranded: c.stranded,
                cut: c.cut,
            };
            work.carried.insert(r.key.clone());
            work.touched.insert(r.key.clone());
            work.groups.insert(r.key, group);
        }
        for i in 0..work.kept.sources.len() {
            let src = &work.kept.sources[i];
            let ty = match src.view {
                true => kept_name(&src.ty),
                false => src.ty.clone(),
            };
            staged.each(at.view, &ty, |r| work.note(at, staged, i, None, Some(&r)))?;
        }
        if work.kept.view().group_by.is_empty() {
            let all = RecordKey::from(lakelands_api::key::UNGROUPED);
            let Work {
                kept,
                groups,
                touched,
                ..
            } = work;
            group((groups, touched), kept, (at, staged), &all, &Row::new())?;
        }
        work.carried.clear();
        let state = work.state.clone();
        at.put_state(staged, &view, &state, position)?;
        self.flush(at, staged, position)
    }

    /// Whether `ty` is to be kept under the lake at the event: its setting
    /// holds, it can be kept, every view it reads is kept, and no source
    /// of it waits to be computed again ([`Staged::recomputes`]).
    fn wanted(&self, at: &At<'_>, staged: &Staged, ty: &TypeName) -> Option<Kept> {
        let asked = lakelands_api::seam::view_kept(at.settings.get(&format!("{SETTING}{ty}")));
        let kept = at.ontology.ty(ty).ok().filter(|_| asked);
        let kept = kept.and_then(|d| Kept::of(at.ontology, d))?;
        let read = |s: &Src| match s.view {
            true => self.views.contains_key(&s.ty),
            false => !staged.recomputes(&s.ty),
        };
        kept.sources.iter().all(read).then_some(kept)
    }

    /// Whatever is to be kept now and is not is made, `start` except: the
    /// view a live setting starts building is marked, and a read computes
    /// it until the build's `Keep`. Whatever is kept and is not to be is
    /// ended, innermost first; where the event is a live setting's
    /// take-back (`take_back`), in parts, the mark `dropping` saying so.
    fn want(
        &mut self,
        at: &At<'_>,
        staged: &mut Staged,
        position: Position,
        start: Option<&TypeName>,
        take_back: bool,
    ) -> Result<()> {
        loop {
            let unwanted = (self.views.keys())
                .find(|v| self.wanted(at, staged, v).is_none())
                .cloned();
            if let Some(view) = unwanted {
                let state = at.state(staged, &view)?;
                let in_parts = take_back && (state.whole || state.building.is_some());
                match in_parts {
                    true => self.mark_dropping(at, staged, &view, position)?,
                    false => self.unmake(at, staged, &view, position)?,
                }
                continue;
            }
            let missing = asking(at.settings).map(TypeName::from);
            let mut missing = missing.filter(|v| !self.views.contains_key(v));
            let Some(kept) = missing.find_map(|v| self.wanted(at, staged, &v)) else {
                return Ok(());
            };
            // The views the build waits for are started, not made: a view
            // over a view whose inner view is not whole waits for its
            // inner's `Keep`, and a view its take-back has not finished
            // waits for the drop to end.
            let name = &kept.decl.name;
            let waits = at.state(staged, name)?.dropping || !ready(at, staged, name)?;
            match start {
                Some(view) if view == name => self.start(at, staged, kept, position)?,
                _ if waits => self.start(at, staged, kept, position)?,
                _ => self.make(at, staged, kept, position)?,
            }
        }
    }

    /// Mark `view` as taken back in parts: its records stay until the
    /// chunks that end them, and no read looks at them meanwhile. The views
    /// that read it follow it in the same event: what is not in `views` is
    /// not wanted, and the loop of [`Views::want`] comes to them.
    fn mark_dropping(
        &mut self,
        at: &At<'_>,
        staged: &mut Staged,
        view: &TypeName,
        position: Position,
    ) -> Result<()> {
        self.views.remove(view);
        let state = State {
            dropping: true,
            ..State::default()
        };
        at.put_state(staged, view, &state, position)
    }

    /// Start `view`'s build: the state records a cursor for each of its
    /// sources, none reached, and a read computes the view until the
    /// build's [`keep`]. Nothing of a source is walked in the fold. A
    /// setting set again between two chunks of a take-back keeps its
    /// `dropping` mark: the drop ends first. The copy of the time-zone
    /// database in force is recorded, as [`Views::make`] records it, so
    /// that a writer that opens under another one starts the build again.
    fn start(
        &mut self,
        at: &At<'_>,
        staged: &mut Staged,
        kept: Kept,
        position: Position,
    ) -> Result<()> {
        let view = kept.decl.name.clone();
        let was = at.state(staged, &view)?;
        let building = Building {
            cursors: vec![None; kept.sources.len()],
        };
        let state = State {
            building: Some(building),
            dropping: was.dropping,
            tzdb: kept.zoned.then(|| zone::copy().to_owned()),
            ..State::default()
        };
        self.insert(kept, state);
        let work = self.views.get_mut(&view).expect("the view was put");
        let state = work.state.clone();
        at.put_state(staged, &view, &state, position)
    }
}

/// The view the setting `setting` starts a build of, where it is a
/// `view_kept.` setting the settings hold asked for.
fn started(setting: Option<&str>, settings: &BTreeMap<String, Value>) -> Option<TypeName> {
    let key = setting?;
    let view = key.strip_prefix(SETTING)?;
    let asked = lakelands_api::seam::view_kept(settings.get(key));
    asked.then(|| TypeName::from(view))
}

/// The views a `view_kept.` setting names, from one seek: the setting
/// that asks for a view to be kept, which the contract judges at its write.
fn asking(settings: &BTreeMap<String, Value>) -> impl Iterator<Item = &str> {
    let from = settings.range(SETTING.to_owned()..);
    from.map_while(|(k, _)| k.strip_prefix(SETTING))
}

/// A record of the lake was `before` and is `after`, in the fold of one
/// event: every kept view that reads its type is told.
pub(crate) fn note(
    at: &At<'_>,
    staged: &mut Staged,
    before: Option<&StoredRecord>,
    after: &StoredRecord,
) -> Result<()> {
    if asking(at.settings).next().is_none() && staged.kept.idle() {
        return Ok(());
    }
    let mut views = std::mem::take(&mut staged.kept);
    let noted = views.note(at, staged, &after.ty, before, Some(after));
    staged.kept = views;
    noted
}

/// `r`, a state a thinning takes, was a member of groups of the kept views
/// that read its type: each is marked stranded on the face it was, and no
/// group is told the member left. `next` is where the record's next state
/// began, `None` for its last.
pub(crate) fn strand(
    at: &At<'_>,
    staged: &mut Staged,
    r: (&StoredRecord, Option<Position>),
    past: &mut Past,
) -> Result<()> {
    if asking(at.settings).next().is_none() && staged.kept.idle() {
        return Ok(());
    }
    let mut views = std::mem::take(&mut staged.kept);
    let stranded = views.strand(at, staged, r, past);
    staged.kept = views;
    stranded
}

/// What a part of a thinning reads of the past to ask each state it takes
/// by every rule in force while it was its record's: each declaration's
/// states from the earliest position asked on — those in force now, those
/// the transaction replaced, those the projection holds replaced, read as
/// a read at a past position reads them — and the states of each setting a
/// view's rule names. An ontology is built once for each position a
/// declaration changed, a view's rule once for each of those.
pub(crate) struct Past {
    declared: Vec<Declared>,
    from: Option<Position>,
    through: Position,
    built: BTreeMap<Position, Rc<Ontology>>,
    kept: BTreeMap<(Position, TypeName), Option<Rc<Kept>>>,
    settings: BTreeMap<String, Rc<Vec<StoredRecord>>>,
}

impl Past {
    /// The past of a part at `through`, over `now` and what `staged` replaced.
    pub(crate) fn new(now: &Ontology, staged: &Staged, through: Position) -> Past {
        let mut declared = now.declared_and_withdrawn();
        declared.extend(staged.replaced.iter().flatten().cloned());
        Past {
            declared,
            from: None,
            through,
            built: BTreeMap::new(),
            kept: BTreeMap::new(),
            settings: BTreeMap::new(),
        }
    }

    /// Reads the declarations replaced since `p`, once for each stretch.
    fn back_to(&mut self, at: &At<'_>, p: Position) -> Result<()> {
        if let Some(to) = self.from.or(at.view.position())
            && p < to
        {
            self.declared
                .extend(at.view.replaced(p, to)?.into_iter().flatten());
            self.from = Some(p);
        }
        Ok(())
    }

    /// `view`'s rule as the declarations in force at `p` declare it.
    fn kept(&mut self, view: &TypeName, p: Position) -> Option<Rc<Kept>> {
        let since = self.declared.iter().map(|d| d.since);
        let epoch = since.filter(|s| *s <= p).max().unwrap_or(Position::GENESIS);
        if let Some(k) = self.kept.get(&(epoch, view.clone())) {
            return k.clone();
        }
        let o = self.built.entry(epoch).or_insert_with(|| {
            let mut by: BTreeMap<String, &Declared> = BTreeMap::new();
            for d in self.declared.iter().filter(|d| d.since <= epoch) {
                let k = declaration_key(&d.declaration);
                if by.get(&k).is_none_or(|e| e.since < d.since) {
                    by.insert(k, d);
                }
            }
            Rc::new(Ontology::from_declared(&Vec::from_iter(
                by.into_values().cloned(),
            )))
        });
        let k = o.ty(view).ok().and_then(|d| Kept::of(o, d)).map(Rc::new);
        self.kept.insert((epoch, view.clone()), k.clone());
        k
    }

    /// The states of the setting `name` through the part, read once.
    fn setting(&mut self, at: &At<'_>, name: &str) -> Result<Rc<Vec<StoredRecord>>> {
        if let Some(s) = self.settings.get(name) {
            return Ok(s.clone());
        }
        let (ty, key) = (TypeName::from(SETTING_TYPE), RecordKey::from(name));
        let (mut all, mut after) = (Vec::new(), None);
        while let Some(p) = at.projection {
            let page = p.states(&ty, &key, after, self.through, 256)?;
            let full = page.len() == 256;
            after = page.last().map(|r| r.position);
            all.extend(page);
            if !full {
                break;
            }
        }
        let all = Rc::new(all);
        self.settings.insert(name.to_owned(), all.clone());
        Ok(all)
    }

    /// Each group and face `r` was a member of in `view` from its position
    /// up to `next`: by each declaration in force over that span that
    /// declares `view` or `r`'s type, or is of another kind, and by each
    /// value of a setting that rule names, while a setting kept the view.
    fn marks(
        &mut self,
        at: &At<'_>,
        view: &TypeName,
        r: &StoredRecord,
        next: Option<Position>,
    ) -> Result<Vec<(usize, Member)>> {
        let within = |p: Position| p > r.position && next.is_none_or(|n| p < n);
        self.back_to(at, r.position)?;
        let moves = |d: &Declared| match &d.declaration {
            Declaration::Type(t) => &t.name == view || t.name == r.ty,
            _ => true,
        };
        let mut cuts = Vec::from_iter(
            (self.declared.iter())
                .filter(|d| moves(d) && within(d.since))
                .map(|d| d.since),
        );
        cuts.push(r.position);
        cuts.sort();
        cuts.dedup();
        let named = format!("{SETTING}{view}");
        let on = self.setting(at, &named)?;
        let mut marks = Vec::new();
        for (k, &c) in cuts.iter().enumerate() {
            let end = cuts.get(k + 1).copied().or(next);
            let Some(kept) = self.kept(view, c) else {
                continue;
            };
            let Some(j) = kept.sources.iter().position(|s| s.ty == r.ty) else {
                continue;
            };
            let mut held = vec![(named.clone(), on.clone())];
            for n in &kept.settings {
                held.push((n.clone(), self.setting(at, n)?));
            }
            let set = held.iter().flat_map(|(_, s)| s.iter().map(|s| s.position));
            let mut points = Vec::from_iter(set.filter(|p| *p > c && end.is_none_or(|e| *p < e)));
            points.push(c);
            points.sort();
            points.dedup();
            for q in points {
                let mut settings = at.settings.clone();
                for (n, states) in &held {
                    let s = states.iter().take_while(|s| s.position <= q).last();
                    let fields = s.filter(|s| !s.retired).map(|s| &s.fields);
                    lakelands_api::settings::hold(&mut settings, n, fields);
                }
                if !lakelands_api::seam::view_kept(settings.get(&named)) {
                    continue;
                }
                let then = At {
                    settings: &settings,
                    ..*at
                };
                for face in 0..2 {
                    let m = then.member(&kept, &kept.sources[j], r, face);
                    marks.extend(m.map(|m| (face, m)));
                }
            }
        }
        Ok(marks)
    }
}

/// What an event or a write's step may move, as [`settle`] and [`step`]
/// hand to [`Views::settle`]: the setting it writes or the types it
/// declares or steps, a writer's lease, or a record's write, which moves
/// the views its notes have read in.
struct Moves<'a> {
    /// Whether any view may move, not only those reading a written type.
    any: bool,
    /// The types the event declares or steps.
    declared: &'a BTreeSet<TypeName>,
    /// The setting the event writes, if it writes one.
    setting: Option<&'a str>,
    /// Whether the event is the writer's lease.
    leased: bool,
    /// The view a live `view_kept` setting starts a build of, where the
    /// event writes one: made whole in one fold otherwise.
    start: Option<TypeName>,
    /// Whether the event is a live `view_kept` setting's take-back: what
    /// the setting no longer asks for is cleared in parts, marked
    /// `dropping`, rather than ended in one fold.
    take_back: bool,
}

/// The end of one event's fold: the views it makes or ends are made or
/// ended, and every group it touched is put, at its position. `whole`
/// where the fold reads the log and makes what a setting asks for whole at
/// its event; a live fold starts a build instead, and a read computes the
/// view until its `Keep`.
pub(crate) fn settle(at: &At<'_>, staged: &mut Staged, e: &Event, whole: bool) -> Result<()> {
    // What the event may move: a setting, or the types whose declaration
    // or records it changes under a view: a declared type, and every type
    // a migration's step, or a value type's, reached.
    use EventBody::{Declared, Migrated, ValueTypeMigrated};
    let (mut setting, mut declared) = (None, BTreeSet::new());
    match &e.body {
        EventBody::RecordUpserted { ty, key, .. }
        | EventBody::RecordIngested { ty, key, .. }
        | EventBody::RecordRetired { ty, key, .. }
        | EventBody::RecordRestricted { ty, key, .. }
        | EventBody::RecordUnrestricted { ty, key, .. }
            if ty.as_str() == lakelands_api::seam::SETTING_TYPE =>
        {
            setting = Some(key.to_string());
        }
        EventBody::Declared {
            declaration: Declaration::Type(t),
            ..
        } => declared.extend([t.name.clone()]),
        EventBody::Migrated { .. } | EventBody::ValueTypeMigrated { .. } => {
            declared = staged.stepped_types();
        }
        _ => {}
    }
    let asked = (setting.as_deref())
        .and_then(|k| k.strip_prefix(SETTING))
        .map(TypeName::from);
    let none = asking(at.settings).next().is_none();
    if none && staged.kept.idle() && asked.is_none() {
        return Ok(());
    }
    // A writer's lease is the first event a binary folds as the lake's
    // writer: a view cut under another copy of the time-zone database
    // is folded again there, under its own.
    let leased = matches!(e.body, EventBody::LeaseTaken { .. });
    let any = setting.is_some()
        || leased
        || matches!(
            e.body,
            Declared { .. } | Migrated { .. } | ValueTypeMigrated { .. }
        );
    // A live `view_kept` setting starts its view's build; a fold from the
    // log makes it whole at its event, as an import does (041).
    let start = (!whole)
        .then(|| started(setting.as_deref(), at.settings))
        .flatten();
    // A live `view_kept.` setting that no longer asks for its view is a
    // take-back: the view's records go in parts, as a field's rows do. A
    // fold from the log ends them at the event.
    let take_back = !whole
        && setting.as_deref().is_some_and(|k| {
            k.strip_prefix(SETTING).is_some() && !lakelands_api::seam::view_kept(at.settings.get(k))
        });
    let mut views = std::mem::take(&mut staged.kept);
    let moves = Moves {
        any,
        declared: &declared,
        setting: setting.as_deref(),
        leased,
        start,
        take_back,
    };
    let settled = views.settle(at, staged, moves, e.position);
    staged.kept = views;
    settled
}

impl Views {
    /// [`settle`] of an event that writes `setting`, declares or steps
    /// the types `declared`, takes the writer's lease where `leased`, or,
    /// where not `any`, writes a record.
    fn settle(
        &mut self,
        at: &At<'_>,
        staged: &mut Staged,
        moves: Moves<'_>,
        position: Position,
    ) -> Result<()> {
        let Moves {
            any,
            declared,
            setting,
            leased,
            start,
            take_back,
        } = moves;
        // A setting's write and a declaration may move any view: all are
        // read in. A record's write moves the views that read its type,
        // which its notes have read in.
        if any {
            let asked = setting.and_then(|k| k.strip_prefix(SETTING));
            self.load(at, staged, None, asked.map(TypeName::from).as_ref())?;
        }
        for view in std::mem::take(&mut self.orphans) {
            self.unmake(at, staged, &view, position)?;
        }
        // A view the event changes under its records is ended: its own
        // declaration or a source's, a source whose records wait to be
        // computed again, a setting its expressions read, or, at a lease,
        // a copy of the time-zone database other than the one that cut it.
        let moved = |w: &Work| {
            let under = |s: &Src| declared.contains(&s.ty) || staged.recomputes(&s.ty);
            declared.contains(&w.kept.decl.name)
                || w.kept.sources.iter().any(under)
                || setting.is_some_and(|k| w.kept.settings.contains(k))
                || (leased && w.state.cut_elsewhere())
        };
        let ended: Vec<TypeName> = (self.views.values().filter(|w| moved(w)))
            .map(|w| w.kept.decl.name.clone())
            .collect();
        for view in &ended {
            self.unmake(at, staged, view, position)?;
        }
        if setting.is_some() || !declared.is_empty() || leased {
            self.want(at, staged, position, start.as_ref(), take_back)?;
        }
        self.flush(at, staged, position)
    }
}

/// The end of a flush: the recomputations that were pending have put
/// their records, and the views ended for them are made from those, at
/// the position of the last event folded. Between a recomputing
/// declaration and that position the state says not whole, and a read
/// there computes.
pub(crate) fn made(at: &At<'_>, staged: &mut Staged, position: Position) -> Result<()> {
    if asking(at.settings).next().is_none() {
        return Ok(());
    }
    let mut views = std::mem::take(&mut staged.kept);
    let made = (views.load(at, staged, None, None))
        .and_then(|()| views.want(at, staged, position, None, false));
    staged.kept = views;
    made
}

/// Fold the next part of `view`'s build into it: `limit` records of the
/// first source with records past its cursor, in key order, and the state
/// records the cursor the part reached. `Some` the key it reached; `None`
/// where this part folded nothing — every source is reached, and the build
/// is [`keep`]'s, or the view is not building, or its take-back has not
/// finished. A caller keeps the view only after its own checks that it
/// builds and that every inner view it reads is whole ([`ready`]), and
/// while no take-back of it runs.
///
/// A group's folds are its record's, so a part reads the groups it moves
/// from the projection and puts them back as it goes: what is folded is
/// in the lake after each part, and a later part goes on from the cursor
/// the state holds, as a runner that stopped does.
pub(crate) fn fill(
    at: &At<'_>,
    staged: &mut Staged,
    view: &TypeName,
    limit: u32,
    position: Position,
) -> Result<Option<RecordKey>> {
    let mut views = Views::default();
    views.load(at, staged, None, Some(view))?;
    let Some(work) = views.views.get_mut(view) else {
        return Ok(None);
    };
    // A take-back's chunks go first: a build set again waits for them.
    let Some(building) = work.state.building.clone().filter(|_| !work.state.dropping) else {
        return Ok(None);
    };
    let mut filled = None;
    for i in 0..work.kept.sources.len() {
        let ty = {
            let src = &work.kept.sources[i];
            match src.view {
                true => kept_name(&src.ty),
                false => src.ty.clone(),
            }
        };
        let cursor = building.cursors.get(i).cloned().flatten();
        let after = cursor.map(|key| lakelands_api::engine::After {
            values: Vec::new(),
            key,
        });
        let scan = lakelands_api::engine::Scan {
            limit,
            retired: true,
            restricted: true,
            after,
            ..Default::default()
        };
        let rows = at.view.scan(&ty, &scan)?;
        let Some(last) = rows.last().map(|r| r.key.clone()) else {
            continue;
        };
        for r in &rows {
            work.folded(at, staged, i, r)?;
        }
        let cursors = &mut work
            .state
            .building
            .as_mut()
            .expect("the view builds")
            .cursors;
        cursors[i] = Some(last.clone());
        filled = Some(last);
        break;
    }
    // The cursor is the part's own: the flush writes the groups the part
    // moved, counting the ones that fail, and the state it leaves is put
    // after it, so that the next part goes on from where this one ended
    // and a runner that stopped goes on there.
    views.flush(at, staged, position)?;
    let state = views.views.get(view).map(|w| w.state.clone());
    if let Some(state) = state {
        at.put_state(staged, view, &state, position)?;
    }
    Ok(filled)
}

/// Fold the next part of `view`'s take-back: `limit` of its kept records,
/// ended, in key order past `after`. `Some` the key the part ended at;
/// `None` where nothing is left: the view's order entries end and the mark
/// goes, leaving a build's mark where a setting asked for the view again
/// between two chunks. No read looks at a view the mark holds, so a
/// part-cleared view is never read.
pub(crate) fn drop_chunk(
    at: &At<'_>,
    staged: &mut Staged,
    view: &TypeName,
    limit: u32,
    after: Option<RecordKey>,
    position: Position,
) -> Result<Option<RecordKey>> {
    let state = at.state(staged, view)?;
    if !state.dropping {
        return Ok(None);
    }
    let scan = lakelands_api::engine::Scan {
        limit,
        restricted: true,
        after: after.map(|key| lakelands_api::engine::After {
            values: Vec::new(),
            key,
        }),
        ..Default::default()
    };
    let rows = at.view.scan(&kept_name(view), &scan)?;
    let Some(last) = rows.last().map(|r| r.key.clone()) else {
        // The last chunk: the entries end as a whole, whatever their
        // number, and the mark goes.
        let name = order_name(view);
        at.end_order(&name)?;
        let ended = Orders {
            ended: true,
            ..Orders::default()
        };
        let was = staged.orders.insert(name.clone(), ended);
        if let Some(undo) = &mut staged.undo {
            undo.0.push(Undone::Orders(name, was));
        }
        let state = State {
            building: state.building,
            // A build a setting set again started before the drop ended
            // keeps the copy it was cut under; the `Keep` records the
            // one the rest of it is cut under.
            tzdb: state.tzdb,
            ..State::default()
        };
        return at.put_state(staged, view, &state, position).map(|()| None);
    };
    // Ended in the transaction's own view, so that a part that ends here
    // is not read by the next one, and in the projection, so that it is
    // gone when the part commits.
    for r in &rows {
        let ended = StoredRecord::ended(kept_name(view), r.key.clone(), position);
        at.put(&ended)?;
        staged.put(ended);
    }
    Ok(Some(last))
}

/// Whether every source of `view` that is itself a view is whole.
pub(crate) fn ready(at: &At<'_>, staged: &Staged, view: &TypeName) -> Result<bool> {
    let kept = at
        .ontology
        .ty(view)
        .ok()
        .and_then(|d| Kept::of(at.ontology, d));
    let Some(kept) = kept else {
        return Ok(false);
    };
    for src in kept.sources.iter().filter(|s| s.view) {
        if !at.state(staged, &src.ty)?.whole {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Keep `view` whole at `position`: the mark goes, and a read takes the
/// records. `false` where it is not building, which is nothing to keep.
pub(crate) fn keep(
    at: &At<'_>,
    staged: &mut Staged,
    view: &TypeName,
    position: Position,
) -> Result<bool> {
    let mut views = Views::default();
    views.load(at, staged, None, Some(view))?;
    let Some(work) = views.views.get_mut(view) else {
        return Ok(false);
    };
    if work.state.building.take().is_none() {
        return Ok(false);
    }
    // A view without group fields has one group, which no source's record
    // makes: the fold makes it, as [`Views::make`] does.
    if work.kept.view().group_by.is_empty() {
        let all = RecordKey::from(lakelands_api::key::UNGROUPED);
        let Work {
            kept,
            groups,
            touched,
            ..
        } = work;
        group((groups, touched), kept, (at, staged), &all, &Row::new())?;
    }
    work.state.whole = true;
    work.state.tzdb = work.kept.zoned.then(|| zone::copy().to_owned());
    // The `Keep` is the state's own, put with the last part's groups: a
    // read takes the records from the position the state names.
    views.flush(at, staged, position)?;
    let state = views.views.get(view).map(|w| w.state.clone());
    if let Some(state) = state {
        at.put_state(staged, view, &state, position)?;
    }
    Ok(true)
}

/// The write path's run of the fold's own hooks (lakelands#1185), over
/// no projection: where `write`, a record of the lake was `before` and is
/// `after`; else a set of declarations declared `declared`. The views it
/// moves are put as the fold of the same events will put them, from the
/// same records, and the groups put or ended are answered.
pub(crate) fn step(
    at: &At<'_>,
    staged: &mut Staged,
    write: Option<(Option<&StoredRecord>, &StoredRecord)>,
    declared: &BTreeSet<TypeName>,
    position: Position,
) -> Result<Moved> {
    let mut setting = None;
    if let Some((before, after)) = write {
        note(at, staged, before, after)?;
        staged.put(after.clone());
        let named = after.ty.as_str() == lakelands_api::seam::SETTING_TYPE;
        setting = named.then(|| after.key.to_string());
    }
    let mut views = std::mem::take(&mut staged.kept);
    views.moved = Some(Moved::new());
    let any = write.is_none() || setting.is_some();
    let take_back = setting.as_deref().is_some_and(|k| {
        k.strip_prefix(SETTING).is_some() && !lakelands_api::seam::view_kept(at.settings.get(k))
    });
    let moves = Moves {
        any,
        declared,
        setting: setting.as_deref(),
        leased: false,
        start: started(setting.as_deref(), at.settings),
        take_back,
    };
    let settled = views.settle(at, staged, moves, position);
    let moved = views.moved.take().unwrap_or_default();
    staged.kept = views;
    settled.map(|()| moved)
}

/// The groups the hooks put or ended since the last call, and from here
/// on those of the next: a fold that decides a set of a view itself asks
/// (lakelands#1232).
pub(crate) fn moved(staged: &mut Staged) -> Moved {
    staged.kept.moved.replace(Moved::new()).unwrap_or_default()
}

/// Whether the views as the transaction leaves them hold `view` whole.
pub(crate) fn whole(at: &At<'_>, staged: &Staged, view: &TypeName) -> Result<bool> {
    Ok(at.state(staged, view)?.whole)
}

/// Whether the views as the transaction leaves them are building `view`.
pub(crate) fn building(at: &At<'_>, staged: &Staged, view: &TypeName) -> Result<bool> {
    Ok(at.state(staged, view)?.building.is_some())
}

/// The record a set over `view` decides on at `key`, as the transaction
/// leaves the view: the group's whole face, decided for no reader (004).
/// Where the fold flags the group, or a group of a view it reads through,
/// as not exact, the face is what a read of the view computes from the
/// members (049). None where the group has no record on that face, or a
/// measure fails over it or over a group of a view it reads.
pub(crate) fn face(
    at: &At<'_>,
    staged: &Staged,
    view: &TypeName,
    key: &RecordKey,
) -> Result<Option<StoredRecord>> {
    Ok(faced(at, staged, view, key)?.flatten())
}

/// [`face`], where a measure that fails, which a read of the view
/// refuses, is told apart from no record: none where one fails, and
/// `Some(None)` where the group has no record on the whole face.
fn faced(
    at: &At<'_>,
    staged: &Staged,
    view: &TypeName,
    key: &RecordKey,
) -> Result<Option<Option<StoredRecord>>> {
    let held = staged.record(at.view, &kept_name(view), key)?;
    let Some(r) = held.filter(|r| !r.is_ended()) else {
        return Ok(Some(None));
    };
    let flagged = carried(&r).flagged[1];
    let Some(mut r) = shown(r, view, true) else {
        return Ok(Some(None));
    };
    let kept = at
        .ontology
        .ty(view)
        .ok()
        .and_then(|d| Kept::of(at.ontology, d));
    let Some(kept) = kept else {
        return Ok(Some(Some(r)));
    };
    if flagged || inexact_below(at, staged, &kept)? {
        let value = |f: &FieldName| (f.clone(), r.fields.get(f).cloned().unwrap_or(Value::Null));
        let by: Row = kept.decl.key.iter().map(value).collect();
        match computed(at, staged, &kept, key, &by)? {
            Some(Some(fields)) => r.fields = fields,
            Some(None) => return Ok(Some(None)),
            None => return Ok(None),
        }
    }
    Ok(Some(Some(r)))
}

/// Whether a view `kept` reads through holds a group that is not exact on
/// the whole face: the fold folds that group's record as it stands.
fn inexact_below(at: &At<'_>, staged: &Staged, kept: &Kept) -> Result<bool> {
    for src in kept.sources.iter().filter(|s| s.view) {
        let inner = (at.ontology.ty(&src.ty).ok()).and_then(|d| Kept::of(at.ontology, d));
        if at.state(staged, &src.ty)?.not_exact[1] > 0
            || inner.map_or(Ok(false), |k| inexact_below(at, staged, &k))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The whole face of the group at `key` of `kept`, its values `by`, as a
/// read of the view computes it from its members as the transaction leaves
/// them, every record of each source read. `Some(None)` where it has no
/// member; none where a measure fails over it or does not land, or over a
/// group of a view it reads: a read refuses there.
fn computed(
    at: &At<'_>,
    staged: &Staged,
    kept: &Kept,
    key: &RecordKey,
    by: &Row,
) -> Result<Option<Option<Row>>> {
    let own = &kept.decl.key;
    let mut folds = Vec::with_capacity(kept.sources.len());
    for src in &kept.sources {
        let mut members = Grouping::new(src.group_by.clone(), &src.measures, EPOCH)
            .over(at.ontology.ty(&src.ty).ok());
        let ty = match src.view {
            true => kept_name(&src.ty),
            false => src.ty.clone(),
        };
        let mut fails = false;
        staged.each(at.view, &ty, |r| {
            let r = match src.view {
                true => faced(at, staged, &src.ty, &r.key)?,
                false => Some(Some(r)),
            };
            fails |= r.is_none();
            let m = r.flatten().and_then(|r| at.member(kept, src, &r, 1));
            if let Some(m) = m.filter(|m| &m.group == key) {
                members.add((&m.fields, m.meta.as_ref()), Some(at.settings));
            }
            Ok(())
        })?;
        if fails {
            return Ok(None);
        }
        folds.push(members.groups().pop().map(|(_, f)| f));
    }
    if !own.is_empty() && folds.iter().all(Option::is_none) {
        return Ok(Some(None));
    }
    let none = Folds::default();
    let measured = |i: usize, given: Row| {
        let src: &Src = &kept.sources[i];
        let value = |((to, _), from): (&(FieldName, _), &FieldName)| {
            (to.clone(), by.get(from).cloned().unwrap_or(Value::Null))
        };
        let own: Row = src.group_by.iter().zip(own).map(value).collect();
        let folds = folds[i].as_ref().unwrap_or(&none);
        expr::aggregate::measures(folds, &own, &src.measures, given, Some(at.settings), EPOCH)
    };
    let mut given = Row::new();
    for i in 1..kept.sources.len() {
        let Ok(values) = measured(i, Row::new()) else {
            return Ok(None);
        };
        given.extend(values);
    }
    let Ok(values) = measured(0, given) else {
        return Ok(None);
    };
    Ok(crate::reads::landed(&kept.decl, by.clone(), values)
        .ok()
        .map(Some))
}

impl Work {
    /// Each extreme of the group at `key` whose holder left is held by the
    /// first entry of its order from the holder it kept on: that is where
    /// it stands if it stayed, and the next if it left. A face that reads
    /// from both `o` and `w` takes the lesser of the two. A source's whole
    /// face whose state is the open one's has no restricted member, and is
    /// seated as the open one is.
    fn seat(
        &mut self,
        view: &dyn ProjectionView,
        orders: Option<&Orders>,
        key: &RecordKey,
    ) -> Result<()> {
        let Work { kept, groups, .. } = self;
        let g = groups.get_mut(key).expect("a touched group");
        let name = order_name(&kept.decl.name);
        for (i, src) in kept.sources.iter().enumerate() {
            let same = !src.view && g.folds[0][i] == g.folds[1][i];
            for face in 0..2 - usize::from(same) {
                let folds = &mut g.folds[face][i];
                let letters = [('o', face == 0 || !src.view), ('w', face == 1)];
                let mut first = Vec::new();
                for (j, from) in src.keeping.waiting(folds) {
                    let from = from.map(|(place, m)| format!("{}.{m}", hex(&place)));
                    let mut held: Option<(String, Entry)> = None;
                    for letter in letters.iter().filter_map(|(l, on)| on.then_some(*l)) {
                        let within = within(i, j, key, letter);
                        let start = format!("{within}{}", from.as_deref().unwrap_or_default());
                        let Some((at, e)) = seek(view, orders, &name, &within, start)? else {
                            continue;
                        };
                        let place = at[within.len()..].to_owned();
                        if held.as_ref().is_none_or(|(p, _)| place < *p) {
                            held = Some((place, e));
                        }
                    }
                    first.push((j, held.map(|(_, e)| e)));
                }
                if !first.is_empty() {
                    src.keeping.seated(folds, first);
                }
            }
            if same {
                g.folds[1][i] = g.folds[0][i].clone();
            }
        }
        Ok(())
    }
}

/// At most `n` entries of the order `name` after the key `after`, in key
/// order: the page every engine reads by a seek.
fn page(
    view: &dyn ProjectionView,
    name: &TypeName,
    after: &str,
    n: u32,
) -> Result<Vec<(RecordKey, Vec<u8>)>> {
    view.order_page(name, Some(&RecordKey::from(after)), n)
}

/// Every live entry of the order `name` whose group's digest is one of
/// `groups`: the transaction's own over the engine's, read in pages.
fn entries_of(
    view: &dyn ProjectionView,
    orders: Option<&Orders>,
    name: &TypeName,
    groups: &BTreeSet<String>,
) -> Result<Vec<(String, String)>> {
    const PAGE: u32 = 1024;
    let of = |key: &str| key.split('.').nth(2).is_some_and(|d| groups.contains(d));
    let mut all: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut after: Option<RecordKey> = None;
    while !orders.is_some_and(|o| o.ended) {
        let batch = view.order_page(name, after.as_ref(), PAGE)?;
        let end = batch.last().filter(|_| batch.len() == PAGE as usize);
        after = end.map(|(key, _)| key.clone());
        let theirs = batch.into_iter().filter(|(key, _)| of(key.as_str()));
        all.extend(theirs.map(|(key, e)| (key.to_string(), String::from_utf8(e).ok())));
        if after.is_none() {
            break;
        }
    }
    let mine = orders.into_iter().flat_map(|o| &o.entries);
    let mine = mine.filter(|(key, _)| of(key));
    all.extend(mine.map(|(key, e)| (key.to_string(), e.as_deref().map(str::to_owned))));
    Ok(all
        .into_iter()
        .filter_map(|(key, e)| Some((key, e?)))
        .collect())
}

/// The first live entry of the order `name` from `start` on whose key
/// begins `within`, none past them: the transaction's own entries over
/// the engine's, which are read in batches that double, so that a seek
/// past entries the transaction ended reads as many batches as it doubles.
/// Where the transaction ended the name, its own are all there is.
fn seek(
    view: &dyn ProjectionView,
    orders: Option<&Orders>,
    name: &TypeName,
    within: &str,
    start: String,
) -> Result<Option<(String, Entry)>> {
    let read = |e: &[u8]| serde_json::from_slice(e).ok();
    let parse = |e: &str| serde_json::from_str(e).ok();
    let mine = |key: &str| orders.and_then(|o| o.entries.get(key));
    let ended = orders.is_some_and(|o| o.ended);
    match mine(&start) {
        Some(Some(e)) => return Ok(parse(e).map(|e| (start, e))),
        Some(None) => {}
        None if ended => {}
        None => {
            let held = view.order(name, &start.as_str().into())?;
            if let Some(e) = held.as_ref().and_then(|e| read(e)) {
                return Ok(Some((start, e)));
            }
        }
    }
    let (mut after, mut n) = (start, 1);
    loop {
        let batch = match ended {
            true => Vec::new(),
            false => page(view, name, &after, n)?,
        };
        let end = batch
            .last()
            .filter(|_| batch.len() == n as usize)
            .map(|(key, _)| key.to_string());
        let theirs = batch.iter().filter(|(key, _)| mine(key.as_str()).is_none());
        let mut merged: BTreeMap<String, Option<Entry>> =
            theirs.map(|(key, e)| (key.to_string(), read(e))).collect();
        let to = end.as_deref().map_or(Unbounded, Included);
        let range = orders
            .into_iter()
            .flat_map(|o| o.entries.range::<str, _>((Excluded(after.as_str()), to)));
        merged.extend(range.map(|(k, e)| (k.to_string(), e.as_deref().and_then(parse))));
        for (key, e) in merged {
            match e {
                _ if !key.starts_with(within) => return Ok(None),
                Some(e) => return Ok(Some((key, e))),
                None => {}
            }
        }
        match end {
            Some(end) => (after, n) = (end, (n * 2).min(1024)),
            None => return Ok(None),
        }
    }
}

#[cfg(test)]
mod tests;
