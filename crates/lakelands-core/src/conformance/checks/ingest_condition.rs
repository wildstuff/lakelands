//! What an ingest may be told of its records
//! (`docs/decisions/125-an-ingest-may-name-the-version-each-record-expects-compare-whole-records-and-write-all-or-nothing.md`):
//! the version a record expects, compared as `upsert` compares it; a
//! record of an `insert_only` type compared whole; the records the window
//! found already held; and a call that writes all of its records or none.

use lakelands_api::error::RecordName;
use lakelands_api::write::Committed;
use lakelands_api::{IngestOpts, ingest_all_with};

use crate::conformance::fixture::{committed, refused_unmoved, source_record};
use crate::conformance::prelude::*;

check!(
    ZERO_IS_FREE = expected_version_zero_writes_a_free_key,
    "125: a record that expects `Version(0)` is written where its key holds none, and refused `conflict` naming `expected` 0 and the version found where one stands, as `upsert` spells it"
);

check!(
    WRONG_VERSION = a_wrong_expected_version_is_conflict_with_index_and_record,
    "125: a record whose expected version is not the key's is refused `conflict` with `expected` and `actual`, wrapped with its `index`, `from` and `record` as every ingest refusal is, and its window appends nothing; at the right version it is written and moves the version by one"
);

check!(
    RETIRED_COUNTS = a_retired_record_counts,
    "125: the version compared is the one held at the key, a retired record's included, so `Version(0)` and an earlier version are refused `conflict` naming it"
);

check!(
    EARLIER_IN_WINDOW = an_earlier_record_of_the_window_sets_the_version,
    "125: a record judged after another of its key in the same window is compared with the version that earlier record gives the key"
);

check!(
    UNADMITTED_IS_NONE = an_unadmitted_record_is_compared_as_none,
    "125 and 051: a record its caller is not admitted to is a free key to it and is compared as `Version(0)`, so the refusal is the one a key that does not exist gets"
);

check!(
    HELD_WHATEVER_VERSION = a_held_record_is_held_whatever_its_version,
    "125: a record already held is answered as held before its version is compared, whatever version it names; one that is not unchanged, at a version it does not hold, is refused `conflict`"
);

check!(
    WHOLE_EQUAL_IS_HELD = whole_records_equal_is_held_and_indexed,
    "125: under `whole_records` a record of an `insert_only` type equal to the held one is already held: nothing is written, it is counted in `duplicates` and its stream index is in `held`, which holds as many entries as `duplicates`, across windows alike"
);

check!(
    WHOLE_DIFFERS = whole_records_differing_either_way_is_written_once,
    "125: under `whole_records` a record with a field fewer or a field more than the held one is refused `written_once` and appends nothing, while without the switch a record with fewer fields is a duplicate as before"
);

check!(
    ABSENT_EQUALS_NULL = an_absent_field_equals_a_null_one,
    "125: under `whole_records` two values are equal where neither holds one, a field absent and a field `null` alike, on either side"
);

check!(
    AUTHORED_ONLY_NAMED = authored_fields_compared_only_when_named,
    "125 and 069: under `whole_records` an authored field that admits the source is compared only where the record names it, so an author's value does not make a whole record differ"
);

check!(
    INSERT_ONLY_ORDER = insert_only_order_duplicate_then_version_then_standing,
    "125 and 016: on an `insert_only` type a record is judged as a duplicate first, then by its expected version, then by the record that stands: `Version(0)` on a standing key is `conflict`, the right version is `written_once`"
);

check!(
    ALL_ONE_POSITION = all_or_nothing_writes_one_position_or_nothing,
    "125: a call under `all_or_nothing` is one window however its `commit_window` would cut it: one answer at the head, or, where a record is refused, nothing of the call written and the head unmoved"
);

check!(
    ALL_NAMES_FIRST = all_or_nothing_names_the_refused_record_from_zero,
    "125: a call under `all_or_nothing` refused at a record names the first such record by `index` and `record`, with `from` 0 whatever its `commit_window`, `conflict` and `written_once` alike, and nothing of it is written"
);

