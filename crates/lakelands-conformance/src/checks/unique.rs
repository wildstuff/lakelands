//! Unique fields
//! (`docs/decisions/133-a-type-may-declare-fields-no-two-records-in-force-share-and-a-write-may-address-a-record-by-them.md`):
//! no two records in force hold the same values of a uniqueness. The walk
//! a declaration runs is in [`super::unique_walk`] and the addressed write
//! in [`super::addressed`]; here are the declaration, the refusal of a
//! write and what frees a value.

use lakelands_api::ontology::UniqueDecl;
use lakelands_api::write::{ProposedWrite, Selection};
use lakelands_api::{ConstraintName, DeliveryId, IngestOpts};

use super::constraints::{case_of, try_declare};
use super::quarantine::{fed, kept};
use crate::fixture::{
    committed, field_access, get_at, head_unmoved, patch, principal, reopen_with_keys,
    source_record, try_upsert,
};
use crate::prelude::*;

check! { UNIQUE_DECLARATION = a_uniqueness_is_refused_unless_its_fields_can_be_compared, "133: a uniqueness naming no field, one twice, an undeclared one, a derived, function or view field, a `json` one, only booleans and dates, or named as another uniqueness or constraint is, is refused, as is a borrowed reference in one; one with a text field beside them is taken" }
check! { UNIQUE_HELD = a_second_record_in_force_may_not_hold_a_uniquenesss_values, "133: a write that would leave a second record in force with a uniqueness's values is refused `unique_held` naming the first, not the value, and appends nothing; text is compared exactly, a number or decimal by its value; a record lacking or nulling a field claims nothing; the holder rewrites itself; retiring it frees the values, and a retired record is judged when revived" }
check! { UNIQUE_UNSHOWN = a_holder_the_caller_may_not_read_is_not_named, "133: the refusal names no holder, `unshown`, to a caller whose sight of rows does not answer it, and to one who may not read a field of the uniqueness, an addressed write included" }
check! { UNIQUE_UNIT = a_uniqueness_is_judged_over_what_a_unit_leaves, "133: a uniqueness is judged at the end of its unit: a window that swaps two values lands, one that claims a value twice is refused whole, `accept_many` refuses two claims of one value" }
check! { UNIQUE_ADDRESSED = an_addressed_record_meets_the_holder_as_a_named_write_does, "133 and 125: a later record of a window finds by address the one an earlier record created; on an `insert_only` type the same values sent again are a duplicate and others are refused `written_once`; a patch whose key field is not the holder's is refused `key_disagrees`" }
check! { UNIQUE_FREED = a_value_is_free_once_it_is_purged_taken_back_erased_or_forgotten, "133, 115 and 058: a value is free for another record once its holder is purged, or once the value is taken back, erased or its source forgotten, the record staying in force", reopens }
check! { UNIQUE_AS_OF = a_read_as_of_shows_who_held_a_value_then, "133: a value that moved from one record to another reads on the first `as_of` before and on the second at the head" }
check! { UNIQUE_REBUILT = a_rebuilt_lake_still_holds_its_uniquenesses, "133: after a rebuild a held value is still refused, over several fields" }
check! { UNIQUE_QUARANTINED = an_ingest_quarantines_the_record_that_brings_a_duplicate, "133 and 085: with `quarantine_refused`, a delivery in which a record repeats a value held in force, or one an earlier record of it brought, quarantines that record `unique_held` and lands the rest; without it the delivery is refused whole and writes nothing" }

/// `decl`, unique by `fields` under the name `by_code`.
fn unique(mut decl: TypeDecl, fields: &[&str]) -> TypeDecl {
    decl.unique = vec![UniqueDecl {
        name: "by_code".into(),
        fields: fields.iter().map(|f| (*f).into()).collect(),
    }];
    decl
}

/// A type of these authored text fields, unique by `by`.
fn authored(name: &str, fields: &[&str], by: &[&str]) -> TypeDecl {
    let fields = fields.iter().map(|f| field(f, StorageKind::Text));
    unique(type_decl(name, fields.collect()), by)
}

