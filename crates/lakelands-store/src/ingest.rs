//! `ingest`: a stream of records, each from the call's source or its
//! own, in group-commit windows.
//!
//! Records are taken from the stream into a window until it holds the
//! call's `commit_window` records, else the lake's
//! `commit_window_events`, or 2 ms have passed since its first record;
//! the window is then decided whole and appended durably, and answers one
//! [`Committed`] with the position its last event took and the call's
//! delivery: the caller's, else `d<first position>`, the position of the
//! first event the call appended. Every `record_ingested` of the call
//! carries it in its envelope, or the delivery its record names: one call
//! may carry many deliveries, each taken back alone (087). A window is all or nothing: if one of its
//! records is refused, nothing of the window is appended, the refusal is
//! the stream's next item and the stream ends — the caller's own offset
//! says where to resume
//! (`docs/decisions/016-two-write-doors-by-origin.md`).
//!
//! **Idempotency by content.** A record's event id is derived from its
//! source, type, key, the record's version before it and its (checked)
//! values (`docs/log-format.md` §3). A record whose id is already in the
//! log, or earlier in the same window, appends nothing and is counted as a
//! duplicate; so does a record that would change no field — a full
//! re-import of unchanged data appends nothing. At-least-once delivery is
//! therefore safe. A window is judged first, then asks the projection for
//! all its ids in one call, and is judged again where one is applied. The
//! unchanged test comes after the door's: a record that carries a field
//! outside the source's authority is refused, not counted as a duplicate. A value that returns after a change is a new write, and
//! the same key with different values moves its version on, within a
//! window too, in stream order.

pub(crate) mod held;

use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures_core::Stream;
use lakelands_api::catalog::{CommitStream, SourceStream};
use lakelands_api::engine::ProjectionView;
use lakelands_api::error::{Act, Case, Place, Refusal, Said, Situation, Written, lock};
use lakelands_api::event::{EventBody, EventId, Sealed};
use lakelands_api::id::KeyId;
use lakelands_api::principal::WriteContext;
use lakelands_api::quarantine::{
    ClosedWhy, HostRefused, QuarantineClose, QuarantineFilter, QuarantineFull, QuarantineId,
    QuarantineState, Quarantined, Quarantining,
};
use lakelands_api::record::{Origin, StoredRecord};
use lakelands_api::seam::DataKey;
use lakelands_api::write::{Committed, IngestOpts};
use lakelands_api::{
    ConstraintName, DeliveryId, Error, Missing, Position, Principal, RecordKey, Result, SourceId,
    SourceRecord, Timestamp, TypeName,
};
use lakelands_core::sight::{Door, Sight};

use crate::backed::Awaited;
use crate::exec::{self, Turn};
use crate::lake::{Lake, Reads, Writer};
use crate::log::{self, Draft};
use crate::purge::made_by;
use crate::quarantine::{close_of, landing, there};
use crate::sealing::turns;
use crate::writes::{Call, Decide, Hold, RecordPlan};
use lakelands_core::{canonical, links};

/// How long a window waits for more records after its first.
const WINDOW: Duration = Duration::from_millis(2);

/// The keys of a call sealed apart, one per source and delivery it writes
/// for, none naming the call's own, made before the first window that
/// seals a value of the pair and kept for its every window (065, 087);
/// each marked while it is made by a window whose append has not named it
/// yet (126).
pub type Apart = std::sync::Mutex<BTreeMap<Pair, (KeyId, DataKey, bool)>>;

/// A source and the delivery a record names, none for the call's.
type Pair = (SourceId, Option<DeliveryId>);

/// The keys a call keeps apart, and the call's delivery, which names a
/// pair across calls where its record names none (126).
type Within<'a> = (&'a Apart, &'a DeliveryId);

/// The sources forgotten, which write nothing (058).
type Forgotten = BTreeMap<SourceId, String>;

/// What a record is judged against: the lake, its writer, the view, and
/// the sources forgotten.
type Had<'h> = (&'h Lake, &'h Writer, &'h dyn ProjectionView, &'h Forgotten);

/// The record's own source, else the call's, and the delivery it names.
fn pair_of(r: &SourceRecord, source: &SourceId) -> Pair {
    (
        r.source.as_ref().unwrap_or(source).clone(),
        r.delivery.clone(),
    )
}

/// How a call quarantines (085): whether it does, the host's run that
/// keys its records in place of their delivery, and the host's refusal of
/// them where the call is the host's door's, which ingests none.
type Quarantine = (bool, Option<DeliveryId>, Option<Error>);

/// How a window writes: its values sealed apart, its records compared
/// whole, the call written all or nothing, and a conflict refusing the
/// call whole (135).
type Writes<'a> = (Option<&'a Apart>, bool, bool, bool);

/// `Writes` with the values sealed apart in the call's delivery.
type Sealing<'a> = (Option<Within<'a>>, bool, bool, bool);

