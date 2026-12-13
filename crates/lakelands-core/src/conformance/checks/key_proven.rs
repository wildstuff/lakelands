//! A key the key store gives is proven against the log before it opens
//! or seals anything (`docs/decisions/058-a-source-may-be-forgotten.md`,
//! lakelands#1881).
//!
//! A key store restored from another backup, or pointed at another lake,
//! can give other bytes under a version's id. Such a key is refused as
//! `key_other` at the writer's open and at the next ingest window, before
//! anything is sealed under it; a key the key store no longer gives is
//! refused at the next window as `key_missing`, and one it gives again is
//! taken again. A version is proven where it is first loaded and again at
//! each window that finds other bytes: the first value it seals is sealed
//! under the bytes then loaded, and by the next window that value is in
//! the list of first uses, so other bytes given since are proven there.

use lakelands_api::IngestOpts;
use lakelands_api::engine::OpenMode;
use lakelands_api::id::KeyId;

use super::erasable::{Keys, again, first, person, read, with};
use crate::conformance::Lines;
use crate::conformance::backing::{KIND, made, plug, unplug};
use crate::conformance::fixture::{canonical_line, source_record};
use crate::conformance::prelude::*;
use crate::log::PROOF_PAGE;

check!(
    KEY_OTHER = a_key_given_with_other_bytes_is_refused_at_the_open_and_the_window,
    "058 (lakelands#1881): a key the key store gives is proven against the first value its version sealed before the lake opens or seals anything under it: with `crm`'s key deleted from the key store between two ingest windows of one writer, the next ingest is refused unavailable as `key_missing` naming the source and the version and appends nothing, and with the key given back it seals again; with other bytes given under that version the next ingest is refused unavailable as `key_other`, naming the source, the version and the position of `p1`'s ingest, and appends nothing, and the writer's open is refused the same; where that first value was sealed apart and its key apart given with other bytes, the value cannot say which key is other and the version is proven by the next value, so the lake opens; with that key apart destroyed and the next value 257 values on, past a page of the walk and before a later version's first use, other bytes under the version name that value's position; where every key apart of a version's values is destroyed, the lake opens; and a version with nothing left to open takes other bytes given under it at the next window, seals under them, and opens with them",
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
        .doing("opening the lake with its key store failed")?;

    // A version whose first value was sealed apart, the next a page of
    // the log further on.
    let l = Lake::of(store.as_ref());
    let mark = store.head().await.must("reading the head")?;
    apart(
        &l,
        "one",
        (0..=PROOF_PAGE).map(|i| ada(&format!("q{i}"))).collect(),
    )
    .await?;
    apart(&l, "two", vec![ada("p6")]).await?;
    let six = position_of(store.as_ref(), mark, "p6").await?;
    let e = first(&keys, store.as_ref(), "erp")?;
    let [d1, _] = <[KeyId; 2]>::try_from(keys.apart(&lake, &erp))
        .map_err(|held| Failure::new(format!("`erp`'s two keys apart; held {held:?}")))?;
    let bytes = |id: &KeyId| {
        let given = keys.key(&lake, &erp, id).ok().flatten();
        given
            .map(|k| k.0)
            .ok_or_else(|| Failure::new(format!("no bytes for `erp`'s `{id}`")))
    };
    let flip = |mut b: [u8; 32]| {
        b[0] ^= 0xff;
        b
    };
    // Other bytes under the first value's key apart: not the version's.
    keys.give((&lake, &erp), &d1, Some(flip(bytes(&d1)?)));
    let store = reopen(store.clone(), with(&keys)).await.map_err(|e| {
        Failure::new(format!(
            "a lake whose key store gives other bytes under `one`'s key apart, `two`'s opening under `erp`'s version, must open; it answered {e}"
        ))
    })?;
    keys.destroy_apart(&lake, &erp, &d1)
        .must("destroying `one`'s key apart")?;
    // A later version, so the walk has an end before the log's.
    lakelands_api::seam::KeyStore::create(keys.as_ref(), &lake, &erp).must("rotating `erp`")?;
    let store = again(&reopen, store, with(&keys), "with `erp` rotated").await?;
    apart(&Lake::of(store.as_ref()), "three", vec![ada("p7")]).await?;
    let given = bytes(&e)?;
    keys.give((&lake, &erp), &e, Some(flip(given)));
    let opened = reopen(store.clone(), with(&keys)).await;
    ensure!(
        other(opened.as_ref().err(), (&erp, &e, six)),
        "a writer's open whose key store gives other bytes under `erp`'s `{e}`, the first value it sealed apart under a destroyed key and {PROOF_PAGE} more, must answer `key_other` at the next value's position {six}; it answered {:?}",
        opened.as_ref().err()
    );
    keys.give((&lake, &erp), &e, Some(given));
    for d in keys.apart(&lake, &erp) {
        keys.destroy_apart(&lake, &erp, &d)
            .must(&format!("destroying `{d}`"))?;
    }
    let store = reopen(store.clone(), with(&keys)).await.map_err(|e| {
        Failure::new(format!(
            "a lake whose every value of `erp`'s versions is sealed apart under a destroyed key must open; opening it failed: {e}"
        ))
    })?;
    // Nothing left to open wrongly: other bytes are taken, and sealed under.
    let v2 = (keys.ids(&lake, &erp).ok().unwrap_or_default().pop())
        .ok_or_else(|| Failure::new("`erp` holds no version"))?;
    keys.give((&lake, &erp), &v2, Some(flip(bytes(&v2)?)));
    let l = Lake::of(store.as_ref());
    l.ingest("erp", vec![ada("p8")])
        .await
        .must("ingesting p8 under a version with nothing left to open")?;
    let store = reopen(store.clone(), with(&keys)).await.map_err(|e| {
        Failure::new(format!(
            "a lake whose `erp` version `{v2}` sealed `p8` under the bytes given since must open; opening it failed: {e}"
        ))
    })?;
    let l = Lake::of(store.as_ref());
    for p in ["p1", "p8"] {
        let v = read(&l, p, "name").await?;
        ensure!(
            v == json!("Ada"),
            "reopened, `{p}` reads `name` Ada; it reads {v}"
        );
    }
    Ok(())
}