/// A type of these text fields a source writes, unique by `code`.
fn coded(name: &str, fields: &[&str]) -> TypeDecl {
    let fields = fields.iter().map(|f| sourced(f, StorageKind::Text));
    unique(type_decl(name, fields.collect()), &["code"])
}

/// Whether `said` is refused `unique_held` for the record `key` of `ty`,
/// naming `holder`, or `unshown` with none.
fn held<T>(said: &lakelands_api::Result<T>, ty: &str, key: &str, holder: Option<&str>) -> bool {
    let want = Case::UniqueHeld {
        unique: "by_code".into(),
        ty: Box::new(ty.into()),
        key: Box::new(key.into()),
        holder: holder.map(|h| Box::new(h.into())),
        unshown: holder.is_none(),
    };
    matches!(said, Err(e) if e.unwrapped().case().map(|s| &s.case) == Some(&want))
}

/// An upsert as the owner, answering the store's raw result.
async fn put(l: &Lake, ty: &str, key: &str, fields: Value) -> lakelands_api::Result<Outcome> {
    try_upsert(l.cat.as_ref(), &l.own, ty, key, fields).await
}

/// An upsert as `who` that must be refused for `holder`, appending nothing.
async fn refused(
    l: &Lake,
    store: &Store,
    who: &Principal,
    (ty, key): (&str, &str),
    fields: Value,
    holder: Option<&str>,
) -> Held {
    let what = format!("`{ty}` `{key}` {fields}");
    let before = store.head().await.must("reading the head")?;
    let said = try_upsert(l.cat.as_ref(), who, ty, key, fields).await;
    ensure!(held(&said, ty, key, holder), "{what}: {said:?}");
    head_unmoved(store.as_ref(), before, &what).await
}

async fn a_uniqueness_is_refused_unless_its_fields_can_be_compared(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let col = |n: &str, k: &str| json!({"name": n, "type": {"kind": k}, "authority": "authored"});
    let derived = json!({"name": "d", "type": {"kind": "text"}, "authority": "derived",
        "derived": "a", "depends_on": ["a"]});
    let same = json!({"declare": "function", "name": "same", "backing": "expr", "expr": "a",
        "inputs": [{"name": "a", "type": {"kind": "text"}}]});
    l.declare_json(same).await?;
    let computed = json!({"name": "same", "type": {"kind": "text"}, "authority": "derived",
        "function": "same", "depends_on": ["a"]});
    let fields = json!([
        col("a", "text"),
        col("j", "json"),
        col("flag", "boolean"),
        col("day", "date"),
        col("at", "date_time"),
        derived,
        computed
    ]);
    let ty = |unique: Value| {
        json!({"declare": "type", "name": "t", "key": ["a"],
        "fields": fields, "unique": unique})
    };
    let u = |fields: &[&str]| json!({"name": "u", "fields": fields});
    let name = || ConstraintName::from("u");
    let undeclared = |f: &str| (name(), FieldName::from(f));
    let cases = [
        (vec![u(&[])], Case::UniqueNoField { unique: name() }),
        (vec![u(&["a", "a"])], {
            let (unique, field) = undeclared("a");
            Case::UniqueFieldTwice { unique, field }
        }),
        (vec![u(&["x"])], {
            let (unique, field) = undeclared("x");
            Case::UniqueFieldUndeclared { unique, field }
        }),
        (vec![u(&["d"])], {
            let (unique, field) = undeclared("d");
            Case::UniqueFieldNotStored { unique, field }
        }),
        (vec![u(&["same"])], {
            let (unique, field) = undeclared("same");
            Case::UniqueFieldNotStored { unique, field }
        }),
        (vec![u(&["j"])], {
            let (unique, field) = undeclared("j");
            let kind = StorageKind::Json;
            Case::UniqueFieldKind {
                unique,
                field,
                kind,
            }
        }),
        (
            vec![u(&["flag", "day", "at"])],
            Case::UniqueUnindexed { unique: name() },
        ),
        (
            vec![u(&["a"]), u(&["flag", "a"])],
            Case::UniqueNameTaken { unique: name() },
        ),
    ];
    for (unique, want) in cases {
        let said = try_declare(&l, ty(json!(unique))).await?;
        ensure!(case_of(&said) == Some(&want), "{want:?}: {said:?}");
    }
    let mut constrained = ty(json!([u(&["a"])]));
    constrained["constraints"] = json!([{"name": "u", "holds": "a != ''"}]);
    let said = try_declare(&l, constrained).await?;
    let want = Case::UniqueNameTaken { unique: name() };
    ensure!(
        case_of(&said) == Some(&want),
        "a constraint's name: {said:?}"
    );
    let view = json!({"declare": "type", "name": "by_a", "key": ["a"],
        "fields": [{"name": "a", "type": {"kind": "text"}}],
        "view": {"source": "t", "group_by": ["a"], "measures": []}, "unique": [u(&["a"])]});
    l.declare_json(ty(json!([u(&["a", "flag", "day"])])))
        .await?;
    let said = try_declare(&l, view).await?;
    let (unique, field) = undeclared("a");
    let want = Case::UniqueFieldNotStored { unique, field };
    ensure!(case_of(&said) == Some(&want), "a view's: {said:?}");
    let far = json!({"declare": "borrow", "name": "far", "lender": "other",
        "key": [{"name": "id", "kind": "text"}]});
    l.declare_json(far).await?;
    let link = json!({"name": "r", "type": {"kind": "reference", "target": "far"},
        "authority": "authored"});
    let pointing = json!({"declare": "type", "name": "near", "key": ["id"],
        "fields": [col("id", "text"), link], "unique": [u(&["r"])]});
    let said = try_declare(&l, pointing).await?;
    ensure!(
        matches!(case_of(&said), Some(Case::BorrowedReference { .. })),
        "a borrowed reference: {said:?}"
    );
    Ok(())
}

