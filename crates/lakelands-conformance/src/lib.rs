//! The conformance suite: Lakelands' specification, as checks every
//! engine must pass.
//!
//! A behaviour a lake promises is claimed here, once, and not beside one
//! engine. Every check talks to a lake through the contract alone — a
//! [`LakeStore`] and the [`Catalog`](lakelands_api::Catalog) it hands out
//! — so a check that could only pass on one engine's storage proves
//! nothing and cannot be written. What is checked is meaning: that a
//! write touches only its fields, that a read at an earlier position sees
//! the lake as it was there, that a decimal stays exact, that a field the
//! principal may not write refuses the whole write. Each check names the
//! decision record or contract document that states its rule.
//!
//! # Running it
//!
//! An engine's test implements [`Harness`], which opens a brand-new,
//! empty lake for every check with the seams the runner hands it, and
//! calls [`run_all`]; the [`Report`]
//! lists every pass and every failure, and the test fails unless
//! [`Report::is_green`]. The suite never stops at the first failure, and
//! a check that panics is reported as failed rather than taking the
//! others down with it. It uses only std futures: the test that calls it
//! brings the async runtime.
//!
//! # Adding a check
//!
//! A check is one `async fn(Store) -> Held` whose name is a sentence in
//! snake_case, stating what must hold, and one `check!` line turning it
//! into a [`Check`] constant, whose doc is its `about`. Adding a check
//! is one new file in `checks/` (or one function in an existing file of
//! the same subject) plus one line in the registry,
//! [`checks::ALL`](crate::checks::ALL), in `checks/mod.rs`.
//! Nothing else registers a check, and nothing else may run one. The
//! helpers every check needs (principals, a small ontology, reading back)
//! are in [`fixture`].
//!
//! A failure message is written for the person who reads the report: it
//! says what was done, what came back and what the rule is, so the
//! engine's author can act on it without opening the check.
//!
//! The report keeps each check's [`Tally`]: the assertions it evaluated
//! and the places in the suite they are written at. A rewrite of checks
//! proves it dropped no comparison when every tally on one engine is
//! equal or higher after it (a check polling while writes run varies in
//! evaluations from run to run, never in places).

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;

use futures_core::Stream;
use lakelands_api::LakeStore;
use lakelands_api::seam::Seams;

/// Turns an `async fn` of the suite into a [`Check`] constant whose
/// `name` is the function's own name and whose doc is its `about`, so
/// the line takes no `///` of its own. A trailing `, embedding` runs the
/// check on a lake with the suite's embedding backend bound; a trailing
/// `, reopens` hands the check the harness's [`Reopen`] as its second
/// argument, a trailing `, scratch` the directory of its own the
/// harness supplies ([`Harness::scratch`]), a trailing `, given` all
/// of [`Given`], and `, given, embedding` both.
macro_rules! check {
    ($konst:ident = $run:ident, $about:expr) => {
        check!(@make $konst = $run, $about, false, |store, _| Box::pin($run(store)));
    };
    ($konst:ident = $run:ident, $about:expr, embedding) => {
        check!(@make $konst = $run, $about, true, |store, _| Box::pin($run(store)));
    };
    ($konst:ident = $run:ident, $about:expr, reopens) => {
        check!(@make $konst = $run, $about, false,
            |store, given| Box::pin($run(store, given.reopen)));
    };
    ($konst:ident = $run:ident, $about:expr, scratch) => {
        check!(@make $konst = $run, $about, false,
            |store, given| Box::pin($run(store, given.scratch)));
    };
    ($konst:ident = $run:ident, $about:expr, given) => {
        check!(@make $konst = $run, $about, false,
            |store, given| Box::pin($run(store, given)));
    };
    ($konst:ident = $run:ident, $about:expr, given, embedding) => {
        check!(@make $konst = $run, $about, true,
            |store, given| Box::pin($run(store, given)));
    };
    (@make $konst:ident = $run:ident, $about:expr, $embedding:expr, $call:expr) => {
        #[doc = $about]
        pub const $konst: $crate::Check = $crate::Check {
            name: stringify!($run),
            about: $about,
            run: $call,
            embedding: $embedding,
        };
    };
}

/// Fails the check with a formatted message unless the condition holds.
macro_rules! ensure {
    ($cond:expr, $($msg:tt)+) => {{
        $crate::tally();
        if !$cond {
            return Err($crate::Failure::new(format!($($msg)+)));
        }
    }};
}

