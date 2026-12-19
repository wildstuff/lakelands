//! The memory engine behind a wrapper that remembers what was asked of
//! it and can fail a call: the most rows one `scan` handed out, a scan of a
//! type to fail, the reads of a type by key to fail, the scans, the puts of records and the commits in the
//! order they came, a commit, a `begin` or a view to refuse, a look at
//! the lake before each commit, while its transaction is open, and a seal
//! that hands another digest than the engine took or asks twice; and it
//! counts the views asked for, the rows its scans hand out by type and
//! the reads of a kept view's state, and keeps the last record put under
//! each kept name and key, and the entries of the kept views' orders since the last clear;
//! and it can hand one event of the log out damaged, and the head's view
//! out at an earlier position, and let a write land just before the
//! engine answers a `ranked`; and it can panic in a read of a record, in
//! a commit, before or after the engine takes it, and in the view asked
//! for next; and it can let a write land just before an `of_source`
//! answers, and keeps the keys and the window of every `matching`.
//! [`calls`] reads what a lake owes as the drain would.

#![allow(dead_code)]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use lakelands_api::engine::{
    CanonicalEvent, Declared, EngineOpener, LakeEngine, Lease, OpenMode, ProjectionStore,
    ProjectionView, Ranked, Rankings, Reclaimed, Scan, VectorIndex,
};
use lakelands_api::event::{Digest, EventBody, EventId, SegmentDigest};
use lakelands_api::query::{Edge, Walk};
use lakelands_api::record::{StoredRecord, Value};
use lakelands_api::write::{Declaration, Proposal, ProposalFilter};
use lakelands_api::{Error, LakeId, Location, Position, RecordKey, RelationName, Result, TypeName};
use lakelands_engine_mem::MemoryOpener;

/// One thing asked of the engine.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// A scan of a type, by a view.
    Scan(TypeName),
    /// A record put, at its position.
    Put(TypeName, RecordKey, Position),
    /// A commit through a position, whether the engine took it or not.
    Commit(Position),
}

/// A look at the lake before a commit through a position.
pub type Look = Box<dyn FnMut(Position) + Send>;

/// A write to the lake, made from inside a call of the engine.
pub type Write = Box<dyn FnOnce() + Send>;

