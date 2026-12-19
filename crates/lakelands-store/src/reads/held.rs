//! The projection a read as of an earlier position reads through for a
//! reader without the `restricted` grant: each record with its hold as it
//! stands at the head, not as it stood then. A hold is about the record,
//! not the moment, so a record held now is not there at any position, and
//! one held then but released since is answered as any record is
//! (`docs/decisions/006-grants-not-roles.md`, extended, lakelands#790).
//! The head is asked once per page of records, by key, as 051 asks it of a
//! search's candidates for a holder of `only`, each record found there by
//! the name and the key it bears there ([`Since`]).
//!
//! It also refuses, to every reader, a type the head says keeps its
//! current state alone and that changed after the read's position: its
//! states then were dropped, and its head is not what it held then (137).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use lakelands_api::engine::{After, Declared, Matched, ProjectionView, Scan};
use lakelands_api::error::{Case, Error};
use lakelands_api::event::{Digest, EventBody, EventId};
use lakelands_api::ontology::RelationDecl;
use lakelands_api::quarantine::{QuarantineFilter, Quarantined};
use lakelands_api::query::{Edge, Walk};
use lakelands_api::record::StoredRecord;
use lakelands_api::seam::FeedFilter;
use lakelands_api::write::{Declaration, Proposal, ProposalFilter};

use crate::preflight::Act;
use lakelands_api::{
    Position, RecordKey, RelationName, Result, SourceId, TypeName, Value, Version,
};
use lakelands_core::engines as core_engines;

use crate::lake::Lake;

const PAGE: u32 = 1024;

/// Where a record of an earlier position stands at the head: under the
/// name its type bears there, after each rename since, and under the key
/// it bears there, after each re-key since.
pub(crate) struct Since {
    renamed: Vec<(Position, TypeName, TypeName)>,
    /// By a type's name at the head, each key a re-key since moved, and
    /// the key it bears at the head.
    moved: BTreeMap<TypeName, BTreeMap<RecordKey, RecordKey>>,
    back: BTreeMap<TypeName, BTreeMap<RecordKey, RecordKey>>,
}

impl Since {
    /// Since `at`, by the head `head` of `lake`. A re-key comes with its
    /// type's migration, which the type's declaration has been in force
    /// since: each declaration of a type made since is read, and so is the
    /// one before it, until one older than `at`.
    pub(crate) fn new(lake: &Lake, head: &dyn ProjectionView, at: Position) -> Result<Since> {
        let renamed = (lake.renames(Some(head))?.into_iter())
            .filter(|r| r.at > at)
            .filter_map(|r| Some((r.at, r.ty, r.to?)))
            .collect();
        let types = |declared: Vec<Declared>| {
            let types = declared.into_iter().filter(|d| d.since > at);
            types.filter_map(|d| match d.declaration {
                Declaration::Type(t) => Some((d.since, t.name)),
                _ => None,
            })
        };
        let rekeyed = |since: Position| -> Result<Vec<_>> {
            let event = lake.read_events(since, 1)?.into_iter().next();
            Ok(match event.map(|e| e.body) {
                Some(EventBody::Migrated { rekeyed, .. }) => rekeyed,
                _ => Vec::new(),
            })
        };
        let now: Vec<(Position, TypeName)> = types(head.declarations()?).collect();
        let mut rekeys = BTreeMap::new();
        let to = head.position().unwrap_or(Position::GENESIS);
        match head.replaced(at, to)? {
            // Each state since `at` of a type in force now under its name:
            // the head's, and those replaced since, one read for all
            // (lakelands#1064).
            Some(replaced) => {
                let named: BTreeSet<&TypeName> = now.iter().map(|(_, t)| t).collect();
                let before: Vec<(Position, TypeName)> = types(replaced).collect();
                let states = (now.iter()).chain(before.iter().filter(|(_, t)| named.contains(t)));
                for (since, _) in states {
                    if !rekeys.contains_key(since) {
                        rekeys.insert(*since, rekeyed(*since)?);
                    }
                }
            }
            None => {
                let mut due = now;
                while let Some((since, ty)) = due.pop() {
                    if rekeys.contains_key(&since) {
                        continue;
                    }
                    rekeys.insert(since, rekeyed(since)?);
                    let before = lake
                        .engine
                        .view(Some(Position(since.0 - 1)))?
                        .declarations()?;
                    due.extend(types(before).filter(|(_, t)| *t == ty));
                }
            }
        }
        let mut since = Since {
            renamed,
            moved: BTreeMap::new(),
            back: BTreeMap::new(),
        };
        // From each key a record of `at` bears now to its key then. One
        // migration moves its records at once, never one through another,
        // and a key whose record of `at` has moved away names another
        // record since, never that one.
        let mut first: BTreeMap<(TypeName, RecordKey), RecordKey> = BTreeMap::new();
        for (at, rekeyed) in rekeys {
            let mut moves = Vec::new();
            for r in rekeyed {
                let ty = since.name_after(&r.ty, at);
                let gone = (since.moved.get(&ty)).is_some_and(|m| m.contains_key(&r.from));
                let was = first.get(&(ty.clone(), r.from.clone())).cloned();
                if let Some(was) = was.or_else(|| (!gone).then(|| r.from.clone())) {
                    moves.push((ty, r.from, was, r.to));
                }
            }
            for (ty, from, _, _) in &moves {
                first.remove(&(ty.clone(), from.clone()));
            }
            for (ty, _, was, to) in moves {
                first.insert((ty.clone(), to.clone()), was.clone());
                since.moved.entry(ty).or_default().insert(was, to);
            }
        }
        for (ty, moved) in &since.moved {
            let back = moved.iter().map(|(was, to)| (to.clone(), was.clone()));
            since.back.insert(ty.clone(), back.collect());
        }
        Ok(since)
    }