async fn a_second_record_in_force_may_not_hold_a_uniquenesss_values(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(authored("acct", &["code", "team"], &["code"]))
        .await?;
    l.declare(authored("pair", &["a", "b"], &["a", "b"]))
        .await?;
    let code = "Zq-caf\u{e9}";
    l.upsert("acct", "h1", json!({"code": code})).await?;
    let before = store.head().await.must("reading the head")?;
    let said = put(&l, "acct", "h2", json!({"code": code})).await;
    ensure!(
        held(&said, "acct", "h2", Some("h1")),
        "the second: {said:?}"
    );
    let said = format!("{said:?}");
    ensure!(!said.contains(code), "the value is not named: {said}");
    head_unmoved(store.as_ref(), before, "a second holder").await?;
    l.upsert("acct", "h1", json!({"code": code, "team": "x"}))
        .await?;
    let free = [
        ("h2", json!({"code": format!(" {code}")})),
        ("h3", json!({"code": "zq-caf\u{e9}"})),
        ("h4", json!({"code": "Zq-cafe\u{301}"})),
        ("n1", json!({"team": "x"})),
        ("n2", json!({"code": null})),
        ("n3", json!({"code": null})),
    ];
    for (key, fields) in free {
        l.upsert("acct", key, fields).await?;
    }
    let own = &l.own;
    let moved = json!({"code": code, "team": "z"});
    refused(&l, &store, own, ("acct", "h2"), moved.clone(), Some("h1")).await?;
    l.upsert("acct", "h2", json!({"team": "y"})).await?;
    l.retire("acct", "h1").await?;
    l.upsert("acct", "h3", moved.clone()).await?;
    refused(&l, &store, own, ("acct", "h1"), moved, Some("h3")).await?;
    for (key, fields) in [
        ("p1", json!({"a": "1", "b": "2"})),
        ("p2", json!({"a": "1", "b": "3"})),
        ("p3", json!({"a": "1"})),
        ("p4", json!({"a": "1"})),
        ("p5", json!({"a": "4", "b": "2"})),
    ] {
        l.upsert("pair", key, fields).await?;
    }
    let both = json!({"a": "1", "b": "2"});
    refused(&l, &store, own, ("pair", "p3"), both, Some("p1")).await?;
    for (ty, kind, first, same) in [
        ("num", StorageKind::Number, json!(1), json!(1.0)),
        (
            "dec",
            StorageKind::Decimal,
            json!("12450.00"),
            json!("12450"),
        ),
    ] {
        l.declare(unique(type_decl(ty, vec![field("code", kind)]), &["code"]))
            .await?;
        l.upsert(ty, "h1", json!({ "code": first })).await?;
        let again = json!({ "code": same });
        refused(&l, &store, own, (ty, "h2"), again, Some("h1")).await?;
    }
    for (ty, kind, one, other) in [
        ("flag", StorageKind::Boolean, json!(true), json!(false)),
        (
            "day",
            StorageKind::Date,
            json!("2026-01-01"),
            json!("2026-01-02"),
        ),
        (
            "at",
            StorageKind::DateTime,
            json!("2026-01-01T00:00:00Z"),
            json!("2026-01-01T00:00:01Z"),
        ),
    ] {
        let fields = vec![field("a", StorageKind::Text), field("v", kind)];
        l.declare(unique(type_decl(ty, fields), &["a", "v"]))
            .await?;
        l.upsert(ty, "h1", json!({"a": "1", "v": one})).await?;
        l.upsert(ty, "h2", json!({"a": "1", "v": other})).await?;
        let again = json!({"a": "1", "v": one});
        refused(&l, &store, own, (ty, "h3"), again, Some("h1")).await?;
    }
    Ok(())
}

