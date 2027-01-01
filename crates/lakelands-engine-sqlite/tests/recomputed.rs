//! What a declaration costs on SQLite when it recomputes a type's derived
//! fields: the time the `declare` holds the writer and the peak memory of
//! its append, at 100 000 live records, each on a fresh lake. For one
//! declaration: a function declared again, the type's own derived
//! expression declared again, the same with an expression that changes no
//! record, and a type with no derived field declared again. For several
//! (lakelands#523): a bundle of 50 changed functions of one type, a bundle
//! of two, a bundle of a function and the type that uses it, and a rebuild
//! of ten appends that each change a function. And a rebuild of a log of
//! embedded writes, which holds no call for them (lakelands#604). And
//! one declaration of another description, which walks no record, at
//! 10 000 and at 100 000 records (lakelands#2229). By hand: `cargo test
//! --release -p lakelands-engine-sqlite --test recomputed -- --ignored
//! --nocapture`.

use std::sync::Arc;

use lakelands_api::LakeStore;
use lakelands_api::engine::OpenMode;
use lakelands_api::ontology::StorageKind::{Number, Text};
use lakelands_api::seam::Seams;
use lakelands_conformance::backing::embedder_as;
use lakelands_conformance::fixture::{
    Lake, RECOMPUTATIONS, Recomputation, Recompute, embedding, read_billed, redescribed,
    source_record, sourced, type_decl,
};
use lakelands_engine_sqlite::SqliteOpener;
use peak_alloc::PeakAlloc;
use serde_json::json;

#[global_allocator]
static HEAP: PeakAlloc = PeakAlloc;

/// How many records a cell loads: 100 000, or `LAKELANDS_TEST_RECORDS`.
fn records() -> u64 {
    let asked = std::env::var("LAKELANDS_TEST_RECORDS").ok();
    asked.and_then(|n| n.parse().ok()).unwrap_or(100_000)
}

/// The cell of lakelands#2196: a thousand appends, each the type declared
/// again with only its description changed, and then a rebuild, which is
/// what is measured.
async fn described(store: &dyn LakeStore, run: Recompute) {
    let l = Lake::of(store);
    let bill = run.loaded(&l, 1).await;
    for i in 0..1_000 {
        let mut again = bill.clone();
        again.description = Some(format!("described {i}"));
        l.declare(again).await.unwrap();
    }
    run.measured(
        "a rebuild of 1 000 description-only declarations",
        store.rebuild(),
    )
    .await
    .unwrap();
    read_billed(&l, 1, ("6", "6")).await;
}

/// The cell of lakelands#604: a record whose text of 1 000 bytes is
/// embedded, written once for each record a window of 1 000 at a time, its
/// embeddings made; then a rebuild, which reads them from the log and
/// holds no call.
async fn embedded(store: &dyn LakeStore, run: Recompute) {
    let l = Lake::of(store);
    let fields = vec![
        sourced("n", Number),
        sourced("body", Text),
        embedding("v", 8, &["body"], "m"),
    ];
    l.declare(type_decl("note", fields)).await.unwrap();
    let memo = "a memo of some length, as a note's is; ".repeat(26);
    let body = |i: u64| format!("{i:08} {memo}");
    for from in (0..run.records).step_by(1_000) {
        let window = (from..(from + 1_000).min(run.records)).map(|i| {
            let fields = json!({"n": i, "body": &body(i)[..1_000]});
            source_record("note", &format!("n{i:08}"), fields)
        });
        l.ingest("load", window.collect()).await.unwrap();
    }
    let rebuilt = store.rebuild();
    run.measured("a rebuild of embedded writes", rebuilt)
        .await
        .unwrap();
    let read = l.read("note", "n00000007").await.unwrap();
    assert!(read.fields.contains_key("v"), "the embedding is read back");
}

/// A cell: one every engine measures, or one only SQLite does.
#[derive(Clone, Copy)]
enum Cell {
    Shared(Recomputation),
    Described,
    Embedded,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measures recomputations over 100 000 records; run by hand with --release"]
async fn recomputing_a_hundred_thousand_records() {
    let run = Recompute {
        engine: "sqlite",
        records: records(),
    };
    let own = [Cell::Described, Cell::Embedded];
    let cells = RECOMPUTATIONS.map(Cell::Shared).into_iter().chain(own);
    // All, or the one `LAKELANDS_TEST_CELLS` numbers from 0.
    let only = std::env::var("LAKELANDS_TEST_CELLS").ok();
    let only = only.and_then(|i| i.trim().parse::<usize>().ok());
    let chosen = |(i, c)| only.is_none_or(|o| o == i).then_some(c);
    for which in cells.enumerate().filter_map(chosen) {
        let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("recomputed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let seams = Seams {
            engines: vec![Arc::new(SqliteOpener)],
            embed: Some(embedder_as("m", 8)),
            ..Seams::default()
        };
        let location = lakelands_api::Location::sqlite("bills", &dir);
        let store: Arc<dyn LakeStore> = lakelands_store::open(location, seams, OpenMode::Create)
            .await
            .unwrap();
        match which {
            Cell::Shared(shared) => run.run(store.as_ref(), shared).await,
            Cell::Described => described(store.as_ref(), run).await,
            Cell::Embedded => embedded(store.as_ref(), run).await,
        }
        store.close().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A description moves no index: under 5 ms at 10 000 and at 100 000
/// records, the larger within twice the smaller.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "times declarations over 100 000 records; run by hand with --release"]
async fn a_description_alone_holds_the_writer_as_long_at_any_size() {
    let mut held = Vec::new();
    for n in [10_000, 100_000] {
        let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("redescribed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let seams = Seams {
            engines: vec![Arc::new(SqliteOpener)],
            ..Seams::default()
        };
        let location = lakelands_api::Location::sqlite("bills", &dir);
        let store: Arc<dyn LakeStore> = lakelands_store::open(location, seams, OpenMode::Create)
            .await
            .unwrap();
        let time = redescribed(&Lake::of(store.as_ref()), n).await;
        held.push(time.unwrap());
        println!("sqlite: {n} records, a description alone: {held:?}");
        store.close().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
    let flat = held[1] <= held[0] * 2 && held.iter().all(|t| t.as_millis() < 5);
    assert!(flat, "a description alone held the writer {held:?}");
}
