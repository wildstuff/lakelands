//! The host's act that a source's keys were left behind: a lake copied
//! without its key store's keys is opened, and the versions and keys apart
//! the log names that the key store does not give are said, in the log,
//! to be left behind, so the fold reads their values as no value and the
//! source seals on under a new version
//! (`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`).

use std::collections::{BTreeMap, BTreeSet};

use lakelands_api::engine::OpenMode;
use lakelands_api::error::{Case, Seam};
use lakelands_api::event::{Event, EventBody};
use lakelands_api::id::{KeyId, Position};
use lakelands_api::location::Location;
use lakelands_api::principal::PrincipalKind;
use lakelands_api::seam::Seams;
use lakelands_api::{Error, Principal, Result, SourceId, Timestamp};

use crate::lake::Lake;
use crate::log::Draft;
use crate::remove::Removal;

/// What the act lists of one source: the versions of its key, in the
/// order the log first used them, and its keys apart, in id order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftBehind {
    /// The source whose keys they are.
    pub source: SourceId,
    /// The versions of its key the log names and the key store does not
    /// give, in the order of their first use.
    pub keys: Vec<KeyId>,
    /// Its keys of deliveries sealed apart the log names and the key
    /// store does not give, in id order.
    pub apart: Vec<KeyId>,
}

impl LeftBehind {
    /// What is listed of `source`, in the order the act's event says it:
    /// its versions by their first use, at the positions beside them, and
    /// its keys apart in id order, each once. None where nothing is
    /// missing. The act and the import both list through it.
    pub(crate) fn ordered(
        source: SourceId,
        mut versions: Vec<(Position, KeyId)>,
        mut apart: Vec<KeyId>,
    ) -> Option<LeftBehind> {
        versions.sort();
        versions.dedup();
        apart.sort();
        apart.dedup();
        let keys: Vec<_> = versions.into_iter().map(|(_, k)| k).collect();
        (!keys.is_empty() || !apart.is_empty()).then_some(LeftBehind {
            source,
            keys,
            apart,
        })
    }
}

/// Who says a listing's keys were left behind, judged by the one rule
/// the act and the import share: a human or a service, never an agent,
/// which may not decide a source's keys are gone, and never the store
/// itself, which cannot know why they are.
pub(crate) struct Saying(String);

impl Saying {
    /// `by`, or its refusal as invalid.
    pub(crate) fn judged(by: &Principal) -> Result<Saying> {
        if !matches!(by.kind, PrincipalKind::Human | PrincipalKind::Service) {
            return Err(Error::invalid(Case::LeftBehindBy { by: by.writer() }));
        }
        Ok(Saying(by.writer()))
    }

    /// One `keys_left_behind` a listed source, in the listing's order,
    /// each known at `now`.
    pub(crate) fn drafts(&self, now: Timestamp, listed: &[LeftBehind]) -> Vec<Draft> {
        let draft = |l: &LeftBehind| {
            let body = EventBody::KeysLeftBehind {
                source: l.source.clone(),
                keys: l.keys.clone(),
                apart: l.apart.clone(),
                by: self.0.clone(),
            };
            Draft::system(now, body)
        };
        listed.iter().map(draft).collect()
    }
}