check!(
    KEY_OTHER_FOLD = a_key_given_with_other_bytes_is_refused_where_the_fold_opens_a_value,
    "058 (lakelands#1884): other bytes under a key's version are refused `key_other`, naming the source, the key and the position of the value, where the fold meets them, not as `unsealable`: in a rebuild of the projection from the log, and in the catch-up of a writer's open over events appended after its last fold; a sealed value damaged under the right key is still refused `unsealable` where the version has an earlier value to prove it by; the version's first value is the other check",
    given
);

async fn a_key_given_with_other_bytes_is_refused_where_the_fold_opens_a_value(
    store: Store,
    given: Given,
) -> Held {
    let keys = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&keys), "with a key store").await?;
    let (lake, crm) = (store.lake().clone(), SourceId::from("crm"));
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
    let named = |r: Option<&Error>| {
        matches!(r, Some(Error::Unavailable { situation })
            if matches!(&**situation, Situation::KeyOther { source, key, position }
                if source == &crm && key == &k && *position == at))
    };

    // A rebuild from the log, the other bytes given.
    keys.give((&lake, &crm), &k, Some(wrong));
    let none: Lines = Box::new(|_, _| (Vec::new(), 0));
    let c = (given.continued)(
        Some(store.clone()),
        lake.clone(),
        none,
        OpenMode::Rebuild,
        with(&keys),
    );
    let c = c.await.doing("rebuilding the lake")?;
    ensure!(
        named(c.opened.as_ref().err()),
        "a rebuild whose key store gives other bytes under `crm`'s `{k}` must answer unavailable as `key_other` naming the source, the key and position {at}; it answered {:?}",
        c.opened.as_ref().err()
    );
    keys.give((&lake, &crm), &k, Some(right));
    let c = (given.continued)(
        Some(store.clone()),
        lake.clone(),
        Box::new(|_, _| (Vec::new(), 0)),
        OpenMode::Rebuild,
        with(&keys),
    );
    let store = c
        .await
        .doing("rebuilding the lake")?
        .opened
        .doing("rebuilding with the right key")?;

    // A catch-up over a value appended below the store after its last
    // fold: a copy of `p1`'s event, whole, then one damaged.
    let p1 = log_events(store.as_ref())
        .await?
        .into_iter()
        .find(|e| e.position == at)
        .ok_or_else(|| Failure::new("`p1`'s event is in the log"))?;
    keys.give((&lake, &crm), &k, Some(wrong));
    let c = (given.continued)(
        Some(store),
        lake.clone(),
        copy_of(p1.clone(), false, None),
        OpenMode::Write,
        with(&keys),
    );
    let c = c.await.doing("appending below the store")?;
    ensure!(
        named(c.opened.as_ref().err()),
        "a writer's open whose catch-up meets a value of `crm`'s `{k}` while the key store gives other bytes must answer unavailable as `key_other` naming the source, the key and position {at}; it answered {:?}",
        c.opened.as_ref().err()
    );

    // Damaged under the right key: unsealable, as before.
    keys.give((&lake, &crm), &k, Some(right));
    let c = (given.continued)(
        None,
        lake.clone(),
        copy_of(p1, true, None),
        OpenMode::Write,
        with(&keys),
    );
    let c = c.await.doing("appending a damaged value below the store")?;
    ensure!(
        matches!(c.opened.as_ref().err(), Some(Error::Unavailable { situation })
            if matches!(&**situation, Situation::Unsealable { .. })),
        "a writer's open whose catch-up meets a value of `crm` damaged under the right key must answer unavailable as `unsealable`; it answered {:?}",
        c.opened.as_ref().err()
    );

    Ok(())
}

