//! A source's values of an erasable field, sealed under that source's key
//! in the log and opened by the fold
//! (`docs/decisions/058-a-source-may-be-forgotten.md`).
//!
//! What is sealed is AES-256-GCM-SIV over canonical bytes, written as the
//! base64 of the cipher's output. A record event's members are sealed
//! together, the object of them in one box the patch leaves out
//! (`docs/decisions/083-a-log-stores-what-an-append-shares-once-and-seals-a-records-values-in-one-box.md`):
//! one tag a record, not one a field, and erasing loses nothing by it, as
//! the members are under one key already. The nonce is made from where the
//! values stand: the source, the type, the record key and the version
//! before the event; or, for a recorded output, the seam and the input.
//! So the same values against
//! the same state seal to the same bytes, and a redelivery keeps its
//! ingest id, while two records or two versions never share one. The fold
//! makes the nonce again from the event, so a sealed value moved to
//! another place does not open.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use aes_gcm_siv::aead::{Aead, KeyInit};
use aes_gcm_siv::{Aes256GcmSiv, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hkdf::HkdfExtract;
use hmac::{Hmac, Mac};
use lakelands_api::engine::{LakeEngine, ProjectionView};
use lakelands_api::error::damaged;
use lakelands_api::error::lock;
use lakelands_api::error::{Flaw, Part, Seam, Situation};
use lakelands_api::event::{Digest, Event, EventBody, Sealed};
use lakelands_api::id::KeyId;
use lakelands_api::seam::{DataKey, KeyStore};
use lakelands_api::{Error, FieldName, LakeId, Position, Result, SourceId, Value};
use lakelands_core::canonical;
use lakelands_core::log::{PROOF_PAGE, Restorer};
use sha2::{Digest as _, Sha256};
use zeroize::{Zeroize, Zeroizing};

/// The sources' keys an open lake was given, never written anywhere: by the
/// writer, which seals and folds, and by a read that computes through a kept
/// step. A version is asked of the host's key store once and held; a key
/// apart is held no longer than the ingest window that made it.
pub struct Keys {
    lake: LakeId,
    store: Option<Arc<dyn KeyStore>>,
    /// The lake's log, which names the keys a delivery sealed apart sealed
    /// each value under ([`Self::apart_named`]).
    log: Option<Arc<dyn LakeEngine>>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// Each key, by source and version.
    by: BTreeMap<(SourceId, KeyId), DataKey>,
    /// The version of each source's key its new values are sealed with,
    /// and the newest the log had used when it was chosen.
    sealing: BTreeMap<SourceId, (KeyId, Option<KeyId>)>,
    /// Each source's list [`USED`] as the projection held it at a
    /// position ([`Keys::listed`]).
    lists: BTreeMap<SourceId, (Position, Arc<List>)>,
    /// Raised each time lists are forgotten: a list read before is not
    /// kept after, as a reader outside the writer's lock may have read it
    /// from a view a rebuild was clearing.
    generation: u64,
    /// The versions an act of removal destroys (065), from the moment it
    /// names them: none seals again, though the key store has not yet
    /// destroyed it.
    doomed: BTreeSet<(SourceId, KeyId)>,
    /// The versions and keys apart the host said were left behind (129):
    /// none seals again, and a value one sealed that the key store does
    /// not give folds as no value rather than failing closed.
    left: BTreeSet<(SourceId, KeyId)>,
    /// The versions a writer sealed under that were asked of the key
    /// store again since its last window began ([`Keys::window`]).
    asked: BTreeSet<(SourceId, KeyId)>,
    /// The keys apart the running window seals under ([`Keys::lend`]),
    /// for its judgement, stamp and fold: none outlasts it.
    lent: BTreeMap<(SourceId, KeyId), DataKey>,
    /// The versions and keys apart proven where the fold failed to open
    /// a value ([`Keys::prove_failed`]).
    proven: BTreeSet<(SourceId, KeyId)>,
}

/// A running writer's window: dropped, what it lent is held no more.
#[must_use]
pub struct Window<'a>(&'a Keys);

impl Drop for Window<'_> {
    fn drop(&mut self) {
        lock(&self.0.held).lent.clear();
    }
}

/// The list [`USED`] keeps for a source, read once: as kept, and each
/// version with the position of its first use, in that order.
pub struct List {
    /// The list as kept.
    pub value: Value,
    /// Each version with the position of its first use.
    pub firsts: Vec<(KeyId, Position)>,
    /// When the newest version was first used, where the list says.
    pub newest: Option<lakelands_api::Timestamp>,
    /// The versions a delivery sealed apart sealed under, which the list
    /// marks: only a value of one of these is read for its apart keys
    /// ([`Keys::apart_named`]).
    pub apart: Vec<KeyId>,
    /// The versions the host said were left behind, which the list marks
    /// with a fifth member, `true` (129): a writer that opens over a kept
    /// projection knows them without reading the act again.
    pub left: Vec<KeyId>,
}

impl List {
    /// The list kept as `value`.
    pub fn of(value: Value) -> List {
        let firsts = firsts(Some(&value));
        let last = value.as_array().and_then(|l| l.last());
        let newest = last.and_then(|l| l.get(2)?.as_i64());
        let newest = newest.map(lakelands_api::Timestamp);
        let entries = value.as_array().into_iter().flatten();
        let marked = entries.filter(|l| l.get(3) == Some(&Value::Bool(true)));
        let apart = marked.filter_map(|l| Some(KeyId::from(l.get(0)?.as_str()?)));
        let apart = apart.collect();
        let entries = value.as_array().into_iter().flatten();
        let marked = entries.filter(|l| l.get(4) == Some(&Value::Bool(true)));
        let left = marked.filter_map(|l| Some(KeyId::from(l.get(0)?.as_str()?)));
        let left = left.collect();
        List {
            value,
            firsts,
            newest,
            apart,
            left,
        }
    }
}

impl Keys {
    /// The keys of `lake`, from `store`, whose log `log` holds.
    pub fn new(
        lake: LakeId,
        store: Option<Arc<dyn KeyStore>>,
        log: Option<Arc<dyn LakeEngine>>,
    ) -> Keys {
        let held = Mutex::new(Held::default());
        Keys {
            lake,
            store,
            log,
            held,
        }
    }