check!(
    ALL_OVER_BOUND = all_or_nothing_over_bound,
    "125: a call under `all_or_nothing` holds at most its `commit_window`, else the lake's `limits.commit_window_max`; the record one past is refused `all_or_nothing_over` naming the bound, with `from` 0, and nothing is written",
    given
);

check!(
    ALL_NO_QUARANTINE = all_or_nothing_with_quarantine_is_invalid,
    "125: a call that asks both `all_or_nothing` and `quarantine_refused` is refused `all_or_nothing_quarantine` as invalid, and appends nothing"
);

/// `doc`, a source's `body` and an author's `verdict`; `fact`, a record
/// of two source fields written once, and an author's `note` that admits
/// the source `wire`.
async fn declared(l: &Lake) -> Held {
    l.declare(type_decl(
        "doc",
        vec![
            sourced("body", StorageKind::Text),
            field("verdict", StorageKind::Text),
        ],
    ))
    .await?;
    let note = FieldDecl {
        admits: vec!["wire".into()],
        ..field("note", StorageKind::Text)
    };
    let fields = vec![
        sourced("a", StorageKind::Text),
        sourced("b", StorageKind::Text),
        note,
    ];
    l.declare(TypeDecl {
        insert_only: true,
        ..type_decl("fact", fields)
    })
    .await?;
    Ok(())
}

/// A `doc` from `wire`, expecting `v` where given.
fn doc(key: &str, body: &str, v: Option<u64>) -> SourceRecord {
    SourceRecord {
        expected_version: v.map(Version),
        ..source_record("doc", key, json!({"body": body}))
    }
}

/// A `fact` from `wire`.
fn fact(key: &str, fields: Value, v: Option<u64>) -> SourceRecord {
    SourceRecord {
        expected_version: v.map(Version),
        ..source_record("fact", key, fields)
    }
}

/// `records` fed from `wire` by `who` under `opts`.
async fn fed(
    l: &Lake,
    who: &Principal,
    opts: IngestOpts,
    records: Vec<SourceRecord>,
) -> lakelands_api::Result<Vec<Committed>> {
    ingest_all_with(l.cat.as_ref(), who, &"wire".into(), opts, records).await
}

fn whole() -> IngestOpts {
    IngestOpts {
        whole_records: true,
        ..IngestOpts::default()
    }
}

fn all_or_nothing(window: Option<u32>) -> IngestOpts {
    IngestOpts {
        all_or_nothing: true,
        commit_window: window,
        ..IngestOpts::default()
    }
}

/// What a refused record's answer says: its place and window start, and
/// the refusal under the wrapper.
fn refusal(e: &Error) -> (Option<(u64, u64, String)>, &Error) {
    match e {
        Error::Ingested {
            index,
            from,
            record: RecordName::Of { key, .. },
            ..
        } => (Some((*index, *from, key.to_string())), e.unwrapped()),
        _ => (None, e.unwrapped()),
    }
}

/// Whether `e` refuses a record at `index`, `key`, from `from`, as a
/// conflict of `expected` against `actual`.
fn conflicts(e: &Error, at: (u64, u64, &str), expected: u64, actual: u64) -> bool {
    let (place, inner) = refusal(e);
    place == Some((at.0, at.1, at.2.to_string()))
        && matches!(inner, Error::Conflict { expected: x, actual: y } if (x.0, y.0) == (expected, actual))
}

/// Whether `e` refuses a record at `index`, `key`, from `from`, as
/// written once.
fn written_once(e: &Error, at: (u64, u64, &str)) -> bool {
    let (place, inner) = refusal(e);
    place == Some((at.0, at.1, at.2.to_string()))
        && matches!(
            inner.case().map(|s| &s.case),
            Some(Case::WrittenOnce { .. })
        )
}

async fn version(l: &Lake, ty: &str, key: &str) -> Result<u64, Failure> {
    Ok(l.read(ty, key).await?.version.0)
}

/// The stream indexes the windows found held.
fn held(windows: &[Committed]) -> Vec<u64> {
    windows.iter().flat_map(|w| w.held.clone()).collect()
}