async fn a_holder_the_caller_may_not_read_is_not_named(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(authored("acct", &["code", "team"], &["code"]))
        .await?;
    l.declare(authored("pair", &["a", "b", "c"], &["a", "b"]))
        .await?;
    l.upsert("acct", "h1", json!({"code": "A", "team": "blue"}))
        .await?;
    let grants = json!({"default": "write",
        "types": {"acct": {"only": {"team": "red"}}}});
    let grants = serde_json::from_value(grants).doing("the grants do not read")?;
    let red = principal(store.as_ref(), PrincipalKind::Agent, "red", grants);
    let fields = json!({"code": "A", "team": "red"});
    refused(&l, &store, &red, ("acct", "c1"), fields.clone(), None).await?;
    let (ty, key) = (TypeName::from("acct"), RecordKey::from("c1"));
    let opts = WriteOpts {
        by: Some("by_code".into()),
        ..WriteOpts::default()
    };
    let said = l.cat.upsert(&red, &ty, &key, patch(fields), opts).await;
    ensure!(held(&said, "acct", "c1", None), "addressed: {said:?}");
    l.upsert("pair", "p1", json!({"a": "x", "b": "y"})).await?;
    l.upsert("pair", "p2", json!({"a": "x", "b": "z"})).await?;
    let may = [("a", Access::Masked), ("b", Access::Write)];
    let blind = field_access(store.as_ref(), "blind", "pair", &may);
    let b = json!({"b": "y"});
    refused(&l, &store, &blind, ("pair", "p2"), b.clone(), None).await?;
    refused(&l, &store, &l.own, ("pair", "p2"), b, Some("p1")).await
}

/// `records` of `tag`, each a key and its `code`.
fn tags(records: &[(&str, &str)]) -> Vec<SourceRecord> {
    let tag = |(k, c): &(&str, &str)| source_record("tag", k, json!({"code": c}));
    records.iter().map(tag).collect()
}

async fn a_uniqueness_is_judged_over_what_a_unit_leaves(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(coded("tag", &["code"])).await?;
    l.declare(authored("acct", &["code"], &["code"])).await?;
    let first = l.ingest("erp", tags(&[("t1", "A"), ("t2", "B")])).await;
    first.must("seeding")?;
    let swap = l.ingest("erp", tags(&[("t1", "B"), ("t2", "A")])).await;
    swap.must("a swap")?;
    let before = store.head().await.must("reading the head")?;
    let twice = l.ingest("erp", tags(&[("t3", "C"), ("t4", "C")])).await;
    ensure!(
        matches!(case_of(&twice), Some(Case::UniqueHeld { .. })),
        "two claims in one window: {twice:?}"
    );
    head_unmoved(store.as_ref(), before, "two claims").await?;

    let mut ids = Vec::new();
    for key in ["p1", "p2"] {
        let write = ProposedWrite::Upsert {
            ty: "acct".into(),
            key: key.into(),
            patch: patch(json!({"code": "A"})),
            opts: WriteOpts::default(),
        };
        let said = l.cat.propose(&l.own, write, "claim".into()).await;
        let said = said.must("proposing")?;
        let Outcome::Proposed { proposal, .. } = said else {
            fail!("proposed on request: {said:?}");
        };
        ids.push(proposal);
    }
    let said = l.cat.accept_many(&l.own, &ids).await;
    ensure!(
        matches!(&said, Err(Error::Accepting { index: 0, error, .. })
            if matches!(error.case().map(|s| &s.case), Some(Case::UniqueHeld { .. }))),
        "two claims are refused: {said:?}"
    );

    Ok(())
}

