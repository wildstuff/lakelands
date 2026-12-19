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
    let (owner, cat, _) = opened(name).await;
    (owner, cat)
}

/// [`lake`], with the host's handle on it for the erase (115).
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
    let part = json!({"declare": "type", "name": "part", "fields": [
        {"name": "n", "type": {"kind": "number"}, "authority": "authored"},
        {"name": "a", "type": {"kind": "text"}, "authority": "authored"},
        {"name": "b", "type": {"kind": "text"}, "authority": "authored"},
        {"name": "free", "type": {"kind": "text"}, "authority": "authored"}],
        "unique": [{"name": "by_n", "fields": ["n"]},
                   {"name": "by_pair", "fields": ["a", "b"]}]});
    let part: Declaration = serde_json::from_value(part).expect("a declaration");
    cat.declare(&owner, part).await.expect("declaring");
    (owner, cat, host)
}

async fn part(
    cat: &dyn Catalog,
    who: &Principal,
    key: &str,
    fields: serde_json::Value,
) -> Result<lakelands_api::write::Outcome> {
    let (ty, key) = (TypeName::from("part"), RecordKey::from(key));
    cat.upsert(who, &ty, &key, patch(fields), WriteOpts::default())
        .await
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

/// A bulk ingest under a decimal uniqueness reads rows by the engine's
/// index, never the type per write (133, lakelands#2254): the rows read
/// stay a few per write, where a scan reads the type each time.
#[tokio::test]
async fn a_bulk_ingest_under_a_decimal_uniqueness_does_not_scan_the_type() {
    let (own, cat) = lake("bulk").await;
    let cat = cat.as_ref();
    const N: u64 = 100;
    let before = lakelands_core::engines::rows_read_in_process();
    for i in 0..N {
        upsert(
            cat,
            &own,
            &format!("B-{i}"),
            json!({"amount": format!("{i}.50")}),
        )
        .await
        .expect("a fresh value");
    }
    let read = lakelands_core::engines::rows_read_in_process() - before;
    assert!(
        read < 10 * N,
        "{N} writes read {read} rows: a scan per write"
    );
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

/// A number is one value however it is written: `1`, `1.0` and `1e0`
/// collide, `2` does not (133).
#[tokio::test]
async fn a_number_is_held_by_its_value() {
    let (own, cat) = lake("number").await;
    let cat = cat.as_ref();
    part(cat, &own, "P-1", json!({"n": 1}))
        .await
        .expect("the first");
    for (i, n) in [json!(1.0), json!(1e0), json!(1)].into_iter().enumerate() {
        let r = part(cat, &own, &format!("P-{}", i + 2), json!({ "n": n })).await;
        assert_eq!(
            held(&r),
            Some((&"by_n".into(), Some(&"P-1".into()), false)),
            "{r:?}"
        );
    }
    part(cat, &own, "P-2", json!({"n": 2}))
        .await
        .expect("another value");
}

/// A uniqueness over two fields is held by the pair: one field equal is
/// no collision (133).
#[tokio::test]
async fn a_uniqueness_of_two_fields_is_held_by_the_pair() {
    let (own, cat) = lake("pair").await;
    let cat = cat.as_ref();
    part(cat, &own, "P-1", json!({"a": "x", "b": "y"}))
        .await
        .expect("the first");
    for other in [json!({"a": "x", "b": "z"}), json!({"a": "w", "b": "y"})] {
        part(cat, &own, "P-2", other)
            .await
            .expect("one field equal is no collision");
    }
    let r = part(cat, &own, "P-3", json!({"a": "x", "b": "y"})).await;
    assert_eq!(
        held(&r),
        Some((&"by_pair".into(), Some(&"P-1".into()), false)),
        "{r:?}"
    );
    part(cat, &own, "P-3", json!({"a": "x"}))
        .await
        .expect("a pair without its second value holds no claim");
}

/// A null value holds no claim, however many records hold it (133). An
/// erased value reads as null, and is judged the same.
#[tokio::test]
async fn a_null_value_holds_no_claim() {
    let (own, cat) = lake("null").await;
    let cat = cat.as_ref();
    for k in ["P-1", "P-2", "P-3"] {
        part(cat, &own, k, json!({"n": null, "a": "x", "b": null}))
            .await
            .expect("null holds no claim");
    }
    part(cat, &own, "P-4", json!({"n": 5, "a": "x", "b": null}))
        .await
        .expect("a value beside the nulls");
}

/// An erased value holds no claim: the record that erased it releases
/// the value, and a record without it passes (133, 115).
#[tokio::test]
async fn an_erased_value_holds_no_claim() {
    let (own, cat, host) = opened("erased").await;
    let cat = cat.as_ref();
    upsert(cat, &own, "A-1", json!({"code": "x"}))
        .await
        .expect("the first");
    let erased = lakelands_api::write::Selection::Record {
        ty: "account".into(),
        key: "A-1".into(),
        field: Some("code".into()),
    };
    LakeStore::erase_values(&host, &erased, false, None, false)
        .await
        .expect("an erase never refuses");
    upsert(cat, &own, "A-2", json!({"code": "x"}))
        .await
        .expect("the erased record released the value");
    upsert(cat, &own, "A-3", json!({"team": "red"}))
        .await
        .expect("a record without the field holds no claim");
}

/// A record is judged only where its claim moved: a record that already
/// shares a claim (the uniqueness was declared over it) is rewritten
/// in a field outside the uniqueness without refusal (133).
#[tokio::test]
async fn a_rewrite_outside_the_uniqueness_is_not_judged() {
    let (own, cat) = lake("moved").await;
    let cat = cat.as_ref();
    let plain = json!({"declare": "type", "name": "slip", "fields": [
        {"name": "code", "type": {"kind": "text"}, "authority": "authored"},
        {"name": "free", "type": {"kind": "text"}, "authority": "authored"}]});
    let plain: Declaration = serde_json::from_value(plain).expect("a declaration");
    cat.declare(&own, plain).await.expect("declaring");
    let (own, cat) = (&own, cat);
    let slip = |k: &'static str, f: serde_json::Value| {
        let (ty, key) = (TypeName::from("slip"), RecordKey::from(k));
        async move {
            cat.upsert(own, &ty, &key, patch(f), WriteOpts::default())
                .await
        }
    };
    slip("S-1", json!({"code": "x"})).await.expect("first");
    slip("S-2", json!({"code": "x"}))
        .await
        .expect("a duplicate, as yet unique by nothing");
    let again = json!({"declare": "type", "name": "slip", "fields": [
        {"name": "code", "type": {"kind": "text"}, "authority": "authored"},
        {"name": "free", "type": {"kind": "text"}, "authority": "authored"}],
        "unique": [{"name": "by_code", "fields": ["code"]}]});
    let again: Declaration = serde_json::from_value(again).expect("a declaration");
    let declared = cat.declare(own, again).await;
    assert!(declared.is_ok(), "{declared:?}");
    let r = slip("S-2", json!({"free": "t"})).await;
    assert!(r.is_ok(), "{r:?}");
    let moved = slip("S-2", json!({"code": "x"})).await;
    assert!(moved.is_ok(), "an unmoved claim is not judged: {moved:?}");
}
