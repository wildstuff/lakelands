//! A declaration that adds or tightens a uniqueness walks the records in
//! force once (lakelands#2206, 133).
//!
//! A type that already holds records sharing a uniqueness's values is
//! refused the declaration, with how many share and the first pairs; the
//! migration of a type carries a rename into the uniqueness, refuses to
//! drop a field one names, and walks nothing when a uniqueness gets a
//! field or is dropped.

use lakelands_api::write::{Declaration, Outcome, ProposedWrite};

use super::constraints::{case_of, try_declare, type_of};
use crate::fixture::field_access;
use crate::prelude::*;

check!(
    UNIQUE_WALK_REFUSED = a_declaration_over_records_that_share_values_is_refused_with_the_pairs,
    "lakelands#2206 and 133: a declaration that adds a uniqueness over records in force that share its values is refused `unique_left_broken`, naming the uniqueness and the type, how many records share, and the first pairs in key order, each later record paired with the first of its group; a retired record, and one without a value, share nothing; the type stays as it was, and the declaration is taken once the records are fixed"
);

check!(
    UNIQUE_WALK_UNSHOWN = a_pair_the_caller_may_not_read_is_counted_and_not_named,
    "lakelands#2206 and 133: a record the declaring caller may not read is counted in `unique_left_broken` and left out of its pairs, `unshown` saying so"
);

check!(
    UNIQUE_WALK_AT_ACCEPT = a_proposed_uniqueness_is_walked_at_its_accept,
    "lakelands#2206 and 133: a proposal that adds a uniqueness is walked when it is accepted and not when it is proposed: records written between the two that share its values refuse the accept `unique_left_broken`, and records that shared them already do not refuse the proposal"
);

check!(
    UNIQUE_MIGRATION_CARRIES_AND_FREES =
        a_migration_carries_a_rename_into_a_uniqueness_and_a_loosening_walks_nothing,
    "lakelands#2206 and 133: a rename a migration makes is carried into the uniqueness that names the field, which still holds under the new name; a migration that drops a field a uniqueness names is refused `unique_field_undeclared`; a declaration that adds a field to a uniqueness walks nothing, and one that drops the uniqueness frees every value"
);

check!(
    UNIQUE_WALK_CANONICAL = a_walk_compares_decimals_and_numbers_in_their_canonical_form,
    "lakelands#2206 and 133: the walk compares a decimal and a number as a write does: `12450.00` and `12450` share a decimal uniqueness, and `12450.0` and `12450` a number one"
);

check!(
    UNIQUE_WALK_KIND_CHANGE =
        a_migration_that_changes_a_fields_kind_walks_the_records_it_leaves_sharing,
    "lakelands#2206 and 133: a migration that changes the kind of a field a uniqueness names walks the records as it converts them, and one that leaves records sharing values in the new kind is refused `unique_left_broken`, appending nothing; with the sharing record retired it is taken"
);

/// A type of `no`, `code` and `region`, with `unique` declared over them.
fn acct(unique: Value) -> Value {
    let field = |n: &str| json!({"name": n, "type": {"kind": "text"}, "authority": "authored"});
    json!({"declare": "type", "name": "acct", "key": ["no"],
        "fields": [field("no"), field("code"), field("region")], "unique": unique})
}

/// The `by_code` uniqueness over `fields`.
fn by_code(fields: &[&str]) -> Value {
    json!([{"name": "by_code", "fields": fields}])
}

/// What a refusal `unique_left_broken` of `acct` says, if that is it.
type Left = (u64, Vec<(String, String)>, bool);

fn left<T>(a: &lakelands_api::Result<T>) -> Option<Left> {
    match case_of(a) {
        Some(Case::UniqueLeftBroken {
            unique,
            ty,
            records,
            pairs,
            unshown,
        }) if unique.as_str() == "by_code" && ty.as_str() == "acct" => {
            let named = |(a, b): &(RecordKey, RecordKey)| (a.to_string(), b.to_string());
            Some((*records, pairs.iter().map(named).collect(), *unshown))
        }
        _ => None,
    }
}

fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