/// What was asked of the engine, and what it is to fail.
#[derive(Default)]
pub struct Probe {
    /// The most rows one `scan` handed out.
    pub most: AtomicUsize,
    /// A scan to fail: the n-th of a type from now, counted from 1.
    pub fail: Mutex<Option<(TypeName, usize)>>,
    /// A type whose every `get` and `get_many` fails while it is set.
    pub fail_get: Mutex<Option<TypeName>>,
    /// The scans, the puts of records and the commits, in order.
    pub asked: Mutex<Vec<Asked>>,
    /// A commit to refuse: the n-th from now, counted from 1.
    pub refuse_commit: Mutex<Option<usize>>,
    /// A release of the lease to answer as failed, after releasing it: the
    /// n-th from now, counted from 1.
    pub refuse_release: Mutex<Option<usize>>,
    /// The leases the engine handed out, in order.
    pub leases: Mutex<Vec<Lease>>,
    /// An append to refuse: the n-th from now, counted from 1, as invalid
    /// where `refuse_as_invalid`.
    pub refuse_append: Mutex<Option<usize>>,
    /// Whether a refused append lands first: the engine holds its events
    /// and answers a failure.
    pub lands: std::sync::atomic::AtomicBool,
    /// A `begin` to refuse: the n-th from now, counted from 1.
    pub refuse_begin: Mutex<Option<usize>>,
    /// Whether a refused `begin` is answered as invalid, not unavailable.
    pub refuse_as_invalid: std::sync::atomic::AtomicBool,
    /// How many times `begin` was asked.
    pub begins: AtomicUsize,
    /// A view to refuse: the n-th asked for from now, counted from 1.
    pub refuse_view: Mutex<Option<usize>>,
    /// Whether a scan of a view's kept records is handed out reversed.
    pub reversed: std::sync::atomic::AtomicBool,
    /// The rows the scans of each type handed out, in all.
    pub rows: Mutex<std::collections::BTreeMap<TypeName, usize>>,
    /// How many times a kept view's state was read (`sys:kept`).
    pub states: AtomicUsize,
    /// The keys each type was read at by `get` and `get_many`, in all.
    pub gets: Mutex<std::collections::BTreeMap<TypeName, usize>>,
    /// Of `gets`, the keys each type was read at by a `get` of one alone.
    pub alone: Mutex<std::collections::BTreeMap<TypeName, usize>>,
    /// How many times a view was asked whether a key was thinned.
    pub thinned_asked: AtomicUsize,
    /// The last record put under each kept name and key.
    pub kept: Mutex<std::collections::BTreeMap<(TypeName, RecordKey), StoredRecord>>,
    /// The entries of the kept views' orders put since the last clear, by
    /// name and key, a deleted one left out.
    pub orders: Mutex<std::collections::BTreeMap<(TypeName, RecordKey), Vec<u8>>>,
    /// Called before each commit reaches the engine, with the position it
    /// commits through: its transaction is still open.
    pub before_commit: Mutex<Option<Look>>,
    /// Whether a seal hands its `first` another digest than the engine's.
    pub another_digest: std::sync::atomic::AtomicBool,
    /// How many events the log's reads handed out.
    pub events_read: AtomicUsize,
    /// A position whose event the log's reads hand out with its bytes
    /// damaged: one byte more than it holds.
    pub damaged: Mutex<Option<Position>>,
    /// A position the head's view is handed out at, as a projection being
    /// rebuilt lags the head.
    pub lags: Mutex<Option<Position>>,
    /// A position the projection answers it is folded through, as while
    /// a rebuild refolds the log.
    pub refolded: Mutex<Option<Position>>,
    /// Whether the feed's index decides nothing, as when a projection a
    /// rebuild cleared has not refolded the range asked.
    pub undecided: std::sync::atomic::AtomicBool,
    /// Where the feed's index stops deciding a source's events, by the
    /// source's id, as when a rebuild has refolded the log only so far.
    pub decided: Mutex<std::collections::BTreeMap<String, Position>>,
    /// How often a view was asked for the declarations in force.
    pub declarations: AtomicUsize,
    /// How often a view was asked for the lake's list of renames.
    pub renames: AtomicUsize,
    /// A write to land just before the engine answers a `ranked`: the
    /// n-th from now, counted from 1.
    pub before_ranked: Mutex<Option<(usize, Write)>>,
    /// How often the engine was asked for a search's rankings.
    pub ranked: AtomicUsize,
    /// A write to land just before the engine answers an `of_source`: the
    /// n-th from now, counted from 1.
    pub before_source: Mutex<Option<(usize, Write)>>,
    /// Each `matching` asked: the keys it names, which an engine seeks
    /// one by one, and the window it reads.
    pub seeks: Mutex<Vec<(usize, Position, Position)>>,
    /// A reader to park inside the next `declarations`: it says so on the
    /// first and waits on the second before it reads.
    pub park: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    /// A record whose every `get` and `get_many` panics while it is set.
    pub panic_get: Mutex<Option<(TypeName, RecordKey)>>,
    /// A commit to panic at: the n-th from now, counted from 1, and
    /// whether the engine takes it first.
    pub panic_commit: Mutex<Option<(usize, bool)>>,
    /// Whether the view asked for next after a commit panicked panics too.
    pub then_view: std::sync::atomic::AtomicBool,
    /// A view to panic at: the n-th asked for from now, counted from 1.
    pub panic_view: Mutex<Option<usize>>,
    /// Whether the next view asked for as of a position panics.
    pub panic_as_of: std::sync::atomic::AtomicBool,
    /// How many views were asked for.
    pub views: AtomicUsize,
}

impl Probe {
    /// What was asked since the last call, in order.
    pub fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }

    fn asked(&self, what: Asked) {
        self.asked.lock().unwrap().push(what);
    }

    /// A read of `ty`'s records by key, failed where `fail_get` names it.
    fn got(&self, ty: &TypeName, n: usize) -> Result<()> {
        *self.gets.lock().unwrap().entry(ty.clone()).or_default() += n;
        if self.fail_get.lock().unwrap().as_ref() != Some(ty) {
            return Ok(());
        }
        let message = format!("the read of `{ty}` failed (planted)");
        Err(lakelands_api::Error::unavailable(
            lakelands_api::error::Situation::Storage {
                doing: lakelands_api::error::Doing::Read,
                part: lakelands_api::error::Part::Projection,
                detail: lakelands_api::error::Detail::scrubbed(message),
            },
        ))
    }

    /// A read of `ty`'s records at `keys`, panicking where `panic_get`
    /// names one of them.
    fn read_at(&self, ty: &TypeName, keys: &[RecordKey]) {
        let planted = self.panic_get.lock().unwrap().clone();
        if planted.is_some_and(|(t, k)| t == *ty && keys.contains(&k)) {
            std::panic::panic_any("a read panicked (planted)");
        }
    }

    /// Whether this call is the one `planted` names: it counts down.
    fn refused(planted: &Mutex<Option<usize>>) -> bool {
        let mut left = planted.lock().unwrap();
        let now = left.as_mut().is_some_and(|n| {
            *n -= 1;
            *n == 0
        });
        if now {
            *left = None;
        }
        now
    }
}

