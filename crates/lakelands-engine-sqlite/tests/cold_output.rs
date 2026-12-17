//! An embedding output that leaves the projection, and the layout that
//! holds it (lakelands#2137, lakelands#2138;
//! `docs/decisions/040-maintenance-never-changes-an-answer.md`).
//!
//! The suite holds that every read answers alike before and after a
//! compact; what a compact does to the rows is this engine's own measure,
//! held here: a value no head vector came from leaves `outputs.data`, a
//! value the log cannot give back is pinned, and a projection laid out
//! before the vector bytes is rebuilt into the layout that has them.

use std::path::PathBuf;
use std::sync::Arc;

use lakelands_api::engine::{Compact, OpenMode};
use lakelands_api::seam::Seams;
use lakelands_api::{LakeStore, Location, Result};
use lakelands_conformance::backing::{EMBED_MODEL, embedder};
use lakelands_conformance::fixture::{Lake, embedding, field, type_decl};
use lakelands_engine_sqlite::SqliteOpener;
use serde_json::json;

/// The last layout whose `outputs.data` was JSON text.
const BEFORE_BYTES: i64 = 12;

async fn open(location: &Location, mode: OpenMode) -> Result<Arc<dyn LakeStore>> {
    let seams = Seams {
        engines: vec![Arc::new(SqliteOpener)],
        embed: Some(embedder()),
        ..Seams::default()
    };
    lakelands_store::open(location.clone(), seams, mode).await
}

fn dir(name: &str) -> PathBuf {
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A lake whose `note.vec` embeds `title`; `n1` is written, then
/// overwritten, so no head vector comes from the first title's output.
async fn superseded(location: &Location) -> Arc<dyn LakeStore> {
    let store = open(location, OpenMode::Create).await.unwrap();
    let l = Lake::of(store.as_ref());
    let fields = vec![
        field("title", lakelands_api::ontology::StorageKind::Text),
        embedding("vec", 2, &["title"], EMBED_MODEL),
    ];
    l.declare(type_decl("note", fields)).await.unwrap();
    l.upsert("note", "n1", json!({"title": "Old"}))
        .await
        .unwrap();
    l.upsert("note", "n1", json!({"title": "New"}))
        .await
        .unwrap();
    store
}

/// `(state, data is NULL, data is a blob)` of every `embed:` output row.
fn rows(dir: &std::path::Path) -> Vec<(String, bool, bool)> {
    let db = rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let mut q = db
        .prepare(
            "SELECT CAST(state AS TEXT), data IS NULL, typeof(data) = 'blob' FROM outputs \
             WHERE seam LIKE 'embed:%' ORDER BY since",
        )
        .unwrap();
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_output_no_head_vector_came_from_loses_its_data_and_the_head_one_keeps_it() {
    let dir = dir("cold-output");
    let location = Location::sqlite("cold", &dir);
    let store = superseded(&location).await;
    store.close().await.unwrap();
    drop(store);
    let before = rows(&dir);
    assert!(
        before.len() == 2 && before.iter().all(|r| r.0.is_empty() && r.2),
        "each embedding output is a blob in the layout: {before:?}"
    );
    let engine =
        lakelands_api::engine::EngineOpener::open(&SqliteOpener, &location, OpenMode::Write)
            .unwrap();
    let step = engine
        .projection()
        .compact_step(Compact::Outputs(8))
        .unwrap();
    drop(engine);
    let after = rows(&dir);
    assert!(
        after.iter().filter(|r| r.1).count() == 1 && after.iter().filter(|r| r.2).count() == 1,
        "one output no head vector came from has no data and the other keeps its blob: {after:?} ({step:?})"
    );
    assert!(
        after.iter().all(|r| r.0.is_empty()),
        "a dropped row stays, in the state a read answers from the log: {after:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_output_the_log_cannot_give_back_is_pinned_and_keeps_its_data() {
    let dir = dir("cold-pinned");
    let location = Location::sqlite("pinned", &dir);
    let store = superseded(&location).await;
    store.close().await.unwrap();
    drop(store);
    // The older output as a row whose log event holds no value in the
    // clear (what a sealed or `output_at`-only event is to the step): moved
    // to the position of a write, the read from the log gives nothing.
    let db = rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let moved = db
        .execute(
            "UPDATE outputs SET since = (SELECT MIN(since) FROM outputs WHERE seam LIKE 'embed:%') - 1 \
             WHERE seam LIKE 'embed:%' AND since = (SELECT MIN(since) FROM outputs WHERE seam LIKE 'embed:%')",
            [],
        )
        .unwrap();
    drop(db);
    assert_eq!(moved, 1);
    let engine =
        lakelands_api::engine::EngineOpener::open(&SqliteOpener, &location, OpenMode::Write)
            .unwrap();
    let step = engine
        .projection()
        .compact_step(Compact::Outputs(8))
        .unwrap();
    drop(engine);
    let after = rows(&dir);
    assert!(
        after.len() == 2 && after.iter().all(|r| !r.1),
        "no row lost its data: the head vector's output is held and the other is pinned: {after:?} ({step:?})"
    );
    assert_eq!(
        after.iter().filter(|r| r.0 == "=").count(),
        1,
        "the row whose log event gives no value is pinned, once: {after:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projection_laid_out_with_json_outputs_is_rebuilt_into_the_vector_bytes() {
    let dir = dir("cold-layout");
    let location = Location::sqlite("layout", &dir);
    let store = superseded(&location).await;
    store.close().await.unwrap();
    drop(store);
    let db = rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let back = format!("UPDATE meta SET v = {BEFORE_BYTES} WHERE k = 'layout'");
    db.execute(&back, []).unwrap();
    drop(db);
    let store = open(&location, OpenMode::Write).await.unwrap();
    let why = store.rebuilt_at_open();
    assert!(
        why.as_ref()
            .is_some_and(|w| w.contains(&format!("layout {BEFORE_BYTES}"))),
        "the writer's open of layout {BEFORE_BYTES} rebuilds it: {why:?}"
    );
    store.close().await.unwrap();
    drop(store);
    let again = rows(&dir);
    assert!(
        again.len() == 2 && again.iter().all(|r| r.2),
        "the rebuilt projection holds each embedding output as bytes: {again:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
