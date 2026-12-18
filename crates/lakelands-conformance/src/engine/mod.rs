//! The engine-seam checks: what every engine promises through
//! [`LakeEngine`], checked on the seam itself.
//!
//! The suite in the parent module checks meaning through a lake's doors;
//! it reaches an engine only through the store. These checks reach the
//! engine directly, for promises the store relies on and cannot see
//! through its doors: that the bytes of an event come back unchanged,
//! that a stale or held lease is refused, that a dropped writer gives its
//! lease up, that a read-only handle never writes, that an append is whole
//! or nothing, that a view at a position reads the states then, and that
//! edges are derived the same way on every engine.
//!
//! # Running them
//!
//! An engine's test implements [`EngineHarness`], which opens a brand-new,
//! empty lake for every check and reopens one as another process would,
//! and calls [`run_engine_checks`]; the
//! [`Report`] lists every pass and every failure. The seam is synchronous,
//! so the checks are too. The run never stops at the first failure, and a
//! check that panics is reported as failed.
//!
//! # Adding a check
//!
//! A check is one `fn(&dyn LakeEngine) -> Held` whose name is a sentence
//! in snake_case stating what must hold, turned into an [`EngineCheck`]
//! constant by one `engine_check!` line in the file of its subject, and
//! one line in [`ENGINE_CHECKS`]. Nothing else registers a check. The
//! constant's doc is its `about`, so the line takes no `///` of its own.

use std::fmt;
use std::panic::AssertUnwindSafe;

use lakelands_api::engine::{CanonicalEvent, LakeEngine, Lease, OpenMode};
use lakelands_api::event::{Digest, EventId, SegmentDigest};
use lakelands_api::id::LakeId;
use lakelands_api::id::Position;
use serde_json::{Value, json};

use super::{Counting, Failure, Held, Report, counting, panic_message};

/// Turns a check function into an [`EngineCheck`] constant whose `name`
/// is the function's own name and whose doc is its `about`.
/// A check marked `reopening` also gets the harness, to open more
/// handles onto the same lake.
macro_rules! engine_check {
    ($konst:ident = reopening $run:ident, $about:expr) => {
        #[doc = $about]
        pub const $konst: $crate::engine::EngineCheck = $crate::engine::EngineCheck {
            name: stringify!($run),
            about: $about,
            run: $run,
        };
    };
    ($konst:ident = $run:ident, $about:expr) => {
        #[doc = $about]
        pub const $konst: $crate::engine::EngineCheck = $crate::engine::EngineCheck {
            name: stringify!($run),
            about: $about,
            run: |engine, _| $run(engine),
        };
    };
}

pub mod log;
pub mod order_index;
pub mod projection;
pub mod reads;
pub mod rebuild;
pub mod relook;

/// Opens lakes for the engine checks: one engine, as its test configures
/// it.
pub trait EngineHarness: Send + Sync {
    /// The engine's name, as the report shows it.
    fn name(&self) -> &str;

    /// A brand-new, empty lake, opened for writing. Every check gets its
    /// own, so no check sees another's events or states.
    fn fresh(&self) -> lakelands_api::Result<Box<dyn LakeEngine>>;

    /// Another handle onto the lake `lake` names, opened in `mode`, as a
    /// second process would open it.
    fn reopen(&self, lake: &LakeId, mode: OpenMode) -> lakelands_api::Result<Box<dyn LakeEngine>>;

    /// Leave the projection of the lake `lake` names as a build of
    /// another layout would: marked with `layout`, or with none, as one
    /// made before projections were marked, and its table `routes` holding
    /// one column `x` and none of this build's. `false` for an engine
    /// whose projection lives only as long as its handles, which no other
    /// build opens. A mark that cannot be made panics.
    fn mark_layout(&self, _lake: &LakeId, _layout: Option<u64>) -> bool {
        false
    }

    /// Leave the projection of the lake `lake` names as a writer that keeps
    /// no chosen field (a binary before them) would after folding one more
    /// commit: every row of the order index holding one sort key, as rows
    /// its fold left behind, and the position folded through and every
    /// `sorted.<type>` mark moved on by one. `false` for an engine whose
    /// projection no other build opens.
    fn fold_as_before(&self, _lake: &LakeId) -> bool {
        false
    }

    /// Leave the projection of the lake `lake` names as a writer that keeps
    /// no chosen field would after rebuilding it through the same position:
    /// its order index emptied and every mark kept. `false` for an engine
    /// whose rebuild drops its marks with its tables, or whose projection no
    /// other build opens.
    fn rebuild_as_before(&self, _lake: &LakeId) -> bool {
        false
    }