pub struct Probed {
    inner: Box<dyn LakeEngine>,
    probe: Arc<Probe>,
}

struct ProbedView<'a> {
    inner: Box<dyn ProjectionView + 'a>,
    probe: Arc<Probe>,
}

impl ProjectionView for ProbedView<'_> {
    fn position(&self) -> Option<Position> {
        self.inner.position()
    }
    fn declarations(&self) -> Result<Vec<Declared>> {
        self.probe.declarations.fetch_add(1, Ordering::SeqCst);
        let park = self.probe.park.lock().unwrap().take();
        if let Some((parked, go)) = park {
            parked.send(()).unwrap();
            go.recv().unwrap();
        }
        self.inner.declarations()
    }
    fn get(&self, ty: &TypeName, key: &RecordKey) -> Result<Option<StoredRecord>> {
        self.probe.read_at(ty, std::slice::from_ref(key));
        self.probe.got(ty, 1)?;
        *self
            .probe
            .alone
            .lock()
            .unwrap()
            .entry(ty.clone())
            .or_default() += 1;
        self.inner.get(ty, key)
    }

    fn order(&self, name: &TypeName, key: &RecordKey) -> Result<Option<Vec<u8>>> {
        let entry = self.inner.order(name, key)?;
        *self
            .probe
            .rows
            .lock()
            .unwrap()
            .entry(name.clone())
            .or_default() += usize::from(entry.is_some());
        Ok(entry)
    }

    fn order_page(
        &self,
        name: &TypeName,
        after: Option<&RecordKey>,
        n: u32,
    ) -> Result<Vec<(RecordKey, Vec<u8>)>> {
        let page = self.inner.order_page(name, after, n)?;
        *self
            .probe
            .rows
            .lock()
            .unwrap()
            .entry(name.clone())
            .or_default() += page.len();
        Ok(page)
    }
    fn unvectored(
        &self,
        ty: &TypeName,
        fields: &[lakelands_api::FieldName],
        after: Option<&RecordKey>,
        n: u32,
    ) -> Result<Vec<RecordKey>> {
        self.inner.unvectored(ty, fields, after, n)
    }
    fn get_many(&self, ty: &TypeName, keys: &[RecordKey]) -> Result<Vec<StoredRecord>> {
        self.probe.read_at(ty, keys);
        self.probe.got(ty, keys.len())?;
        self.inner.get_many(ty, keys)
    }
    fn scan(&self, ty: &TypeName, scan: &Scan) -> Result<Vec<StoredRecord>> {
        let mut fail = self.probe.fail.lock().unwrap();
        if let Some((failing, left)) = fail.as_mut().filter(|(failing, _)| failing == ty) {
            *left -= 1;
            if *left == 0 {
                let message = format!("the scan of `{failing}` failed (planted)");
                *fail = None;
                return Err(lakelands_api::Error::unavailable(
                    lakelands_api::error::Situation::Storage {
                        doing: lakelands_api::error::Doing::Write,
                        part: lakelands_api::error::Part::Projection,
                        detail: lakelands_api::error::Detail::scrubbed(message),
                    },
                ));
            }
        }
        drop(fail);
        self.probe.asked(Asked::Scan(ty.clone()));
        let mut rows = self.inner.scan(ty, scan)?;
        self.probe.most.fetch_max(rows.len(), Ordering::SeqCst);
        *self
            .probe
            .rows
            .lock()
            .unwrap()
            .entry(ty.clone())
            .or_default() += rows.len();
        if self.probe.reversed.load(Ordering::SeqCst) && lakelands_api::seam::is_kept_name(ty) {
            rows.reverse();
        }
        Ok(rows)
    }
    fn count(&self, ty: &TypeName, scan: &Scan) -> Result<u64> {
        self.inner.count(ty, scan)
    }
    fn edges(
        &self,
        ty: &TypeName,
        keys: &[RecordKey],
        relation: Option<&RelationName>,
        walk: Walk,
    ) -> Result<Vec<Vec<Edge>>> {
        self.inner.edges(ty, keys, relation, walk)
    }
    fn proposals(&self, filter: &ProposalFilter) -> Result<Vec<Proposal>> {
        self.inner.proposals(filter)
    }
    fn quarantined(
        &self,
        filter: &lakelands_api::quarantine::QuarantineFilter,
    ) -> Result<Vec<lakelands_api::quarantine::Quarantined>> {
        self.inner.quarantined(filter)
    }
    fn is_member(&self, set: &str, ty: &TypeName, key: &RecordKey) -> Result<bool> {
        self.inner.is_member(set, ty, key)
    }
    fn members(&self, set: &str, ty: &TypeName) -> Result<BTreeSet<RecordKey>> {
        self.inner.members(set, ty)
    }
    fn applied(&self, id: &EventId) -> Result<Option<Position>> {
        self.inner.applied(id)
    }
    fn output(&self, seam: &str, input: &Digest) -> Result<Option<(Position, Value)>> {
        if seam == "sys:kept" {
            self.probe.states.fetch_add(1, Ordering::SeqCst);
        }
        if seam == "sys:renames" {
            self.probe.renames.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.output(seam, input)
    }
    fn matching(
        &self,
        filter: &lakelands_api::seam::FeedFilter,
        from: Position,
        through: Position,
        limit: u32,
    ) -> Result<lakelands_api::engine::Matched> {
        let seek = (filter.keys.len(), from, through);
        self.probe.seeks.lock().unwrap().push(seek);
        if self.probe.undecided.load(Ordering::SeqCst) {
            return Ok(lakelands_core::feed::undecided());
        }
        self.inner.matching(filter, from, through, limit)
    }
    fn of_source(
        &self,
        source: &lakelands_api::SourceId,
        from: Position,
        through: Position,
        limit: u32,
    ) -> Result<lakelands_api::engine::Matched> {
        let mut planted = self.probe.before_source.lock().unwrap();
        let now = planted.as_mut().is_some_and(|(n, _)| {
            *n -= 1;
            *n == 0
        });
        let write = planted.take_if(|_| now);
        drop(planted);
        if let Some((_, write)) = write {
            write();
        }
        if self.probe.undecided.load(Ordering::SeqCst) {
            return Ok(lakelands_core::feed::undecided());
        }
        match self.probe.decided.lock().unwrap().get(source.as_str()) {
            Some(at) if from > *at => Ok(lakelands_core::feed::undecided()),
            Some(at) => self.inner.of_source(source, from, through.min(*at), limit),
            None => self.inner.of_source(source, from, through, limit),
        }
    }
    fn thinned_acts(&self, ty: &TypeName) -> Result<Vec<lakelands_api::read::ThinnedAct>> {
        self.inner.thinned_acts(ty)
    }
    fn thinned_at(
        &self,
        ty: &TypeName,
        key: &RecordKey,
    ) -> Result<Option<lakelands_api::time::Timestamp>> {
        self.probe.thinned_asked.fetch_add(1, Ordering::SeqCst);
        self.inner.thinned_at(ty, key)
    }
}

