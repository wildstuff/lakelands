//! The reopen bench: a lake of 10 000 records, 10 000 tail events appended
//! after its last checkpoint, closed, and opened again for a rebuild, which
//! folds the whole log to a readable lake. The bar is two minutes.
//!
//! ```sh
//! cargo run --release -p lakelands-store --example reopen_bench -- DIR [RUNS] [RECORDS] [TAIL]
//! ```
//!
//! `DIR` is a scratch directory (it is emptied first); `RUNS` is three by
//! default, `RECORDS` and `TAIL` 10 000. Each run builds its own lake on the
//! memory engine and on SQLite. The phases are the open, as a caller times
//! it, and, from the meter the lake is given, the time spent in folds and in
//! commits within it; then a first read, to show the lake is readable.
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_api::ontology::StorageKind;
use lakelands_api::seam::{Count, Level, Meter, Metered, Seams, Spread};
use lakelands_api::{LakeStore, Location};
use lakelands_conformance::fixture::{Lake, source_record, sourced, type_decl};
use lakelands_engine_mem::MemoryOpener;
use lakelands_engine_sqlite::SqliteOpener;
use serde_json::json;

const BAR: Duration = Duration::from_secs(120);

/// Sums of the folds and commits of the open, in microseconds.
#[derive(Default)]
struct Tally {
    fold_us: AtomicU64,
    folds: AtomicU64,
    commit_us: AtomicU64,
    commits: AtomicU64,
    events: AtomicU64,
}

impl Meter for Tally {
    fn count(&self, _: Metered<'_>, n: Count, by: u64) {
        if n == Count::Events {
            self.events.fetch_add(by, Ordering::Relaxed);
        }
    }
    fn level(&self, _: Metered<'_>, _: Level, _: u64) {}
    fn observe(&self, _: Metered<'_>, n: Spread, v: u64) {
        let (us, k) = match n {
            Spread::Fold => (&self.fold_us, &self.folds),
            Spread::Commit => (&self.commit_us, &self.commits),
            _ => return,
        };
        us.fetch_add(v, Ordering::Relaxed);
        k.fetch_add(1, Ordering::Relaxed);
    }
}

fn seams(engine: Arc<dyn EngineOpener>, meter: Option<Arc<Tally>>) -> Seams {
    Seams {
        engines: vec![engine],
        meter: meter.map(|m| m as Arc<dyn Meter>),
        ..Seams::default()
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

async fn feed(store: &Arc<dyn LakeStore>, n: usize, round: &str) {
    let l = Lake::of(store.as_ref());
    for from in (0..n).step_by(1000) {
        let recs = (from..(from + 1000).min(n))
            .map(|i| {
                let key = format!("k{i}");
                source_record(
                    "item",
                    &key,
                    json!({"id": key, "name": format!("{round} {i}"), "n": i}),
                )
            })
            .collect();
        l.ingest("bench", recs).await.expect("ingested");
    }
}

struct Run {
    open: Duration,
    read: Duration,
    tally: Arc<Tally>,
    log: u64,
}

async fn run(sqlite: bool, root: &std::path::Path, i: usize, records: usize, tail: usize) -> Run {
    let name = format!("lake{i}");
    let dir = root.join(&name);
    let mem = Arc::new(MemoryOpener::new());
    let engine: Arc<dyn EngineOpener> = if sqlite {
        std::fs::create_dir_all(&dir).unwrap();
        Arc::new(SqliteOpener)
    } else {
        mem
    };
    let loc = || {
        if sqlite {
            Location::sqlite(name.as_str(), dir.clone())
        } else {
            Location::memory(name.as_str())
        }
    };
    let s = lakelands_store::open(loc(), seams(engine.clone(), None), OpenMode::Create)
        .await
        .expect("create");
    let l = Lake::of(s.as_ref());
    let mut item = type_decl(
        "item",
        vec![
            sourced("id", StorageKind::Text),
            sourced("name", StorageKind::Text),
            sourced("n", StorageKind::Number),
        ],
    );
    item.key = vec!["id".into()];
    l.declare(item).await.expect("declared");
    feed(&s, records, "first").await;
    s.checkpoint().await.expect("checkpoint");
    feed(&s, tail, "tail").await;
    let log = s.head().await.expect("head").0;
    s.close().await.unwrap();

    let tally = Arc::new(Tally::default());
    let began = Instant::now();
    let s = lakelands_store::open(
        loc(),
        seams(engine.clone(), Some(tally.clone())),
        OpenMode::Rebuild,
    )
    .await
    .expect("rebuild open");
    let open = began.elapsed();
    let began = Instant::now();
    let l = Lake::of(s.as_ref());
    let r = l
        .read("item", &format!("k{}", records - 1))
        .await
        .expect("read");
    drop(r);
    let read = began.elapsed();
    s.close().await.unwrap();
    Run {
        open,
        read,
        tally,
        log,
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let mut a = std::env::args().skip(1);
    let root = PathBuf::from(
        a.next()
            .expect("usage: reopen_bench DIR [RUNS] [RECORDS] [TAIL]"),
    );
    let mut num = |d: usize| a.next().map_or(d, |n| n.parse().expect("a number"));
    let (runs, records, tail) = (num(3), num(10_000), num(10_000));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    println!(
        "{records} records + {tail} tail events past the last checkpoint; bar {} s",
        BAR.as_secs()
    );
    for (tag, sqlite) in [("memory", false), ("sqlite", true)] {
        for i in 0..runs {
            let r = run(sqlite, &root.join(tag), i, records, tail).await;
            println!(
                "{tag} run {i}: log {} events; reopen {:.0} ms ({}) of which fold {:.0} ms in {}, commit {:.0} ms in {}; first read {:.1} ms",
                r.log,
                ms(r.open),
                if r.open < BAR {
                    "under the bar"
                } else {
                    "OVER THE BAR"
                },
                r.tally.fold_us.load(Ordering::Relaxed) as f64 / 1e3,
                r.tally.folds.load(Ordering::Relaxed),
                r.tally.commit_us.load(Ordering::Relaxed) as f64 / 1e3,
                r.tally.commits.load(Ordering::Relaxed),
                ms(r.read),
            );
        }
    }
}