async fn expected_version_zero_writes_a_free_key(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let w = l
        .ingest("wire", vec![doc("k1", "a", Some(0))])
        .await
        .must("a free key at 0")?;
    ensure!(
        committed(&w) == (1, 0),
        "`Version(0)` on a free key writes it: {w:?}"
    );
    ensure!(
        version(&l, "doc", "k1").await? == 1,
        "the record is at version 1"
    );
    let again = l.ingest("wire", vec![doc("k1", "b", Some(0))]).await;
    ensure!(
        matches!(&again, Err(e) if conflicts_plain(e, 0, 1)),
        "`Version(0)` on a key at version 1 is `conflict` {{ expected 0, actual 1 }}: {again:?}"
    );
    Ok(())
}

/// Whether `e` is a conflict of `expected` against `actual`, as the call
/// without a stream's wrapper answers it.
fn conflicts_plain(e: &Error, expected: u64, actual: u64) -> bool {
    matches!(e.unwrapped(), Error::Conflict { expected: x, actual: y } if (x.0, y.0) == (expected, actual))
}

async fn a_wrong_expected_version_is_conflict_with_index_and_record(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.upsert("doc", "k1", json!({"verdict": "v1"})).await?;
    l.upsert("doc", "k1", json!({"verdict": "v2"})).await?;
    let before = store.head().await.must("reading the head")?;
    let stale = vec![doc("x1", "a", None), doc("k1", "b", Some(1))];
    let said = fed(&l, &l.own, IngestOpts::default(), stale).await;
    let e = refused_unmoved(store.as_ref(), before, "a stale version", said).await?;
    ensure!(
        conflicts(&e, (1, 0, "k1"), 1, 2),
        "version 1 against 2 is `conflict` naming index 1, from 0 and `k1`: {e:?}"
    );
    ensure!(
        l.read("doc", "x1").await.is_err(),
        "its window's first record is not written"
    );
    let w = l
        .ingest("wire", vec![doc("k1", "b", Some(2))])
        .await
        .must("the right version")?;
    ensure!(
        committed(&w) == (1, 0) && version(&l, "doc", "k1").await? == 3,
        "the right version writes: {w:?}"
    );
    Ok(())
}

async fn a_retired_record_counts(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.upsert("doc", "k1", json!({"verdict": "v"})).await?;
    let gone = l.retire("doc", "k1").await?;
    let Outcome::Applied {
        version: Some(at), ..
    } = gone
    else {
        fail!("retiring a record answers its version: {gone:?}");
    };
    for expected in [0, at.0 - 1] {
        let before = store.head().await.must("reading the head")?;
        let said = l.ingest("wire", vec![doc("k1", "b", Some(expected))]).await;
        let e = refused_unmoved(store.as_ref(), before, "a retired key", said).await?;
        ensure!(
            conflicts_plain(&e, expected, at.0),
            "`Version({expected})` on a record retired at {at} is `conflict` naming it: {e:?}"
        );
    }
    Ok(())
}

async fn an_earlier_record_of_the_window_sets_the_version(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let ok = vec![
        doc("k1", "a", Some(0)),
        doc("k1", "b", Some(1)),
        doc("k1", "c", Some(2)),
    ];
    let w = l
        .ingest("wire", ok)
        .await
        .must("three records of one key, each at the version before")?;
    ensure!(
        committed(&w) == (3, 0) && version(&l, "doc", "k1").await? == 3,
        "each record is compared with the version the one before gave: {w:?}"
    );
    let before = store.head().await.must("reading the head")?;
    let twice = vec![doc("k2", "a", Some(0)), doc("k2", "b", Some(0))];
    let said = fed(&l, &l.own, IngestOpts::default(), twice).await;
    let e = refused_unmoved(store.as_ref(), before, "a second free key", said).await?;
    ensure!(
        conflicts(&e, (1, 0, "k2"), 0, 1),
        "`Version(0)` after a record of the key in the window is `conflict` 0 against 1: {e:?}"
    );
    Ok(())
}