impl LakeEngine for Probed {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn rebuild_rate(&self) -> u64 {
        self.inner.rebuild_rate()
    }
    fn lake(&self) -> &LakeId {
        self.inner.lake()
    }
    fn take_lease(&self, holder: &str) -> Result<Lease> {
        let lease = self.inner.take_lease(holder)?;
        self.probe.leases.lock().unwrap().push(lease.clone());
        Ok(lease)
    }
    fn release_lease(&self, lease: &Lease) -> Result<()> {
        // A refused release still releases, as the seam promises: the
        // planted failure is that of clearing the holder's record.
        let released = self.inner.release_lease(lease);
        if Probe::refused(&self.probe.refuse_release) {
            return Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::Storage {
                    doing: lakelands_api::error::Doing::Write,
                    part: lakelands_api::error::Part::LeaseFile,
                    detail: lakelands_api::error::Detail::scrubbed(
                        "the release was refused (planted)",
                    ),
                },
            ));
        }
        released
    }
    fn tip(&self) -> Result<Option<(Position, Digest)>> {
        self.inner.tip()
    }
    fn append(&self, lease: &Lease, events: &[CanonicalEvent]) -> Result<()> {
        if Probe::refused(&self.probe.refuse_append) {
            if self.probe.lands.load(Ordering::SeqCst) {
                self.inner.append(lease, events)?;
            }
            let message = "the append was refused (planted)".to_owned();
            if self.probe.refuse_as_invalid.load(Ordering::SeqCst) {
                return Err(planted());
            }
            return Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::Storage {
                    doing: lakelands_api::error::Doing::Write,
                    part: lakelands_api::error::Part::Projection,
                    detail: lakelands_api::error::Detail::scrubbed(message),
                },
            ));
        }
        self.inner.append(lease, events)
    }
    fn import(&self, lease: &Lease, events: &[CanonicalEvent]) -> Result<()> {
        self.inner.import(lease, events)
    }
    fn read(&self, from: Position, limit: u32) -> Result<Vec<CanonicalEvent>> {
        let mut read = self.inner.read(from, limit)?;
        self.probe
            .events_read
            .fetch_add(read.len(), Ordering::SeqCst);
        let damaged = *self.probe.damaged.lock().unwrap();
        for e in read.iter_mut().filter(|e| Some(e.position) == damaged) {
            e.bytes.push(b' ');
        }
        Ok(read)
    }
    fn seal_segment(
        &self,
        lease: &Lease,
        imported: bool,
        first: &mut dyn FnMut(&SegmentDigest) -> Result<Vec<CanonicalEvent>>,
    ) -> Result<Option<SegmentDigest>> {
        let other = self.probe.another_digest.load(Ordering::SeqCst);
        self.inner.seal_segment(lease, imported, &mut |sealed| {
            let mut sealed = sealed.clone();
            if other {
                sealed.digest = Digest("0".repeat(64));
            }
            first(&sealed)
        })
    }
    fn segments(&self) -> Result<Vec<SegmentDigest>> {
        self.inner.segments()
    }
    fn active_segment_bytes(&self) -> Option<u64> {
        self.inner.active_segment_bytes()
    }
    fn projection(&self) -> &dyn ProjectionStore {
        self
    }
    fn view(&self, as_of: Option<Position>) -> Result<Box<dyn ProjectionView + '_>> {
        let as_of_panics = || self.probe.panic_as_of.swap(false, Ordering::SeqCst);
        if Probe::refused(&self.probe.panic_view) || (as_of.is_some() && as_of_panics()) {
            std::panic::panic_any("a view panicked (planted)");
        }
        if Probe::refused(&self.probe.refuse_view) {
            let message = "the view was refused (planted)".to_owned();
            return Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::Storage {
                    doing: lakelands_api::error::Doing::Write,
                    part: lakelands_api::error::Part::Projection,
                    detail: lakelands_api::error::Detail::scrubbed(message),
                },
            ));
        }
        self.probe.views.fetch_add(1, Ordering::SeqCst);
        let lags = *self.probe.lags.lock().unwrap();
        Ok(Box::new(ProbedView {
            inner: self.inner.view(as_of.or(lags))?,
            probe: self.probe.clone(),
        }))
    }
    fn ranked(&self, ty: &TypeName, asked: &Rankings, k: u32) -> Result<Ranked> {
        let mut planted = self.probe.before_ranked.lock().unwrap();
        let now = planted.as_mut().is_some_and(|(n, _)| {
            *n -= 1;
            *n == 0
        });
        let write = planted.take_if(|_| now);
        drop(planted);
        if let Some((_, write)) = write {
            write();
        }
        self.probe.ranked.fetch_add(1, Ordering::SeqCst);
        self.inner.ranked(ty, asked, k)
    }
    fn vectors(&self) -> Option<&dyn VectorIndex> {
        self.inner.vectors()
    }
}

