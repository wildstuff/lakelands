//! A key the key store gives is proven against the log before it opens
//! or seals anything (`docs/decisions/058-a-source-may-be-forgotten.md`,
//! lakelands#1881).
//!
//! A key store restored from another backup, or pointed at another lake,
//! can give other bytes under a version's id. Such a key is refused as
//! `key_other` at the writer's open and at the next ingest window, before
//! anything is sealed under it; a key the key store no longer gives is
//! refused at the next window as `key_missing`, and one it gives again is
//! taken again.

use lakelands_api::IngestOpts;
use lakelands_api::id::KeyId;

use super::erasable::{first, person, read, with};
use crate::conformance::fixture::source_record;
use crate::conformance::prelude::*;

check!(
    KEY_OTHER = a_key_given_with_other_bytes_is_refused_at_the_open_and_the_window,
    "058 (lakelands#1881): a key the key store gives is proven against the first value its version sealed before the lake opens or seals anything under it: with `crm`'s key deleted from the key store between two ingest windows of one writer, the next ingest is refused unavailable as `key_missing` naming the source and the version and appends nothing, and with the key given back it seals again; with other bytes given under that version the next ingest is refused unavailable as `key_other`, naming the source, the version and the position of `p1`'s ingest, and appends nothing, and the writer's open is refused the same; where that first value was sealed apart and its key apart destroyed, the version is proven by the next value whose key apart stands, so other bytes name that value's position; and where every key apart of a version's values is destroyed, the lake opens",
    reopens
);