/// A line below the store: `p1`'s event again, at the next position,
/// under `key` if given, its box damaged if `damaged`.
fn copy_of(p1: lakelands_api::event::Event, damaged: bool, key: Option<KeyId>) -> Lines {
    Box::new(move |(tip, prev), fence| {
        let mut e = p1;
        if let (Some(key), Some(s)) = (key, e.sealed.as_mut()) {
            s.key = key;
        }
        if damaged && let Some(b) = e.sealed.as_mut().and_then(|s| s.boxed.as_mut()) {
            let first = if b.starts_with('A') { "B" } else { "A" };
            b.replace_range(..1, first);
        }
        let position = tip.next();
        e.id = lakelands_api::event::EventId(format!("{:032x}", position.0));
        (e.position, e.prev, e.fence) = (position, prev, fence);
        (vec![canonical_line(e)], 0)
    })
}

check!(
    KEY_OTHER_FIRST = a_rebuild_over_a_versions_damaged_first_value_cannot_tell_it_from_other_bytes,
    "058 (lakelands#1884): a rebuild that meets a version's first sealed value damaged, under the right key, refuses it `key_other`, naming the source, the key and the value's position: nothing earlier proves the version, and the damage is not told from other bytes",
    given
);

async fn a_rebuild_over_a_versions_damaged_first_value_cannot_tell_it_from_other_bytes(
    store: Store,
    given: Given,
) -> Held {
    let keys = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&keys), "with a key store").await?;
    let (lake, crm) = (store.lake().clone(), SourceId::from("crm"));
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let mark = store.head().await.must("reading the head")?;
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    l.ingest("crm", vec![ada]).await.must("ingesting p1")?;
    let at = position_of(store.as_ref(), mark, "p1").await?;
    let k = first(&keys, store.as_ref(), "crm")?;
    let p1 = log_events(store.as_ref())
        .await?
        .into_iter()
        .find(|e| e.position == at)
        .ok_or_else(|| Failure::new("`p1`'s event is in the log"))?;
    let right = keys
        .key(&lake, &crm, &k)
        .ok()
        .flatten()
        .map(|k| k.0)
        .ok_or_else(|| Failure::new("the key store gives no bytes for `crm`'s key"))?;
    let k2 = lakelands_api::seam::KeyStore::create(keys.as_ref(), &lake, &crm)
        .must("making a version")?;
    keys.give((&lake, &crm), &k2, Some(right));
    let c = (given.continued)(
        Some(store),
        lake.clone(),
        copy_of(p1, true, Some(k2.clone())),
        OpenMode::Rebuild,
        with(&keys),
    );
    let c = c.await.doing("rebuilding over a damaged first value")?;
    ensure!(
        matches!(c.opened.as_ref().err(), Some(Error::Unavailable { situation })
            if matches!(&**situation, Situation::KeyOther { source, key, .. }
                if source == &crm && key == &k2)),
        "a rebuild whose first value of a version of `crm`'s key is damaged must answer unavailable as `key_other` naming `crm` and the version; it answered {:?}",
        c.opened.as_ref().err()
    );
    Ok(())
}

check!(
    KEY_OTHER_APART = a_key_apart_given_with_other_bytes_is_refused_where_the_fold_opens_its_value,
    "058, 065 (lakelands#1883): a delivery's key apart is proven against the first value it sealed where the fold fails to open a value it sealed: with other bytes given under it, a rebuild of the projection from the log, and the catch-up of a writer's open over a later value of that delivery appended after its last fold, are refused unavailable as `key_other`, naming the source, the key apart and the position of its first value, not as `unsealable`; a later value of the delivery damaged under the right keys is still refused `unsealable`, in that catch-up and in a rebuild over it",
    given
);