/// The memory engine's opener, every lake it opens probed.
pub struct ProbedOpener(pub MemoryOpener, pub Arc<Probe>);

impl ProjectionStore for Probed {
    fn begin(&self) -> Result<()> {
        self.probe.begins.fetch_add(1, Ordering::SeqCst);
        if Probe::refused(&self.probe.refuse_begin) {
            let message = "the `begin` was refused (planted)".to_owned();
            if self.probe.refuse_as_invalid.load(Ordering::SeqCst) {
                return Err(planted());
            }
            return Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::Storage {
                    doing: lakelands_api::error::Doing::Write,
                    part: lakelands_api::error::Part::Projection,
                    detail: lakelands_api::error::Detail::scrubbed(message),
                },
            ));
        }
        self.inner.projection().begin()
    }
    fn commit(&self, through: Position) -> Result<()> {
        self.probe.asked(Asked::Commit(through));
        if let Some(look) = self.probe.before_commit.lock().unwrap().as_mut() {
            look(through);
        }
        if Probe::refused(&self.probe.refuse_commit) {
            let message = format!("the commit through {through} was refused (planted)");
            return Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::Storage {
                    doing: lakelands_api::error::Doing::Write,
                    part: lakelands_api::error::Part::Projection,
                    detail: lakelands_api::error::Detail::scrubbed(message),
                },
            ));
        }
        let panics = {
            let mut planted = self.probe.panic_commit.lock().unwrap();
            let now = planted.as_mut().is_some_and(|(n, _)| {
                *n -= 1;
                *n == 0
            });
            match now {
                true => planted.take().map(|(_, taken)| taken),
                false => None,
            }
        };
        let Some(taken) = panics else {
            return self.inner.projection().commit(through);
        };
        if taken {
            self.inner.projection().commit(through)?;
        }
        if self.probe.then_view.load(Ordering::SeqCst) {
            *self.probe.panic_view.lock().unwrap() = Some(1);
        }
        std::panic::panic_any("a commit panicked (planted)");
    }
    fn rollback(&self) {
        self.inner.projection().rollback();
    }
    fn folded_through(&self) -> Result<Option<Position>> {
        match *self.probe.refolded.lock().unwrap() {
            Some(at) => Ok(Some(at)),
            None => self.inner.projection().folded_through(),
        }
    }
    fn put_declaration(
        &self,
        declaration: &Declaration,
        version: u32,
        schema_hash: Option<&str>,
        at: Position,
    ) -> Result<()> {
        let p = self.inner.projection();
        p.put_declaration(declaration, version, schema_hash, at)
    }
    fn put_record(&self, record: &StoredRecord) -> Result<()> {
        let (ty, key) = (record.ty.clone(), record.key.clone());
        self.probe
            .asked(Asked::Put(ty.clone(), key.clone(), record.position));
        if lakelands_api::seam::is_kept_name(&ty) {
            self.probe
                .kept
                .lock()
                .unwrap()
                .insert((ty, key), record.clone());
        }
        self.inner.projection().put_record(record)
    }
    fn drop_states(&self, of: lakelands_api::engine::StatesOf<'_>) -> Result<()> {
        self.inner.projection().drop_states(of)
    }
    fn states(
        &self,
        ty: &TypeName,
        key: &RecordKey,
        after: Option<Position>,
        through: Position,
        limit: u32,
    ) -> Result<Vec<lakelands_api::record::StoredRecord>> {
        self.inner
            .projection()
            .states(ty, key, after, through, limit)
    }
    fn end_head_only(&self, name: &TypeName, at: Position) -> Result<()> {
        self.inner.projection().end_head_only(name, at)
    }
    fn put_order(&self, name: &TypeName, key: &RecordKey, entry: Option<&[u8]>) -> Result<()> {
        let mut orders = self.probe.orders.lock().unwrap();
        match entry {
            None => drop(orders.remove(&(name.clone(), key.clone()))),
            Some(entry) => drop(orders.insert((name.clone(), key.clone()), entry.to_vec())),
        }
        self.inner.projection().put_order(name, key, entry)
    }
    fn end_order(&self, name: &TypeName) -> Result<()> {
        let mut orders = self.probe.orders.lock().unwrap();
        orders.retain(|(ty, _), _| ty != name);
        self.inner.projection().end_order(name)
    }
    fn put_proposal(&self, proposal: &Proposal, at: Position) -> Result<()> {
        self.inner.projection().put_proposal(proposal, at)
    }
    fn put_quarantined(
        &self,
        row: &lakelands_api::quarantine::Quarantined,
        at: Position,
    ) -> Result<()> {
        self.inner.projection().put_quarantined(row, at)
    }
    fn put_membership(
        &self,
        set: &str,
        ty: &TypeName,
        key: &RecordKey,
        member: bool,
        at: Position,
    ) -> Result<()> {
        let p = self.inner.projection();
        p.put_membership(set, ty, key, member, at)
    }
    fn put_output(&self, seam: &str, input: &Digest, output: &Value, at: Position) -> Result<()> {
        self.inner.projection().put_output(seam, input, output, at)
    }
    fn mark_applied(&self, applied: &lakelands_api::engine::Applied) -> Result<()> {
        self.inner.projection().mark_applied(applied)
    }
    fn clear(&self) -> Result<()> {
        self.probe.orders.lock().unwrap().clear();
        self.inner.projection().clear()
    }
    fn compact_step(&self, how: lakelands_api::engine::Compact) -> Result<Reclaimed> {
        self.inner.projection().compact_step(how)
    }
    fn put_thinned_act(&self, act: &lakelands_api::read::ThinnedAct, at: Position) -> Result<()> {
        self.inner.projection().put_thinned_act(act, at)
    }
    fn put_thinned(
        &self,
        ty: &TypeName,
        key: &RecordKey,
        before: lakelands_api::time::Timestamp,
        at: Position,
    ) -> Result<()> {
        self.inner.projection().put_thinned(ty, key, before, at)
    }
}