/// Fails the check at once with a formatted message.
macro_rules! fail {
    ($($msg:tt)+) => {
        return Err($crate::Failure::new(format!($($msg)+)))
    };
}

/// Fails the check unless `got == want`. The message is the claim,
/// then both values: "<claim>: got {got:?}, want {want:?}".
macro_rules! is {
    ($got:expr, $want:expr, $($claim:tt)+) => {{
        $crate::tally();
        let (got, want) = (&$got, &$want);
        if !(*got == *want) {
            return Err($crate::Failure::new(format!(
                "{}: got {:?}, want {:?}", format_args!($($claim)+), got, want
            )));
        }
    }};
}

/// Fails the check unless the answer is a refusal as invalid whose case
/// matches the pattern:
/// `refused_as!(what, answer, Case::UnknownField { field, .. } if field == "x")`.
macro_rules! refused_as {
    ($what:expr, $answer:expr, $case:pat $(if $guard:expr)?) => {
        $crate::fixture::refused_as(
            $what,
            $answer,
            stringify!($case $(if $guard)?),
            |said| matches!(&said.case, $case $(if $guard)?),
        )
    };
}

pub mod backing;
pub mod checks;
pub mod engine;
pub mod fixture;
pub mod prelude;

/// Opens lakes for the suite: one engine, as its test configures it.
///
/// The runner hands the harness the seams each lake binds besides the
/// engine: always [`backing::backings`], which the checks of functions
/// computed outside the store call, and [`backing::executors`], which the
/// checks of verbs reaching outside run, and [`backing::embedder`] for the
/// checks that need an embedding backend. The harness adds its engine's
/// opener and binds nothing else.
///
/// Every lake a harness opens has the default
/// [`Limits`](lakelands_api::location::Limits): the runner holds each
/// fresh lake to them ([`fixture::default_limits`]) before its check runs,
/// and the checks that meet a limit (a walk's depth, a page's size) read
/// it from [`fixture::limits`].
pub trait Harness: Send + Sync {
    /// The engine's name, as the report shows it.
    fn name(&self) -> &str;

    /// A brand-new, empty lake with `seams` and the engine. Every check
    /// gets its own, so no check sees another's writes and positions are
    /// the check's alone.
    fn fresh(&self, seams: Seams) -> FreshLake<'_>;

    /// How this harness opens a lake it handed out again: the [`Reopen`]
    /// a check that meets the lake's next writer is given.
    fn reopener(&self) -> Reopen;

    /// How this harness opens a lake it handed out again with other
    /// [`Limits`](lakelands_api::location::Limits): the [`Relimit`] a check
    /// that needs a lake past one of its ceilings is given.
    fn relimiter(&self) -> Relimit;

    /// A directory of the harness's own, which a check that writes files
    /// (an export) writes under: each such check is given the
    /// subdirectory named after it, and removes what it wrote. The suite
    /// reads no environment, so the engine's test chooses where it lies.
    fn scratch(&self) -> PathBuf;

    /// What the harness counts of its process's heap, for the checks that
    /// claim an operation over a whole lake runs in bounded memory. A
    /// harness without one runs those checks for what they claim besides
    /// memory, and they report the heap as not measured.
    fn meter(&self) -> Option<Arc<dyn Meter>> {
        None
    }

    /// How this harness imports an export (`lakelands_store::import`) as
    /// a lake of its engine: the [`Import`] a check of the import is
    /// given. A harness that imports nothing answers `unbound`.
    fn importer(&self) -> Import {
        let through = self.importer_through();
        Arc::new(move |dir, lake, into, seams| {
            through(dir, lake, into, seams, Importing::default())
        })
    }