    fn name_after(&self, ty: &TypeName, at: Position) -> TypeName {
        let mut name = ty.clone();
        for (_, from, to) in self.renamed.iter().filter(|r| r.0 > at) {
            if *from == name {
                name = to.clone();
            }
        }
        name
    }

    pub(crate) fn name(&self, ty: &TypeName) -> TypeName {
        self.name_after(ty, Position::GENESIS)
    }

    pub(crate) fn key(&self, name: &TypeName, key: &RecordKey) -> RecordKey {
        let moved = self.moved.get(name).and_then(|m| m.get(key));
        moved.unwrap_or(key).clone()
    }

    /// The key at the earlier position of the record at `key` of the type
    /// named `name` at the head: the key a re-key since moved it from, or
    /// `key` itself. `None` where a re-key moved the earlier position's
    /// record at `key` away, so that `key` names another record now.
    pub(crate) fn key_then(&self, name: &TypeName, key: &RecordKey) -> Option<RecordKey> {
        if let Some(was) = self.back.get(name).and_then(|b| b.get(key)) {
            return Some(was.clone());
        }
        let away = self.moved.get(name).is_some_and(|m| m.contains_key(key));
        (!away).then(|| key.clone())
    }
}

pub(crate) struct HeldNow<'a> {
    lake: &'a Lake,
    then: Box<dyn ProjectionView + 'a>,
    head: Rc<dyn ProjectionView + 'a>,
    since: Rc<Since>,
    /// The head's shape: what computes the types kept alone.
    shape: std::sync::Arc<crate::lake::Shape>,
    /// Whether the holds are read at the head: not for a reader with the
    /// `restricted` grant.
    hold: bool,
    /// The types the head keeps the current state of alone, each with
    /// whether it changed after `then`, once a read asks.
    alone: RefCell<BTreeMap<TypeName, Option<bool>>>,
    /// The act whose report this view reads, if it is one: a read of a
    /// type kept alone that changed since makes the report stale.
    stale: Option<Act>,
    /// Whether a type kept alone that changed since is judged by key, as
    /// a proposal's accept judges it: a key changed since is a conflict,
    /// one unchanged reads its head state, the state it held then.
    by_key: bool,
}

