//! The store behind the contract's traits: [`Catalog`] for callers,
//! [`LakeStore`] for the host, [`ChangeFeed`] for consumers, and [`open`].
//!
//! Every call names a principal of this lake; a principal of another lake
//! holds no grant here. Engine work goes through [`crate::exec::run`], or
//! [`crate::exec::write`] where it takes the writer, and nowhere else.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use lakelands_api::catalog::{CommitStream, SourceStream};
use lakelands_api::describe::{LakeDescription, TypeDescription};
use lakelands_api::engine::OpenMode;
use lakelands_api::event::Digest;
use lakelands_api::location::Location;
use lakelands_api::ontology::{FieldDecl, ValueTypeDecl};
use lakelands_api::principal::WriteContext;
use lakelands_api::quarantine::{
    HostRefused, QuarantineClose, QuarantineFilter, QuarantineId, Quarantined, Quarantining,
};
use lakelands_api::query::{Hits, Pattern, QueryResult, Search, SearchMode};
use lakelands_api::seam::{
    ChangeFeed, FEED_EXAMINED, FeedBatch, FeedFilter, SETTING_TYPE, Seams, Spread, VerbInvocation,
    ZONE_SETTING,
};
use lakelands_api::write::{
    AgeReport, Change, CompactReport, Declaration, EraseReport, ForgetReport, ForgetSetReport,
    IngestOpts, Migration, MigrationReport, Outcome, Plan, Proposal, ProposalFilter, ProposedWrite,
    PurgeReport, Recompute, RemoveReport, Selection, ValueTypeMigration, ValueTypeReport,
    WriteOpts,
};
use lakelands_api::{
    Catalog, Error, Find, Found, Get, LakeId, LakeStore, Patch, Position, Principal, ProposalId,
    ReadAt, Record, RecordKey, RelationName, Reply, Result, SourceId, Timestamp, TypeName,
    VerbName, Verification, Version,
};

use lakelands_api::error::{Case, Exchange, Remote, Seam, Situation};
use lakelands_core::{engines, feed};

use crate::backed::Awaited;
use crate::batch::Asked;
use crate::exec::{self, Turn};
use crate::ingest;
use crate::lake::{Lake, owing};
use crate::reads::{Judged, Pulled, Reader, Unmade, embedding_unbound};
use crate::writes::{self, Call, External, MadeDue, When};

/// When a read reads: its axes, and the clock a cursor carries from its
/// first page where it continues one.
type Clocked = (ReadAt, Option<Timestamp>);

/// Open a lake at a location. The host passes the engines it compiled in
/// (and any seams it binds) in `seams`; the store depends on no engine.
pub async fn open(location: Location, seams: Seams, mode: OpenMode) -> Result<Arc<dyn LakeStore>> {
    let lake = opened(location, seams, mode).await?;
    Ok(Arc::new(Store::new(lake)))
}

/// The lake [`open`] opens.
pub(crate) async fn opened(location: Location, seams: Seams, mode: OpenMode) -> Result<Arc<Lake>> {
    opened_owing(location, seams, mode, crate::road::OWED).await
}

/// [`opened`], whose writer finishes the jobs of `owed` the log and the
/// lists leave owed: the store's [`crate::road::OWED`], or a test's kinds.
pub(crate) async fn opened_owing(
    location: Location,
    seams: Seams,
    mode: OpenMode,
    owed: &'static [crate::road::Owes],
) -> Result<Arc<Lake>> {
    // A zone the database does not name is refused before anything is
    // opened, so a `Create` makes no lake it then refuses.
    let zone = location.zone.clone();
    if let Some(z) = &zone {
        let z = serde_json::Value::from(z.as_str());
        lakelands_api::seam::check_setting(ZONE_SETTING, Some(&z), &|_| None, &|_| None)?;
    }
    let lake = exec::run(move || Lake::open(&location, seams, mode)).await?;
    let lake = Arc::new(lake);
    let owing = lake.clone();
    exec::write(&lake, move |t| {
        crate::backed::make_waiting(&owing, t);
        Ok(())
    })
    .await?;
    // A rebuild's open writes nothing of its own: it refolds the log.
    if matches!(mode, OpenMode::Create | OpenMode::Write) {
        start_zone(&lake, zone).await?;
    }
    // What the road owes runs beside the writer, never before the open
    // answers (099).
    crate::road::resume(&lake, owed);
    Ok(lake)
}

/// Record `zone`, the zone the location starts a lake in, as the lake's
/// `zone` setting, at a writer's open of a lake that never recorded one:
/// a zone set since, or one retired, stands, and only the log says the
/// zone from then on (101). It is written as any setting is, by the
/// store for itself, and judged as one. Only an open in `Create` or
/// `Write` records it; a standby that takes the lease over finds the zone
/// its lake's first writer recorded.
async fn start_zone(lake: &Arc<Lake>, zone: Option<String>) -> Result<()> {
    let Some(zone) = zone.filter(|_| lake.is_writer()) else {
        return Ok(());
    };
    let (ty, key) = (TypeName::from(SETTING_TYPE), RecordKey::from(ZONE_SETTING));
    let (held, at) = (lake.clone(), (ty.clone(), key.clone()));
    let recorded = exec::run(move || Ok(held.engine.view(None)?.get(&at.0, &at.1)?.is_some()));
    if recorded.await? {
        return Ok(());
    }
    let patch = [
        ("key".into(), ZONE_SETTING.into()),
        ("value".into(), zone.into()),
    ]
    .into();
    let doors = Doors::new(lake, WriteContext::default());
    let host = lake.system("lakelands");
    doors
        .upsert(&host, &ty, &key, patch, Default::default())
        .await?;
    Ok(())
}

/// What a standby's tries come to ([`standby`]): `Ok` once it holds the
/// lease, or once its lake's last handle went; the error of the try that
/// failed, after which it tries no more.
pub type Standing = std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>>;

/// Open a lake as a standby beside its writer
/// (`docs/decisions/076-a-lake-keeps-one-writer-and-a-dataset-that-outgrows-it-becomes-several-lakes.md`):
/// it serves reads as a handle opened read-only does and answers a write
/// as one does, and every `every` asks whether the lease is free and
/// takes it if so, as a writer's open takes it. From then on it is the
/// lake's writer. A try that fails ends the tries, and the [`Standing`]
/// answers its error, as a writer's open that fails answers it: the log
/// is as it was, but for a `not_folded`, whose append is in it, and an
/// `append_failed`, whose `left` says what the append left; and the
/// lease is given up again. While the lease is held elsewhere a try
/// changes nothing.
pub async fn standby(
    location: Location,
    seams: Seams,
    every: std::time::Duration,
) -> Result<(Arc<dyn LakeStore>, Standing)> {
    let (lake, standing) = standing_by(location, seams, every, crate::road::OWED).await?;
    Ok((Arc::new(Store::new(lake)), standing))
}

/// [`standby`]'s lake, which, once it takes the lease, finishes the jobs
/// of `owed` the log and the lists leave owed, as [`opened_owing`] does.
pub(crate) async fn standing_by(
    location: Location,
    seams: Seams,
    every: std::time::Duration,
    owed: &'static [crate::road::Owes],
) -> Result<(Arc<Lake>, Standing)> {
    let lake = Arc::new(exec::run(move || Lake::standby(&location, seams)).await?);
    let weak = Arc::downgrade(&lake);
    let tries = tokio::spawn(async move {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let Some(lake) = weak.upgrade() else {
                return Ok(());
            };
            let owing = lake.clone();
            let taken = exec::write(&lake, move |t| {
                let taken = t.take_over()?;
                if taken {
                    crate::backed::make_waiting(&owing, t);
                }
                Ok(taken)
            });
            if taken.await? {
                crate::road::resume(&lake, owed);
                return Ok(());
            }
        }
    });
    let standing: Standing = Box::pin(async move { tries.await.map_err(|e| exec::stopped(&e))? });
    Ok((lake, standing))
}

/// Build the projection this release lays out beside the lake at
/// `location`, ahead of the writer's open that swaps it in
/// ([`Lake::build_ahead`]).
pub async fn build_ahead(location: Location, seams: Seams) -> Result<crate::lake::Built> {
    exec::run(move || Lake::build_ahead(&location, seams)).await
}

/// How many bytes the projection of the lake at `location` takes, about
/// what a build ahead beside it takes, measured without opening it
/// ([`EngineOpener::room`](lakelands_api::engine::EngineOpener::room)).
/// Refused as unbound by an engine that cannot measure it; the memory
/// engine answers zero.
pub async fn room_ahead(location: Location, seams: Seams) -> Result<u64> {
    exec::run(move || crate::lake::opener(&location, &seams)?.room(&location)).await
}

/// The declarations in force at the log's tip, read beside any writer: the
/// projection's own at its position, and the declaring events of the log
/// after it put in force as the fold puts them. A host that opens a writer
/// after an unclean stop reads them before the open for the cost of the
/// tail, not of the log, as a build ahead would. It writes nothing, takes
/// no lease, and refuses a projection of another layout
/// ([`Lake::declared_at_tip`]).
pub async fn declared_at_tip(location: Location, seams: Seams) -> Result<crate::lake::Tipped> {
    exec::run(move || Lake::declared_at_tip(&location, seams)).await
}

/// Remove the scratch built ahead beside the lake at `location`
/// ([`Lake::discard_ahead`]).
pub async fn discard_ahead(location: Location, seams: Seams) -> Result<bool> {
    exec::run(move || Lake::discard_ahead(&location, seams)).await
}

/// Whether `who` may read `ty` of a lake declared `model` that is not
/// live yet: what [`Catalog::may_read`] answers once `model`, as a host
/// hands it to `declare`, stands in force with no rename, by the one rule
/// the live gate judges by (lakelands#1917). Admitted, a type kept from
/// `who` refused by name, and one declared `secret`, or resting on one,
/// not there. Nothing is read, so no position is answered, and no lake is
/// named: `who` is judged by its grants alone. The model is judged, not
/// checked: one `declare` would refuse is answered all the same, so a host
/// asks of the model it declares.
pub fn may_read_declared(who: &Principal, ty: &TypeName, model: &[Declaration]) -> Result<()> {
    let declared: Vec<_> = (model.iter().cloned())
        .map(|declaration| lakelands_api::engine::Declared {
            declaration,
            version: 1,
            schema_hash: None,
            since: Position::GENESIS,
        })
        .collect();
    let force = crate::ontology::Ontology::from_declared(&declared);
    crate::lake::refuse_borrowed(who, &force)?;
    let sight = lakelands_core::sight::Sight::reading(who.clone(), &[], None, &force);
    crate::reads::readable(&sight, sight.ty(ty)?)
}

