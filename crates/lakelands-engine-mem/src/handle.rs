//! A handle onto one lake held in memory: the log and lease, the
//! projection's write side, and the vector index.
//!
//! Handles to one lake share its state; each handle keeps only its open
//! mode, its own open transaction and the lease it took, which it gives
//! up when it is dropped. A handle opened read-only refuses the lease,
//! every append and every write to the projection; one opened for writing
//! appends and seals only under the lease it took itself.

use std::sync::{Arc, Mutex};

use lakelands_api::engine::{
    Applied, CanonicalEvent, Choose, Compact, Declared, LakeEngine, Lease, OpenMode,
    ProjectionStore, ProjectionView, Ranked, Rankings, Reclaimed, StatesOf, TextCounts,
    VectorIndex,
};
use lakelands_api::error::{Act, Case, Error, Result, Situation};
use lakelands_api::event::{Digest, SegmentDigest};
use lakelands_api::id::{LakeId, Position, RecordKey, TypeName};
use lakelands_api::quarantine::Quarantined;
use lakelands_api::record::{StoredRecord, Value};
use lakelands_api::write::{Declaration, Proposal};
use lakelands_core::engines;

use crate::projection::Put;
use crate::vectors::Indexed;
use crate::view::MemView;
use crate::{Lake, NAME, REBUILD_RATE, lock};

/// One handle onto a lake held in memory.
pub struct MemoryLake {
    lake: LakeId,
    mode: OpenMode,
    shared: Arc<Mutex<Lake>>,
    /// The puts of the open transaction, if one is open.
    pending: Mutex<Option<Vec<Put>>>,
    /// The vectors the open transaction indexes and takes out (`None`).
    indexing: Mutex<Vec<Indexed>>,
    /// The lease this handle took and has not given up.
    held: Mutex<Option<Lease>>,
}

impl MemoryLake {
    pub(crate) fn new(lake: LakeId, mode: OpenMode, shared: Arc<Mutex<Lake>>) -> MemoryLake {
        MemoryLake {
            lake,
            mode,
            shared,
            pending: Mutex::new(None),
            indexing: Mutex::default(),
            held: Mutex::new(None),
        }
    }

    /// Refuses a write to the log through a handle opened read-only.
    fn writable(&self) -> Result<()> {
        match self.mode {
            OpenMode::Read => Err(Error::unavailable(Situation::ReadOnly {
                lake: Some(self.lake.to_string()),
                leased_elsewhere: false,
            })),
            OpenMode::Write | OpenMode::Create | OpenMode::Rebuild => Ok(()),
        }
    }

    /// Refuses an append, an import or a seal through a handle that does
    /// not hold `lease`: a copy of another handle's lease writes nothing.
    fn holding(&self, lease: &Lease, undone: Act) -> Result<()> {
        self.writable()?;
        if lock(&self.held).as_ref() == Some(lease) {
            return Ok(());
        }
        Err(Error::unavailable(Situation::LeaseNotHeld {
            fence: Some(lease.fence),
            undone: Some(undone),
        }))
    }

    /// Indexes a vector or takes it out when the open transaction commits,
    /// as its puts land, so that no ranking reads a vector of a state the
    /// projection does not hold yet; at once where none is open.
    fn index(&self, vector: Indexed) {
        match lock(&self.pending).is_some() {
            true => lock(&self.indexing).push(vector),
            false => {
                let mut lake = lock(&self.shared);
                let at = lake.projection.folded.unwrap_or(Position(0));
                lake.vectors.set(vector, at);
            }
        }
    }

    /// Holds a put for the open transaction.
    fn stage(&self, put: Put) -> Result<()> {
        self.writable()?;
        match lock(&self.pending).as_mut() {
            Some(puts) => {
                puts.push(put);
                Ok(())
            }
            None => Err(lakelands_core::engines::unstaged()),
        }
    }
}

impl LakeEngine for MemoryLake {
    fn name(&self) -> &str {
        NAME
    }

    fn rebuild_rate(&self) -> u64 {
        REBUILD_RATE
    }

    fn lake(&self) -> &LakeId {
        &self.lake
    }

    fn take_lease(&self, holder: &str) -> Result<Lease> {
        self.writable()?;
        let mut held = lock(&self.held);
        let lease = lock(&self.shared).log.take_lease(holder, held.as_ref())?;
        *held = Some(lease.clone());
        Ok(lease)
    }