    /// The keys apart that `source`'s ingest at `at` names in `sealed`
    /// (065): as `known` holds them, else read from the log, one read a
    /// position, and kept in `known`. None where the event there is not
    /// an ingest of `source`'s, or the keys were given no log.
    pub fn apart_named(
        &self,
        known: &Apart,
        source: &SourceId,
        at: Position,
    ) -> Result<Vec<KeyId>> {
        let cached = lock(&known.0).get(&at).cloned();
        let named = match cached {
            Some(named) => named,
            None => {
                let Some(log) = &self.log else {
                    return Ok(Vec::new());
                };
                let read = log.read(at, 1)?;
                let stored = read.first().filter(|s| s.position == at);
                let e = stored.map(crate::log::open).transpose()?;
                let ingest = e.filter(|e| matches!(e.body, EventBody::RecordIngested { .. }));
                let named = ingest.and_then(|e| Some((e.source?, e.sealed?.apart)));
                lock(&known.0).insert(at, named.clone());
                named
            }
        };
        let of = named.filter(|(s, _)| s == source);
        Ok(of.map(|(_, apart)| apart).unwrap_or_default())
    }

    fn store(&self) -> Result<&dyn KeyStore> {
        self.store
            .as_deref()
            .ok_or_else(|| Error::unbound(Seam::KeyStore))
    }

    /// The version of `source`'s key its new values are sealed with, and
    /// the key: the newest the key store holds, or a new one where it
    /// holds none and the log holds nothing `source` sealed (`newest`, the
    /// newest version the log used, [`USED`]), or where `rotate` says it
    /// belongs to a period past ([`rotates`]). A key store that lost the
    /// last of them answers `key_missing` here, at the write, and is never
    /// given a new key the old values would read as erased. A version an
    /// act of removal took is not lost, though: from its first turn it
    /// seals nothing, and the source seals under a new one (099). One the
    /// key store still holds, its destroy failed inside that turn, leaves
    /// 065's case.
    /// Without a key store, refused as `Unbound`.
    pub fn sealing(
        &self,
        source: &SourceId,
        newest: Option<&KeyId>,
        rotate: bool,
    ) -> Result<(KeyId, DataKey)> {
        // A choice stands while the log's newest version is the one it was
        // made over, or the one chosen: where another writer sealed with a
        // newer one while this one held no lease, it is made again, so the
        // versions a source seals with only rise.
        let held = lock(&self.held).sealing.get(source).cloned();
        let last = newest;
        let held = held.filter(|(id, _)| !(rotate && last == Some(id)));
        let stands =
            |(id, over): &(KeyId, Option<KeyId>)| last == Some(id) || last == over.as_ref();
        let id = held.filter(stands).map(|(id, _)| id);
        let id = match id {
            Some(id) => id,
            None => {
                let store = self.store()?;
                let mut ids = store.ids(&self.lake, source)?;
                let held_by_store = newest.is_some_and(|u| ids.contains(u));
                {
                    let held = lock(&self.held);
                    let gone = |k: &KeyId| {
                        let k = (source.clone(), k.clone());
                        held.doomed.contains(&k) || held.left.contains(&k)
                    };
                    ids.retain(|k| !gone(k));
                }
                // A newest version the host said was left behind is taken,
                // not lost, whether the key store gives it or not (129).
                let left = newest.is_some_and(|u| self.left(source, u));
                if let Some(last) = newest.filter(|u| !ids.contains(u)) {
                    // A version the act destroyed is not lost: from its
                    // first turn it seals nothing, and the source seals
                    // under a new one (099). One the key store still
                    // holds was not destroyed, a crash inside that turn:
                    // it is 065's case, a lost key.
                    let taken = left
                        || !held_by_store
                            && lock(&self.held)
                                .doomed
                                .contains(&(source.clone(), last.clone()));
                    if !taken {
                        let (source, key) = (source.clone(), last.clone());
                        return Err(Error::unavailable(Situation::KeyMissing { source, key }));
                    }
                }
                // A version made and not yet used is a new period's
                // already.
                // After versions left behind, a new one is made, whatever
                // older one the key store still gives, so versions only
                // rise; one the log named already would name two keys.
                let id = match ids.last() {
                    Some(id) if !left && !(rotate && newest == Some(id)) => id.clone(),
                    _ => {
                        let id = store.create(&self.lake, source)?;
                        if self.left(source, &id) {
                            return Err(damaged(
                                Part::KeyStore,
                                None,
                                Flaw::KeyNamedAgain {
                                    source: source.clone(),
                                    key: id,
                                },
                            ));
                        }
                        id
                    }
                };
                let chosen = (id.clone(), last.cloned());
                lock(&self.held).sealing.insert(source.clone(), chosen);
                id
            }
        };
        let key = self.asked(source, &id)?;
        Ok((id, key))
    }

