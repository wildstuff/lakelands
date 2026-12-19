//! An embedding output that leaves the projection, and the layout that
//! holds it (lakelands#2137, lakelands#2138;
//! `docs/decisions/040-maintenance-never-changes-an-answer.md`).
//!
//! The suite holds that every read answers alike before and after a
//! compact; what a compact does to the rows is this engine's own measure,
//! held here: after the operator's compact a value no head vector came
//! from has no `outputs.data`, the head vector's output keeps its bytes,
//! and a projection laid out before the vector bytes is rebuilt into the
//! layout that has them.

mod common;

use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::ontology::StorageKind::Text;
use lakelands_api::{LakeStore, Location};
use lakelands_conformance::backing::{EMBED_MODEL, embedder};
use lakelands_conformance::fixture::{Lake, embedding, field, type_decl};
use serde_json::json;

async fn open(location: &Location, mode: OpenMode) -> lakelands_api::Result<Arc<dyn LakeStore>> {
    let seams = lakelands_api::seam::Seams {
        embed: Some(embedder()),
        ..common::seams()
    };
    lakelands_store::open(location.clone(), seams, mode).await
}

/// The first column of the first row `statement` answers.
fn one(url: &str, statement: &str) -> i64 {
    let mut client = postgres::Client::connect(url, postgres::NoTls).unwrap();
    client.query_one(statement, &[]).unwrap().get(0)
}

/// A lake whose `note.vec` embeds `title`; `n1` is written, then
/// overwritten, so no head vector comes from the first title's output.
async fn superseded(location: &Location) -> Arc<dyn LakeStore> {
    let store = open(location, OpenMode::Create).await.unwrap();
    let l = Lake::of(store.as_ref());
    let fields = vec![
        field("title", Text),
        embedding("vec", 2, &["title"], EMBED_MODEL),
    ];
    l.declare(type_decl("note", fields)).await.unwrap();
    for title in ["Old", "New"] {
        l.upsert("note", "n1", json!({"title": title}))
            .await
            .unwrap();
    }
    store
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_compact_drops_the_data_of_an_output_no_head_vector_came_from() {
    let Some(url) = common::url_or_skip("cold output") else {
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "cold", &schema);
    let store = superseded(&location).await;
    let count = |filter: &str| {
        format!("SELECT count(*) FROM \"{schema}\".outputs WHERE seam LIKE 'embed:%' AND {filter}")
    };
    let (rows, bytes) = tokio::task::block_in_place(|| {
        (
            one(&url, &count("state = ''")),
            one(&url, &count("state = '' AND data IS NOT NULL")),
        )
    });
    assert_eq!((rows, bytes), (2, 2), "each embedding output is bytes");
    store.compact().await.unwrap();
    store.close().await.unwrap();
    let (rows, bytes, pinned) = tokio::task::block_in_place(|| {
        (
            one(&url, &count("state = ''")),
            one(&url, &count("state = '' AND data IS NOT NULL")),
            one(&url, &count("state = '='")),
        )
    });
    assert_eq!(
        (rows, bytes, pinned),
        (2, 1, 0),
        "the output no head vector came from has no data and the other keeps its bytes"
    );
    common::drop_schema(&url, &schema);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projection_laid_out_with_json_outputs_is_rebuilt_into_the_vector_bytes() {
    let Some(url) = common::url_or_skip("cold layout") else {
        return;
    };
    let schema = common::fresh_schema();
    let location = common::location(&url, "layout", &schema);
    let store = superseded(&location).await;
    store.close().await.unwrap();
    drop(store);
    let layout = format!("SELECT n FROM \"{schema}\".meta WHERE k = 'layout'");
    let wanted = tokio::task::block_in_place(|| one(&url, &layout));
    let older = format!(
        "UPDATE \"{schema}\".outputs SET data = NULL, state = '[1.0, 0.0]' \
         WHERE seam LIKE 'embed:%'; UPDATE \"{schema}\".meta SET n = {} WHERE k = 'layout'",
        wanted - 1
    );
    tokio::task::block_in_place(|| {
        let mut client = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        client.batch_execute(&older).unwrap();
    });
    let store = open(&location, OpenMode::Write).await.unwrap();
    let why = store.rebuilt_at_open();
    assert!(
        why.as_ref()
            .is_some_and(|w| w.contains(&format!("layout {}", wanted - 1))),
        "the writer's open of the layout before rebuilds it: {why:?}"
    );
    store.close().await.unwrap();
    let held = format!(
        "SELECT count(*) FROM \"{schema}\".outputs WHERE seam LIKE 'embed:%' \
         AND state = '' AND data IS NOT NULL"
    );
    let held = tokio::task::block_in_place(|| one(&url, &held));
    assert_eq!(held, 2, "the rebuilt projection holds each output as bytes");
    common::drop_schema(&url, &schema);
}