/// Decide and append one window, in the call's `delivery` where one is
/// named or decided already, its values sealed apart too where `apart`
/// keeps the call's keys; `places` holds each record's place among the
/// call's records of its delivery, or of the run where one is named. It
/// answers too the id of each record it quarantined or found
/// quarantined so already.
fn window(
    lake: &Turn<'_>,
    who: &Principal,
    how: (WriteContext, Option<DeliveryId>, Writes<'_>, Quarantine),
    source: &SourceId,
    records: (u64, Vec<SourceRecord>, Vec<u64>),
) -> Result<(Committed, Vec<QuarantineId>)> {
    crate::writes::check_context(lake, &how.0, who)?;
    let mut w = lake.for_write()?;
    let _window = lake.keys.window();
    let (apart, mut named) = (how.2.0, BTreeSet::new());
    let answer = decide(lake, (&mut w, &mut named), who, how, source, records);
    // An append the engine was given may have committed, though it or its
    // fold failed, unless the engine says it appended nothing (126).
    let stands = answer.as_ref().err().is_none_or(|e| !appended_nothing(e));
    if let Some(apart) = apart {
        settle(lake, apart, stands.then_some(&named));
    }
    answer
}

/// Whether `e`, a refused append's, says the engine appended nothing: the
/// lease was gone before any commit was sent.
fn appended_nothing(e: &Error) -> bool {
    let nothing = Some(Act::Appended);
    matches!(e.situation(), Some(Situation::LeaseNotHeld { undone, .. }
        | Situation::LeaseStale { undone, .. }) if *undone == nothing)
}

/// After a window answers, each key it made that its append, committed or
/// in doubt, names stands as the call's; every other seals nothing and is
/// destroyed: refused, a duplicate's, or the append's that did not
/// commit (126). One the key store fails to destroy names nothing, so it
/// opens nothing.
fn settle(lake: &Lake, apart: &Apart, named: Option<&BTreeSet<KeyId>>) {
    let mut gone = Vec::new();
    lock(apart).retain(|(source, _), (id, _, made)| {
        let stands = !*made || named.is_some_and(|n| n.contains(id));
        if !stands {
            gone.push((source.clone(), id.clone()));
        }
        *made = false;
        stands
    });
    for (source, id) in gone {
        let _ = lake.keys.destroy_apart(&source, &[id]);
    }
}

/// [`window`]'s judgement and append under the writer `w`, the keys apart
/// its append names kept in `named`.
fn decide(
    lake: &Turn<'_>,
    (w, named): (&mut Writer, &mut BTreeSet<KeyId>),
    who: &Principal,
    (context, delivery, (apart, whole, once, refuse), (quarantine, run, host)): (
        WriteContext,
        Option<DeliveryId>,
        Writes<'_>,
        Quarantine,
    ),
    source: &SourceId,
    (first, records, places): (u64, Vec<SourceRecord>, Vec<u64>),
) -> Result<(Committed, Vec<QuarantineId>)> {
    // Under the writer, so through every rename the lake has folded, and
    // with its references as the head's types show them (024, extended).
    let who = (lake
        .sight(who.clone(), (None, false), None, &w.ontology)?
        .0
        .who())
    .clone();
    let (who, followed) = (&who, None);
    let call = Call {
        lake,
        who,
        context,
        followed,
        shown: None,
    };
    let view = lake.engine.view(None)?;
    let now = lake.clock(w);
    let next = w.tip.as_ref().map_or(Position::GENESIS, |t| t.0.next());
    // A record quarantined is keyed by the call's delivery, which this
    // window's append decides where none is yet (085).
    let keyed: DeliveryId = delivery
        .clone()
        .unwrap_or_else(|| format!("d{next}").into());
    let quarantine = quarantine.then_some(Asked {
        call: &keyed,
        run: run.as_ref(),
        max: lake.limits.quarantined_max,
        host: host.as_ref(),
    });
    // The window is judged taking no id as applied, and the ids it asked
    // are asked in one call; where one is applied, the window is judged
    // again, each id asked as the record meets it, so every record is
    // judged as its own ask would have it (lakelands#1036).
    let mut asks = Asks::default();
    let apart = apart.map(|a| (a, &keyed));
    let judged = loop {
        let judged = judge(
            (&call, (apart, whole, once, refuse), quarantine),
            w,
            (view.as_ref(), now),
            (source, first, &records, &places),
            &mut asks,
        );
        // An outage too: the judgement may have met it past a record that
        // an applied id refuses.
        if asks.found.is_some() || asks.asked.is_empty() {
            break judged;
        }
        let held = view.applied_many(&asks.asked)?.into_iter();
        let found: BTreeMap<_, _> = (asks.asked.drain(..).zip(held))
            .map(|(id, at)| (id, at.is_some()))
            .collect();
        if !found.values().any(|held| *held) {
            break judged;
        }
        asks.found = Some(found);
    };
    let Judged {
        mut drafts,
        reads,
        committed,
        duplicates,
        quarantined,
        held,
        addressed,
        ids,
    } = judged?;
    drop(view);
    let delivery = delivery.or_else(|| (!drafts.is_empty()).then_some(keyed));
    let ingested = |d: &&mut Draft| {
        matches!(
            d.body,
            EventBody::RecordIngested { .. } | EventBody::RecordQuarantined { .. }
        )
    };
    for d in drafts.iter_mut().filter(ingested) {
        d.delivery = d.delivery.take().or_else(|| delivery.clone());
    }
    // A window that appends nothing committed no record, and answers the head.
    let position = if drafts.is_empty() {
        w.tip.as_ref().map_or(Position::GENESIS, |t| t.0)
    } else {
        let seals = drafts.iter().filter_map(|d| d.sealed.as_ref());
        let seals: Vec<_> = seals.flat_map(|s| s.apart.iter().cloned()).collect();
        let drafts = lake.closing(w, drafts)?;
        let stamped = lake.stamp(w, drafts)?;
        // Refused before here, the append named no key; from here it may
        // commit, and the keys it names stand (126).
        named.extend(seals);
        let events = lake.append_stamped(w, stamped, reads)?;
        events.last().expect("appended").position
    };
    let committed = Committed {
        position,
        records: committed,
        duplicates,
        delivery,
        quarantined,
        held,
        addressed,
    };
    Ok((committed, ids))
}

/// What a judgement of a window takes as applied: at first no id, each it
/// meets kept in `asked`; judged again, the answers `found` for those, and
/// any other id asked as the record meets it.
#[derive(Default)]
struct Asks {
    asked: Vec<EventId>,
    found: Option<BTreeMap<EventId, bool>>,
}

impl Asks {
    fn applied(&mut self, view: &dyn ProjectionView, id: &EventId) -> Result<bool> {
        match self.found.as_ref().map(|found| found.get(id)) {
            None => {
                self.asked.push(id.clone());
                Ok(false)
            }
            Some(Some(held)) => Ok(*held),
            Some(None) => Ok(view.applied(id)?.is_some()),
        }
    }
}

/// The window's records judged: their drafts, the reads they rest on, how
/// many were written and counted duplicates, the stream index of each
/// it quarantined and of each it found already held, and the id of each it quarantined or found so.
struct Judged {
    drafts: Vec<Draft>,
    reads: Reads,
    committed: u32,
    duplicates: u32,
    quarantined: Vec<u64>,
    held: Vec<u64>,
    addressed: Vec<(u64, RecordKey)>,
    ids: Vec<QuarantineId>,
}

/// What a call that quarantines asks: the delivery that keys its records,
/// the host's run in its place, the bound, and the host's refusal.
#[derive(Clone, Copy)]
struct Asked<'a> {
    call: &'a DeliveryId,
    run: Option<&'a DeliveryId>,
    max: u32,
    host: Option<&'a Error>,
}

/// The quarantined records a window has met, as it leaves them, over the
/// projection's: each it wrote a version of or closed, and per source how
/// many are open, the projection's count and the window's change.
struct Rows<'a> {
    /// What the call asks, where it quarantines.
    asked: Option<Asked<'a>>,
    rows: BTreeMap<QuarantineId, Quarantined>,
    open: BTreeMap<SourceId, (usize, i64)>,
}

impl Rows<'_> {
    fn row(&self, view: &dyn ProjectionView, id: &QuarantineId) -> Result<Option<Quarantined>> {
        crate::quarantine::row(view, &self.rows, id)
    }

    /// `source`'s open rows, as the projection counts them up to the
    /// bound and past it by one, and as the window opened and closed them.
    fn open(&mut self, view: &dyn ProjectionView, source: &SourceId) -> Result<&mut (usize, i64)> {
        if !self.open.contains_key(source) {
            let max = self.asked.map_or(0, |a| a.max);
            let open = QuarantineFilter {
                source: Some(source.clone()),
                state: Some(QuarantineState::Open),
                limit: Some(max.saturating_add(1)),
                ..QuarantineFilter::default()
            };
            let stored = view.quarantined(&open)?.len();
            self.open.insert(source.clone(), (stored, 0));
        }
        Ok(self.open.get_mut(source).expect("counted"))
    }

    /// The open rows at `at`, of any source, closed as a record lands
    /// there, as [`Lake::closing`] closes them after the window's append:
    /// their places under the bound are free to the window's next
    /// refusal, as to the next window's (085).
    fn landed(
        &mut self,
        view: &dyn ProjectionView,
        (ty, key): (TypeName, RecordKey),
    ) -> Result<()> {
        let at = QuarantineFilter {
            ty: Some(ty),
            key: Some(key),
            state: Some(QuarantineState::Open),
            ..QuarantineFilter::default()
        };
        for q in crate::quarantine::rows(view, &self.rows, &at)? {
            self.open(view, &q.id.source)?.1 -= 1;
            let close = QuarantineClose {
                why: ClosedWhy::Landed,
                position: q.position,
            };
            self.rows
                .insert(q.id.clone(), crate::quarantine::closed(q, close));
        }
        Ok(())
    }
}