async fn an_unadmitted_record_is_compared_as_none(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.ingest("wire", vec![doc("h1", "a", None)])
        .await
        .must("writing the held key")?;
    restrict(store.as_ref(), "doc", "h1", "held").await?;
    let feeder = principal(
        store.as_ref(),
        PrincipalKind::Agent,
        "feeder",
        serde_json::from_value(json!({"default": "write", "ingest": true})).unwrap(),
    );
    let mut said = Vec::new();
    for key in ["h1", "free"] {
        let before = store.head().await.must("reading the head")?;
        let fed = fed(
            &l,
            &feeder,
            IngestOpts::default(),
            vec![doc(key, "b", Some(1))],
        )
        .await;
        said.push(refused_unmoved(store.as_ref(), before, key, fed).await?);
    }
    ensure!(
        conflicts_plain(&said[0], 1, 0) && conflicts_plain(&said[1], 1, 0),
        "a key held from its writer and a key that does not exist are both `conflict` 1 against 0: {said:?}"
    );
    Ok(())
}

async fn a_held_record_is_held_whatever_its_version(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.ingest("wire", vec![doc("k1", "a", None)])
        .await
        .must("the first sending")?;
    l.upsert("doc", "k1", json!({"verdict": "moved"})).await?;
    for v in [Some(1), Some(2), Some(9), Some(0)] {
        let w = l
            .ingest("wire", vec![doc("k1", "a", v)])
            .await
            .must("a record already held")?;
        ensure!(
            committed(&w) == (0, 1) && held(&w) == [0],
            "an unchanged record naming {v:?} is held, not compared: {w:?}"
        );
    }
    let before = store.head().await.must("reading the head")?;
    let said = l.ingest("wire", vec![doc("k1", "b", Some(1))]).await;
    let e = refused_unmoved(
        store.as_ref(),
        before,
        "a changed record at a stale version",
        said,
    )
    .await?;
    ensure!(
        conflicts_plain(&e, 1, 2),
        "a record that changed is compared: {e:?}"
    );
    Ok(())
}

async fn whole_records_equal_is_held_and_indexed(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let one = fact("f1", json!({"a": "1", "b": "2"}), None);
    l.ingest("wire", vec![one.clone()])
        .await
        .must("the first sending")?;
    let again = vec![
        one.clone(),
        fact("f2", json!({"a": "3"}), None),
        one.clone(),
        one,
    ];
    for window in [None, Some(1)] {
        let opts = IngestOpts {
            commit_window: window,
            ..whole()
        };
        let mut sent = again.clone();
        sent[1].key = format!("f2-{window:?}").into();
        let w = fed(&l, &l.own, opts, sent).await.must("a re-sent call")?;
        let held = held(&w);
        ensure!(
            held == [0, 2, 3] && held.len() as u32 == committed(&w).1 && committed(&w).0 == 1,
            "at a window of {window:?} the three equal records are held at 0, 2 and 3 and one is written: {w:?}"
        );
    }
    Ok(())
}

async fn whole_records_differing_either_way_is_written_once(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.ingest("wire", vec![fact("f1", json!({"a": "1", "b": "2"}), None)])
        .await
        .must("f1")?;
    l.ingest("wire", vec![fact("f2", json!({"a": "1"}), None)])
        .await
        .must("f2")?;
    let fewer = fact("f1", json!({"a": "1"}), None);
    let w = l
        .ingest("wire", vec![fewer.clone()])
        .await
        .must("fewer fields without the switch")?;
    ensure!(
        committed(&w) == (0, 1),
        "without the switch fewer fields is a duplicate: {w:?}"
    );
    for (what, rec) in [
        ("a field fewer", fewer),
        (
            "a field more",
            fact("f2", json!({"a": "1", "b": "2"}), None),
        ),
    ] {
        let before = store.head().await.must("reading the head")?;
        let said = fed(&l, &l.own, whole(), vec![rec.clone()]).await;
        let e = refused_unmoved(store.as_ref(), before, what, said).await?;
        ensure!(
            written_once(&e, (0, 0, rec.key.as_str())),
            "{what} is `written_once`: {e:?}"
        );
    }
    Ok(())
}