/// Say the keys the log names of `source`, or of every source that
/// sealed, that the key store does not give were left behind, by `by`
/// ([`Lake::keys_left_behind`]): the host's act, which no door reaches.
pub async fn keys_left_behind(
    location: Location,
    seams: Seams,
    source: Option<SourceId>,
    by: Principal,
    preflight: bool,
) -> Result<Vec<crate::LeftBehind>> {
    exec::run(move || Lake::keys_left_behind(&location, seams, source, &by, preflight)).await
}

/// Import the export in `dir` as a new lake at `location`, on any engine
/// (`crate::import`): the lake holds the exported log, event for event,
/// with its projection folded, and is closed again; the host opens it as
/// any other lake.
pub async fn import(
    location: Location,
    seams: Seams,
    dir: std::path::PathBuf,
) -> Result<crate::import::Imported> {
    import_through(location, seams, dir, None).await
}

/// [`import`], the log through `through` only where it is given: the lake's
/// head is that position (077 § A restore may stop at a position).
pub async fn import_through(
    location: Location,
    seams: Seams,
    dir: std::path::PathBuf,
    through: Option<lakelands_api::Position>,
) -> Result<crate::import::Imported> {
    let options = crate::ImportOptions {
        through,
        ..Default::default()
    };
    import_with(location, seams, dir, options).await
}

/// [`import`] as `options` asks: through a position, and with the keys the
/// key store does not give said left behind by the principal it names
/// (`crate::import`, 129).
pub async fn import_with(
    location: Location,
    seams: Seams,
    dir: std::path::PathBuf,
    options: crate::ImportOptions,
) -> Result<crate::import::Imported> {
    exec::run(move || crate::import::import(&location, seams, &dir, &options)).await
}

/// `who` as a write's call sees the lake: followed through its renames,
/// and, for one whose grants hide something once they are followed, with
/// what it was shown. A reference to a type it is not shown is a field it
/// may not know of, by the head's types; the writer judges it again under
/// its lock (024, extended). The head is read only for one whose grants
/// hide something once they are followed: following may hide what the
/// grants as given do not.
pub(crate) fn seen(
    lake: &Lake,
    who: Principal,
) -> Result<(Principal, Option<usize>, Option<writes::Shown>)> {
    let none = Vec::<lakelands_api::engine::Declared>::new();
    let (mut sight, mut followed) = lake.sight(who.clone(), (None, false), None, &none)?;
    let head = || lake.engine.view(None).and_then(|v| lake.shape(v.as_ref()));
    let head = sight.hides_some().then(head).transpose()?;
    if let Some(head) = &head {
        let renames = Some(&head.renames[..]);
        (sight, followed) = lake.sight(who.clone(), (None, false), renames, head.as_ref())?;
    }
    let shown = head.as_ref().map(|head| writes::Shown {
        asked: who,
        versions: head.ontology.versions(),
        hidden: sight.hidden().to_vec(),
    });
    Ok((sight.who().clone(), followed, shown))
}

/// `cause` met after a write's append at `at`: making its answer failed.
pub(crate) fn answered_not(at: Position, cause: Error) -> Error {
    let cause = Box::new(cause);
    Error::unavailable(Situation::AnsweredNot { at, cause })
}

fn same_lake(lake: &Lake, who: &Principal) -> Result<()> {
    writes::granted(who.lake == lake.id)?;
    // The writer is a part of an authored event's id, whose parts NUL
    // separates.
    if who.id.contains('\0') {
        return Err(Error::invalid(Case::WriterNul));
    }
    Ok(())
}

/// The store facade of one lake.
pub struct Store {
    pub(crate) lake: Arc<Lake>,
    /// Whether this facade is the caller's handle, whose drop lets the lake
    /// go. [`Store::new`] makes one; a test's literal over a lake it holds
    /// itself is not, and drops without giving the lease up.
    pub(crate) owns: bool,
}

impl Store {
    /// The caller's handle to `lake`.
    pub(crate) fn new(lake: Arc<Lake>) -> Store {
        lake.take_ownership();
        Store { lake, owns: true }
    }
}

/// The caller's facade is the lake's handle: dropping it lets the lake go
/// and its lease with it, as dropping the last handle would, though a job
/// beside the writer still holds the lake while it runs. The job stops at
/// its next step, and what it left stays owed in the log.
impl Drop for Store {
    fn drop(&mut self) {
        if self.owns {
            self.lake.release();
        }
    }
}

/// The doors of one lake, bound to a host's write context. A handle the
/// caller holds onto a lake a store facade owns: the lease lives while one
/// of them is held.
pub struct Doors {
    lake: Arc<Lake>,
    context: WriteContext,
    /// Whether these count as a handle. A task's do not ([`Doors::beside`]),
    /// save while [`Doors::detached`] owes an executor's answer, and drop
    /// without giving the lease up.
    owns: bool,
}

impl Drop for Doors {
    fn drop(&mut self) {
        if self.owns {
            self.lake.release();
        }
    }
}

