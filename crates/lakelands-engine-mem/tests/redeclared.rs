//! A description alone walks no record on the memory engine. By hand:
//! `cargo test --release -p lakelands-engine-mem --test redeclared --
//! --ignored --nocapture`.

use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::seam::Seams;
use lakelands_api::{LakeStore, Location};
use lakelands_conformance::fixture::{Lake, redescribed};
use lakelands_engine_mem::MemoryOpener;

/// Under 5 ms at 10 000 and at 100 000 records, the larger within twice
/// the smaller.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "times declarations over 100 000 records; run by hand with --release"]
async fn a_description_alone_holds_the_writer_as_long_at_any_size() {
    let mut held = Vec::new();
    for n in [10_000, 100_000] {
        let seams = Seams {
            engines: vec![Arc::new(MemoryOpener::new())],
            ..Seams::default()
        };
        let location = Location::memory(format!("bills-{n}"));
        let store: Arc<dyn LakeStore> = lakelands_store::open(location, seams, OpenMode::Create)
            .await
            .unwrap();
        held.push(redescribed(&Lake::of(store.as_ref()), n).await.unwrap());
        println!("mem: {n} records, a description alone: {held:?}");
        store.close().await.unwrap();
    }
    let flat = held[1] <= held[0] * 2 && held.iter().all(|t| t.as_millis() < 5);
    assert!(flat, "a description alone held the writer {held:?}");
}