async fn an_absent_field_equals_a_null_one(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.ingest("wire", vec![fact("f1", json!({"a": "1"}), None)])
        .await
        .must("f1")?;
    l.ingest("wire", vec![fact("f2", json!({"a": "1", "b": null}), None)])
        .await
        .must("f2")?;
    let sent = vec![
        fact("f1", json!({"a": "1", "b": null}), None),
        fact("f2", json!({"a": "1"}), None),
    ];
    let w = fed(&l, &l.own, whole(), sent)
        .await
        .must("absent and null")?;
    ensure!(
        committed(&w) == (0, 2) && held(&w) == [0, 1],
        "a field absent and a field `null` are equal, either way: {w:?}"
    );
    Ok(())
}

async fn authored_fields_compared_only_when_named(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.ingest("wire", vec![fact("f1", json!({"a": "1"}), None)])
        .await
        .must("f1")?;
    l.upsert("fact", "f1", json!({"note": "mine"})).await?;
    let w = fed(
        &l,
        &l.own,
        whole(),
        vec![fact("f1", json!({"a": "1"}), None)],
    )
    .await
    .must("unnamed")?;
    ensure!(
        committed(&w) == (0, 1) && held(&w) == [0],
        "an author's `note`, not named, does not make the record differ: {w:?}"
    );
    Ok(())
}

async fn insert_only_order_duplicate_then_version_then_standing(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let first = fact("f1", json!({"a": "1"}), None);
    l.ingest("wire", vec![first]).await.must("f1")?;
    let same = fed(
        &l,
        &l.own,
        IngestOpts::default(),
        vec![fact("f1", json!({"a": "1"}), Some(0))],
    )
    .await;
    let same = same.must("a duplicate naming `Version(0)`")?;
    ensure!(
        committed(&same) == (0, 1),
        "the duplicate test comes first: {same:?}"
    );
    for (v, expected) in [
        (Some(0), Some(0)),
        (Some(7), Some(7)),
        (Some(1), None),
        (None, None),
    ] {
        let before = store.head().await.must("reading the head")?;
        let said = l
            .ingest("wire", vec![fact("f1", json!({"a": "2"}), v)])
            .await;
        let e = refused_unmoved(store.as_ref(), before, "a differing record", said).await?;
        let ok = match expected {
            Some(x) => conflicts_plain(&e, x, 1),
            None => matches!(e.case().map(|s| &s.case), Some(Case::WrittenOnce { .. })),
        };
        ensure!(
            ok,
            "naming {v:?} a differing record is `conflict` unless it names version 1: {e:?}"
        );
    }
    Ok(())
}

async fn all_or_nothing_writes_one_position_or_nothing(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let docs = |p: &str| {
        (0..5)
            .map(|i| doc(&format!("{p}{i}"), "x", None))
            .collect::<Vec<_>>()
    };
    let cut = fed(
        &l,
        &l.own,
        IngestOpts {
            commit_window: Some(2),
            ..Default::default()
        },
        docs("a"),
    )
    .await;
    let cut = cut.must("five records at a window of 2")?;
    ensure!(
        cut.len() == 3,
        "without the switch a window of 2 cuts five records in three: {cut:?}"
    );
    let all = fed(&l, &l.own, all_or_nothing(Some(8)), docs("b"))
        .await
        .must("all or nothing")?;
    ensure!(
        all.len() == 1 && committed(&all) == (5, 0),
        "one window of five: {all:?}"
    );
    windows_reach_head(store.as_ref(), &all, "an all-or-nothing call").await?;
    let mut bad = docs("c");
    bad.truncate(3);
    bad.push(source_record("doc", "c3", json!({"verdict": "no"})));
    let before = store.head().await.must("reading the head")?;
    let said = fed(&l, &l.own, all_or_nothing(None), bad).await;
    refused_unmoved(store.as_ref(), before, "a call with a refused record", said).await?;
    ensure!(
        l.read("doc", "c0").await.is_err(),
        "nothing of a refused call is written"
    );
    Ok(())
}