    fn release_lease(&self, lease: &Lease) -> Result<()> {
        lock(&self.shared).log.release_lease(lease);
        let mut held = lock(&self.held);
        if held.as_ref() == Some(lease) {
            *held = None;
        }
        Ok(())
    }

    fn lease_free(&self) -> Result<bool> {
        Ok(lock(&self.shared).log.lease_free())
    }

    fn tip(&self) -> Result<Option<(Position, Digest)>> {
        Ok(lock(&self.shared).log.tip())
    }

    fn append(&self, lease: &Lease, events: &[CanonicalEvent]) -> Result<()> {
        self.holding(lease, Act::Appended)?;
        lock(&self.shared).log.append(lease, events)
    }

    fn import(&self, lease: &Lease, events: &[CanonicalEvent]) -> Result<()> {
        self.holding(lease, Act::Imported)?;
        lock(&self.shared).log.import(lease, events)
    }

    fn read(&self, from: Position, limit: u32) -> Result<Vec<CanonicalEvent>> {
        Ok(lock(&self.shared).log.read(from, limit))
    }

    fn seal_segment(
        &self,
        lease: &Lease,
        imported: bool,
        first: &mut dyn FnMut(&SegmentDigest) -> Result<Vec<CanonicalEvent>>,
    ) -> Result<Option<SegmentDigest>> {
        self.holding(lease, Act::Sealed)?;
        lock(&self.shared).log.seal(lease, imported, first)
    }

    fn segments(&self) -> Result<Vec<SegmentDigest>> {
        Ok(lock(&self.shared).log.segments())
    }

    fn projection(&self) -> &dyn ProjectionStore {
        self
    }

    fn view(&self, as_of: Option<Position>) -> Result<Box<dyn ProjectionView + '_>> {
        let folded = lock(&self.shared).projection.folded;
        let at = lakelands_core::engines::view_at(as_of, folded)?;
        Ok(Box::new(MemView {
            lake: Arc::clone(&self.shared),
            at,
        }))
    }

    /// One lock holds the projection and the vectors: the lists and the
    /// position are of one state.
    fn ranked(&self, ty: &TypeName, asked: &Rankings, k: u32) -> Result<Ranked> {
        let lake = lock(&self.shared);
        let p = &lake.projection;
        let mut lists = Vec::new();
        // The memory engine keeps no counts: it counts them over the head,
        // in the same pass, and is the reference.
        if asked.text.is_some() {
            let head = || p.records_at(ty, p.folded).filter(|r| !r.retired);
            lists.push(match p.type_at(ty, p.folded) {
                Some(decl) => {
                    let kept = |held: bool| {
                        let class = head().filter(|r| held || !r.restricted);
                        let mut counts = TextCounts::default();
                        engines::text_stats(decl, class, ("", None), &mut counts);
                        Ok::<_, Error>(counts.fields)
                    };
                    engines::ranked_text(decl, head(), asked, k, kept)?
                }
                None => Vec::new(),
            });
        }
        let decl = p.type_at(ty, p.folded);
        let seen = asked.seen.as_ref().map(|s| (s, decl));
        for (field, query) in &asked.vectors {
            let top = |m| lake.vectors.nearest(ty, field, query, m);
            let read = |keys: Vec<RecordKey>| {
                let head = |key| p.records.get(&(ty.clone(), key))?.at(p.folded);
                Ok(keys
                    .into_iter()
                    .filter_map(head)
                    .map(|h| h.record(&p.bases))
                    .collect())
            };
            lists.push(lakelands_core::engines::rank_seen(k, seen, top, read)?);
        }
        let (position, judged) = (p.folded, asked.seen.is_some());
        Ok(Ranked {
            position,
            lists,
            judged,
        })
    }

    fn vectors(&self) -> Option<&dyn VectorIndex> {
        Some(self)
    }
}

/// A handle that is dropped gives up the lease it holds, as a process that
/// ends does: the lake is closed when its last writer's handle goes. A
/// lease already lost to a later writer stays with that writer.
impl Drop for MemoryLake {
    fn drop(&mut self) {
        if let Some(lease) = lock(&self.held).take() {
            lock(&self.shared).log.release_lease(&lease);
        }
    }
}

