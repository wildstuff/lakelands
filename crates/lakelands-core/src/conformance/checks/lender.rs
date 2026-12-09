//! A borrowed type answered by its lender
//! (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`,
//! lakelands#1931): [`crate::borrow::resolve`] reads the records at the
//! keys asked from the lender alone, under the lender's rules for the
//! principal the caller's credential stands for there.
//!
//! The lake under test is the lender, and the borrowing lake's view of
//! the type is its `BorrowDecl`, written here as the borrowing lake would
//! hold it: a re-key is the lender keying the type otherwise than that
//! declaration states.

use async_trait::async_trait;
use lakelands_api::LakeId;
use lakelands_api::catalog::Resolved;
use lakelands_api::seam::{Credential, PrincipalResolver};
use lakelands_api::write::{BorrowDecl, BorrowedKeyField};

use crate::borrow::resolve;
use crate::conformance::fixture::said_like;
use crate::conformance::prelude::*;

check!(
    ANSWERED_IN_ORDER = a_borrowed_type_is_answered_by_its_lender_one_entry_per_key_in_order,
    "123, lakelands#1931: the lender answers one entry per key asked, in the order asked: the record with its version as the caller sees it, or `borrowed_gone` for a key it shows no record at (never written, retired, or one the borrowed key's shape cannot hold); the answer carries the lender's position, `as_of` where one is given, read there"
);

check!(
    NOT_SHOWN = a_caller_the_lender_does_not_show_the_type_is_told_so_for_every_key,
    "123, lakelands#1931: a caller the lender keeps the type from by name, one it keeps from a type declared `secret` (120), which it hides as not declared, and a credential that holds nothing in the lender are each answered `borrowed_not_shown` for every key, alike, naming the lender"
);

check!(
    UNREACHABLE = a_lender_that_cannot_answer_refuses_the_whole_call_naming_the_lake_and_the_type,
    "123, lakelands#1931: a lender the host could not open is `lender_unreachable` for the whole call, naming the lake and the type; more keys than the lender's `max_limit` are refused `too_large`"
);

check!(
    REKEYED = a_lender_that_keys_the_type_otherwise_refuses_the_whole_call_as_rekeyed,
    "123, lakelands#1931: where the lender no longer keys the type as the borrow states, a key field gone or a field no longer the key, a caller shown the type is refused `borrowed_rekeyed` for the whole call, naming the lake and the type; a caller not shown it is told `borrowed_not_shown` and learns nothing of the key"
);

check!(
    COMPOSITE_KEY = a_borrowed_type_keyed_by_several_fields_is_answered_by_each_key,
    "123, lakelands#1931: a borrowed key of several fields is read by each key's components, a number in its canonical form; a key with another count of components is `borrowed_gone`"
);

