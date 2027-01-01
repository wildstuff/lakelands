//! What a declaration costs on PostgreSQL when it recomputes a type's
//! derived fields: the time the `declare` holds the writer and the peak
//! memory of its append, at 100 000 live records, each on a fresh lake. For
//! one declaration: a function declared again, the type's own derived
//! expression declared again, the same with an expression that changes no
//! record, and a type with no derived field declared again. For several
//! (lakelands#523): a bundle of 50 changed functions of one type, a bundle
//! of two, a bundle of a function and the type that uses it, and a rebuild
//! of ten appends that each change a function. By hand, with
//! `LAKELANDS_TEST_PG_URL` set: `cargo test --release -p lakelands-engine-pg
//! --test recomputed -- --ignored --nocapture`.

mod common;

use std::sync::Arc;

use lakelands_api::LakeStore;
use lakelands_api::engine::OpenMode;
use lakelands_api::seam::Seams;
use lakelands_conformance::fixture::{RECOMPUTATIONS, Recompute};
use lakelands_engine_pg::PgOpener;
use peak_alloc::PeakAlloc;

#[global_allocator]
static HEAP: PeakAlloc = PeakAlloc;

/// How many records a cell loads: 100 000, or `LAKELANDS_TEST_RECORDS`.
fn records() -> u64 {
    let asked = std::env::var("LAKELANDS_TEST_RECORDS").ok();
    asked.and_then(|n| n.parse().ok()).unwrap_or(100_000)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "measures recomputations over 100 000 records; run by hand with --release"]
async fn recomputing_a_hundred_thousand_records() {
    let Some(url) = common::url_or_skip("the pg recomputation measurement") else {
        return;
    };
    let run = Recompute {
        engine: "pg",
        records: records(),
    };
    // All, or the one `LAKELANDS_TEST_CELLS` numbers from 0.
    let only = std::env::var("LAKELANDS_TEST_CELLS").ok();
    let only = only.and_then(|i| i.trim().parse::<usize>().ok());
    let chosen = |(i, c)| only.is_none_or(|o| o == i).then_some(c);
    for which in RECOMPUTATIONS.into_iter().enumerate().filter_map(chosen) {
        let schema = common::fresh_schema();
        let seams = Seams {
            engines: vec![Arc::new(PgOpener)],
            ..Seams::default()
        };
        let location = common::location(&url, "bills", &schema);
        let store: Arc<dyn LakeStore> = lakelands_store::open(location, seams, OpenMode::Create)
            .await
            .unwrap();
        run.run(store.as_ref(), which).await;
        store.close().await.unwrap();
        common::drop_schemas(&url);
    }
}
