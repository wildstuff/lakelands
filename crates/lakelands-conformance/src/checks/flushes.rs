//! An append flushes the disk once, and a clean open flushes nothing
//! (`docs/decisions/132-an-append-flushes-the-disk-once-and-a-clean-open-flushes-nothing.md`).
//!
//! A harness whose engine keeps its log in files installs a [`Disk`] with
//! [`recording`]. The checks assert its flush counts and what reads back
//! after a reopen as a power cut leaves it, and name no file; the SQLite
//! engine's is `crates/lakelands-engine-sqlite/tests/conformance/disk.rs`.
//! Without a `Disk` every check holds.

use std::sync::OnceLock;

use lakelands_api::{Location, Result};

use crate::Wrap;
use crate::fixture::type_of;
use crate::prelude::*;

check!(
    SURVIVES_A_POWER_CUT = a_returned_append_survives_a_power_cut,
    "132: a record whose upsert returned reads back after a power cut that drops every byte not flushed, its index lines among them",
    given
);
check!(
    FENCE_PAST_A_ROLLED_BACK_LEASE = a_lease_rolled_back_still_takes_a_fence_past_the_log,
    "132: a lease file rolled back to an older record, or gone, still yields a fence greater than every fence in the log",
    given
);
check!(
    CLEAN_OPEN_SKIPS_THE_SETTLE = a_clean_open_flushes_nothing_and_a_rolled_back_end_settles,
    "132: an open after a clean release at the exact end flushes nothing; one whose lease records a shorter end, or none, settles and flushes",
    given
);
check!(
    CLEAN_CLOSE_SKIPS_THE_FLUSH = a_close_that_wrote_nothing_flushes_nothing,
    "lakelands#2255 and 132: closing a reopened lake that wrote nothing flushes nothing, the mirror of a clean open, and the next open settles nothing",
    given
);
check!(
    LOST_LEASE_TAKEN = a_lost_lease_taken_is_flushed_before_a_seal_and_fenced_past,
    "132: a `lease_taken` lost in a power cut before its flush, its fold kept, leaves the log without it and the next fence past the log's; a seal before any append flushes it first",
    given
);
check!(
    ONE_FLUSH_PER_APPEND = an_append_flushes_the_disk_once,
    "132: an append flushes the disk once",
    given
);
check!(
    PLANTED_LEASE_TAKEN = a_lone_append_naming_lease_taken_flushes_once,
    "132: a lone append whose bytes name `lease_taken` but which does not open a lease flushes once",
    given
);

/// What a harness whose engine keeps its log in files lends the checks.
pub trait Disk: Send + Sync {
    /// Watches the lake at `at`; `None` where its log is not in files.
    fn watch(&self, at: &Location) -> Option<usize>;
    /// The flushes the watched lake has cost so far.
    fn flushes(&self, lake: usize) -> u64;
    /// What opens the lake again, as `power` leaves it.
    fn cut(&self, lake: usize, power: Power) -> Wrap;
}

/// What a reopening leaves of the disk: nothing lost, or only what was
/// flushed, the projection dropped or as it stood.
#[rustfmt::skip]
#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Power { Clean, Lost, LostBesideFold }

static DISK: OnceLock<Box<dyn Disk>> = OnceLock::new();

/// Installs the harness's [`Disk`]; without one, every check holds.
pub fn recording(disk: impl Disk + 'static) {
    let _ = DISK.set(Box::new(disk));
}

fn flushes(lake: usize) -> u64 {
    DISK.get().map_or(0, |d| d.flushes(lake))
}

/// The lake in `given`, watched; None where nothing records.
fn watch(given: &Given) -> Option<usize> {
    DISK.get()?.watch(given.location.as_ref()?)
}

/// Opens the lake again, as `power` leaves it.
async fn cut(store: Store, given: &Given, lake: usize, power: Power) -> Result<Store, Failure> {
    let wrap = DISK.get().map(|d| d.cut(lake, power));
    let wrap = wrap.expect("a lake is watched only through a disk");
    let opened = (given.fault)(store, Seams::default(), wrap).await;
    opened.doing("opening the lake again, after a cut or not")
}

/// The fences the lake's log holds, in order.
async fn fences(store: &dyn LakeStore) -> Result<Vec<u64>, Failure> {
    Ok((log_events(store).await?.into_iter())
        .filter_map(|e| match e.body {
            EventBody::LeaseTaken { fence, .. } => Some(fence),
            _ => None,
        })
        .collect())
}

/// A lake with one note, watched.
async fn noted(store: &Store, given: &Given) -> Result<Option<usize>, Failure> {
    let lake = Lake::of(store.as_ref());
    lake.declare(type_of("note", &[("text", StorageKind::Text)]))
        .await?;
    note(store, "n1", "one").await?;
    Ok(watch(given))
}

/// Upserts the note `id` holding `text`.
async fn note(store: &Store, id: &str, text: &str) -> Result<(), Failure> {
    let lake = Lake::of(store.as_ref());
    lake.upsert("note", id, json!({ "text": text })).await?;
    Ok(())
}

