//! The SQLite engine's `Disk` for the suite's flush checks (record 132):
//! a power cut puts back what each file held at its last flush, drops the
//! lease file, never flushed, and the projection or keeps it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lakelands_api::engine::{CanonicalEvent, EngineOpener, LakeEngine, OpenMode};
use lakelands_api::error::lock;
use lakelands_api::location::EngineConfig;
use lakelands_api::{Location, Result};
use lakelands_conformance::Wrap;
use lakelands_conformance::checks::{Disk, Power};

/// A watched lake: its directory, its projection's, a cut pending, flushes.
struct Watched(PathBuf, PathBuf, bool, u64);

/// The watched lakes, and what each file held when last flushed.
struct State(Vec<Watched>, BTreeMap<PathBuf, (u64, Option<Vec<u8>>)>);

static STATE: Mutex<State> = Mutex::new(State(Vec::new(), BTreeMap::new()));

pub fn install() {
    lakelands_engine_sqlite::on_flush(record);
    lakelands_conformance::checks::recording(Sqlite);
}

/// What `path` holds as a flush leaves it: a log file's length, another's bytes.
#[rustfmt::skip]
fn keep(path: &Path) -> (u64, Option<Vec<u8>>) {
    let len = std::fs::metadata(path).map_or(0, |m| m.len());
    let grows = path.extension().is_some_and(|e| e == "jsonl" || e == "idx");
    (len, (!grows).then(|| std::fs::read(path).unwrap_or_default()))
}

#[rustfmt::skip]
fn record(path: &Path) {
    let State(lakes, kept) = &mut *lock(&STATE);
    let Some(lake) = lakes.iter_mut().find(|l| path.starts_with(&l.0)) else { return };
    lake.3 += 1;
    if lake.2 {
        return;
    }
    if path.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            kept.entry(entry.path()).or_insert((0, None));
        }
    } else {
        kept.insert(path.to_owned(), keep(path));
    }
}

/// The log files of the lake in `dir`.
fn logs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let read = |s| std::fs::read_dir(dir.join(s)).into_iter().flatten();
    read("log").chain(read("index")).flatten().map(|e| e.path())
}

struct Sqlite;

#[rustfmt::skip]
impl Disk for Sqlite {
    fn watch(&self, at: &Location) -> Option<usize> {
        let EngineConfig::Sqlite { dir, projection_dir: beside, .. } = &at.engine else { return None };
        let State(lakes, kept) = &mut *lock(&STATE);
        kept.extend(logs(dir).map(|p| (p.clone(), keep(&p))));
        let beside = beside.clone().unwrap_or_else(|| dir.clone());
        lakes.push(Watched(dir.clone(), beside, false, 0));
        Some(lakes.len() - 1)
    }

    fn flushes(&self, lake: usize) -> u64 {
        lock(&STATE).0[lake].3
    }

    fn cut(&self, lake: usize, power: Power) -> Wrap {
        let Watched(dir, projection, frozen, _) = &mut lock(&STATE).0[lake];
        let (dir, projection) = (dir.clone(), projection.clone());
        *frozen = power != Power::Clean;
        let files = ["projection.db", "projection.db-wal", "projection.db-shm"].map(|name| {
            let path = projection.join(name);
            let kept = power == Power::LostBesideFold && name != "projection.db-shm";
            (path.clone(), kept.then(|| std::fs::read(&path).ok()).flatten())
        });
        Arc::new(move |inner| {
            let (dir, files) = (dir.clone(), files.clone());
            let act: Act = Box::new(move || strike(lake, &dir, &files, power));
            Arc::new(Cut(inner, Mutex::new(Some(act)))) as Arc<dyn EngineOpener>
        })
    }
}

type Act = Box<dyn FnOnce() + Send>;

/// An opener that makes the cut before its first call.
struct Cut(Arc<dyn EngineOpener>, Mutex<Option<Act>>);

/// What the cut leaves on the disk: the lease and every log file as
/// last flushed, and the projection's files as `files` hold them.
#[rustfmt::skip]
fn strike(lake: usize, dir: &Path, files: &[(PathBuf, Option<Vec<u8>>)], power: Power) {
    let State(lakes, kept) = &mut *lock(&STATE);
    let lease = dir.join("lease");
    if power == Power::Clean {
        kept.insert(lease.clone(), keep(&lease));
        return;
    }
    for path in logs(dir).chain([lease]) {
        let _ = match kept.get(&path) {
            None => std::fs::remove_file(&path),
            Some((len, None)) => std::fs::File::options().write(true).open(&path).and_then(|f| f.set_len(*len)),
            Some((_, Some(bytes))) => std::fs::write(&path, bytes),
        };
    }
    for (path, bytes) in files {
        let _ = match bytes {
            Some(bytes) => std::fs::write(path, bytes),
            None => std::fs::remove_file(path),
        };
    }
    lakes[lake].2 = false;
}

impl Cut {
    fn now(&self) -> &dyn EngineOpener {
        if let Some(act) = lock(&self.1).take() {
            act();
        }
        self.0.as_ref()
    }
}

#[rustfmt::skip]
impl EngineOpener for Cut {
    fn name(&self) -> &str { self.0.name() }
    fn log_ends(&self, at: &Location) -> Result<Option<(CanonicalEvent, CanonicalEvent)>> { self.now().log_ends(at) }
    fn room(&self, at: &Location) -> Result<u64> { self.now().room(at) }
    fn open_scratch(&self, at: &Location) -> Result<Box<dyn LakeEngine>> { self.now().open_scratch(at) }
    fn open(&self, at: &Location, mode: OpenMode) -> Result<Box<dyn LakeEngine>> { self.now().open(at, mode) }
}