/// `then`, a view of `lake` at an earlier position, as a read by a reader
/// who `hold`s by the head reads it: through [`HeldNow`] where it holds
/// or the head keeps a type's current state alone, else as it is.
pub(crate) fn past<'a>(
    lake: &'a Lake,
    then: Box<dyn ProjectionView + 'a>,
    ranks: Option<&super::Head<'a>>,
    hold: bool,
) -> Result<Box<dyn ProjectionView + 'a>> {
    // The head's shape is known: a reader who does not hold, of a lake
    // with no type alone, reads the view as it is, at no cost.
    if !hold {
        let shape = match ranks {
            Some(h) => lake.shape(h.view.as_ref())?,
            None => lake.shape(lake.engine.view(None)?.as_ref())?,
        };
        if !shape.ontology.types.values().any(|e| e.decl.head_only) {
            return Ok(then);
        }
    }
    let mut held = HeldNow::new(lake, then, ranks)?;
    held.hold = hold;
    Ok(Box::new(held))
}

/// `then`, the view at a proposal's position, as its accept reads it: a
/// record of a type kept alone that changed since is read where its key
/// is unchanged, its key changed since being a `Conflict` (137).
pub(crate) fn judged<'a>(
    lake: &'a Lake,
    then: Box<dyn ProjectionView + 'a>,
) -> Result<Box<dyn ProjectionView + 'a>> {
    let shape = lake.shape(lake.engine.view(None)?.as_ref())?;
    if !shape.ontology.types.values().any(|e| e.decl.head_only) {
        return Ok(then);
    }
    let mut held = HeldNow::new(lake, then, None)?;
    (held.hold, held.by_key) = (false, true);
    Ok(Box::new(held))
}