/// The open quarantined record of `source` the record `r` resubmits,
/// there to its writer, where it names one (085); one it names that is not
/// is refused as one that never was.
fn resubmitted(
    d: &Decide<'_>,
    (view, rows): (&dyn ProjectionView, &Rows<'_>),
    r: &SourceRecord,
    source: &SourceId,
) -> Result<Option<Quarantined>> {
    let Some(rs) = &r.resubmits else {
        return Ok(None);
    };
    if let Some(own) = &r.source {
        crate::writes::check_source(own)?;
    }
    let id = QuarantineId {
        source: source.clone(),
        delivery: rs.delivery.clone(),
        index: rs.index,
    };
    if let Some(q) = rows.row(view, &id)?.filter(|q| q.closed.is_none()) {
        let live = view.get(&q.ty, &q.key)?;
        if there(&d.at.sight, live.as_ref(), &q) {
            return Ok(Some(q));
        }
    }
    Err(Error::NotFound {
        missing: Missing::Quarantined { id },
    })
}

fn judge(
    (call, (apart, whole, all, refuse), quarantine): (&Call<'_>, Sealing<'_>, Option<Asked<'_>>),
    w: &Writer,
    (view, now): (&dyn ProjectionView, Timestamp),
    (source, first, records, places): (&SourceId, u64, &[SourceRecord], &[u64]),
    asks: &mut Asks,
) -> Result<Judged> {
    let lake = call.lake;
    // A forgotten source is never given a key again, and writes nothing
    // (058).
    let forgotten = crate::lake::forgotten_list(view, &Default::default())?;
    let mut d = call.decide(w, view, now, 0);
    (d.door, d.envelope.origin) = (Door::Source, Origin::Source);
    let mut seen: BTreeSet<EventId> = BTreeSet::new();
    let mut drafts = Vec::new();
    let mut committed = 0u32;
    let mut duplicates = 0u32;
    let mut held = Vec::new();
    // The window's records as the projection holds them, read a type at a
    // time rather than one by one; a key the window names twice is read
    // once, and its second record still reads the first as planned. Only
    // the records up to the first whose type or key the loop refuses are
    // read, so a key no engine can hold is refused, not sent.
    let mut keys: BTreeMap<&lakelands_api::TypeName, Vec<_>> = Default::default();
    let formed = |r: &&SourceRecord| {
        d.at.sight.ty(&r.ty).is_ok() && crate::writes::check_key(&r.key).is_ok()
    };
    // Where the call quarantines, the window goes on past a record so
    // refused, and every formed record is read.
    // A call that refuses whole on a conflict compares every record's
    // version, so it reads them all too (135).
    let primed: Vec<_> = match (quarantine, refuse) {
        (None, false) => records.iter().take_while(formed).collect(),
        _ => records.iter().filter(formed).collect(),
    };
    for r in &primed {
        keys.entry(&r.ty).or_default().push(r.key.clone());
    }
    // The targets the written references of those records name, read the
    // same way: each reference is still judged from the same view.
    let mut targets: BTreeMap<&lakelands_api::TypeName, Vec<_>> = Default::default();
    for r in &primed {
        let decl = d.at.sight.ty(&r.ty).expect("a formed record names a type");
        for f in &decl.fields {
            let named = (f.ty.target.as_ref()).zip(r.fields.get(&f.name).and_then(|v| v.as_str()));
            // Only a key an engine can hold is read; any other value is
            // judged as before.
            let named = named.map(|(target, to)| (target, RecordKey::from(to)));
            if let Some((target, to)) = named.filter(|(_, to)| crate::writes::check_key(to).is_ok())
            {
                targets.entry(target).or_default().push(to);
            }
        }
    }
    for (ty, keys) in keys.into_iter().chain(targets) {
        d.pending.prime(view, ty, &keys)?;
    }
    if let Some(apart) = apart {
        ask_apart((lake, w, view), apart, (&d, &forgotten), source, records);
    }
    // The keys of an insert-only type this window writes, each once.
    let mut once = BTreeSet::new();
    let mut ciphers = crate::sealing::Ciphers::default();
    let mut rows = Rows {
        asked: quarantine,
        rows: BTreeMap::new(),
        open: BTreeMap::new(),
    };
    let (mut quarantined, mut ids) = (Vec::new(), Vec::new());
    let last: BTreeMap<_, _> = (records.iter().enumerate())
        .map(|(i, r)| ((&r.ty, &r.key), i))
        .collect();
    let mut addressed = Vec::new();
    // Where the call refuses whole on a conflict and does not quarantine,
    // the first refusal not a conflict, kept while versions are compared.
    let mut refused = None;
    for (i, (r, place)) in records.iter().zip(places).enumerate() {
        let index = first + i as u64;
        // A set is judged over a call written all or nothing: the door
        // refuses a record of a set outside one, quarantine or not (124).
        if let (false, Ok(decl)) = (all, d.at.sight.ty(&r.ty)) {
            d.whole_call(decl)
                .map_err(|e| ingested(e, index, first, r))?;
        }
        let pair = pair_of(r, source);
        // The record's own source, else the call's: its event and its id.
        let source = r.source.as_ref().unwrap_or(source);
        let target = resubmitted(&d, (view, &rows), r, source);
        let target = target.map_err(|e| ingested(e, index, first, r))?;
        let from = drafts.len();
        // The host's refusal is the record's, past what keeps one from
        // quarantine: it is not judged by the type's rules (085, extended).
        let host = quarantine.and_then(|a| a.host);
        let judged = host.map(|e| gate(&d, r, source, &forgotten).and(Err(e.clone())));
        // The record's door is its source's, whatever judges it first.
        d.envelope.source = Some(source.clone());
        let by = r.by.as_ref();
        let by = by.or_else(|| target.as_ref().and_then(|q| q.by.as_ref()));
        let judged = judged.unwrap_or_else(|| {
            let insert_only = d.at.sight.ty(&r.ty)?.insert_only;
            d.pending.step = i;
            let ledger = Ledger {
                now,
                apart,
                pair: &pair,
                ciphers: &mut ciphers,
                seen: &seen,
                asks: &mut *asks,
                whole,
            };
            let hold: &mut Hold<'_> =
                &mut |d, decl, live, after, sent| d.constraints_hold(decl, live, after, sent);
            let had: Had<'_> = (lake, w, view, &forgotten);
            // An addressed record goes under the key of the record in force
            // that holds its values, resolved here, in window order, over
            // the head and the window's writes so far (133).
            let moved;
            let r = match by {
                Some(by) => {
                    let key = d.address(&r.ty, &r.key, &r.fields, by)?;
                    if key != r.key {
                        addressed.push((index, key.clone()));
                    }
                    moved = SourceRecord { key, ..r.clone() };
                    &moved
                }
                None => r,
            };
            let stepped = step(&mut d, had, (r, Some(source), &once), Some(ledger), hold);
            let stepped = stepped.inspect_err(|_| {
                if addressed.last().is_some_and(|(i, _)| *i == index) {
                    addressed.pop();
                }
            })?;
            let Some((plan, id)) = stepped else {
                duplicates += 1;
                held.push(index);
                return Ok(());
            };
            // A uniqueness is judged as the record is planned, so that the
            // record that brings a duplicate is the one refused (133).
            // A holder the window writes again later may free the value: the
            // call's end judges that (a swap lands).
            let decl = d.at.sight.ty(&r.ty)?;
            let later = |h: &StoredRecord| last.get(&(&h.ty, &h.key)).is_some_and(|l| *l > i);
            if let Some(e) = d.unique_broken(decl, &plan.after, plan.before.clone(), &later)? {
                return Err(e);
            }
            let planned = d.planned(plan)?.drafts.into_iter();
            drafts.extend(planned.map(|p| Draft {
                delivery: r.delivery.clone(),
                ..p
            }));
            if insert_only {
                once.insert((r.ty.clone(), r.key.clone()));
            }
            seen.extend(id);
            committed += 1;
            Ok(())
        });
        // A record refused for its content whose version is stale is a
        // conflict: it is compared before the record is refused (135).
        let judged = match judged {
            Err(e) if refuse && !matches!(e, Error::Conflict { .. }) => {
                Err(stale(&d, r, by).unwrap_or(e))
            }
            judged => judged,
        };
        match judged {
            // A resubmission written, or counted a duplicate, closes what
            // it names, in the window's append (085).
            Ok(()) => {
                if let Some(q) = target {
                    let close = Draft {
                        id: None,
                        sealed: None,
                        seen_at: None,
                        upstream: None,
                        source: Some(q.id.source.clone()),
                        ..d.draft(close_of(&q, ClosedWhy::Resubmitted))
                    };
                    drafts.push(d.alone(close)?);
                    rows.open(view, &q.id.source)?.1 -= 1;
                    let why = ClosedWhy::Resubmitted;
                    let close = QuarantineClose {
                        why,
                        position: q.position,
                    };
                    rows.rows
                        .insert(q.id.clone(), crate::quarantine::closed(q, close));
                }
                if rows.asked.is_some() {
                    let landed: Vec<_> = drafts[from..].iter().filter_map(landing).collect();
                    landed
                        .into_iter()
                        .try_for_each(|at| rows.landed(view, at))?;
                }
            }
            // A record refused names itself and where its window began,
            // which nothing from was written (016, lakelands#1043); an
            // outage is no record's.
            // A conflict refuses the call whole, as a gate failure does
            // (135).
            Err(e @ Error::Conflict { .. }) if refuse => return Err(ingested(e, index, first, r)),
            Err(e) if rows.asked.is_none() && refuse => {
                refused.get_or_insert_with(|| ingested(e, index, first, r));
            }
            Err(e) if rows.asked.is_none() => return Err(ingested(e, index, first, r)),
            Err(e) => {
                let (id, made) = quarantining(
                    (call.lake, w, view, now),
                    (&mut d, &mut rows, &mut ciphers, apart),
                    (r, &pair, target.as_ref(), &forgotten),
                    (e, index, first, *place),
                )?;
                ids.push(id);
                match made {
                    Some(draft) => {
                        drafts.push(draft);
                        quarantined.push(index);
                    }
                    None => {
                        duplicates += 1;
                        held.push(index);
                    }
                }
            }
        }
    }
    if let Some(e) = refused {
        return Err(e);
    }
    // The call's sets, judged once its last record is (124).
    if let Some((i, e)) = d.sets_broken()? {
        return Err(ingested(e, first + i as u64, first, &records[i]));
    }
    let reads = d.pending.into_reads();
    Ok(Judged {
        drafts,
        reads,
        committed,
        duplicates,
        quarantined,
        held,
        ids,
        addressed,
    })
}

/// The conflict of `r`'s expected version with its target's, where it has
/// one and its type and target resolve (135). An addressed record's target
/// is the key it resolves to, and it has none where it resolves to none (133).
fn stale(d: &Decide<'_>, r: &SourceRecord, by: Option<&ConstraintName>) -> Option<Error> {
    let decl = d.at.sight.ty(&r.ty).ok()?;
    let key = match by {
        Some(by) => d.addressed_at(&r.ty, &r.key, &r.fields, by)?,
        None => r.key.clone(),
    };
    let t = d.target(decl, &key).ok()?;
    crate::writes::cas(r.expected_version, t.own()).err()
}

/// The record an `insert_only` patch would make on a free key: the
/// patch, its key fields and its `initial` values.
fn made_of(
    d: &Decide<'_>,
    o: &crate::ontology::Ontology,
    (decl, key): (&lakelands_api::ontology::TypeDecl, &RecordKey),
    patch: &lakelands_api::Patch,
) -> Result<lakelands_api::Patch> {
    let mut made = patch.clone();
    let door = (d.door, d.envelope.source.as_ref());
    crate::writes::fill_key_fields(o, decl, key, &mut made, door, &d.at.sight)?;
    for f in &decl.fields {
        if let (None, Some(v)) = (made.get(&f.name), crate::record::initial_of(o, f)) {
            made.insert(f.name.clone(), v);
        }
    }
    Ok(made)
}

/// The fields in which `held` differs from what a record states, absent
/// and `null` alike: those `patch` names and, compared whole with the
/// record it would make, every `source` and `shared` field. A record of
/// an `insert_only` type compares each value as a uniqueness does, since
/// it could not take another notation of the one it holds (125).
fn differing<'a>(
    decl: &'a lakelands_api::ontology::TypeDecl,
    patch: &'a lakelands_api::Patch,
    made: Option<&'a lakelands_api::Patch>,
    held: &StoredRecord,
) -> BTreeSet<&'a lakelands_api::FieldName> {
    use lakelands_api::ontology::Authority::{Shared, Source};
    let null = serde_json::Value::Null;
    let facts = made.into_iter().flat_map(|made| {
        let facts = decl
            .fields
            .iter()
            .filter(|f| matches!(f.authority, Source | Shared));
        facts.map(|f| (&f.name, made.get(&f.name)))
    });
    facts
        .chain(patch.iter().map(|(f, v)| (f, Some(v))))
        .filter(|(f, v)| {
            let stored = held.fields.get(*f);
            match decl.field(f) {
                Some(d) if decl.insert_only => !crate::writes::equal(d.ty.kind, *v, stored),
                _ => v.unwrap_or(&null) != stored.unwrap_or(&null),
            }
        })
        .map(|(f, _)| f)
        .collect()
}