    /// Begin a writer's window, an ingest's or a backed output's record:
    /// each version it seals under is asked of the key store again before
    /// its first value is sealed ([`Self::asked`]), so a key deleted or
    /// swapped between two writes is refused, never sealed under as held.
    pub fn window(&self) -> Window<'_> {
        lock(&self.held).asked.clear();
        Window(self)
    }

    /// Give the window the key apart `id` it seals under, which its call
    /// keeps: it is not asked of the key store while the window lasts.
    pub fn lend(&self, source: &SourceId, id: &KeyId, key: DataKey) {
        let at = (source.clone(), id.clone());
        lock(&self.held).lent.insert(at, key);
    }

    /// `source`'s key `id` to seal with, asked again once a window: one
    /// no longer given is dropped and refused as `key_missing`, other
    /// bytes are proven ([`Self::prove`]) and held in place of the old.
    /// Every pass that seals asks through here ([`Ciphers::sealed`]).
    fn asked(&self, source: &SourceId, id: &KeyId) -> Result<DataKey> {
        let at = (source.clone(), id.clone());
        let held = {
            let held = lock(&self.held);
            if held.asked.contains(&at)
                && let Some(k) = held.by.get(&at)
            {
                return Ok(k.clone());
            }
            held.by.get(&at).cloned()
        };
        let Some(given) = self.store()?.key(&self.lake, source, id)? else {
            let mut held = lock(&self.held);
            held.by.remove(&at);
            held.sealing.remove(source);
            let (source, key) = (source.clone(), id.clone());
            return Err(Error::unavailable(Situation::KeyMissing { source, key }));
        };
        if held.as_ref().is_none_or(|k| k.0 != given.0) {
            self.prove(source, id, &given)?;
            lock(&self.held).by.insert(at.clone(), given);
        }
        lock(&self.held).asked.insert(at);
        self.key(source, id)
    }

    /// A new key of `source` outside its versions, for the delivery an
    /// ingest seals apart (065): refused as unbound where the key store
    /// makes none. The caller keeps it: the lake holds no key apart.
    pub fn apart(&self, source: &SourceId) -> Result<(KeyId, DataKey)> {
        let store = self.store()?;
        let id = store.create_apart(&self.lake, source)?;
        let Some(key) = store.key(&self.lake, source, &id)? else {
            let (source, key) = (source.clone(), id);
            return Err(Error::unavailable(Situation::KeyMissing { source, key }));
        };
        Ok((id, key))
    }

    /// [`Self::apart`] for each of `sources`, in order, asked of the key
    /// store in one request (087).
    pub fn apart_many(&self, sources: &[SourceId]) -> Result<Vec<(KeyId, DataKey)>> {
        self.store()?.create_apart_many(&self.lake, sources)
    }

    /// The key `sealed` names of `source`: its version, composed with the
    /// keys of deliveries sealed apart it names ([`compose`]). One the key
    /// store does not give fails closed, naming it.
    pub fn sealed(&self, source: &SourceId, sealed: &Sealed) -> Result<DataKey> {
        present(source, self.opened_sealed(source, sealed)?)
    }

    /// [`Self::sealed`], or those of its keys the key store does not
    /// give, in its order: destroyed, which only an act in the log makes
    /// an erasure.
    pub fn opened_sealed(
        &self,
        source: &SourceId,
        sealed: &Sealed,
    ) -> Result<std::result::Result<DataKey, Vec<KeyId>>> {
        let (mut keys, mut missing) = (Vec::with_capacity(1 + sealed.apart.len()), Vec::new());
        for id in std::iter::once(&sealed.key).chain(&sealed.apart) {
            match self.opened(source, id)? {
                Some(k) => keys.push(k),
                None => missing.push(id.clone()),
            }
        }
        if !missing.is_empty() {
            return Ok(Err(missing));
        }
        let (version, apart) = keys.split_first().expect("a seal names its version");
        Ok(Ok(compose(version, apart)))
    }

    /// The key of `source` of version `id`. One the key store does not
    /// give fails closed: a lost key is never read as an erasure.
    pub fn key(&self, source: &SourceId, id: &KeyId) -> Result<DataKey> {
        self.opened(source, id)?.ok_or_else(|| {
            let (source, key) = (source.clone(), id.clone());
            Error::unavailable(Situation::KeyMissing { source, key })
        })
    }

    /// The key of `source` of version `id`, or `None` where the key store
    /// gives none: destroyed, which only a forgetting in the log makes an
    /// erasure ([`FORGOTTEN`]). A version is held once proven
    /// ([`Self::prove`]); a key apart is asked of the key store each time,
    /// so what is held grows with versions, not with deliveries.
    pub fn opened(&self, source: &SourceId, id: &KeyId) -> Result<Option<DataKey>> {
        let at = (source.clone(), id.clone());
        {
            let held = lock(&self.held);
            if let Some(k) = held.by.get(&at).or_else(|| held.lent.get(&at)) {
                return Ok(Some(k.clone()));
            }
        }
        let Some(k) = self.store()?.key(&self.lake, source, id)? else {
            return Ok(None);
        };
        if self.prove(source, id, &k)? {
            lock(&self.held).by.insert(at, k.clone());
        }
        Ok(Some(k))
    }

    /// Prove `key`, given as `source`'s version `id`: it must open the
    /// first value `id` sealed ([`USED`]) with its apart keys, or, where
    /// one of those is destroyed, the next value whose apart keys stand,
    /// up to the next version's first use; else it is `key_other`. A
    /// version with no value left to open has nothing to open wrongly and
    /// is taken. Answers whether `id` is a version the log used.
    fn prove(&self, source: &SourceId, id: &KeyId, key_of: &DataKey) -> Result<bool> {
        let Some(log) = &self.log else {
            return Ok(false);
        };
        let list = self.listed(&*log.view(None)?, source)?;
        let Some((i, list)) =
            list.and_then(|l| Some((l.firsts.iter().position(|f| &f.0 == id)?, l)))
        else {
            // A key apart is in no list of versions: it is proven where
            // the fold fails to open a value it sealed (`prove_failed`).
            return Ok(false);
        };
        let apart = list.apart.contains(id);
        let (at, until) = (list.firsts[i].1, list.firsts.get(i + 1).map(|(_, p)| *p));
        self.prove_from(source, (id, key_of), (at, until, apart))
    }

    /// Prove the keys of `e`, whose value the fold failed to open, before
    /// the list [`USED`] or the row [`APART`] names them: its version by
    /// the same proof as [`Self::prove`], from the first use the list
    /// gives (the fold's own `staged` one before the view's), else from
    /// that value; and each of its keys apart from the first value the
    /// row of `e`'s source and delivery names it at, else from that
    /// value. A key apart is in no list of versions, so the fold's
    /// failure is where it is first proven. A key is proven once per
    /// open. `key_other` where the key store gives other bytes; `Ok`
    /// where it does not, and the failure stands.
    pub fn prove_failed(
        &self,
        source: &SourceId,
        e: &Event,
        (view, staged): (&dyn ProjectionView, &crate::backed::Recorded),
    ) -> Result<()> {
        let Some(sealed) = &e.sealed else {
            return Ok(());
        };
        let last = |at: (&str, Digest)| -> Result<Option<Value>> {
            match staged.get(&(at.0.to_owned(), at.1.clone())) {
                Some(l) => Ok(l.last().map(|(_, v)| v.clone())),
                None => Ok(view.output(at.0, &at.1)?.map(|(_, v)| v)),
            }
        };
        let id = &sealed.key;
        if let Some(key_of) = self.unproven(source, id)? {
            let list = last((USED, used_by(source)))?.map(List::of);
            let at =
                (list.as_ref()).and_then(|l| Some((l, l.firsts.iter().position(|f| &f.0 == id)?)));
            let (first, until) = match at {
                Some((l, i)) => (l.firsts[i].1, l.firsts.get(i + 1).map(|(_, p)| *p)),
                None => (e.position, None),
            };
            let apart = !sealed.apart.is_empty() || list.is_some_and(|l| l.apart.contains(id));
            self.prove_from(source, (id, &key_of), (first, until, apart))?;
            lock(&self.held).proven.insert((source.clone(), id.clone()));
        }
        let row = match &e.delivery {
            Some(d) => last((APART, apart_of(source, d)))?,
            None => None,
        };
        for a in &sealed.apart {
            let Some(key_of) = self.unproven(source, a)? else {
                continue;
            };
            let named = row
                .as_ref()
                .filter(|r| r.get(0).and_then(Value::as_str) == Some(a.as_str()));
            let first = named
                .and_then(|r| r.get(1)?.as_u64())
                .map_or(e.position, Position);
            self.prove_from(source, (a, &key_of), (first, Some(e.position.next()), true))?;
            lock(&self.held).proven.insert((source.clone(), a.clone()));
        }
        Ok(())
    }

    /// The bytes the key store gives under `source`'s `id`, where `id` is
    /// not yet proven by [`Self::prove_failed`] and the key store gives it.
    fn unproven(&self, source: &SourceId, id: &KeyId) -> Result<Option<DataKey>> {
        let at = (source.clone(), id.clone());
        if lock(&self.held).proven.contains(&at) {
            return Ok(None);
        }
        self.store()?.key(&self.lake, source, id)
    }

    /// Prove `key_of`, given as `source`'s `id`, a version or a key apart:
    /// the first value from `at`, before `until`, sealed with it and
    /// whose other keys the key store gives must open under them; else
    /// it is `key_other` at that value's position. A value that fails
    /// under keys apart as well cannot say which of its keys is other, so
    /// the walk goes on to the next value: `key_other` at the first that
    /// failed where none opens. Read a page at a time where a value may
    /// be sealed apart (`apart`), else one event.
    ///
    /// The bound: a value under a key apart the store no longer gives
    /// (crypto-shredded) is skipped, so where no value of the version
    /// opens the walk reads every event from its first use to `until`,
    /// or to the log's end for the newest version, at every open and
    /// every window that finds other bytes: one read a page, each event
    /// opened once from its block, the key store asked once a key apart
    /// (`tests/proof_growth.rs` counts both).
    fn prove_from(
        &self,
        source: &SourceId,
        (id, key_of): (&KeyId, &DataKey),
        (mut at, until, apart): (Position, Option<Position>, bool),
    ) -> Result<bool> {
        let Some(log) = &self.log else {
            return Ok(false);
        };
        let other = |position| {
            let (source, key) = (source.clone(), id.clone());
            Error::unavailable(Situation::KeyOther {
                source,
                key,
                position,
            })
        };
        // Without a value sealed apart the first value proves: one read.
        let page = if apart { PROOF_PAGE } else { 1 };
        let (mut failed, mut restorer) = (None, Restorer::default());
        // A key apart is asked once a walk: shredded, every value under it
        // is skipped without asking again.
        let mut given = std::collections::HashMap::new();
        'walk: loop {
            let read = log.read(at, page)?;
            let Some(last) = read.last() else {
                break;
            };
            at = last.position.next();
            for stored in &read {
                if until.is_some_and(|u| stored.position >= u) {
                    break 'walk;
                }
                let e = crate::log::open_with(&mut restorer, stored)?;
                let mut e = lifted(&e).unwrap_or(e);
                let sealed = (e.sealed.clone()).filter(|s| &s.key == id || s.apart.contains(id));
                let Some(sealed) = sealed.filter(|_| e.source.as_ref() == Some(source)) else {
                    continue;
                };
                let mut keys = Vec::with_capacity(1 + sealed.apart.len());
                for k in std::iter::once(&sealed.key).chain(&sealed.apart) {
                    match k == id {
                        true => keys.push(key_of.clone()),
                        false => {
                            if !given.contains_key(k) {
                                given.insert(k.clone(), self.store()?.key(&self.lake, source, k)?);
                            }
                            match given[k].clone() {
                                Some(k) => keys.push(k),
                                None => break,
                            }
                        }
                    }
                }
                if keys.len() < 1 + sealed.apart.len() {
                    continue;
                }
                let (version, others) = keys.split_first().expect("a seal names its version");
                let position = e.position;
                if open(&mut e, &cipher(&compose(version, others))).is_ok() {
                    return Ok(true);
                }
                if others.is_empty() {
                    return Err(other(position));
                }
                failed.get_or_insert(position);
            }
            if page == 1 {
                break;
            }
        }
        failed.map_or(Ok(true), |p| Err(other(p)))
    }

    /// Prove every version the key store gives of every source that
    /// sealed ([`SEALERS`]): a wrong key store fails the open.
    pub fn prove_all(&self, view: &dyn ProjectionView) -> Result<()> {
        if self.store.is_none() {
            return Ok(());
        }
        let sources = view.output(USED, &sealers_at())?.map(|(_, v)| v);
        for source in sealers(sources.as_ref()) {
            let Some(list) = self.listed(view, &source)? else {
                continue;
            };
            for (id, _) in &list.firsts {
                self.opened(&source, id)?;
            }
        }
        Ok(())
    }

    /// The list [`USED`] keeps for `source` as `view` holds it, read from
    /// the engine once at each position of the view: it grows by an entry
    /// a key period, and is read at every sealed value, so reading it
    /// whole each time would cost a write in proportion to the source's
    /// periods. It changes only with an event that seals, which moves the
    /// position, and a rebuild, which forgets every list kept
    /// ([`Self::unlist`]), as [`Self::destroy`] forgets a source's; a view
    /// of no position is read each time. A list read across a forgetting
    /// of the lists is not kept, as the shapes are not: a reader outside
    /// the writer's lock may have read it before the rebuild's clear. A
    /// rebuild by the writer of
    /// another process is not seen here: a list read while it refolds is
    /// kept until the head moves past the position it was read at.
    pub fn listed(
        &self,
        view: &dyn ProjectionView,
        source: &SourceId,
    ) -> Result<Option<Arc<List>>> {
        let at = view.position();
        let (kept, generation) = {
            let held = lock(&self.held);
            (held.lists.get(source).cloned(), held.generation)
        };
        if let (Some(at), Some((was, list))) = (at, kept)
            && was == at
        {
            return Ok(Some(list));
        }
        let Some((_, value)) = view.output(USED, &used_by(source))? else {
            return Ok(None);
        };
        let list = Arc::new(List::of(value));
        let mut held = lock(&self.held);
        // The versions it marks left behind are known from here on (129).
        let left = list.left.iter().map(|k| (source.clone(), k.clone()));
        held.left.extend(left);
        if let Some(at) = at.filter(|_| held.generation == generation) {
            held.lists.insert(source.clone(), (at, list.clone()));
        }
        Ok(Some(list))
    }

    /// Forget every list [`Self::listed`] kept: a rebuild folds them again.
    pub fn unlist(&self) {
        let mut held = lock(&self.held);
        held.lists.clear();
        held.proven.clear();
        held.generation += 1;
    }

    /// Whether the key store holds `source`'s key `id`, asked of it, not
    /// of memory; none is held without a key store.
    pub fn holds(&self, source: &SourceId, id: &KeyId) -> Result<bool> {
        match &self.store {
            Some(store) => Ok(store.key(&self.lake, source, id)?.is_some()),
            None => Ok(false),
        }
    }

    /// The versions of `source`'s key the key store holds; none without
    /// a key store, which seals nothing.
    pub fn ids(&self, source: &SourceId) -> Result<Vec<KeyId>> {
        match &self.store {
            Some(store) => store.ids(&self.lake, source),
            None => Ok(Vec::new()),
        }
    }

    /// Whether the key store destroys a version with those before it: an
    /// act of removal shreds nothing where it does not (065).
    pub fn shreds(&self) -> bool {
        self.store.as_ref().is_some_and(|s| s.destroys_versions())
    }

    /// Drop `source`'s keys from memory, then have the key store destroy
    /// every version of them (058), and mark the source destroyed though
    /// an act of removal took every version already (065). Destroying what
    /// is destroyed is no change.
    pub fn destroy(&self, source: &SourceId) -> Result<()> {
        {
            let mut held = lock(&self.held);
            held.by.retain(|(s, _), _| s != source);
            held.sealing.remove(source);
            held.lists.remove(source);
            held.generation += 1;
        }
        match &self.store {
            Some(store) => store.destroy(&self.lake, source),
            None => Ok(()),
        }
    }

    /// Drop the versions `keys` of `source`'s key, a prefix of them oldest
    /// first, from memory, so the open lake seals and opens with none of
    /// them again, then have the key store destroy the newest it still
    /// holds, and with it every older one (065). A prefix destroyed
    /// already is no change.
    pub fn destroy_versions(&self, source: &SourceId, keys: &[KeyId]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        {
            let mut held = lock(&self.held);
            held.by
                .retain(|(s, id), _| s != source || !keys.contains(id));
            if held
                .sealing
                .get(source)
                .is_some_and(|(id, _)| keys.contains(id))
            {
                held.sealing.remove(source);
            }
            held.lists.remove(source);
            held.generation += 1;
            let doomed = keys.iter().map(|k| (source.clone(), k.clone()));
            held.doomed.extend(doomed);
        }
        // With no key store there is none to destroy, as for a source's
        // whole key: an import with none needs no key for these versions.
        let Some(store) = &self.store else {
            return Ok(());
        };
        let ids = store.ids(&self.lake, source)?;
        match keys.iter().rev().find(|k| ids.contains(k)) {
            Some(newest) => store.destroy_version(&self.lake, source, newest),
            None => Ok(()),
        }
    }

    /// Drop the keys `keys` of `source`'s deliveries sealed apart from
    /// memory, so none seals again, though the key store has not yet
    /// destroyed it, then have the key store destroy each it still holds
    /// (065). A key gone already is no change, so a key store that makes
    /// no such key is never asked.
    pub fn destroy_apart(&self, source: &SourceId, keys: &[KeyId]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        {
            let mut held = lock(&self.held);
            held.by
                .retain(|(s, id), _| s != source || !keys.contains(id));
            let doomed = keys.iter().map(|k| (source.clone(), k.clone()));
            held.doomed.extend(doomed);
        }
        let Some(store) = &self.store else {
            return Ok(());
        };
        for id in keys {
            if self.holds(source, id)? {
                store.destroy_apart(&self.lake, source, id)?;
            }
        }
        Ok(())
    }

    /// Keep that an act of removal named `source`'s keys `keys`, versions
    /// and keys apart alike, without asking the key store anything: what a
    /// writer just opened is told of the acts the projection lists (099),
    /// whose destroys left no trace but the versions' absence.
    pub fn doom(&self, source: &SourceId, keys: &[KeyId]) {
        if keys.is_empty() {
            return;
        }
        let doomed = keys.iter().map(|k| (source.clone(), k.clone()));
        lock(&self.held).doomed.extend(doomed);
    }

    /// Keep that the host said `source`'s keys `keys`, versions and keys
    /// apart alike, were left behind (129): none seals again, and a value
    /// one sealed that the key store does not give folds as no value.
    pub fn leave(&self, source: &SourceId, keys: &[KeyId]) {
        let left = keys.iter().map(|k| (source.clone(), k.clone()));
        lock(&self.held).left.extend(left);
    }

    /// Whether the host said `source`'s key `id` was left behind.
    pub fn left(&self, source: &SourceId, id: &KeyId) -> bool {
        lock(&self.held)
            .left
            .contains(&(source.clone(), id.clone()))
    }

    /// Whether an act of removal named `source`'s key `id`: from then on
    /// it seals nothing.
    pub fn doomed(&self, source: &SourceId, id: &KeyId) -> bool {
        lock(&self.held)
            .doomed
            .contains(&(source.clone(), id.clone()))
    }
}

