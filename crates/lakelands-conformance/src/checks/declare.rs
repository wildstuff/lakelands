//! What a declaration of a relation carried by a member of a `json`
//! field's objects is refused, and what one that changes it reads
//! (`docs/decisions/134-a-relation-may-be-carried-by-a-member-of-the-objects-in-a-json-array.md`).

use crate::fixture::{mandate, mandates, member_pair, member_via, pots, refused_like};
use crate::prelude::*;
use lakelands_api::ontology::RelationDecl;

check! { MEMBER_REFUSED_WHERE_IT_CANNOT_CARRY = a_member_that_cannot_carry_is_refused_and_a_change_of_it_accepted, "134: a `member` without `via`, over a `text` field or empty is refused `member_misplaced`; a redeclaration that changes the `member` is accepted, the head answering what the new one names and a read as of before what the old one did" }
check! { MEMBER_PAIR_IS_NO_PATH_STEP = no_path_begins_at_a_member_pair, "134 and 044: a derived relation matched by a member pair may reach many records even where its `to` is the key, so a verb's condition, a set's `where`, a trigger's `when` and an `exists` through it are refused `match_not_key`" }

async fn a_member_that_cannot_carry_is_refused_and_a_change_of_it_accepted(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    mandates(&l, member_via(Some("pots"), "name")).await?;
    let mut beside = mandate(member_via(Some("pots"), "name"));
    beside.relations.push(RelationDecl {
        name: "more".into(),
        ..member_via(None, "name")
    });
    let head = store.head().await.must("reading the head")?;
    let want = json!({"code": "member_misplaced", "relation": "more"});
    let what = "a `member` without `via`";
    refused_like(what, l.try_declare(beside).await, &want)?;
    head_unmoved(store.as_ref(), head, what).await?;
    for (what, relation) in [
        ("a `member` over text", member_via(Some("status"), "name")),
        ("an empty `member`", member_via(Some("pots"), "")),
    ] {
        let head = store.head().await.must("reading the head")?;
        let want = json!({"code": "member_misplaced", "relation": "pots"});
        refused_like(what, l.try_declare(mandate(relation)).await, &want)?;
        head_unmoved(store.as_ref(), head, what).await?;
    }
    let held = json!({"pots": [{"name": "core", "other": "cash"}]});
    l.upsert("mandate", "m", held).await?;
    let before = store.head().await.must("reading the head")?;
    l.declare(mandate(member_via(Some("pots"), "other")))
        .await?;
    let got = [
        pots(&l, "mandate", "m", Walk::Out, None).await?,
        pots(&l, "mandate", "m", Walk::Out, Some(before)).await?,
    ];
    ensure!(
        got == ["m>cash / m cash", "m>core / m core"],
        "the head reads the new member and before it the old: {got:?}"
    );
    Ok(())
}

async fn no_path_begins_at_a_member_pair(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    mandates(&l, member_pair("pot", "name")).await?;
    let want = json!({"code": "match_not_key", "relation": "pot", "target": "pot"});
    let verb = |requires: &str| {
        json!({"declare": "verb", "name": "close", "on": "mandate", "risk": "low",
               "requires": requires, "effect": "write",
               "set": [{"field": "status", "value": "'x'"}]})
    };
    for (what, d) in [
        ("a verb's condition", verb("pot.weight > 0")),
        ("an `exists`", verb("exists(pot)")),
        (
            "a set's `where`",
            json!({"declare": "object_set", "name": "heavy", "of": "mandate",
                   "where": "pot.weight > 0"}),
        ),
        (
            "a trigger's `when`",
            json!({"declare": "trigger", "name": "weighed", "on": "mandate",
                   "when": "pot.weight > 0"}),
        ),
    ] {
        let head = store.head().await.must("reading the head")?;
        let d = serde_json::from_value(d).expect("a declaration");
        refused_like(what, l.cat.declare(&l.own, d).await, &want)?;
        head_unmoved(store.as_ref(), head, what).await?;
    }
    Ok(())
}