async fn a_declaration_over_records_that_share_values_is_refused_with_the_pairs(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(acct(json!([]))).await?;
    for (k, code) in [("a", "x"), ("b", "x"), ("c", "y"), ("d", "y"), ("e", "y")] {
        l.upsert("acct", k, json!({"no": k, "code": code})).await?;
    }
    l.upsert("acct", "f", json!({"no": "f"})).await?;
    l.upsert("acct", "g", json!({"no": "g"})).await?;
    let a = try_declare(&l, acct(by_code(&["code"]))).await?;
    ensure!(
        left(&a) == Some((5, pairs(&[("a", "b"), ("c", "d"), ("c", "e")]), false)),
        "records that share are counted and paired: {a:?}"
    );
    l.retire("acct", "e").await?;
    let a = try_declare(&l, acct(by_code(&["code"]))).await?;
    ensure!(
        left(&a) == Some((4, pairs(&[("a", "b"), ("c", "d")]), false)),
        "a retired record shares nothing: {a:?}"
    );
    let again = l.upsert("acct", "h", json!({"no": "h", "code": "x"})).await;
    ensure!(
        again.is_ok(),
        "the refused declaration left the type as it was"
    );
    l.retire("acct", "b").await?;
    l.retire("acct", "d").await?;
    l.retire("acct", "h").await?;
    let a = try_declare(&l, acct(by_code(&["code"]))).await?;
    ensure!(a.is_ok(), "fixed, the declaration is taken: {a:?}");
    Ok(())
}

async fn a_pair_the_caller_may_not_read_is_counted_and_not_named(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(acct(json!([]))).await?;
    for (k, code) in [("a", "x"), ("b", "x"), ("c", "y"), ("d", "y")] {
        l.upsert("acct", k, json!({"no": k, "code": code, "region": "r"}))
            .await?;
    }
    let mut who = field_access(
        store.as_ref(),
        "keeper",
        "acct",
        &[("region", Access::Masked)],
    );
    (who.grants.schema, who.grants.restricted) = (true, true);
    let d: Declaration = serde_json::from_value(acct(by_code(&["code", "region"])))
        .doing("the check's declaration does not read")?;
    let a = l.cat.declare(&who, d).await;
    let seen = left(&a);
    ensure!(
        matches!(&seen, Some((4, p, true)) if p.is_empty()),
        "a pair over a field the caller may not read is counted and not named: {a:?}"
    );
    Ok(())
}

async fn a_proposed_uniqueness_is_walked_at_its_accept(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(acct(json!([]))).await?;
    l.upsert("acct", "a", json!({"no": "a", "code": "x"}))
        .await?;
    l.upsert("acct", "b", json!({"no": "b", "code": "x"}))
        .await?;
    let to = type_of(acct(by_code(&["code"])))?;
    let write = ProposedWrite::Declare {
        declarations: vec![Declaration::Type(to)],
        plan: None,
    };
    let sent = l.cat.propose(&l.own, write.clone(), "mine".into()).await;
    let Outcome::Proposed { proposal, .. } = sent.must("proposing over records that share")? else {
        fail!("a proposal over records that share is proposed, not walked");
    };
    let accepted = l.cat.accept(&l.own, &proposal).await;
    ensure!(
        matches!(left(&accepted), Some((2, _, false))),
        "the accept walks and refuses: {accepted:?}"
    );
    l.retire("acct", "b").await?;
    l.upsert("acct", "c", json!({"no": "c", "code": "y"}))
        .await?;
    let sent = l.cat.propose(&l.own, write, "again".into()).await;
    let Outcome::Proposed { proposal, .. } = sent.must("proposing over fixed records")? else {
        fail!("a proposal is proposed");
    };
    l.upsert("acct", "d", json!({"no": "d", "code": "y"}))
        .await?;
    let accepted = l.cat.accept(&l.own, &proposal).await;
    ensure!(
        left(&accepted) == Some((2, pairs(&[("c", "d")]), false)),
        "records written between propose and accept refuse the accept: {accepted:?}"
    );
    Ok(())
}