async fn a_returned_append_survives_a_power_cut(store: Store, given: Given) -> Held {
    let Some(lake) = noted(&store, &given).await? else {
        return Ok(());
    };
    note(&store, "n2", "two").await?;
    let store = cut(store, &given, lake, Power::Lost).await?;
    Lake::of(store.as_ref()).read("note", "n2").await?;
    Ok(())
}

/// The flushes of a clean open and of an open over its lease rolled back
/// after one more append, with the fences before and after the second.
type Rolled = (u64, u64, Vec<u64>, Vec<u64>);
async fn rolled_back(store: Store, given: &Given) -> Result<Option<Rolled>, Failure> {
    let Some(lake) = noted(&store, given).await? else {
        return Ok(None);
    };
    let from = flushes(lake);
    let store = cut(store, given, lake, Power::Clean).await?;
    let clean = flushes(lake) - from;
    note(&store, "n2", "two").await?;
    let before = fences(store.as_ref()).await?;
    let from = flushes(lake);
    let store = cut(store, given, lake, Power::Lost).await?;
    let settled = flushes(lake) - from;
    let after = fences(store.as_ref()).await?;
    Ok(Some((clean, settled, before, after)))
}

async fn a_close_that_wrote_nothing_flushes_nothing(store: Store, given: Given) -> Held {
    let Some(lake) = noted(&store, &given).await? else {
        return Ok(());
    };
    let store = cut(store, &given, lake, Power::Clean).await?;
    let from = flushes(lake);
    let store = cut(store, &given, lake, Power::Clean).await?;
    let closed = flushes(lake) - from;
    ensure!(
        closed == 0,
        "closing a lake that wrote nothing, and opening it again, flushed {closed} times"
    );
    Lake::of(store.as_ref()).read("note", "n1").await?;
    Ok(())
}

async fn a_lease_rolled_back_still_takes_a_fence_past_the_log(store: Store, given: Given) -> Held {
    let Some((.., before, after)) = rolled_back(store, &given).await? else {
        return Ok(());
    };
    let (last, top) = (after.last().copied(), before.iter().max().copied());
    ensure!(
        after.len() == before.len() + 1 && last > top,
        "the fence taken over a rolled-back lease is {last:?}, the log held {before:?}"
    );
    Ok(())
}

async fn a_clean_open_flushes_nothing_and_a_rolled_back_end_settles(
    store: Store,
    given: Given,
) -> Held {
    let Some((clean, settled, ..)) = rolled_back(store, &given).await? else {
        return Ok(());
    };
    ensure!(
        clean == 0 && settled > 0,
        "a clean open flushed {clean} times, one over a shorter end {settled}"
    );
    Ok(())
}

async fn a_lost_lease_taken_is_flushed_before_a_seal_and_fenced_past(
    store: Store,
    given: Given,
) -> Held {
    let Some(lake) = noted(&store, &given).await? else {
        return Ok(());
    };
    let store = (given.reopen)(store, Seams::default())
        .await
        .doing("opening again")?;
    let lost = fences(store.as_ref()).await?;
    let store = cut(store, &given, lake, Power::LostBesideFold).await?;
    let after = fences(store.as_ref()).await?;
    ensure!(
        after.len() == lost.len()
            && after[..after.len() - 1] == lost[..lost.len() - 1]
            && after.last() > after.iter().rev().nth(1),
        "a lease_taken lost in a power cut: the log held {lost:?}, holds {after:?} after it"
    );
    for i in 0..4 {
        let text = format!("{i}").repeat(300 << 10);
        note(&store, &format!("s{i}"), &text).await?;
    }
    let mut bound = limits();
    bound.seal_after_bytes = 1;
    let store = (given.relimit)(store, Seams::default(), bound)
        .await
        .doing("opening to seal")?;
    let taken = fences(store.as_ref()).await?;
    let store = cut(store, &given, lake, Power::Lost).await?;
    let kept = fences(store.as_ref()).await?;
    let sealed = (log_events(store.as_ref()).await?.iter())
        .any(|e| matches!(e.body, EventBody::Checkpoint { .. }));
    ensure!(
        !sealed || kept.starts_with(&taken),
        "a seal at the open left its lease_taken unflushed: {taken:?} before the cut, {kept:?} after"
    );
    Ok(())
}

async fn an_append_flushes_the_disk_once(store: Store, given: Given) -> Held {
    let Some(lake) = noted(&store, &given).await? else {
        return Ok(());
    };
    let from = flushes(lake);
    note(&store, "n2", "two").await?;
    let append = flushes(lake) - from;
    ensure!(append == 1, "an append flushed {append} times, not once");
    Ok(())
}

async fn a_lone_append_naming_lease_taken_flushes_once(store: Store, given: Given) -> Held {
    let Some(lake) = noted(&store, &given).await? else {
        return Ok(());
    };
    let from = flushes(lake);
    note(&store, "n2", "lease_taken").await?;
    let append = flushes(lake) - from;
    ensure!(
        append == 1,
        "an append naming `lease_taken` flushed {append} times, not once"
    );
    Ok(())
}
