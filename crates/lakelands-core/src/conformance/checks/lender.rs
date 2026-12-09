//! A borrowed type answered by its lender
//! (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`,
//! lakelands#1931): [`crate::borrow::Lender`] reads the borrowed type from
//! the lender alone, under the lender's rules for the principal the
//! caller's credential stands for there.
//!
//! Two lakes take part. The lake under test lends the type; a second lake
//! opened beside it borrows it, declaring the borrow and a type that
//! refers to it, and its declaration is the `BorrowDecl` each read is
//! given. Every answer carries the lender's position, never the
//! borrowing lake's: the two lakes' heads are kept apart so a position
//! names its lake. A re-key is the lender keying the type otherwise than
//! the borrowing lake's declaration states.

use async_trait::async_trait;
use lakelands_api::catalog::Resolved;
use lakelands_api::read::Get;
use lakelands_api::seam::{Credential, PrincipalResolver};
use lakelands_api::write::{BorrowDecl, BorrowedKeyField};
use lakelands_api::{LakeId, WriteContext};

use crate::borrow::Lender;
use crate::conformance::fixture::{no_such_field, reference, said_like};
use crate::conformance::prelude::*;

check!(
    ANSWERED_IN_ORDER = a_borrowed_type_is_answered_by_its_lender_one_entry_per_key_in_order,
    "123, lakelands#1931: the lender answers one entry per key asked, in the order asked: the record with its version as the caller sees it, or `borrowed_gone` for a key it shows no record at (never written, retired, or one the borrowed key's shape cannot hold); the answer carries the lender's position, never the borrowing lake's, `as_of` where one is given, read there",
    given
);

check!(
    READ = get_find_and_search_of_a_borrowed_type_are_the_lenders_own,
    "123, lakelands#1931: `get`, `find` (filter, sort, page and `total`) and `search` of a borrowed type are asked whole of the lender and answer as the lender's own reads answer the same caller, at the lender's position; `search` searches the borrowed type whatever type it names, and a refusal of the lender, such as an unknown field that is no key field, passes through unchanged",
    given
);

check!(
    NOT_SHOWN = a_caller_the_lender_does_not_show_the_type_is_told_so_for_every_key,
    "123, lakelands#1931: a caller the lender keeps the type from by name, one it keeps from a type declared `secret` (120), which it hides as not declared, and a credential that holds nothing in the lender are each answered `borrowed_not_shown` for every key, alike, whether or not any key asked can be one of the type's, naming the lender, at the lender's position or `as_of`; an `as_of` past the lender's head is refused `out_of_range`",
    given
);

check!(
    UNREACHABLE = a_lender_that_cannot_answer_refuses_the_whole_call_naming_the_lake_and_the_type,
    "123, lakelands#1931: a lender the host could not open, a lender whose credential resolution cannot answer now and a lender whose projection cannot answer now are each `lender_unreachable` for the whole call, on every read, naming the lake and the type; the same lender answers again once it can; any other refusal of the lender is passed on unchanged; as many keys as its `max_limit` are answered whole, more are refused `too_large`, but to a credential that holds nothing, which is told `borrowed_not_shown`",
    given
);

check!(
    REKEYED = a_lender_that_keys_the_type_otherwise_refuses_the_whole_call_as_rekeyed,
    "123, lakelands#1931: where the lender no longer keys the type as the borrow states, a key field gone, a field no longer the key, or a key field holding a value of another kind, a caller shown the type is refused `borrowed_rekeyed` for the whole call, on `get`, `find`, `search` and `resolve` alike, naming the lake and the type; a caller not shown it is told `borrowed_not_shown` and learns nothing of the key",
    given
);

check!(
    COMPOSITE_KEY = a_borrowed_type_keyed_by_several_fields_is_answered_by_each_key,
    "123, lakelands#1931: a borrowed key of several fields is read by each key's components, a number in its canonical form; a key with another count of components is `borrowed_gone`",
    given
);

check!(
    DECIMAL_KEY = a_borrowed_type_keyed_by_a_decimal_is_answered_by_the_key_as_written,
    "123, lakelands#1931: a decimal key component is asked as written, as the lender keys it: `12450` and `12450.00` are two keys, each answered by its own record, and a spelling not written is `borrowed_gone`; a component that is no decimal is `borrowed_gone`; none is taken for a re-key",
    given
);