/// Credentials as the lender knows them: an API key per principal.
struct Known(Vec<(&'static str, Principal)>);

#[async_trait]
impl PrincipalResolver for Known {
    async fn resolve(
        &self,
        _lake: &LakeId,
        credential: &Credential,
    ) -> lakelands_api::Result<Principal> {
        let Credential::ApiKey(key) = credential else {
            return Err(Error::refused(None, Refusal::NotGranted));
        };
        let known = self.0.iter().find(|(k, _)| k == key);
        known
            .map(|(_, who)| who.clone())
            .ok_or_else(|| Error::refused(None, Refusal::NotGranted))
    }
}

/// Reads every type it is not kept from.
fn read_all() -> Grants {
    Grants {
        default: Access::Read,
        ..Grants::default()
    }
}

/// The code a [`Said`] is sent under.
fn code(said: &Said) -> String {
    let wire = serde_json::to_value(said).unwrap_or_default();
    wire["code"].as_str().unwrap_or_default().to_owned()
}

fn key(key: &str) -> Credential {
    Credential::ApiKey(key.to_owned())
}

fn keys(keys: &[&str]) -> Vec<RecordKey> {
    keys.iter().map(|k| RecordKey::from(*k)).collect()
}

/// The borrowing lake's view of `name` in `store`: keyed by `key`.
fn borrow(store: &Store, name: &str, key: &[(&str, StorageKind)]) -> BorrowDecl {
    let key = key.iter().map(|(n, kind)| BorrowedKeyField {
        name: FieldName::from(*n),
        kind: *kind,
    });
    BorrowDecl {
        name: TypeName::from(name),
        lender: store.lake().clone(),
        key: key.collect(),
    }
}

/// `ty` keyed by its text field `id`, with `name` beside it.
async fn keyed_by_id(l: &Lake, ty: &str, secret: bool) -> Held {
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    l.declare_json(json!({"declare": "type", "name": ty, "secret": secret,
        "fields": [text("id"), text("name")], "key": ["id"]}))
        .await?;
    Ok(())
}

/// What each entry is: the record's key and version, or the code said.
fn entries(answer: &[Resolved]) -> Vec<String> {
    let entry = |r: &Resolved| match r {
        Resolved::Record(row) => format!("{}@{}", row.key, row.version),
        Resolved::Unresolved(said) => code(said),
    };
    answer.iter().map(entry).collect()
}

async fn a_borrowed_type_is_answered_by_its_lender_one_entry_per_key_in_order(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    keyed_by_id(&l, "partner", false).await?;
    for id in ["p-1", "p-2", "p-3"] {
        l.upsert("partner", id, json!({"id": id, "name": "n"}))
            .await?;
    }
    l.upsert("partner", "p-2", json!({"id": "p-2", "name": "m"}))
        .await?;
    let before = store.head().await.must("reading the head")?;
    l.retire("partner", "p-3").await?;
    let reader = principal(store.as_ref(), PrincipalKind::Human, "reader", read_all());
    let known = Known(vec![("r", reader)]);
    let b = borrow(&store, "partner", &[("id", StorageKind::Text)]);
    let asked = keys(&["p-2", "p-404", "p-1", "p-3", "a:b"]);
    let (v1, v2) = (
        l.read("partner", "p-1").await?.version,
        l.read("partner", "p-2").await?.version,
    );
    let answer = resolve(Some(store.as_ref()), &known, &key("r"), &b, &asked, None).await;
    let answer = answer.must("resolving the borrowed keys at the head")?;
    let head = store.head().await.must("reading the head")?;
    let gone = "borrowed_gone".to_owned();
    let expected = vec![
        format!("p-2@{v2}"),
        gone.clone(),
        format!("p-1@{v1}"),
        gone.clone(),
        gone.clone(),
    ];
    if entries(&answer.data) != expected || answer.position != head {
        return Err(Failure::new(format!(
            "at the head, expected {expected:?} at {head}, got {:?} at {}",
            entries(&answer.data),
            answer.position
        )));
    }
    let Some(Resolved::Unresolved(said)) = answer.data.get(1) else {
        return Err(Failure::new("the second entry is not unresolved"));
    };
    if !said_like(
        said,
        &json!({"code": "borrowed_gone", "lake": store.lake().as_str(), "type": "partner", "key": "p-404"}),
    ) {
        return Err(Failure::new(format!(
            "`borrowed_gone` does not name the lake, the type and the key: {said:?}"
        )));
    }
    let answer = resolve(
        Some(store.as_ref()),
        &known,
        &key("r"),
        &b,
        &keys(&["p-3"]),
        Some(before),
    )
    .await;
    let answer = answer.must("resolving a retired key before its retirement")?;
    let shown =
        matches!(answer.data.as_slice(), [Resolved::Record(row)] if row.key.as_str() == "p-3");
    if !shown || answer.position != before {
        return Err(Failure::new(format!(
            "at {before}, `p-3` is expected as a record there, got {:?} at {}",
            entries(&answer.data),
            answer.position
        )));
    }
    Ok(())
}

async fn a_caller_the_lender_does_not_show_the_type_is_told_so_for_every_key(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    keyed_by_id(&l, "partner", false).await?;
    keyed_by_id(&l, "vault", true).await?;
    for ty in ["partner", "vault"] {
        l.upsert(ty, "p-1", json!({"id": "p-1", "name": "n"}))
            .await?;
    }
    let kept = TypeGrants {
        default: Some(Access::None),
        ..TypeGrants::default()
    };
    let grants = Grants {
        default: Access::Read,
        types: ["partner", "vault"]
            .into_iter()
            .map(|t| (TypeName::from(t), kept.clone()))
            .collect(),
        ..Grants::default()
    };
    let known = Known(vec![(
        "kept",
        principal(store.as_ref(), PrincipalKind::Human, "kept", grants),
    )]);
    let asked = keys(&["p-1", "p-404", "a:b"]);
    for (ty, who) in [
        ("partner", "kept"),
        ("vault", "kept"),
        ("partner", "stranger"),
    ] {
        let b = borrow(&store, ty, &[("id", StorageKind::Text)]);
        let answer = resolve(Some(store.as_ref()), &known, &key(who), &b, &asked, None).await;
        let answer = answer.must(&format!("resolving `{ty}` for `{who}`"))?;
        let lake = json!({"code": "borrowed_not_shown", "lake": store.lake().as_str()});
        let alike = answer.data.len() == asked.len()
            && answer
                .data
                .iter()
                .all(|r| matches!(r, Resolved::Unresolved(said) if said_like(said, &lake)));
        if !alike {
            return Err(Failure::new(format!(
                "`{ty}` for `{who}`: expected `borrowed_not_shown` naming the lender for every key, got {:?}",
                answer.data
            )));
        }
    }
    Ok(())
}

async fn a_lender_that_cannot_answer_refuses_the_whole_call_naming_the_lake_and_the_type(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    keyed_by_id(&l, "partner", false).await?;
    let known = Known(vec![("owner", l.own.clone())]);
    let b = borrow(&store, "partner", &[("id", StorageKind::Text)]);
    let answer = resolve(None, &known, &key("owner"), &b, &keys(&["p-1"]), None).await;
    let expected = Situation::LenderUnreachable {
        lake: store.lake().to_string(),
        ty: TypeName::from("partner"),
    };
    match answer {
        Err(Error::Unavailable { situation }) if *situation == expected => {}
        other => {
            return Err(Failure::new(format!(
                "a lender not there: expected {expected:?}, got {other:?}"
            )));
        }
    }
    let max = store.limits().max_limit;
    let many: Vec<RecordKey> = (0..=max)
        .map(|n| RecordKey::from(format!("p-{n}").as_str()))
        .collect();
    let answer = resolve(Some(store.as_ref()), &known, &key("owner"), &b, &many, None).await;
    match answer {
        Err(Error::Refused {
            reason: Refusal::TooLarge { max: said },
            ..
        }) if said == max => Ok(()),
        other => Err(Failure::new(format!(
            "{} keys: expected `too_large` at {max}, got {other:?}",
            many.len()
        ))),
    }
}

async fn a_lender_that_keys_the_type_otherwise_refuses_the_whole_call_as_rekeyed(
    store: Store,
) -> Held {
    let l = Lake::of(store.as_ref());
    keyed_by_id(&l, "partner", false).await?;
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    l.declare_json(json!({"declare": "type", "name": "member",
        "fields": [text("id"), text("code")], "key": ["code"]}))
        .await?;
    l.upsert("partner", "p-1", json!({"id": "p-1", "name": "n"}))
        .await?;
    l.upsert("member", "c-1", json!({"id": "m-1", "code": "c-1"}))
        .await?;
    let kept = TypeGrants {
        default: Some(Access::None),
        ..TypeGrants::default()
    };
    let grants = Grants {
        default: Access::Read,
        types: ["partner", "member"]
            .map(|t| (TypeName::from(t), kept.clone()))
            .into(),
        ..Grants::default()
    };
    let known = Known(vec![
        (
            "reader",
            principal(store.as_ref(), PrincipalKind::Human, "reader", read_all()),
        ),
        (
            "kept",
            principal(store.as_ref(), PrincipalKind::Human, "kept", grants),
        ),
    ]);
    // The borrow keys `partner` by a field the lender no longer has, and
    // `member` by a field the lender no longer keys it by.
    let cases = [("partner", "code", "p-1"), ("member", "id", "m-1")];
    for (ty, by, at) in cases {
        let b = borrow(&store, ty, &[(by, StorageKind::Text)]);
        let answer = resolve(
            Some(store.as_ref()),
            &known,
            &key("reader"),
            &b,
            &keys(&[at]),
            None,
        )
        .await;
        let rekeyed =
            json!({"code": "borrowed_rekeyed", "lake": store.lake().as_str(), "type": ty});
        if !invalid_like(&answer, &rekeyed) {
            return Err(Failure::new(format!(
                "`{ty}` borrowed keyed by `{by}`: expected {rekeyed} for a caller shown it, got {answer:?}"
            )));
        }
        let answer = resolve(
            Some(store.as_ref()),
            &known,
            &key("kept"),
            &b,
            &keys(&[at]),
            None,
        )
        .await;
        let answer = answer.must(&format!(
            "resolving `{ty}` keyed by `{by}` for a caller not shown it"
        ))?;
        let not_shown = matches!(answer.data.as_slice(),
            [Resolved::Unresolved(said)] if code(said) == "borrowed_not_shown");
        if !not_shown {
            return Err(Failure::new(format!(
                "`{ty}` borrowed keyed by `{by}`: expected `borrowed_not_shown` for a caller not shown it, got {:?}",
                answer.data
            )));
        }
    }
    Ok(())
}

async fn a_borrowed_type_keyed_by_several_fields_is_answered_by_each_key(store: Store) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({"declare": "type", "name": "seat",
        "fields": [{"name": "row", "type": {"kind": "text"}}, {"name": "n", "type": {"kind": "number"}}],
        "key": ["row", "n"]}))
        .await?;
    for (row, n) in [("a", 1), ("a", 2), ("b", 1)] {
        l.upsert("seat", &format!("{row}:{n}"), json!({"row": row, "n": n}))
            .await?;
    }
    let known = Known(vec![("owner", l.own.clone())]);
    let b = borrow(
        &store,
        "seat",
        &[("row", StorageKind::Text), ("n", StorageKind::Number)],
    );
    let asked = keys(&["b:1", "a:2.0", "a:3", "a", "a:x"]);
    let answer = resolve(
        Some(store.as_ref()),
        &known,
        &key("owner"),
        &b,
        &asked,
        None,
    )
    .await;
    let answer = answer.must("resolving keys of two fields")?;
    let got: Vec<String> = entries(&answer.data)
        .into_iter()
        .map(|e| e.split('@').next().unwrap_or_default().to_owned())
        .collect();
    let expected = [
        "b:1",
        "a:2",
        "borrowed_gone",
        "borrowed_gone",
        "borrowed_gone",
    ];
    if got != expected {
        return Err(Failure::new(format!("expected {expected:?}, got {got:?}")));
    }
    Ok(())
}