/// The ciphers one pass that seals or opens many values builds (an
/// append, an ingest's window, a fold of a page or of an append): each
/// key a seal names built into its [`cipher`] at its first value, not at
/// each, by source and the versions and keys apart it is composed of.
/// They live only as long as the pass, so none outlives a key an act
/// drops after it, and the lake keeps none.
#[derive(Default)]
pub struct Ciphers(BTreeMap<(SourceId, Vec<KeyId>), Aes256GcmSiv>);

impl Ciphers {
    /// The cipher to seal under the key `sealed` names of `source`, its
    /// version asked again once a window ([`Keys::window`]), failing closed
    /// as [`Keys::sealed`] does.
    pub fn sealed(
        &mut self,
        keys: &Keys,
        source: &SourceId,
        sealed: &Sealed,
    ) -> Result<&Aes256GcmSiv> {
        keys.asked(source, &sealed.key)?;
        present(source, self.opened(keys, source, sealed)?)
    }

    /// The cipher of [`Keys::opened_sealed`]'s key, or those of its keys
    /// the key store does not give, as it answers them.
    pub fn opened(
        &mut self,
        keys: &Keys,
        source: &SourceId,
        sealed: &Sealed,
    ) -> Result<std::result::Result<&Aes256GcmSiv, Vec<KeyId>>> {
        let ids = std::iter::once(&sealed.key).chain(&sealed.apart);
        let at = (source.clone(), ids.cloned().collect());
        Ok(Ok(match self.0.entry(at) {
            Entry::Occupied(c) => c.into_mut(),
            Entry::Vacant(v) => match keys.opened_sealed(source, sealed)? {
                Ok(key) => v.insert(cipher(&key)),
                Err(missing) => return Ok(Err(missing)),
            },
        }))
    }
}

