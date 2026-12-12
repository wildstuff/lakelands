//! A principal's read of a type is asked without a key (119): `may_read`
//! answers as a `get` of any key would, and says nothing of any one record.

use lakelands_api::error::Missing;
use lakelands_api::{Reply, Result as Answer};

use super::only::{claims, de, holder};
use crate::conformance::prelude::*;

check!(
    MAY_READ_AS_GET = may_read_answers_as_a_get_of_any_key_would,
    "119 and 120 (lakelands#1870, lakelands#1902): `may_read` of a type at a position answers admitted where a `get` of any of its keys is answered or not found, and otherwise the refusal each such `get` answers: a type-wide read, no read of a type, which is refused by name, and no read of one declared `secret` (120), which is not there, a grant of `only` to the owner, of `only_any` to a set of owners, either with `key_or_listing_only` or `whole_sets_only` (admitted, though a filtered `find` or a count is refused, as `KEY_OR_LISTING_ONLY` and `WHOLE_SETS_ONLY` pin), the view a `whole_sets_only` holder may not read whole, an `only` that cannot be applied, a type the lake does not hold and one asked of before it was declared; where admitted, each `get` answers the records the grant admits and not found for the others"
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