/// The first of `differs`, in the order `decl` declares its fields, that
/// the caller reads on `held` as a read of it judges: none where it is
/// not answered the record.
fn named(
    d: &Decide<'_>,
    o: &crate::ontology::Ontology,
    decl: &lakelands_api::ontology::TypeDecl,
    held: &StoredRecord,
    differs: &BTreeSet<&lakelands_api::FieldName>,
) -> Result<Option<lakelands_api::FieldName>> {
    let sees = Sight::reading(d.at.sight.who().clone(), &[], None, o);
    if !crate::reads::answered_rows(d.at.view(), &sees, decl, &[held])?[0] {
        return Ok(None);
    }
    let lowered = sees.lowered(&decl.name, &held.fields);
    let mut fields = decl.fields.iter().map(|f| &f.name);
    let read = |f: &&lakelands_api::FieldName| {
        differs.contains(*f) && sees.reads(&decl.name, f) && !lowered.contains_key(*f)
    };
    Ok(fields.find(read).cloned())
}

/// A refusal as the log keeps it and a record sent again is compared
/// with it: the field a `written_once` names is told to its caller and
/// not stored, since what a caller reads is its own.
fn unnamed(e: &Error) -> Error {
    let mut stored = e.clone();
    if let Error::Refused {
        reason: Refusal::Constraint(said),
        ..
    } = &mut stored
        && let Case::WrittenOnce { field, .. } = &mut said.case
    {
        *field = None;
    }
    stored
}

/// What only a window keeps of the records it writes: its clock, the
/// keys it seals under, and the ids it has met.
struct Ledger<'l> {
    now: Timestamp,
    apart: Option<Within<'l>>,
    pair: &'l Pair,
    ciphers: &'l mut crate::sealing::Ciphers,
    seen: &'l BTreeSet<EventId>,
    asks: &'l mut Asks,
    /// The call compares an `insert_only` record whole (`whole_records`).
    whole: bool,
}

/// One record judged as a window judges it, up to its plan, its
/// constraints judged by `hold`: refused, a write that leaves it as it
/// stands (`None`), or planned, with the id its event takes. `source` is
/// what it is ingested for; `once`, the insert-only keys written before
/// it. Without a `ledger` nothing is sealed and no id is made, so no
/// event of the log is met as its duplicate: a judge's candidate.
fn step(
    d: &mut Decide<'_>,
    (lake, w, view, forgotten): Had<'_>,
    (r, source, once): (
        &SourceRecord,
        Option<&SourceId>,
        &BTreeSet<(TypeName, RecordKey)>,
    ),
    ledger: Option<Ledger<'_>>,
    hold: &mut Hold<'_>,
) -> Result<Option<(RecordPlan, Option<EventId>)>> {
    let decl = d.at.sight.ty(&r.ty)?;
    crate::writes::untold_setting(&d.at.sight, decl, &r.key)?;
    d.envelope.source = source.cloned();
    // The key's form before the door, as `upsert` checks it. Then the
    // door: a patch that carries a field the source is not the
    // authority on, nor admitted to, is refused whole, even when that
    // field's value is the one already stored.
    let patch = d.checked(decl, &r.key, &r.fields)?;
    if let Some(own) = &r.source {
        crate::writes::check_source(own)?;
    }
    if let Some(own) = &r.delivery {
        crate::writes::check_delivery(own)?;
    }
    stated(r)?;
    // A record a holder of `only` is not admitted is, to it, a key that
    // is free: it is not compared, and the write is refused as on a
    // free key with another's owner (051).
    let t = d.target(decl, &r.key)?;
    // A link type no relation carries, its relation renamed or
    // removed, stays declared for its history and takes no link.
    let types = w.ontology.types.values().map(|e| &e.decl);
    let relation = (links::is_link_type(&r.ty)).then(|| links::relation_of(types, &r.ty));
    if let Some(None) = relation {
        let ty = r.ty.clone();
        return Err(Error::invalid(Case::UnclaimedLinkType { ty }));
    }
    let other = t.own().is_none() && t.before.is_some();
    let version_before = t.before.as_ref().map_or(0, |b| b.version.0);
    if let Some(source) = source.filter(|s| forgotten.contains_key(*s)) {
        let source = source.clone();
        return Err(Error::invalid(Case::SourceForgotten { source }));
    }
    // Its values of an erasable field enter the log sealed under its
    // key, in one box, and its id is the patch's and the box's as
    // stored: no digest of a plaintext value enters the log (058, 083).
    let sealed = match (&ledger, source) {
        (Some(l), Some(_)) => sealing((lake, w, view, l.now), l.apart, l.pair, (decl, &patch))?,
        _ => None,
    };
    let whole = decl.insert_only && ledger.as_ref().is_some_and(|l| l.whole);
    let made = match whole && t.live().is_some() {
        true => Some(made_of(d, &w.ontology, (decl, &r.key), &patch)?),
        false => None,
    };
    let differs = t.live().map(|b| differing(decl, &patch, made.as_ref(), b));
    let unchanged = differs.as_ref().is_some_and(BTreeSet::is_empty);
    let (id, met) = match (ledger, source) {
        (Some(l), Some(source)) => {
            let id = match &sealed {
                Some(s) => {
                    let mut body = EventBody::RecordIngested {
                        ty: r.ty.clone(),
                        key: r.key.clone(),
                        version: lakelands_api::Version(version_before + 1),
                        patch: patch.clone(),
                        made: false,
                    };
                    let mut boxed = s.clone();
                    let cipher = l.ciphers.sealed(&lake.keys, source, s)?;
                    crate::sealing::seal(&mut body, &mut boxed, source, cipher);
                    let EventBody::RecordIngested { patch: stored, .. } = &body else {
                        unreachable!("the body sealed is a record_ingested")
                    };
                    let boxed = boxed.boxed.unwrap_or_default();
                    log::boxed_ingest_id(source, &r.ty, &r.key, version_before, stored, &boxed)
                }
                None => log::ingest_id(source, &r.ty, &r.key, version_before, &patch),
            };
            let met = unchanged || !other && (l.seen.contains(&id) || l.asks.applied(view, &id)?);
            (Some(id), met)
        }
        _ => (None, unchanged),
    };
    if met {
        return Ok(None);
    }
    if patch.is_empty() {
        return Err(Error::invalid(Case::PatchEmpty));
    }
    // An authored field it is admitted to, only where no other
    // hand's value stands (069).
    if let Some(source) = source {
        let made = || match t.live() {
            Some(r) => Ok(made_by(lake, &[r], std::slice::from_ref(source))?.contains(&r.made)),
            None => Ok(false),
        };
        lakelands_core::check_admitted(decl, (t.live(), source), &patch, made)?;
    }
    // The version it expects, compared once it is not already held and
    // before `insert_only`'s mark: a record standing at the key answers
    // `conflict` before `written_once` (125).
    crate::writes::cas(r.expected_version, t.own())?;
    // An insert-only type's key is written once: a record stands
    // at it, live or retired, or this window wrote it. Another's
    // record and a held one are judged as before, so the mark
    // tells nothing of them (lakelands#1044).
    let stands = t.before.is_some() && !other;
    if decl.insert_only && (stands || once.contains(&(r.ty.clone(), r.key.clone()))) {
        let (ty, key) = (r.ty.clone(), r.key.clone());
        // A key this window wrote was compared with nothing held.
        let field = match (t.live(), &differs) {
            (Some(held), Some(differs)) if !once.contains(&(ty.clone(), key.clone())) => {
                named(d, &w.ontology, decl, held, differs)?
            }
            _ => None,
        };
        return Err(Error::constraint(
            None,
            Case::WrittenOnce { ty, key, field },
        ));
    }
    // The record is applied as the source states it, so a guard reads
    // the `seen_at` the fold keeps.
    let stated = (id.clone(), r.seen_at, r.upstream.clone());
    (d.envelope.id, d.envelope.seen_at, d.envelope.upstream) = stated;
    d.envelope.sealed = sealed;
    let plan = d.held(decl, &r.key, t, (patch, None), hold)?;
    // A link holds its relation's cardinality, over the lake's live
    // links and those earlier in this window: judged once the plan
    // admitted the record its writer leaves,
    // so that it names nothing of another's record and passes over no
    // link a holder's `only` admits (051).
    if let Some(Some((t, relation))) = relation {
        // The ends as the record holds them: the key rule fills
        // those the patch leaves out.
        let end = |f: &str| {
            let end = plan.after.fields.get(f).and_then(|v| v.as_str());
            end.map(lakelands_api::RecordKey::from)
        };
        if let (Some(from), Some(to)) = (end(links::FROM), end(links::TO)) {
            crate::writes::cardinality(
                (view, &d.at.sight),
                &d.pending,
                (&t.name, relation),
                &from,
                &to,
            )?;
        }
    }
    Ok(Some((plan, id)))
}

