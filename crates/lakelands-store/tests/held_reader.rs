//! A host's test holds a lake's readers the way a host reaches them:
//! `SqliteHolding` in `Seams.engines`, and `lakelands_store::open`.

use std::sync::Arc;
use std::time::Duration;

use lakelands_api::engine::OpenMode;
use lakelands_api::seam::Seams;
use lakelands_api::{LakeId, Location};
use lakelands_engine_sqlite::SqliteHolding;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_holds_two_readers_and_release_idle_closes_one() {
    let dir = std::env::temp_dir().join(format!("lakelands-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (lake, holding) = (LakeId::from("held"), Arc::new(SqliteHolding::default()));
    let seams = Seams {
        engines: vec![holding.clone()],
        ..Seams::default()
    };
    let location = Location::sqlite("held", &dir);
    let store = lakelands_store::open(location, seams, OpenMode::Create)
        .await
        .expect("the lake opens");
    let (a, b) = (holding.hold(&lake).unwrap(), holding.hold(&lake).unwrap());
    drop((a, b));
    // The seam guarantees the two held readers; the store's own read at
    // open may have opened one more, so the count is a floor.
    let open = holding.readers(&lake);
    assert!(open >= 2, "both held readers were open, got {open}");
    assert_eq!(store.release_idle(Duration::ZERO).await.unwrap(), open - 1);
    assert_eq!(holding.readers(&lake), 1, "an open lake keeps one");
    store.close().await.unwrap();
    assert_eq!(store.release_idle(Duration::ZERO).await.unwrap(), 1);
    assert_eq!(holding.readers(&lake), 0, "a closed lake keeps none");
    let _ = std::fs::remove_dir_all(&dir);
}