/// What `opened` gives of `source`'s keys, or a refusal naming the first
/// of them missing.
fn present<T>(source: &SourceId, opened: std::result::Result<T, Vec<KeyId>>) -> Result<T> {
    opened.map_err(|mut missing| {
        let (source, key) = (source.clone(), missing.remove(0));
        Error::unavailable(Situation::KeyMissing { source, key })
    })
}

/// The cipher of `key`: the AES schedule of `key` as AES-GCM-SIV's
/// key-generating key, wiped when the cipher is dropped. Only that is
/// saved where a cipher is kept: each value sealed or opened still
/// derives its own authentication and encryption keys from its nonce,
/// and expands the encryption key's schedule.
pub fn cipher(key: &DataKey) -> Aes256GcmSiv {
    Aes256GcmSiv::new((&key.0).into())
}

/// One key from a version of a source's key and the keys of deliveries
/// sealed apart that seal with it (065): HKDF-SHA-256 with an empty salt
/// over the version's bytes then each apart key's, info
/// `lakelands:apart:v1`. With none apart it is the version itself.
pub fn compose(version: &DataKey, apart: &[DataKey]) -> DataKey {
    if apart.is_empty() {
        return version.clone();
    }
    DataKey(*hkdf(
        std::iter::once(version).chain(apart),
        b"lakelands:apart:v1",
    ))
}