async fn a_key_given_with_other_bytes_is_refused_at_the_open_and_the_window(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) =
        crate::conformance::fixture::reopen_with_keys(&reopen, store, "with a key store").await?;
    let (lake, crm, erp) = (
        store.lake().clone(),
        SourceId::from("crm"),
        SourceId::from("erp"),
    );
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let mark = store.head().await.must("reading the head")?;
    let ada = |k: &str| source_record("person", k, json!({"id": k, "name": "Ada"}));
    l.ingest("crm", vec![ada("p1")])
        .await
        .must("ingesting p1")?;
    let at = position_of(store.as_ref(), mark, "p1").await?;
    let k = first(&keys, store.as_ref(), "crm")?;
    let right = keys
        .key(&lake, &crm, &k)
        .ok()
        .flatten()
        .map(|k| k.0)
        .ok_or_else(|| Failure::new("the key store gives no bytes for `crm`'s key"))?;
    let mut wrong = right;
    wrong[0] ^= 0xff;

    // Deleted between two windows of the same writer: refused, nothing
    // appended; given back: sealed again.
    keys.give((&lake, &crm), &k, None);
    let before = store.head().await.must("reading the head")?;
    let refused = l.ingest("crm", vec![ada("p2")]).await;
    ensure!(
        matches!(&refused, Err(Error::Unavailable { situation })
            if matches!(&**situation, Situation::KeyMissing { source, key } if source == &crm && key == &k)),
        "an ingest of `crm` after the key store stopped giving its key `{k}` must answer unavailable as `key_missing` naming them; it answered {refused:?}"
    );
    let head = store.head().await.must("reading the head")?;
    ensure!(
        head == before,
        "the ingest refused for a missing key appended up to {head}"
    );
    keys.give((&lake, &crm), &k, Some(right));
    l.ingest("crm", vec![ada("p2")])
        .await
        .must("ingesting p2 with the key given back")?;
    let v = read(&l, "p2", "name").await?;
    ensure!(
        v == json!("Ada"),
        "`p2`, sealed with the key given back, reads `name` Ada; it reads {v}"
    );

    // Other bytes under the same id: refused at the window and at the open.
    keys.give((&lake, &crm), &k, Some(wrong));
    let other = |r: Option<&Error>, (s, i, p): (&SourceId, &KeyId, Position)| {
        matches!(r, Some(Error::Unavailable { situation })
            if matches!(&**situation, Situation::KeyOther { source, key, position }
                if source == s && key == i && *position == p))
    };
    let before = store.head().await.must("reading the head")?;
    let refused = l.ingest("crm", vec![ada("p3")]).await;
    ensure!(
        other(refused.as_ref().err(), (&crm, &k, at)),
        "an ingest of `crm` whose key store gives other bytes under `{k}` must answer unavailable as `key_other` naming the source, the key and position {at}; it answered {refused:?}"
    );
    let head = store.head().await.must("reading the head")?;
    ensure!(
        head == before,
        "the ingest refused for other bytes appended up to {head}"
    );
    let opened = reopen(store.clone(), with(&keys)).await;
    ensure!(
        other(opened.as_ref().err(), (&crm, &k, at)),
        "a writer's open whose key store gives other bytes under `crm`'s `{k}` must answer unavailable as `key_other` naming the source, the key and position {at}; it answered {:?}",
        opened.as_ref().err()
    );
    keys.give((&lake, &crm), &k, Some(right));
    let store = reopen(store.clone(), with(&keys))
        .await
        .map_err(|e| Failure::new(format!("opening the lake with its key store failed: {e}")))?;

    // A version whose first value was sealed apart, its key apart destroyed.
    let l = Lake::of(store.as_ref());
    let mark = store.head().await.must("reading the head")?;
    apart(&l, "one", vec![ada("p5")]).await?;
    apart(&l, "two", vec![ada("p6")]).await?;
    let six = position_of(store.as_ref(), mark, "p6").await?;
    let e = first(&keys, store.as_ref(), "erp")?;
    let [d1, d2] = <[KeyId; 2]>::try_from(keys.apart(&lake, &erp))
        .map_err(|held| Failure::new(format!("`erp`'s two keys apart; held {held:?}")))?;
    keys.destroy_apart(&lake, &erp, &d1)
        .must("destroying `one`'s key apart")?;
    let given = keys
        .key(&lake, &erp, &e)
        .ok()
        .flatten()
        .map(|k| k.0)
        .ok_or_else(|| Failure::new("the key store gives no bytes for `erp`'s key"))?;
    let mut swapped = given;
    swapped[0] ^= 0xff;
    keys.give((&lake, &erp), &e, Some(swapped));
    let opened = reopen(store.clone(), with(&keys)).await;
    ensure!(
        other(opened.as_ref().err(), (&erp, &e, six)),
        "a writer's open whose key store gives other bytes under `erp`'s `{e}`, the first value it sealed apart under a destroyed key, must answer `key_other` at the next value's position {six}; it answered {:?}",
        opened.as_ref().err()
    );
    keys.give((&lake, &erp), &e, Some(given));
    keys.destroy_apart(&lake, &erp, &d2)
        .must("destroying `two`'s key apart")?;
    let store = reopen(store.clone(), with(&keys)).await.map_err(|e| {
        Failure::new(format!(
            "a lake whose every value of `erp`'s `{e}` is sealed apart under a destroyed key must open; opening it failed: {e}"
        ))
    })?;
    let l = Lake::of(store.as_ref());
    let v = read(&l, "p1", "name").await?;
    ensure!(
        v == json!("Ada"),
        "reopened, `p1` reads `name` Ada; it reads {v}"
    );
    Ok(())
}

/// Ingest `records` from `erp` in the delivery `delivery`, sealed apart.
async fn apart(l: &Lake, delivery: &str, records: Vec<SourceRecord>) -> Held {
    let opts = IngestOpts {
        delivery: Some(delivery.into()),
        sealed_apart: true,
        ..IngestOpts::default()
    };
    let erp = SourceId::from("erp");
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &erp, opts, records);
    said.await
        .must(&format!("ingesting `{delivery}` sealed apart"))
        .map(drop)
}

/// The position of the `record_ingested` of `key` after `after`.
async fn position_of(
    store: &dyn LakeStore,
    after: Position,
    key: &str,
) -> Result<Position, Failure> {
    let events = events_after(store, after).await?;
    let of = |e: &&Event| matches!(&e.body, EventBody::RecordIngested { key: k, .. } if k == key);
    events
        .iter()
        .find(of)
        .map(|e| e.position)
        .ok_or_else(|| Failure::new(format!("no `record_ingested` of `{key}` after {after}")))
}