async fn an_ingest_quarantines_the_record_that_brings_a_duplicate(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(coded("tag", &["code"])).await?;
    l.ingest("erp", tags(&[("h", "A")])).await.must("seeding")?;
    // 1 repeats a value held in force, 3 one that 2 brought.
    let sent = || {
        tags(&[
            ("t0", "B"),
            ("t1", "A"),
            ("t2", "C"),
            ("t3", "C"),
            ("t4", "D"),
        ])
    };
    let done = fed(&l, &l.own, "erp", kept("dup"), sent()).await;
    let done = done.must("quarantining")?;
    ensure!(
        super::quarantine::indexes(&done) == [1, 3],
        "the duplicates are quarantined: {done:?}"
    );
    for key in ["t0", "t2", "t4"] {
        l.read("tag", key).await?;
    }
    for key in ["t1", "t3"] {
        let said = l.cat.get(&l.own, &"tag".into(), get_at(key, None)).await;
        ensure!(said.is_err(), "`{key}` is not in force: {said:?}");
    }
    let rows = super::quarantine::listed(
        &l,
        &l.own,
        lakelands_api::quarantine::QuarantineFilter::default(),
    )
    .await;
    let rows = rows?;
    ensure!(rows.len() == 2, "two are quarantined: {rows:?}");
    for q in &rows {
        let why = q.refusal.case().map(|s| &s.case);
        ensure!(
            matches!(why, Some(Case::UniqueHeld { .. })),
            "refused unique_held: {q:?}"
        );
    }

    let before = store.head().await.must("reading the head")?;
    let whole = fed(&l, &l.own, "erp", delivered("whole"), sent()).await;
    let said = whole.as_ref().err().and_then(|e| e.unwrapped().case());
    ensure!(
        matches!(said.map(|s| &s.case), Some(Case::UniqueHeld { .. })),
        "refused whole: {whole:?}"
    );
    head_unmoved(store.as_ref(), before, "refused whole").await
}

/// The options of a delivery `delivery` that refuses whole.
fn delivered(delivery: &str) -> IngestOpts {
    IngestOpts {
        delivery: Some(delivery.into()),
        ..IngestOpts::default()
    }
}

/// An addressed record of `ty`.
fn by_code(ty: &str, key: &str, fields: Value) -> SourceRecord {
    SourceRecord {
        by: Some("by_code".into()),
        ..source_record(ty, key, fields)
    }
}

async fn an_addressed_record_meets_the_holder_as_a_named_write_does(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    let log = TypeDecl {
        insert_only: true,
        ..coded("log", &["code", "n"])
    };
    l.declare(log).await?;
    let send = |key: &str, n: &str| by_code("log", key, json!({"code": "A", "n": n}));
    let two = vec![send("c1", "1"), send("c2", "1")];
    let done = l.ingest("erp", two).await.must("one window")?;
    let named: Vec<_> = done.iter().flat_map(|w| w.addressed.clone()).collect();
    ensure!(
        committed(&done) == (1, 1) && named == [(1, RecordKey::from("c1"))],
        "the second finds the first: {done:?}"
    );
    let again = l.ingest("erp", vec![send("c3", "1")]).await;
    let again = again.must("sent again")?;
    ensure!(committed(&again) == (0, 1), "a duplicate: {again:?}");
    let other = l.ingest("erp", vec![send("c4", "2")]).await;
    ensure!(
        matches!(case_of(&other), Some(Case::WrittenOnce { .. })),
        "other values: {other:?}"
    );

    let mut keyed = authored("acct", &["no", "code"], &["code"]);
    keyed.key = vec!["no".into()];
    l.declare(keyed).await?;
    l.upsert("acct", "h1", json!({"no": "h1", "code": "A"}))
        .await?;
    let (ty, key) = (TypeName::from("acct"), RecordKey::from("c1"));
    let sent = patch(json!({"no": "c1", "code": "A"}));
    let opts = WriteOpts {
        by: Some("by_code".into()),
        ..WriteOpts::default()
    };
    let said = l.cat.upsert(&l.own, &ty, &key, sent, opts).await;
    ensure!(
        matches!(case_of(&said), Some(Case::KeyDisagrees { key, .. }) if *key == "h1"),
        "the holder's key disagrees: {said:?}"
    );
    Ok(())
}

