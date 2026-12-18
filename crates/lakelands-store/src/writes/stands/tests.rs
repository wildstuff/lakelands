//! A reaction on a type that keeps its current state alone stands as it
//! was decided: its states then are gone, so it is not judged again
//! (137, lakelands#2292).

use std::sync::Arc;

use lakelands_api::LakeStore;
use lakelands_api::engine::OpenMode;
use lakelands_api::event::{Digest, EventBody};
use lakelands_api::seam::Seams;
use serde_json::json;

use super::*;

/// Whether a `joined` of the set `s`, which no shape declares, on `t`
/// stands, `t` declared with `head_only`.
async fn joined_stands(head_only: bool) -> bool {
    let seams = Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        ..Seams::default()
    };
    let location = lakelands_api::Location::memory("stands");
    let lake = Lake::open(&location, seams, OpenMode::Create).expect("the lake opens");
    let lake = Arc::new(lake);
    let cat = crate::doors::Store {
        lake: lake.clone(),
        owns: false,
    }
    .catalog(Default::default());
    let owner = lakelands_conformance::fixture::owner_of("stands");
    let t = json!({"declare": "type", "name": "t", "head_only": head_only,
        "fields": [{"name": "a", "type": {"kind": "text"}}]});
    let t = serde_json::from_value(t).unwrap();
    cat.declare(&owner, t).await.unwrap();
    let at = lake.head();
    let body = EventBody::ObjectSetChanged {
        set: "s".into(),
        ty: "t".into(),
        key: "k".into(),
        joined: true,
    };
    let draft = crate::log::Draft::system(lakelands_api::Timestamp(5), body);
    let e = crate::log::seal(&"l".into(), at, &Digest::zero(), 1, draft).0;
    let mut asof = AsOf {
        lake: &lake,
        views: BTreeMap::new(),
        shapes: BTreeMap::new(),
        ends: BTreeMap::new(),
        alone: None,
    };
    stands(&mut asof, &e, at).unwrap()
}

#[tokio::test]
async fn a_reaction_on_a_type_alone_stands_as_decided() {
    assert!(joined_stands(true).await, "the reaction stands as decided");
    assert!(
        !joined_stands(false).await,
        "a type with a past is judged again, and a set no shape declares holds none"
    );
}
