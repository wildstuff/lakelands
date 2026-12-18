//! A proposed call on a type that keeps its current state alone is
//! judged against no state then: its key written since the proposal is a
//! conflict (137, lakelands#2292).

use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::seam::Seams;
use lakelands_api::write::ProposalFilter;
use lakelands_api::{Error, LakeStore, TypeName};
use serde_json::json;

use crate::lake::Lake;

/// What accepting the call `ticket` `t`'s write proposed answers, the
/// record written again since, `ticket` declared with `head_only`.
async fn accepted_after_a_write(head_only: bool) -> lakelands_api::Result<()> {
    let seams = Seams {
        engines: vec![Arc::new(lakelands_engine_mem::MemoryOpener::new())],
        backings: lakelands_conformance::backing::backings(),
        ..Seams::default()
    };
    let name = format!("alone-call-{head_only}");
    let location = lakelands_api::Location::memory(name.as_str());
    let lake = Lake::open(&location, seams, OpenMode::Create).expect("the lake opens");
    let cat = crate::doors::Store {
        lake: Arc::new(lake),
        owns: false,
    }
    .catalog(Default::default());
    let owner = lakelands_conformance::fixture::owner_of(name.as_str());
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    let declarations = [
        json!({"declare": "function", "name": "notify", "risk": "high",
            "backing": lakelands_conformance::backing::KIND,
            "inputs": [text("subject")],
            "config": {"token": name, "echo": "subject"}}),
        json!({"declare": "type", "name": "ticket", "head_only": head_only,
            "fields": [text("subject"), text("note"),
                {"name": "notice", "type": {"kind": "text"}, "authority": "derived",
                 "function": "notify", "depends_on": ["subject"]}]}),
    ];
    for d in declarations {
        cat.declare(&owner, serde_json::from_value(d).unwrap())
            .await
            .unwrap();
    }
    let (ty, key) = (TypeName::from("ticket"), "t".into());
    for fields in [json!({"subject": "a"}), json!({"note": "x"})] {
        let fields = serde_json::from_value(fields).unwrap();
        (cat.upsert(&owner, &ty, &key, fields, Default::default()))
            .await
            .unwrap();
    }
    let listed = cat.proposals(&owner, ProposalFilter::default()).await;
    let [proposal] = &listed.unwrap().data[..] else {
        panic!("one call is proposed");
    };
    cat.accept(&owner, &proposal.id).await.map(|_| ())
}

#[tokio::test]
async fn a_call_on_a_type_alone_written_since_is_a_conflict() {
    let alone = accepted_after_a_write(true).await;
    assert!(
        matches!(alone, Err(Error::Conflict { .. })),
        "the key written since the proposal: {alone:?}"
    );
    let past = accepted_after_a_write(false).await;
    assert!(
        past.is_ok(),
        "a type with a past is judged by the call its record makes: {past:?}"
    );
}