/// The declaration of `r`'s type, where nothing keeps a refusal of `r`
/// from quarantine, else what does as `r`'s own refusal: a type not
/// shown, a setting's key not told, a source or delivery not of its form,
/// what it states beside its fields out of range, a forgotten source, or
/// a key the log cannot hold (085).
fn gate<'d>(
    d: &'d Decide<'_>,
    r: &SourceRecord,
    source: &SourceId,
    forgotten: &BTreeMap<SourceId, String>,
) -> Result<&'d lakelands_api::ontology::TypeDecl> {
    let decl = d.at.sight.ty(&r.ty)?;
    crate::writes::untold_setting(&d.at.sight, decl, &r.key)?;
    r.source
        .as_ref()
        .map_or(Ok(()), crate::writes::check_source)?;
    r.delivery
        .as_ref()
        .map_or(Ok(()), crate::writes::check_delivery)?;
    stated(r)?;
    if forgotten.contains_key(source) {
        let source = source.clone();
        return Err(Error::invalid(Case::SourceForgotten { source }));
    }
    if r.key.as_str().contains('\0') {
        crate::writes::check_key(&r.key)?;
    }
    Ok(decl)
}

/// The values of `patch` a record of `decl` from the pair's source seals:
/// those of its erasable fields that hold one, in one box under the
/// source's newest key, turned as the settings say, and the pair's own
/// where the call is sealed apart (058, 065, 083, 087); none where it
/// holds none.
fn sealing(
    (lake, w, view, now): (&Lake, &Writer, &dyn ProjectionView, Timestamp),
    apart: Option<Within<'_>>,
    pair: &Pair,
    (decl, patch): (&lakelands_api::ontology::TypeDecl, &lakelands_api::Patch),
) -> Result<Option<Sealed>> {
    let source = &pair.0;
    let mut fields = erasable(decl, patch);
    if fields.is_empty() {
        return Ok(None);
    }
    fields.sort();
    let list = lake.keys.listed(view, source)?;
    let rotate = turns(&w.settings, list.as_deref(), source, now);
    let newest = list.as_ref().and_then(|l| l.firsts.last());
    let (key, _) = lake.keys.sealing(source, newest.map(|(k, _)| k), rotate)?;
    // A delivery sealed apart seals under its version and its own key,
    // composed (065).
    let apart = apart
        .map(|a| apart_key((lake, w, view), a, pair))
        .transpose()?;
    let apart = apart.map(|(id, k)| {
        lake.keys.lend(source, &id, k);
        id
    });
    Ok(Some(Sealed {
        key,
        source: None,
        fields,
        apart: apart.into_iter().collect(),
        boxed: None,
    }))
}