/// Whether an event `about` came after `asked` through `to`: `head`'s
/// feed index answers as far as it has decided, the log after.
pub(crate) fn touched(
    lake: &Lake,
    head: &dyn ProjectionView,
    about: &FeedFilter,
    (asked, to): (Position, Position),
) -> Result<bool> {
    let m = head.matching(about, asked.next(), to, 1)?;
    if !m.positions.is_empty() {
        return Ok(true);
    }
    let from = m.through.map_or(asked, |t| t.max(asked)).next();
    for page in lake.pages(from) {
        for e in page?.into_iter().filter(|e| e.position <= to) {
            let of = lakelands_core::feed::about(&e.body);
            if lakelands_core::feed::admits(about, e.body.kind(), &of) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// `then`, the view at a report's position, as [`past`] reads it for a
/// reader who holds by its own position, a refused read being `act`'s
/// stale report: what the report counted moved (137).
pub(crate) fn reported<'a>(
    lake: &'a Lake,
    then: Box<dyn ProjectionView + 'a>,
    act: Act,
) -> Result<Box<dyn ProjectionView + 'a>> {
    let mut held = HeldNow::new(lake, then, None)?;
    (held.hold, held.stale) = (false, Some(act));
    Ok(Box::new(held))
}

impl<'a> HeldNow<'a> {
    /// `then`, a view of `lake` at an earlier position, read as held now.
    /// Where the read has `ranks`, a search's head, the holds are read from
    /// that head's one view, with the moves it found: a view of its own,
    /// opened later, could hold a re-key the moves do not know of.
    pub(crate) fn new(
        lake: &'a Lake,
        then: Box<dyn ProjectionView + 'a>,
        ranks: Option<&super::Head<'a>>,
    ) -> Result<Self> {
        let (head, since) = match ranks {
            Some(h) => (h.view.clone(), h.since.clone()),
            None => {
                let head: Rc<dyn ProjectionView + 'a> = Rc::from(lake.engine.view(None)?);
                let at = then.position().unwrap_or(Position::GENESIS);
                let since = Rc::new(Since::new(lake, head.as_ref(), at)?);
                (head, since)
            }
        };
        let shape = lake.shape(head.as_ref())?;
        let alone = (shape.ontology.types.values())
            .filter(|e| e.decl.head_only)
            .map(|e| (e.decl.name.clone(), None));
        let alone = RefCell::new(alone.collect());
        let hold = true;
        Ok(HeldNow {
            lake,
            then,
            head,
            since,
            shape,
            hold,
            alone,
            stale: None,
            by_key: false,
        })
    }

    /// Refuse `ty` where the head keeps its current state alone and an
    /// event about it came after this position: the feed's index answers,
    /// else the log (137).
    fn kept(&self, ty: &TypeName) -> Result<()> {
        let Some(asked) = self.moved(ty)? else {
            return Ok(());
        };
        match self.stale {
            Some(act) => Err(act.stale()),
            None => Err(Error::invalid(Case::HeadOnlyPast {
                ty: ty.clone(),
                position: asked,
            })),
        }
    }

    /// [`Self::kept`] for a read of `keys`, judged by key where the view
    /// is a proposal's: a key of `ty` changed since is a `Conflict`, one
    /// unchanged holds at the head the state it held then.
    fn kept_keys(&self, ty: &TypeName, keys: &[RecordKey]) -> Result<()> {
        if !self.by_key {
            return self.kept(ty);
        }
        let (Some(asked), Some(to)) = (self.moved(ty)?, self.head.position()) else {
            return Ok(());
        };
        let name = self.since.name(ty);
        for key in keys {
            let at = self.since.key(&name, key);
            let now = self.head.get(&name, &at)?;
            let since = match &now {
                Some(r) => r.position > asked,
                None => {
                    let about = FeedFilter {
                        types: vec![name.clone()],
                        keys: vec![at],
                        ..Default::default()
                    };
                    self.touched(&about, asked, to)?
                }
            };
            if since {
                let version = |r: Option<StoredRecord>| r.map_or(Version(0), |r| r.version);
                let expected = version(self.then.get(ty, key)?);
                let actual = version(now);
                return Err(Error::Conflict { expected, actual });
            }
        }
        Ok(())
    }

    /// Whether an event `about` came after `asked` through `to`: the
    /// feed's index answers as far as it has decided, the log after.
    fn touched(&self, about: &FeedFilter, asked: Position, to: Position) -> Result<bool> {
        touched(self.lake, self.head.as_ref(), about, (asked, to))
    }

    /// The position asked where the head keeps `ty`'s current state alone
    /// and it changed after it.
    fn moved(&self, ty: &TypeName) -> Result<Option<Position>> {
        let name = self.since.name(ty);
        let (Some(asked), Some(to)) = (self.then.position(), self.head.position()) else {
            return Ok(None);
        };
        let Some(known) = self.alone.borrow().get(&name).copied() else {
            return Ok(None);
        };
        let changed = match known {
            Some(changed) => changed,
            None => {
                let changed = self.changed(&name, asked, to)?;
                self.alone.borrow_mut().insert(name, Some(changed));
                changed
            }
        };
        Ok(changed.then_some(asked))
    }

    /// Whether an event after `asked` through `to` put a state of the type
    /// named `name`, dropping the one before: one about it, an output
    /// filling one of its fields, a function it computes by declared again,
    /// a re-key it refers to. The feed's index answers as far as it has
    /// decided, the log after.
    fn changed(&self, name: &TypeName, asked: Position, to: Position) -> Result<bool> {
        let about = FeedFilter {
            types: vec![name.clone()],
            ..Default::default()
        };
        let m = self.head.matching(&about, asked.next(), to, 1)?;
        if !m.positions.is_empty() {
            return Ok(true);
        }
        let decided = m.through.unwrap_or(asked);
        let others = FeedFilter {
            kinds: ["output_recorded", "declared", "migrated"]
                .map(Into::into)
                .into(),
            ..Default::default()
        };
        let mut from = asked.next();
        while from <= decided {
            let k = self.head.matching(&others, from, decided, 64)?;
            let read = self.lake.read_these(&k.positions)?;
            if read.iter().any(|e| self.fills(name, &e.body)) {
                return Ok(true);
            }
            match k.through {
                Some(t) => from = t.next(),
                None => break,
            }
        }
        for page in self.lake.pages(from) {
            for e in page?.into_iter().filter(|e| e.position <= to) {
                let kind = e.body.kind();
                let about = lakelands_core::feed::admits(
                    &about,
                    kind,
                    &lakelands_core::feed::about(&e.body),
                );
                if about || self.fills(name, &e.body) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Whether `body` puts a state of the type named `name` though the feed
    /// does not name it: a fill of its field, a function it computes by, a
    /// re-key of a type it refers to, whose step rewrites its references.
    fn fills(&self, name: &TypeName, body: &EventBody) -> bool {
        match body {
            EventBody::Migrated { rekeyed, .. } => {
                let moved: BTreeSet<TypeName> =
                    rekeyed.iter().map(|r| self.since.name(&r.ty)).collect();
                let decl = self.shape.ontology.types.get(name).map(|e| &e.decl);
                // As the step reaches a type (`rekey::moved_references`).
                let refers = |d: &lakelands_api::ontology::TypeDecl| {
                    d.fields.iter().any(|f| {
                        f.ty.kind == lakelands_api::ontology::StorageKind::Reference
                            && f.ty.target.as_ref().is_some_and(|t| moved.contains(t))
                    })
                };
                moved.contains(name) || decl.is_some_and(refers)
            }
            EventBody::OutputRecorded {
                field: Some((ty, ..)),
                ..
            } => ty == name || self.since.name(ty) == *name,
            EventBody::Declared {
                declaration: d @ Declaration::Function(_),
                ..
            } => crate::lake::computes_again(&self.shape.ontology, d).contains(name),
            _ => false,
        }
    }

    /// `rows` of `ty`, each with its hold at the head.
    fn now(&self, ty: &TypeName, rows: Vec<StoredRecord>) -> Result<Vec<StoredRecord>> {
        if rows.is_empty() || !self.hold {
            return Ok(rows);
        }
        let name = self.since.name(ty);
        let keys: Vec<RecordKey> = rows.iter().map(|r| self.since.key(&name, &r.key)).collect();
        Ok(held_as(rows, &keys, self.head.get_many(&name, &keys)?))
    }
}

/// `rows`, each held as the record at its key in `head` is, and one with
/// no record there as it was: a record is never released by not being
/// found.
fn held_as(
    mut rows: Vec<StoredRecord>,
    keys: &[RecordKey],
    head: Vec<StoredRecord>,
) -> Vec<StoredRecord> {
    let held: BTreeMap<RecordKey, bool> = head.into_iter().map(|r| (r.key, r.restricted)).collect();
    for (r, key) in rows.iter_mut().zip(keys) {
        r.restricted = held.get(key).copied().unwrap_or(r.restricted);
    }
    rows
}

impl ProjectionView for HeldNow<'_> {
    fn position(&self) -> Option<Position> {
        self.then.position()
    }

    fn declarations(&self) -> Result<Vec<Declared>> {
        self.then.declarations()
    }

    fn replaced(&self, from: Position, to: Position) -> Result<Option<Vec<Declared>>> {
        self.then.replaced(from, to)
    }

    fn get(&self, ty: &TypeName, key: &RecordKey) -> Result<Option<StoredRecord>> {
        self.kept_keys(ty, std::slice::from_ref(key))?;
        let row = self.then.get(ty, key)?.into_iter().collect();
        Ok(self.now(ty, row)?.pop())
    }

    fn order(&self, name: &TypeName, key: &RecordKey) -> Result<Option<Vec<u8>>> {
        self.then.order(name, key)
    }

    fn order_page(
        &self,
        name: &TypeName,
        after: Option<&RecordKey>,
        n: u32,
    ) -> Result<Vec<(RecordKey, Vec<u8>)>> {
        self.then.order_page(name, after, n)
    }

    /// The engine selects what the hold then would not, and a page without
    /// the records held now is read on until it is full: a short page is
    /// the last.
    fn scan(&self, ty: &TypeName, scan: &Scan) -> Result<Vec<StoredRecord>> {
        self.kept(ty)?;
        if !self.hold {
            return self.then.scan(ty, scan);
        }
        let mut asked = Scan {
            restricted: true,
            ..scan.clone()
        };
        let (want, mut out) = (scan.limit as usize, Vec::new());
        loop {
            let rows = self.then.scan(ty, &asked)?;
            let full = want > 0 && rows.len() >= asked.limit as usize;
            if let Some(last) = rows.last() {
                let values = (scan.order_by.iter())
                    .map(|o| core_engines::sort_value(last, o).unwrap_or(Value::Null));
                let key = last.key.clone();
                asked.after = Some(After {
                    values: values.collect(),
                    key,
                });
            }
            let rows = self.now(ty, rows)?.into_iter();
            out.extend(rows.filter(|r| scan.restricted || !r.restricted));
            if !full || out.len() >= want {
                out.truncate(want);
                return Ok(out);
            }
        }
    }

    fn count(&self, ty: &TypeName, scan: &Scan) -> Result<u64> {
        self.kept(ty)?;
        if scan.restricted || !self.hold {
            return self.then.count(ty, scan);
        }
        let mut page = Scan {
            order_by: Vec::new(),
            after: None,
            limit: PAGE,
            ..scan.clone()
        };
        let mut n = 0;
        loop {
            let rows = self.scan(ty, &page)?;
            n += rows.len() as u64;
            match rows.last() {
                Some(last) if rows.len() == PAGE as usize => {
                    let key = last.key.clone();
                    page.after = Some(After {
                        values: Vec::new(),
                        key,
                    });
                }
                _ => return Ok(n),
            }
        }
    }

    fn get_many(&self, ty: &TypeName, keys: &[RecordKey]) -> Result<Vec<StoredRecord>> {
        self.kept_keys(ty, keys)?;
        self.now(ty, self.then.get_many(ty, keys)?)
    }

    fn edges(
        &self,
        ty: &TypeName,
        keys: &[RecordKey],
        relation: Option<&RelationName>,
        walk: Walk,
    ) -> Result<Vec<Vec<Edge>>> {
        // An edge a reference field carries is read from its owner's state
        // then, refused where that owner is kept alone and changed since; a
        // link type keeps its history, and a derived relation reads through
        // `get` and `find`, refused there (137).
        let carried = |r: &RelationDecl| r.via.is_some() && relation.is_none_or(|n| *n == r.name);
        let (name, types) = (self.since.name(ty), &self.shape.ontology.types);
        let owns = types
            .get(&name)
            .is_some_and(|e| e.decl.relations.iter().any(carried));
        if walk != Walk::In && owns {
            self.kept_keys(ty, keys)?;
        }
        for e in types.values().filter(|_| walk != Walk::Out) {
            if e.decl
                .relations
                .iter()
                .any(|r| r.target == name && carried(r))
            {
                self.kept(&e.decl.name)?;
            }
        }
        self.then.edges(ty, keys, relation, walk)
    }

    fn proposals(&self, filter: &ProposalFilter) -> Result<Vec<Proposal>> {
        self.then.proposals(filter)
    }

    fn quarantined(&self, filter: &QuarantineFilter) -> Result<Vec<Quarantined>> {
        self.then.quarantined(filter)
    }

    fn proposals_before(
        &self,
        filter: &ProposalFilter,
        before: Option<Position>,
    ) -> Result<Option<Vec<Proposal>>> {
        self.then.proposals_before(filter, before)
    }

    fn is_member(&self, set: &str, ty: &TypeName, key: &RecordKey) -> Result<bool> {
        self.then.is_member(set, ty, key)
    }

    fn members(&self, set: &str, ty: &TypeName) -> Result<BTreeSet<RecordKey>> {
        self.then.members(set, ty)
    }

    fn applied(&self, id: &EventId) -> Result<Option<Position>> {
        self.then.applied(id)
    }

    fn output(&self, seam: &str, input: &Digest) -> Result<Option<(Position, Value)>> {
        self.then.output(seam, input)
    }

    fn matching(
        &self,
        filter: &FeedFilter,
        from: Position,
        through: Position,
        limit: u32,
    ) -> Result<Matched> {
        self.then.matching(filter, from, through, limit)
    }

    fn of_source(
        &self,
        source: &SourceId,
        from: Position,
        through: Position,
        limit: u32,
    ) -> Result<Matched> {
        self.then.of_source(source, from, through, limit)
    }

    fn thinned_acts(&self, ty: &TypeName) -> Result<Vec<lakelands_api::read::ThinnedAct>> {
        self.then.thinned_acts(ty)
    }

    fn thinned_at(
        &self,
        ty: &TypeName,
        key: &RecordKey,
    ) -> Result<Option<lakelands_api::time::Timestamp>> {
        self.then.thinned_at(ty, key)
    }
}

#[cfg(test)]
mod tests;
