//! An append flushes the disk once, and a clean open flushes nothing
//! (`docs/decisions/132-an-append-flushes-the-disk-once-and-a-clean-open-flushes-nothing.md`).
//!
//! A harness whose engine keeps its log in files installs [`recording`]
//! as the engine's flush hook. The hook counts each flush and keeps what
//! the flushed file then held; a power cut puts back only that, drops the
//! lease file, which is never flushed, and the projection, rebuilt from
//! the log, or keeps it as a journal that reached the disk would, and
//! opens the lake again. Without
//! the hook, or on an engine without a log in files, every check holds.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use lakelands_api::engine::{CanonicalEvent, EngineOpener, LakeEngine, OpenMode};
use lakelands_api::error::lock;
use lakelands_api::location::EngineConfig;
use lakelands_api::{Location, Result};

use crate::Wrap;
use crate::fixture::type_of;
use crate::prelude::*;

check!(
    SURVIVES_A_POWER_CUT = a_returned_append_survives_a_power_cut,
    "132: a record whose upsert returned reads back after a power cut that drops every byte not flushed",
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
    LOST_LEASE_TAKEN = a_lost_lease_taken_is_flushed_before_a_seal_and_fenced_past,
    "132: a `lease_taken` lost in a power cut before its flush, its fold kept, leaves the log without it and the next fence past the log's; a seal before any append flushes it first",
    given
);
check!(
    ONE_FLUSH_PAIR_PER_APPEND = an_append_flushes_its_segment_and_index_once,
    "132: an append flushes its segment and its index once each, one after the other",
    given
);

/// What the flush hook has seen, for each lake a check watches.
#[derive(Default)]
struct Disk {
    watched: Vec<PathBuf>,
    frozen: Vec<PathBuf>,
    kept: HashMap<PathBuf, (u64, Option<Vec<u8>>)>,
    flushes: HashMap<PathBuf, u64>,
}

static DISK: Mutex<Option<Disk>> = Mutex::new(None);

/// Installs the recorder as an engine's flush hook, such as
/// `lakelands_engine_sqlite::on_flush`.
pub fn recording(hook: fn(fn(&Path))) {
    lock(&DISK).get_or_insert_with(Disk::default);
    hook(record);
}

/// What `path` holds as a flush leaves it: a log file's length, another's bytes.
fn keep(path: &Path) -> (u64, Option<Vec<u8>>) {
    let len = std::fs::metadata(path).map_or(0, |m| m.len());
    let grows = path.extension().is_some_and(|e| e == "jsonl" || e == "idx");
    let bytes = (!grows).then(|| std::fs::read(path).unwrap_or_default());
    (len, bytes)
}

fn record(path: &Path) {
    let mut disk = lock(&DISK);
    let Some(disk) = disk.as_mut() else { return };
    let Some(dir) = disk.watched.iter().find(|d| path.starts_with(d)).cloned() else {
        return;
    };
    *disk.flushes.entry(dir.clone()).or_default() += 1;
    if disk.frozen.contains(&dir) {
        return;
    }
    if path.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            disk.kept.entry(entry.path()).or_insert((0, None));
        }
    } else {
        disk.kept.insert(path.to_owned(), keep(path));
    }
}

/// The log files of the lake in `dir`.
fn logs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let read = |s| std::fs::read_dir(dir.join(s)).into_iter().flatten();
    read("log").chain(read("index")).flatten().map(|e| e.path())
}

/// The lake's directory and its projection's, watched from now on with
/// what its log holds taken as flushed; None where nothing records.
fn watch(given: &Given) -> Option<(PathBuf, PathBuf)> {
    let engine = given.location.as_ref().map(|l| &l.engine);
    let Some(EngineConfig::Sqlite {
        dir,
        projection_dir: beside,
        ..
    }) = engine
    else {
        return None;
    };
    let mut disk = lock(&DISK);
    let disk = disk.as_mut()?;
    disk.kept.extend(logs(dir).map(|p| (p.clone(), keep(&p))));
    disk.watched.push(dir.clone());
    Some((dir.clone(), beside.clone().unwrap_or_else(|| dir.clone())))
}

fn flushes(dir: &Path) -> u64 {
    lock(&DISK)
        .as_ref()
        .and_then(|d| d.flushes.get(dir).copied())
        .unwrap_or(0)
}

/// A plain reopen (`None`), or a power cut that keeps the projection
/// (`Some(true)`) or drops it.
type Power = Option<bool>;

/// Opens the lake again; with `power`, as a power cut at this moment
/// leaves it (the projection as it stands now, before the close), else
/// keeping the lease file as the close left it.
async fn cut(
    store: Store,
    given: &Given,
    dirs: &(PathBuf, PathBuf),
    power: Power,
) -> Result<Store> {
    let (dir, projection) = dirs.clone();
    let files = ["projection.db", "projection.db-wal", "projection.db-shm"].map(|name| {
        let path = projection.join(name);
        let kept = power == Some(true) && name != "projection.db-shm";
        let bytes = kept.then(|| std::fs::read(&path).ok()).flatten();
        (path, bytes)
    });
    if power.is_some()
        && let Some(d) = lock(&DISK).as_mut()
    {
        d.frozen.push(dir.clone());
    }
    let wrap: Wrap = Arc::new(move |inner| {
        let (dir, files, done) = (dir.clone(), files.clone(), AtomicBool::new(false));
        let cut = Cut {
            inner,
            dir,
            files,
            power,
            done,
        };
        Arc::new(cut) as Arc<dyn EngineOpener>
    });
    (given.fault)(store, Seams::default(), wrap).await
}

struct Cut {
    inner: Arc<dyn EngineOpener>,
    dir: PathBuf,
    files: [(PathBuf, Option<Vec<u8>>); 3],
    power: Power,
    done: AtomicBool,
}