    /// Leave the projection of the lake `lake` names as a build that keeps
    /// no text statistics left it: with `behind`, as one folding a commit
    /// past them would, their mark one position behind the one folded
    /// through and their counts no longer the head's (each doubled, the
    /// lengths gone); without, as one before them made it, their tables and
    /// their mark gone. `false` for an engine whose projection no other
    /// build opens.
    fn stale_text_stats(&self, _lake: &LakeId, _behind: bool) -> bool {
        false
    }

    /// Leave the lease of the lake `lake` names as a writer that took it
    /// over would, with a greater fence and another holder, while the
    /// handle that held it keeps its lock, as one whose lock was lost
    /// without its knowing. `false` for an engine where a second handle's
    /// release and take do that.
    fn lose_lease(&self, _lake: &LakeId) -> bool {
        false
    }

    /// Leave the lake `lake` names with no record of its lease, as a store
    /// cleared beside the holder would, while the handle that held it keeps
    /// its lock. `false` for an engine where a second handle's release does
    /// that.
    fn forget_lease(&self, _lake: &LakeId) -> bool {
        false
    }

    /// A handle onto the scratch beside the projection of the lake `lake`
    /// names, as `EngineOpener::open_scratch` opens it in a second process;
    /// unbound, as this default answers, for an engine that keeps none.
    fn scratch(&self, _lake: &LakeId) -> lakelands_api::Result<Box<dyn LakeEngine>> {
        Err(lakelands_api::Error::unbound(
            lakelands_api::error::Seam::Operation {
                op: "open_scratch".to_owned(),
            },
        ))
    }

    /// Leave the scratch of the lake `lake` names, marked built and opened
    /// by no handle, marked with a hash the log does not hold at its mark,
    /// as a scratch of a lake whose log was replaced would be. `false` for
    /// an engine that keeps no scratch.
    fn forge_scratch_mark(&self, _lake: &LakeId) -> bool {
        false
    }
}

/// One promise of the engine seam.
#[derive(Clone, Copy)]
pub struct EngineCheck {
    /// A sentence in snake_case stating what must hold.
    pub name: &'static str,
    /// Where the rule is stated, and why it matters, in one sentence.
    pub about: &'static str,
    /// The check itself, run against a fresh lake; the harness reopens it.
    pub run: fn(&dyn LakeEngine, &dyn EngineHarness) -> Held,
}

impl fmt::Debug for EngineCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EngineCheck")
            .field("name", &self.name)
            .finish()
    }
}

