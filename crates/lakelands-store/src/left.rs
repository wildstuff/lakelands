//! The host's act that a source's keys were left behind: a lake copied
//! without its key store's keys is opened, and the versions and keys apart
//! the log names that the key store does not give are said, in the log,
//! to be left behind, so the fold reads their values as no value and the
//! source seals on under a new version
//! (`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`).

use lakelands_api::engine::{OpenMode, ProjectionView};
use lakelands_api::error::{Case, Seam};
use lakelands_api::event::EventBody;
use lakelands_api::id::KeyId;
use lakelands_api::location::Location;
use lakelands_api::principal::PrincipalKind;
use lakelands_api::seam::Seams;
use lakelands_api::{Error, Position, Principal, Result, SourceId, Timestamp};

use crate::lake::Lake;
use crate::log::Draft;
use crate::sealing::{self, Keys};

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
    /// the writer's lease, after which the projection is cleared so the
    /// next open folds the act in. A `preflight` answers what it would
    /// list and appends nothing. Refused where nothing would be listed,
    /// where the source named sealed nothing, where another source's keys
    /// are missing too, and as unbound without a key store.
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
        // Listed first from a reader's handle, which takes no lease: a
        // preflight, and an act refused, append nothing.
        let mut reader = Lake::open(location, seams.clone(), OpenMode::Read)?;
        let listed = reader.turn().alone(source.as_ref())?;
        drop(reader);
        if listed.is_empty() {
            return Err(Error::invalid(Case::NothingLeftBehind { source }));
        }
        if preflight {
            return Ok(listed);
        }
        let mut lake = Lake::open(location, seams, OpenMode::Write)?;
        let turn = lake.turn();
        let made = (|| {
            // Listed again under the lease, past which no writer appends.
            let listed = turn.alone(source.as_ref())?;
            if listed.is_empty() {
                return Err(Error::invalid(Case::NothingLeftBehind { source }));
            }
            let mut w = turn.for_write()?;
            let now = turn.clock(&mut w);
            turn.append(&mut w, saying.drafts(now, &listed))?;
            // The projection kept the plaintext folded while the keys were
            // there: cleared, the next open folds the act in from the log.
            turn.engine.projection().clear()?;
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
    /// alone would leave a lake no open folds, whose emptied view lists
    /// nothing more to say left.
    fn alone(&self, source: Option<&SourceId>) -> Result<Vec<LeftBehind>> {
        let listed = self.listing(source)?;
        let Some(source) = source.filter(|_| !listed.is_empty()) else {
            return Ok(listed);
        };
        let every = self.listing(None)?;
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
    fn listing(&self, source: Option<&SourceId>) -> Result<Vec<LeftBehind>> {
        let view = self.engine.view(None)?;
        // A named source that sealed nothing is refused by its listing.
        let sources = match source {
            Some(s) => vec![s.clone()],
            None => {
                let sealers = view.output(sealing::USED, &sealing::sealers_at())?;
                let sealers = sealing::sealers(sealers.map(|(_, v)| v).as_ref());
                let forgotten = view.output(sealing::FORGOTTEN, &sealing::forgotten_at())?;
                let forgotten = sealing::forgotten(forgotten.map(|(_, v)| v).as_ref());
                sealers
                    .into_iter()
                    .filter(|s| !forgotten.contains_key(s))
                    .collect()
            }
        };
        let mut out = Vec::new();
        for source in sources {
            out.extend(self.left_of(&*view, &source)?);
        }
        Ok(out)
    }

    /// The versions and keys apart of `source` the log names that the key
    /// store does not give, none an earlier act destroyed or said left;
    /// None where there are none.
    fn left_of(&self, view: &dyn ProjectionView, source: &SourceId) -> Result<Option<LeftBehind>> {
        let keys = &self.keys;
        let Some(list) = keys.listed(view, source)? else {
            let source = source.clone();
            return Err(Error::invalid(Case::SealedNothing { source }));
        };
        let mut versions = Vec::new();
        for (id, at) in &list.firsts {
            if missing(keys, source, id)? {
                versions.push((*at, id.clone()));
            }
        }
        // Keys apart are named only by the ingests that sealed under them,
        // each under a version the list marks, and said left only by an
        // act: the log is read from the first use of the first of those.
        let from = list.firsts.iter().filter(|(id, _)| list.apart.contains(id));
        let mut apart = Vec::new();
        if let Some(from) = from.map(|(_, at)| *at).min() {
            for page in self.pages(from) {
                for e in page? {
                    // A key apart is no version the list marks left behind:
                    // an act the scan meets says it was, as the fold did.
                    if let EventBody::KeysLeftBehind {
                        source: of,
                        keys: said,
                        apart,
                        ..
                    } = &e.body
                        && of == source
                    {
                        keys.leave(source, said);
                        keys.leave(source, apart);
                        continue;
                    }
                    let Some(sealed) = e.sealed.filter(|_| e.source.as_ref() == Some(source))
                    else {
                        continue;
                    };
                    if matches!(e.body, EventBody::RecordIngested { .. }) {
                        apart.extend(sealed.apart);
                    }
                }
            }
        }
        let mut gone = Vec::new();
        for id in apart {
            if missing(keys, source, &id)? {
                gone.push(id);
            }
        }
        Ok(LeftBehind::ordered(source.clone(), versions, gone))
    }
}

/// Whether `source`'s key `id` is one the act lists: not given by the key
/// store, not destroyed by an act in the log, not said left already.
fn missing(keys: &Keys, source: &SourceId, id: &KeyId) -> Result<bool> {
    let accounted = keys.doomed(source, id) || keys.left(source, id);
    Ok(!accounted && !keys.holds(source, id)?)
}