impl ProjectionStore for MemoryLake {
    /// Opens a transaction. Beginning while one is open abandons the open
    /// one, as a rollback would.
    fn begin(&self) -> Result<()> {
        self.writable()?;
        *lock(&self.pending) = Some(Vec::new());
        lock(&self.indexing).clear();
        Ok(())
    }

    fn commit(&self, through: Position) -> Result<()> {
        let puts = lock(&self.pending)
            .take()
            .ok_or_else(|| Error::invalid(Case::CommitUnbegun))?;
        let vectors = std::mem::take(&mut *lock(&self.indexing));
        let mut lake = lock(&self.shared);
        lake.projection.commit(puts, through)?;
        vectors
            .into_iter()
            .for_each(|v| lake.vectors.set(v, through));
        Ok(())
    }

    fn rollback(&self) {
        *lock(&self.pending) = None;
        lock(&self.indexing).clear();
    }

    fn folded_through(&self) -> Result<Option<Position>> {
        Ok(lock(&self.shared).projection.folded)
    }

    fn put_declaration(
        &self,
        declaration: &Declaration,
        version: u32,
        schema_hash: Option<&str>,
        at: Position,
    ) -> Result<()> {
        self.stage(Put::Declaration(Declared {
            declaration: declaration.clone(),
            version,
            schema_hash: schema_hash.map(str::to_owned),
            since: at,
        }))
    }

    fn put_record(&self, record: &StoredRecord) -> Result<()> {
        match lakelands_api::seam::is_head_only(&record.ty) {
            true => self.stage(Put::Head(record.clone())),
            false => self.stage(Put::Record(record.clone())),
        }
    }

    fn put_record_for(&self, record: &StoredRecord, whole: bool) -> Result<()> {
        // A setting put beside the writer marks what it asks for as
        // building; the build fills it in turns (099). Every other put is
        // whole, as before.
        let beside = !whole
            && (lakelands_core::engines::sort_index_type(record).is_some()
                || lakelands_core::engines::series_index_type(record).is_some())
            && !lakelands_api::seam::is_head_only(&record.ty);
        match beside {
            true => self.stage(Put::Live(record.clone())),
            false => self.put_record(record),
        }
    }

    fn end_head_only(&self, name: &TypeName, at: Position) -> Result<()> {
        lakelands_core::engines::head_only(name)?;
        let ty = name.clone();
        self.stage(Put::HeadsEnded { ty, at })
    }

    fn put_order(&self, name: &TypeName, key: &RecordKey, entry: Option<&[u8]>) -> Result<()> {
        self.stage(Put::Order {
            name: name.clone(),
            key: key.clone(),
            entry: entry.map(<[u8]>::to_vec),
        })
    }

    fn end_order(&self, name: &TypeName) -> Result<()> {
        self.stage(Put::OrdersEnded { name: name.clone() })
    }

    fn drop_states(&self, of: StatesOf<'_>) -> Result<()> {
        self.stage(match of {
            StatesOf::Record(ty, key) => Put::DroppedRecord(ty.clone(), key.clone()),
            StatesOf::Superseded(ty, key) => Put::DroppedSuperseded(ty.clone(), key.cloned()),
            StatesOf::Output(seam, input) => Put::DroppedOutput(seam.to_owned(), input.clone()),
            // Memory tests every state, not only those put after `past`:
            // it keeps every base the engines on disk keep, and more.
            StatesOf::Bases(ids, _) => Put::DroppedBases(ids.iter().map(|id| *id as i64).collect()),
        })
    }