async fn a_key_apart_given_with_other_bytes_is_refused_where_the_fold_opens_its_value(
    store: Store,
    given: Given,
) -> Held {
    let keys = Arc::new(Keys::default());
    let store = again(&given.reopen, store, with(&keys), "with a key store").await?;
    let (lake, erp) = (store.lake().clone(), SourceId::from("erp"));
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let ada = |k: &str| source_record("person", k, json!({"id": k, "name": "Ada"}));
    // The version's first value is not sealed apart: it proves the version.
    l.ingest("erp", vec![ada("p1")])
        .await
        .must("ingesting p1")?;
    let mark = store.head().await.must("reading the head")?;
    apart(&l, "one", vec![ada("p2")]).await?;
    apart(&l, "one", vec![ada("p3")]).await?;
    let (two, three) = (
        position_of(store.as_ref(), mark, "p2").await?,
        position_of(store.as_ref(), mark, "p3").await?,
    );
    let [a] = <[KeyId; 1]>::try_from(keys.apart(&lake, &erp))
        .map_err(|held| Failure::new(format!("`one`'s one key apart; held {held:?}")))?;
    let p3 = log_events(store.as_ref())
        .await?
        .into_iter()
        .find(|e| e.position == three)
        .ok_or_else(|| Failure::new("`p3`'s event is in the log"))?;
    let right = keys
        .key(&lake, &erp, &a)
        .ok()
        .flatten()
        .map(|k| k.0)
        .ok_or_else(|| Failure::new("the key store gives no bytes for `one`'s key apart"))?;
    let mut wrong = right;
    wrong[0] ^= 0xff;
    let named = |r: Option<&Error>| {
        matches!(r, Some(Error::Unavailable { situation })
            if matches!(&**situation, Situation::KeyOther { source, key, position }
                if source == &erp && key == &a && *position == two))
    };

    // A rebuild from the log, other bytes given under the key apart.
    keys.give((&lake, &erp), &a, Some(wrong));
    let c = (given.continued)(
        Some(store.clone()),
        lake.clone(),
        Box::new(|_, _| (Vec::new(), 0)),
        OpenMode::Rebuild,
        with(&keys),
    );
    let c = c.await.doing("rebuilding the lake")?;
    ensure!(
        named(c.opened.as_ref().err()),
        "a rebuild whose key store gives other bytes under `erp`'s key apart `{a}` must answer unavailable as `key_other` naming the source, the key apart and position {two}; it answered {:?}",
        c.opened.as_ref().err()
    );
    keys.give((&lake, &erp), &a, Some(right));
    let c = (given.continued)(
        Some(store.clone()),
        lake.clone(),
        Box::new(|_, _| (Vec::new(), 0)),
        OpenMode::Rebuild,
        with(&keys),
    );
    let store = c
        .await
        .doing("rebuilding the lake")?
        .opened
        .doing("rebuilding with the right key apart")?;

    // A catch-up over a later value of the delivery: a copy of `p3`'s
    // event, whole under other bytes, then damaged under the right ones.
    keys.give((&lake, &erp), &a, Some(wrong));
    let c = (given.continued)(
        Some(store),
        lake.clone(),
        copy_of(p3.clone(), false, None),
        OpenMode::Write,
        with(&keys),
    );
    let c = c.await.doing("appending below the store")?;
    ensure!(
        named(c.opened.as_ref().err()),
        "a writer's open whose catch-up meets a later value of `one` while the key store gives other bytes under its key apart `{a}` must answer unavailable as `key_other` naming the source, the key apart and position {two}; it answered {:?}",
        c.opened.as_ref().err()
    );
    keys.give((&lake, &erp), &a, Some(right));
    let c = (given.continued)(
        None,
        lake.clone(),
        copy_of(p3, true, None),
        OpenMode::Write,
        with(&keys),
    );
    let c = c.await.doing("appending a damaged value below the store")?;
    ensure!(
        matches!(c.opened.as_ref().err(), Some(Error::Unavailable { situation })
            if matches!(&**situation, Situation::Unsealable { .. })),
        "a writer's open whose catch-up meets a later value of `one` damaged under the right keys must answer unavailable as `unsealable`; it answered {:?}",
        c.opened.as_ref().err()
    );

    // A rebuild over the log that now holds the damaged value: the row
    // the fold has just staged, not yet in the view, names the first
    // write under the key apart, so the key is proven and the damage is
    // `unsealable`.
    let c = (given.continued)(
        None,
        lake.clone(),
        Box::new(|_, _| (Vec::new(), 0)),
        OpenMode::Rebuild,
        with(&keys),
    );
    let c = c.await.doing("rebuilding over the damaged value")?;
    ensure!(
        matches!(c.opened.as_ref().err(), Some(Error::Unavailable { situation })
            if matches!(&**situation, Situation::Unsealable { .. })),
        "a rebuild over a later value of `one` damaged under the right keys must answer unavailable as `unsealable`; it answered {:?}",
        c.opened.as_ref().err()
    );
    Ok(())
}