/// The store's own seam under which the fold keeps the sources the log
/// forgot, each with what of its act is still owed: `owed` where the
/// projection may hold its values, `rebuilt` where a rebuild after its
/// keys were destroyed erased them and the reclaim is owed, `done`.
pub const FORGOTTEN: &str = "sys:forgotten";

/// The input [`FORGOTTEN`] keeps its one list under.
pub fn forgotten_at() -> Digest {
    crate::backed::digest(&Value::from("forgotten"))
}

/// What of a forgetting is owed, by source, from the list [`FORGOTTEN`]
/// keeps.
pub fn forgotten(list: Option<&Value>) -> BTreeMap<SourceId, String> {
    let all = list.and_then(Value::as_object).into_iter().flatten();
    all.filter_map(|(s, v)| Some((SourceId::from(s.as_str()), v.as_str()?.to_owned())))
        .collect()
}

/// Erase in place what `event`'s `sealed` names, a forgotten source's
/// values: each patch member is cleared, and a recorded output dropped.
/// The fields erased, for their provenance to say so.
pub fn erase(event: &mut Event) -> Vec<lakelands_api::FieldName> {
    let Some(sealed) = event.sealed.take() else {
        return Vec::new();
    };
    match &mut event.body {
        EventBody::RecordIngested { patch, .. } => {
            // A box's members are not in the patch: each is erased there.
            for f in &sealed.fields {
                patch.insert(f.clone(), Value::Null);
            }
            sealed.fields
        }
        EventBody::OutputRecorded { output, .. } => {
            *output = None;
            Vec::new()
        }
        // A quarantined record's sealed cells are not there at all (085).
        EventBody::RecordQuarantined { .. } => sealed.fields,
        _ => Vec::new(),
    }
}

/// A `record_quarantined` as the fold and the acts read it: its `sealed`
/// and its `seen_at` on its envelope, where a `record_ingested` carries
/// them, so that what opens, erases and selects a landed value reaches its
/// cells too (085); `None` for any other event.
pub fn lifted(e: &Event) -> Option<Event> {
    let EventBody::RecordQuarantined {
        sealed, seen_at, ..
    } = &e.body
    else {
        return None;
    };
    let mut l = e.clone();
    (l.sealed, l.seen_at) = (sealed.clone(), *seen_at);
    if let EventBody::RecordQuarantined { sealed, .. } = &mut l.body {
        *sealed = None;
    }
    Some(l)
}

/// The store's own seam under which the fold keeps, for each source, the
/// versions of its key the log sealed with, each with the position of its
/// first use, in that order. A source seals with the newest version its
/// key store holds when it is first needed and keeps it, and a key store
/// without the newest the log used is refused ([`Keys::sealing`]), so the
/// version of a value is the last one first used at or before its
/// position: a recorded output is digested under the oldest of its
/// inputs', whatever the key store holds now, so a rebuild finds it again
/// (058).
pub const USED: &str = "sys:sealed";

/// The input [`USED`] keeps `source`'s versions under.
pub fn used_by(source: &SourceId) -> Digest {
    crate::backed::digest(&Value::from(source.as_str()))
}

/// The store's own seam under which the fold keeps, for each source and
/// delivery a write sealed apart, the key apart its writes seal under and
/// the position of the first write under that key (the fold rewrites the
/// row only when the key changes), keyed by the digest of the two
/// ([`apart_of`]), so no delivery id is held in the clear: a later call of
/// the delivery seals under that key while it stands, and makes none
/// (126).
pub const APART: &str = "sys:apart";

/// The input [`APART`] keeps `source`'s `delivery` under.
pub fn apart_of(source: &SourceId, delivery: &lakelands_api::id::DeliveryId) -> Digest {
    crate::backed::digest(&serde_json::json!([source.as_str(), delivery.as_str()]))
}

/// What [`USED`] keeps under [`sealers_at`]: the sources that sealed a
/// value, sorted, each once ([`Keys::prove_all`]).
pub const SEALERS: &str = "sealers";

/// The input of [`SEALERS`]: never a source's, the digest of a string.
pub fn sealers_at() -> Digest {
    crate::backed::digest(&serde_json::json!({ SEALERS: true }))
}

/// The sources the list [`SEALERS`] names.
pub fn sealers(list: Option<&Value>) -> Vec<SourceId> {
    let all = list.and_then(Value::as_array).into_iter().flatten();
    all.filter_map(|s| Some(SourceId::from(s.as_str()?)))
        .collect()
}

/// [`SEALERS`] once `source` seals, `list` as it was; none if unchanged.
pub fn sealer(list: Option<&Value>, source: &SourceId) -> Option<Value> {
    let mut all = sealers(list);
    let Err(i) = all.binary_search(source) else {
        return None;
    };
    all.insert(i, source.clone());
    Some(all.iter().map(|s| Value::from(s.as_str())).collect())
}