/// The version that `r`'s refusal `e` makes of its quarantined record,
/// the one it resubmits or its own place among the call's records of its
/// delivery: none
/// where it is a duplicate of the record's last version (085), beside its
/// id: the host's run keys it in place of its delivery, its line in place
/// of its place. A refusal
/// of the call, of its source, of a type not shown or of a key or value
/// the log cannot hold is not quarantined, nor is one past the bound: the
/// stream ends at it as without the option, past the bound with the bound
/// beside it.
fn quarantining(
    (lake, w, view, now): (&Lake, &Writer, &dyn ProjectionView, Timestamp),
    (d, rows, ciphers, apart): (
        &mut Decide<'_>,
        &mut Rows<'_>,
        &mut crate::sealing::Ciphers,
        Option<Within<'_>>,
    ),
    (r, pair, target, forgotten): (
        &SourceRecord,
        &Pair,
        Option<&Quarantined>,
        &BTreeMap<SourceId, String>,
    ),
    (e, index, first, place): (Error, u64, u64, u64),
) -> Result<(QuarantineId, Option<Draft>)> {
    let Asked { call, run, max, .. } = rows.asked.expect("the call quarantines");
    let source = &pair.0;
    let keyed = run.or(pair.1.as_ref()).unwrap_or(call);
    let decl = match gate(d, r, source, forgotten) {
        Ok(decl) if !matches!(e, Error::Unavailable { .. } | Error::Unbound { .. }) => decl,
        _ => return Err(ingested(e, index, first, r)),
    };
    let id = target.map_or_else(
        || QuarantineId {
            source: source.clone(),
            delivery: keyed.clone(),
            index: r.line.unwrap_or(place),
        },
        |q| q.id.clone(),
    );
    let last = (target.cloned()).map_or_else(|| rows.row(view, &id), |q| Ok(Some(q)))?;
    let by = r.by.clone().or_else(|| target.and_then(|q| q.by.clone()));
    let sealed = sealing((lake, w, view, now), apart, pair, (decl, &r.fields));
    let sealed = sealed.map_err(|e| ingested(e, index, first, r))?;
    // The caller is answered `e`; the log keeps no value the box holds,
    // and no field named for this caller.
    let logged = unnamed(&e);
    let kept = crate::sealing::refusal::withheld(&logged, decl, &r.key);
    let body = |version: u32, refusal: &Error| EventBody::RecordQuarantined {
        ty: r.ty.clone(),
        key: r.key.clone(),
        id: id.clone(),
        version,
        cells: r.fields.clone(),
        sealed: None,
        seen_at: r.seen_at,
        upstream: r.upstream.clone(),
        by: by.clone(),
        refusal: refusal.clone(),
    };
    let written = serde_json::to_value(body(1, &logged)).expect("an event body serialises to JSON");
    if canonical::integer_too_large(&written).is_some() {
        return Err(ingested(e, index, first, r));
    }
    let mut same = |q: &Quarantined| -> Result<bool> {
        Ok(match &q.closed {
            None => {
                let held = || crate::sealing::refusal::withheld(&q.refusal, decl, &r.key);
                q.cells == r.fields && (q.refusal == kept || held() == kept)
            }
            Some(c) if c.why == ClosedWhy::Removed => false,
            // Closed, its id says what it held: a log of an older build
            // holds the refusal whole.
            Some(_) => {
                let mut held = false;
                for refusal in [&kept, &logged] {
                    let body = body(q.version, refusal);
                    let at = version_id((lake, ciphers), source, body, sealed.as_ref());
                    let at = at.map_err(|e| ingested(e, index, first, r))?;
                    held = held || view.applied(&at)? == Some(q.position);
                }
                held
            }
        })
    };
    if let Some(q) = &last
        && same(q)?
    {
        return Ok((id, None));
    }
    // An id new or closed takes a place under the bound; a version of an
    // open one does not.
    if last.as_ref().is_none_or(|q| q.closed.is_some()) {
        let open = rows.open(view, source)?;
        if open.0 as i64 + open.1 >= i64::from(max) {
            let mut full = ingested(e, index, first, r);
            if let Error::Ingested {
                quarantine_full, ..
            } = &mut full
            {
                *quarantine_full = Some(QuarantineFull { max });
            }
            return Err(full);
        }
        open.1 += 1;
    }
    let version = last.as_ref().map_or(0, |q| q.version) + 1;
    let at = version_id(
        (lake, ciphers),
        source,
        body(version, &kept),
        sealed.as_ref(),
    );
    let draft = Draft {
        id: Some(at.map_err(|e| ingested(e, index, first, r))?),
        source: Some(source.clone()),
        delivery: pair.1.clone(),
        sealed,
        seen_at: None,
        upstream: None,
        origin: Origin::Source,
        ..d.draft(body(version, &kept))
    };
    let row = Quarantined {
        id: id.clone(),
        ty: r.ty.clone(),
        key: r.key.clone(),
        version,
        position: Position::GENESIS,
        quarantined_at: now,
        cells: r.fields.clone(),
        masked: Vec::new(),
        sensitive: Vec::new(),
        seen_at: r.seen_at,
        upstream: r.upstream.clone(),
        by,
        refusal: kept,
        more: false,
        cause: None,
        closed: None,
    };
    rows.rows.insert(id.clone(), row);
    Ok((id, Some(d.alone(draft)?)))
}

/// The id of a quarantined record's version `body`, from its cells and box
/// as the log stores them (`docs/log-format.md` §3).
fn version_id(
    (lake, ciphers): (&Lake, &mut crate::sealing::Ciphers),
    source: &SourceId,
    mut body: EventBody,
    sealed: Option<&Sealed>,
) -> Result<EventId> {
    let mut boxed = None;
    if let Some(s) = sealed {
        let mut s = s.clone();
        let cipher = ciphers.sealed(&lake.keys, source, &s)?;
        crate::sealing::seal(&mut body, &mut s, source, cipher);
        boxed = s.boxed;
    }
    let EventBody::RecordQuarantined {
        id,
        version,
        cells,
        refusal,
        ..
    } = &body
    else {
        unreachable!("the body sealed is a record_quarantined")
    };
    let before = version - 1;
    Ok(log::quarantined_id(
        id,
        before,
        cells,
        boxed.as_deref(),
        refusal,
    ))
}

/// The refusal `e` of the record `r`, at `index` in its stream, its window
/// begun at `first`; an outage as it is, since it is no record's and
/// [`run`] names its window.
fn ingested(
    e: lakelands_api::Error,
    index: u64,
    first: u64,
    r: &SourceRecord,
) -> lakelands_api::Error {
    if matches!(e, lakelands_api::Error::Unavailable { .. }) {
        return e;
    }
    of_window(e, index, first, (&r.ty, &r.key))
}

/// `e`, met in the window begun at `first`, naming the record at `index`.
fn of_window(
    e: lakelands_api::Error,
    index: u64,
    first: u64,
    (ty, key): (&TypeName, &RecordKey),
) -> lakelands_api::Error {
    let record = lakelands_api::error::RecordName::Of {
        ty: ty.clone(),
        key: key.clone(),
    };
    lakelands_api::Error::Ingested {
        index,
        from: first,
        record,
        error: Box::new(e),
        quarantine_full: None,
    }
}

/// What a source states of a record beside its fields is written as it
/// was given, so it is judged as a written value is
/// (`docs/log-format.md` §1.2, §1.3): a `seen_at` out of the years 0000 to
/// 9999, which an instant built in process can be, and an upstream
/// position or a line beyond ±(2^53 − 1) are refused, each naming its
/// member.
fn stated(r: &SourceRecord) -> Result<()> {
    let at = |path: &str, case: Case| {
        let path = path.to_owned();
        Err(Error::invalid(
            Said::from(case).within(Place::Member { path }),
        ))
    };
    if let Some(t) = r.seen_at.filter(|t| !t.in_years()) {
        let value = t.to_string();
        return at("seen_at", Case::NotDateTime { value });
    }
    let position = r
        .upstream
        .as_ref()
        .map(|u| ("upstream.position", u.position.0));
    let large = position.into_iter().chain(r.line.map(|l| ("line", l)));
    let large = large.map(|(path, n)| (path, serde_json::Value::from(n)));
    match large
        .filter_map(|(p, n)| canonical::integer_too_large(&n).map(|n| (p, n.clone())))
        .next()
    {
        Some((path, n)) => at(path, Case::IntegerTooLarge { n }),
        None => Ok(()),
    }
}

/// The key the pair's values of the call are sealed apart under: the one
/// it keeps, else a new one the key store makes, kept there.
fn apart_key(lw: Lw<'_>, apart: Within<'_>, pair: &Pair) -> Result<(KeyId, DataKey)> {
    if let Some(key) = kept(lw, apart, pair)? {
        return Ok(key);
    }
    let (id, key) = lw.0.keys.apart(&pair.0)?;
    lock(apart.0).insert(pair.clone(), (id.clone(), key.clone(), true));
    Ok((id, key))
}

/// The lake, its writer and the view a window decides from.
type Lw<'a> = (&'a Lake, &'a Writer, &'a dyn ProjectionView);

/// The key the pair seals under where the call makes none: the one the
/// call keeps, else the key the newest write of the pair sealed under,
/// which the row [`crate::sealing::APART`] names, where the key store
/// still gives it, then kept by the call. The call's keys are what its
/// commits named or the row gave, so a pair the call keeps is not read
/// again (126). One an act of removal named since, which a writer knows
/// from the act it met or made, is not sealed under again: what the call
/// writes after the act is not the act's, so it takes a key of its own
/// (065). Nor is one the host said was left behind (129).
fn kept(
    (lake, w, view): Lw<'_>,
    (apart, call): Within<'_>,
    pair: &Pair,
) -> Result<Option<(KeyId, DataKey)>> {
    let source = &pair.0;
    let live = |id: &KeyId| {
        !lake.keys.doomed(source, id)
            && !lake.keys.left(source, id)
            && !w.removals.iter().any(|r| r.destroyed(source, id))
    };
    let held = lock(apart)
        .get(pair)
        .map(|(id, k, _)| (id.clone(), k.clone()));
    if let Some(held) = held.filter(|(id, _)| live(id)) {
        return Ok(Some(held));
    }
    let at = crate::sealing::apart_of(source, pair.1.as_ref().unwrap_or(call));
    let row = view.output(crate::sealing::APART, &at)?;
    let row = row.and_then(|(_, v)| Some(KeyId::from(v.get(0)?.as_str()?.to_owned())));
    let Some(id) = row.filter(|id| live(id)) else {
        return Ok(None);
    };
    let Some(k) = lake.keys.opened(source, &id)? else {
        return Ok(None);
    };
    lock(apart).insert(pair.clone(), (id.clone(), k.clone(), false));
    Ok(Some((id, k)))
}