check!(
    KEY_BACKED = a_key_deleted_or_swapped_between_two_backed_writes_is_refused,
    "058 (lakelands#1886): a backed output sealed under a source's key asks its version of the key store again before it is recorded, as an ingest's window does: after `p1`'s call failed, with other bytes given under `crm`'s key and then with that key deleted, a `recompute` is refused unavailable as `key_other` and then as `key_missing`, naming `crm` and the version, as an ingest is, and records nothing but its declaration, the two of them calling again once between them, the answer held, the output never sealed under the bytes held from before; with the key given back the held answer is recorded and `p1` reads `loud` Ada",
    reopens
);

async fn a_key_deleted_or_swapped_between_two_backed_writes_is_refused(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) =
        crate::conformance::fixture::reopen_with_keys(&reopen, store, "with a key store").await?;
    let (lake, crm) = (store.lake().clone(), SourceId::from("crm"));
    let l = Lake::of(store.as_ref());
    let (token, kind) = ("key_backed", KIND);
    let config = json!({"token": token, "echo": "name"});
    l.declare_json(
        json!({"declare": "function", "name": "shout", "backing": kind,
        "inputs": [{"name": "name", "type": {"kind": "text"}}], "config": config}),
    )
    .await?;
    let mut t = person();
    let loud = computed_by("loud", StorageKind::Text, "shout", &["name"]);
    t.fields.push(loud);
    l.declare(t).await?;
    unplug(token);
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    let ingested = l.ingest("crm", vec![ada]).await;
    plug(token);
    ingested.must("ingesting p1, its call refused")?;
    let k = first(&keys, store.as_ref(), "crm")?;
    let right = keys
        .key(&lake, &crm, &k)
        .ok()
        .flatten()
        .map(|k| k.0)
        .ok_or_else(|| Failure::new("the key store gives no bytes for `crm`'s key"))?;
    let mut wrong = right;
    wrong[0] ^= 0xff;
    let recompute = || l.cat.recompute(&l.own, Recompute::Function("shout".into()));
    let calls = made(token);
    let refusals = [
        (Some(wrong), "given with other bytes", "key_other"),
        (None, "deleted", "key_missing"),
    ];
    for (given, what, answer) in refusals {
        keys.give((&lake, &crm), &k, given);
        let before = store.head().await.must("reading the head")?;
        let said = recompute().await;
        let named = match said.as_ref().err().and_then(Error::situation) {
            Some(Situation::KeyOther { source, key, .. }) => {
                answer == "key_other" && (source, key) == (&crm, &k)
            }
            Some(Situation::KeyMissing { source, key }) => {
                answer == "key_missing" && (source, key) == (&crm, &k)
            }
            _ => false,
        };
        ensure!(
            named,
            "with `crm`'s key `{k}` {what} after its call was made, `recompute` is refused \
             unavailable as `{answer}` naming `crm` and the version, as an ingest is; it \
             answered {said:?}"
        );
        let recorded = events_after(store.as_ref(), before).await?;
        let recorded = recorded
            .iter()
            .filter(|e| !matches!(e.body, EventBody::Declared { .. }));
        let v = read(&l, "p1", "loud").await?;
        ensure!(
            recorded.count() == 0 && v != json!("Ada"),
            "with `crm`'s key `{k}` {what} after its call was made, `recompute`'s output of \
             `p1` is refused, never sealed under the bytes held from before: it records \
             nothing but the declaration; `p1` reads `loud` {v}"
        );
    }
    let n = made(token) - calls;
    ensure!(
        n == 1,
        "the refused output's call is made once, its answer held; it was made {n} times"
    );
    keys.give((&lake, &crm), &k, Some(right));
    recompute()
        .await
        .must("recomputing with the key given back")?;
    let v = read(&l, "p1", "loud").await?;
    ensure!(
        v == json!("Ada"),
        "with the key given back, `p1`'s output is recorded and reads `loud` Ada; it reads {v}"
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
