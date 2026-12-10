use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::record::SourceRecord;
use lakelands_api::seam::Seams;
use lakelands_api::write::{Declaration, IngestOpts, Migration, WriteOpts};
use lakelands_api::{Catalog, LakeStore, Location, Patch, SourceId};
use lakelands_engine_mem::MemoryOpener;
use serde_json::json;

use super::*;
use crate::doors::Store;
use crate::lake::Lake;

/// The rule every test reads: a parent's lines sum to no more than its
/// `limit`.
fn within(at_ingest: &str) -> serde_json::Value {
    json!({"name": "within", "over": "inv", "holds": "sum(amount) <= inv.limit",
           "at_ingest": at_ingest})
}

/// A line type over `invoice`, whose fields are `authority`'s, with
/// `constraints`.
fn line(name: &str, authority: &str, constraints: serde_json::Value) -> serde_json::Value {
    json!({"declare": "type", "name": name, "fields": [
        {"name": "inv", "type": {"kind": "reference", "target": "invoice"}, "authority": authority},
        {"name": "amount", "type": {"kind": "number"}, "authority": authority}],
        "constraints": constraints})
}

/// A memory lake with `invoice`, whose `limit` is authored, and `line`
/// under `within`: the owner and its catalog.
async fn lake(name: &str) -> (Principal, Arc<dyn Catalog>) {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let lake = Lake::open(&Location::memory(name), seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let cat = Store { lake, owns: false }.catalog(WriteContext::default());
    let owner = lakelands_core::conformance::fixture::owner_of(name);
    for d in [
        json!({"declare": "type", "name": "invoice", "fields": [
            {"name": "limit", "type": {"kind": "number"}}]}),
        line("line", "authored", json!([within("refuse")])),
    ] {
        let d: Declaration = serde_json::from_value(d).expect("a declaration");
        cat.declare(&owner, d).await.expect("declaring");
    }
    (owner, cat)
}

fn patch(v: serde_json::Value) -> Patch {
    serde_json::from_value(v).expect("a patch")
}

async fn upsert(
    cat: &dyn Catalog,
    who: &Principal,
    (ty, key): (&str, &str),
    fields: serde_json::Value,
) -> Result<lakelands_api::write::Outcome> {
    let (ty, key) = (TypeName::from(ty), RecordKey::from(key));
    cat.upsert(who, &ty, &key, patch(fields), WriteOpts::default())
        .await
}

fn case_of<T: std::fmt::Debug>(r: &Result<T>) -> Option<&Case> {
    r.as_ref().err().and_then(Error::case).map(|s| &s.case)
}

/// A write that breaks its parent's set is refused `set_rule_broken`,
/// naming the parent; one that keeps it is written, and a parent's write
/// that the set no longer fits is refused as well, a set of no member
/// summing to 0 (124).
#[tokio::test]
async fn a_write_that_breaks_its_set_is_refused_naming_the_parent() {
    let (own, cat) = lake("broken").await;
    let cat = cat.as_ref();
    upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 100}))
        .await
        .expect("the parent");
    upsert(
        cat,
        &own,
        ("line", "L-1"),
        json!({"inv": "I-1", "amount": 60}),
    )
    .await
    .expect("60 of 100");
    let over = upsert(
        cat,
        &own,
        ("line", "L-2"),
        json!({"inv": "I-1", "amount": 50}),
    )
    .await;
    assert!(
        matches!(case_of(&over), Some(Case::SetRuleBroken { constraint, ty, parent })
            if constraint.as_str() == "within" && ty.as_str() == "line"
                && parent.key.as_str() == "I-1" && parent.ty.as_str() == "invoice"),
        "{over:?}"
    );
    upsert(
        cat,
        &own,
        ("line", "L-2"),
        json!({"inv": "I-1", "amount": 40}),
    )
    .await
    .expect("100 of 100");
    let lowered = upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 90})).await;
    assert!(
        matches!(case_of(&lowered), Some(Case::SetRuleBroken { .. })),
        "{lowered:?}"
    );
    upsert(cat, &own, ("invoice", "I-2"), json!({"limit": 50}))
        .await
        .expect("another parent");
    upsert(cat, &own, ("line", "L-2"), json!({"inv": "I-2"}))
        .await
        .expect("a line moved leaves its set");
    upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 60}))
        .await
        .expect("60 of 60 once `L-2` left");
    let none = upsert(cat, &own, ("invoice", "I-3"), json!({"limit": -1})).await;
    assert!(
        matches!(case_of(&none), Some(Case::SetRuleBroken { .. })),
        "the sum of no member is 0: {none:?}"
    );
}