/// The keys outside its source's versions that each ingest a delivery
/// sealed apart names in `sealed`, by position (065): a value's version
/// is the one its position says ([`USED`]), and its apart keys are the
/// ones its own event names, so a recorded output composes the same keys
/// at the write and at a rebuild. Each is read from the log once
/// ([`Keys::apart_named`]) and kept while a fold or a write's plan lasts; a
/// plan stages its own events' here, as they are not in the log yet.
#[derive(Default)]
pub struct Apart(Mutex<BTreeMap<Position, Named>>);

/// The source and keys apart of the ingest at a position, `None` where
/// the event there is no ingest.
type Named = Option<(SourceId, Vec<KeyId>)>;

impl Apart {
    /// Stage the keys apart `source`'s ingest at `at` names, before it is
    /// in the log.
    pub fn stage(&self, source: &SourceId, at: Position, apart: &[KeyId]) {
        lock(&self.0).insert(at, Some((source.clone(), apart.to_vec())));
    }

    /// Take back what [`Apart::stage`] staged at `at`, for a write refused.
    pub fn unstage(&self, at: Position) {
        lock(&self.0).remove(&at);
    }
}

impl Clone for Apart {
    fn clone(&self) -> Apart {
        Apart(Mutex::new(lock(&self.0).clone()))
    }
}

/// Whether a source whose newest version was first used at `first`
/// (none where the list does not say) seals a value written at `now`
/// under a new one: where the source has a key period and `now` is past
/// the start of a later period than `first`'s
/// (`lakelands_api::seam::KEY_PERIOD_SETTING`).
pub fn rotates(
    first: Option<lakelands_api::Timestamp>,
    now: lakelands_api::Timestamp,
    period: Option<&str>,
) -> bool {
    let start = |t: lakelands_api::Timestamp| period.and_then(|p| t.period_start(p));
    match (start(now), first) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(now), Some(first)) => start(first).is_some_and(|f| f < now),
    }
}

/// Whether `source`, whose versions the list [`USED`] keeps as `list`,
/// seals a value written at `now` under a new version: by its own key
/// period where the lake's `settings` hold one, else the lake's, from
/// its newest version's first use ([`rotates`]).
pub fn turns(
    settings: &BTreeMap<String, Value>,
    list: Option<&List>,
    source: &SourceId,
    now: lakelands_api::Timestamp,
) -> bool {
    use lakelands_api::settings::{lake_setting, value_of};
    let setting = lake_setting(lakelands_api::seam::KEY_PERIOD_SETTING).map(|(s, _)| s);
    let period = setting.map(|s| value_of(settings, s, Some(source.as_str())));
    let first = list.and_then(|l| l.newest);
    rotates(first, now, period.as_ref().and_then(Value::as_str))
}

/// The versions the list [`USED`] keeps, each with the position of its
/// first use. A projection kept before these positions is rebuilt at the
/// writer's open, so no list without them is read.
pub fn firsts(list: Option<&Value>) -> Vec<(KeyId, Position)> {
    let ids = list.and_then(Value::as_array).into_iter().flatten();
    let first = |v: &Value| {
        Some((
            KeyId::from(v.get(0)?.as_str()?),
            Position(v.get(1)?.as_u64()?),
        ))
    };
    ids.filter_map(first).collect()
}

/// What the fold keeps once `sealed` seals a value of `source` at `at`,
/// written at `known`, with the place it is kept under: the list [`USED`]
/// where its version is first used there, or first seals a delivery
/// sealed apart ([`first_use`]). Its apart keys stay in the log alone
/// ([`Apart`]). The fold and a write's plan both keep it so, and read the
/// same keys.
pub fn kept(
    read: (&crate::backed::Recorded, &dyn ProjectionView, &Keys),
    (source, sealed, at, known): (&SourceId, &Sealed, Position, lakelands_api::Timestamp),
) -> Result<Option<((String, Digest), Value)>> {
    let apart = !sealed.apart.is_empty();
    first_use(read, (source, &sealed.key, at, known), apart)
}

/// The list [`USED`] keeps for `source` once `key` seals a value at `at`,
/// written at `known`, `apart` where a delivery sealed apart seals it,
/// with the place it is kept under: none where the list, as `staged`
/// holds it or else `view` ([`Keys::listed`]), names `key` already, and
/// marks it where `apart`. A mark is a fourth member, `true`, of the
/// version's entry, so a recorded output reads a value's apart keys only
/// at a value whose version it marks ([`Keys::apart_named`]).
fn first_use(
    (staged, view, keys): (&crate::backed::Recorded, &dyn ProjectionView, &Keys),
    (source, key, at, known): (&SourceId, &KeyId, Position, lakelands_api::Timestamp),
    apart: bool,
) -> Result<Option<((String, Digest), Value)>> {
    let place = (USED.to_owned(), used_by(source));
    let list = match staged.get(&place).and_then(|l| l.last()) {
        Some((_, v)) => Some(Arc::new(List::of(v.clone()))),
        None => keys.listed(view, source)?,
    };
    // A source seals with its newest version, so it is looked for first.
    let named = |l: &Arc<List>| l.firsts.iter().rev().any(|(k, _)| k == key);
    let marked = |l: &Arc<List>| !apart || l.apart.contains(key);
    if list.as_ref().is_some_and(|l| named(l) && marked(l)) {
        return Ok(None);
    }
    let used = list.and_then(|l| l.value.as_array().cloned());
    let mut used = used.unwrap_or_default();
    let entry =
        (used.iter_mut().rev()).find(|l| l.get(0).and_then(Value::as_str) == Some(key.as_str()));
    match entry.and_then(Value::as_array_mut) {
        Some(entry) => {
            // A fifth member, the mark of a version left behind, stays.
            if entry.len() < 4 {
                entry.resize(4, Value::Null);
            }
            entry[3] = Value::Bool(true);
        }
        None if apart => used.push(serde_json::json!([key, at, known.0, true])),
        None => used.push(serde_json::json!([key, at, known.0])),
    }
    Ok(Some((place, Value::Array(used))))
}

/// The list [`USED`] `list` keeps for a source, with each of `keys` it
/// names marked left behind by a fifth member, `true` (129); none where
/// it marks every one already. The versions keep their places.
pub fn left_behind(list: Option<&Value>, keys: &[KeyId]) -> Option<Value> {
    let mut used = list.and_then(Value::as_array).cloned().unwrap_or_default();
    let mut marked = false;
    for entry in used.iter_mut().filter_map(Value::as_array_mut) {
        let named = entry.first().and_then(Value::as_str);
        if !named.is_some_and(|k| keys.iter().any(|l| l.as_str() == k))
            || entry.get(4) == Some(&Value::Bool(true))
        {
            continue;
        }
        entry.resize(entry.len().max(4), Value::Null);
        entry.truncate(4);
        entry.push(Value::Bool(true));
        marked = true;
    }
    marked.then_some(Value::Array(used))
}

