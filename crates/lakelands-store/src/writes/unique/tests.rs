use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::record::SourceRecord;
use lakelands_api::seam::Seams;
use lakelands_api::write::{Declaration, WriteOpts};
use lakelands_api::{Catalog, LakeStore, Location, Patch, SourceId};
use lakelands_engine_mem::MemoryOpener;
use serde_json::json;

use super::*;
use crate::doors::Store;
use crate::lake::Lake;

/// A memory lake with `account` (authored) and `feed` (a source's), each
/// unique by `code` and by `amount`; its owner and catalog.
async fn lake(name: &str) -> (Principal, Arc<dyn Catalog>) {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let lake = Lake::open(&Location::memory(name), seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let cat = Store { lake, owns: false }.catalog(WriteContext::default());
    let owner = lakelands_conformance::fixture::owner_of(name);
    for (ty, authority) in [("account", "authored"), ("feed", "source")] {
        let d = json!({"declare": "type", "name": ty, "fields": [
            {"name": "code", "type": {"kind": "text"}, "authority": authority},
            {"name": "team", "type": {"kind": "text"}, "authority": authority},
            {"name": "amount", "type": {"kind": "decimal"}, "authority": authority}],
            "unique": [{"name": "by_code", "fields": ["code"]},
                       {"name": "by_amount", "fields": ["amount"]}]});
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
    key: &str,
    fields: serde_json::Value,
) -> Result<lakelands_api::write::Outcome> {
    let (ty, key) = (TypeName::from("account"), RecordKey::from(key));
    cat.upsert(who, &ty, &key, patch(fields), WriteOpts::default())
        .await
}

fn held<T: std::fmt::Debug>(r: &Result<T>) -> Option<(&ConstraintName, Option<&RecordKey>, bool)> {
    match r.as_ref().err()?.case().map(|s| &s.case)? {
        Case::UniqueHeld {
            unique,
            holder,
            unshown,
            ..
        } => Some((unique, holder.as_deref(), *unshown)),
        _ => None,
    }
}

fn fed(key: &str, fields: serde_json::Value) -> SourceRecord {
    SourceRecord {
        source: None,
        upstream: None,
        ty: "feed".into(),
        key: key.into(),
        fields: patch(fields),
        seen_at: None,
        delivery: Some(key.into()),
        resubmits: None,
        line: None,
        expected_version: None,
    }
}

/// A second record that holds the values of a uniqueness is refused
/// `unique_held`, naming the holder where the caller reads it; the same
/// record rewritten, a retired holder and a record without the value are
/// no holders (133).
#[tokio::test]
async fn a_second_holder_of_a_uniqueness_is_refused_naming_the_first() {
    let (own, cat) = lake("named").await;
    let cat = cat.as_ref();
    upsert(cat, &own, "A-1", json!({"code": "x"}))
        .await
        .expect("the first");
    upsert(cat, &own, "A-1", json!({"code": "x", "team": "t"}))
        .await
        .expect("a record is not its own holder");
    upsert(cat, &own, "A-2", json!({"team": "t"}))
        .await
        .expect("no value, no claim");
    upsert(cat, &own, "A-3", json!({"team": "t"}))
        .await
        .expect("no value, no claim");
    let second = upsert(cat, &own, "A-4", json!({"code": "x"})).await;
    let key = RecordKey::from("A-1");
    assert_eq!(
        held(&second),
        Some((&"by_code".into(), Some(&key), false)),
        "{second:?}"
    );
    let moved = upsert(cat, &own, "A-2", json!({"code": "x"})).await;
    assert!(held(&moved).is_some(), "{moved:?}");
    cat.retire(&own, &"account".into(), &"A-1".into(), WriteOpts::default())
        .await
        .expect("retiring");
    upsert(cat, &own, "A-4", json!({"code": "x"}))
        .await
        .expect("a value is freed when its holder leaves force");
    let revived = upsert(cat, &own, "A-1", json!({"code": "x"})).await;
    assert!(held(&revived).is_some(), "{revived:?}");
}

/// A holder the caller may not see is not named, and the refusal says
/// there is one (133).
#[tokio::test]
async fn a_holder_the_caller_may_not_see_is_not_named() {
    let (own, cat) = lake("unshown").await;
    let cat = cat.as_ref();
    upsert(cat, &own, "A-1", json!({"code": "x", "team": "blue"}))
        .await
        .expect("the first");
    let only = json!({"default": "write", "types": {"account": {"only": {"team": "red"}}}});
    let red = Principal {
        id: "red".into(),
        grants: serde_json::from_value(only).expect("grants"),
        ..own.clone()
    };
    let second = upsert(cat, &red, "A-2", json!({"code": "x", "team": "red"})).await;
    assert_eq!(
        held(&second),
        Some((&"by_code".into(), None, true)),
        "{second:?}"
    );
}

/// Decimals are one value in canonical form: `12450.00` is `12450` (133).
#[tokio::test]
async fn a_decimal_is_held_in_its_canonical_form() {
    let (own, cat) = lake("decimal").await;
    let cat = cat.as_ref();
    upsert(cat, &own, "A-1", json!({"amount": "12450.00"}))
        .await
        .expect("the first");
    let same = upsert(cat, &own, "A-2", json!({"amount": "12450"})).await;
    let key = RecordKey::from("A-1");
    assert_eq!(
        held(&same),
        Some((&"by_amount".into(), Some(&key), false)),
        "{same:?}"
    );
    upsert(cat, &own, "A-2", json!({"amount": "12450.01"}))
        .await
        .expect("another value");
}

/// A unit is judged by its final state: two records that trade their
/// values pass, two that claim one value are refused (133).
#[tokio::test]
async fn a_unit_is_judged_by_its_final_state() {
    let (own, cat) = lake("unit").await;
    let cat = cat.as_ref();
    let src = SourceId::from("dev");
    let (a, b) = (json!({"code": "a"}), json!({"code": "b"}));
    lakelands_api::ingest_all(cat, &own, &src, vec![fed("F-1", a), fed("F-2", b)])
        .await
        .expect("two values");
    let (a, b) = (json!({"code": "a"}), json!({"code": "b"}));
    lakelands_api::ingest_all(cat, &own, &src, vec![fed("F-1", b), fed("F-2", a)])
        .await
        .expect("a swap holds");
    let both = json!({"code": "c"});
    let twice = lakelands_api::ingest_all(
        cat,
        &own,
        &src,
        vec![fed("F-1", both.clone()), fed("F-2", both)],
    )
    .await;
    assert!(held(&twice).is_some(), "{twice:?}");
}