impl EngineOpener for ProbedOpener {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn log_ends(&self, location: &Location) -> Result<Option<(CanonicalEvent, CanonicalEvent)>> {
        self.0.log_ends(location)
    }
    fn open(&self, location: &Location, mode: OpenMode) -> Result<Box<dyn LakeEngine>> {
        Ok(Box::new(Probed {
            inner: self.0.open(location, mode)?,
            probe: self.1.clone(),
        }))
    }
}

/// A handle on the lake `name` of `opener`: two opens of one name through
/// it are two handles on one lake.
pub async fn open(
    opener: &Arc<dyn EngineOpener>,
    name: &str,
    mode: OpenMode,
) -> Arc<dyn lakelands_api::LakeStore> {
    let engines = vec![opener.clone()];
    let seams = lakelands_api::seam::Seams {
        engines,
        ..Default::default()
    };
    let opened = lakelands_store::open(Location::memory(name), seams, mode);
    opened.await.expect("a handle on the lake")
}

/// The calls the lake owes now, entry by entry, a sweep's over every
/// page; the entries taken.
pub fn calls(lake: &lakelands_store::lake::Turn<'_>) -> Vec<lakelands_store::backed::Due> {
    use lakelands_store::backed::{Of, page};
    let owed = std::mem::take(&mut lake.writer().owed);
    let mut calls = Vec::new();
    for mut o in owed {
        loop {
            let (rows, end) = page(lake, &o).expect("a page");
            if let (Of::Sweep { after, .. }, Some((key, _))) = (&mut o.of, rows.last()) {
                *after = Some(key.clone());
            }
            calls.extend(rows.into_iter().flat_map(|(_, c)| c).map(|(d, _)| d));
            if end {
                break;
            }
        }
    }
    calls
}

/// The refusal as invalid a probe plants: of a type named `planted`.
fn planted() -> Error {
    Error::invalid(lakelands_api::error::Case::Undeclared {
        ty: "planted".into(),
    })
}

/// Wait until `done`, for a row that needs another task, or the road
/// beside the writer, to have got somewhere.
pub async fn until(done: impl Fn() -> bool) {
    for _ in 0..5_000 {
        if done() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        tokio::task::yield_now().await;
    }
    panic!("waited five seconds");
}

/// The event that writes `fields` to `ty`/`key` at `version`.
pub fn wrote(ty: &str, key: &str, version: u64, fields: serde_json::Value) -> EventBody {
    EventBody::RecordUpserted {
        ty: ty.into(),
        key: key.into(),
        version: lakelands_api::Version(version),
        patch: lakelands_conformance::fixture::patch(fields),
        made: false,
    }
}

/// The lake's owner, a person granted everything.
pub fn owner(lake: &str) -> lakelands_api::Principal {
    lakelands_api::Principal {
        kind: lakelands_api::PrincipalKind::Human,
        id: "owner".into(),
        lake: lake.into(),
        grants: lakelands_api::Grants::owner(),
    }
}