impl Lake {
    /// Say of `source`, or of every source that sealed where none is
    /// named, that the keys the log names and the key store does not
    /// give were left behind, by `by`, a human or a service: one
    /// `keys_left_behind` an affected source, appended in one block under
    /// the writer's lease, after which the projection and a build ahead
    /// beside it are cleared so the next open folds the act in. A
    /// `preflight` answers what it would list and appends nothing. Refused
    /// where nothing would be listed, where the source named sealed
    /// nothing, where another source's keys are missing too, as rebuilding
    /// while a builder holds the build ahead, and as unbound without a key
    /// store.
    pub(crate) fn keys_left_behind(
        location: &Location,
        seams: Seams,
        source: Option<SourceId>,
        by: &Principal,
        preflight: bool,
    ) -> Result<Vec<LeftBehind>> {
        let saying = Saying::judged(by)?;
        if seams.keys.is_none() {
            return Err(Error::unbound(Seam::KeyStore));
        }
        // Listed from a handle that reads the log, never the projection: a
        // projection that must be rebuilt is folded by no open while every
        // missing key fails its fold, and the act is what lets the next
        // open fold it. A preflight reads without the lease and appends
        // nothing; as any reader's open, it is refused where an older build
        // laid the projection out (004). The act lists under its writer's
        // lease, past which no writer appends, and appends nothing where
        // it is refused.
        if preflight {
            let mut reader = Lake::over_log(location, seams, OpenMode::Read)?;
            let listed = reader.turn().alone(source.as_ref())?;
            if listed.is_empty() {
                return Err(Error::invalid(Case::NothingLeftBehind { source }));
            }
            return Ok(listed);
        }
        let mut lake = Lake::over_log(location, seams, OpenMode::Write)?;
        let turn = lake.turn();
        let made = (|| {
            // A build ahead beside the projection was folded while the
            // keys were there and holds the plaintext as well: held from
            // before the append to its emptying, it is retired under the
            // act's lease, and no builder folds into it meanwhile. One a
            // builder holds refuses the act as rebuilding, and nothing is
            // appended: the builder would go on from where it stopped,
            // past an act its fold never read, and swap it in.
            let ahead = match crate::lake::opener(location, &turn.seams)?.open_scratch(location) {
                Ok(scratch) => Some(scratch),
                Err(Error::Unbound { .. }) => None,
                Err(e) => return Err(e),
            };
            let listed = turn.alone(source.as_ref())?;
            if listed.is_empty() {
                return Err(Error::invalid(Case::NothingLeftBehind { source }));
            }
            let mut w = turn.writer();
            turn.at_log_end(&mut w)?;
            let now = turn.clock(&mut w);
            // The handle folded nothing and appended nothing as it took
            // the lease: the act's block begins as an open for writing's
            // does, so its events carry that lease's fence. The types the
            // vocabulary adds are not declared: the ontology is not
            // folded here, and the next open for writing declares them.
            let lease = w.lease.clone().ok_or_else(crate::lake::read_only)?;
            let mut drafts = crate::lake::lease_drafts(&w, &lease, now);
            drafts.extend(saying.drafts(now, &listed));
            let (lease, _, stored) = turn.stamp(&w, drafts)?;
            turn.durable(&mut w, &lease, &stored)?;
            drop(w);
            // The projection kept the plaintext folded while the keys were
            // there, or is one that must be rebuilt: cleared, the next open
            // folds the act in from the log.
            turn.engine.projection().clear()?;
            // Emptied, the build ahead holds no mark, and the next one
            // folds the whole log, the act with it.
            ahead.map_or(Ok(()), |a| a.projection().clear())?;
            Ok(listed)
        })();
        // The lease is given up however the act ended.
        let closed = turn.close();
        let listed = made?;
        closed?;
        Ok(listed)
    }

    /// What the act on `source` lists, refused where another source's keys
    /// are missing too. The act clears the projection, and the next open
    /// rebuilds it, which reads every source's values: one left behind
    /// alone would leave a lake no open folds.
    fn alone(&self, source: Option<&SourceId>) -> Result<Vec<LeftBehind>> {
        let log = self.sealers()?;
        let listed = self.listing(&log, source)?;
        let Some(source) = source.filter(|_| !listed.is_empty()) else {
            return Ok(listed);
        };
        let every = self.listing(&log, None)?;
        match every.into_iter().find(|l| &l.source != source) {
            Some(l) => Err(Error::invalid(Case::LeftBehindToo {
                source: source.clone(),
                also: l.source,
            })),
            None => Ok(listed),
        }
    }