/// One read of `lake` by `who` at `at`, under the clock a cursor carries
/// where it continues one, answered by `f`. One that ranks is given the
/// head (025): as it stands, or at exactly the position `ranks` names.
/// One that tells records is refused while [`engines::UNTOLD`] is true (071).
fn reading<T>(
    lake: &Lake,
    who: Principal,
    (at, clock): Clocked,
    ranks: Option<Option<Position>>,
    tells: bool,
    f: impl FnOnce(&Reader<'_>) -> Result<T>,
) -> Result<Reply<T>> {
    // The list comes from the view the read reads, so that a rename is in
    // its shape and in its grants, or in neither. A search at the head is
    // read at the position its rankings were read at.
    let head = ranks.flatten();
    let began = lake.timer();
    let asked = at.as_of.or(head);
    let view = lake.engine.view(asked)?;
    // INTERIM: lakelands#2441
    if tells
        && let Some((_, stands)) = view.output(engines::UNTOLD, &Digest::zero())?
        && stands == true
    {
        let lake = lake.id.to_string();
        return Err(Error::unavailable(Situation::Rebuilding { lake }));
    }
    let shape = lake.shape(view.as_ref())?;
    let then = view.position().unwrap_or(Position::GENESIS);
    // A search as of a position judges its rankings at the head, and a
    // holder's its candidates too, its grants followed through the head's
    // shape.
    let to_head = at.as_of.is_some() && ranks.is_some();
    let at_head = to_head.then(|| crate::reads::Head::new(lake, &who, then, head));
    let at_head = at_head.transpose()?;
    let renames = at.as_of.is_none().then_some(&shape.renames[..]);
    // A reference to a type it is not shown is a field it may not know of,
    // by the types the read reads (024, extended).
    let (sight, _) = lake.sight(who, (at.as_of, true), renames, shape.as_ref())?;
    // A record held now is not there at any position to a reader without
    // the grant, and one released since is (006, extended).
    // And a type the head keeps the current state of alone is not read
    // where it changed since (137).
    let view = match at.as_of {
        Some(_) => crate::reads::past(lake, view, at_head.as_ref(), !sight.sees_restricted())?,
        None => view,
    };
    let mut r = Reader::open(lake, &sight, (at, clock), asked, view, shape.clone())?;
    r.head = at_head;
    let data = f(&r)?;
    lake.since(Spread::Read, began);
    Ok(Reply {
        position: r.position,
        data,
    })
}

impl Doors {
    /// The doors of `lake` under `context`.
    pub(crate) fn new(lake: &Arc<Lake>, context: WriteContext) -> Doors {
        lake.hold();
        Doors {
            lake: lake.clone(),
            context,
            owns: true,
        }
    }

    /// These doors for a task that a caller awaits and may leave: they hold
    /// the lake, not its lease, as a job beside the writer does. The lease
    /// lives by the handle of the caller who waits; once the last is gone
    /// the task's next turn at the writer is refused, and the embeddings,
    /// backings and builds it left stay owed for the next open. An
    /// executor's answer is owed to no open, so [`Self::detached`] keeps the
    /// lease for it.
    fn beside(&self) -> Doors {
        Doors {
            lake: self.lake.clone(),
            context: self.context.clone(),
            owns: false,
        }
    }

    /// One record write decided and appended alone ([`crate::batch`]), in a
    /// task of its own, as [`Self::detached`] runs.
    pub async fn alone(
        &self,
        who: &Principal,
        write: writes::Write,
        opts: WriteOpts,
    ) -> Result<Outcome> {
        let asked = crate::build::asked(&write);
        let awaited = Awaited::of(opts.defer_computed_fields, opts.defer_embeddings);
        let by = (MadeDue::Call { keyed: false }, awaited);
        let (doors, who) = (self.beside(), who.clone());
        let task = tokio::spawn(async move {
            let (outcome, own) = doors
                .write(&who, move |c| owing(|| c.record(&write, opts)))
                .await?;
            let answered = doors.handed(&who, ((outcome, None), own), by).await?;
            // The setting asked for an index: build it beside the writer and
            // answer when it is whole, as an act's door answers.
            if let Some((ty, kind)) = asked {
                crate::build::finish(&doors.lake, &ty, kind).await?;
            }
            Ok(answered)
        });
        task.await.unwrap_or_else(|e| Err(exec::stopped(&e)))
    }

    /// What the bound reranker scores a window at, by key. A read: nothing
    /// is recorded, and a window with no candidate asks nothing. A failure,
    /// or other scores than candidates, is `Unavailable`; the stage is
    /// never skipped for the first stage's order (067). With the order the
    /// scores give, the read that answers it: at the window's position and
    /// on its clock, where the scored keys are the window's records.
    async fn rerank(
        &self,
        at: Clocked,
        window: Reply<crate::reads::Window>,
    ) -> Result<(crate::reads::Staged, Clocked)> {
        let Some(stage) = self.lake.rerank() else {
            return Err(Error::unbound(Seam::Rerank));
        };
        let (position, window) = (window.position, window.data);
        let pinned = (
            ReadAt {
                as_of: Some(position),
                ..at.0
            },
            Some(window.now),
        );
        let scored = |scores: &[f64]| crate::reads::Staged::scored(&window, scores, stage.model());
        if window.candidates.is_empty() {
            return Ok((scored(&[]), pinned));
        }
        let call = lakelands_api::seam::RerankCall {
            lake: self.lake.id.clone(),
            ty: window.ty.clone(),
            query: window.query.clone(),
            candidates: window.candidates.clone(),
        };
        let failed = |exchange| {
            let remote = Remote::Reranker {
                model: stage.model().to_owned(),
            };
            Error::unavailable(Situation::Remote { remote, exchange })
        };
        let scores = (stage.rerank(&call).await).map_err(|e| match e {
            e @ Error::Unavailable { .. } => e,
            other => failed(Exchange::Failed {
                cause: Box::new(other),
            }),
        })?;
        if scores.len() != call.candidates.len() {
            let (answered, asked) = (scores.len() as u64, call.candidates.len() as u64);
            return Err(failed(Exchange::Scores { answered, asked }));
        }
        if scores.iter().any(|s| !s.is_finite()) {
            return Err(failed(Exchange::ScoreNotFinite));
        }
        Ok((scored(&scores), pinned))
    }

    async fn read<T, F>(&self, who: &Principal, at: Clocked, f: F) -> Result<Reply<T>>
    where
        T: Send + 'static,
        F: FnOnce(&Reader<'_>) -> Result<T> + Send + 'static,
    {
        same_lake(&self.lake, who)?;
        let (lake, who) = (self.lake.clone(), who.clone());
        exec::run(move || reading(&lake, who, at, None, true, f)).await
    }

    /// A description `f` reads, of `ty` or of the lake where none: at the
    /// head, the one the writer told `who` and keeps while nothing that
    /// changes it came since ([`crate::lake::Described`]), else read and
    /// kept.
    async fn described<D, F>(
        &self,
        who: &Principal,
        ty: Option<&TypeName>,
        at: ReadAt,
        f: F,
    ) -> Result<Reply<D>>
    where
        D: crate::lake::Described,
        F: FnOnce(&Reader<'_>) -> Result<(D, crate::lake::Answered)> + Send + 'static,
    {
        same_lake(&self.lake, who)?;
        let drops = match (at == ReadAt::default()).then(|| self.lake.described(who, ty)) {
            Some(Ok(told)) => return Ok(told),
            Some(Err(drops)) => Some(drops),
            None => None,
        };
        // A description tells no record, so an unfinished rebuild answers it.
        let (lake, asked) = (self.lake.clone(), who.clone());
        let read = exec::run(move || reading(&lake, asked, (at, None), None, false, f)).await?;
        let (position, (data, answered)) = (read.position, read.data);
        if let Some(drops) = drops {
            (self.lake).keep_described((who, ty), (drops, position), &data, answered);
        }
        Ok(Reply { position, data })
    }

    /// [`Self::read`] for a read that may rank, given the head when
    /// `ranks`. `f` answers it, or hands back a pull of its rankings that
    /// was read at another position than that head: a write landed between
    /// the two. The read is then made again with the head at exactly that
    /// position and the pull to judge there, so that a search's candidates
    /// and its judgement are of one state of the head (025). Nothing is
    /// asked twice unless a declaration of the searched type changed in
    /// between, and no read is refused for the writes beside it.
    async fn read_to<T, F>(
        &self,
        who: &Principal,
        at: Clocked,
        ranks: bool,
        f: F,
    ) -> Result<Reply<T>>
    where
        T: Send + 'static,
        F: Fn(&Reader<'_>, Option<Pulled>) -> Result<Judged<T>> + Send + 'static,
    {
        same_lake(&self.lake, who)?;
        let (lake, who) = (self.lake.clone(), who.clone());
        exec::run(move || {
            let mut pulled: Option<Pulled> = None;
            loop {
                let head = pulled.as_ref().and_then(Pulled::position);
                let judge = |r: &Reader<'_>| f(r, pulled.take());
                let read = reading(&lake, who.clone(), at, ranks.then_some(head), true, judge)?;
                match read.data {
                    Ok(data) => {
                        let position = read.position;
                        return Ok(Reply { position, data });
                    }
                    Err(moved) => pulled = Some(moved),
                }
            }
        })
        .await
    }

    async fn write<T, F>(&self, who: &Principal, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Call<'_>) -> Result<T> + Send + 'static,
    {
        same_lake(&self.lake, who)?;
        let (who, context) = (who.clone(), self.context.clone());
        exec::write(&self.lake, move |lake| {
            let (who, followed, shown) = seen(lake, who)?;
            f(&Call {
                lake,
                who: &who,
                context,
                followed,
                shown,
            })
        })
        .await
    }

    /// Record writes, queued as one entry ([`writes::write_many`]), each
    /// answered as [`Self::handed`] answers. They are queued at the first
    /// poll; what they owe is made in one task the caller awaits, as in
    /// [`Self::detached`], and by the lake where a setting's build fails.
    pub(crate) async fn records(&self, writes: Vec<Asked>) -> Vec<Result<Outcome>> {
        let (mut jobs, mut asked) = (Vec::new(), Vec::new());
        for (context, who, write, opts) in writes {
            let defer = Awaited::of(opts.defer_computed_fields, opts.defer_embeddings);
            // A setting that asks for an index: built beside the writer
            // once it is appended, and the door answers when it is whole.
            let build = crate::build::asked(&write);
            let (answer, rx) = tokio::sync::oneshot::channel();
            let same = same_lake(&self.lake, &who).map(|()| {
                let who = who.clone();
                jobs.push(writes::Job {
                    who,
                    context,
                    write,
                    opts,
                    answer,
                });
            });
            asked.push((who, defer, build, same.map(|()| rx)));
        }
        if !jobs.is_empty() {
            exec::records(&self.lake, jobs);
        }
        let (doors, count) = (self.beside(), asked.len());
        let task = tokio::spawn(async move {
            let mut answers = Vec::new();
            for (who, defer, build, rx) in asked {
                let answer = match rx {
                    Ok(rx) => rx.await.unwrap_or_else(|_| Err(exec::halted(true))),
                    Err(e) => Err(e),
                };
                answers.push(match answer {
                    Ok((outcome, own)) => doors.built(&who, (outcome, own), (build, defer)).await,
                    Err(e) => Err(e),
                });
            }
            answers
        });
        let stopped = |e| (0..count).map(|_| Err(exec::stopped(&e))).collect();
        task.await.unwrap_or_else(stopped)
    }

    /// A queued write's answer: the index its setting asked for is whole,
    /// then what it made due is handed over ([`Self::handed`]). A build that
    /// fails is the answer; the lake then makes what the write owes.
    async fn built(
        &self,
        who: &Principal,
        (outcome, own): (Outcome, BTreeSet<Position>),
        (build, defer): (Option<(TypeName, crate::build::Kind)>, Awaited),
    ) -> Result<Outcome> {
        if let Some((ty, kind)) = build
            && let Err(e) = crate::build::finish(&self.lake, &ty, kind).await
        {
            crate::backed::apart(&self.lake, own);
            return Err(answered_not(outcome.position(), e));
        }
        let by = MadeDue::Call { keyed: false };
        self.handed(who, ((outcome, None), own), (by, defer)).await
    }

    /// One record write, as [`Self::records`] answers it.
    async fn record(
        &self,
        who: &Principal,
        write: writes::Write,
        opts: WriteOpts,
    ) -> Result<Outcome> {
        let asked = (self.context.clone(), who.clone(), write, opts);
        let mut answers = self.records(vec![asked]).await;
        answers.remove(0)
    }

    /// Make the calls of backed functions the write made due, and answer
    /// its outcome at the position of the last output recorded, from which
    /// the filled fields are visible. Of what the write set off, it names
    /// only what [`lakelands_core::describe::named_reactions`] leaves `who` (024);
    /// `through` still covers it all. A drain that fails is not the
    /// write's failure, save a key refusal, answered as
    /// [`crate::backed::settle_after`] says; but an external verb is handed to its executor
    /// only after a drain that did not fail: after one that did, the
    /// writer may be behind and the executor's answer could not be
    /// recorded, so nothing is handed and [`writes::not_handed`] answers.
    /// A write that hands nothing out waits for what `what` says
    /// ([`crate::backed::awaited`]). One that hands a verb out waits for all.
    async fn handed(
        &self,
        who: &Principal,
        ((mut outcome, external), own): ((Outcome, Option<External>), BTreeSet<Position>),
        (by, what): (MadeDue, Awaited),
    ) -> Result<Outcome> {
        let at = outcome.position();
        let last = match &external {
            Some(_) => (crate::backed::settle(&self.lake, &own).await)
                .map_err(|e| writes::not_handed(e, true, by))?,
            None => crate::backed::awaited(&self.lake, own, what).await?,
        };
        if let Outcome::Applied {
            position, set_off, ..
        } = &mut outcome
        {
            *position = (*position).max(last.unwrap_or(*position));
            set_off.through = set_off.through.filter(|t| t > position);
            if set_off.names_any() {
                use lakelands_core::describe::named_reactions;
                // Only looked at: a copy costs with all that is declared.
                match self.lake.kept_description(who) {
                    Some(kept) => named_reactions(&kept.0, set_off),
                    None => {
                        let told = self.describe(who, ReadAt::default()).await;
                        let told = told.map_err(|e| answered_not(at, e))?;
                        named_reactions(&told.data, set_off);
                    }
                }
            }
        }
        match external {
            Some(ext) => Ok(writes::with_output(outcome, self.execute(ext, by).await?)),
            None => Ok(outcome),
        }
    }

    /// A write with its drain or the hand-over of its sweep, and the
    /// hand-out and recorded answer of an external verb it made due, run in
    /// a task of its own that the caller awaits: a caller who goes away, as a
    /// request whose client closed its connection does, does not stop it
    /// between the append and what the append owes. The task holds the lease
    /// from before the write, and lets it go after a write that hands no
    /// verb out ([`Self::beside`]); one that does keeps it until the answer,
    /// which no open can make again, is recorded.
    async fn detached<F>(&self, who: &Principal, by: (MadeDue, Awaited), f: F) -> Result<Outcome>
    where
        F: FnOnce(&Call<'_>) -> Result<(Outcome, Option<External>)> + Send + 'static,
    {
        let (mut doors, who) = (Doors::new(&self.lake, self.context.clone()), who.clone());
        let task = tokio::spawn(async move {
            let ((outcome, external), own) = doors.write(&who, |c| owing(|| f(c))).await?;
            if external.is_none() {
                // Assigned, not shadowed: the counted doors are dropped here.
                doors = doors.beside();
            }
            doors.handed(&who, ((outcome, external), own), by).await
        });
        task.await.unwrap_or_else(|e| Err(exec::stopped(&e)))
    }

    /// A [`Doors::detached`] write that hands no verb out. One of declarations
    /// (`defer`) answers once it is in force, as a write made with
    /// `defer_computed_fields` does: the sweep it owes is the lake's own (136).
    async fn write_settled<F>(&self, who: &Principal, defer: bool, f: F) -> Result<Outcome>
    where
        F: FnOnce(&Call<'_>) -> Result<Outcome> + Send + 'static,
    {
        let by = MadeDue::Call { keyed: false };
        let what = Awaited::of(defer, false);
        self.detached(who, (by, what), |c| Ok((f(c)?, None))).await
    }

    /// Hand an external verb to its executor and record the answer; the
    /// recorded output is returned, the error's wire form when the executor failed.
    /// A failure before the hand-out is [`writes::not_handed`]'s.
    async fn execute(&self, ext: External, by: MadeDue) -> Result<(Position, serde_json::Value)> {
        let not_handed = |e| writes::not_handed(e, true, by);
        let executor = writes::bound_executor(&self.lake, &ext.executor).map_err(not_handed)?;
        let executor = executor.clone();
        // The executor is the host's own code: it receives the record whole,
        // unmasked by the grants of whoever made the verb due, as it stood
        // at the position that made it due, where its call was judged: a
        // later write, a retirement included, does not reach it (013). The
        // caller sees only the outcome and the recorded output. A verb on
        // its type has no record to hand it.
        let record = match &ext.key {
            Some(key) => {
                let get = Get {
                    key: key.clone(),
                    with_meta: false,
                    at: ReadAt {
                        as_of: Some(ext.position),
                        valid_at: None,
                        clock: None,
                    },
                    params: Default::default(),
                };
                let host = self.lake.system("host");
                Some(
                    self.get(&host, &ext.ty, get)
                        .await
                        .map_err(not_handed)?
                        .data,
                )
            }
            None => None,
        };
        let invocation = VerbInvocation {
            lake: self.lake.id.clone(),
            verb: ext.verb.clone(),
            record,
            payload: ext.payload.clone(),
            position: ext.position,
        };
        let input = serde_json::json!({
            "verb": invocation.verb, "record": invocation.record,
            "payload": invocation.payload, "position": invocation.position,
        });
        let output = match executor.execute(&invocation).await {
            Ok(v) => v,
            // The error as the wire carries it: a refusal keeps its case. One
            // whose wire form cannot be written, or holds an integer beyond
            // ±(2^53 − 1) the log does not write, is recorded as its sentence,
            // the one-member form, which loses nothing: an error is always
            // recorded, and a retry answers it.
            Err(e) => serde_json::to_value(&e)
                .ok()
                .filter(|wire| lakelands_core::canonical::integer_too_large(wire).is_none())
                .unwrap_or_else(|| serde_json::json!({ "error": e.to_string() })),
        };
        // An answer is recorded as the executor gave it, and the log writes
        // no integer beyond ±(2^53 − 1) (the log format §1.2): one that
        // holds such a number is not recorded. The executor ran, so its
        // answer is lost but for this sentence, and a retry is unanswered.
        if let Some(n) = lakelands_core::canonical::integer_too_large(&output) {
            let cause = Box::new(Error::invalid(Case::IntegerTooLarge { n: n.clone() }));
            let answered = output.clone();
            return Err(Error::unavailable(Situation::AnswerLost {
                answered,
                cause,
            }));
        }
        let recorded = output.clone();
        let record = move |t: &Turn<'_>| Ok(writes::record_output(t, &ext, &input, output));
        let at = exec::write(&self.lake, record).await?;
        // The executor ran: where its answer reached the log or is held, a
        // retry answers it; where neither, it is lost but for this sentence.
        let at = at.map_err(|held| match *held {
            (e @ Error::Unavailable { .. }, held) => {
                let (answered, cause) = (recorded.clone(), Box::new(e));
                Error::unavailable(match held {
                    true => Situation::AnswerHeld {
                        answered,
                        retry: by.retry().resent(),
                        cause,
                    },
                    false => Situation::AnswerLost { answered, cause },
                })
            }
            (e, _) => e,
        })?;
        Ok((at, recorded))
    }

    /// The query vector the lake makes of `s`'s text, for a field the
    /// head declares as `declared`. A field declared as the embedding of a
    /// model is searched with that model's vectors only: another bound
    /// model, or one making vectors of other dimensions, is a configuration
    /// to fix, not weather, and refused. The leg's own failure is inside:
    /// no backend bound, or the backend's.
    async fn embedded(
        &self,
        s: &Search,
        declared: Option<&FieldDecl>,
    ) -> Result<std::result::Result<Vec<f32>, Error>> {
        let Some((field, text)) = s.mode.embeds() else {
            return Ok(Ok(Vec::new()));
        };
        let Some(embed) = self.lake.embed() else {
            return Ok(Err(embedding_unbound(&s.ty, field, declared, None)));
        };
        let held = declared.and_then(|f| Some((&f.embed.as_ref()?.model, f.ty.dimensions)));
        if let Some((model, dimensions)) = held
            && (model != embed.model() || dimensions.unwrap_or(0) != embed.dimensions())
        {
            let bound = Some(lakelands_api::error::Bound {
                model: embed.model().to_owned(),
                dimensions: embed.dimensions(),
            });
            return Err(embedding_unbound(&s.ty, field, declared, bound));
        }
        let made = embed.embed(&[text.to_owned()]).await.map_err(|e| match e {
            e @ Error::Unavailable { .. } => e,
            other => {
                let cause = Box::new(other);
                backend_failed(embed.model(), Exchange::Failed { cause })
            }
        });
        // A vector the backend made with no direction is its fault, not
        // the caller's: weather, as a wrong count of vectors is.
        Ok(made.and_then(|mut vectors| {
            let exchange = match &vectors[..] {
                [one] => {
                    lakelands_api::query::no_direction(one).map(|why| Exchange::NoDirection { why })
                }
                _ => {
                    let (answered, asked) = (vectors.len() as u64, 1);
                    Some(Exchange::Vectors { answered, asked })
                }
            };
            match exchange {
                Some(exchange) => Err(backend_failed(embed.model(), exchange)),
                None => Ok(vectors.pop().unwrap_or_default()),
            }
        }))
    }
}

#[async_trait]
impl Catalog for Doors {
    fn lake(&self) -> &LakeId {
        &self.lake.id
    }

    async fn describe(&self, who: &Principal, at: ReadAt) -> Result<Reply<LakeDescription>> {
        let asked = who.clone();
        self.described(who, None, at, move |r| r.describe(&asked))
            .await
    }

    async fn describe_type(
        &self,
        who: &Principal,
        ty: &TypeName,
        at: ReadAt,
    ) -> Result<Reply<TypeDescription>> {
        let (named, asked) = (ty.clone(), who.clone());
        self.described(who, Some(ty), at, move |r| r.describe_type(&asked, &named))
            .await
    }

    async fn find(&self, who: &Principal, ty: &TypeName, find: Find) -> Result<Reply<Found>> {
        let at = cursor_at(find.at, find.cursor.as_ref())?;
        let ty = ty.clone();
        let found = self.read(who, at, move |r| r.find(&ty, &find)).await;
        // A page sorted whole may have made the lake choose an index; it
        // builds it beside the writer, in chunks (041).
        if self.lake.choosing_due() {
            let lake = self.lake.clone();
            tokio::spawn(async move { crate::choose::choose_orders(&lake).await });
        }
        found
    }

    async fn get(&self, who: &Principal, ty: &TypeName, get: Get) -> Result<Reply<Record>> {
        let ty = ty.clone();
        self.read(who, (get.at, None), move |r| r.get(&ty, &get))
            .await
    }

    async fn may_read(&self, who: &Principal, ty: &TypeName, at: ReadAt) -> Result<Reply<()>> {
        let ty = ty.clone();
        self.read(who, (at, None), move |r| r.may_read(&ty)).await
    }

    async fn judge(
        &self,
        who: &Principal,
        ty: &TypeName,
        judge: lakelands_api::judge::Judge,
    ) -> Result<Reply<lakelands_api::judge::JudgeReport>> {
        use lakelands_api::judge::Subject;
        let (ty, rules) = (ty.clone(), judge.rules);
        let records = match judge.subject {
            Subject::Keys(_) if judge.declared_as.is_some() => {
                return Err(Error::invalid(Case::ProposalOverKeys));
            }
            Subject::Keys(keys) => {
                let (own, sets) = (ty.clone(), keys.clone());
                let read =
                    move |r: &crate::reads::Reader<'_>| r.judge(&ty, &keys, &rules, &judge.at);
                let report = self.read(who, (judge.at, None), read).await?;
                // Its sets too, as the write would judge them (124).
                let (lake, who) = (self.lake.clone(), who.clone());
                exec::run(move || {
                    let (who, ..) = seen(&lake, who)?;
                    let context = WriteContext::default();
                    let asked = writes::Asked {
                        lake: &lake,
                        who: &who,
                        context: &context,
                    };
                    asked.judge_stored_sets(&own, &sets)
                })
                .await?;
                return Ok(report);
            }
            Subject::Candidates(records) => records,
        };
        if let Some(p) = judge.declared_as {
            if p.ty.name != ty {
                let (named, carried) = (ty, p.ty.name);
                return Err(Error::invalid(Case::ProposalOfAnotherType {
                    named,
                    carried,
                }));
            }
            // Judged on the write queue, as the change it proposes is
            // gated, and nothing appended (113, extended).
            return self
                .write(who, move |c| {
                    let proposed = c.proposed(p)?;
                    let context = WriteContext::default();
                    let asked = writes::Asked {
                        lake: c.lake,
                        who: c.who,
                        context: &context,
                    };
                    let judged =
                        crate::ingest::judge_candidates(asked, &ty, &records, &rules, &proposed);
                    let (position, data) = judged?;
                    Ok(Reply { position, data })
                })
                .await;
        }
        same_lake(&self.lake, who)?;
        let (lake, who) = (self.lake.clone(), who.clone());
        exec::run(move || {
            let (who, ..) = seen(&lake, who)?;
            let context = WriteContext::default();
            let asked = writes::Asked {
                lake: &lake,
                who: &who,
                context: &context,
            };
            let (position, data) =
                crate::ingest::judge_candidates(asked, &ty, &records, &rules, &[])?;
            Ok(Reply { position, data })
        })
        .await
    }

    async fn vector_coverage(
        &self,
        who: &Principal,
        ty: &TypeName,
    ) -> Result<Reply<Vec<lakelands_api::read::VectorCoverage>>> {
        let ty = ty.clone();
        let read = move |r: &crate::reads::Reader<'_>| {
            let decl = r.sight.ty(&ty)?.clone();
            r.lake.covered(r.view.as_ref(), &decl, Some(r.sight))
        };
        self.read(who, (ReadAt::default(), None), read).await
    }

    async fn vector_coverage_where(
        &self,
        who: &Principal,
        ty: &TypeName,
        filter: &lakelands_api::expr::Condition,
    ) -> Result<Reply<Vec<lakelands_api::read::VectorCoverage>>> {
        let (ty, filter) = (ty.clone(), filter.clone());
        let read = move |r: &crate::reads::Reader<'_>| r.covered_where(&ty, &filter);
        self.read(who, (ReadAt::default(), None), read).await
    }

    async fn purge_preflight(
        &self,
        who: &Principal,
        source: &SourceId,
        ty: Option<&TypeName>,
    ) -> Result<PurgeReport> {
        writes::check_source(source)?;
        same_lake(&self.lake, who)?;
        let (lake, who, source, ty) = (self.lake.clone(), who.clone(), source.clone(), ty.cloned());
        let context = self.context.clone();
        exec::run(move || {
            let (who, ..) = seen(&lake, who)?;
            writes::check_context(&lake, &context, &who)?;
            crate::purge::preflight(&lake, &source, ty.as_ref(), Some(&who))
        })
        .await
    }

    async fn remove_values_preflight(
        &self,
        who: &Principal,
        source: &SourceId,
        selection: &Selection,
    ) -> Result<RemoveReport> {
        writes::check_source(source)?;
        same_lake(&self.lake, who)?;
        let (lake, who, source) = (self.lake.clone(), who.clone(), source.clone());
        let (context, selection) = (self.context.clone(), selection.clone());
        exec::run(move || {
            let (who, ..) = seen(&lake, who)?;
            writes::check_context(&lake, &context, &who)?;
            crate::remove::preflight(&lake, &source, &selection, Some(&who))
        })
        .await
    }

    async fn upsert(
        &self,
        who: &Principal,
        ty: &TypeName,
        key: &RecordKey,
        patch: Patch,
        opts: WriteOpts,
    ) -> Result<Outcome> {
        let write = writes::Write::Upsert(ty.clone(), key.clone(), patch);
        self.record(who, write, opts).await
    }

    async fn retire(
        &self,
        who: &Principal,
        ty: &TypeName,
        key: &RecordKey,
        opts: WriteOpts,
    ) -> Result<Outcome> {
        let write = writes::Write::Retire(ty.clone(), key.clone());
        self.record(who, write, opts).await
    }

    async fn link(
        &self,
        who: &Principal,
        ty: &TypeName,
        key: &RecordKey,
        relation: &RelationName,
        to: &RecordKey,
        fields: Patch,
        opts: WriteOpts,
    ) -> Result<Outcome> {
        let (ty, key, relation, to) = (ty.clone(), key.clone(), relation.clone(), to.clone());
        self.record(
            who,
            writes::Write::Link(ty, key, relation, to, fields),
            opts,
        )
        .await
    }

    async fn unlink(
        &self,
        who: &Principal,
        ty: &TypeName,
        key: &RecordKey,
        relation: &RelationName,
        to: &RecordKey,
        opts: WriteOpts,
    ) -> Result<Outcome> {
        let (ty, key, relation, to) = (ty.clone(), key.clone(), relation.clone(), to.clone());
        self.record(who, writes::Write::Unlink(ty, key, relation, to), opts)
            .await
    }

    async fn call(
        &self,
        who: &Principal,
        verb: &VerbName,
        key: Option<&RecordKey>,
        payload: Patch,
        opts: WriteOpts,
    ) -> Result<Outcome> {
        let (verb, key) = (verb.clone(), key.cloned());
        let by = MadeDue::Call {
            keyed: opts.idempotency_key.is_some(),
        };
        let defer = Awaited::of(opts.defer_computed_fields, opts.defer_embeddings);
        let call = move |c: &Call<'_>| c.call(&verb, key.as_ref(), payload, opts);
        self.detached(who, (by, defer), call).await
    }

    async fn query(&self, who: &Principal, pattern: Pattern) -> Result<Reply<QueryResult>> {
        let at = cursor_at(pattern.at, pattern.cursor.as_ref())?;
        // A start by search ranks as `search` does (025).
        // A start with a second stage ranks nothing once its window is
        // read: its keys are read where the window was, and judged there
        // (067), not at the head.
        let ranks = pattern.start.search.is_some() && pattern.start.rerank.is_none();
        // A start with a second stage ranks its window through the bound
        // reranker on a first page, as `search` does (067).
        let (mut at, mut scores) = (at, None);
        if pattern.start.rerank.is_some() && pattern.cursor.is_none() {
            let p = pattern.clone();
            let window = self.read_to(who, at, true, move |r, pulled| r.query_window(&p, pulled));
            let (scored, pinned) = self.rerank(at, window.await?).await?;
            (scores, at) = (Some(scored), pinned);
        }
        self.read_to(who, at, ranks, move |r, pulled| {
            if let Some(staged) = &scores {
                r.stage(staged.clone());
            }
            r.query(&pattern, pulled)
        })
        .await
    }

    async fn search(&self, who: &Principal, mut search: Search) -> Result<Reply<Hits>> {
        let at = cursor_at(search.at, search.cursor.as_ref())?;
        // A search whose query vector the lake makes embeds its text
        // through the bound embedding backend. This is a read: nothing is
        // recorded. It is judged for its caller first, by the read's shape,
        // as the read below judges it again: one refused calls nothing and
        // names no model. A later page of a second stage answers the keys
        // its cursor carries and embeds nothing (067).
        let staged = search.rerank.is_some() && search.cursor.is_some();
        let sent = search.rerank.is_some().then(|| search.mode.clone());
        // A page of a hybrid search its text alone ranked is ranked so to
        // its end, and repeats why: its cursor carries it (025).
        let cursor = search.cursor.as_ref();
        let text_alone = cursor.is_some_and(|c| crate::reads::text_alone(c, &search));
        let hybrid = matches!(search.mode, SearchMode::Hybrid { .. });
        let mut unmade = None;
        let embeds = search.mode.embeds().is_some() && !staged && !text_alone;
        if embeds && hybrid && self.lake.embed().is_none() {
            // With no backend bound it asks nothing and reads once: its read
            // judges it and names the field's model, at any page (025).
            unmade = Some(Unmade::Unbound);
        } else if embeds {
            let s = search.clone();
            // The engines index the head's vectors only, so a search at any
            // position embeds by the head's declaration, as `searched`
            // judged it there (025).
            // A second stage that cannot be is refused first, as the read
            // refuses it (067).
            let head = move |r: &Reader<'_>, _| {
                r.rerank_top(&s)?;
                let (.., mut ranks) = r.searched(&s)?;
                let field = s.mode.vectors().first().map(|v| v.0.clone());
                Ok(Ok(field.and_then(|f| ranks.fields.remove(&f))))
            };
            let judged = self.read_to(who, at, true, head).await?.data;
            // A hybrid search whose vector the lake cannot make ranks by its
            // text alone and says why; a later page of one its vector ranked
            // is unavailable as before (025). A vector search has no other leg.
            match self.embedded(&search, judged.as_ref()).await? {
                Ok(made) => match &mut search.mode {
                    SearchMode::Hybrid { vector, .. } => *vector = Some(made),
                    SearchMode::Vector { vector, text, .. } => (*vector, *text) = (made, None),
                    SearchMode::Lexical { .. } => {}
                },
                Err(why) if hybrid && search.cursor.is_none() => unmade = Some(Unmade::Failed(why)),
                Err(why) => return Err(why),
            }
        }
        // The second stage ranks a window of the first on a first page, and
        // a cursor carries its order after (067).
        let (mut at, mut scores) = (at, None);
        if search.rerank.is_some() && search.cursor.is_none() {
            let (s, unmade) = (search.clone(), unmade.clone());
            let window = self.read_to(who, at, true, move |r, pulled| {
                if let Some(why) = &unmade {
                    r.unmade(why.clone());
                }
                r.rerank_window(&s, pulled)
            });
            let (scored, pinned) = self.rerank(at, window.await?).await?;
            (scores, at) = (Some(scored), pinned);
        }
        // The read that answers a second stage's keys ranks nothing: they
        // are read and judged at the window's or the cursor's position, not
        // at the head (067). Its cursor digests the mode as its caller sent
        // it, which a later page, embedding nothing, sends again.
        if let Some(sent) = sent {
            search.mode = sent;
        }
        let ranks = search.rerank.is_none();
        let hits = self.read_to(who, at, ranks, move |r, pulled| {
            if let Some(staged) = &scores {
                r.stage(staged.clone());
            }
            if let Some(why) = &unmade {
                r.unmade(why.clone());
            }
            r.search(&search, pulled)
        });
        hits.await
    }

    async fn propose(&self, who: &Principal, write: ProposedWrite, why: String) -> Result<Outcome> {
        self.write(who, move |c| c.propose(write, why)).await
    }

    async fn accept(&self, who: &Principal, proposal: &ProposalId) -> Result<Outcome> {
        let (p, asked) = (proposal.clone(), who.clone());
        let accept = move |c: &Call<'_>| c.accept(&p, &asked, None);
        self.detached(who, (MadeDue::Accepted, Awaited::All), accept)
            .await
    }

    async fn accept_many(&self, who: &Principal, proposals: &[ProposalId]) -> Result<Vec<Outcome>> {
        let (doors, who, list) = (self.beside(), who.clone(), proposals.to_vec());
        // In a task of its own, as an accept alone is: a caller who goes
        // away does not stop it between its append and its answer.
        let task = tokio::spawn(async move {
            let asked = who.clone();
            let accept = move |c: &Call<'_>| owing(|| c.accept_many(&list, &asked));
            let (accepted, own) = doors.write(&who, accept).await?;
            let mut outcomes = Vec::with_capacity(accepted.len());
            for (outcome, at) in accepted {
                let own = own.range(at).copied().collect();
                let by = (MadeDue::Accepted, Awaited::All);
                outcomes.push(doors.handed(&who, ((outcome, None), own), by).await?);
            }
            Ok(outcomes)
        });
        task.await.unwrap_or_else(|e| Err(exec::stopped(&e)))
    }

    async fn accept_planned(
        &self,
        who: &Principal,
        proposal: &ProposalId,
        plan_id: &str,
    ) -> Result<Outcome> {
        let (p, asked, id) = (proposal.clone(), who.clone(), plan_id.to_owned());
        let accept = move |c: &Call<'_>| c.accept(&p, &asked, Some(&id));
        self.detached(who, (MadeDue::Accepted, Awaited::All), accept)
            .await
    }

    async fn reject(
        &self,
        who: &Principal,
        proposal: &ProposalId,
        reason: String,
    ) -> Result<Outcome> {
        // A rejected call is recorded as its output, after the append (064).
        let (p, asked) = (proposal.clone(), who.clone());
        self.write_settled(who, false, move |c| c.reject(&p, &asked, reason))
            .await
    }

    async fn proposals(
        &self,
        who: &Principal,
        filter: ProposalFilter,
    ) -> Result<Reply<Vec<Proposal>>> {
        // A proposed migration is judged with the grants as they stood
        // where it was proposed: the listing follows them there.
        let asked = who.clone();
        self.read(who, (filter.at, None), move |r| {
            r.proposals(&filter, &asked)
        })
        .await
    }

    async fn quarantined(
        &self,
        who: &Principal,
        filter: QuarantineFilter,
    ) -> Result<Reply<Vec<Quarantined>>> {
        let asked = who.clone();
        self.read(who, (ReadAt::default(), None), move |r| {
            r.quarantined(&filter, &asked)
        })
        .await
    }

    async fn dismiss_quarantined(
        &self,
        who: &Principal,
        id: &QuarantineId,
    ) -> Result<QuarantineClose> {
        let id = id.clone();
        self.write(who, move |c| c.dismiss_quarantined(&id)).await
    }

    async fn quarantine(
        &self,
        who: &Principal,
        source: &SourceId,
        opts: IngestOpts,
        refused: HostRefused,
    ) -> Result<Quarantining> {
        same_lake(&self.lake, who)?;
        self.may_ingest(who, false)?;
        self.ingest_shape(source, &opts)?;
        let who = (who.clone(), self.context.clone());
        ingest::host(self.lake.clone(), who, source.clone(), opts, refused).await
    }

    async fn declare(&self, who: &Principal, declaration: Declaration) -> Result<Outcome> {
        self.write_settled(who, true, move |c| c.declare(declaration))
            .await
    }

    async fn apply(&self, who: &Principal, declarations: Vec<Declaration>) -> Result<Outcome> {
        self.write_settled(who, true, move |c| c.apply(declarations))
            .await
    }

    async fn apply_dry_run(
        &self,
        who: &Principal,
        declarations: Vec<Declaration>,
    ) -> Result<Reply<Plan>> {
        self.write(who, move |c| c.apply_dry_run(declarations))
            .await
    }

    async fn recompute(&self, who: &Principal, what: Recompute) -> Result<Outcome> {
        self.write_settled(who, true, move |c| c.recompute(&what))
            .await
    }

    async fn add_field(&self, who: &Principal, ty: &TypeName, field: FieldDecl) -> Result<Outcome> {
        let ty = ty.clone();
        self.write_settled(who, true, move |c| c.add_field(&ty, field))
            .await
    }

    async fn migrate(
        &self,
        who: &Principal,
        migration: Migration,
    ) -> Result<Reply<MigrationReport>> {
        self.migrate_with(who, Vec::new(), migration).await
    }

    async fn migrate_with(
        &self,
        who: &Principal,
        value_types: Vec<ValueTypeDecl>,
        migration: Migration,
    ) -> Result<Reply<MigrationReport>> {
        self.write(who, move |c| {
            let values: Vec<_> = (value_types.into_iter())
                .map(Declaration::ValueType)
                .collect();
            Ok(c.preflight_with(&values, &migration)?.1)
        })
        .await
    }

    async fn migrate_apply(
        &self,
        who: &Principal,
        migration: Migration,
        report_id: &str,
    ) -> Result<Outcome> {
        let id = report_id.to_owned();
        self.write_settled(who, true, move |c| c.migrate_apply(migration, &id))
            .await
    }

    async fn migrate_value_type(
        &self,
        who: &Principal,
        m: ValueTypeMigration,
    ) -> Result<Reply<ValueTypeReport>> {
        self.write(who, move |c| {
            crate::writes::granted(c.authors())?;
            let w = c.writer()?;
            let view = c.lake.engine.view(None)?;
            let report = c
                .preflight_value_type(&w, view.as_ref(), &m, (None, c.judging(When::Plan)))?
                .report;
            c.renames_shown(&w.ontology, &m, &report)?;
            Ok(Reply {
                position: view.position().unwrap_or(Position::GENESIS),
                data: c.shown_value_type(&w.ontology, report),
            })
        })
        .await
    }

    async fn plan(&self, who: &Principal, change: Change) -> Result<Reply<Plan>> {
        self.write(who, move |c| c.plan(change)).await
    }

    async fn enact(&self, who: &Principal, change: Change, plan_id: &str) -> Result<Outcome> {
        let id = plan_id.to_owned();
        self.write_settled(who, false, move |c| c.enact(change, &id))
            .await
    }

    async fn migrate_value_type_apply(
        &self,
        who: &Principal,
        m: ValueTypeMigration,
        report_id: &str,
    ) -> Result<Outcome> {
        let id = report_id.to_owned();
        self.write_settled(who, true, move |c| c.migrate_value_type_apply(m, &id))
            .await
    }

    async fn ingest(
        &self,
        who: &Principal,
        source: &SourceId,
        records: SourceStream,
    ) -> Result<CommitStream> {
        self.ingest_with(who, source, IngestOpts::default(), records)
            .await
    }

    async fn ingest_with(
        &self,
        who: &Principal,
        source: &SourceId,
        opts: IngestOpts,
        records: SourceStream,
    ) -> Result<CommitStream> {
        // Judged at every call of a window; an abandon needs no grant (135).
        same_lake(&self.lake, who)?;
        let lets_go = (opts.window.as_ref())
            .is_some_and(|w| w.end == lakelands_api::write::WindowEnd::Abandon);
        let checked =
            (self.may_ingest(who, lets_go)).and_then(|()| self.ingest_shape(source, &opts));
        if checked.is_ok() && self.lake.refuses_writes() {
            return Err(crate::lake::no_lease());
        }
        if let Some(asked) = opts.window.clone() {
            let call = (who.clone(), self.context.clone(), source.clone());
            return ingest::held::run(self.lake.clone(), call, (asked, opts), records, checked);
        }
        checked?;
        Ok(ingest::run(
            self.lake.clone(),
            who.clone(),
            self.context.clone(),
            source.clone(),
            opts,
            records,
        ))
    }

    async fn thin(
        &self,
        who: &Principal,
        ty: &TypeName,
        thin: &lakelands_api::write::Thin,
        preflight: bool,
    ) -> Result<Reply<lakelands_api::write::ThinReport>> {
        same_lake(&self.lake, who)?;
        // A thinning takes rows out of every read of the type: the caller
        // authors the lake's shape (006), as it does for a declaration.
        let authors = {
            let declared = Vec::<lakelands_api::engine::Declared>::new();
            let sight = lakelands_core::sight::Sight::held(who, &declared);
            sight.authors()
        };
        writes::granted(authors)?;
        let (lake, ty, thin) = (self.lake.clone(), ty.clone(), thin.clone());
        if preflight {
            let data = exec::run(move || crate::thin::preflight(&lake, &ty, &thin)).await?;
            return Ok(Reply {
                position: data.through,
                data,
            });
        }
        let (answer, waiting) = tokio::sync::oneshot::channel();
        crate::thin::start(&self.lake, ty, thin, answer);
        let data = waiting.await.unwrap_or_else(|_| Err(exec::halted(true)))?;
        Ok(Reply {
            position: data.through,
            data,
        })
    }
}

impl Doors {
    /// Whether `who`, of this lake, may ingest here, the context first, as
    /// on every write door, and before a record is taken; a call that
    /// `lets_go` of its window needs no grant.
    fn may_ingest(&self, who: &Principal, lets_go: bool) -> Result<()> {
        writes::check_context(&self.lake, &self.context, who)?;
        writes::granted(lets_go || who.grants.ingest)
    }

    /// The checks of an ingest call's source and options.
    fn ingest_shape(&self, source: &SourceId, opts: &IngestOpts) -> Result<()> {
        writes::check_source(source)?;
        let window = (opts.window.as_ref()).map(|w| w.id.0.as_str().into());
        for d in opts.delivery.iter().chain(&opts.run).chain(&window) {
            writes::check_delivery(d)?;
        }
        let max = self.lake.limits.commit_window_max;
        if opts.commit_window.is_some_and(|w| w == 0 || w > max) {
            let case = lakelands_api::error::Case::LimitRange { max };
            return Err(Error::invalid_at(&"commit_window".into(), case));
        }
        // Keeping a refused record aside writes the rest: no call asks both
        // (125).
        if opts.all_or_nothing && opts.quarantine_refused {
            let case = lakelands_api::error::Case::AllOrNothingQuarantine;
            return Err(Error::invalid_at(&"all_or_nothing".into(), case));
        }
        Ok(())
    }
}

/// `at`, moved to the position a cursor names when there is one, with the
/// clock it carries.
fn cursor_at(mut at: ReadAt, cursor: Option<&lakelands_api::Cursor>) -> Result<Clocked> {
    let Some(c) = cursor else {
        return Ok((at, None));
    };
    #[derive(serde::Deserialize)]
    struct At {
        at: Position,
        #[serde(default)]
        now: Option<Timestamp>,
    }
    let bytes: Option<Vec<u8>> = (0..c.0.len())
        .step_by(2)
        .map(|i| {
            c.0.get(i..i + 2)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        })
        .collect();
    let a = bytes.and_then(|b| serde_json::from_slice::<At>(&b).ok());
    let a = a.ok_or_else(|| Error::invalid(lakelands_api::error::Case::CursorForeign))?;
    at.as_of = Some(a.at);
    Ok((at, a.now))
}

/// How often a handle that holds no lease reads where the writer has
/// folded while [`LakeStore::reaches`] waits: 10 ms.
pub const REACH_POLL: std::time::Duration = std::time::Duration::from_millis(10);

#[async_trait]
impl LakeStore for Store {
    fn lake(&self) -> &LakeId {
        &self.lake.id
    }

    fn is_writer(&self) -> bool {
        self.lake.is_writer()
    }

    fn limits(&self) -> lakelands_api::location::Limits {
        self.lake.limits
    }

    async fn head(&self) -> Result<Position> {
        Ok(self.lake.head())
    }

    /// The writer waits on its own head; a handle that holds no lease
    /// reads where the writer has folded every [`REACH_POLL`]. Either
    /// answers by `within`, never later: a read of the mark still going
    /// then is left.
    async fn reaches(&self, at: Position, within: std::time::Duration) -> Result<Position> {
        reach(&self.lake, at, within).await
    }

    fn catalog(&self, context: WriteContext) -> Arc<dyn Catalog> {
        Arc::new(Doors::new(&self.lake, context))
    }

    fn feed(&self) -> Arc<dyn ChangeFeed> {
        Arc::new(Feed {
            lake: self.lake.clone(),
        })
    }

    async fn verify(
        &self,
        from: Option<Position>,
        through: Option<Position>,
    ) -> Result<Verification> {
        let lake = self.lake.clone();
        exec::run(move || lake.verify(from, through)).await
    }

    async fn rebuild(&self) -> Result<Position> {
        exec::write(&self.lake, |t| t.rebuild()).await
    }

    fn reclaim_owed(&self) -> Option<String> {
        self.lake.reclaim_owed()
    }

    fn rebuilt_at_open(&self) -> Option<String> {
        self.lake.rebuilt_at_open()
    }

    fn upgraded_at_open(&self) -> Option<u32> {
        self.lake.upgraded_at_open()
    }

    async fn restrict(&self, ty: &TypeName, key: &RecordKey, reason: String) -> Result<Position> {
        let (ty, key) = (ty.clone(), key.clone());
        exec::write(&self.lake, move |t| {
            writes::restrict(t, &ty, &key, Some(reason))
        })
        .await
    }

    async fn unrestrict(&self, ty: &TypeName, key: &RecordKey) -> Result<Position> {
        let (ty, key) = (ty.clone(), key.clone());
        exec::write(&self.lake, move |t| writes::restrict(t, &ty, &key, None)).await
    }

    async fn age(&self, today: Timestamp) -> Result<AgeReport> {
        let age = move |t: &Turn<'_>| owing(|| crate::aging::run(t, today));
        let (mut report, own) = exec::write(&self.lake, age).await?;
        // The moves' backed fields settle like any write's; the report
        // names the position from which what they filled is visible.
        if let Some(last) = crate::backed::settle_after(&self.lake, &own).await? {
            report.position = report.position.max(last);
        }
        Ok(report)
    }

    async fn zone(&self) -> Result<String> {
        let lake = self.lake.clone();
        exec::run(move || {
            let view = lake.engine.view(None)?;
            let shape = lake.shape(view.as_ref())?;
            let zone = shape.settings.get(ZONE_SETTING);
            Ok(lakelands_api::seam::zone(zone).to_owned())
        })
        .await
    }

    async fn purge_preflight(
        &self,
        source: &SourceId,
        ty: Option<&TypeName>,
    ) -> Result<PurgeReport> {
        writes::check_source(source)?;
        let (lake, source, ty) = (self.lake.clone(), source.clone(), ty.cloned());
        exec::run(move || crate::purge::preflight(&lake, &source, ty.as_ref(), None)).await
    }

    async fn purge_source(
        &self,
        source: &SourceId,
        ty: Option<&TypeName>,
        id: Option<&str>,
    ) -> Result<PurgeReport> {
        writes::check_source(source)?;
        let (source, ty, id) = (source.clone(), ty.cloned(), id.map(str::to_owned));
        // The act runs along the road, beside the writer: the door waits
        // for its last turn without holding the queue.
        let (answer, waiting) = tokio::sync::oneshot::channel();
        crate::purge::start(&self.lake, source, ty, id, Some(answer));
        let (mut report, own) = waiting.await.unwrap_or_else(|_| Err(exec::halted(true)))?;
        // The retirements' backed fields settle like any write's.
        if let Some(last) = crate::backed::settle_after(&self.lake, &own).await? {
            report.position = report.position.max(last);
        }
        Ok(report)
    }

    async fn upsert_preflight(
        &self,
        who: &Principal,
        context: WriteContext,
        ty: &TypeName,
        key: &RecordKey,
        patch: Patch,
        expected: Option<Version>,
    ) -> Result<()> {
        same_lake(&self.lake, who)?;
        let (lake, who, ty, key) = (self.lake.clone(), who.clone(), ty.clone(), key.clone());
        exec::run(move || {
            let (who, ..) = seen(&lake, who)?;
            let asked = writes::Asked {
                lake: &lake,
                who: &who,
                context: &context,
            };
            asked.upsert_preflight(&ty, &key, &patch, expected)
        })
        .await
    }

    async fn forget_source(&self, source: &SourceId, id: Option<&str>) -> Result<ForgetReport> {
        writes::check_source(source)?;
        let (source, id) = (source.clone(), id.map(str::to_owned));
        // The act runs along the road, beside the writer: the door waits
        // for its last turn without holding the queue.
        let (answer, waiting) = tokio::sync::oneshot::channel();
        crate::forget::start(&self.lake, vec![source], id, false, Some(answer));
        let report = waiting.await.unwrap_or_else(|_| Err(exec::halted(true)))?;
        Ok(crate::forget::alone(report))
    }

    async fn forget_preflight(&self, source: &SourceId) -> Result<ForgetReport> {
        writes::check_source(source)?;
        let (lake, source) = (self.lake.clone(), source.clone());
        exec::run(move || crate::forget::preflight(&lake, &source)).await
    }

    async fn forget_sources(
        &self,
        sources: &[SourceId],
        id: Option<&str>,
    ) -> Result<ForgetSetReport> {
        sources.iter().try_for_each(writes::check_source)?;
        let (sources, id) = (crate::forget::set(sources)?, id.map(str::to_owned));
        // As one source's act, for every source at once, and one answer.
        let (answer, waiting) = tokio::sync::oneshot::channel();
        crate::forget::start(&self.lake, sources, id, true, Some(answer));
        waiting.await.unwrap_or_else(|_| Err(exec::halted(true)))
    }

    async fn forget_sources_preflight(&self, sources: &[SourceId]) -> Result<ForgetSetReport> {
        sources.iter().try_for_each(writes::check_source)?;
        let (lake, sources) = (self.lake.clone(), sources.to_vec());
        exec::run(move || crate::forget::preflight_set(&lake, &sources)).await
    }

    async fn remove_values(
        &self,
        source: &SourceId,
        selection: &Selection,
        shredded: bool,
        id: Option<&str>,
    ) -> Result<RemoveReport> {
        writes::check_source(source)?;
        let (source, selection, id) = (
            source.clone(),
            crate::remove::checked(selection)?,
            id.map(str::to_owned),
        );
        // The act runs along the road, beside the writer: the door waits
        // for its last turn without holding the queue.
        let (answer, waiting) = tokio::sync::oneshot::channel();
        crate::remove::start(&self.lake, source, selection, shredded, id, Some(answer));
        let (mut report, own) = waiting.await.unwrap_or_else(|_| Err(exec::halted(true)))?;
        // The retirements' backed fields settle like any write's.
        if let Some(last) = crate::backed::settle_after(&self.lake, &own).await? {
            report.position = report.position.max(last);
        }
        Ok(report)
    }

    async fn remove_values_preflight(
        &self,
        source: &SourceId,
        selection: &Selection,
    ) -> Result<RemoveReport> {
        writes::check_source(source)?;
        let (lake, source, selection) = (self.lake.clone(), source.clone(), selection.clone());
        exec::run(move || crate::remove::preflight(&lake, &source, &selection, None)).await
    }

    async fn erase_values(
        &self,
        selection: &Selection,
        require_shredded: bool,
        report_id: Option<&str>,
        preflight: bool,
    ) -> Result<EraseReport> {
        let (selection, id) = (selection.clone(), report_id.map(str::to_owned));
        let asked = (require_shredded, id, preflight);
        // The host's act, under the writer's lock: one append, or none.
        let (mut report, own) = exec::write(&self.lake, move |t| {
            let mut w = t.for_write()?;
            let (shredded, id, preflight) = (asked.0, asked.1.as_deref(), asked.2);
            crate::erase::erase(t, &mut w, &selection, (shredded, id, preflight))
        })
        .await?;
        if let Some(last) = crate::backed::settle_after(&self.lake, &own).await? {
            report.position = report.position.max(last);
        }
        Ok(report)
    }

    async fn thin_values(
        &self,
        ty: &TypeName,
        thin: &lakelands_api::write::Thin,
        preflight: bool,
    ) -> Result<lakelands_api::write::ThinReport> {
        let (lake, ty, thin) = (self.lake.clone(), ty.clone(), thin.clone());
        if preflight {
            return exec::run(move || crate::thin::preflight(&lake, &ty, &thin)).await;
        }
        let (answer, waiting) = tokio::sync::oneshot::channel();
        crate::thin::start(&self.lake, ty, thin, answer);
        waiting.await.unwrap_or_else(|_| Err(exec::halted(true)))
    }

    async fn position_at(&self, known_at: Timestamp) -> Result<Option<Position>> {
        let lake = self.lake.clone();
        exec::run(move || lake.position_at(known_at)).await
    }

    async fn vector_coverage(
        &self,
        ty: &TypeName,
    ) -> Result<Vec<lakelands_api::read::VectorCoverage>> {
        let (lake, ty) = (self.lake.clone(), ty.clone());
        exec::run(move || lake.vector_coverage(&ty)).await
    }

    async fn compact(&self) -> Result<CompactReport> {
        exec::write(&self.lake, |t| t.compact()).await
    }

    fn bind_embed(&self, backend: Arc<dyn lakelands_api::seam::EmbedBackend>) -> Result<()> {
        self.lake.bind_embed(backend);
        // The sweep takes the writer: in the lake's queue, so the bind
        // answers at once.
        let lake = self.lake.clone();
        exec::write_soon(&self.lake, move |t| crate::backed::make_waiting(&lake, t));
        Ok(())
    }

    fn bind_rerank(&self, backend: Arc<dyn lakelands_api::seam::Reranker>) -> Result<()> {
        self.lake.bind_rerank(backend);
        Ok(())
    }

    async fn checkpoint(&self) -> Result<Position> {
        exec::write(&self.lake, |t| t.checkpoint()).await
    }

    async fn lay_own_marks_again(
        &self,
        vocabulary: Arc<dyn lakelands_api::seam::SystemVocabulary>,
    ) -> Result<Option<Position>> {
        exec::write(&self.lake, move |t| t.lay_own_marks_again(&*vocabulary)).await
    }

    async fn close(&self) -> Result<()> {
        exec::write(&self.lake, |t| t.close()).await
    }

    async fn release_idle(&self, older_than: std::time::Duration) -> Result<usize> {
        let lake = self.lake.clone();
        exec::run(move || lake.engine.release_idle(older_than)).await
    }
}

/// The head once it is at `at`: a writer's at once or when it moves, a
/// handle without the lease's when the writer's fold reaches it, looked
/// at every [`REACH_POLL`]. Past `within`, and never later, it is
/// `NotFoldedYet`.
async fn reach(lake: &Arc<Lake>, at: Position, within: std::time::Duration) -> Result<Position> {
    let until = tokio::time::Instant::now() + within;
    loop {
        let folded = if lake.is_writer() {
            lake.head()
        } else {
            let follow = lake.clone();
            let read = exec::run(move || follow.follow_head());
            match tokio::time::timeout_at(until, read).await {
                Ok(read) => read?,
                Err(_) => lake.head(),
            }
        };
        if folded >= at {
            return Ok(folded);
        }
        let now = tokio::time::Instant::now();
        if now >= until {
            return Err(Error::unavailable(Situation::NotFoldedYet { at, folded }));
        }
        if lake.is_writer() {
            lake.wait_past(folded, until - now).await;
        } else {
            tokio::time::sleep_until((now + REACH_POLL).min(until)).await;
        }
    }
}

/// The change feed: the log, filtered by kind and type, read from a
/// position (`docs/decisions/004-the-change-feed-is-the-log.md`), each
/// batch naming the reactions in it an act overruled (065).
pub struct Feed {
    lake: Arc<Lake>,
}

#[async_trait]
impl ChangeFeed for Feed {
    async fn poll(
        &self,
        who: &Principal,
        from: Position,
        filter: &FeedFilter,
        limit: u32,
    ) -> Result<FeedBatch> {
        same_lake(&self.lake, who)?;
        let (lake, filter, who) = (self.lake.clone(), filter.clone(), who.clone());
        exec::run(move || {
            // One who reads everything reads the log as it is; anyone else
            // is judged by the reads' own gate, at the head.
            let judged = !who.grants.reads_everything();
            let (read, mut next, head) = polled(&lake, from, &filter, limit)?;
            let (mut events, mut ends): (Vec<_>, Vec<_>) = read.into_iter().unzip();
            // A reaction the projection cannot decide yet, while a rebuild
            // runs, is left to the next poll with what follows it.
            let (mut overruled, cut) = crate::writes::overruled(&lake, &events)?;
            if let Some(cut) = cut {
                events.retain(|e| e.position < cut);
                ends.truncate(events.len());
                next = cut;
            }
            if judged {
                let mut kept = followed(&lake, who, &filter.types, &events)?.into_iter();
                let both = events.into_iter().zip(ends);
                (events, ends) = both.filter(|_| kept.next().unwrap_or(false)).unzip();
                // Either hash covers the event before, which may be withheld,
                // and a guess of its value could be checked by it (037).
                for e in &mut events {
                    e.prev = Digest::zero();
                    e.hash = Digest::zero();
                }
                overruled.retain(|p| events.binary_search_by_key(p, |e| e.position).is_ok());
            }
            ends.dedup();
            Ok(FeedBatch {
                events,
                next,
                head,
                overruled,
                appends: ends,
            })
        })
        .await
    }

    async fn ack(&self, _consumer: &str, _through: Position) -> Result<()> {
        // The store keeps no consumer state: the consumer keeps its own
        // position.
        Ok(())
    }

    async fn wait(
        &self,
        who: &Principal,
        after: Position,
        within: std::time::Duration,
    ) -> Result<Position> {
        same_lake(&self.lake, who)?;
        if self.lake.is_writer() {
            return Ok(self.lake.wait_past(after, within).await);
        }
        match reach(&self.lake, Position(after.0 + 1), within).await {
            Err(e) if matches!(e.situation(), Some(Situation::NotFoldedYet { .. })) => {
                Ok(self.lake.head())
            }
            reached => reached,
        }
    }
}

/// Which of `events` `who` is told, one answer an event, once each of the
/// filter's `types` is one `who` may read, refused as `may_read` refuses
/// it: the reads judge what each event is about and what it carries.
fn followed(
    lake: &Lake,
    who: Principal,
    types: &[TypeName],
    events: &[lakelands_api::event::Event],
) -> Result<Vec<bool>> {
    let read = reading(lake, who, Default::default(), None, true, |r| {
        types.iter().try_for_each(|ty| r.may_read(ty))?;
        let mut follower = r.follower()?;
        Ok(events
            .iter()
            .map(|e| follower.follows(e.position, &feed::about(&e.body), &feed::carries(e)))
            .collect())
    })?;
    Ok(read.data)
}

/// An event with the last position of its append.
type Ended = (lakelands_api::event::Event, Position);

/// The events of one poll from `from` that `filter` admits, each with the
/// last position of its append, the position to poll from next and the
/// head.
fn polled(
    lake: &Lake,
    from: Position,
    filter: &FeedFilter,
    limit: u32,
) -> Result<(Vec<Ended>, Position, Position)> {
    // A handle without the lease reads as far as the writer has folded.
    let head = match lake.is_writer() {
        true => lake.head(),
        false => lake.follow_head()?,
    };
    let want = limit.max(1) as usize;
    let (mut read, mut events, mut next) = (0, Vec::new(), from);
    // Up to the view's position the projection's index names the
    // events the filter admits, and only those are read and opened,
    // in one ask: where the index stops short of the view, so does
    // the poll. One that decides nothing, as while the projection
    // is rebuilt, leaves the poll to the log. A filter that names
    // nothing admits every event.
    let view = feed::seek(filter)
        .map(|_| lake.engine.view(None))
        .transpose()?;
    let indexed = view
        .as_ref()
        .and_then(|v| v.position())
        .map(|p| p.min(head));
    let mut decided = false;
    if let (Some(view), Some(p)) = (&view, indexed.filter(|p| next <= *p)) {
        let room = want.min(FEED_EXAMINED as usize) as u32;
        let m = view.matching(filter, next, p, room)?;
        read = m.positions.len();
        for (e, end) in lake.read_these_ended(&m.positions)? {
            if feed::admits(filter, e.body.kind(), &feed::about(&e.body)) {
                events.push((e, end));
            }
        }
        if let Some(through) = m.through {
            (decided, next) = (true, through.next());
        }
    }
    drop(view);
    if decided && indexed.is_some_and(|p| next <= p) {
        return Ok((events, next, head));
    }
    // Past it, as while the projection is rebuilt, every event is
    // read, to `limit` matches or to `last`, the head or the bound:
    // nothing past the last position examined is read or verified.
    let bound = (FEED_EXAMINED as usize - read) as u64;
    let last = Position(next.0.saturating_add(bound).saturating_sub(1)).min(head);
    'read: while bound > 0 && next <= last && events.len() < want {
        let room = (last.0 - next.0 + 1).min(want.clamp(64, 1024) as u64);
        let batch = lake.read_ended(next, room as u32)?;
        if batch.is_empty() {
            break;
        }
        for (e, end) in batch {
            if e.position > last {
                break 'read;
            }
            next = e.position.next();
            if feed::admits(filter, e.body.kind(), &feed::about(&e.body)) {
                events.push((e, end));
                if events.len() >= want {
                    break 'read;
                }
            }
        }
    }
    Ok((events, next, head))
}

#[cfg(test)]
mod tests;

/// An exchange with the embedding backend of `model` that failed.
fn backend_failed(model: &str, exchange: Exchange) -> Error {
    let remote = Remote::Embedding {
        model: model.to_owned(),
    };
    Error::unavailable(Situation::Remote { remote, exchange })
}