    fn states(
        &self,
        ty: &TypeName,
        key: &RecordKey,
        after: Option<Position>,
        through: Position,
        limit: u32,
    ) -> Result<Vec<StoredRecord>> {
        // The transaction's own puts, in the order they were staged, taken
        // before `shared`, in the order `index` locks the two.
        let mine = |p: &&Put| match p {
            Put::Record(r) | Put::Live(r) | Put::Head(r) => (&r.ty, &r.key) == (ty, key),
            Put::DroppedRecord(t, k) => (t, k) == (ty, key),
            Put::DroppedSuperseded(t, k) => t == ty && k.as_ref().is_none_or(|k| k == key),
            _ => false,
        };
        let pending: Vec<Put> = (lock(&self.pending).iter().flatten())
            .filter(mine)
            .cloned()
            .collect();
        let lake = lock(&self.shared);
        let projection = &lake.projection;
        let id = (ty.clone(), key.clone());
        let mut states: Vec<StoredRecord> = (projection.records.get(&id).into_iter())
            .flat_map(|h| h.all().map(|held| held.record(&projection.bases)))
            .collect();
        drop(lake);
        for put in &pending {
            match put {
                Put::Record(r) | Put::Live(r) if (&r.ty, &r.key) == (ty, key) => {
                    let i = states.partition_point(|s| s.position < r.position);
                    match states.get_mut(i) {
                        Some(s) if s.position == r.position => *s = r.clone(),
                        _ => states.insert(i, r.clone()),
                    }
                }
                Put::Head(r) if (&r.ty, &r.key) == (ty, key) => states = vec![r.clone()],
                Put::DroppedRecord(t, k) if (t, k) == (ty, key) => states.clear(),
                Put::DroppedSuperseded(..) => drop(states.drain(..states.len().saturating_sub(1))),
                _ => {}
            }
        }
        let within =
            |s: &StoredRecord| after.is_none_or(|a| s.position > a) && s.position <= through;
        Ok(states
            .into_iter()
            .filter(within)
            .take(limit as usize)
            .collect())
    }

    fn put_proposal(&self, proposal: &Proposal, at: Position) -> Result<()> {
        self.stage(Put::Proposal {
            proposal: proposal.clone(),
            at,
        })
    }

    fn put_quarantined(&self, row: &Quarantined, at: Position) -> Result<()> {
        let row = Box::new(row.clone());
        self.stage(Put::Quarantined { row, at })
    }

    fn put_thinned_act(&self, act: &lakelands_api::read::ThinnedAct, at: Position) -> Result<()> {
        self.stage(Put::ThinnedAct {
            act: act.clone(),
            at,
        })
    }

    fn put_thinned(
        &self,
        ty: &TypeName,
        key: &RecordKey,
        before: lakelands_api::time::Timestamp,
        at: Position,
    ) -> Result<()> {
        self.stage(Put::Thinned {
            ty: ty.clone(),
            key: key.clone(),
            before,
            at,
        })
    }

    fn put_membership(
        &self,
        set: &str,
        ty: &TypeName,
        key: &RecordKey,
        member: bool,
        at: Position,
    ) -> Result<()> {
        self.stage(Put::Membership {
            set: set.to_owned(),
            ty: ty.clone(),
            key: key.clone(),
            member,
            at,
        })
    }

    fn put_output(&self, seam: &str, input: &Digest, output: &Value, at: Position) -> Result<()> {
        self.stage(Put::Output {
            seam: seam.to_owned(),
            input: input.clone(),
            output: output.clone(),
            at,
        })
    }

    fn mark_applied(&self, applied: &Applied) -> Result<()> {
        self.stage(Put::Applied(applied.clone()))
    }

    /// Drops the projection, its kept history and the vector index; the
    /// log and the lease stay. An open transaction is abandoned.
    fn clear(&self) -> Result<()> {
        self.writable()?;
        self.rollback();
        let mut lake = lock(&self.shared);
        lake.projection = Default::default();
        lake.vectors.clear();
        Ok(())
    }

    fn choose_order(&self, ty: &TypeName, step: &Choose) -> Result<Option<RecordKey>> {
        self.writable()?;
        Ok(lock(&self.shared).projection.choose(ty, step))
    }

    /// The memory engine keeps no storage to give back: it measures and
    /// reclaims nothing.
    fn compact_step(&self, _: Compact) -> Result<Reclaimed> {
        self.writable()?;
        Ok(Reclaimed::nothing())
    }
}

impl VectorIndex for MemoryLake {
    fn put(&self, ty: &TypeName, key: &RecordKey, field: &str, vector: &[f32]) -> Result<()> {
        self.index((
            ty.clone(),
            key.clone(),
            field.to_owned(),
            Some(vector.to_vec()),
        ));
        Ok(())
    }

    fn remove(&self, ty: &TypeName, key: &RecordKey, field: &str) -> Result<()> {
        self.index((ty.clone(), key.clone(), field.to_owned(), None));
        Ok(())
    }

    fn count(&self, ty: &TypeName, field: &str) -> Result<u64> {
        Ok(lock(&self.shared).vectors.count(ty, field))
    }
}