    /// What the act would list of `source`, or of every source that
    /// sealed and was not forgotten, those it would list nothing of left
    /// out.
    fn listing(&self, log: &Sealers, source: Option<&SourceId>) -> Result<Vec<LeftBehind>> {
        // A named source that sealed nothing is refused by its listing.
        let sources: Vec<&SourceId> = match source {
            Some(s) if !log.sources.contains_key(s) => {
                let source = s.clone();
                return Err(Error::invalid(Case::SealedNothing { source }));
            }
            Some(s) => vec![s],
            None => {
                let kept = log.sources.keys();
                kept.filter(|s| !log.forgotten.contains(*s)).collect()
            }
        };
        let mut out = Vec::new();
        for source in sources {
            let sealer = &log.sources[source];
            let missing = |id: &KeyId| -> Result<bool> {
                let accounted = sealer.accounted.contains(id) || log.erased.contains(id);
                Ok(!accounted && !self.keys.holds(source, id)?)
            };
            let mut versions = Vec::new();
            for (at, id) in sealer.versions.iter().enumerate() {
                if missing(id)? {
                    versions.push((Position(at as u64), id.clone()));
                }
            }
            let mut apart = Vec::new();
            for id in &sealer.apart {
                if missing(id)? {
                    apart.push(id.clone());
                }
            }
            out.extend(LeftBehind::ordered(source.clone(), versions, apart));
        }
        Ok(out)
    }

    /// The keys every source sealed with, as the log names them, read in
    /// one pass from its start: the projection may be one that must be
    /// rebuilt, or one an act cleared.
    fn sealers(&self) -> Result<Sealers> {
        let mut log = Sealers::default();
        for page in self.pages(Position::GENESIS) {
            for e in page? {
                log.read(&e);
            }
        }
        Ok(log)
    }
}

/// What the log names of the keys the sources sealed with, and of the
/// acts that destroyed them or said them left.
#[derive(Default)]
struct Sealers {
    /// Each source that sealed, by id.
    sources: BTreeMap<SourceId, Sealer>,
    /// The sources an act forgot.
    forgotten: BTreeSet<SourceId>,
    /// The keys apart an erase of a record no one source owns destroyed:
    /// a key apart is one delivery's, whichever source it sealed.
    erased: BTreeSet<KeyId>,
}

/// What the log names of one source's keys.
#[derive(Default)]
struct Sealer {
    /// The versions of its key, in the order of their first use.
    versions: Vec<KeyId>,
    /// Its keys of deliveries sealed apart.
    apart: BTreeSet<KeyId>,
    /// Those an act destroyed, or said left.
    accounted: BTreeSet<KeyId>,
}

impl Sealers {
    /// `e` read into what the log names. The sealed versions and the
    /// sources that sealed follow the fold's rule for the lists
    /// [`crate::sealing::USED`] and [`crate::sealing::SEALERS`]
    /// (`Lake::fold` in `lake/fold.rs`), read here from the log: a change
    /// there is made here too.
    fn read(&mut self, e: &Event) {
        if let Some(act) = Removal::of(e) {
            match act.source.and_then(|s| self.sources.get_mut(&s)) {
                Some(sealer) => sealer
                    .accounted
                    .extend(act.keys.into_iter().chain(act.apart)),
                None => self.erased.extend(act.apart),
            }
            return;
        }
        match &e.body {
            EventBody::KeysLeftBehind {
                source,
                keys,
                apart,
                ..
            } => {
                if let Some(sealer) = self.sources.get_mut(source) {
                    sealer.accounted.extend(keys.iter().chain(apart).cloned());
                }
            }
            EventBody::SourceForgotten { source, .. } => {
                if let Some(sealer) = self.sources.get_mut(source) {
                    let all = sealer.versions.iter().chain(&sealer.apart).cloned();
                    sealer.accounted.extend(all.collect::<Vec<_>>());
                }
                self.forgotten.insert(source.clone());
            }
            EventBody::RecordIngested { .. } | EventBody::RecordQuarantined { .. } => {
                let (Some(sealed), Some(source)) = (&e.sealed, &e.source) else {
                    return;
                };
                let sealer = self.sources.entry(source.clone()).or_default();
                if !sealer.versions.contains(&sealed.key) {
                    sealer.versions.push(sealed.key.clone());
                }
                // A quarantined record's keys apart are its delivery's,
                // which the ingest that lands it names.
                if matches!(e.body, EventBody::RecordIngested { .. }) {
                    sealer.apart.extend(sealed.apart.iter().cloned());
                }
            }
            _ => {}
        }
    }
}