/// Every engine-seam check, in the order they run.
pub const ENGINE_CHECKS: &[EngineCheck] = &[
    log::BYTES_UNCHANGED,
    log::STALE_LEASE,
    log::HELD_LEASE,
    log::RENEWED_IN_PLACE,
    log::RENEWAL_WITHOUT_RECORD,
    log::GREATER_FENCE,
    log::WHOLE_OR_NOTHING,
    log::SEGMENT_DIGEST,
    log::FRAMED_UNCHANGED,
    log::FRAME_HELD_WHOLE,
    log::BLOCK_DIGEST_OVER_RESTORED_EVENTS,
    log::BLOCK_CHANGED_IS_A_BREAK,
    log::RELEASE_STALE,
    log::READ_BOUNDS,
    log::FENCE_AT_ZERO,
    log::IMPORT_KEEPS_FENCES,
    log::IMPORT_ONLY_INTO_IMPORTED,
    log::SEALS,
    log::SEAL_OR_NOTHING,
    log::OPENING,
    log::READ_ONLY_OPEN,
    log::DROPPED_WRITER,
    log::HELD_LEASE_BESIDE_A_FOLD,
    log::READ_ONLY_HANDLE,
    log::LEASE_FREE,
    log::UNLEASED_HANDLE,
    projection::VIEW_AT_A_POSITION,
    projection::PAST_THE_FOLD,
    projection::ROLLBACK,
    projection::EDGES_IN_OUT_BOTH,
    projection::EDGES_OF_MANY_KEYS,
    projection::GET_MANY,
    projection::MUCH_WRITTEN_KEY,
    projection::HEAD_ONLY_NAME,
    projection::ORDER_ENTRY,
    projection::WITHDRAWAL_IS_A_DECLARATION,
    projection::RETIRED_SETTING_POSITION,
    projection::EDGES_TO_RETIRED,
    projection::EDGES_FOLLOW_THE_LATEST_STATE,
    projection::COMMIT_INVALID,
    projection::OPEN_TRANSACTION,
    projection::VIEW_KEEPS_POSITION,
    projection::SAME_POSITION,
    projection::THINNED_TABLES,
    projection::A_KEYS_STATES,
    projection::PUT_BEFORE_A_LATER_STATE,
    projection::VECTOR_PUT_BEFORE_A_LATER_STATE,
    projection::PUTS_IN_ONE_TRANSACTION,
    projection::CLEAR,
    projection::OTHER_LAYOUT,
    rebuild::BUILT_BESIDE,
    rebuild::KEPT_SCRATCH,
    reads::MIXED_KINDS,
    reads::AFTER_AND_LIMIT,
    reads::KEY_BATCHES,
    reads::REPLACED,
    reads::PROPOSALS_PAGED,
    reads::KEPT_NAME,
    reads::KEPT_RANGE,
    reads::TEXT_PAGE,
    reads::FIELD_ORDER_WALK,
    reads::SETTINGS_ORDERED,
    reads::SORTED_PAGE,
    reads::CHOSEN_ORDER,
    reads::CHOSEN_LEFT_BEHIND,
    reads::SERIES_STARTED,
    reads::SERIES_READS_ITS_WINDOW,
    reads::SERIES_NO_VALUE_LAST,
    reads::SERIES_IN_MERGES,
    reads::SERIES_PAIR_WITHOUT_ORDER_INDEX,
    reads::SORTED_PAGE_PINNED,
    reads::FILTER_AS_EVALUATOR,
    reads::EQUAL_IS_IDENTITY,
    reads::EQUAL_ANY_IS_EACH,
    reads::FLAGS_AND_VALID_AT,
    reads::COUNT_IS_THE_SCAN,
    reads::UNVECTORED_READS_NO_ROW,
    reads::UNVECTORED_NAMES_THE_RECORD,
    reads::ROWS_WALKED_COUNTED,
    reads::WINDOW_READS_ITS_ROWS,
    reads::WINDOW_WALKS_THE_SMALLER_SIDE,
    reads::WINDOW_ADMITS_LIKE_A_PAGE,
    reads::WINDOW_KEEPS_KEY_ORDER,
    reads::WINDOW_HOLDS_WHAT_IS_ADMITTED,
    reads::WINDOW_TAKES_ONE_RANK,
    reads::WINDOW_SKIPS_NO_VALUE,
    reads::NUMBER_LOOKUP_READS_ITS_HOLDERS,
    reads::NUMBER_LOOKUP_ONE_TOKEN,
    reads::NUMBER_OUTSIDE_THE_SETTING,
    reads::LEXICAL_HITS,
    reads::LEXICAL_BEYOND_ASCII,
    reads::RANKED_ONE_STATE,
    reads::LEXICAL_NAMED_FIELDS,
    reads::LEXICAL_WEIGHTED,
    reads::CHANGED_ROWS,
    reads::MANY_PUTS,
    reads::LEXICAL_REDECLARED_MID_FOLD,
    reads::STATS_COUNTED_AT_OPEN,
    reads::NEAREST_BY_COSINE,
    reads::ZERO_AND_WRONG_LENGTH,
    reads::PUT_AND_REMOVE,
    reads::PUT_OVER_A_STATE,
    reads::EARLIER_STATES,
    reads::LATER_OUTPUT_HOLDS,
    reads::FIRST_APPLIED,
    reads::APPLIED_AFTER_CLEAR,
    reads::ROUTES,
    reads::SOURCE_ROUTES,
    reads::PROPOSALS,
    reads::LINK_EDGES,
    reads::EDGES_READ_WHAT_THEY_REACH,
    log::APPENDED_OUTLIVES_ITS_HANDLE,
];

/// Runs every engine check against fresh lakes from `harness`, in
/// registry order, and reports them all.
pub fn run_engine_checks(harness: &dyn EngineHarness) -> Report {
    let mut report = Report {
        harness: harness.name().to_owned(),
        ..Report::default()
    };
    for check in ENGINE_CHECKS {
        let mut count = Counting::default();
        let outcome = counting(&mut count, || run_engine_check(harness, check));
        report.tallies.push((check.name, count.tally()));
        match outcome {
            Ok(()) => report.passed.push(check.name),
            Err(failure) => report.failed.push((check.name, failure)),
        }
    }
    report
}

/// Runs one engine check on a fresh lake. A harness that cannot open
/// one, and a check that panics, are failures of that check.
pub fn run_engine_check(harness: &dyn EngineHarness, check: &EngineCheck) -> Held {
    let engine = match std::panic::catch_unwind(AssertUnwindSafe(|| harness.fresh())) {
        Ok(Ok(engine)) => engine,
        Ok(Err(e)) => {
            return Err(Failure::new(format!(
                "the harness could not open a fresh lake: {e}"
            )));
        }
        Err(panic) => {
            return Err(Failure::new(format!(
                "the harness panicked opening a fresh lake: {}",
                panic_message(panic.as_ref())
            )));
        }
    };
    match std::panic::catch_unwind(AssertUnwindSafe(|| (check.run)(engine.as_ref(), harness))) {
        Ok(outcome) => outcome,
        Err(panic) => Err(Failure::new(format!(
            "the check panicked: {}",
            panic_message(panic.as_ref())
        ))),
    }
}