async fn a_value_is_free_once_it_is_purged_taken_back_erased_or_forgotten(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (_keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let mut decl = coded("ep", &["code"]);
    decl.fields[0].erasable = true;
    decl.fields.push(field("memo", StorageKind::Text));
    l.declare(decl).await?;
    for act in ["purge", "take_back", "erase", "forget"] {
        let source = SourceId::from(act);
        let first = vec![source_record("ep", act, json!({"code": act}))];
        let opts = IngestOpts {
            delivery: Some(DeliveryId::from(act)),
            ..IngestOpts::default()
        };
        fed(&l, &l.own, act, opts, first).await.must("the holder")?;
        // A hand of its own on the record keeps it in force; a purge
        // refuses a record written by two.
        if act != "purge" {
            l.upsert("ep", act, json!({"memo": "kept"})).await?;
        }
        let next = format!("{act}-next");
        let claim = || vec![source_record("ep", &next, json!({"code": act}))];
        let said = l.ingest("z", claim()).await;
        ensure!(held(&said, "ep", &next, Some(act)), "{act}, held: {said:?}");
        match act {
            "purge" => {
                let done = store.purge_source(&source, None, None).await;
                done.must("purging")?;
            }
            "take_back" => {
                let s = Selection::Delivery(DeliveryId::from(act));
                let done = store.remove_values(&source, &s, false, None).await;
                done.must("taking back")?;
            }
            "erase" => {
                let s = Selection::Record {
                    ty: "ep".into(),
                    key: act.into(),
                    field: Some("code".into()),
                };
                let done = store.erase_values(&s, false, None, false).await;
                done.must("erasing")?;
            }
            _ => {
                let done = store.forget_source(&source, None).await;
                done.must("forgetting")?;
            }
        }
        if act != "purge" {
            let live = l.read("ep", act).await?;
            ensure!(live.key == act, "{act}: the record stays: {live:?}");
        }
        l.ingest("z", claim()).await.must(act)?;
    }
    Ok(())
}

async fn a_read_as_of_shows_who_held_a_value_then(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(authored("acct", &["code"], &["code"])).await?;
    l.upsert("acct", "h1", json!({"code": "A"})).await?;
    let then = store.head().await.must("reading the head")?;
    l.upsert("acct", "h1", json!({"code": "B"})).await?;
    l.upsert("acct", "h2", json!({"code": "A"})).await?;
    let ty = TypeName::from("acct");
    for (key, at) in [("h1", Some(then)), ("h2", None)] {
        let said = l.cat.get(&l.own, &ty, get_at(key, at)).await;
        let said = said.must("reading")?.data;
        let code = said.fields.get("code");
        ensure!(code == Some(&json!("A")), "{key} at {at:?}: {said:?}");
    }
    Ok(())
}

async fn a_rebuilt_lake_still_holds_its_uniquenesses(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare(authored("pair", &["a", "b"], &["a", "b"]))
        .await?;
    l.upsert("pair", "p1", json!({"a": "1", "b": "2"})).await?;
    store.rebuild().await.must("rebuilding")?;
    let both = json!({"a": "1", "b": "2"});
    refused(&l, &store, &l.own, ("pair", "p2"), both, Some("p1")).await?;
    Ok(())
}