/// The version that sealed a value written at `at`, by `firsts`.
pub fn sealed_at(firsts: &[(KeyId, Position)], at: Position) -> Option<&KeyId> {
    firsts.iter().rev().find(|(_, p)| *p <= at).map(|(k, _)| k)
}

/// The nonce of a value: the first 12 bytes of SHA-256 over its place.
fn nonce(parts: &[&[u8]]) -> [u8; 12] {
    let mut h = Sha256::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            h.update([0]);
        }
        h.update(p);
    }
    let digest = h.finalize();
    std::array::from_fn(|i| digest[i])
}

/// The nonce of what a source's key seals in `body`, by its place: a
/// record's box, from its source, type, key and version before; a
/// quarantined record's box, from its source, the word `quarantined`, its id's delivery and index and its
/// version before (085); or a recorded output, from its source, seam and
/// input. No other event holds a sealed value.
fn place(source: &SourceId, body: &EventBody) -> Option<[u8; 12]> {
    let source = source.as_str().as_bytes();
    match body {
        EventBody::RecordIngested {
            ty, key, version, ..
        } => {
            let before = version.0.saturating_sub(1).to_string();
            let parts = [source, ty.as_str().as_bytes(), key.as_str().as_bytes()];
            Some(nonce(&[&parts[..], &[before.as_bytes()]].concat()))
        }
        EventBody::RecordQuarantined { id, version, .. } => {
            let (index, before) = (id.index.to_string(), version.saturating_sub(1).to_string());
            let parts = [source, b"quarantined", id.delivery.as_str().as_bytes()];
            Some(nonce(
                &[&parts[..], &[index.as_bytes(), before.as_bytes()]].concat(),
            ))
        }
        EventBody::OutputRecorded { seam, input, .. } => {
            Some(nonce(&[source, seam.as_bytes(), input.0.as_bytes()]))
        }
        _ => None,
    }
}

/// Seal in place what `sealed` names of `body`, a source's plaintext: a
/// record's members, taken out of its patch, together in `sealed`'s box,
/// the canonical bytes of their object (083); or a recorded output.
pub fn seal(body: &mut EventBody, sealed: &mut Sealed, source: &SourceId, cipher: &Aes256GcmSiv) {
    let close = |v: &Value, n: [u8; 12]| {
        let plain = canonical::to_vec(v);
        let sealed = cipher
            .encrypt(&Nonce::from(n), plain.as_slice())
            .expect("AES-256-GCM-SIV seals any value");
        STANDARD.encode(sealed)
    };
    let Some(n) = place(source, body) else {
        return;
    };
    match body {
        EventBody::RecordIngested { patch, .. }
        | EventBody::RecordQuarantined { cells: patch, .. } => {
            let fields = sealed.fields.iter();
            let taken = fields.filter_map(|f| Some((f.to_string(), patch.remove(f)?)));
            sealed.boxed = Some(close(&Value::Object(taken.collect()), n));
        }
        EventBody::OutputRecorded {
            output: Some(v), ..
        } => *v = Value::String(close(v, n)),
        _ => {}
    }
}

/// Open in place what `event`'s `sealed` names under `cipher`'s key: a
/// record's box back into its patch, or a recorded output. A value that
/// does not open under it, or a box that does not hold exactly the members `sealed` names, none of them in the
/// patch, is answered as such, at the event's position.
pub fn open(event: &mut Event, cipher: &Aes256GcmSiv) -> Result<()> {
    let Some(sealed) = event.sealed.clone() else {
        return Ok(());
    };
    let Some(source) = sealed.source.clone().or(event.source.clone()) else {
        return Ok(());
    };
    let position = event.position;
    let unsealable = || Error::unavailable(Situation::Unsealable { position });
    let opened = |v: &Value, n: [u8; 12]| -> Option<Value> {
        let b = STANDARD.decode(v.as_str()?).ok()?;
        let plain = cipher.decrypt(&Nonce::from(n), b.as_slice()).ok()?;
        serde_json::from_slice(&plain).ok()
    };
    let Some(whole) = place(&source, &event.body) else {
        return Ok(());
    };
    match (&mut event.body, &sealed.boxed) {
        (
            EventBody::RecordIngested { patch, .. }
            | EventBody::RecordQuarantined { cells: patch, .. },
            Some(boxed),
        ) => {
            let members = opened(&Value::String(boxed.clone()), whole);
            let Some(Value::Object(members)) = members else {
                return Err(unsealable());
            };
            let named = |f: &FieldName| members.contains_key(f.as_str()) && !patch.contains_key(f);
            if members.len() != sealed.fields.len() || !sealed.fields.iter().all(named) {
                return Err(unsealable());
            }
            patch.extend(members.into_iter().map(|(f, v)| (f.as_str().into(), v)));
        }
        (
            EventBody::OutputRecorded {
                output: Some(v), ..
            },
            _,
        ) => *v = opened(v, whole).ok_or_else(unsealable)?,
        _ => {}
    }
    Ok(())
}

/// HKDF-SHA-256 with an empty salt over the keys' bytes in order: the
/// pseudorandom key between is wiped, the key out is wiped when dropped.
fn hkdf<'a>(ikm: impl IntoIterator<Item = &'a DataKey>, info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut extract = HkdfExtract::<Sha256>::new(None);
    ikm.into_iter().for_each(|k| extract.input_ikm(&k.0));
    let (mut prk, expand) = extract.finalize();
    prk.as_mut_slice().zeroize();
    let mut key = Zeroizing::new([0; 32]);
    expand.expand(info, &mut *key).expect("HKDF gives 32 bytes");
    key
}

/// The digest of a call whose input holds sealed values: HMAC-SHA-256
/// under a key derived from the source's (HKDF-SHA-256, info
/// `lakelands:output:v1`), so no digest of plaintext enters the log and
/// none links to a value once the key is gone.
pub fn digest(key: &DataKey, call: &Value) -> Digest {
    let derived = hkdf([key], b"lakelands:output:v1");
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(&*derived).expect("HMAC takes any key");
    m.update(&canonical::to_vec(call));
    Digest(canonical::hex(&m.finalize().into_bytes()))
}

#[cfg(test)]
mod tests;
