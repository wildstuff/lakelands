//! A principal's read of a type is asked without a key (119): `may_read`
//! answers as a `get` of any key would, and says nothing of any one record.

use lakelands_api::error::Missing;
use lakelands_api::write::Declaration;
use lakelands_api::{Reply, Result as Answer};

use super::only::{claims, de, holder};
use crate::conformance::prelude::*;

check!(
    MAY_READ_AS_GET = may_read_answers_as_a_get_of_any_key_would,
    "119 and 120 (lakelands#1870, lakelands#1902): `may_read` of a type at a position answers admitted where a `get` of any of its keys is answered or not found, and otherwise the refusal each such `get` answers: a type-wide read, no read of a type, which is refused by name, and no read of one declared `secret` (120), which is not there, a grant of `only` to the owner, of `only_any` to a set of owners, either with `key_or_listing_only` or `whole_sets_only` (admitted, though a filtered `find` or a count is refused, as `KEY_OR_LISTING_ONLY` and `WHOLE_SETS_ONLY` pin), the view a `whole_sets_only` holder may not read whole, an `only` that cannot be applied, a type the lake does not hold and one asked of before it was declared; where admitted, each `get` answers the records the grant admits and not found for the others"
);

check!(
    MAY_READ_DECLARED = may_read_of_a_declared_model_answers_as_the_live_gate,
    "119, 120 and 123 (lakelands#1917): `may_read_declared` of a model, the declarations as a host hands them to `declare`, answers what the live `may_read` answers once the same model is declared: a type admitted, one closed to the reader refused by name, one declared `secret`, a view over it and a type keyed by a reference into it not there, and a type keyed by a reference to the closed one refused by name",
    given
);

/// `+` applied, `-` a record not found, or the refusal.
fn told<T>(answer: Answer<Reply<T>>) -> String {
    match answer {
        Ok(_) => "+".to_owned(),
        Err(Error::NotFound {
            missing: Missing::Record { .. },
        }) => "-".to_owned(),
        Err(e) => e.to_string(),
    }
}

async fn may_read_answers_as_a_get_of_any_key_would(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    claims(&l, true).await?;
    let d = json!({"declare": "type", "name": "dossier", "secret": true,
        "fields": [{"name": "n", "type": {"kind": "text"}}]});
    l.declare_json(d).await?;
    let no_type = "there is no type `claim`";
    let closed = "refused on type `claim`: you hold no grant for this";
    let unappliable = "refused: the grant's `only` on `claim` cannot be applied here; the \
                       host's grants need fixing";
    let whole = "refused: this read needs every record of `claim`; you may read only some of them";
    let (mine, keys) = (json!({"owner": "alice"}), ["c1", "c2", "c3"]);
    // What, who, their `types` grants beside `default: read`, the type, asked
    // before it was declared, and what the `get`s of its keys answer.
    let rows: Vec<(String, String, Value, String, bool, String)> = de(json!([
        ["a type-wide read", "reader", {}, "claim", false, "+++"],
        ["a closed type not declared secret", "none", {"claim": {"default": "none"}}, "claim",
            false, closed],
        ["a type it may not see, declared secret", "none", {"dossier": {"default": "none"}},
            "dossier", false, "there is no type `dossier`"],
        ["`only` to the owner", "alice", {"claim": {"only": mine}}, "claim", false, "+-+"],
        ["`only_any` to a set of owners", "bob",
            {"claim": {"only_any": {"owner": ["bob", "carol"]}}}, "claim", false, "-+-"],
        ["`only` with `key_or_listing_only`", "alice",
            {"claim": {"only": mine, "key_or_listing_only": true}}, "claim", false, "+-+"],
        ["`only` with `whole_sets_only`", "alice",
            {"claim": {"only": mine, "whole_sets_only": true}}, "claim", false, "+-+"],
        ["`only` with `whole_sets_only`, of a view over the type", "alice",
            {"claim": {"only": mine, "whole_sets_only": true}}, "spend", false, whole],
        ["an `only` that cannot be applied", "amounts",
            {"claim": {"only": {"amount": "10"}}}, "claim", false, unappliable],
        ["a type the lake does not hold", "reader", {}, "nowhere", false,
            "there is no type `nowhere`"],
        ["a type before it was declared", "reader", {}, "claim", true, no_type],
    ]));
    let mut wrong = Vec::new();
    for (what, id, types, ty, genesis, want) in rows {
        let grants = json!({"default": "read", "types": types});
        let who = holder(store.as_ref(), &id, grants);
        let (ty, at) = (TypeName::from(ty), genesis.then_some(Position::GENESIS));
        let may = told(l.cat.may_read(&who, &ty, de(json!({"as_of": at}))).await);
        let mut gets = Vec::new();
        for key in [&keys[..], &["alice", "bob", "carol"]][usize::from(ty.as_str() == "spend")] {
            let get = de(json!({"key": key, "as_of": at}));
            gets.push(told(l.cat.get(&who, &ty, get).await));
        }
        let refusal = gets
            .iter()
            .find(|g| g.len() > 1)
            .map_or("+", String::as_str);
        if (gets.concat() != want && gets.iter().any(|g| *g != want)) || may != refusal {
            wrong.push(format!(
                "{what}: `may_read` of `{ty}` answered {may:?}, `get` {gets:?}"
            ));
        }
    }
    ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

async fn may_read_of_a_declared_model_answers_as_the_live_gate(store: Store, given: Given) -> Held {
    let l = Lake::of(store.as_ref());
    let n = json!([{"name": "n", "type": {"kind": "text"}}]);
    let keyed = |name: &str, to: &str| {
        let r = json!({"name": "r", "type": {"kind": "reference", "target": to}});
        json!({"declare": "type", "name": name, "key": ["r"], "fields": [r]})
    };
    let model: Vec<Declaration> = de(json!([
        {"declare": "type", "name": "open", "fields": n},
        {"declare": "type", "name": "closed", "fields": n},
        {"declare": "type", "name": "hidden", "secret": true, "fields": n},
        {"declare": "type", "name": "hidden_count", "fields": n,
            "view": {"source": "hidden", "measures": [{"name": "n", "expr": "count()"}]}},
        keyed("by_closed", "closed"),
        keyed("by_hidden", "hidden"),
    ]));
    for d in &model {
        l.declare_json(serde_json::to_value(d).expect("a declaration writes"))
            .await?;
    }
    let none = json!({"default": "none"});
    let grants = json!({"default": "read", "types": {"closed": none, "hidden": none}});
    let who = holder(store.as_ref(), "reader", grants);
    let closed = |ty: &str| format!("refused on type `{ty}`: you hold no grant for this");
    let mut wrong = Vec::new();
    for (ty, want) in [
        ("open", "+".to_owned()),
        ("closed", closed("closed")),
        ("hidden", "there is no type `hidden`".to_owned()),
        ("hidden_count", "there is no type `hidden_count`".to_owned()),
        ("by_closed", closed("by_closed")),
        ("by_hidden", "there is no type `by_hidden`".to_owned()),
    ] {
        let ty = TypeName::from(ty);
        let live = told(l.cat.may_read(&who, &ty, de(json!({}))).await);
        let declared = (given.read_declared)(&who, &ty, &model)
            .map_or_else(|e| e.to_string(), |()| "+".to_owned());
        if live != want || declared != live {
            wrong.push(format!("`{ty}`: live {live:?}, declared {declared:?}"));
        }
    }
    ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