async fn all_or_nothing_names_the_refused_record_from_zero(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    l.ingest("wire", vec![fact("f1", json!({"a": "1"}), None)])
        .await
        .must("f1")?;
    let mut stream: Vec<_> = (0..4).map(|i| doc(&format!("d{i}"), "x", None)).collect();
    stream.push(doc("d4", "x", Some(5)));
    stream.push(doc("d5", "x", Some(6)));
    let without = IngestOpts {
        commit_window: Some(2),
        ..Default::default()
    };
    let said = fed(&l, &l.own, without, stream.clone()).await;
    ensure!(
        matches!(&said, Err(e) if conflicts(e, (4, 4, "d4"), 5, 0)),
        "without the switch the window begins at 4: {said:?}"
    );
    ensure!(
        l.read("doc", "d3").await.is_ok(),
        "and the windows before it are written"
    );
    let key = |s: &str| format!("{s}-n");
    for r in &mut stream {
        r.key = key(r.key.as_str()).into();
    }
    for window in [Some(6), Some(8), None] {
        let before = store.head().await.must("reading the head")?;
        let said = fed(&l, &l.own, all_or_nothing(window), stream.clone()).await;
        let e = refused_unmoved(store.as_ref(), before, "an all-or-nothing call", said).await?;
        ensure!(
            conflicts(&e, (4, 0, "d4-n"), 5, 0),
            "at {window:?} the first refused record is named from 0: {e:?}"
        );
    }
    let before = store.head().await.must("reading the head")?;
    let pair = vec![doc("n1", "x", None), fact("f1", json!({"a": "2"}), None)];
    let said = fed(&l, &l.own, all_or_nothing(None), pair).await;
    let e = refused_unmoved(store.as_ref(), before, "a written-once record", said).await?;
    ensure!(
        written_once(&e, (1, 0, "f1")) && l.read("doc", "n1").await.is_err(),
        "{e:?}"
    );
    Ok(())
}

async fn all_or_nothing_over_bound(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let docs = |n: u32| {
        (0..n)
            .map(|i| doc(&format!("o{n}-{i}"), "x", None))
            .collect::<Vec<_>>()
    };
    let over = |e: &Error, max: u32, index: u64| {
        let (place, inner) = refusal(e);
        place.map(|p| (p.0, p.1)) == Some((index, 0))
            && inner.case().map(|s| &s.case) == Some(&Case::AllOrNothingOver { max })
    };
    let w = fed(&l, &l.own, all_or_nothing(Some(3)), docs(3))
        .await
        .must("exactly the bound")?;
    ensure!(
        w.len() == 1 && committed(&w) == (3, 0),
        "three at a bound of 3 are written: {w:?}"
    );
    let before = store.head().await.must("reading the head")?;
    let said = fed(&l, &l.own, all_or_nothing(Some(3)), docs(4)).await;
    let e = refused_unmoved(store.as_ref(), before, "one past the bound", said).await?;
    ensure!(
        over(&e, 3, 3),
        "the fourth record is `all_or_nothing_over` 3, from 0: {e:?}"
    );
    ensure!(l.read("doc", "o4-0").await.is_err(), "nothing is written");
    let lower = Limits {
        commit_window_events: 4,
        commit_window_max: 4,
        ..limits()
    };
    let store = (given.relimit)(store, Seams::default(), lower)
        .await
        .map_err(|e| Failure::new(format!("a lake with a ceiling of 4: {e}")))?;
    let l = Lake::of(store.as_ref());
    let w = fed(&l, &l.own, all_or_nothing(None), docs(4))
        .await
        .must("the lake's bound")?;
    ensure!(
        w.len() == 1 && committed(&w) == (4, 0),
        "four at the lake's ceiling of 4 are written: {w:?}"
    );
    let said = fed(&l, &l.own, all_or_nothing(None), docs(5)).await;
    ensure!(
        matches!(&said, Err(e) if over(e, 4, 4)),
        "five are refused naming 4: {said:?}"
    );
    Ok(())
}

async fn all_or_nothing_with_quarantine_is_invalid(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    declared(&l).await?;
    let both = IngestOpts {
        quarantine_refused: true,
        ..all_or_nothing(None)
    };
    let before = store.head().await.must("reading the head")?;
    let said = fed(&l, &l.own, both, vec![doc("q1", "x", None)]).await;
    let e = refused_unmoved(store.as_ref(), before, "both switches", said).await?;
    ensure!(
        invalid_case(e.unwrapped()) == Some(&Case::AllOrNothingQuarantine),
        "asking both is refused `all_or_nothing_quarantine`: {e:?}"
    );
    Ok(())
}