check!(
    MALFORMED = keys_the_borrowed_key_cannot_hold_are_gone_and_never_asked,
    "123, lakelands#1931: where no key asked can be one of the borrowed type's, the lender is asked only the one read every borrowed read asks first, whether the caller is shown the type and it keys it as declared, no key, and every entry is `borrowed_gone`, at the lender's head; a caller not shown it is told `borrowed_not_shown` for each",
    given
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

/// A lender whose credential resolution cannot answer now.
struct Busy;

#[async_trait]
impl PrincipalResolver for Busy {
    async fn resolve(&self, lake: &LakeId, _: &Credential) -> lakelands_api::Result<Principal> {
        let lake = lake.to_string();
        Err(Error::unavailable(Situation::Busy { lake }))
    }
}

/// Reads every type it is not kept from.
fn read_all() -> Grants {
    Grants {
        default: Access::Read,
        ..Grants::default()
    }
}

/// Kept from `types` by name, reading every other.
fn kept_from(types: &[&str]) -> Grants {
    let kept = TypeGrants {
        default: Some(Access::None),
        ..TypeGrants::default()
    };
    Grants {
        default: Access::Read,
        types: types
            .iter()
            .map(|t| (TypeName::from(*t), kept.clone()))
            .collect(),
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

/// `name` of `lender`, keyed by `key`, as a borrowing lake declares it.
fn borrow(lender: &Store, name: &str, key: &[(&str, StorageKind)]) -> BorrowDecl {
    let key = key.iter().map(|(n, kind)| BorrowedKeyField {
        name: FieldName::from(*n),
        kind: *kind,
    });
    BorrowDecl {
        name: TypeName::from(name),
        lender: lender.lake().clone(),
        key: key.collect(),
    }
}

/// The borrowing lake: a second lake beside `lender` that declares `b`
/// and an `invoice` referring to it, written to until its head differs
/// from the lender's, so a position names its lake.
async fn borrower(lender: &Store, given: &Given, b: &BorrowDecl) -> Result<Store, Failure> {
    let twin = (given.twin)(LakeId::new("borrower"), Default::default()).await;
    let twin =
        twin.map_err(|e| Failure::new(format!("the harness opened no borrowing lake: {e}")))?;
    let l = Lake::of(twin.as_ref());
    let mut declared = serde_json::to_value(b).map_err(|e| Failure::new(e.to_string()))?;
    declared["declare"] = json!("borrow");
    l.declare_json(declared).await?;
    let ty = b.name.as_str();
    l.declare(type_decl("invoice", vec![reference("partner", ty)]))
        .await?;
    let lender_head = lender.head().await.must("reading the lender's head")?;
    for n in 0..1000 {
        let head = twin
            .head()
            .await
            .must("reading the borrowing lake's head")?;
        if head != lender_head {
            return Ok(twin);
        }
        l.upsert("invoice", &format!("i-{n}"), json!({"partner": "p-1"}))
            .await?;
    }
    Err(Failure::new(
        "the borrowing lake's head never left the lender's",
    ))
}

/// Each lake answers its own position: the borrowing lake's own read at
/// its head, `said` at the lender's (at `as_of`, or its head), and the two
/// heads apart.
async fn own_positions(
    lender: &Store,
    borrower: &Store,
    said: Position,
    as_of: Option<Position>,
    what: &str,
) -> Held {
    let lender_head = lender.head().await.must("reading the lender's head")?;
    let borrower_head = borrower
        .head()
        .await
        .must("reading the borrowing lake's head")?;
    let l = Lake::of(borrower.as_ref());
    let own = l
        .cat
        .find(&l.own, &TypeName::from("invoice"), Find::default())
        .await
        .must("the borrowing lake's own find")?
        .position;
    let lent = as_of.unwrap_or(lender_head);
    if lender_head == borrower_head || own != borrower_head || said != lent {
        return Err(Failure::new(format!(
            "{what}: expected the lender's answer at {lent} and the borrowing lake's own at its head {borrower_head}, the heads apart; got {said} and {own}, the lender's head {lender_head}"
        )));
    }
    Ok(())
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

/// Whether `answer` is `lender_unreachable` naming the lender of `b` and
/// the type.
fn unreachable<T>(answer: &lakelands_api::Result<T>, b: &BorrowDecl) -> bool {
    let expected = Situation::LenderUnreachable {
        lake: b.lender.to_string(),
        ty: b.name.clone(),
    };
    matches!(answer, Err(Error::Unavailable { situation }) if **situation == expected)
}

/// A find's answer without its cursor, which carries the moment it was
/// written: whether there is a next page, and the rest as it is.
fn uncursored(answer: &lakelands_api::read::Reply<Found>) -> String {
    let mut data = answer.data.clone();
    let next = match &mut data {
        Found::Records { next_cursor, .. } => next_cursor.take().is_some(),
        Found::Groups { .. } => false,
    };
    format!("{:?} {data:?} next page: {next}", answer.position)
}

fn parsed<T: serde::de::DeserializeOwned>(json: Value) -> Result<T, Failure> {
    serde_json::from_value(json).map_err(|e| Failure::new(format!("a read the check writes: {e}")))
}

async fn a_borrowed_type_is_answered_by_its_lender_one_entry_per_key_in_order(
    store: Store,
    given: Given,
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
    let b = borrow(&store, "partner", &[("id", StorageKind::Text)]);
    let twin = borrower(&store, &given, &b).await?;
    let reader = principal(store.as_ref(), PrincipalKind::Human, "reader", read_all());
    let known = Known(vec![("r", reader)]);
    let lender = Lender {
        store: Some(store.as_ref()),
        principals: &known,
        credential: &key("r"),
        borrow: &b,
    };
    let asked = keys(&["p-2", "p-404", "p-1", "p-3", "a:b"]);
    let (v1, v2) = (
        l.read("partner", "p-1").await?.version,
        l.read("partner", "p-2").await?.version,
    );
    let answer = lender.resolve(&asked, None).await;
    let answer = answer.must("resolving the borrowed keys at the head")?;
    let gone = "borrowed_gone".to_owned();
    let expected = vec![
        format!("p-2@{v2}"),
        gone.clone(),
        format!("p-1@{v1}"),
        gone.clone(),
        gone.clone(),
    ];
    if entries(&answer.data) != expected {
        return Err(Failure::new(format!(
            "at the head, expected {expected:?}, got {:?}",
            entries(&answer.data)
        )));
    }
    own_positions(&store, &twin, answer.position, None, "at the head").await?;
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
    let answer = lender.resolve(&keys(&["p-3"]), Some(before)).await;
    let answer = answer.must("resolving a retired key before its retirement")?;
    let shown =
        matches!(answer.data.as_slice(), [Resolved::Record(row)] if row.key.as_str() == "p-3");
    if !shown {
        return Err(Failure::new(format!(
            "at {before}, `p-3` is expected as a record there, got {:?}",
            entries(&answer.data)
        )));
    }
    own_positions(&store, &twin, answer.position, Some(before), "at `as_of`").await
}

async fn get_find_and_search_of_a_borrowed_type_are_the_lenders_own(
    store: Store,
    given: Given,
) -> Held {
    let l = Lake::of(store.as_ref());
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    l.declare_json(json!({"declare": "type", "name": "partner",
        "fields": [text("id"), text("name"), {"name": "note", "type": {"kind": "text"}, "searchable": true}],
        "key": ["id"]}))
        .await?;
    for (id, name, note) in [
        ("p-1", "d", "a river crossing"),
        ("p-2", "b", "a mountain pass"),
        ("p-3", "c", "the river delta"),
        ("p-4", "a", "a quiet harbour"),
    ] {
        l.upsert("partner", id, json!({"id": id, "name": name, "note": note}))
            .await?;
    }
    l.declare(type_decl("doc", vec![searchable("body")]))
        .await?;
    l.upsert("doc", "d-1", json!({"body": "river"})).await?;
    let b = borrow(&store, "partner", &[("id", StorageKind::Text)]);
    let twin = borrower(&store, &given, &b).await?;
    let reader = principal(store.as_ref(), PrincipalKind::Human, "reader", read_all());
    let known = Known(vec![("r", reader.clone())]);
    let lender = Lender {
        store: Some(store.as_ref()),
        principals: &known,
        credential: &key("r"),
        borrow: &b,
    };
    let partner = TypeName::from("partner");
    let same = |what: &str, lent: String, own: String| {
        if lent == own {
            Ok(())
        } else {
            Err(Failure::new(format!(
                "{what}: the lender's answer through the borrow {lent} is not its own {own}"
            )))
        }
    };

    let get: Get = parsed(json!({"key": "p-2"}))?;
    let lent = lender.get(get.clone()).await.must("a borrowed `get`")?;
    let own = l
        .cat
        .get(&reader, &partner, get)
        .await
        .must("the lender's `get`")?;
    same("`get`", format!("{lent:?}"), format!("{own:?}"))?;
    own_positions(&store, &twin, lent.position, None, "`get`").await?;

    let first: Find = parsed(
        json!({"where": "id != 'p-3'", "order_by": [{"field": "name"}],
        "limit": 2, "total": true}),
    )?;
    let lent = lender.find(first.clone()).await.must("a borrowed `find`")?;
    let own = l
        .cat
        .find(&reader, &partner, first.clone())
        .await
        .must("the lender's `find`")?;
    same("`find`", uncursored(&lent), uncursored(&own))?;
    own_positions(&store, &twin, lent.position, None, "`find`").await?;
    let Found::Records {
        rows,
        next_cursor: Some(cursor),
        total: Some(3),
        ..
    } = lent.data
    else {
        return Err(Failure::new(format!(
            "a borrowed `find` of two of three records answers no next page and total: {:?}",
            lent.data
        )));
    };
    let names: Vec<_> = rows.iter().map(|r| r.key.as_str().to_owned()).collect();
    if names != ["p-4", "p-2"] {
        return Err(Failure::new(format!(
            "a borrowed `find` by name answers {names:?}"
        )));
    }
    let next = Find {
        cursor: Some(cursor),
        ..first
    };
    let lent = lender
        .find(next.clone())
        .await
        .must("a borrowed `find`'s next page")?;
    let own = l
        .cat
        .find(&reader, &partner, next)
        .await
        .must("the lender's next page")?;
    same("the next page", uncursored(&lent), uncursored(&own))?;

    let mode = SearchMode::lexical("river");
    let lent = lender
        .search(searched("doc", mode.clone(), 10))
        .await
        .must("a borrowed `search`")?;
    let own = l
        .cat
        .search(&reader, searched("partner", mode, 10))
        .await
        .must("the lender's `search`")?;
    same("`search`", format!("{lent:?}"), format!("{own:?}"))?;
    if lent.data.hits.len() != 2 {
        return Err(Failure::new(format!(
            "a borrowed `search` for `river` answers {:?}",
            lent.data
        )));
    }
    own_positions(&store, &twin, lent.position, None, "`search`").await?;

    let unknown: Find = parsed(json!({"where": "nope = 'x'"}))?;
    let lent = lender.find(unknown.clone()).await;
    let own = l.cat.find(&reader, &partner, unknown).await;
    if !no_such_field(&lent, "nope") {
        return Err(Failure::new(format!(
            "a borrowed `find` on a field the lender lacks: expected its `unknown_field`, got {lent:?}"
        )));
    }
    same("an unknown field", format!("{lent:?}"), format!("{own:?}"))
}

async fn a_caller_the_lender_does_not_show_the_type_is_told_so_for_every_key(
    store: Store,
    given: Given,
) -> Held {
    let l = Lake::of(store.as_ref());
    keyed_by_id(&l, "partner", false).await?;
    keyed_by_id(&l, "vault", true).await?;
    for ty in ["partner", "vault"] {
        l.upsert(ty, "p-1", json!({"id": "p-1", "name": "n"}))
            .await?;
    }
    let before = store.head().await.must("reading the head")?;
    l.upsert("partner", "p-2", json!({"id": "p-2", "name": "n"}))
        .await?;
    let b = borrow(&store, "partner", &[("id", StorageKind::Text)]);
    let twin = borrower(&store, &given, &b).await?;
    let known = Known(vec![(
        "kept",
        principal(
            store.as_ref(),
            PrincipalKind::Human,
            "kept",
            kept_from(&["partner", "vault"]),
        ),
    )]);
    // Keys the borrowed key can hold and one it cannot, then only ones it
    // cannot: whether the caller is shown the type is settled first.
    let askings = [keys(&["p-1", "p-404", "a:b"]), keys(&["a:b", "x:y"])];
    let past = Position(store.head().await.must("reading the head")?.0 + 1000);
    for (ty, who) in [
        ("partner", "kept"),
        ("vault", "kept"),
        ("partner", "stranger"),
    ] {
        let b = borrow(&store, ty, &[("id", StorageKind::Text)]);
        let lender = Lender {
            store: Some(store.as_ref()),
            principals: &known,
            credential: &key(who),
            borrow: &b,
        };
        let mut reads = Vec::new();
        for as_of in [None, Some(before)] {
            reads.extend(askings.iter().map(|asked| (asked, as_of)));
        }
        for (asked, as_of) in reads {
            let answer = lender.resolve(asked, as_of).await;
            let answer = answer.must(&format!("resolving `{ty}` for `{who}` at {as_of:?}"))?;
            let lake = json!({"code": "borrowed_not_shown", "lake": store.lake().as_str()});
            let alike = answer.data.len() == asked.len()
                && answer
                    .data
                    .iter()
                    .all(|r| matches!(r, Resolved::Unresolved(said) if said_like(said, &lake)));
            if !alike {
                return Err(Failure::new(format!(
                    "`{ty}` for `{who}` asked {asked:?}: expected `borrowed_not_shown` naming the lender for every key, got {:?}",
                    answer.data
                )));
            }
            let what = format!("`{ty}` not shown to `{who}` at {as_of:?}");
            own_positions(&store, &twin, answer.position, as_of, &what).await?;
        }
        let answer = lender.resolve(&askings[0], Some(past)).await;
        if !matches!(
            answer,
            Err(Error::Refused {
                reason: Refusal::OutOfRange { .. },
                ..
            })
        ) {
            return Err(Failure::new(format!(
                "`{ty}` not shown to `{who}` at {past}, past the lender's head: expected `out_of_range`, got {answer:?}"
            )));
        }
    }
    Ok(())
}

async fn a_lender_that_cannot_answer_refuses_the_whole_call_naming_the_lake_and_the_type(
    store: Store,
    given: Given,
) -> Held {
    let fails: super::forgotten::Fails = Arc::default();
    let wrap = super::forgotten::failing(&fails);
    let store = (given.fault)(store, Default::default(), wrap)
        .await
        .map_err(|e| Failure::new(format!("the lender's open was refused: {e}")))?;
    let l = Lake::of(store.as_ref());
    keyed_by_id(&l, "partner", false).await?;
    l.upsert("partner", "p-1", json!({"id": "p-1", "name": "n"}))
        .await?;
    let b = borrow(&store, "partner", &[("id", StorageKind::Text)]);
    let known = Known(vec![("owner", l.own.clone())]);
    swept(&store, &l.own, "partner", &fails).await?;
    let asked = keys(&["p-1"]);
    let get: Get = parsed(json!({"key": "p-1"}))?;
    // No lender, and a lender whose credential resolution is busy.
    for (open, principals) in [
        (None, &known as &dyn PrincipalResolver),
        (Some(store.as_ref()), &Busy as &dyn PrincipalResolver),
    ] {
        let lender = Lender {
            store: open,
            principals,
            credential: &key("owner"),
            borrow: &b,
        };
        let what = if open.is_none() {
            "a lender not there"
        } else {
            "a busy resolution"
        };
        let resolved = lender.resolve(&asked, None).await;
        let got = lender.get(get.clone()).await;
        let found = lender.find(Find::default()).await;
        let searched = lender
            .search(searched("partner", SearchMode::lexical("n"), 10))
            .await;
        if !unreachable(&resolved, &b)
            || !unreachable(&got, &b)
            || !unreachable(&found, &b)
            || !unreachable(&searched, &b)
        {
            return Err(Failure::new(format!(
                "{what}: expected `lender_unreachable` naming the lake and the type on every read, got {resolved:?}, {got:?}, {found:?}, {searched:?}"
            )));
        }
    }
    // A live lender whose projection cannot answer now, then can (a
    // `get` may be answered from what the lake keeps, without a view).
    let lender = Lender {
        store: Some(store.as_ref()),
        principals: &known,
        credential: &key("owner"),
        borrow: &b,
    };
    fails[14].store(1, Ordering::SeqCst);
    let resolved = lender.resolve(&asked, None).await;
    fails[14].store(1, Ordering::SeqCst);
    let found = lender.find(Find::default()).await;
    fails[14].store(0, Ordering::SeqCst);
    if !unreachable(&resolved, &b) || !unreachable(&found, &b) {
        return Err(Failure::new(format!(
            "a lender that cannot answer now: expected `lender_unreachable` naming the lake and the type, got {resolved:?}, {found:?}"
        )));
    }
    let again = lender
        .resolve(&asked, None)
        .await
        .must("resolving once the lender answers")?;
    if !matches!(again.data.as_slice(), [Resolved::Record(_)]) {
        return Err(Failure::new(format!(
            "once the lender answers, `p-1` is expected as a record, got {:?}",
            again.data
        )));
    }
    // Any other refusal of the lender is its own, passed on unchanged.
    fails[15].store(1, Ordering::SeqCst);
    let refused = lender.resolve(&asked, None).await;
    fails[15].store(0, Ordering::SeqCst);
    if !matches!(&refused, Err(Error::Refused { reason: Refusal::Invalid(said), .. })
        if matches!(&said.case, Case::UnknownField { field, .. } if field.as_str() == "planted"))
    {
        return Err(Failure::new(format!(
            "a lender refusing a field that is not the key: expected its `unknown_field` unchanged, got {refused:?}"
        )));
    }
    // As many keys as the lender's `max_limit` are asked in one call,
    // more than its `default_limit` of them present: each is answered.
    let limits = store.limits();
    let (max, present) = (limits.max_limit, limits.default_limit + 1);
    for n in 0..present {
        let k = format!("p-{n}");
        l.upsert("partner", &k, json!({"id": k, "name": "n"}))
            .await?;
    }
    let most: Vec<RecordKey> = (0..max)
        .map(|n| RecordKey::from(format!("p-{n}").as_str()))
        .collect();
    let answer = lender
        .resolve(&most, None)
        .await
        .must("resolving `max_limit` keys")?;
    let records = answer
        .data
        .iter()
        .filter(|r| matches!(r, Resolved::Record(_)))
        .count();
    if answer.data.len() != most.len() || records != present as usize {
        return Err(Failure::new(format!(
            "{max} keys, {present} present: expected {max} entries and {present} records, got {} and {records}",
            answer.data.len()
        )));
    }
    let many: Vec<RecordKey> = (0..=max)
        .map(|n| RecordKey::from(format!("p-{n}").as_str()))
        .collect();
    let answer = lender.resolve(&many, None).await;
    match answer {
        Err(Error::Refused {
            reason: Refusal::TooLarge { max: said },
            ..
        }) if said == max => {}
        other => {
            return Err(Failure::new(format!(
                "{} keys: expected `too_large` at {max}, got {other:?}",
                many.len()
            )));
        }
    }
    // A credential that holds nothing learns nothing of the lender, not
    // even its `max_limit`.
    let stranger = Lender {
        credential: &key("stranger"),
        ..lender
    };
    let answer = stranger.resolve(&many, None).await;
    let answer = answer.must("resolving too many keys for a stranger")?;
    let not_shown = answer.data.len() == many.len()
        && answer
            .data
            .iter()
            .all(|r| matches!(r, Resolved::Unresolved(said) if code(said) == "borrowed_not_shown"));
    match not_shown {
        true => Ok(()),
        false => Err(Failure::new(format!(
            "{} keys for a credential that holds nothing: expected `borrowed_not_shown` for each, got {:?}",
            many.len(),
            entries(&answer.data)
        ))),
    }
}

async fn a_lender_that_keys_the_type_otherwise_refuses_the_whole_call_as_rekeyed(
    store: Store,
    given: Given,
) -> Held {
    let l = Lake::of(store.as_ref());
    keyed_by_id(&l, "partner", false).await?;
    let text = |n: &str| json!({"name": n, "type": {"kind": "text"}});
    l.declare_json(json!({"declare": "type", "name": "member",
        "fields": [text("id"), text("code")], "key": ["code"]}))
        .await?;
    l.declare_json(json!({"declare": "type", "name": "ledger",
        "fields": [text("n")], "key": ["n"]}))
        .await?;
    l.upsert("partner", "p-1", json!({"id": "p-1", "name": "n"}))
        .await?;
    l.upsert("member", "c-1", json!({"id": "m-1", "code": "c-1"}))
        .await?;
    l.upsert("ledger", "7", json!({"n": "7"})).await?;
    let known = Known(vec![
        (
            "reader",
            principal(store.as_ref(), PrincipalKind::Human, "reader", read_all()),
        ),
        (
            "kept",
            principal(
                store.as_ref(),
                PrincipalKind::Human,
                "kept",
                kept_from(&["partner", "member", "ledger"]),
            ),
        ),
    ]);
    // The borrow keys `partner` by a field the lender no longer has,
    // `member` by a field the lender no longer keys it by, and `ledger`
    // by a number where the lender keys it by text.
    let cases = [
        ("partner", "code", StorageKind::Text, "p-1"),
        ("member", "id", StorageKind::Text, "m-1"),
        ("ledger", "n", StorageKind::Number, "7"),
    ];
    for (ty, by, kind, at) in cases {
        let b = borrow(&store, ty, &[(by, kind)]);
        let (reader, kept) = (key("reader"), key("kept"));
        let lender = |credential| Lender {
            store: Some(store.as_ref()),
            principals: &known,
            credential,
            borrow: &b,
        };
        let rekeyed =
            json!({"code": "borrowed_rekeyed", "lake": store.lake().as_str(), "type": ty});
        let r = lender(&reader);
        let got = r.get(parsed(json!({"key": at}))?).await;
        let found = r.find(Find::default()).await;
        let hits = r.search(searched(ty, SearchMode::lexical("n"), 10)).await;
        let res = r.resolve(&keys(&[at]), None).await;
        let reads = [
            ("get", invalid_like(&got, &rekeyed), format!("{got:?}")),
            ("find", invalid_like(&found, &rekeyed), format!("{found:?}")),
            ("search", invalid_like(&hits, &rekeyed), format!("{hits:?}")),
            ("resolve", invalid_like(&res, &rekeyed), format!("{res:?}")),
        ];
        if let Some((read, _, answer)) = reads.iter().find(|(_, held, _)| !held) {
            return Err(Failure::new(format!(
                "`{ty}` borrowed keyed by `{by}` as {kind:?}: expected {rekeyed} from a borrowed `{read}` for a caller shown it, got {answer}"
            )));
        }
        let answer = lender(&kept).resolve(&keys(&[at]), None).await;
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
    let _ = given;
    Ok(())
}

async fn a_borrowed_type_keyed_by_several_fields_is_answered_by_each_key(
    store: Store,
    given: Given,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({"declare": "type", "name": "seat",
        "fields": [{"name": "row", "type": {"kind": "text"}}, {"name": "n", "type": {"kind": "number"}}],
        "key": ["row", "n"]}))
        .await?;
    for (row, n) in [("a", 1), ("a", 2), ("b", 1)] {
        l.upsert("seat", &format!("{row}:{n}"), json!({"row": row, "n": n}))
            .await?;
    }
    let b = borrow(
        &store,
        "seat",
        &[("row", StorageKind::Text), ("n", StorageKind::Number)],
    );
    let twin = borrower(&store, &given, &b).await?;
    let known = Known(vec![("owner", l.own.clone())]);
    let lender = Lender {
        store: Some(store.as_ref()),
        principals: &known,
        credential: &key("owner"),
        borrow: &b,
    };
    let asked = keys(&["b:1", "a:2.0", "a:3", "a", "a:x"]);
    let answer = lender.resolve(&asked, None).await;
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
    own_positions(&store, &twin, answer.position, None, "keys of two fields").await
}

async fn a_borrowed_type_keyed_by_a_decimal_is_answered_by_the_key_as_written(
    store: Store,
    given: Given,
) -> Held {
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({"declare": "type", "name": "price",
        "fields": [{"name": "amt", "type": {"kind": "decimal"}}], "key": ["amt"]}))
        .await?;
    for amt in ["12450.00", "7.5", "12450"] {
        l.upsert("price", amt, json!({"amt": amt})).await?;
    }
    let b = borrow(&store, "price", &[("amt", StorageKind::Decimal)]);
    let twin = borrower(&store, &given, &b).await?;
    let known = Known(vec![("owner", l.own.clone())]);
    let lender = Lender {
        store: Some(store.as_ref()),
        principals: &known,
        credential: &key("owner"),
        borrow: &b,
    };
    let asked = keys(&["12450.00", "7.5", "12450.0", "1e3", "12450"]);
    let answer = lender.resolve(&asked, None).await;
    let answer = answer.must("resolving decimal keys")?;
    let got: Vec<String> = entries(&answer.data)
        .into_iter()
        .map(|e| e.split('@').next().unwrap_or_default().to_owned())
        .collect();
    let expected = ["12450.00", "7.5", "borrowed_gone", "borrowed_gone", "12450"];
    if got != expected {
        return Err(Failure::new(format!("expected {expected:?}, got {got:?}")));
    }
    own_positions(&store, &twin, answer.position, None, "decimal keys").await
}

/// Has the lake's first `find` and the look for chosen order indexes beside
/// it (041) done, so a view's fault planted next meets the read it is for.
async fn swept(store: &Store, who: &Principal, ty: &str, fails: &super::forgotten::Fails) -> Held {
    const MANY: u32 = 1 << 20;
    fails[16].store(MANY, Ordering::SeqCst);
    let (catalog, ty) = (store.catalog(WriteContext::default()), TypeName::from(ty));
    let found = catalog.find(who, &ty, Find::default()).await;
    found.must("the lake's first find")?;
    let had = || MANY - fails[16].load(Ordering::SeqCst);
    let began = std::time::Instant::now();
    while had() < 2 && began.elapsed() < std::time::Duration::from_secs(10) {
        crate::conformance::fixture::pause(std::time::Duration::from_millis(2)).await;
    }
    let had = MANY - fails[16].swap(0, Ordering::SeqCst);
    match had {
        2.. => Ok(()),
        _ => Err(Failure::new(format!(
            "the lake's first find: expected its read and the look for chosen indexes beside it, two views, got {had}"
        ))),
    }
}

async fn keys_the_borrowed_key_cannot_hold_are_gone_and_never_asked(
    store: Store,
    given: Given,
) -> Held {
    let fails: super::forgotten::Fails = Arc::default();
    let wrap = super::forgotten::failing(&fails);
    let store = (given.fault)(store, Default::default(), wrap)
        .await
        .map_err(|e| Failure::new(format!("the lender's open was refused: {e}")))?;
    let l = Lake::of(store.as_ref());
    l.declare_json(json!({"declare": "type", "name": "seat",
        "fields": [{"name": "row", "type": {"kind": "text"}}, {"name": "n", "type": {"kind": "number"}}],
        "key": ["row", "n"]}))
        .await?;
    l.upsert("seat", "a:1", json!({"row": "a", "n": 1})).await?;
    let b = borrow(
        &store,
        "seat",
        &[("row", StorageKind::Text), ("n", StorageKind::Number)],
    );
    let twin = borrower(&store, &given, &b).await?;
    swept(&store, &l.own, "seat", &fails).await?;
    let known = Known(vec![("owner", l.own.clone())]);
    let lender = Lender {
        store: Some(store.as_ref()),
        principals: &known,
        credential: &key("owner"),
        borrow: &b,
    };
    // The one view had is the one that settles whether the caller is
    // shown the type, keyed as declared; a second, which asking a key
    // would take, fails.
    fails[16].store(1, Ordering::SeqCst);
    fails[14].store(1, Ordering::SeqCst);
    let answer = lender
        .resolve(&keys(&["a", "a:x", "a:1:2", ":1"]), None)
        .await;
    let (shown, unasked) = (
        fails[16].swap(0, Ordering::SeqCst) == 0,
        fails[14].swap(0, Ordering::SeqCst) == 1,
    );
    let answer = answer.must("resolving keys no borrowed key can be")?;
    let gone = entries(&answer.data);
    if !shown || !unasked || gone != ["borrowed_gone"; 4] {
        return Err(Failure::new(format!(
            "keys no borrowed key can be: expected four `borrowed_gone`, the caller's sight settled and no key asked, got {gone:?}, settled: {shown}, asked: {}",
            !unasked
        )));
    }
    own_positions(
        &store,
        &twin,
        answer.position,
        None,
        "keys no borrowed key can be",
    )
    .await
}