/// A retired parent has no set to judge: a member still naming it is
/// written whatever its set would sum to (124).
#[tokio::test]
async fn a_retired_parent_has_no_set() {
    let (own, cat) = lake("retired").await;
    let cat = cat.as_ref();
    upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 10}))
        .await
        .expect("the parent");
    upsert(
        cat,
        &own,
        ("line", "L-1"),
        json!({"inv": "I-1", "amount": 10}),
    )
    .await
    .expect("10 of 10");
    let (ty, key) = (TypeName::from("invoice"), RecordKey::from("I-1"));
    cat.retire(&own, &ty, &key, WriteOpts::default())
        .await
        .expect("retired");
    upsert(cat, &own, ("line", "L-1"), json!({"amount": 60}))
        .await
        .expect("no set is judged");
}

/// A source's records under a rule that refuses at ingest are written
/// only in a call written all or nothing, where the set is judged over the
/// whole call (124).
#[tokio::test]
async fn a_set_rule_that_refuses_at_ingest_needs_the_whole_call() {
    let (own, cat) = lake("whole").await;
    let d = line("fed", "source", json!([within("refuse")]));
    let d: Declaration = serde_json::from_value(d).expect("a declaration");
    cat.declare(&own, d).await.expect("declaring");
    upsert(
        cat.as_ref(),
        &own,
        ("invoice", "I-1"),
        json!({"limit": 100}),
    )
    .await
    .expect("the parent");
    let src = SourceId::from("dev");
    let sent = |key: &str, amount: u32| SourceRecord {
        source: None,
        upstream: None,
        ty: "fed".into(),
        key: key.into(),
        fields: patch(json!({"inv": "I-1", "amount": amount})),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
    };
    let apart = lakelands_api::ingest_all(cat.as_ref(), &own, &src, vec![sent("F-1", 10)]).await;
    assert!(
        matches!(apart.as_ref().err().and_then(Error::case).map(|s| &s.case),
            Some(Case::SetRuleNeedsWholeCall { constraint }) if constraint.as_str() == "within"),
        "{apart:?}"
    );
    let once = IngestOpts {
        all_or_nothing: true,
        ..Default::default()
    };
    let ingest = |r| lakelands_api::ingest_all_with(cat.as_ref(), &own, &src, once.clone(), r);
    ingest(vec![sent("F-1", 60), sent("F-2", 40)])
        .await
        .expect("100 of 100, judged over the whole call");
    let over = ingest(vec![sent("F-3", 1)]).await;
    let refused = match &over {
        Err(Error::Ingested { error, .. }) => error.case().map(|s| &s.case),
        _ => None,
    };
    assert!(
        matches!(refused, Some(Case::SetRuleBroken { .. })),
        "{over:?}"
    );
}

/// A set rule added to a type is a migration: declared, it is refused
/// `constraint_needs_migrate`; its preflight names a parent whose set
/// breaks it, and once every set holds it is applied (124).
#[tokio::test]
async fn adding_a_set_rule_is_a_migration_that_walks_every_parent() {
    let (own, cat) = lake("migrate").await;
    let cat = cat.as_ref();
    let d: Declaration =
        serde_json::from_value(line("bare", "authored", json!([]))).expect("a declaration");
    cat.declare(&own, d).await.expect("declaring");
    upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 10}))
        .await
        .expect("the parent");
    upsert(
        cat,
        &own,
        ("bare", "B-1"),
        json!({"inv": "I-1", "amount": 30}),
    )
    .await
    .expect("no rule yet");
    let ruled = line("bare", "authored", json!([within("refuse")]));
    let d: Declaration = serde_json::from_value(ruled.clone()).expect("a declaration");
    let declared = cat.declare(&own, d).await;
    assert!(
        matches!(
            case_of(&declared),
            Some(Case::ConstraintNeedsMigrate { .. })
        ),
        "{declared:?}"
    );
    let mut to = ruled;
    to.as_object_mut().map(|o| o.remove("declare"));
    let to = || Migration::to(serde_json::from_value(to.clone()).expect("a type"));
    let report = cat.migrate(&own, to()).await.expect("a preflight").data;
    let breach = report
        .breaches
        .iter()
        .find(|b| b.constraint.as_str() == "within");
    let breach = breach.expect("`I-1`'s set breaks `within`");
    assert_eq!(breach.records, 1);
    assert_eq!(breach.sample_keys, [RecordKey::from("I-1")]);
    assert!(!report.lossless);
    upsert(cat, &own, ("bare", "B-1"), json!({"amount": 10}))
        .await
        .expect("10 of 10");
    let report = cat.migrate(&own, to()).await.expect("a preflight").data;
    assert!(report.lossless, "{report:?}");
    cat.migrate_apply(&own, to(), &report.report_id)
        .await
        .expect("every set holds");
    let over = upsert(
        cat,
        &own,
        ("bare", "B-2"),
        json!({"inv": "I-1", "amount": 1}),
    )
    .await;
    assert!(
        matches!(case_of(&over), Some(Case::SetRuleBroken { .. })),
        "{over:?}"
    );
}