async fn a_migration_carries_a_rename_into_a_uniqueness_and_a_loosening_walks_nothing(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(acct(by_code(&["code"]))).await?;
    l.upsert("acct", "a", json!({"no": "a", "code": "x", "region": "n"}))
        .await?;
    let mut dropped = type_of(acct(by_code(&["code"])))?;
    dropped.fields.retain(|f| f.name.as_str() != "code");
    let m = lakelands_api::write::Migration::to(dropped);
    let a = l.cat.migrate(&l.own, m).await;
    ensure!(
        matches!(case_of(&a), Some(Case::UniqueFieldUndeclared { .. })),
        "a field a uniqueness names is not dropped: {a:?}"
    );
    let mut renamed = type_of(acct(by_code(&["code"])))?;
    for f in renamed
        .fields
        .iter_mut()
        .filter(|f| f.name.as_str() == "code")
    {
        f.name = "ref".into();
    }
    l.migrate_renaming(renamed, &[("code", "ref")]).await?;
    l.upsert("acct", "b", json!({"no": "b", "ref": "y"}))
        .await?;
    let held = l.upsert("acct", "c", json!({"no": "c", "ref": "y"})).await;
    let held = held.err().map(|f| format!("{f:?}"));
    ensure!(
        held.is_some_and(|m| m.contains("by_code")),
        "the renamed field is still held unique"
    );
    let wider = acct(json!([{"name": "by_code", "fields": ["ref", "region"]}]));
    let mut wider = wider;
    wider["fields"][1]["name"] = json!("ref");
    let a = try_declare(&l, wider.clone()).await?;
    ensure!(
        a.is_ok(),
        "a field added to a uniqueness walks nothing: {a:?}"
    );
    l.upsert("acct", "d", json!({"no": "d", "ref": "x", "region": "s"}))
        .await?;
    let mut loose = wider;
    loose["unique"] = json!([]);
    let a = try_declare(&l, loose).await?;
    ensure!(a.is_ok(), "a uniqueness is dropped: {a:?}");
    l.upsert("acct", "e", json!({"no": "e", "ref": "x", "region": "s"}))
        .await?;
    Ok(())
}

/// `acct` with its `code` a decimal and its `region` a number.
fn measured(unique: Value) -> Value {
    let mut t = acct(unique);
    t["fields"][1]["type"] = json!({"kind": "decimal"});
    t["fields"][2]["type"] = json!({"kind": "number"});
    t
}

/// `acct` with its `code` of `kind`, `by_code` over it.
fn coded(kind: &str, unique: Value) -> Value {
    let mut t = acct(unique);
    t["fields"][1]["type"] = json!({"kind": kind});
    t
}

async fn a_walk_compares_decimals_and_numbers_in_their_canonical_form(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(measured(json!([]))).await?;
    let (a, b) = (
        json!({"no": "a", "code": "12450.00", "region": 12450.0}),
        json!({"no": "b", "code": "12450", "region": 12450}),
    );
    l.upsert("acct", "a", a).await?;
    l.upsert("acct", "b", b).await?;
    for field in ["code", "region"] {
        let a = try_declare(&l, measured(by_code(&[field]))).await?;
        ensure!(
            left(&a) == Some((2, pairs(&[("a", "b")]), false)),
            "`{field}` is compared in its canonical form: {a:?}"
        );
    }
    l.retire("acct", "b").await?;
    let a = try_declare(&l, measured(by_code(&["code"]))).await?;
    ensure!(a.is_ok(), "retired, they share nothing: {a:?}");
    Ok(())
}

async fn a_migration_that_changes_a_fields_kind_walks_the_records_it_leaves_sharing(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(coded("text", by_code(&["code"]))).await?;
    l.upsert("acct", "a", json!({"no": "a", "code": "1.0"}))
        .await?;
    l.upsert("acct", "b", json!({"no": "b", "code": "1.00"}))
        .await?;
    let to = type_of(coded("decimal", by_code(&["code"])))?;
    let a = l
        .cat
        .migrate(&l.own, lakelands_api::write::Migration::to(to))
        .await;
    ensure!(
        left(&a) == Some((2, pairs(&[("a", "b")]), false)),
        "a conversion that merges them is refused: {a:?}"
    );
    l.retire("acct", "b").await?;
    l.migrate(type_of(coded("decimal", by_code(&["code"])))?)
        .await?;
    Ok(())
}
