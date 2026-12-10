use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::record::SourceRecord;
use lakelands_api::seam::Seams;
use lakelands_api::write::{Declaration, IngestOpts, Migration, Selection, WriteOpts};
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
    let (owner, cat, _) = opened(name).await;
    (owner, cat)
}

/// [`lake`], with the host's handle on it for the acts 065 and 115.
async fn opened(name: &str) -> (Principal, Arc<dyn Catalog>, Store) {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let lake = Lake::open(&Location::memory(name), seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let host = Store {
        lake: lake.clone(),
        owns: false,
    };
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
    (owner, cat, host)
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

/// A source's line, `amount` of `I-1`, keyed `key`, of the delivery
/// named `key` as well.
fn sent(key: &str, amount: u32) -> SourceRecord {
    SourceRecord {
        source: None,
        upstream: None,
        ty: "fed".into(),
        key: key.into(),
        fields: patch(json!({"inv": "I-1", "amount": amount})),
        seen_at: None,
        delivery: Some(key.into()),
        resubmits: None,
        line: None,
        expected_version: None,
    }
}

/// A take-back (065) and an erase (115) never refuse: each report lists
/// the set rule its act leaves breaking, with the parent whose set breaks
/// it, and the act is done (124).
#[tokio::test]
async fn a_take_back_and_an_erase_report_the_set_they_leave_breaking() {
    let (own, cat, host) = opened("left").await;
    let floor = json!({"name": "floor", "over": "inv", "holds": "sum(amount) >= inv.limit",
                       "at_ingest": "refuse"});
    let d = line("fed", "source", json!([floor]));
    let d: Declaration = serde_json::from_value(d).expect("a declaration");
    cat.declare(&own, d).await.expect("declaring");
    let cat = cat.as_ref();
    upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 0}))
        .await
        .expect("0 of at least 0");
    let src = SourceId::from("dev");
    let once = IngestOpts {
        all_or_nothing: true,
        ..Default::default()
    };
    for r in [sent("F-1", 60), sent("F-2", 40)] {
        lakelands_api::ingest_all_with(cat, &own, &src, once.clone(), vec![r])
            .await
            .expect("a line, each of its own delivery");
    }
    upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 100}))
        .await
        .expect("100 of at least 100");
    let floored = |breaches: &[lakelands_api::write::Breach]| {
        let b = breaches.iter().find(|b| b.constraint.as_str() == "floor");
        b.map(|b| (b.ty.to_string(), b.records, b.sample_keys.clone()))
    };
    let want = Some(("fed".to_owned(), 1, vec![RecordKey::from("I-1")]));
    let taken = Selection::Delivery("F-2".into());
    let report = LakeStore::remove_values(&host, &src, &taken, false, None)
        .await
        .expect("a take-back never refuses");
    assert_eq!(floored(&report.breaches), want, "{report:?}");
    let erased = Selection::Record {
        ty: "fed".into(),
        key: "F-1".into(),
        field: Some("amount".into()),
    };
    let report = LakeStore::erase_values(&host, &erased, false, None, false)
        .await
        .expect("an erase never refuses");
    assert_eq!(floored(&report.breaches), want, "{report:?}");
}

/// A list accepted at once is one unit to a set rule: a set it breaks is
/// refused naming the last entry that touched it, not the list's last
/// entry (117, 124).
#[tokio::test]
async fn accept_many_names_the_last_entry_that_touched_the_broken_set() {
    let (own, cat) = lake("many").await;
    let cat = cat.as_ref();
    for (key, limit) in [("I-1", 100), ("I-2", 10)] {
        upsert(cat, &own, ("invoice", key), json!({"limit": limit}))
            .await
            .expect("a parent");
    }
    let mut list = Vec::new();
    for (key, inv, amount) in [
        ("L-1", "I-1", 60),
        ("L-2", "I-2", 5),
        ("L-3", "I-1", 50),
        ("L-4", "I-2", 5),
    ] {
        let write = json!({"write": "upsert", "type": "line", "key": key,
                           "patch": {"inv": inv, "amount": amount}});
        let write = serde_json::from_value(write).expect("a proposed write");
        match cat.propose(&own, write, "review".into()).await {
            Ok(lakelands_api::write::Outcome::Proposed { proposal, .. }) => list.push(proposal),
            other => panic!("not proposed: {other:?}"),
        }
    }
    let refused = cat.accept_many(&own, &list).await;
    assert!(
        matches!(&refused, Err(Error::Accepting { index: 2, proposal, error })
            if *proposal == list[2]
                && matches!(error.case().map(|s| &s.case), Some(Case::SetRuleBroken { parent, .. })
                    if parent.key.as_str() == "I-1")),
        "{refused:?}"
    );
}

/// A `judge` of candidates answers `set_rule_broken` as the write would
/// over the candidates it is shown, one that fits is judged clean, and a
/// judge of stored keys answers as it did; nothing is appended (124).
#[tokio::test]
async fn a_judge_answers_a_set_rule_as_the_write_would() {
    let (own, cat) = lake("judged").await;
    let cat = cat.as_ref();
    let d = line("fed", "source", json!([within("refuse")]));
    let d: Declaration = serde_json::from_value(d).expect("a declaration");
    cat.declare(&own, d).await.expect("declaring");
    upsert(cat, &own, ("invoice", "I-1"), json!({"limit": 100}))
        .await
        .expect("the parent");
    let judge = |subject: serde_json::Value| {
        serde_json::from_value::<lakelands_api::judge::Judge>(json!({
            "subject": subject,
            "rules": {"kind": "declared"}}))
        .expect("a judge")
    };
    let ty = TypeName::from("fed");
    let candidates = |list: Vec<SourceRecord>| {
        judge(json!({"candidates": serde_json::to_value(list).expect("records")}))
    };
    let over = cat
        .judge(
            &own,
            &ty,
            candidates(vec![sent("F-1", 60), sent("F-2", 50)]),
        )
        .await;
    assert!(
        matches!(case_of(&over), Some(Case::SetRuleBroken { constraint, parent, .. })
            if constraint.as_str() == "within" && parent.key.as_str() == "I-1"),
        "{over:?}"
    );
    let fits = cat
        .judge(
            &own,
            &ty,
            candidates(vec![sent("F-1", 60), sent("F-2", 40)]),
        )
        .await;
    assert!(fits.is_ok(), "{fits:?}");
    // A set rule that admits at ingest lets a source's lines in over the
    // limit; judged by key, the stored lines are judged as a write that
    // leaves them would judge them.
    let d = line("held", "source", json!([within("admit")]));
    let d: Declaration = serde_json::from_value(d).expect("a declaration");
    cat.declare(&own, d).await.expect("declaring");
    let held = |key: &str, amount: u32| SourceRecord {
        ty: "held".into(),
        ..sent(key, amount)
    };
    let src = SourceId::from("dev");
    lakelands_api::ingest_all(cat, &own, &src, vec![held("H-1", 60), held("H-2", 50)])
        .await
        .expect("admitted over the limit");
    let ty = TypeName::from("held");
    let stored = cat.judge(&own, &ty, judge(json!({"keys": ["H-1"]}))).await;
    assert!(
        matches!(case_of(&stored), Some(Case::SetRuleBroken { ty, .. }) if ty.as_str() == "held"),
        "{stored:?}"
    );
}
