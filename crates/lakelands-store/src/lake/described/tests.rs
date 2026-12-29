use std::sync::Arc;

use lakelands_api::ReadAt;
use lakelands_api::seam::{SETTING_TYPE, VIEW_KEPT_SETTING};
use lakelands_api::write::Declaration;
use lakelands_conformance::fixture::{count_view, upsert};
use serde_json::json;

use crate::lake::tests::{declaration, owned, text_type};

#[tokio::test]
async fn a_marked_description_is_not_copied_again_while_it_holds() {
    let (lake, cat, owner) = owned("marked");
    let note = declaration(text_type("note", &["text"]));
    let view = Declaration::Type(count_view("by_text", "note", "text"));
    for declared in [note, view] {
        cat.declare(&owner, declared).await.expect("declared");
    }
    let key = format!("{VIEW_KEPT_SETTING}by_text");
    let asked = json!({"key": key, "value": true});
    let asked = upsert(cat.as_ref(), &owner, SETTING_TYPE, &key, asked).await;
    asked.expect("the view is asked");
    let mut held = Vec::new();
    for _ in 0..2 {
        cat.describe(&owner, ReadAt::default()).await.unwrap();
        held.push(lake.kept_description(&owner).expect("held"));
    }
    assert!(Arc::ptr_eq(&held[0], &held[1]));
}