/// Ask the key store, in one request, for a key of every pair of the
/// window's records that would seal a value and whose key the call does
/// not keep, so they are kept before the window's append (087). A record
/// would seal where its type is shown, its key, source and delivery are
/// well formed, its source is not forgotten and it carries a value of an
/// erasable field. The request is a saving: where it fails, or missed a
/// pair, a record asks for its key alone as it is judged.
fn ask_apart(
    lw: Lw<'_>,
    apart: Within<'_>,
    (d, forgotten): (&Decide<'_>, &BTreeMap<SourceId, String>),
    source: &SourceId,
    records: &[SourceRecord],
) {
    let mut pairs = BTreeSet::new();
    for r in records {
        let pair = pair_of(r, source);
        let seals =
            d.at.sight
                .ty(&r.ty)
                .is_ok_and(|decl| !erasable(decl, &r.fields).is_empty())
                && crate::writes::check_key(&r.key).is_ok()
                && crate::writes::check_source(&pair.0).is_ok()
                && (r.delivery.as_ref()).is_none_or(|d| crate::writes::check_delivery(d).is_ok())
                && !forgotten.contains_key(&pair.0);
        // A read that fails asks for nothing: the record asks alone as it
        // is judged, and fails there, so no key is made it cannot seal.
        if seals && !pairs.contains(&pair) && matches!(kept(lw, apart, &pair), Ok(None)) {
            pairs.insert(pair);
        }
    }
    if pairs.is_empty() {
        return;
    }
    let sources: Vec<SourceId> = pairs.iter().map(|(s, _)| s.clone()).collect();
    if let Ok(keys) = lw.0.keys.apart_many(&sources) {
        let made = keys.into_iter().map(|(id, k)| (id, k, true));
        lock(apart.0).extend(pairs.into_iter().zip(made));
    }
}

/// The erasable fields of `decl` that `patch` gives a value.
fn erasable(
    decl: &lakelands_api::ontology::TypeDecl,
    patch: &lakelands_api::Patch,
) -> Vec<lakelands_api::FieldName> {
    (decl.fields.iter())
        .filter(|f| f.erasable && patch.get(&f.name).is_some_and(|v| !v.is_null()))
        .map(|f| f.name.clone())
        .collect()
}

/// The next item of a stream, if it arrives before `deadline`.
async fn next_before(
    stream: &mut SourceStream,
    deadline: Option<tokio::time::Instant>,
) -> Option<Option<Result<SourceRecord>>> {
    let next = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx));
    match deadline {
        None => Some(next.await),
        Some(d) => tokio::time::timeout_at(d, next).await.ok(),
    }
}

/// A window's length from now.
fn soon() -> tokio::time::Instant {
    tokio::time::Instant::now() + WINDOW
}

/// `r` as a call with `opts` takes it, its form alone looked at.
fn taken(r: &mut SourceRecord, opts: &IngestOpts, named: Option<&DeliveryId>) -> Result<()> {
    // A record that names the call's own delivery is in it: there is no
    // second one of that name.
    if r.delivery.as_ref() == named {
        r.delivery = None;
    }
    // Places count per call, so under a delivery only a line keeps two
    // calls' records apart (085).
    let keyed = opts.run.is_none() && (named.is_some() || r.delivery.is_some());
    if opts.quarantine_refused && keyed && r.line.is_none() {
        let path = "line".to_owned();
        let said = Said::from(Case::QuarantineLineMissing);
        return Err(Error::invalid(said.within(Place::Member { path })));
    }
    Ok(())
}

/// The place of each record of `batch`, after those `places` counts: among
/// the records its id is keyed under, the run's, where one is named, else
/// its delivery's.
fn placed(
    places: &mut BTreeMap<Option<DeliveryId>, u64>,
    by_run: bool,
    batch: &[SourceRecord],
) -> Vec<u64> {
    (batch.iter())
        .map(|r| {
            let keyed = if by_run { None } else { r.delivery.clone() };
            let place = places.entry(keyed).or_default();
            *place += 1;
            *place - 1
        })
        .collect()
}

/// One window of a call with `opts`, decided on the blocking pool, and its
/// answer. A failure met after the window's append leaves its position in
/// `after`.
async fn landed(
    lake: &Arc<Lake>,
    (who, context, source): (Principal, WriteContext, SourceId),
    (opts, apart): (&IngestOpts, Option<Arc<Apart>>),
    records: (u64, Vec<SourceRecord>, Vec<u64>),
    after: &mut Option<Position>,
) -> Result<Committed> {
    let (d, r) = (opts.delivery.clone(), opts.run.clone());
    let (whole, quarantine) = (opts.whole_records, opts.quarantine_refused);
    let (all, refuse) = (opts.all_or_nothing, opts.conflicts_refuse_whole);
    let run = move |t: &Turn<'_>| {
        let writes = (apart.as_deref(), whole, all, refuse);
        let how = (context, d, writes, (quarantine, r, None));
        crate::lake::owing(|| window(t, &who, how, &source, records))
    };
    let ((mut c, _), mut own) = exec::write(lake, run).await?;
    // The calls the window made due are made before it answers, so its
    // position is one the filled fields are visible from. With
    // `defer_computed_fields` a task of the lake's own makes them, and the
    // window answers at its append; with `defer_embeddings` it makes the
    // embeddings alone (135).
    let what = Awaited::of(opts.defer_computed_fields, opts.defer_embeddings);
    let settled = crate::backed::awaited(lake, std::mem::take(&mut own), what).await;
    if let Some(last) = settled.inspect_err(|_| *after = Some(c.position))? {
        c.position = c.position.max(last);
    }
    Ok(c)
}

/// Run an ingest: windows are decided on the blocking pool as they fill,
/// and their answers sent back through the returned stream.
pub fn run(
    lake: Arc<Lake>,
    who: Principal,
    context: WriteContext,
    source: SourceId,
    mut opts: IngestOpts,
    mut records: SourceStream,
) -> CommitStream {
    let named = opts.delivery.clone();
    let mut places = BTreeMap::new();
    let apart = opts.sealed_apart.then(|| Arc::new(Apart::default()));
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Committed>>(4);
    let lakes = lake.limits.commit_window_events;
    // A call that writes all or nothing is one window, closed by the
    // stream's end alone and bounded by the most any window holds (125).
    let once = opts.all_or_nothing || opts.conflicts_refuse_whole;
    let bound = opts.commit_window.unwrap_or(lake.limits.commit_window_max);
    let size = match once {
        true => bound as usize + 1,
        false => opts.commit_window.unwrap_or(lakes).max(1) as usize,
    };
    tokio::spawn(async move {
        let (mut ended, mut next) = (false, 0u64);
        let mut faulted = None;
        while !ended {
            let mut batch = Vec::new();
            let mut deadline = None;
            while batch.len() < size {
                match next_before(&mut records, deadline).await {
                    Some(Some(Err(e))) => {
                        // Not an end: a call that lands whole lands none,
                        // any other what came before, then answers it.
                        if once {
                            batch.clear();
                        }
                        faulted = Some(e);
                        ended = true;
                        break;
                    }
                    Some(Some(Ok(mut r))) => {
                        if let Err(e) = taken(&mut r, &opts, named.as_ref()) {
                            let _ = tx.send(Err(e)).await;
                            return;
                        }
                        if once && batch.len() == bound as usize {
                            let e = Error::invalid(Case::AllOrNothingOver { max: bound });
                            let _ = tx.send(Err(ingested(e, bound.into(), 0, &r))).await;
                            return;
                        }
                        batch.push(r);
                        if !once {
                            deadline.get_or_insert_with(|| tokio::time::Instant::now() + WINDOW);
                        }
                    }
                    Some(None) => {
                        ended = true;
                        break;
                    }
                    None => break,
                }
            }
            if batch.is_empty() {
                continue;
            }
            let first = next;
            next += batch.len() as u64;
            let at = placed(&mut places, opts.run.is_some(), &batch);
            let call = (who.clone(), context.clone(), source.clone());
            let head = (batch[0].ty.clone(), batch[0].key.clone());
            let (window, mut after) = ((first, batch, at), None);
            let mut answer = landed(&lake, call, (&opts, apart.clone()), window, &mut after).await;
            // An outage is the window's, and says so where records before
            // it were written, or this window's were and more follow.
            if let Err(e @ Error::Unavailable { .. }) = &answer
                && (first > 0
                    || (after.is_some() || e.written() == Written::All)
                        && !ended
                        && !matches!(next_before(&mut records, Some(soon())).await, Some(None)))
            {
                // A first window's `written` is its cause's to say.
                answer = answer.map_err(|e| {
                    let e = match after {
                        Some(at) if first == 0 => crate::doors::answered_not(at, e),
                        _ => e,
                    };
                    of_window(e, first, first, (&head.0, &head.1))
                });
            }
            if let Ok(c) = &answer {
                opts.delivery.clone_from(&c.delivery);
            }
            let failed = answer.is_err();
            if tx.send(answer).await.is_err() || failed {
                return;
            }
        }
        if let Some(e) = faulted {
            let _ = tx.send(Err(e)).await;
        }
    });
    Box::pin(Receiver(rx))
}