impl Cut {
    fn now(&self) -> &dyn EngineOpener {
        if self.done.swap(true, Ordering::SeqCst) {
            return self.inner.as_ref();
        }
        let mut disk = lock(&DISK);
        let Some(disk) = disk.as_mut() else {
            return self.inner.as_ref();
        };
        let lease = self.dir.join("lease");
        if self.power.is_none() {
            disk.kept.insert(lease.clone(), keep(&lease));
            return self.inner.as_ref();
        }
        for path in logs(&self.dir).chain([lease]) {
            let _ = match disk.kept.get(&path) {
                None => std::fs::remove_file(&path),
                Some((len, None)) => std::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .and_then(|f| f.set_len(*len)),
                Some((_, Some(bytes))) => std::fs::write(&path, bytes),
            };
        }
        for (path, bytes) in &self.files {
            let _ = match bytes {
                Some(bytes) => std::fs::write(path, bytes),
                None => std::fs::remove_file(path),
            };
        }
        disk.frozen.retain(|d| *d != self.dir);
        self.inner.as_ref()
    }
}

impl EngineOpener for Cut {
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn log_ends(&self, at: &Location) -> Result<Option<(CanonicalEvent, CanonicalEvent)>> {
        self.now().log_ends(at)
    }
    fn room(&self, at: &Location) -> Result<u64> {
        self.now().room(at)
    }
    fn open_scratch(&self, at: &Location) -> Result<Box<dyn LakeEngine>> {
        self.now().open_scratch(at)
    }
    fn open(&self, at: &Location, mode: OpenMode) -> Result<Box<dyn LakeEngine>> {
        self.now().open(at, mode)
    }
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

/// A lake with one note, its directories watched.
async fn noted(store: &Store, given: &Given) -> Result<Option<(PathBuf, PathBuf)>, Failure> {
    let lake = Lake::of(store.as_ref());
    lake.declare(type_of("note", &[("text", StorageKind::Text)]))
        .await?;
    lake.upsert("note", "n1", json!({ "text": "one" })).await?;
    Ok(watch(given))
}

async fn a_returned_append_survives_a_power_cut(store: Store, given: Given) -> Held {
    let Some(dirs) = noted(&store, &given).await? else {
        return Ok(());
    };
    Lake::of(store.as_ref())
        .upsert("note", "n2", json!({ "text": "two" }))
        .await?;
    let store = cut(store, &given, &dirs, Some(false))
        .await
        .doing("opening after a power cut")?;
    Lake::of(store.as_ref()).read("note", "n2").await?;
    Ok(())
}

/// The flushes of a clean open and of an open over its lease rolled back
/// after one more append, with the fences before and after the second.
type Rolled = (u64, u64, Vec<u64>, Vec<u64>);
async fn rolled_back(store: Store, given: &Given) -> Result<Option<Rolled>, Failure> {
    let Some(dirs) = noted(&store, given).await? else {
        return Ok(None);
    };
    let from = flushes(&dirs.0);
    let store = cut(store, given, &dirs, None)
        .await
        .doing("opening the lake again")?;
    let clean = flushes(&dirs.0) - from;
    Lake::of(store.as_ref())
        .upsert("note", "n2", json!({ "text": "two" }))
        .await?;
    let before = fences(store.as_ref()).await?;
    let from = flushes(&dirs.0);
    let store = cut(store, given, &dirs, Some(false))
        .await
        .doing("opening after a power cut")?;
    let settled = flushes(&dirs.0) - from;
    let after = fences(store.as_ref()).await?;
    Ok(Some((clean, settled, before, after)))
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
    let Some(dirs) = noted(&store, &given).await? else {
        return Ok(());
    };
    let store = (given.reopen)(store, Seams::default())
        .await
        .doing("opening again")?;
    let lost = fences(store.as_ref()).await?;
    let store = cut(store, &given, &dirs, Some(true))
        .await
        .doing("opening after a power cut")?;
    let after = fences(store.as_ref()).await?;
    ensure!(
        after.len() == lost.len()
            && after[..after.len() - 1] == lost[..lost.len() - 1]
            && after.last() > after.iter().rev().nth(1),
        "a lease_taken lost in a power cut: the log held {lost:?}, holds {after:?} after it"
    );
    for i in 0..4 {
        let text = format!("{i}").repeat(300 << 10);
        Lake::of(store.as_ref())
            .upsert("note", &format!("s{i}"), json!({ "text": text }))
            .await?;
    }
    let bound = Limits {
        seal_after_bytes: 1,
        ..limits()
    };
    let store = (given.relimit)(store, Seams::default(), bound)
        .await
        .doing("opening to seal")?;
    let taken = fences(store.as_ref()).await?;
    let store = cut(store, &given, &dirs, Some(false))
        .await
        .doing("opening after a power cut")?;
    let kept = fences(store.as_ref()).await?;
    let sealed = (log_events(store.as_ref()).await?.iter())
        .any(|e| matches!(e.body, EventBody::Checkpoint { .. }));
    ensure!(
        !sealed || kept.starts_with(&taken),
        "a seal at the open left its lease_taken unflushed: {taken:?} before the cut, {kept:?} after"
    );
    Ok(())
}

async fn an_append_flushes_its_segment_and_index_once(store: Store, given: Given) -> Held {
    let Some(dirs) = noted(&store, &given).await? else {
        return Ok(());
    };
    let from = flushes(&dirs.0);
    Lake::of(store.as_ref())
        .upsert("note", "n2", json!({ "text": "two" }))
        .await?;
    let append = flushes(&dirs.0) - from;
    ensure!(
        append == 2,
        "an append flushed {append} times, not its segment and index once each"
    );
    Ok(())
}
