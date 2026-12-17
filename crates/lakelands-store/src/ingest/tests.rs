use std::sync::Arc;

use lakelands_api::engine::{About, Applied, OpenMode};
use lakelands_api::seam::Seams;
use lakelands_api::write::Declaration;
use lakelands_api::{LakeStore, Location, Patch, Position, RecordKey, TypeName};
use lakelands_engine_mem::MemoryOpener;
use serde_json::json;

use super::*;
use crate::doors::Store;

/// A window judged first as if no id were applied is judged again where
/// one is, so each record is judged as its own ask would have it. Here the
/// projection holds the id of the window's first record on another event,
/// as a log another build wrote can (log-format §3), and no door makes:
/// the first record is a duplicate, and the second, on the same key of an
/// `insert_only` type, is written at the version the first left, which the
/// first judgement refused as `written_once`.
#[tokio::test]
async fn a_window_with_an_applied_id_is_judged_as_each_record_asks() {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let lake = Lake::open(&Location::memory("asks"), seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let cat = Store {
        lake: lake.clone(),
        owns: false,
    }
    .catalog(WriteContext::default());
    let owner = lakelands_conformance::fixture::owner_of("asks");
    let feed: Declaration = serde_json::from_value(json!({
        "declare": "type", "name": "feed", "insert_only": true,
        "fields": [{"name": "body", "type": {"kind": "text"}, "authority": "source"}]
    }))
    .expect("a declaration");
    cat.declare(&owner, feed).await.expect("declaring");
    let (source, ty, key) = (
        SourceId::from("dev"),
        TypeName::from("feed"),
        RecordKey::from("k"),
    );
    let body = |b: &str| -> Patch { serde_json::from_value(json!({"body": b})).expect("a patch") };
    let id = log::ingest_id(&source, &ty, &key, 0, &body("a"));
    let (p, head) = (lake.engine.projection(), lake.head());
    let about = vec![About {
        ty: Some(ty.clone()),
        key: Some(key.clone()),
    }];
    let applied = Applied {
        id,
        at: head,
        kind: "record_ingested",
        about,
        source: None,
    };
    (p.begin().and_then(|()| p.mark_applied(&applied)))
        .and_then(|()| p.commit(head))
        .expect("marking the id applied");
    let record = |b: &str| SourceRecord {
        source: None,
        upstream: None,
        ty: ty.clone(),
        key: key.clone(),
        fields: body(b),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: None,
        by: None,
    };
    let fed = lakelands_api::ingest_all(
        cat.as_ref(),
        &owner,
        &source,
        vec![record("a"), record("b")],
    );
    let fed = fed.await.expect("the window is written");
    let counted: Vec<_> = fed.iter().map(|c| (c.records, c.duplicates)).collect();
    assert_eq!(
        counted,
        [(1, 1)],
        "one window: `a` a duplicate, `b` written"
    );
    let held = lake
        .engine
        .view(None)
        .and_then(|v| v.get(&ty, &key))
        .expect("reading `k`");
    let held = held.expect("`k` is written");
    assert_eq!(
        (held.fields.get("body"), held.version.0, lake.head()),
        (Some(&json!("b")), 1, Position(head.0 + 1)),
        "`b` is written at version 1 by one event"
    );
}

/// A memory lake with `feed`, `insert_only`, whose `body` and `note` are
/// the source's, and `item`,
/// which a source rewrites: the owner, its catalog and the lake.
async fn fed_lake(name: &str) -> (Principal, Arc<dyn lakelands_api::Catalog>, Arc<Lake>) {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let lake = Lake::open(&Location::memory(name), seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let cat = Store {
        lake: lake.clone(),
        owns: false,
    }
    .catalog(WriteContext::default());
    let owner = lakelands_conformance::fixture::owner_of(name);
    let source = json!({"kind": "text"});
    for d in [
        json!({"declare": "type", "name": "feed", "insert_only": true, "fields": [
            {"name": "body", "type": source, "authority": "source"},
            {"name": "note", "type": source, "authority": "source"}]}),
        json!({"declare": "type", "name": "item", "fields": [
            {"name": "body", "type": source, "authority": "source"}]}),
    ] {
        let d: Declaration = serde_json::from_value(d).expect("a declaration");
        cat.declare(&owner, d).await.expect("declaring");
    }
    (owner, cat, lake)
}

/// A record of `ty` at `key` with `fields`, expecting `expected`.
fn sent(ty: &str, key: &str, fields: serde_json::Value, expected: Option<u64>) -> SourceRecord {
    SourceRecord {
        source: None,
        upstream: None,
        ty: ty.into(),
        key: key.into(),
        fields: serde_json::from_value(fields).expect("a patch"),
        seen_at: None,
        delivery: None,
        resubmits: None,
        line: None,
        expected_version: expected.map(lakelands_api::Version),
        by: None,
    }
}

/// What a refused call says: the record's index, its window's first, and
/// the refusal within.
fn refused(e: &Error) -> (u64, u64, &Error) {
    match e {
        Error::Ingested {
            index, from, error, ..
        } => (*index, *from, error.as_ref()),
        e => panic!("not a record's refusal: {e:?}"),
    }
}

/// The duplicate test comes first, then the expected version, then
/// `insert_only`'s mark: a record already held is held whatever version
/// it names, and one that differs at a standing key is refused `conflict`
/// where it names a version, `written_once` where it names none (125).
#[tokio::test]
async fn an_expected_version_is_judged_after_the_duplicate_and_before_written_once() {
    let (owner, cat, _) = fed_lake("expects").await;
    let src = SourceId::from("dev");
    let ingest = |r: Vec<SourceRecord>| lakelands_api::ingest_all(cat.as_ref(), &owner, &src, r);
    ingest(vec![sent("feed", "k", json!({"body": "a"}), Some(0))])
        .await
        .expect("written at a free key expecting 0");
    let again = ingest(vec![sent("feed", "k", json!({"body": "a"}), Some(7))]);
    let again = again.await.expect("already held");
    assert_eq!((again[0].records, again[0].duplicates), (0, 1));
    let e = ingest(vec![sent("feed", "k", json!({"body": "b"}), Some(0))]).await;
    let e = e.expect_err("a record stands");
    let (_, _, inner) = refused(&e);
    assert!(
        matches!(inner, Error::Conflict { expected, actual } if expected.0 == 0 && actual.0 == 1),
        "conflict before written_once: {inner:?}"
    );
    let e = ingest(vec![sent("feed", "k", json!({"body": "b"}), None)]).await;
    let e = e.expect_err("written once");
    let case = e.case().map(|s| &s.case);
    assert!(matches!(case, Some(Case::WrittenOnce { .. })), "{e:?}");
}

/// A record's expected version is compared with what the window wrote
/// before it, and every record the window found held is named by its
/// stream index, as many as it counts duplicates (125).
#[tokio::test]
async fn a_window_compares_versions_with_its_own_writes_and_names_what_it_held() {
    let (owner, cat, lake) = fed_lake("held").await;
    let src = SourceId::from("dev");
    let ingest = |r: Vec<SourceRecord>| lakelands_api::ingest_all(cat.as_ref(), &owner, &src, r);
    ingest(vec![sent("item", "h", json!({"body": "a"}), None)])
        .await
        .expect("written");
    let window = vec![
        sent("item", "h", json!({"body": "a"}), None),
        sent("item", "k", json!({"body": "a"}), Some(0)),
        sent("item", "k", json!({"body": "b"}), Some(1)),
        sent("item", "h", json!({"body": "a"}), Some(1)),
    ];
    let fed = ingest(window).await.expect("one window");
    let answered: Vec<_> = fed.iter().map(|c| (c.records, c.duplicates)).collect();
    assert_eq!(answered, [(2, 2)]);
    assert_eq!(fed[0].held, [0, 3]);
    let head = lake.head();
    let e = ingest(vec![sent("item", "k", json!({"body": "c"}), Some(1))]).await;
    let (index, from, inner) = refused(e.as_ref().expect_err("k is at 2"));
    assert!(matches!(inner, Error::Conflict { actual, .. } if actual.0 == 2));
    assert_eq!((index, from, lake.head()), (0, 0, head));
}

/// Under `whole_records` an `insert_only` record is held only where the
/// record it would make is the held one, absent and `null` alike: fewer
/// fields differ, and are refused `written_once` (125).
#[tokio::test]
async fn whole_records_compares_the_made_record() {
    let (owner, cat, _) = fed_lake("whole").await;
    let src = SourceId::from("dev");
    let whole = lakelands_api::write::IngestOpts {
        whole_records: true,
        ..Default::default()
    };
    let ingest = |opts: lakelands_api::write::IngestOpts, r| {
        lakelands_api::ingest_all_with(cat.as_ref(), &owner, &src, opts, r)
    };
    let fields = json!({"body": "a", "note": "n"});
    ingest(whole.clone(), vec![sent("feed", "k", fields.clone(), None)])
        .await
        .expect("written");
    ingest(
        whole.clone(),
        vec![sent("feed", "i", json!({"body": "a"}), None)],
    )
    .await
    .expect("written, `note` absent");
    let fewer = || vec![sent("feed", "k", json!({"body": "a"}), None)];
    let by_field = ingest(Default::default(), fewer())
        .await
        .expect("held as named");
    assert_eq!(by_field[0].held, [0]);
    let e = ingest(whole.clone(), fewer())
        .await
        .expect_err("fewer fields differ");
    let case = e.case().map(|s| &s.case);
    assert!(matches!(case, Some(Case::WrittenOnce { .. })), "{e:?}");
    let all = vec![
        sent("feed", "k", fields, None),
        sent("feed", "i", json!({"body": "a"}), None),
    ];
    let held = ingest(whole.clone(), all).await.expect("held whole");
    assert_eq!((held[0].duplicates, &held[0].held[..]), (2, &[0, 1][..]));
    let nulled = vec![sent("feed", "i", json!({"body": "a", "note": null}), None)];
    let held = ingest(whole, nulled)
        .await
        .expect("absent and `null` alike");
    assert_eq!(held[0].held, [0]);
}

/// A call that writes all or nothing is one window past the lake's
/// `commit_window_events`: a refusal of any record names it with `from`
/// 0, one record past the bound is refused `all_or_nothing_over`, and in
/// neither is anything written. It quarantines nothing (125).
#[tokio::test]
async fn all_or_nothing_is_one_window_or_nothing() {
    let (owner, cat, lake) = fed_lake("once").await;
    let src = SourceId::from("dev");
    let once = |commit_window| lakelands_api::write::IngestOpts {
        all_or_nothing: true,
        commit_window,
        ..Default::default()
    };
    let ingest = |opts: lakelands_api::write::IngestOpts, r| {
        lakelands_api::ingest_all_with(cat.as_ref(), &owner, &src, opts, r)
    };
    let events = lake.limits.commit_window_events as usize;
    let many: Vec<_> = (0..=events)
        .map(|i| sent("item", &format!("k{i}"), json!({"body": "a"}), None))
        .collect();
    let mut late = many.clone();
    late.push(sent("item", "k0", json!({"body": "b"}), Some(0)));
    let head = lake.head();
    let e = ingest(once(None), late)
        .await
        .expect_err("the last refuses all");
    let (index, from, inner) = refused(&e);
    assert!(matches!(inner, Error::Conflict { .. }), "{inner:?}");
    assert_eq!((index, from, lake.head()), (events as u64 + 1, 0, head));
    let e = ingest(once(Some(2)), many[..3].to_vec())
        .await
        .expect_err("past 2");
    let (index, from, inner) = refused(&e);
    let case = inner.case().map(|s| &s.case);
    assert!(
        matches!(case, Some(Case::AllOrNothingOver { max: 2 })),
        "{e:?}"
    );
    assert_eq!((index, from, lake.head()), (2, 0, head));
    let fed = ingest(once(None), many).await.expect("one window");
    assert_eq!(fed.len(), 1);
    assert_eq!(fed[0].records as usize, events + 1);
    let both = lakelands_api::write::IngestOpts {
        quarantine_refused: true,
        ..once(None)
    };
    let e = ingest(both, vec![]).await.expect_err("both asked");
    let said = e.case().expect("a case");
    assert!(matches!(said.case, Case::AllOrNothingQuarantine), "{e:?}");
    let at = match &e {
        Error::Refused { field, .. } => field.as_ref().map(|f| f.as_str()),
        _ => None,
    };
    assert_eq!(at, Some("all_or_nothing"));
}