/// Whether `cause` is of the form of a host's cause code, in a refusal and in
/// a type's `refusal_causes` alike.
pub(crate) fn cause_formed(cause: &str) -> bool {
    (1..=64).contains(&cause.len())
        && (cause.bytes()).all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// Quarantine the record the host refused, as a call of it alone that
/// quarantines and ingests nothing: what keeps a refusal from quarantine
/// refuses it, as the record's (085, extended).
pub async fn host(
    lake: Arc<Lake>,
    (who, context): (Principal, WriteContext),
    source: SourceId,
    opts: IngestOpts,
    refused: HostRefused,
) -> Result<Quarantining> {
    let HostRefused {
        mut record,
        cause,
        reason,
    } = refused;
    let max = HOST_REASON_MAX;
    let cause_formed = cause_formed(&cause);
    let reason_formed =
        !reason.is_empty() && reason.len() <= max && !reason.chars().any(char::is_control);
    if !cause_formed || !reason_formed {
        let path = if cause_formed { "reason" } else { "cause" }.to_owned();
        let said = Said::from(Case::HostRefusalForm { max });
        return Err(Error::invalid(said.within(Place::Member { path })));
    }
    // A call of one record has it at place 0 always: under a named run or
    // delivery only its line keys it apart from the run's other rows.
    let named = opts.run.is_some() || opts.delivery.is_some() || record.delivery.is_some();
    if named && record.line.is_none() {
        let path = "line".to_owned();
        let said = Said::from(Case::HostLineMissing);
        return Err(Error::invalid(said.within(Place::Member { path })));
    }
    let said = Box::new(Said::from(Case::RefusedByHost { cause, reason }));
    let refusal = Error::refused(None, lakelands_api::error::Refusal::Declined(said));
    if record.delivery.is_some() && record.delivery == opts.delivery {
        record.delivery = None;
    }
    let apart = opts.sealed_apart.then(Apart::default);
    let work = move |t: &Turn<'_>| {
        let how = (
            context,
            opts.delivery,
            (apart.as_ref(), opts.whole_records, false, false),
            (true, opts.run, Some(refusal)),
        );
        crate::lake::owing(|| window(t, &who, how, &source, (0, vec![record], vec![0])))
    };
    let ((c, ids), own) = exec::write(&lake, work).await?;
    let last = crate::backed::settle_after(&lake, &own).await?;
    Ok(Quarantining {
        id: ids
            .into_iter()
            .next()
            .expect("a record not refused is quarantined"),
        position: last.map_or(c.position, |l| c.position.max(l)),
        duplicate: c.duplicates == 1,
    })
}

/// The most bytes of the host's reason for a refusal.
pub(crate) const HOST_REASON_MAX: usize = 1024;

/// The answers of an ingest, as a stream.
struct Receiver(tokio::sync::mpsc::Receiver<Result<Committed>>);

impl Stream for Receiver {
    type Item = Result<Committed>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

#[cfg(test)]
mod tests;

/// `judge` of candidates of `ty`: each judged as this window would judge
/// it, against what the lake holds at its head and, in a series a
/// `preceding` reads, the earlier candidates the window would admit
/// (lakelands#1849), and nothing appended (`docs/decisions/113-a-judge-answers-what-rules-say-of-records.md`).
/// A refusal that stops its write before its rules is the record's
/// answer; past them every rule is judged, the write's own parts too,
/// and a refusal after them is the record's where no rule broke.
pub(crate) fn judge_candidates(
    call: crate::writes::Asked<'_>,
    ty: &TypeName,
    records: &[SourceRecord],
    asked: &lakelands_api::judge::Rules,
    proposed: &[lakelands_api::write::Declaration],
) -> Result<(Position, lakelands_api::judge::JudgeReport)> {
    crate::reads::bounded(call.lake, records.len())?;
    if let Some(r) = records.iter().find(|r| r.ty != *ty) {
        let (named, carried) = (ty.clone(), r.ty.clone());
        return Err(Error::invalid(Case::CandidateOfAnotherType {
            named,
            carried,
        }));
    }
    let lake = call.lake;
    let view = lake.engine.view(None)?;
    let mut w = lake.reading(view.as_ref())?;
    // A proposed declaration judged as if in force (113, extended).
    for p in proposed {
        crate::writes::put_as_appended(&mut w.ontology, p, Some);
    }
    let forgotten = crate::lake::forgotten_list(view.as_ref(), &Default::default())?;
    let mut d = call.decide(&w, view.as_ref(), w.last_known_at, 0);
    (d.door, d.envelope.origin) = (Door::Source, Origin::Source);
    let decl = d.at.sight.ty(ty)?.clone();
    let rules = crate::reads::judged_rules(&d.at.sight, &decl, asked)?;
    // Each rule planned as the write plans a constraint, so that the
    // write's own choice of what it judges is the judge's; one that admits
    // at ingest is judged and reported too.
    let planned: Vec<_> = (rules.iter())
        .map(|rule| d.planned_rule(&decl, rule.decl.clone(), rule.holds.clone()))
        .collect();
    let mut judging = crate::reads::Judging::of(rules);
    let once = BTreeSet::new();
    d.pending = Default::default();
    let mut admitted_all = Vec::new();
    for (i, r) in records.iter().enumerate() {
        let at = (i as u32, ty, &r.key);
        let (mut reached, mut broke, mut stops, mut left) = (false, false, false, None);
        let hold: &mut Hold<'_> = &mut |d, decl, live, after, sent| {
            left = Some(after.clone());
            let (chosen, preceding) = d.judged(decl, &planned, (live, after, sent))?;
            let scope = d.scope(live, after, &preceding);
            let chosen = |rule: &crate::reads::Rule| chosen.iter().any(|c| c.decl == rule.decl);
            broke = judging.judge(at, &scope, false, chosen);
            reached = true;
            // Whether the window would store it is judged by every rule
            // that refuses at ingest, asked or not, as the window judges.
            stops = match d.constraints_hold(decl, live, after, sent) {
                Err(Error::Refused { .. }) => true,
                answer => answer.map(|()| false)?,
            };
            Ok(())
        };
        // INTERIM: lakelands#2088 — a candidate is judged for its own
        // source; one that names none is judged for no source, so neither
        // a forgotten source nor what its source is admitted to refuses it.
        let had: Had<'_> = (lake, &w, view.as_ref(), &forgotten);
        let wrote = step(&mut d, had, (r, r.source.as_ref(), &once), None, hold);
        let refused = |e: Error| match e {
            Error::Refused { reason, .. } => Ok(reason),
            e => Err(e),
        };
        // The window stores a record that breaks no rule refusing at
        // ingest: it stays in the series a later candidate reads.
        let admitted = wrote.is_ok() && !stops;
        match (reached, wrote) {
            (false, Ok(_)) => judging.stopped(i as u32, &r.key, None),
            (false, Err(e)) => judging.stopped(i as u32, &r.key, Some(refused(e)?)),
            (true, Err(e)) if !broke => judging.after(refused(e)?),
            (true, _) => {}
        }
        // Each judged alone, but for what the earlier ones the window
        // would admit leave in a series it reads: the record it would
        // leave at its key, where no rule that refuses at ingest broke.
        let left = left.filter(|_| admitted);
        admitted_all.extend(left.clone().map(|r| (i, r)));
        d.pending = std::mem::take(&mut d.pending).next_candidate(left);
    }
    // The sets the candidates the window would admit leave, judged over
    // them whole as a call written all or nothing judges them (124).
    d.pending = Default::default();
    for (i, r) in admitted_all {
        d.pending.step = i;
        d.pending.put((r.ty.clone(), r.key.clone()), Some(r));
    }
    if let Some((_, e)) = d.sets_broken()? {
        return Err(e);
    }
    let position = view.position().unwrap_or(Position::GENESIS);
    Ok((position, judging.report))
}
