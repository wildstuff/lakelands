//! A principal's read of a type is asked without a key
//! (`docs/decisions/119-a-type-s-read-is-asked-without-a-key.md`).
//!
//! `may_read` answers what a `get` of any key of the type would be refused
//! with, by the rule `get` is judged by, and says nothing of any one record:
//! a record the grant does not admit is still not found to `get`.

use lakelands_api::error::Missing;
use lakelands_api::{Reply, Result as Answer};

use super::only::{alice, claims, de, holder};
use crate::conformance::prelude::*;

check!(
    MAY_READ_AS_GET = may_read_answers_as_a_get_of_any_key_would,
    "119 (lakelands#1870): `may_read` of a type at a position answers admitted where a `get` of any of its keys is answered or not found, and otherwise the refusal each such `get` answers: a type-wide read and no read of the type, a grant of `only` to the owner, of `only_any` to a set of owners, either with `key_or_listing_only` or `whole_sets_only` (admitted, though a filtered `find` or a count is refused), the view a `whole_sets_only` holder may not read whole, an `only` that cannot be applied, a type the lake does not hold and one asked of before it was declared; where admitted, each `get` answers the records the grant admits and not found for the others"
);

/// `may_read` or `get` as one word: `applied`, `absent` for a record not
/// found, or the refusal.
fn told<T>(answer: Answer<Reply<T>>) -> String {
    match answer {
        Ok(_) => "applied".to_owned(),
        Err(Error::NotFound {
            missing: Missing::Record { .. },
        }) => "absent".to_owned(),
        Err(e) => e.to_string(),
    }
}

/// What a row asks: who, of which type, as of when, the keys its `get`s
/// name and what each is answered.
type Row<'a> = (
    &'a str,
    Principal,
    &'a str,
    Option<Position>,
    &'a [&'a str],
    [&'a str; 3],
);

async fn may_read_answers_as_a_get_of_any_key_would(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    claims(&l, true).await?;
    let s = store.as_ref();
    let narrowed = |more: Value| {
        let mut grant = json!({"only": {"owner": "alice"}});
        if let (Some(g), Value::Object(more)) = (grant.as_object_mut(), more) {
            g.extend(more);
        }
        json!({"default": "read", "types": {"claim": grant}})
    };
    let no_type = "there is no type `claim`";
    let unappliable = "refused: the grant's `only` on `claim` cannot be applied here; the \
                       host's grants need fixing";
    let whole = "refused: this read needs every record of `claim`; you may read only some of them";
    let claim = ["c1", "c2", "c3"];
    // `may_read` is answered admitted where every `get` is `applied` or
    // `absent`, else what they all are.
    let rows: Vec<Row> = vec![
        (
            "a type-wide read",
            holder(s, "reader", json!({"default": "read"})),
            "claim",
            None,
            &claim,
            ["applied"; 3],
        ),
        (
            "no read of the type",
            holder(
                s,
                "none",
                json!({"default": "read", "types": {"claim": {"default": "none"}}}),
            ),
            "claim",
            None,
            &claim,
            [no_type; 3],
        ),
        (
            "`only` to the owner",
            alice(s, json!({})),
            "claim",
            None,
            &claim,
            ["applied", "absent", "applied"],
        ),
        (
            "`only_any` to a set of owners",
            holder(
                s,
                "bob",
                json!({"default": "read", "types": {"claim": {"only_any": {"owner": ["bob", "carol"]}}}}),
            ),
            "claim",
            None,
            &claim,
            ["absent", "applied", "absent"],
        ),
        (
            "`only` with `key_or_listing_only`",
            holder(s, "alice", narrowed(json!({"key_or_listing_only": true}))),
            "claim",
            None,
            &claim,
            ["applied", "absent", "applied"],
        ),
        (
            "`only` with `whole_sets_only`",
            holder(s, "alice", narrowed(json!({"whole_sets_only": true}))),
            "claim",
            None,
            &claim,
            ["applied", "absent", "applied"],
        ),
        (
            "`only` with `whole_sets_only`, of a view over the type",
            holder(s, "alice", narrowed(json!({"whole_sets_only": true}))),
            "spend",
            None,
            &["alice", "bob", "carol"],
            [whole; 3],
        ),
        (
            "an `only` that cannot be applied",
            holder(
                s,
                "amounts",
                json!({"default": "read", "types": {"claim": {"only": {"amount": "10"}}}}),
            ),
            "claim",
            None,
            &claim,
            [unappliable; 3],
        ),
        (
            "a type the lake does not hold",
            holder(s, "reader", json!({"default": "read"})),
            "nowhere",
            None,
            &claim,
            ["there is no type `nowhere`"; 3],
        ),
        (
            "a type before it was declared",
            holder(s, "reader", json!({"default": "read"})),
            "claim",
            Some(Position::GENESIS),
            &claim,
            [no_type; 3],
        ),
    ];
    let mut wrong = Vec::new();
    for (what, who, ty, at, keys, want) in rows {
        let ty = TypeName::from(ty);
        let at_json = json!({"as_of": at});
        let may = told(l.cat.may_read(&who, &ty, de(at_json.clone())).await);
        let mut gets = Vec::new();
        for key in keys {
            let get = de(json!({"key": key, "as_of": at}));
            gets.push(told(l.cat.get(&who, &ty, get).await));
        }
        let admitted = gets.iter().all(|g| g == "applied" || g == "absent");
        let agrees = match admitted {
            true => may == "applied",
            false => gets.iter().all(|g| *g == may),
        };
        if gets != want || !agrees {
            wrong.push(format!(
                "{what}: `may_read` of `{ty}` answered {may:?} and its `get`s {gets:?}, \
                 where they answer {want:?}"
            ));
        }
    }
    ensure!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Admitted is said of the type, not of a set read: the same holders are
    // refused a filtered `find` and a count.
    for (setting, find) in [
        ("key_or_listing_only", json!({"where": "amount > 1"})),
        (
            "whole_sets_only",
            json!({"aggregate": {"measures": [{"name": "n", "func": "count"}]}}),
        ),
    ] {
        let who = holder(s, "alice", narrowed(json!({setting: true})));
        let found = l.cat.find(&who, &"claim".into(), de(find)).await;
        ensure!(
            matches!(found, Err(Error::Refused { .. })),
            "under `{setting}` alice's set read of `claim` must be refused; it answered {found:?}"
        );
    }
    Ok(())
}