    /// [`Harness::importer`] stopping at a position (`restore --through`):
    /// the [`ImportThrough`] a check of a restore to a position is given.
    /// A harness that imports nothing answers `unbound`.
    fn importer_through(&self) -> ImportThrough {
        Arc::new(|_, _, _, _, _| {
            Box::pin(async {
                let op = "import".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness writes to a lake's log below the store and opens
    /// the lake again: the [`Continue`] a check of a lake that another
    /// release's writer left is given. A harness that reaches no engine
    /// answers `unbound`.
    fn continuer(&self) -> Continue {
        Arc::new(|_, _, _, _, _| {
            Box::pin(async {
                let op = "continue".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness opens a lake it handed out again through an engine
    /// the check wraps around its own: the [`Fault`] a check that injects
    /// a fault below the store is given. A harness without one answers
    /// `unbound`.
    fn faulter(&self) -> Fault {
        Arc::new(|_, _, _| {
            Box::pin(async {
                let op = "fault".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness opens a twin of a lake it handed out: a brand-new
    /// lake of its engine under the same id, in a place of its own
    /// ([`Twin`]). A harness without one answers `unbound`.
    fn twinner(&self) -> Twin {
        Arc::new(|_, _| {
            Box::pin(async {
                let op = "twin".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// Where this harness keeps a lake it handed out: the location a
    /// check hands an [`Ahead`] or a [`Lower`]. None where it keeps none a
    /// check can name.
    fn location(&self, lake: &lakelands_api::LakeId) -> Option<lakelands_api::Location> {
        let _ = lake;
        None
    }

    /// How this harness says a lake's keys were left behind: the [`Leave`]
    /// a check of the act is given. A harness without one answers
    /// `unbound`.
    fn leaver(&self) -> Leave {
        Arc::new(|_, _, _| {
            Box::pin(async {
                let op = "keys_left_behind".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness builds a lake's projection ahead: the [`Ahead`] a
    /// check of an upgrade is given. A harness without one answers
    /// `unbound`.
    fn aheader(&self) -> Ahead {
        Arc::new(|_, _| {
            Box::pin(async {
                let op = "build_ahead".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness measures the bytes a lake's projection takes, as
    /// `lakelands_store::room_ahead` does: the [`Roomer`] a check of the
    /// meter is given. A harness without one answers `unbound`.
    fn roomer(&self) -> Roomer {
        Arc::new(|_, _| {
            Box::pin(async {
                let op = "room".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness reads the declarations at a lake's tip: the
    /// [`Tipper`] a check of that door is given. A harness without one
    /// answers `unbound`.
    fn tipper(&self) -> Tipper {
        Arc::new(|_, _| {
            Box::pin(async {
                let op = "declared_at_tip".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness reads a lake's log format before an open: the
    /// [`Formatted`] a check of the format is given. A harness without one
    /// answers `unbound`.
    fn formatter(&self) -> Formatted {
        Arc::new(|_, _, _| {
            let op = "lake_format".to_owned();
            Err(lakelands_api::Error::unbound(
                lakelands_api::error::Seam::Operation { op },
            ))
        })
    }

    /// How this harness opens a standby beside a lake it handed out: the
    /// [`Standby`] a check of a writer's failover is given. A harness
    /// without one answers `unbound`.
    fn standbyer(&self) -> Standby {
        Arc::new(|_, _, _, _| {
            Box::pin(async {
                let op = "standby".to_owned();
                let seam = lakelands_api::error::Seam::Operation { op };
                Err(lakelands_api::Error::unbound(seam))
            })
        })
    }

    /// How this harness judges a read of a lake declared but not live:
    /// the [`ReadDeclared`] a check of the read gate is given. A harness
    /// without one answers `unbound`.
    fn declared_reader(&self) -> ReadDeclared {
        |_, _, _| {
            let op = "may_read_declared".to_owned();
            Err(lakelands_api::Error::unbound(
                lakelands_api::error::Seam::Operation { op },
            ))
        }
    }

    /// How this harness marks a lake's projection as the release before
    /// laid it out: the [`Lower`] a check of an upgrade is given. A
    /// harness without one marks nothing.
    fn lowerer(&self) -> Lower {
        Arc::new(|_| false)
    }

    /// How many records the suite's large lake holds at its first size;
    /// it grows to four times this. [`LARGE_LAKE`] unless the engine's
    /// test asks for more, as a long run does.
    fn large_lake(&self) -> u32 {
        LARGE_LAKE
    }
}

/// The records of the suite's large lake at its first size, when the
/// harness does not name another: more than one page of the feed and of
/// an export at the default limits, small enough for every pull request.
pub const LARGE_LAKE: u32 = 2_000;

/// A count of the heap the process holds, kept by the engine's test
/// binary (its global allocator), so that the suite can measure what an
/// operation holds while it runs. The suite never installs an allocator.
pub trait Meter: Send + Sync {
    /// The bytes allocated and not yet freed, now.
    fn live(&self) -> u64;

    /// The most [`Meter::live`] has been since the last reset.
    fn peak(&self) -> u64;

    /// Start a new peak at what is live now.
    fn reset_peak(&self);
}

/// What the runner hands a check beside its lake: the harness's
/// [`Reopen`], the check's own directory under [`Harness::scratch`], and
/// the harness's [`Meter`] and large-lake size.
pub struct Given {
    /// How the harness opens the check's lake again.
    pub reopen: Reopen,
    /// How the harness opens the check's lake again with other limits.
    pub relimit: Relimit,
    /// A directory for the check alone; it may not exist yet.
    pub scratch: PathBuf,
    /// The harness's [`Meter`], if it has one.
    pub meter: Option<Arc<dyn Meter>>,
    /// The harness's [`Harness::large_lake`].
    pub large_lake: u32,
    /// The harness's name, for a check that reports figures.
    pub harness: String,
    /// How the harness imports an export as a lake of its engine.
    pub import: Import,
    /// How the harness imports an export through a position.
    pub import_through: ImportThrough,
    /// How the harness writes to a lake's log below the store and opens
    /// the lake again.
    pub continued: Continue,
    /// How the harness opens a twin of the check's lake.
    pub twin: Twin,
    /// How the harness opens the check's lake again through a wrapped
    /// engine.
    pub fault: Fault,
    /// Where the harness keeps the check's lake, if it can name it.
    pub location: Option<lakelands_api::Location>,
    /// How the harness builds a lake's projection ahead.
    pub ahead: Ahead,
    /// How the harness measures the bytes a lake's projection takes.
    pub room: Roomer,
    /// How the harness reads the declarations at a lake's tip.
    pub tip: Tipper,
    /// How the harness says a lake's keys were left behind.
    pub leave: Leave,
    /// How the harness marks a lake's projection one layout back.
    pub lower: Lower,
    /// How the harness opens a standby beside the check's lake.
    pub standby: Standby,
    /// How the harness reads a lake's log format before an open.
    pub format: Formatted,
    /// How the harness judges a read of a lake declared but not live.
    pub read_declared: ReadDeclared,
}

/// Whether a principal may read a type of the model given, declared but
/// not live, as `lakelands_store::may_read_declared` answers.
pub type ReadDeclared = fn(
    &lakelands_api::Principal,
    &lakelands_api::TypeName,
    &[lakelands_api::write::Declaration],
) -> lakelands_api::Result<()>;

/// Reads the log format of the lake named, in the harness's engine, before
/// an open, as `lakelands_store::lake_format` does: at the location given
/// where the lake was imported to one, else where the harness keeps it.
pub type Formatted = Arc<
    dyn Fn(
            lakelands_api::LakeId,
            Option<lakelands_api::Location>,
            Seams,
        ) -> lakelands_api::Result<Option<u64>>
        + Send
        + Sync,
>;

/// Opens a standby beside the lake named, with `seams` and the engine
/// [`Wrap`] makes of the harness's own, as `lakelands_store::standby`
/// does: it follows the lake's writer and tries the lease at every
/// interval given (076).
pub type Standby = Arc<
    dyn Fn(lakelands_api::LakeId, Seams, std::time::Duration, Wrap) -> StandbyFuture + Send + Sync,
>;

/// The future a [`Standby`] answers: the standby's store, and what its
/// tries come to.
pub type StandbyFuture =
    Pin<Box<dyn Future<Output = lakelands_api::Result<(Arc<dyn LakeStore>, Standing)>> + Send>>;

/// What a standby's tries come to: `Ok` once it holds the lease, or the
/// error of the try that failed, after which it tries no more.
pub type Standing = Pin<Box<dyn Future<Output = lakelands_api::Result<()>> + Send>>;

/// Says the keys of a lake at a location of the harness's engine that its
/// key store does not give were left behind, as the host does
/// (`lakelands_store::keys_left_behind`, 129).
pub type Leave = Arc<dyn Fn(lakelands_api::Location, Seams, Leaving) -> LeaveFuture + Send + Sync>;

/// The future a [`Leave`] answers: each source's listed versions and
/// keys apart.
pub type LeaveFuture = Pin<
    Box<
        dyn Future<
                Output = lakelands_api::Result<
                    Vec<(
                        lakelands_api::SourceId,
                        Vec<lakelands_api::id::KeyId>,
                        Vec<lakelands_api::id::KeyId>,
                    )>,
                >,
            > + Send
            + 'static,
    >,
>;

/// The options an [`ImportThrough`] is given
/// (`lakelands_store::ImportOptions`).
#[derive(Clone, Debug, Default)]
pub struct Importing {
    /// The position the log is restored through, or all of it.
    pub through: Option<lakelands_api::Position>,
    /// Who says the keys the export's sealed values need and the key
    /// store lacks were left behind (129), or nobody: they are refused.
    pub by: Option<lakelands_api::Principal>,
}

/// What a [`Leave`] is asked.
#[derive(Clone, Debug)]
pub struct Leaving {
    /// The source, or every source that sealed.
    pub source: Option<lakelands_api::SourceId>,
    /// Who says it.
    pub by: lakelands_api::Principal,
    /// Whether it only names what it would list.
    pub preflight: bool,
}

/// Builds the projection of the lake at a location of the harness's
/// engine ahead, beside the writer that holds it, as `lakelands
/// build-ahead` does (`lakelands_store::build_ahead`, 071). An engine
/// that keeps no scratch answers it `unbound`.
pub type Ahead = Arc<dyn Fn(lakelands_api::Location, Seams) -> AheadFuture + Send + Sync>;

/// Measures the bytes the projection of the lake at a location of the
/// harness's engine takes, without opening it
/// (`lakelands_store::room_ahead`).
pub type Roomer = Arc<dyn Fn(lakelands_api::Location, Seams) -> RoomFuture + Send + Sync>;

/// The future a [`Roomer`] answers.
pub type RoomFuture = Pin<Box<dyn Future<Output = lakelands_api::Result<u64>> + Send + 'static>>;

/// The future an [`Ahead`] answers.
pub type AheadFuture =
    Pin<Box<dyn Future<Output = lakelands_api::Result<BuiltAhead>> + Send + 'static>>;

/// Reads the declarations in force at the tip of the lake at a location of
/// the harness's engine, beside any writer
/// (`lakelands_store::declared_at_tip`).
pub type Tipper = Arc<dyn Fn(lakelands_api::Location, Seams) -> TipFuture + Send + Sync>;

/// The future a [`Tipper`] answers.
pub type TipFuture =
    Pin<Box<dyn Future<Output = lakelands_api::Result<DeclaredAtTip>> + Send + 'static>>;

/// What a [`Tipper`] read.
#[derive(Clone, Debug)]
pub struct DeclaredAtTip {
    /// The declarations in force at the tip.
    pub declared: Vec<lakelands_api::engine::Declared>,
    /// Where the projection stood, and the read went on from.
    pub from: Option<lakelands_api::Position>,
    /// The log's last event.
    pub through: Option<lakelands_api::Position>,
    /// The events the read went through.
    pub events: u64,
}

/// What an [`Ahead`] folded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltAhead {
    /// Where the build before it stopped, and it went on from.
    pub ahead: Option<lakelands_api::Position>,
    /// Where its scratch is folded through and marked.
    pub through: Option<lakelands_api::Position>,
    /// The events it folded.
    pub events: u64,
}

/// Marks the projection kept at a location of the harness's engine one
/// layout older than its own, as the release before laid it out, and
/// changes nothing it holds: what a writer's open after an upgrade
/// meets. False where the harness cannot.
pub type Lower = Arc<dyn Fn(&lakelands_api::Location) -> bool + Send + Sync>;

/// Closes a lake the harness opened and opens it again for writing with
/// `seams` and the harness's engine, as a host's next process opens it:
/// the same lake, a new writer.
pub type Reopen = Arc<dyn Fn(Arc<dyn LakeStore>, Seams) -> FreshLake<'static> + Send + Sync>;

/// Closes a lake the harness opened and opens it again for writing, as
/// [`Reopen`] does, through the engine [`Wrap`] makes of the harness's
/// own: a fault a check injects below the store, on every engine
/// (lakelands#1161). It is a seam of the suite, not of the store.
pub type Fault = Arc<dyn Fn(Arc<dyn LakeStore>, Seams, Wrap) -> FreshLake<'static> + Send + Sync>;

/// What a check makes of the harness's engine opener for a [`Fault`].
pub type Wrap = Arc<
    dyn Fn(
            Arc<dyn lakelands_api::engine::EngineOpener>,
        ) -> Arc<dyn lakelands_api::engine::EngineOpener>
        + Send
        + Sync,
>;

/// Closes a lake the harness opened and opens it again for writing, as
/// [`Reopen`] does, with its location's limits replaced by these.
pub type Relimit = Arc<
    dyn Fn(Arc<dyn LakeStore>, Seams, lakelands_api::location::Limits) -> FreshLake<'static>
        + Send
        + Sync,
>;

/// Open a brand-new lake of the harness's engine under the id named, in a
/// place of its own beside every lake that bears it: the twin a check of
/// the rights grid builds as it builds its own lake, so that the two
/// answer alike everything that does not differ between them
/// (lakelands#962). It is a seam of the suite, not of the store.
pub type Twin = Arc<dyn Fn(lakelands_api::LakeId, Seams) -> FreshLake<'static> + Send + Sync>;

/// Import the export in a directory as the lake named, of the harness's
/// engine: into a brand-new lake, or, given a store, into the lake that
/// store holds, which is closed first (an import must refuse it when it
/// holds events).
pub type Import = Arc<
    dyn Fn(PathBuf, lakelands_api::LakeId, Option<Arc<dyn LakeStore>>, Seams) -> ImportFuture
        + Send
        + Sync,
>;

/// [`Import`] with the import's options: the log through a position
/// only where one is given, and the keys listed as left behind only
/// where someone says so.
pub type ImportThrough = Arc<
    dyn Fn(
            PathBuf,
            lakelands_api::LakeId,
            Option<Arc<dyn LakeStore>>,
            Seams,
            Importing,
        ) -> ImportFuture
        + Send
        + Sync,
>;

/// Closes the lake a store holds, if one is given, appends lines to the
/// log of the lake named, through its engine's seam and below the store,
/// as another release's writer would, and opens the lake through the
/// store in the mode named. A harness makes it of [`continue_below`] and
/// [`below`].
pub type Continue = Arc<
    dyn Fn(
            Option<Arc<dyn LakeStore>>,
            lakelands_api::LakeId,
            Lines,
            lakelands_api::engine::OpenMode,
            Seams,
        ) -> ContinueFuture
        + Send
        + Sync,
>;

/// The lines a [`Continue`] appends, made from the log's tip and the
/// fence of the lease they are appended under; none, to append nothing.
/// Where the lake is not made yet they are its log from the start, and
/// the tip they are told means nothing.
/// With them, how many positions past the tip they leave the projection
/// is then committed through, as no fold leaves it: 0 leaves the
/// projection where it is.
pub type Lines = Box<
    dyn FnOnce(
            (lakelands_api::Position, lakelands_api::event::Digest),
            u64,
        ) -> (Vec<lakelands_api::engine::CanonicalEvent>, u64)
        + Send,
>;

/// The future a [`Continue`] answers.
pub type ContinueFuture =
    Pin<Box<dyn Future<Output = lakelands_api::Result<Continued>> + Send + 'static>>;

/// What a [`Continue`] found.
pub struct Continued {
    /// What the store's open answered.
    pub opened: lakelands_api::Result<Arc<dyn LakeStore>>,
    /// The lake below the store after the lines were appended, before
    /// that open.
    pub before: Below,
    /// The lake below the store after that open, where it was refused.
    pub after: Option<Below>,
}

/// What a lake says below the store: its log's tip, the position its
/// projection is folded through, and whether its lease is free.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Below {
    /// The log's tip.
    pub tip: Option<(lakelands_api::Position, lakelands_api::event::Digest)>,
    /// The position the projection is folded through.
    pub folded_through: Option<lakelands_api::Position>,
    /// Whether the lease could be taken, and was given back.
    pub lease_free: bool,
}

/// Reads a lake below the store, through its engine's seam: for a
/// harness's [`Continue`].
pub fn below(
    opener: &dyn lakelands_api::engine::EngineOpener,
    location: &lakelands_api::Location,
) -> lakelands_api::Result<Below> {
    let engine = opener.open(location, lakelands_api::engine::OpenMode::Write)?;
    let lease = engine.take_lease("the suite, below the store");
    if let Ok(lease) = &lease {
        engine.release_lease(lease)?;
    }
    Ok(Below {
        tip: engine.tip()?,
        folded_through: engine.projection().folded_through()?,
        lease_free: lease.is_ok(),
    })
}

/// Appends `lines` to a lake's log through its engine's seam, under a
/// lease taken for it and given back, commits the projection ahead of
/// the log where they ask it, and reads the lake [`below`]: for a
/// harness's [`Continue`].
pub fn continue_below(
    opener: &dyn lakelands_api::engine::EngineOpener,
    location: &lakelands_api::Location,
    lines: Lines,
) -> lakelands_api::Result<Below> {
    use lakelands_api::engine::OpenMode;
    let mode = match opener.log_ends(location)? {
        Some(_) => OpenMode::Write,
        None => OpenMode::Create,
    };
    let engine = opener.open(location, mode)?;
    let lease = engine.take_lease("another release")?;
    let start = (
        lakelands_api::Position::GENESIS,
        lakelands_api::event::Digest::zero(),
    );
    let (lines, ahead) = lines(engine.tip()?.unwrap_or(start), lease.fence);
    let appended = engine.append(&lease, &lines).and_then(|()| {
        let Some((tip, _)) = engine.tip()?.filter(|_| ahead > 0) else {
            return Ok(());
        };
        let projection = engine.projection();
        projection.begin()?;
        projection.commit(lakelands_api::Position(tip.0 + ahead))
    });
    engine.release_lease(&lease)?;
    drop(engine);
    appended?;
    below(opener, location)
}

/// The future an [`Import`] answers.
pub type ImportFuture =
    Pin<Box<dyn Future<Output = lakelands_api::Result<ImportedLake>> + Send + 'static>>;

/// A lake an [`Import`] made: opened read-only, so that nothing is
/// appended to it, and how to open that lake for writing. It has the name
/// of the lake it came from, so a [`Reopen`], which finds a lake by name,
/// would find that one; `writer` finds this one.
pub struct ImportedLake {
    /// The imported lake, opened read-only.
    pub store: Arc<dyn LakeStore>,
    /// Closes a handle onto the imported lake and opens it for writing.
    pub writer: Reopen,
    /// Where the harness keeps the imported lake.
    pub location: lakelands_api::Location,
}

/// The future [`Harness::fresh`] answers: a new, empty lake, or why none
/// could be opened.
pub type FreshLake<'a> =
    Pin<Box<dyn Future<Output = lakelands_api::Result<Arc<dyn LakeStore>>> + Send + 'a>>;

/// The lake a check is handed: its store, as the contract sees it.
pub type Store = Arc<dyn LakeStore>;

/// What a check, or a step of one, answers: it held, or why not.
pub type Held = Result<(), Failure>;

/// The future one check runs as.
pub type CheckFuture = Pin<Box<dyn Future<Output = Held> + Send>>;

/// One behaviour every engine must honour.
#[derive(Clone, Copy)]
pub struct Check {
    /// A sentence in snake_case stating what must hold.
    pub name: &'static str,
    /// Where the rule is stated, and why it matters, in one sentence.
    pub about: &'static str,
    /// The check itself, run against a fresh lake; a check that reopens
    /// its lake uses the harness's [`Reopen`], one that writes files its
    /// scratch directory, and the others ignore what they are [`Given`].
    pub run: fn(Arc<dyn LakeStore>, Given) -> CheckFuture,
    /// Whether its lake binds the suite's embedding backend; without it,
    /// the lake has none.
    pub embedding: bool,
}

impl fmt::Debug for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Check").field("name", &self.name).finish()
    }
}

/// Why a check failed, for the person who reads the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// What was done, what came back, and the rule it breaks.
    pub message: String,
}

impl Failure {
    /// A failure with this message.
    pub fn new(message: impl Into<String>) -> Failure {
        Failure {
            message: message.into(),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// What a run of the suite found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The harness the suite ran against.
    pub harness: String,
    /// The checks that passed, in registry order.
    pub passed: Vec<&'static str>,
    /// The checks that failed, in registry order, with why.
    pub failed: Vec<(&'static str, Failure)>,
    /// Every check run, in registry order, with what it asserted.
    pub tallies: Vec<(&'static str, Tally)>,
}

impl Report {
    /// Whether every check passed.
    pub fn is_green(&self) -> bool {
        self.failed.is_empty()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "conformance on `{}`: {} passed, {} failed",
            self.harness,
            self.passed.len(),
            self.failed.len()
        )?;
        for (name, failure) in &self.failed {
            writeln!(f, "  FAILED {name}: {failure}")?;
        }
        Ok(())
    }
}

/// What one check asserted while it ran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// The assertions evaluated, each time one was.
    pub evaluations: u64,
    /// The distinct places in the suite those assertions are written at.
    pub sites: usize,
}

/// What the check being run has asserted so far.
#[derive(Default)]
struct Counting {
    evaluations: u64,
    sites: HashSet<(&'static str, u32, u32)>,
}

thread_local! {
    static COUNTING: RefCell<Counting> = RefCell::default();
}

/// Counts one assertion of the check being run, at the place that wrote
/// it: `ensure!`, `is!`, `refused_as!` and [`Must`](fixture::Must) call it.
#[track_caller]
pub fn tally() {
    let at = std::panic::Location::caller();
    COUNTING.with_borrow_mut(|c| {
        c.evaluations += 1;
        c.sites.insert((at.file(), at.line(), at.column()));
    });
}

/// Runs `step` with `counting` as this thread's count, so that checks
/// polled in turn on one thread, or on several, never mix their counts.
fn counting<T>(counting: &mut Counting, step: impl FnOnce() -> T) -> T {
    let outer = COUNTING.replace(std::mem::take(counting));
    let out = step();
    *counting = COUNTING.replace(outer);
    out
}

impl Counting {
    fn tally(&self) -> Tally {
        Tally {
            evaluations: self.evaluations,
            sites: self.sites.len(),
        }
    }
}

/// Drives `fut` with a count of its own, answering what it asserted too.
async fn counted<F: Future>(fut: F) -> (F::Output, Tally) {
    let (mut count, mut fut) = (Counting::default(), std::pin::pin!(fut));
    let out = std::future::poll_fn(|cx| counting(&mut count, || fut.as_mut().poll(cx))).await;
    (out, count.tally())
}

/// Runs every registered check against fresh lakes from `harness`, in
/// registry order, and reports them all.
pub async fn run_all(harness: &dyn Harness) -> Report {
    run_checks(harness, checks::ALL).await
}

/// Runs the one registered check called `name`; `None` if there is none.
pub async fn run_one(harness: &dyn Harness, name: &str) -> Option<Result<(), Failure>> {
    let check = checks::ALL.iter().find(|c| c.name == name)?;
    Some(run_check(harness, check).await)
}

/// Runs `checks` in order, never stopping at a failure, and prints what
/// each asserted, one line per check (`tally <evaluations> <sites>
/// <check>`), for a change to the suite to compare before and after.
pub async fn run_checks<'a>(
    harness: &dyn Harness,
    checks: impl IntoIterator<Item = &'a Check>,
) -> Report {
    let mut report = Report {
        harness: harness.name().to_owned(),
        ..Report::default()
    };
    for check in checks {
        let (outcome, tally) = counted(run_check(harness, check)).await;
        println!("tally {} {} {}", tally.evaluations, tally.sites, check.name);
        report.tallies.push((check.name, tally));
        match outcome {
            Ok(()) => report.passed.push(check.name),
            Err(failure) => report.failed.push((check.name, failure)),
        }
    }
    report
}

/// Runs one check on a fresh lake. A harness that cannot open one, and a
/// check that panics, are failures of that check.
async fn run_check(harness: &dyn Harness, check: &Check) -> Result<(), Failure> {
    let seams = Seams {
        backings: backing::backings(),
        embed: check.embedding.then(backing::embedder),
        executors: backing::executors(),
        ..Seams::default()
    };
    let store = match caught(harness.fresh(seams)).await {
        Ok(Ok(store)) => store,
        Ok(Err(e)) => {
            return Err(Failure::new(format!(
                "the harness could not open a fresh lake: {e}"
            )));
        }
        Err(panic) => {
            return Err(Failure::new(format!(
                "the harness panicked opening a fresh lake: {panic}"
            )));
        }
    };
    fixture::default_limits(store.as_ref())?;
    let given = Given {
        reopen: harness.reopener(),
        relimit: harness.relimiter(),
        scratch: harness.scratch().join(check.name),
        meter: harness.meter(),
        large_lake: harness.large_lake(),
        harness: harness.name().to_owned(),
        import: harness.importer(),
        import_through: harness.importer_through(),
        continued: harness.continuer(),
        twin: harness.twinner(),
        fault: harness.faulter(),
        location: harness.location(store.lake()),
        ahead: harness.aheader(),
        room: harness.roomer(),
        tip: harness.tipper(),
        leave: harness.leaver(),
        lower: harness.lowerer(),
        standby: harness.standbyer(),
        read_declared: harness.declared_reader(),
        format: harness.formatter(),
    };
    match caught((check.run)(store, given)).await {
        Ok(outcome) => outcome,
        Err(panic) => Err(Failure::new(format!("the check panicked: {panic}"))),
    }
}

/// Drives `fut`, turning a panic while it is polled into an `Err` with
/// the panic's message.
async fn caught<F: Future>(fut: F) -> Result<F::Output, String> {
    let mut fut = std::pin::pin!(fut);
    std::future::poll_fn(move |cx| {
        match std::panic::catch_unwind(AssertUnwindSafe(|| fut.as_mut().poll(cx))) {
            Ok(Poll::Ready(out)) => Poll::Ready(Ok(out)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(payload) => Poll::Ready(Err(panic_message(payload.as_ref()))),
        }
    })
    .await
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic without a message".to_owned()
    }
}

/// The next item of a stream, or `None` when it has ended: how a check
/// drains the [`CommitStream`](lakelands_api::CommitStream) `ingest`
/// answers.
pub async fn next<S: Stream + Unpin + ?Sized>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

#[cfg(test)]
mod tests;