/// One event whose canonical bytes are those of `body` with the envelope
/// members the engine checks, hashed as the log hashes events. Its line
/// holds its id, as every event's line does.
pub fn event(position: u64, prev: &Digest, fence: u64, body: Value) -> CanonicalEvent {
    event_of(position, &format!("{position:032x}"), prev, fence, body)
}

/// [`event`] with the id `id`.
pub fn event_of(position: u64, id: &str, prev: &Digest, fence: u64, body: Value) -> CanonicalEvent {
    let preimage = json!({
        "position": position,
        "id": id,
        "prev": prev.0,
        "fence": fence,
        "body": body,
    });
    let hash = Digest(lakelands_core::canonical::sha256_hex(&preimage));
    let mut whole = preimage;
    whole["hash"] = Value::String(hash.0.clone());
    CanonicalEvent {
        position: Position(position),
        id: EventId(id.to_owned()),
        prev: prev.clone(),
        hash,
        fence,
        bytes: lakelands_core::canonical::to_vec(&whole),
        frame: None,
    }
}

/// `n` chained events from position `start`, following `prev`, under
/// `lease`.
pub fn chain(start: u64, n: u64, prev: &Digest, lease: &Lease) -> Vec<CanonicalEvent> {
    let mut prev = prev.clone();
    (start..start + n)
        .map(|p| {
            // Position 0 is written before any lease exists, under fence 0.
            let fence = if p == 0 { 0 } else { lease.fence };
            let e = event(p, &prev, fence, json!({"kind": "note", "n": p}));
            prev = e.hash.clone();
            e
        })
        .collect()
}

/// Seal the active segment under `lease` and begin the next with `first`,
/// entering as an append's events do.
pub fn seal(
    engine: &dyn LakeEngine,
    lease: &Lease,
    first: &[CanonicalEvent],
) -> lakelands_api::Result<Option<SegmentDigest>> {
    engine.seal_segment(lease, false, &mut |_| Ok(first.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Broken;

    impl EngineHarness for Broken {
        fn name(&self) -> &str {
            "broken"
        }

        fn fresh(&self) -> lakelands_api::Result<Box<dyn LakeEngine>> {
            let lake = "broken".to_owned();
            Err(lakelands_api::Error::unavailable(
                lakelands_api::error::Situation::NoLake { lake, schema: None },
            ))
        }

        fn reopen(&self, _: &LakeId, _: OpenMode) -> lakelands_api::Result<Box<dyn LakeEngine>> {
            self.fresh()
        }
    }

    struct Panics;

    impl EngineHarness for Panics {
        fn name(&self) -> &str {
            "panics"
        }

        fn fresh(&self) -> lakelands_api::Result<Box<dyn LakeEngine>> {
            panic!("opening panicked on purpose")
        }

        fn reopen(&self, _: &LakeId, _: OpenMode) -> lakelands_api::Result<Box<dyn LakeEngine>> {
            self.fresh()
        }
    }

    #[test]
    fn every_check_is_reported_when_no_lake_opens() {
        let report = run_engine_checks(&Broken);
        assert_eq!(report.harness, "broken");
        assert!(report.passed.is_empty());
        assert_eq!(report.failed.len(), ENGINE_CHECKS.len());
        assert!(report.failed[0].1.message.contains("no lake `broken`"));
    }

    #[test]
    fn a_panicking_harness_fails_each_check_without_stopping_the_run() {
        let report = run_engine_checks(&Panics);
        assert_eq!(report.failed.len(), ENGINE_CHECKS.len());
        assert!(report.failed[0].1.message.contains("on purpose"));
    }

    #[test]
    fn check_names_are_unique_sentences() {
        let mut names: Vec<_> = ENGINE_CHECKS.iter().map(|c| c.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ENGINE_CHECKS.len());
        assert!(names.iter().all(|n| n.contains('_') && !n.is_empty()));
    }

    #[test]
    fn events_chain_by_their_hashes() {
        let lease = Lease {
            fence: 3,
            holder: "h".into(),
        };
        let events = chain(0, 3, &Digest::zero(), &lease);
        assert_eq!(events[0].prev, Digest::zero());
        assert_eq!(events[1].prev, events[0].hash);
        assert_eq!(events[2].prev, events[1].hash);
        assert_eq!(events[0].fence, 0, "position 0 is written before any lease");
        assert!(events[1..].iter().all(|e| e.fence == 3));
    }
}
