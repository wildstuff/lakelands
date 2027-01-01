//! A delivery sealed apart is shredded alone
//! (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`, lakelands#1214):
//! its values seal under the source's version composed with a key of its
//! own, an output over them under the oldest version it reads composed
//! with every such key, and taking the delivery back destroys its key and
//! no version.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize};

use lakelands_api::error::Case;
use lakelands_api::error::{SendAgain, Written, lock};
use lakelands_api::event::Sealed;
use lakelands_api::id::KeyId;
use lakelands_api::seam::DataKey;
use lakelands_api::{IngestOpts, LakeId};

use super::erasable::{Keys, again, first, person, with};
use super::removed::{Whole, acts, at, erased};
use crate::fixture::source_record;
use crate::prelude::*;

check! { APART_SHREDDED = a_delivery_sealed_apart_is_shredded_alone, "065 (lakelands#1214): `crm` writes `p1` under its first version, then the delivery `late`, sealed apart, writes `p2` and `p3`: each of its events names that version and one key of its own in `sealed.apart`, and `p1` none; after a second version `p4` is sealed under it alone; the preflight of taking `late` back names no version and that key, and counts `name` 2 redacted, 2 shredded and none redacted only; with `require_shredded` the act appends a `values_removed` naming the key in `apart` and no version, and the key store holds both versions and no key apart; `p2` reads its name erased and keeps its note, `p3`, which only `late` wrote, is retired, at the head and before the act, while `p1` and `p4`, under the older and the newer version, read Ada and Dee; a writer opened again and a rebuild each answer the same, the values erased, not lost; and forgetting `crm` destroys the key of a later delivery sealed apart with its versions", reopens }
check! { APART_OUTPUT = an_output_over_an_apart_value_dies_with_either_key, "065 (lakelands#1214): `both` is computed from `name` and `nick` by the suite's backing, answering the nick; `crm` writes `c1`'s and `c2`'s names in ordinary deliveries, `c1`'s under its first version and `c2`'s under its second, and their nicks each in a delivery sealed apart under the second: the output over `c1`'s values is sealed under the first version and `nicks`'s key, `c2`'s under the second alone before `nicks2` and with `nicks2`'s key after it, and `both` reads each nick; taking `nicks2` back destroys its key alone, and `c2` holds no `both` while its name reads Bea; taking back what `crm` wrote before `nicks` destroys the first version alone, and `c1` holds no `both` while its nick reads Countess under the second version and `nicks`'s key, which the key store still holds; no call is made again, after either act, after a reopen and after a rebuild", reopens }
check! { APART_READ = an_output_reads_the_keys_apart_of_the_events_that_wrote_its_values, "065 (lakelands#1423): `pair` computes `both` from `nick` and `city` by the suite's backing, answering the nick; `crm` writes `c2` with the nick Countess and the city Rome, its output sealed under `crm`'s version alone, then the delivery `nicks`, sealed apart, writes `c1`'s nick and then, in the same call, its city, which is not erasable, and an ordinary delivery writes its city again; only the two nicks' ingests are sealed, so each output over the nick takes `nicks`'s key from the event that wrote the nick: each is sealed under `crm`'s version and that key, the one over Rome not `c2`'s, so a set over `both` being Countess takes `c1` in only after `c1`'s own output is recorded, and `both` reads Countess; a writer opened again and a rebuild read the same and make no call again; taking `nicks` back destroys that key alone, and `c1` holds no `both` and no nick while its city reads Oslo, at the head, after a reopen and after a rebuild, no call made again", reopens }
check! { APART_CUT = a_cut_by_time_takes_a_delivery_sealed_apart_with_its_version, "065 (lakelands#1214): `crm` writes `p1`, then the delivery `late`, sealed apart, writes `p2`, both under its first version; after a second version `p3` is sealed under it alone; the preflight of taking back what `crm` wrote before `p3` names the first version and `late`'s key, and counts `name` 2 redacted, 2 shredded and none redacted only; with `require_shredded` the act appends a `values_removed` naming both, and the key store holds the second version alone and no key apart; `p1` and `p2` read their names erased and keep their notes, at the head and before the act, while `p3` reads Cy; a writer opened again and a rebuild each answer the same", reopens }
check! { APART_SET = a_set_forgotten_destroys_the_keys_apart_of_each_source, "065 and 058, extended (lakelands#1214): `crm` writes `p1` under its first version and the delivery `late`, sealed apart, writes `p2`, while `erp` writes `e1`, each record given a note by its owner; forgetting the set of `crm` and `erp` in one act appends a `source_forgotten` for each and destroys `late`'s key with both sources' versions; `p1`, `p2` and `e1` read their names erased under their sources and keep their notes, at the head and before the act; a writer opened again and a rebuild each answer the same", reopens }
check! { APART_DELIVERIES = a_set_of_deliveries_shreds_what_it_takes_whole, "065 (lakelands#1290): `crm` writes `p1` in the delivery `mon` and `p2` in `tue` under its one version, and `p3` in `late`, sealed apart; the preflight of taking back `mon` alone names no version and counts its name redacted only, while the set of `mon`, `tue` and `late` names the version and `late`'s key and counts `name` 3 redacted, 3 shredded and none redacted only; with `require_shredded` the set's act destroys both, the key store holding no version of `crm` and no key apart", reopens }
check! { APART_STREAMING = a_call_writing_past_an_act_takes_a_new_key_apart, "065, 099 (lakelands#1214): an ingest of the delivery `late`, sealed apart, writes `p2` in its first window and then waits; an act taking `late` back lands before its next window, its key store failing to destroy `late`'s key, so the act answers the failure with the key held; the call then writes `p3`, whose `sealed.apart` names a new key, not the one the act named, since the act did not select it; after the road beside the writer's next open finishes the act, `p2` reads its name erased and `p3` reads Cy, as do a writer opened again and a rebuild", reopens }
check! { APART_OFF = an_ingest_not_sealed_apart_seals_as_before, "065 (lakelands#1214): an ingest that does not ask `sealed_apart` seals under the source's version alone, `sealed` naming no `apart` and the key store making no key apart; one that asks it and writes no erasable value seals nothing and asks for no key; and with a key store that makes no key apart, one that asks it and writes an erasable value is refused as unbound (`key_apart`) and appends nothing, while the same records without it are written", reopens }
check! { APART_KEPT = a_delivery_sealed_apart_is_shredded_after_a_crash_and_an_import, "065, 099 (lakelands#1214): an act taking back the delivery `late`, sealed apart, whose key store fails to destroy its key appends its event and answers the failure, the key held; the road beside the writer's next open finishes it, destroying the key, `p2` reads its name erased before the act and at the head, and a repeat appends nothing; an export made after it imports with the key store as it is, `p2` erased and `p1` read; imported beside a key store that makes no key apart, the import opens, nothing asked of it to destroy; imported with a backup of the key store from before the act, the import's finish destroys the backup's key; and imported with no key store it is refused as unbound, `p1`'s version still needed", given }
check! { APART_PER_DELIVERY = a_delivery_a_record_names_is_sealed_under_a_key_of_its_own, "065, extended (lakelands#1528): one call of `crm` in `page`, sealed apart at a `commit_window` of 2, writes `a` and `b` in `item-1`, `c` in `item-2` and `d` in the call's, and quarantines `q` in `item-2`: three keys apart, `item-1`'s shared by `a` and `b` across two windows, and `q`'s cell sealed under `item-2`'s, as `c` is; a later call in `page` writes `e` in `item-1` under `a`'s key and `f` in the call's under `d`'s, making none (126, lakelands#1938); taking `item-1` back with `require_shredded` destroys its key alone, `a`, `b` and `e` retired while `c`, `d` and `f` read their names, after a writer opened again and a rebuild too", reopens }
check! { APART_ASKED_ONCE = a_window_asks_for_its_keys_apart_in_one_request, "065, extended (lakelands#1528): under a key store that counts its requests, six one-record deliveries over two sources sealed apart at a `commit_window` of 6 make one request of six keys and no other, at 2 three requests of two; a window whose keys the call keeps already makes none, nor does a later call whose pairs' rows name a live key (126, lakelands#1938); where the request answers five keys for six, the sixth record's is asked alone and the six are sealed under six keys apart; where the request fails and `create_apart` refuses `unbound` at the record at index 3, that record is refused with `from` 2 and nothing of its window is appended", reopens }
check! { APART_MADE_NOT_READ = a_key_apart_a_call_made_is_not_read_back, "065, extended (lakelands#1937): under a key store that answers the keys it made and counts the reads of them, six one-record deliveries sealed apart at a `commit_window` of 6, and six more at 2, read no key apart, nor does a call of three records in the one delivery `c` at 1, whose later windows find the key the call holds in the row (126, lakelands#1938), while the fifteen records are sealed under thirteen; a writer opened again reads every name, asking the key store for the keys", reopens }

async fn a_key_apart_a_call_made_is_not_read_back(store: Store, reopen: Reopen) -> Held {
    let counted = Arc::new(FailingApart::default());
    let seams = || Seams {
        keys: Some(counted.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams(), "with a counting key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm = SourceId::from("crm");
    let before = store.head().await.must("reading the head")?;
    for (window, at) in [(6, "a"), (2, "b")] {
        let each = |i| SourceRecord {
            delivery: Some(format!("{at}-{i}").into()),
            ..source_record(
                "person",
                &format!("{at}{i}"),
                json!({"id": format!("{at}{i}"), "name": format!("{at}{i}")}),
            )
        };
        let records: Vec<_> = (0..6).map(each).collect();
        let opts = IngestOpts {
            sealed_apart: true,
            commit_window: Some(window),
            ..IngestOpts::default()
        };
        let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, records);
        said.await.must("ingesting six deliveries sealed apart")?;
    }
    let one = |i| {
        let k = format!("c{i}");
        source_record("person", &k, json!({"id": k, "name": k}))
    };
    let opts = IngestOpts {
        delivery: Some("c".into()),
        sealed_apart: true,
        commit_window: Some(1),
        ..IngestOpts::default()
    };
    let records = (0..3).map(one).collect();
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, records);
    said.await.must("ingesting three records in `c`")?;
    let reads = counted.reads.load(Ordering::SeqCst);
    ensure!(
        reads == 0,
        "a call reads no key apart it made: {reads} reads"
    );
    let sealed = seals(store.as_ref(), before).await?;
    let apart: BTreeSet<_> = (sealed.iter()).flat_map(|(_, s)| &s.apart).collect();
    ensure!(
        sealed.len() == 15 && apart.len() == 13,
        "thirteen deliveries are sealed under thirteen keys apart: {sealed:?}"
    );
    let store = again(&reopen, store, seams(), "after the calls").await?;
    let l = Lake::of(store.as_ref());
    for (at_, n) in [("a", 6), ("b", 6), ("c", 3)] {
        for i in 0..n {
            let k = format!("{at_}{i}");
            let r = at(&l, "person", &k, None).await?;
            ensure!(
                r.as_ref()
                    .is_some_and(|r| r.fields.get("name") == Some(&json!(k))),
                "a writer opened again reads `{k}`'s name: {r:?}"
            );
        }
    }
    Ok(())
}

check! { APART_KEYS_NOT_HELD = a_lake_holds_no_key_apart_it_wrote_under, "065, extended (lakelands#1937): ten calls of six new one-record deliveries sealed apart, then ten calls of the last six sent again, leave the writer holding no key apart: a rebuild by the same handle asks the key store for each of the sixty the log names", reopens }

async fn a_lake_holds_no_key_apart_it_wrote_under(store: Store, reopen: Reopen) -> Held {
    let counted = Arc::new(FailingApart::default());
    let seams = Seams {
        keys: Some(counted.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams, "with a counting key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm = SourceId::from("crm");
    for call in (0..10).chain([9; 10]) {
        let each = |i| {
            let k = format!("p{call}-{i}");
            SourceRecord {
                delivery: Some(k.clone().into()),
                ..source_record("person", &k, json!({"id": k, "name": "Ada"}))
            }
        };
        let opts = IngestOpts {
            sealed_apart: true,
            ..IngestOpts::default()
        };
        let records = (0..6).map(each).collect();
        let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, records);
        said.await.must("ingesting six deliveries sealed apart")?;
    }
    let before = counted.reads.load(Ordering::SeqCst);
    store.rebuild().await.must("rebuilding")?;
    let reads = counted.reads.load(Ordering::SeqCst) - before;
    ensure!(
        reads >= 60,
        "a rebuild asks for each of the sixty keys apart: {reads} reads"
    );
    Ok(())
}

async fn a_delivery_a_record_names_is_sealed_under_a_key_of_its_own(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str, name: &str, delivery: Option<&str>| SourceRecord {
        delivery: delivery.map(Into::into),
        ..source_record("person", k, json!({"id": k, "name": name}))
    };
    let records = vec![
        p("a", "Ada", Some("item-1")),
        p("c", "Cy", Some("item-2")),
        p("b", "Bea", Some("item-1")),
        p("d", "Dee", None),
        SourceRecord {
            delivery: Some("item-2".into()),
            ..source_record("person", "q", json!({"id": "q", "name": "Quin", "zz": 1}))
        },
    ];
    let opts = IngestOpts {
        delivery: Some("page".into()),
        sealed_apart: true,
        quarantine_refused: true,
        commit_window: Some(2),
        run: None,
        all_or_nothing: false,
        whole_records: false,
        ..Default::default()
    };
    let mark = store.head().await.must("reading the head")?;
    let said = lakelands_api::ingest_all_with(
        l.cat.as_ref(),
        &l.own,
        &crm,
        opts,
        super::quarantine::lined(records),
    );
    said.await.must("ingesting three deliveries sealed apart")?;
    let sealed = seals(store.as_ref(), mark).await?;
    let of = |k: &str| {
        let s = sealed.iter().find(|(w, _)| *w == format!("ingest {k}"));
        s.map(|(_, s)| s.apart.clone()).unwrap_or_default()
    };
    let (a, b, c, d) = (of("a"), of("b"), of("c"), of("d"));
    let q = (sealed.iter().find(|(w, _)| w == "quarantined q")).map(|(_, s)| &s.apart);
    let made = keys.apart(store.lake(), &crm);
    ensure!(
        a.len() == 1
            && a == b
            && c.len() == 1
            && d.len() == 1
            && a != c
            && c != d
            && a != d
            && q == Some(&c)
            && made.len() == 3,
        "`a` and `b` share `item-1`'s key, `c` and `d` each have one of their own, and \
         `q` is sealed under `c`'s: \
         {sealed:?}, the key store holding {made:?}"
    );
    let later = store.head().await.must("reading the head")?;
    apart(
        &l,
        "page",
        vec![p("e", "Eve", Some("item-1")), p("f", "Fay", None)],
    )
    .await?;
    let sealed = seals(store.as_ref(), later).await?;
    let of = |k: &str| {
        let s = sealed.iter().find(|(w, _)| *w == format!("ingest {k}"));
        s.map(|(_, s)| s.apart.clone()).unwrap_or_default()
    };
    let made = keys.apart(store.lake(), &crm);
    ensure!(
        of("e") == a && of("f") == d && made.len() == 3,
        "a later call in `page` seals `e` under `item-1`'s key and `f` under the call's: \
         {sealed:?}, the key store holding {made:?}"
    );
    let item = Selection::Delivery("item-1".into());
    store
        .remove_values(&crm, &item, true, None)
        .await
        .must("taking `item-1` back, shredded")?;
    let mut left = keys.apart(store.lake(), &crm);
    left.sort();
    let mut want = [c[0].clone(), d[0].clone()];
    want.sort();
    ensure!(
        left == want,
        "taking `item-1` back destroys {a:?} alone: the key store holds {left:?}"
    );
    let read = async |l: &Lake, by: &str| {
        for k in ["a", "b", "e"] {
            let r = at(l, "person", k, None).await?;
            ensure!(r.is_none(), "{by}, `{k}` is retired: {r:?}");
        }
        for (k, name) in [("c", "Cy"), ("d", "Dee"), ("f", "Fay")] {
            let r = at(l, "person", k, None).await?;
            ensure!(
                r.as_ref()
                    .is_some_and(|r| r.fields.get("name") == Some(&json!(name))),
                "{by}, `{k}` reads {name}: {r:?}"
            );
        }
        Ok::<_, Failure>(())
    };
    read(&l, "after the act").await?;
    let store = again(&reopen, store, with(&keys), "after the act").await?;
    read(&Lake::of(store.as_ref()), "a writer opened again").await?;
    store.rebuild().await.must("rebuilding")?;
    read(&Lake::of(store.as_ref()), "after a rebuild").await
}

async fn a_window_asks_for_its_keys_apart_in_one_request(store: Store, reopen: Reopen) -> Held {
    let counted = Arc::new(FailingApart::default());
    let seams = Seams {
        keys: Some(counted.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams, "with a counting key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    // The record `k`, in the delivery `delivery`, of `crm` or `erp`.
    let p = |k: String, delivery: String, erp: bool| SourceRecord {
        source: erp.then(|| "erp".into()),
        delivery: Some(delivery.into()),
        ..source_record("person", &k, json!({"id": k, "name": "Ada"}))
    };
    let six = |at: &str| -> Vec<_> {
        let each = |i| p(format!("{at}{i}"), format!("{at}-{i}"), i % 2 == 1);
        (0..6).map(each).collect()
    };
    let call = async |window: u32, records: Vec<SourceRecord>| {
        lock(&counted.asked).clear();
        let opts = IngestOpts {
            sealed_apart: true,
            commit_window: Some(window),
            ..IngestOpts::default()
        };
        let crm = SourceId::from("crm");
        let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, records);
        (said.await, lock(&counted.asked).clone())
    };
    for (window, at, want) in [(6, "a", vec![Some(6)]), (2, "b", vec![Some(2); 3])] {
        let (said, asked) = call(window, six(at)).await;
        said.must(&format!("ingesting six deliveries at a window of {window}"))?;
        ensure!(
            asked == want,
            "at a window of {window} the key store is asked {want:?}: {asked:?}"
        );
    }
    let kept = (0..4).map(|i| p(format!("c{i}"), format!("c-{}", i % 2), i % 2 == 1));
    let (said, asked) = call(2, kept.collect()).await;
    said.must("ingesting two deliveries over two windows")?;
    ensure!(
        asked == [Some(2)],
        "a window whose keys the call keeps makes no request: {asked:?}"
    );
    let later = (0..6).map(|i| p(format!("f{i}"), format!("a-{i}"), i % 2 == 1));
    let (said, asked) = call(6, later.collect()).await;
    said.must("ingesting six records in deliveries written before")?;
    ensure!(
        asked.is_empty(),
        "a pair whose row names a live key is not asked for: {asked:?}"
    );
    let before = store.head().await.must("reading the head")?;
    counted.short.store(true, Ordering::SeqCst);
    let (said, asked) = call(6, six("d")).await;
    counted.short.store(false, Ordering::SeqCst);
    said.must("ingesting six deliveries whose request answers five keys")?;
    let sealed = seals(store.as_ref(), before).await?;
    let apart: BTreeSet<_> = (sealed.iter()).flat_map(|(_, s)| &s.apart).collect();
    ensure!(
        asked == [Some(6), None] && sealed.len() == 6 && apart.len() == 6,
        "a request answering five keys for six asks the sixth alone and seals each record \
         under a key apart of its own: asked {asked:?}, sealed {sealed:?}"
    );
    counted.fails.store(true, Ordering::SeqCst);
    *lock(&counted.alone) = Some(3);
    let (said, _) = call(2, six("e")).await;
    let refused = matches!(
        &said,
        Err(Error::Ingested { index: 3, from: 2, error, .. })
            if matches!(**error, Error::Unbound { .. })
    );
    ensure!(
        refused,
        "the record at index 3 is refused unbound from 2: {said:?}"
    );
    for (k, there) in [("e0", true), ("e1", true), ("e2", false), ("e3", false)] {
        let r = at(&l, "person", k, None).await?;
        ensure!(r.is_some() == there, "after the refusal, `{k}` read {r:?}");
    }
    Ok(())
}

check! { APART_LATER = a_later_call_of_a_delivery_seals_under_the_key_the_first_wrote, "126 (lakelands#1938): `crm` writes `p1` in the delivery `late`, sealed apart, and a later call `p2` in `late`: both events name one key apart, the key store holding it alone; after a writer opened again a third call writes `p3` under it too, and after a rebuild a fourth `p4`; taking `late` back with `require_shredded` destroys it, and a call after the act writes `p5` in `late` under a new key, the key store holding that one alone, and `p5` reads its name; where the key store loses that key behind the lake's back, a call writes `p6`, `p7` and `p8` in `late` under one new key again, the key store holding that one alone, and `p6` reads its name", reopens }

async fn a_later_call_of_a_delivery_seals_under_the_key_the_first_wrote(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str| source_record("person", k, json!({"id": k, "name": k}));
    let mark = store.head().await.must("reading the head")?;
    apart(&l, "late", vec![p("p1")]).await?;
    apart(&l, "late", vec![p("p2")]).await?;
    let store = again(&reopen, store, with(&keys), "between the calls").await?;
    apart(&Lake::of(store.as_ref()), "late", vec![p("p3")]).await?;
    store.rebuild().await.must("rebuilding")?;
    let l = Lake::of(store.as_ref());
    apart(&l, "late", vec![p("p4")]).await?;
    let sealed = seals(store.as_ref(), mark).await?;
    let apart_: BTreeSet<_> = (sealed.iter()).flat_map(|(_, s)| &s.apart).collect();
    let made = keys.apart(store.lake(), &crm);
    ensure!(
        sealed.len() == 4 && apart_.len() == 1 && made.len() == 1,
        "four calls in `late`, across a reopen and a rebuild, seal under one key apart: \
         {sealed:?}, the key store holding {made:?}"
    );
    let late = Selection::Delivery("late".into());
    store
        .remove_values(&crm, &late, true, None)
        .await
        .must("taking `late` back, shredded")?;
    let after = store.head().await.must("reading the head")?;
    apart(&l, "late", vec![p("p5")]).await?;
    let sealed = seals(store.as_ref(), after).await?;
    let fresh: Vec<_> = (sealed.iter())
        .flat_map(|(_, s)| &s.apart)
        .cloned()
        .collect();
    let made = keys.apart(store.lake(), &crm);
    ensure!(
        fresh.len() == 1 && !apart_.contains(&fresh[0]) && made == fresh,
        "a call after the act takes a new key apart: {sealed:?}, the key store holding {made:?}"
    );
    let r = at(&l, "person", "p5", None).await?;
    ensure!(
        r.as_ref()
            .is_some_and(|r| r.fields.get("name") == Some(&json!("p5"))),
        "`p5` reads its name: {r:?}"
    );
    (keys.destroy_apart(store.lake(), &crm, &fresh[0])).must("losing `p5`'s key")?;
    let lost = store.head().await.must("reading the head")?;
    apart(&l, "late", vec![p("p6"), p("p7"), p("p8")]).await?;
    let sealed = seals(store.as_ref(), lost).await?;
    let again_: BTreeSet<_> = (sealed.iter()).flat_map(|(_, s)| &s.apart).collect();
    let made = keys.apart(store.lake(), &crm);
    ensure!(
        sealed.len() == 3 && again_.len() == 1 && !again_.contains(&fresh[0]) && made.len() == 1,
        "a row whose key is gone takes one new key apart for the call: {sealed:?}, \
         the key store holding {made:?}"
    );
    let r = at(&l, "person", "p6", None).await?;
    ensure!(
        r.as_ref()
            .is_some_and(|r| r.fields.get("name") == Some(&json!("p6"))),
        "`p6` reads its name: {r:?}"
    );
    Ok(())
}

check! { APART_DUPLICATES = a_call_of_duplicates_asks_for_no_key_apart, "126 (lakelands#1938): under a key store that counts its requests, `crm` writes `p1` and `p2` in the delivery `late`, sealed apart, asking for one key; the same records sent again in `late` append nothing and ask the key store for no key, and so after a writer opened again; and where the key store fails to read `late`'s key, a call writing `p3` in `late` fails, appends nothing and asks for no key it could not seal under", reopens }

async fn a_call_of_duplicates_asks_for_no_key_apart(store: Store, reopen: Reopen) -> Held {
    let counted = Arc::new(FailingApart::default());
    let seams = || Seams {
        keys: Some(counted.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams(), "with a counting key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let records = || {
        let p = |k: &str| source_record("person", k, json!({"id": k, "name": k}));
        vec![p("p1"), p("p2")]
    };
    apart(&l, "late", records()).await?;
    let asked = lock(&counted.asked).clone();
    ensure!(asked == [Some(1)], "`late` asks for one key: {asked:?}");
    let dup = async |store: &Store, by: &str| {
        lock(&counted.asked).clear();
        let head = store.head().await.must("reading the head")?;
        apart(&Lake::of(store.as_ref()), "late", records()).await?;
        let asked = lock(&counted.asked).clone();
        let now = store.head().await;
        ensure!(
            asked.is_empty() && now.as_ref().ok() == Some(&head),
            "by {by}, duplicates in `late` append nothing and ask for no key: asked {asked:?}, \
             the head {now:?} after {head:?}"
        );
        Ok::<_, Failure>(())
    };
    dup(&store, "the same handle").await?;
    let store = again(&reopen, store, seams(), "before the duplicates").await?;
    dup(&store, "a writer opened again").await?;
    lock(&counted.asked).clear();
    counted.unread.store(true, Ordering::SeqCst);
    let head = store.head().await.must("reading the head")?;
    let p3 = source_record("person", "p3", json!({"id": "p3", "name": "p3"}));
    let said = apart(&Lake::of(store.as_ref()), "late", vec![p3]).await;
    counted.unread.store(false, Ordering::SeqCst);
    let asked = lock(&counted.asked).clone();
    let now = store.head().await;
    ensure!(
        said.is_err() && asked.is_empty() && now.as_ref().ok() == Some(&head),
        "a key that fails to read fails the call and asks for no other: asked {asked:?}, said {said:?}, \
         the head {now:?} after {head:?}"
    );
    Ok(())
}

check! { APART_UNNAMED = a_key_a_window_made_and_its_append_does_not_name_is_destroyed, "126 (lakelands#1941): one window of `crm`, sealed apart, writes `r1` in `bad-1` and `r2` in `bad-2`, whose city is not text: the window is refused and appends nothing, and the key store holds neither key it made; `p1`, written in `plain` not sealed apart, is sent again there sealed apart: a duplicate with no row, it appends nothing and leaves no key; `p2` in `ok`, sealed apart, leaves the one key its event names, as does a writer opened again", reopens }

async fn a_key_a_window_made_and_its_append_does_not_name_is_destroyed(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm = SourceId::from("crm");
    let p = |k: &str, at: &str, fields: Value| SourceRecord {
        delivery: Some(at.into()),
        ..source_record("person", k, fields)
    };
    let head = store.head().await.must("reading the head")?;
    let bad = vec![
        p("r1", "bad-1", json!({"id": "r1", "name": "r1"})),
        p("r2", "bad-2", json!({"id": "r2", "name": "r2", "city": 5})),
    ];
    let opts = IngestOpts {
        sealed_apart: true,
        ..IngestOpts::default()
    };
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, bad).await;
    let (now, held) = (store.head().await, keys.apart(store.lake(), &crm));
    ensure!(
        said.is_err() && now.as_ref().ok() == Some(&head) && held.is_empty(),
        "a refused window appends nothing and leaves no key apart: said {said:?}, the head {now:?} \
         after {head:?}, the key store holding {held:?}"
    );
    let p1 = || vec![p("p1", "plain", json!({"id": "p1", "name": "p1"}))];
    l.ingest("crm", p1())
        .await
        .must("ingesting `p1` in `plain`")?;
    let head = store.head().await.must("reading the head")?;
    apart(&l, "plain", p1()).await?;
    let (now, held) = (store.head().await, keys.apart(store.lake(), &crm));
    ensure!(
        now.as_ref().ok() == Some(&head) && held.is_empty(),
        "a duplicate with no row appends nothing and leaves no key apart: the head {now:?} \
         after {head:?}, the key store holding {held:?}"
    );
    apart(
        &l,
        "ok",
        vec![p("p2", "ok", json!({"id": "p2", "name": "p2"}))],
    )
    .await?;
    let sealed = seals(store.as_ref(), head).await?;
    let named: Vec<_> = (sealed.iter()).flat_map(|(_, s)| s.apart.clone()).collect();
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        named.len() == 1 && held == named,
        "a written record leaves the one key its event names: {sealed:?}, the key store holding {held:?}"
    );
    let store = again(&reopen, store, with(&keys), "after the calls").await?;
    let r = at(&Lake::of(store.as_ref()), "person", "p2", None).await?;
    ensure!(
        r.as_ref()
            .is_some_and(|r| r.fields.get("name") == Some(&json!("p2"))),
        "a writer opened again reads `p2`'s name: {r:?}"
    );
    Ok(())
}

check! { APART_IN_DOUBT = a_key_an_append_in_doubt_names_is_kept, "126 (lakelands#1941): under an engine whose next append is refused as the lease lost, saying it appended nothing, a window of `crm` sealed apart writing `p0` in `none` is refused, the head unmoved and the key store holding no key apart; opened again, under one whose next append lands and then answers the lease lost with its commit in doubt, `p1` in `doubt` is refused too, but the key it made stands: a writer opened again finds the event that names it, and the key store holds that key alone, and reads `p1`'s name", given }

async fn a_key_an_append_in_doubt_names_is_kept(store: Store, given: Given) -> Held {
    let (keys, store) = reopen_with_keys(&given.reopen, store, "with a key store").await?;
    let fails: super::forgotten::Fails = Arc::default();
    let fault = |store| (given.fault)(store, with(&keys), super::forgotten::failing(&fails));
    let store = fault(store).await.doing("the harness opened no lake")?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm = SourceId::from("crm");
    let opts = |at: &str| IngestOpts {
        delivery: Some(at.into()),
        sealed_apart: true,
        ..IngestOpts::default()
    };
    let p = |k: &str| vec![source_record("person", k, json!({"id": k, "name": k}))];
    let head = store.head().await.must("reading the head")?;
    fails[18].store(1, Ordering::SeqCst);
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts("none"), p("p0"));
    let (now, held) = (store.head().await, keys.apart(store.lake(), &crm));
    ensure!(
        said.await.is_err() && now.as_ref().ok() == Some(&head) && held.is_empty(),
        "an append that says it appended nothing leaves no key apart: the head {now:?} after \
         {head:?}, the key store holding {held:?}"
    );
    let store = fault(store)
        .await
        .doing("the harness opened no lake again")?;
    let l = Lake::of(store.as_ref());
    fails[17].store(1, Ordering::SeqCst);
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts("doubt"), p("p1"));
    ensure!(
        said.await.is_err(),
        "an append answered in doubt is refused"
    );
    let store = again(&given.reopen, store, with(&keys), "after the doubt").await?;
    let sealed = seals(store.as_ref(), head).await?;
    let named: Vec<_> = (sealed.iter()).flat_map(|(_, s)| s.apart.clone()).collect();
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        named.len() == 1 && held == named,
        "an append in doubt keeps the key its event names: {sealed:?}, the key store holding {held:?}"
    );
    let r = at(&Lake::of(store.as_ref()), "person", "p1", None).await?;
    ensure!(
        r.as_ref()
            .is_some_and(|r| r.fields.get("name") == Some(&json!("p1"))),
        "a writer opened again reads `p1`'s name: {r:?}"
    );
    Ok(())
}

check! { APART_RACE = two_calls_of_one_delivery_keep_one_key_apart, "126 (lakelands#1938): two calls of `crm` in the delivery `race`, sealed apart at a `commit_window` of 1, each writing three records, run together: their six events name one key apart, and the key store holds that key alone", reopens }

async fn two_calls_of_one_delivery_keep_one_key_apart(store: Store, reopen: Reopen) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let mark = store.head().await.must("reading the head")?;
    let call = |at: &'static str| -> Caller<'_, Held> {
        let each = |i| {
            let k = format!("{at}{i}");
            source_record("person", &k, json!({"id": k, "name": k}))
        };
        let opts = IngestOpts {
            delivery: Some("race".into()),
            sealed_apart: true,
            commit_window: Some(1),
            ..IngestOpts::default()
        };
        let records = (0..3).map(each).collect();
        let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, records);
        Box::pin(async move {
            said.await.must(&format!("ingesting `{at}` in `race`"))?;
            Ok(())
        })
    };
    join_all(vec![call("a"), call("b")])
        .await
        .into_iter()
        .collect::<Held>()?;
    let sealed = seals(store.as_ref(), mark).await?;
    let apart_: BTreeSet<_> = (sealed.iter()).flat_map(|(_, s)| &s.apart).collect();
    let made = keys.apart(store.lake(), &crm);
    ensure!(
        sealed.len() == 6 && apart_.len() == 1 && made.len() == 1,
        "two calls racing in `race` keep one key apart: {sealed:?}, the key store holding {made:?}"
    );
    Ok(())
}

check! { OUTAGE_APART_KEY = a_dismissal_whose_key_is_not_destroyed_leaves_the_lake_writable, "065 (lakelands#2395): a dismissal of a quarantined record sealed apart whose key store fails to destroy its key answers `ActUnfinished` through the head; the next write lands; repeating the dismissal destroys its key, and the next writer's open of the lake the key of a second one not repeated", reopens }

async fn a_dismissal_whose_key_is_not_destroyed_leaves_the_lake_writable(
    store: Store,
    reopen: Reopen,
) -> Held {
    let failing = Arc::new(FailingApart::default());
    let seams = || Seams {
        keys: Some(failing.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams(), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    l.set(lakelands_api::seam::ERASE_ON_CLOSE_SETTING, json!(true))
        .await?;
    let crm = SourceId::from("crm");
    for (delivery, key) in [("page", "q"), ("more", "s")] {
        let opts = IngestOpts {
            delivery: Some(delivery.into()),
            sealed_apart: true,
            quarantine_refused: true,
            ..IngestOpts::default()
        };
        let row = json!({"id":key,"name":"Quin","zz":1});
        let lines = super::quarantine::lined(vec![source_record("person", key, row)]);
        lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, lines)
            .await
            .must("ingesting a refused record sealed apart")?;
    }
    failing.fails.store(true, Ordering::SeqCst);
    let row = super::quarantine::qid("crm", "page", 0);
    let answer = l.cat.dismiss_quarantined(&l.own, &row).await;
    let head = store.head().await.must("reading the head")?;
    ensure!(
        matches!(&answer, Err(Error::Unavailable { situation })
            if matches!(**situation, Situation::ActUnfinished { at, .. } if at == head)),
        "the dismissal is in the log through {head} and its key is not destroyed: it answered \
         {answer:?}"
    );
    let next = vec![source_record("person", "p", json!({"id":"p","name":"Pat"}))];
    l.ingest("crm", next)
        .await
        .must("writing after the failed destruction")?;
    let kept = l.cat.dismiss_quarantined(&l.own, &row).await;
    ensure!(unfinished(&kept), "a repeat keeps the key: {kept:?}");
    failing.fails.store(false, Ordering::SeqCst);
    let repeated = l.cat.dismiss_quarantined(&l.own, &row).await;
    let held = failing.keys.apart(store.lake(), &crm);
    ensure!(
        repeated.is_ok() && held.len() == 1,
        "the repeat destroys the key: {repeated:?}, {held:?}"
    );
    failing.fails.store(true, Ordering::SeqCst);
    let more = super::quarantine::qid("crm", "more", 0);
    let left = l.cat.dismiss_quarantined(&l.own, &more).await;
    ensure!(unfinished(&left), "its key stays: {left:?}");
    failing.fails.store(false, Ordering::SeqCst);
    let store = again(&reopen, store, seams(), "opened again").await?;
    let l = Lake::of(store.as_ref());
    let next = vec![source_record("person", "r", json!({"id":"r","name":"Ray"}))];
    l.ingest("crm", next).await.must("writing after the open")?;
    let destroyed = super::builds::polled(2_000, || async {
        Ok(failing.keys.apart(store.lake(), &crm).is_empty())
    });
    ensure!(
        destroyed.await?,
        "the next writer's open destroys the key, and it is still held"
    );
    Ok(())
}

check! { OUTAGE_APART_ERASE = an_erase_whose_key_is_not_destroyed_is_finished_by_its_repeat, "065 (lakelands#2395): an erase of a record sealed apart whose key store fails to destroy its key answers `ActUnfinished` through the head; repeating it with its preflight's report id appends nothing, destroys the key and reads the value erased, while a report id made before another write is refused; where the record was written again in between, the next erase is an act of its own, which answers `ActUnfinished` through the new head, and whose repeat finishes both", reopens }

async fn an_erase_whose_key_is_not_destroyed_is_finished_by_its_repeat(
    store: Store,
    reopen: Reopen,
) -> Held {
    let failing = Arc::new(FailingApart::default());
    let seams = Seams {
        keys: Some(failing.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let p = source_record("person", "p", json!({"id":"p","name":"Pat"}));
    apart(&l, "d", vec![p]).await?;
    let selection = rec("p", None);
    let preflight = || store.erase_values(&selection, false, None, true);
    let stale = preflight().await.must("the preflight")?.report_id;
    let q = source_record("person", "q", json!({"id":"q","name":"Quin"}));
    apart(&l, "e", vec![q]).await?;
    let id = preflight().await.must("the preflight")?.report_id;
    failing.fails.store(true, Ordering::SeqCst);
    let erase = |id: String| {
        let (store, selection) = (&store, &selection);
        async move { store.erase_values(selection, false, Some(&id), false).await }
    };
    let answer = erase(id.clone()).await;
    let head = store.head().await.must("reading the head")?;
    ensure!(
        matches!(&answer, Err(Error::Unavailable { situation })
            if matches!(**situation, Situation::ActUnfinished { at, .. } if at == head)),
        "the erase is in the log through {head} and its key is not destroyed: {answer:?}"
    );
    let kept = erase(id.clone()).await;
    ensure!(unfinished(&kept), "a repeat keeps the key: {kept:?}");
    failing.fails.store(false, Ordering::SeqCst);
    let other = erase(stale).await;
    ensure!(
        matches!(&other, Err(e) if matches!(e.case().map(|c| &c.case), Some(Case::EraseReportStale))),
        "a report id from before another write is refused: {other:?}"
    );
    erase(id).await.must("repeating the erase")?;
    let held = failing.keys.apart(store.lake(), &"crm".into());
    ensure!(
        held.len() == 1,
        "the repeat destroys p's key alone: {held:?}"
    );
    let now = store.head().await.must("reading the head")?;
    ensure!(now == head, "a repeat appends nothing: {head} then {now}");
    let r = at(&l, "person", "p", None).await?;
    ensure!(
        r.as_ref().is_some_and(|r| erased(r, "name", "crm")),
        "the value is read erased: {r:?}"
    );
    // Written again after an erase that kept its key, the record has a
    // value that erase did not take.
    let named = |name| vec![source_record("person", "p", json!({"id":"p","name":name}))];
    apart(&l, "f", named("First")).await?;
    failing.fails.store(true, Ordering::SeqCst);
    let first = store.erase_values(&selection, false, None, false).await;
    ensure!(unfinished(&first), "the erase keeps its key: {first:?}");
    apart(&l, "g", named("Second")).await?;
    let before = store.head().await.must("reading the head")?;
    let other = erase("stale".into()).await;
    let second = store.erase_values(&selection, false, None, false).await;
    let head = store.head().await.must("reading the head")?;
    ensure!(
        head > before
            && matches!(&second, Err(e) if e.written() == Written::All
                && matches!(e.situation(), Some(Situation::ActUnfinished { at, .. }) if *at == head))
            && preflight().await.is_ok_and(|r| r.fields.is_empty()),
        "the erase of the second value is its own act, after {before} and through {head}, \
         which leaves nothing to take: {second:?}"
    );
    ensure!(
        matches!(&other, Err(e) if e.written() == Written::Nothing
            && matches!(e.case().map(|c| &c.case), Some(Case::EraseReportStale))),
        "a stale report id is refused before the earlier erase's failure: {other:?}"
    );
    failing.fails.store(false, Ordering::SeqCst);
    (store.erase_values(&selection, false, None, false).await).must("repeating the erase")?;
    let held = failing.keys.apart(store.lake(), &"crm".into());
    let now = store.head().await.must("reading the head")?;
    let r = at(&l, "person", "p", None).await?;
    ensure!(
        held.len() == 1 && now == head && r.as_ref().is_some_and(|r| erased(r, "name", "crm")),
        "the repeat finishes both erases and appends nothing: {held:?}, {head} then {now}, \
         and the record reads {r:?}"
    );
    // The earlier erase can be finished by the time the next one is made.
    apart(&l, "h", named("Third")).await?;
    failing.fails.store(true, Ordering::SeqCst);
    let third = store.erase_values(&selection, false, None, false).await;
    ensure!(unfinished(&third), "the erase keeps its key: {third:?}");
    apart(&l, "i", named("Fourth")).await?;
    failing.fails.store(false, Ordering::SeqCst);
    failing.once.store(true, Ordering::SeqCst);
    (store.erase_values(&selection, false, None, false).await).must("erasing past a failure")?;
    let held = failing.keys.apart(store.lake(), &"crm".into());
    let owed = store.head().await.must("reading the head")?;
    ensure!(held.len() == 1 && owed > now, "both are finished: {held:?}");
    Ok(())
}

check! { OUTAGE_APART_LANDING = a_write_whose_closed_record_keeps_its_key_says_it_is_in_the_log, "065 (lakelands#2395): with `erase_on_close` set, a write that closes a quarantined record sealed apart whose key store fails to destroy its key answers `KeyKept` through the head, `Written::All`, to be sent again under its key alone: an upsert without an idempotency key, one under a key, an ingest and a resubmission; the last three sent again append nothing and leave the key held, and the next writer's open destroys all four keys", reopens }

async fn a_write_whose_closed_record_keeps_its_key_says_it_is_in_the_log(
    store: Store,
    reopen: Reopen,
) -> Held {
    let failing = Arc::new(FailingApart::default());
    let seams = || Seams {
        keys: Some(failing.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams(), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    l.set(lakelands_api::seam::ERASE_ON_CLOSE_SETTING, json!(true))
        .await?;
    let crm = SourceId::from("crm");
    let ways = ["unkeyed", "keyed", "ingest", "resubmission"];
    let ray = |k: &str| source_record("person", k, json!({"id": k, "name": "Ray"}));
    l.ingest("crm", ways.map(ray).to_vec())
        .await
        .must("seeding")?;
    let send = |way: &'static str| {
        let l = &l;
        async move {
            let record = source_record("person", way, json!({"id": way, "name": "Quin"}));
            let sent = match way {
                "ingest" => vec![record],
                "resubmission" => {
                    let id = super::quarantine::qid("crm", way, 0);
                    vec![super::quarantine::resubmitting(&id, record)]
                }
                _ => {
                    let opts = WriteOpts {
                        idempotency_key: (way == "keyed").then(|| "once".into()),
                        ..WriteOpts::default()
                    };
                    let (ty, key) = ("person".into(), way.into());
                    let said =
                        l.cat
                            .upsert(&l.own, &ty, &key, patch(json!({"note": "kept"})), opts);
                    return said.await.map(|said| format!("{said:?}"));
                }
            };
            let said = super::quarantine::fed(l, &l.own, "crm", IngestOpts::default(), sent);
            said.await.map(|said| format!("{said:?}"))
        }
    };
    for (n, way) in ways.into_iter().enumerate() {
        let opts = IngestOpts {
            sealed_apart: true,
            ..super::quarantine::kept(way)
        };
        let row = json!({"id": way, "name": "Quin", "zz": 1});
        let refused = vec![source_record("person", way, row)];
        super::quarantine::fed(&l, &l.own, "crm", opts, refused)
            .await
            .must("ingesting a refused record sealed apart")?;
        failing.fails.store(true, Ordering::SeqCst);
        let answer = send(way).await;
        let head = store.head().await.must("reading the head")?;
        ensure!(
            matches!(&answer, Err(e @ Error::Unavailable { situation })
                if matches!(**situation, Situation::KeyKept { at, .. } if at == head)
                    && e.written() == Written::All
                    && e.send_again() == SendAgain::UnderKey),
            "{way}: the write is in the log through {head} and the key is held: {answer:?}"
        );
        if way != "unkeyed" {
            let repeat = send(way).await;
            let now = store.head().await.must("reading the head")?;
            ensure!(
                now == head,
                "{way}: a repeat appends nothing: {head} then {now}, answering {repeat:?}"
            );
        }
        failing.fails.store(false, Ordering::SeqCst);
        let held = failing.keys.apart(store.lake(), &crm);
        is!(held.len(), n + 1, "{way}: its key is still held");
    }
    let store = again(&reopen, store, seams(), "opened again").await?;
    let l = Lake::of(store.as_ref());
    l.ingest("crm", vec![ray("r")])
        .await
        .must("writing after the open")?;
    let destroyed = super::builds::polled(2_000, || async {
        Ok(failing.keys.apart(store.lake(), &crm).is_empty())
    });
    ensure!(
        destroyed.await?,
        "the next writer's open destroys the keys, and one is still held"
    );
    Ok(())
}

fn unfinished<T>(answer: &Result<T, Error>) -> bool {
    matches!(answer, Err(Error::Unavailable { situation })
        if matches!(**situation, Situation::ActUnfinished { .. }))
}

/// The suite's key store, whose `destroy_apart` and `create_apart_many`
/// fail while `fails` is set, or the next time alone for `once`, and whose
/// `create_apart_many` answers one key short while `short` is. It counts its requests for keys apart in
/// `asked`, the size of each `create_apart_many` and `None` for each
/// `create_apart`, which refuses as unbound once `alone` is spent. Every
/// key apart it made is in `apart`, and `reads` counts the `key` calls
/// that ask for one of them, which fail while `unread` is set.
#[derive(Default)]
struct FailingApart {
    keys: Arc<Keys>,
    fails: AtomicBool,
    once: AtomicBool,
    short: AtomicBool,
    unread: AtomicBool,
    asked: std::sync::Mutex<Vec<Option<usize>>>,
    alone: std::sync::Mutex<Option<usize>>,
    apart: std::sync::Mutex<BTreeSet<KeyId>>,
    reads: AtomicUsize,
}

impl FailingApart {
    fn failed(&self) -> lakelands_api::Result<()> {
        if self.fails.load(Ordering::SeqCst) || self.once.swap(false, Ordering::SeqCst) {
            let lake = "the key store".to_owned();
            return Err(Error::unavailable(Situation::Busy { lake }));
        }
        Ok(())
    }
}

impl KeyStore for FailingApart {
    fn create(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        self.keys.create(lake, source)
    }
    fn key(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<Option<DataKey>> {
        if lock(&self.apart).contains(id) {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.unread.load(Ordering::SeqCst) {
                let lake = "the key store".to_owned();
                return Err(Error::unavailable(Situation::Busy { lake }));
            }
        }
        self.keys.key(lake, source, id)
    }
    fn destroy(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<()> {
        self.keys.destroy(lake, source)
    }
    fn destroy_version(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        self.keys.destroy_version(lake, source, id)
    }
    fn destroys_versions(&self) -> bool {
        true
    }
    fn ids(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<Vec<KeyId>> {
        self.keys.ids(lake, source)
    }
    fn create_apart(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        lock(&self.asked).push(None);
        match lock(&self.alone).as_mut() {
            Some(0) => return Err(Error::unbound(Seam::KeyApart)),
            Some(n) => *n -= 1,
            None => {}
        }
        let id = self.keys.create_apart(lake, source)?;
        lock(&self.apart).insert(id.clone());
        Ok(id)
    }
    fn create_apart_many(
        &self,
        lake: &LakeId,
        sources: &[SourceId],
    ) -> lakelands_api::Result<Vec<(KeyId, DataKey)>> {
        lock(&self.asked).push(Some(sources.len()));
        self.failed()?;
        let mut made = self.keys.create_apart_many(lake, sources)?;
        if self.short.load(Ordering::SeqCst) {
            made.pop();
        }
        lock(&self.apart).extend(made.iter().map(|(id, _)| id.clone()));
        Ok(made)
    }
    fn destroy_apart(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        self.failed()?;
        self.keys.destroy_apart(lake, source, id)
    }
}

/// Ingest `records` from `crm` in the delivery `delivery`, sealed apart.
async fn apart(l: &Lake, delivery: &str, records: Vec<SourceRecord>) -> Held {
    apart_from(l, &SourceId::from("crm"), delivery, records).await
}

/// Ingest `records` from `source` in the delivery `delivery`, sealed apart.
async fn apart_from(
    l: &Lake,
    source: &SourceId,
    delivery: &str,
    records: Vec<SourceRecord>,
) -> Held {
    let opts = IngestOpts {
        delivery: Some(delivery.into()),
        sealed_apart: true,
        ..IngestOpts::default()
    };
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, source, opts, records);
    said.await
        .must(&format!("ingesting the delivery `{delivery}` sealed apart"))?;
    Ok(())
}

/// The `sealed` of each event after `after` of the kind `kind`, with its
/// record or output key.
async fn seals(store: &dyn LakeStore, after: Position) -> Result<Vec<(String, Sealed)>, Failure> {
    let events = events_after(store, after).await?;
    let sealed = |e: Event| {
        // A quarantined record holds its seal in its payload.
        let (what, seal) = match e.body {
            EventBody::RecordIngested { key, .. } => (format!("ingest {key}"), e.sealed),
            EventBody::OutputRecorded { seam, .. } => (format!("output {seam}"), e.sealed),
            EventBody::RecordQuarantined { key, sealed, .. } => {
                (format!("quarantined {key}"), sealed)
            }
            _ => return None,
        };
        // The box aside: what is compared here is the keys a seal names.
        Some((
            what,
            Sealed {
                boxed: None,
                ..seal?
            },
        ))
    };
    Ok(events.into_iter().filter_map(sealed).collect())
}

/// A seal of `crm`'s values under `key` and `apart`.
fn under(key: &KeyId, apart: &[KeyId], source: bool) -> Sealed {
    Sealed {
        key: key.clone(),
        source: source.then(|| "crm".into()),
        fields: if source { vec![] } else { vec!["name".into()] },
        apart: apart.to_vec(),
        boxed: None,
    }
}

async fn a_delivery_sealed_apart_is_shredded_alone(store: Store, reopen: Reopen) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    let mark = store.head().await.must("reading the head")?;
    l.ingest("crm", vec![p("p1", "Ada")])
        .await
        .must("ingesting p1")?;
    let v1 = first(&keys, store.as_ref(), "crm")?;
    apart(&l, "late", vec![p("p2", "Bea"), p("p3", "Cy")]).await?;
    l.upsert("person", "p2", json!({"note": "kept"})).await?;
    let made = keys.apart(store.lake(), &crm);
    let [a] = made.as_slice() else {
        fail!("the delivery makes one key apart; the key store holds {made:?}");
    };
    let sealed = seals(store.as_ref(), mark).await?;
    let want = |k: &str| {
        (
            format!("ingest {k}"),
            under(&v1, std::slice::from_ref(a), false),
        )
    };
    ensure!(
        sealed
            == [
                ("ingest p1".to_owned(), under(&v1, &[], false)),
                want("p2"),
                want("p3")
            ],
        "`p1` is sealed under {v1} alone, and each event of `late` under {v1} and {a}: \
         {sealed:?}"
    );
    let v2 = keys
        .create(store.lake(), &crm)
        .must("making a second version")?;
    let store = again(&reopen, store, with(&keys), "with a second version").await?;
    let l = Lake::of(store.as_ref());
    let mark = store.head().await.must("reading the head")?;
    l.ingest("crm", vec![p("p4", "Dee")])
        .await
        .must("ingesting p4")?;
    let sealed = seals(store.as_ref(), mark).await?;
    ensure!(
        sealed == [("ingest p4".to_owned(), under(&v2, &[], false))],
        "p4 is sealed under {v2} alone: {sealed:?}"
    );
    let head = store.head().await.must("reading the head")?;
    let late = Selection::Delivery("late".into());
    let report = store.remove_values_preflight(&crm, &late).await;
    let report = report.must("the preflight")?;
    let fields: Vec<_> = (report.fields.iter())
        .map(|f| (f.field.as_str(), f.redacted, f.shredded))
        .collect();
    ensure!(
        report.keys.is_empty()
            && report.apart == [a.clone()]
            && fields == [("name", 2, 2)]
            && report.unshredded == 0,
        "the preflight destroys {a} and no version, and counts `name` 2 redacted, 2 shredded: \
         {report:?}"
    );
    store
        .remove_values(&crm, &late, true, None)
        .await
        .must("taking `late` back, shredded")?;
    let named: Vec<_> = (acts(store.as_ref(), head).await?.into_iter())
        .filter_map(|e| match e.body {
            EventBody::ValuesRemoved { keys, apart, .. } => Some((keys, apart)),
            _ => None,
        })
        .collect();
    let (ids, left) = (
        keys.ids(store.lake(), &crm)
            .must("listing crm's versions")?,
        keys.apart(store.lake(), &crm),
    );
    ensure!(
        named == [(vec![], vec![a.clone()])] && ids == [v1.clone(), v2.clone()] && left.is_empty(),
        "`values_removed` names {a} and no version, and the key store holds {v1} and {v2} and \
         no key apart: {named:?}, {ids:?}, {left:?}"
    );
    let read = async |l: &Lake, by: &str| {
        for when in [None, Some(head)] {
            let p2 = at(l, "person", "p2", when).await?;
            ensure!(
                p2.as_ref()
                    .is_some_and(|r| erased(r, "name", "crm")
                        && r.fields.get("note") == Some(&json!("kept"))),
                "{by}, as of {when:?}, `p2` reads its name erased and keeps its note: {p2:?}"
            );
        }
        let p3 = (
            at(l, "person", "p3", None).await?,
            at(l, "person", "p3", Some(head)).await?,
        );
        ensure!(
            p3.0.is_none() && p3.1.as_ref().is_some_and(|r| erased(r, "name", "crm")),
            "{by}, `p3` is retired, and reads its name erased before the act: {p3:?}"
        );
        for (k, name) in [("p1", "Ada"), ("p4", "Dee")] {
            let r = at(l, "person", k, None).await?;
            ensure!(
                r.as_ref()
                    .is_some_and(|r| r.fields.get("name") == Some(&json!(name))),
                "{by}, `{k}` reads {name}: {r:?}"
            );
        }
        Ok::<_, Failure>(())
    };
    read(&l, "after the act").await?;
    let store = again(&reopen, store, with(&keys), "after the act").await?;
    read(&Lake::of(store.as_ref()), "a writer opened again").await?;
    store.rebuild().await.must("rebuilding")?;
    read(&Lake::of(store.as_ref()), "after a rebuild").await?;
    // Forgetting the source destroys its keys apart with its versions.
    let l = Lake::of(store.as_ref());
    apart(&l, "later", vec![p("p5", "Eve")]).await?;
    let made = keys.apart(store.lake(), &crm);
    let report = store.forget_preflight(&crm).await.must("the preflight")?;
    store
        .forget_source(&crm, Some(&report.report_id))
        .await
        .must("forgetting crm")?;
    let left = keys.apart(store.lake(), &crm);
    ensure!(
        made.len() == 1 && left.is_empty(),
        "forgetting crm destroys its key apart {made:?}: {left:?}"
    );
    Ok(())
}

async fn an_output_over_an_apart_value_dies_with_either_key(store: Store, reopen: Reopen) -> Held {
    use crate::fixture::computed_by;
    use lakelands_api::ontology::{FieldDecl, StorageKind};
    const TOKEN: &str = "apart_output";
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let text = json!({"kind": "text"});
    l.declare_json(
        json!({"declare": "function", "name": "pair", "backing": backing::KIND,
        "inputs": [{"name": "name", "type": text}, {"name": "nick", "type": text}],
        "config": {"token": TOKEN, "echo": "nick"}}),
    )
    .await?;
    let mut t = person();
    t.fields.push(FieldDecl {
        erasable: true,
        ..crate::fixture::sourced("nick", StorageKind::Text)
    });
    t.fields.push(computed_by(
        "both",
        StorageKind::Text,
        "pair",
        &["name", "nick"],
    ));
    l.declare(t).await?;
    let crm: SourceId = "crm".into();
    let named = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    let nick = |k: &str, nick: &str| source_record("person", k, json!({"id": k, "nick": nick}));
    l.ingest("crm", vec![named("c1", "Ada")])
        .await
        .must("ingesting c1")?;
    let v1 = first(&keys, store.as_ref(), "crm")?;
    let v2 = keys
        .create(store.lake(), &crm)
        .must("making a second version")?;
    let store = again(&reopen, store, with(&keys), "with a second version").await?;
    let l = Lake::of(store.as_ref());
    std::thread::sleep(std::time::Duration::from_millis(3));
    let mark = store.head().await.must("reading the head")?;
    apart(&l, "nicks", vec![nick("c1", "Countess")]).await?;
    let a1 = keys.apart(store.lake(), &crm);
    let cut = (events_from(store.as_ref(), mark.next()).await?.first())
        .ok_or_else(|| Failure::new("`nicks` was logged"))?
        .known_at;
    l.ingest("crm", vec![named("c2", "Bea")])
        .await
        .must("ingesting c2")?;
    let mid = store.head().await.must("reading the head")?;
    apart(&l, "nicks2", vec![nick("c2", "Bee")]).await?;
    for k in ["c1", "c2"] {
        l.upsert("person", k, json!({"note": "kept"})).await?;
    }
    let all = keys.apart(store.lake(), &crm);
    let (a1, a2) = match (a1.as_slice(), all.as_slice()) {
        ([a1], [b1, a2]) if a1 == b1 => (a1.clone(), a2.clone()),
        _ => {
            fail!("each delivery makes one key: {all:?}");
        }
    };
    let outputs = |sealed: Vec<(String, Sealed)>| -> Vec<Sealed> {
        let output = |(w, s): (String, Sealed)| w.ends_with(":pair").then_some(s);
        sealed.into_iter().filter_map(output).collect()
    };
    let (one, two) = (
        outputs(seals(store.as_ref(), mark).await?),
        outputs(seals(store.as_ref(), mid).await?),
    );
    ensure!(
        one == [
            under(&v1, std::slice::from_ref(&a1), true),
            under(&v2, &[], true),
            under(&v2, std::slice::from_ref(&a2), true)
        ] && two == one[2..],
        "`c1`'s output is sealed under {v1} and {a1}, `c2`'s under {v2} alone before `nicks2` \
         and under {v2} and {a2} after it: {one:?}"
    );
    let both = |r: Option<lakelands_api::Record>| r.and_then(|r| r.fields.get("both").cloned());
    let filled = (
        both(at(&l, "person", "c1", None).await?),
        both(at(&l, "person", "c2", None).await?),
    );
    ensure!(
        filled == (Some(json!("Countess")), Some(json!("Bee"))),
        "before either act, `both` reads each nick: {filled:?}"
    );
    let calls = backing::made(TOKEN);
    let done = store
        .remove_values(&crm, &Selection::Delivery("nicks2".into()), true, None)
        .await
        .must("taking `nicks2` back")?;
    ensure!(
        done.keys.is_empty() && done.apart == [a2.clone()] && backing::made(TOKEN) == calls,
        "taking `nicks2` back destroys {a2} alone, and makes no call: {done:?}"
    );
    let done = store
        .remove_values(&crm, &Selection::WrittenBefore(cut), false, None)
        .await
        .must("taking back what crm wrote before `nicks`")?;
    ensure!(
        done.keys == [v1.clone()] && done.apart.is_empty() && backing::made(TOKEN) == calls,
        "taking back what crm wrote before `nicks` destroys {v1} alone, and makes no call: \
         {done:?}"
    );
    let held = (
        keys.key(store.lake(), &crm, &v1).must("asking for v1")?,
        keys.key(store.lake(), &crm, &a1).must("asking for a1")?,
        keys.key(store.lake(), &crm, &v2).must("asking for v2")?,
        keys.key(store.lake(), &crm, &a2).must("asking for a2")?,
    );
    ensure!(
        held.0.is_none() && held.1.is_some() && held.2.is_some() && held.3.is_none(),
        "the key store holds {a1} and {v2}, and neither {v1} nor {a2}"
    );
    let gone = async |store: &Store, by: &str| {
        let l = Lake::of(store.as_ref());
        let (c1, c2) = (
            at(&l, "person", "c1", None).await?,
            at(&l, "person", "c2", None).await?,
        );
        let field = |r: &Option<lakelands_api::Record>, f: &str| {
            r.as_ref().and_then(|r| r.fields.get(f).cloned())
        };
        ensure!(
            field(&c1, "both").is_none()
                && field(&c1, "nick") == Some(json!("Countess"))
                && field(&c2, "both").is_none()
                && field(&c2, "name") == Some(json!("Bea"))
                && backing::made(TOKEN) == calls,
            "{by}, neither holds `both`, `c1` reads its nick and `c2` its name, and no call is \
             made again: {c1:?}, {c2:?}, {} calls after {calls}",
            backing::made(TOKEN)
        );
        Ok::<_, Failure>(())
    };
    gone(&store, "after the acts").await?;
    let store = again(&reopen, store, with(&keys), "after the acts").await?;
    gone(&store, "after a reopen").await?;
    store.rebuild().await.must("rebuilding")?;
    gone(&store, "after a rebuild").await?;
    Ok(())
}

async fn an_output_reads_the_keys_apart_of_the_events_that_wrote_its_values(
    store: Store,
    reopen: Reopen,
) -> Held {
    use crate::fixture::{computed_by, sourced};
    use lakelands_api::ontology::{FieldDecl, StorageKind};
    const TOKEN: &str = "apart_read";
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    let text = json!({"kind": "text"});
    l.declare_json(
        json!({"declare": "function", "name": "pair", "backing": backing::KIND,
        "inputs": [{"name": "nick", "type": text}, {"name": "city", "type": text}],
        "config": {"token": TOKEN, "echo": "nick"}}),
    )
    .await?;
    let mut t = person();
    t.fields.push(FieldDecl {
        erasable: true,
        ..sourced("nick", StorageKind::Text)
    });
    t.fields.push(computed_by(
        "both",
        StorageKind::Text,
        "pair",
        &["nick", "city"],
    ));
    l.declare(t).await?;
    let crm: SourceId = "crm".into();
    let c1 = |fields: Value| source_record("person", "c1", fields);
    let mark = store.head().await.must("reading the head")?;
    let c2 = source_record(
        "person",
        "c2",
        json!({"id": "c2", "nick": "Countess", "city": "Rome"}),
    );
    let set = crate::fixture::object_set_on("countess", "person", "both = 'Countess'");
    l.declare_as(set, "declaring the set `countess`").await?;
    l.ingest("crm", vec![c2]).await.must("ingesting c2")?;
    let before = store.head().await.must("reading the head")?;
    let nicks = vec![
        c1(json!({"id": "c1", "nick": "Countess"})),
        c1(json!({"id": "c1", "city": "Rome"})),
    ];
    apart(&l, "nicks", nicks).await?;
    // The plan of the city's ingest reads the nick under the key the event
    // before it names: it does not take the output recorded for `c2`'s
    // equal inputs, so `c1` joins only once its own is.
    let (mut output, mut joined) = (None, None);
    for e in events_after(store.as_ref(), before).await? {
        match &e.body {
            EventBody::OutputRecorded { seam, .. } if seam.ends_with(":pair") => {
                output = output.or(Some(e.position));
            }
            EventBody::ObjectSetChanged {
                set,
                key,
                joined: true,
                ..
            } if set == "countess" && key == "c1" => {
                joined = joined.or(Some(e.position));
            }
            _ => {}
        }
    }
    ensure!(
        output.is_some() && joined > output,
        "`c1` joins `countess` after its own output is recorded; the output is at {output:?}, \
         the join at {joined:?}"
    );
    l.ingest("crm", vec![c1(json!({"id": "c1", "city": "Oslo"}))])
        .await
        .must("ingesting c1's city")?;
    let v1 = first(&keys, store.as_ref(), "crm")?;
    let made = keys.apart(store.lake(), &crm);
    let [a] = made.as_slice() else {
        fail!("the delivery makes one key apart; the key store holds {made:?}");
    };
    let sealed = seals(store.as_ref(), mark).await?;
    let nick = |apart: &[KeyId]| Sealed {
        fields: vec!["nick".into()],
        ..under(&v1, apart, false)
    };
    let ingests: Vec<_> = (sealed.iter())
        .filter(|(w, _)| w.starts_with("ingest"))
        .collect();
    let want = under(&v1, std::slice::from_ref(a), true);
    let over = (sealed.iter()).filter(|(w, s)| w.ends_with(":pair") && *s == want);
    ensure!(
        ingests
            == [
                &("ingest c2".into(), nick(&[])),
                &("ingest c1".into(), nick(std::slice::from_ref(a)))
            ]
            && over.count() == 2,
        "the nicks' ingests alone are sealed, and the outputs over Rome and over Oslo are \
         each sealed under {v1} and {a}: {sealed:?}"
    );
    let calls = backing::made(TOKEN);
    let read = async |store: &Store, by: &str, nick: Option<Value>| {
        let c1 = at(&Lake::of(store.as_ref()), "person", "c1", None).await?;
        let field = |f: &str| c1.as_ref().and_then(|r| r.fields.get(f).cloned());
        ensure!(
            (field("both"), field("nick")) == (nick.clone(), nick.clone())
                && field("city") == Some(json!("Oslo"))
                && backing::made(TOKEN) == calls,
            "{by}, `c1` reads `both` and its nick as {nick:?} and its city Oslo, and no call is \
             made again: {c1:?}, {} calls after {calls}",
            backing::made(TOKEN)
        );
        Ok::<_, Failure>(())
    };
    let countess = Some(json!("Countess"));
    read(&store, "before the act", countess.clone()).await?;
    let store = again(&reopen, store, with(&keys), "before the act").await?;
    read(&store, "after a reopen", countess.clone()).await?;
    store.rebuild().await.must("rebuilding")?;
    read(&store, "after a rebuild", countess).await?;
    let done = store
        .remove_values(&crm, &Selection::Delivery("nicks".into()), true, None)
        .await
        .must("taking `nicks` back")?;
    ensure!(
        done.keys.is_empty() && done.apart == [a.clone()],
        "taking `nicks` back destroys {a} alone: {done:?}"
    );
    read(&store, "after the act", None).await?;
    let store = again(&reopen, store, with(&keys), "after the act").await?;
    read(&store, "after the act and a reopen", None).await?;
    store.rebuild().await.must("rebuilding")?;
    read(&store, "after the act and a rebuild", None).await
}

async fn a_cut_by_time_takes_a_delivery_sealed_apart_with_its_version(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    l.ingest("crm", vec![p("p1", "Ada")])
        .await
        .must("ingesting p1")?;
    let v1 = first(&keys, store.as_ref(), "crm")?;
    apart(&l, "late", vec![p("p2", "Bea")]).await?;
    for k in ["p1", "p2"] {
        l.upsert("person", k, json!({"note": "kept"})).await?;
    }
    let made = keys.apart(store.lake(), &crm);
    let [a] = made.as_slice() else {
        fail!("the delivery makes one key apart; the key store holds {made:?}");
    };
    let v2 = keys
        .create(store.lake(), &crm)
        .must("making a second version")?;
    let store = again(&reopen, store, with(&keys), "with a second version").await?;
    let l = Lake::of(store.as_ref());
    std::thread::sleep(std::time::Duration::from_millis(3));
    let mark = store.head().await.must("reading the head")?;
    l.ingest("crm", vec![p("p3", "Cy")])
        .await
        .must("ingesting p3")?;
    let cut = (events_from(store.as_ref(), mark.next()).await?.first())
        .ok_or_else(|| Failure::new("`p3` was logged"))?
        .known_at;
    let head = store.head().await.must("reading the head")?;
    let before = Selection::WrittenBefore(cut);
    let report = store.remove_values_preflight(&crm, &before).await;
    let report = report.must("the preflight")?;
    let fields: Vec<_> = (report.fields.iter())
        .map(|f| (f.field.as_str(), f.redacted, f.shredded))
        .collect();
    ensure!(
        report.keys == [v1.clone()]
            && report.apart == [a.clone()]
            && fields == [("name", 2, 2)]
            && report.unshredded == 0,
        "the preflight destroys {v1} and {a}, and counts `name` 2 redacted, 2 shredded: \
         {report:?}"
    );
    store
        .remove_values(&crm, &before, true, None)
        .await
        .must("taking back what crm wrote before `p3`, shredded")?;
    let named: Vec<_> = (acts(store.as_ref(), head).await?.into_iter())
        .filter_map(|e| match e.body {
            EventBody::ValuesRemoved { keys, apart, .. } => Some((keys, apart)),
            _ => None,
        })
        .collect();
    let (ids, left) = (
        keys.ids(store.lake(), &crm)
            .must("listing crm's versions")?,
        keys.apart(store.lake(), &crm),
    );
    ensure!(
        named == [(vec![v1.clone()], vec![a.clone()])] && ids == [v2.clone()] && left.is_empty(),
        "`values_removed` names {v1} and {a}, and the key store holds {v2} alone and no key \
         apart: {named:?}, {ids:?}, {left:?}"
    );
    let read = async |l: &Lake, by: &str| {
        for k in ["p1", "p2"] {
            for when in [None, Some(head)] {
                let r = at(l, "person", k, when).await?;
                ensure!(
                    r.as_ref().is_some_and(|r| erased(r, "name", "crm")
                        && r.fields.get("note") == Some(&json!("kept"))),
                    "{by}, as of {when:?}, `{k}` reads its name erased and keeps its note: {r:?}"
                );
            }
        }
        let p3 = at(l, "person", "p3", None).await?;
        ensure!(
            p3.as_ref()
                .is_some_and(|r| r.fields.get("name") == Some(&json!("Cy"))),
            "{by}, `p3` reads Cy: {p3:?}"
        );
        Ok::<_, Failure>(())
    };
    read(&l, "after the act").await?;
    let store = again(&reopen, store, with(&keys), "after the act").await?;
    read(&Lake::of(store.as_ref()), "a writer opened again").await?;
    store.rebuild().await.must("rebuilding")?;
    read(&Lake::of(store.as_ref()), "after a rebuild").await?;
    Ok(())
}

async fn a_set_forgotten_destroys_the_keys_apart_of_each_source(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let (crm, erp): (SourceId, SourceId) = ("crm".into(), "erp".into());
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    l.ingest("crm", vec![p("p1", "Ada")])
        .await
        .must("ingesting p1")?;
    apart(&l, "late", vec![p("p2", "Bea")]).await?;
    l.ingest("erp", vec![p("e1", "Eve")])
        .await
        .must("ingesting e1")?;
    for k in ["p1", "p2", "e1"] {
        l.upsert("person", k, json!({"note": "kept"})).await?;
    }
    let made = keys.apart(store.lake(), &crm);
    ensure!(
        made.len() == 1,
        "the delivery makes one key apart; the key store holds {made:?}"
    );
    let head = store.head().await.must("reading the head")?;
    let set = [crm.clone(), erp.clone()];
    let pre = (store.forget_sources_preflight(&set).await).must("the preflight of the set")?;
    store
        .forget_sources(&set, Some(&pre.report_id))
        .await
        .must("forgetting crm and erp")?;
    let forgotten: Vec<_> = (events_after(store.as_ref(), head).await?.into_iter())
        .filter_map(|e| match e.body {
            EventBody::SourceForgotten { source, .. } => Some(source),
            _ => None,
        })
        .collect();
    let live = |s: &SourceId| {
        let held = keys.ids(store.lake(), s).unwrap_or_default();
        let held = held
            .iter()
            .filter(|k| keys.key(store.lake(), s, k).ok().flatten().is_some());
        held.count()
    };
    let left = keys.apart(store.lake(), &crm);
    ensure!(
        forgotten == set && left.is_empty() && live(&crm) == 0 && live(&erp) == 0,
        "the act appends a `source_forgotten` for crm and erp and destroys {made:?} with \
         their versions: {forgotten:?}, {left:?}"
    );
    let read = async |l: &Lake, by: &str| {
        for (k, source) in [("p1", "crm"), ("p2", "crm"), ("e1", "erp")] {
            for when in [None, Some(head)] {
                let r = at(l, "person", k, when).await?;
                ensure!(
                    r.as_ref().is_some_and(|r| erased(r, "name", source)
                        && r.fields.get("note") == Some(&json!("kept"))),
                    "{by}, as of {when:?}, `{k}` reads its name erased under {source} and \
                     keeps its note: {r:?}"
                );
            }
        }
        Ok::<_, Failure>(())
    };
    read(&l, "after the act").await?;
    let store = again(&reopen, store, with(&keys), "after the act").await?;
    read(&Lake::of(store.as_ref()), "a writer opened again").await?;
    store.rebuild().await.must("rebuilding")?;
    read(&Lake::of(store.as_ref()), "after a rebuild").await?;
    Ok(())
}

/// Records in hand: `first` at once, then `rest` once `released` is set
/// and the waker it holds is woken.
struct Gated {
    first: std::vec::IntoIter<SourceRecord>,
    rest: std::vec::IntoIter<SourceRecord>,
    released: bool,
    waker: Option<std::task::Waker>,
}

/// A source stream over [`Gated`].
struct Gate(Arc<std::sync::Mutex<Gated>>);

impl futures_core::Stream for Gate {
    type Item = lakelands_api::Result<SourceRecord>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let held = &mut *lock(&self.0);
        if let Some(r) = held.first.next() {
            return std::task::Poll::Ready(Some(Ok(r)));
        }
        if !held.released {
            held.waker = Some(cx.waker().clone());
            return std::task::Poll::Pending;
        }
        std::task::Poll::Ready(held.rest.next().map(Ok))
    }
}

async fn a_set_of_deliveries_shreds_what_it_takes_whole(store: Store, reopen: Reopen) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    for (id, record) in [("mon", p("p1", "Ada")), ("tue", p("p2", "Bea"))] {
        let opts = IngestOpts {
            delivery: Some(id.into()),
            sealed_apart: false,
            ..IngestOpts::default()
        };
        let said = lakelands_api::ingest_all_with(&*l.cat, &l.own, &crm, opts, vec![record]);
        said.await.must("ingesting a delivery")?;
    }
    let v1 = first(&keys, store.as_ref(), "crm")?;
    apart(&l, "late", vec![p("p3", "Cy")]).await?;
    let a = keys.apart(store.lake(), &crm);
    let mon = Selection::Delivery("mon".into());
    let alone = store.remove_values_preflight(&crm, &mon).await;
    let alone = alone.must("the preflight of `mon`")?;
    let set = Selection::Deliveries(["mon", "tue", "late"].map(Into::into).to_vec());
    let report = store.remove_values_preflight(&crm, &set).await;
    let report = report.must("the preflight of the set")?;
    let fields: Vec<_> = (report.fields.iter())
        .map(|f| (f.field.as_str(), f.redacted, f.shredded))
        .collect();
    ensure!(
        alone.keys.is_empty()
            && alone.unshredded == 1
            && report.keys == [v1.clone()]
            && report.apart == a
            && a.len() == 1
            && fields == [("name", 3, 3)]
            && report.unshredded == 0,
        "`mon` alone destroys no version and leaves its name redacted only: {alone:?}; the set \
         destroys {v1} and the key apart {a:?}, counting `name` 3 redacted, 3 shredded: {report:?}"
    );
    store
        .remove_values(&crm, &set, true, None)
        .await
        .must("taking the set back, shredded")?;
    let ids = keys
        .ids(store.lake(), &crm)
        .must("listing crm's versions")?;
    let left = keys.apart(store.lake(), &crm);
    ensure!(
        ids.is_empty() && left.is_empty(),
        "the act destroys {v1} and {a:?}: the key store holds {ids:?} and {left:?}"
    );
    Ok(())
}

async fn a_call_writing_past_an_act_takes_a_new_key_apart(store: Store, reopen: Reopen) -> Held {
    let keys = Arc::new(Keys::default());
    let failing = Arc::new(FailingApart {
        keys: keys.clone(),
        ..FailingApart::default()
    });
    let seams = || Seams {
        keys: Some(failing.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams(), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    l.ingest("crm", vec![p("p1", "Ada")])
        .await
        .must("ingesting p1")?;
    let v1 = first(&keys, store.as_ref(), "crm")?;
    let gate = Arc::new(std::sync::Mutex::new(Gated {
        first: vec![p("p2", "Bea")].into_iter(),
        rest: vec![p("p3", "Cy")].into_iter(),
        released: false,
        waker: None,
    }));
    let opts = IngestOpts {
        delivery: Some("late".into()),
        sealed_apart: true,
        ..IngestOpts::default()
    };
    let gated = Box::pin(Gate(gate.clone()));
    let mut commits = match l.cat.ingest_with(&l.own, &crm, opts, gated).await {
        Ok(c) => c,
        Err(e) => fail!("ingesting `late` sealed apart: {e}"),
    };
    let window = std::future::poll_fn(|cx| commits.as_mut().poll_next(cx)).await;
    window
        .ok_or_else(|| Failure::new("`late`'s first window answers"))?
        .must("`late`'s first window")?;
    l.upsert("person", "p2", json!({"note": "kept"})).await?;
    let made = keys.apart(store.lake(), &crm);
    let [a] = made.as_slice() else {
        fail!("the first window makes one key apart; the key store holds {made:?}");
    };
    let before = store.head().await.must("reading the head")?;
    let late = Selection::Delivery("late".into());
    failing.fails.store(true, Ordering::SeqCst);
    let stopped = store.remove_values(&crm, &late, false, None).await;
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        stopped.is_err() && held == made,
        "the act whose destroy fails answers {stopped:?}, and the key stays: {held:?}"
    );
    let mark = store.head().await.must("reading the head")?;
    {
        let held = &mut *lock(&gate);
        held.released = true;
        if let Some(w) = held.waker.take() {
            w.wake();
        }
    }
    while let Some(window) = std::future::poll_fn(|cx| commits.as_mut().poll_next(cx)).await {
        window.must("`late`'s window after the act")?;
    }
    failing.fails.store(false, Ordering::SeqCst);
    let sealed = seals(store.as_ref(), mark).await?;
    let p3 = sealed
        .iter()
        .find(|(w, _)| w == "ingest p3")
        .map(|(_, s)| s);
    let fresh = p3.and_then(|s| s.apart.first()).cloned();
    ensure!(
        fresh
            .as_ref()
            .is_some_and(|b| b != a && p3 == Some(&under(&v1, std::slice::from_ref(b), false))),
        "`p3`, written after the act, is sealed under {v1} and a new key apart, not {a}: \
         {sealed:?}"
    );
    let store = again(&reopen, store, seams(), "after the stopped act").await?;
    let read = async |l: &Lake, by: &str| {
        for when in [Some(before), None] {
            let p2 = at(l, "person", "p2", when).await?;
            ensure!(
                p2.as_ref().is_some_and(|r| erased(r, "name", "crm")),
                "{by}, as of {when:?}, `p2` reads its name erased: {p2:?}"
            );
        }
        let p3 = at(l, "person", "p3", None).await?;
        ensure!(
            p3.as_ref()
                .is_some_and(|r| r.fields.get("name") == Some(&json!("Cy"))),
            "{by}, `p3` reads Cy: {p3:?}"
        );
        Ok::<_, Failure>(())
    };
    // The open leaves the act to the road beside it: poll, bounded, for
    // the settle that destroys `a` and restates the record, before any
    // verb is called. The restate, not the destroy alone, is what makes
    // a read answer.
    let want = fresh.iter().cloned().collect::<Vec<_>>();
    settles(6_000, Duration::from_millis(10), || async {
        read(
            &Lake::of(store.as_ref()),
            "the road beside the writer's next open",
        )
        .await?;
        let left = keys.apart(store.lake(), &crm);
        ensure!(
            left == want,
            "the road beside the writer's next open destroys {a} alone: {left:?}"
        );
        Ok(())
    })
    .await?;
    read(&Lake::of(store.as_ref()), "after the writer's next open").await?;
    let store = again(&reopen, store, seams(), "after the finish").await?;
    read(&Lake::of(store.as_ref()), "a writer opened again").await?;
    store.rebuild().await.must("rebuilding")?;
    read(&Lake::of(store.as_ref()), "after a rebuild").await?;
    Ok(())
}

async fn an_ingest_not_sealed_apart_seals_as_before(store: Store, reopen: Reopen) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let mark = store.head().await.must("reading the head")?;
    let ada = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    l.ingest("crm", vec![ada]).await.must("ingesting p1")?;
    let v1 = first(&keys, store.as_ref(), "crm")?;
    let city = source_record("person", "p2", json!({"id": "p2", "city": "Rome"}));
    apart(&l, "cities", vec![city]).await?;
    let sealed = seals(store.as_ref(), mark).await?;
    ensure!(
        sealed == [("ingest p1".to_owned(), under(&v1, &[], false))]
            && keys.apart(store.lake(), &crm).is_empty(),
        "`p1` is sealed under {v1} alone, `p2` is sealed not at all, and no key apart is made: \
         {sealed:?}"
    );
    let whole = || Seams {
        keys: Some(Arc::new(Whole(keys.clone()))),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(
        &reopen,
        store,
        whole(),
        "with a key store that makes no key apart",
    )
    .await?;
    let l = Lake::of(store.as_ref());
    let head = store.head().await.must("reading the head")?;
    let bea = || source_record("person", "p3", json!({"id": "p3", "name": "Bea"}));
    let opts = IngestOpts {
        sealed_apart: true,
        ..IngestOpts::default()
    };
    let said = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, vec![bea()]);
    let refused = said.await.map_err(|e| e.unwrapped().clone());
    let unmoved = store.head().await.must("reading the head")?;
    ensure!(
        matches!(&refused, Err(Error::Unbound { seam }) if **seam == Seam::KeyApart)
            && unmoved == head,
        "asking `sealed_apart` of a key store that makes no key apart is refused as unbound, \
         appending nothing: {refused:?}, the head at {unmoved} after {head}"
    );
    l.ingest("crm", vec![bea()])
        .await
        .must("ingesting p3 not sealed apart")?;
    let r = at(&l, "person", "p3", None).await?;
    ensure!(
        r.as_ref()
            .is_some_and(|r| r.fields.get("name") == Some(&json!("Bea"))),
        "`p3` reads Bea: {r:?}"
    );
    Ok(())
}

async fn a_delivery_sealed_apart_is_shredded_after_a_crash_and_an_import(
    store: Store,
    given: Given,
) -> Held {
    let keys = Arc::new(Keys::default());
    let failing = Arc::new(FailingApart {
        keys: keys.clone(),
        ..FailingApart::default()
    });
    let seams = || Seams {
        keys: Some(failing.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&given.reopen, store, seams(), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    l.ingest("crm", vec![p("p1", "Ada")])
        .await
        .must("ingesting p1")?;
    apart(&l, "late", vec![p("p2", "Bea")]).await?;
    l.upsert("person", "p2", json!({"note": "kept"})).await?;
    let made = keys.apart(store.lake(), &crm);
    let backup = Arc::new(keys.backup());
    let before = store.head().await.must("reading the head")?;
    let late = Selection::Delivery("late".into());
    failing.fails.store(true, Ordering::SeqCst);
    let stopped = store.remove_values(&crm, &late, false, None).await;
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        stopped.is_err() && made.len() == 1 && held == made,
        "the act whose destroy fails answers {stopped:?}, and the key stays: {made:?}, {held:?}"
    );
    failing.fails.store(false, Ordering::SeqCst);
    let store = again(&given.reopen, store, seams(), "after the stopped act").await?;
    let l = Lake::of(store.as_ref());
    let read = async |l: &Lake, by: &str| {
        let p2 = (
            at(l, "person", "p2", Some(before)).await?,
            at(l, "person", "p2", None).await?,
        );
        let p1 = at(l, "person", "p1", None).await?;
        ensure!(
            [&p2.0, &p2.1]
                .iter()
                .all(|r| r.as_ref().is_some_and(|r| erased(r, "name", "crm")))
                && p1
                    .as_ref()
                    .is_some_and(|r| r.fields.get("name") == Some(&json!("Ada"))),
            "{by}, `p2` reads its name erased before the act and at the head, and `p1` reads \
             Ada: {p2:?}, {p1:?}"
        );
        Ok::<_, Failure>(())
    };
    // The open leaves the act to the road beside it: poll, bounded, for
    // the settle that destroys the key and restates `p2`, before any verb.
    settles(6_000, Duration::from_millis(10), || {
        read(&l, "the road beside the writer's next open")
    })
    .await?;
    read(&l, "after the writer's next open").await?;
    let left = keys.apart(store.lake(), &crm);
    let head = store.head().await.must("reading the head")?;
    store
        .remove_values(&crm, &late, false, None)
        .await
        .must("repeating the act")?;
    let n = acts(store.as_ref(), before).await?.len();
    let unmoved = store.head().await.must("reading the head")?;
    ensure!(
        left.is_empty() && n == 1 && unmoved == head,
        "the open destroys the key, and a repeat appends nothing: {left:?}, {n} acts, the head \
         at {unmoved} after {head}"
    );
    let base = given.scratch.clone();
    let _ = std::fs::remove_dir_all(&base);
    lakelands_core::export::write(store.as_ref(), &base)
        .await
        .must("exporting")?;
    let lake = store.lake().clone();
    let import = |seams| (given.import)(base.clone(), lake.clone(), None, seams);
    let opened = async |seams: Seams, what: &str| {
        let imported = import(seams.clone()).await;
        let imported = imported.doing(format!("importing {what}"))?;
        let open = (imported.writer)(imported.store, seams).await;
        open.doing(format!("opening the import {what}"))
    };
    let now = opened(with(&keys), "with the key store").await?;
    read(&Lake::of(now.as_ref()), "imported with the key store").await?;
    let whole = Seams {
        keys: Some(Arc::new(Whole(keys.clone()))),
        backings: backing::backings(),
        ..Seams::default()
    };
    let beside = opened(whole, "beside a key store that makes no key apart").await?;
    read(&Lake::of(beside.as_ref()), "imported beside it").await?;
    let restored = opened(with(&backup), "with a backup").await?;
    read(&Lake::of(restored.as_ref()), "imported with a backup").await?;
    let kept = backup.apart(store.lake(), &crm);
    ensure!(
        kept.is_empty(),
        "the import's finish destroys the backup's key apart: {kept:?}"
    );
    let keyless = import(Seams::default()).await.map(drop);
    ensure!(
        matches!(&keyless, Err(Error::Unbound { seam }) if **seam == Seam::KeyStore),
        "imported with no key store, `p1`'s version is still needed: {keyless:?}"
    );
    Ok(())
}

check! { APART_NEXT = an_act_and_an_erase_each_make_the_next_call_take_a_new_key, "126 (lakelands#1935): `p1` is written in `first` and `p2` in `second` by `crm`, sealed apart; an act takes `first` back and an erase takes the record `p2`: each destroys its delivery's key, and the next call in `first` and in `second` seals under a new key, its value read plain", reopens }

async fn an_act_and_an_erase_each_make_the_next_call_take_a_new_key(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm = SourceId::from("crm");
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    let mark = store.head().await.must("reading the head")?;
    apart(&l, "first", vec![p("p1", "Ada")]).await?;
    apart(&l, "second", vec![p("p2", "Bea")]).await?;
    let first = keys.apart(store.lake(), &crm);
    ensure!(
        first.len() == 2,
        "two deliveries make two keys apart: {first:?}"
    );
    let first_d = Selection::Delivery("first".into());
    store
        .remove_values(&crm, &first_d, false, None)
        .await
        .must("taking `first` back")?;
    let erased_p2 = store
        .erase_values(&rec("p2", None), true, None, false)
        .await;
    let erased_p2 = erased_p2.must("erasing `p2`, its values shredded")?;
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        held.is_empty() && erased_p2.apart.len() == 1,
        "the act and the erase each destroy their delivery's key: the key store holds {held:?}, \
         the erase names {:?}",
        erased_p2.apart
    );
    let after = store.head().await.must("reading the head")?;
    apart(&l, "first", vec![p("p3", "Cy")]).await?;
    apart(&l, "second", vec![p("p4", "Di")]).await?;
    let sealed = seals(store.as_ref(), after).await?;
    let named: Vec<_> = (sealed.iter()).flat_map(|(_, s)| s.apart.clone()).collect();
    let held = keys.apart(store.lake(), &crm);
    let old: Vec<_> = (seals(store.as_ref(), mark).await?.into_iter())
        .flat_map(|(_, s)| s.apart)
        .filter(|k| first.contains(k))
        .collect();
    ensure!(
        named.len() == 2
            && held.len() == 2
            && named.iter().all(|k| held.contains(k) && !old.contains(k)),
        "the next call in each delivery seals under a new key: {sealed:?}, the key store \
         holding {held:?}, the keys taken {first:?}"
    );
    for (k, name) in [("p3", "Cy"), ("p4", "Di")] {
        let r = at(&l, "person", k, None).await?;
        ensure!(
            r.as_ref()
                .is_some_and(|r| r.fields.get("name") == Some(&json!(name))),
            "`{k}`, written after, reads {name}: {r:?}"
        );
    }
    Ok(())
}

check! { APART_ERASED = an_erase_destroys_the_keys_whose_values_it_all_takes, "126 (lakelands#1935): `p1` in `own`, sealed apart, alone: its erase names and destroys `own`'s key and passes `require_shredded`; `p2` and `p3` together in `both`: `p2`'s erase destroys no key, names none, redacts `p2`'s name and leaves `p3`'s, and is refused under `require_shredded`; `q1` of `pair` in `box`, its two erasable members in one box: the erase of `a` leaves the key and `b` read plain, the later erase of `b` destroys it", reopens }

async fn an_erase_destroys_the_keys_whose_values_it_all_takes(
    store: Store,
    reopen: Reopen,
) -> Held {
    let (keys, store) = reopen_with_keys(&reopen, store, "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let erasable = |n: &str| FieldDecl {
        erasable: true,
        ..sourced(n, StorageKind::Text)
    };
    let pair = lakelands_api::ontology::TypeDecl {
        key: vec!["id".into()],
        ..type_decl(
            "pair",
            vec![
                sourced("id", StorageKind::Text),
                erasable("a"),
                erasable("b"),
            ],
        )
    };
    l.declare(pair).await?;
    let crm = SourceId::from("crm");
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    apart(&l, "own", vec![p("p1", "Ada")]).await?;
    let own = keys.apart(store.lake(), &crm);
    let report = store
        .erase_values(&rec("p1", None), true, None, false)
        .await;
    let report = report.must("erasing `p1`, its values shredded")?;
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        report.apart == own && held.is_empty() && report.unshredded == 0,
        "a record alone under its delivery's key is shredded: the erase answered {report:?}, \
         the key store holding {held:?} after {own:?}"
    );
    apart(&l, "both", vec![p("p2", "Bea"), p("p3", "Cy")]).await?;
    let both = keys.apart(store.lake(), &crm);
    let refused = store
        .erase_values(&rec("p2", None), true, None, false)
        .await;
    ensure!(
        refused.as_ref().is_err_and(|e| e
            .case()
            .is_some_and(|s| matches!(s.case, Case::EraseNotShredded { count: 1 }))),
        "`p2`'s value under a key `p3` shares is not shredded: {refused:?}"
    );
    let report = store
        .erase_values(&rec("p2", None), false, None, false)
        .await;
    let report = report.must("erasing `p2`")?;
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        report.apart.is_empty() && held == both && report.unshredded == 1,
        "values written together destroy no key: the erase answered {report:?}, the key store \
         holding {held:?} after {both:?}"
    );
    let (p2, p3) = (
        at(&l, "person", "p2", None).await?,
        at(&l, "person", "p3", None).await?,
    );
    ensure!(
        p2.as_ref().is_some_and(|r| erased(r, "name", "crm"))
            && p3
                .as_ref()
                .is_some_and(|r| r.fields.get("name") == Some(&json!("Cy"))),
        "`p2` reads its name erased and `p3` reads Cy: {p2:?}, {p3:?}"
    );
    let q = SourceRecord {
        delivery: Some("box".into()),
        ..source_record("pair", "q1", json!({"id": "q1", "a": "x", "b": "y"}))
    };
    apart(&l, "box", vec![q]).await?;
    let boxed: Vec<_> = (keys.apart(store.lake(), &crm).into_iter())
        .filter(|k| !both.contains(k))
        .collect();
    let field = |f: &str| Selection::Record {
        ty: "pair".into(),
        key: "q1".into(),
        field: Some(f.into()),
    };
    let report = store.erase_values(&field("a"), false, None, false).await;
    let report = report.must("erasing `q1`'s `a`")?;
    let held = keys.apart(store.lake(), &crm);
    let q1 = at(&l, "pair", "q1", None).await?;
    ensure!(
        report.apart.is_empty()
            && boxed.iter().all(|k| held.contains(k))
            && q1
                .as_ref()
                .is_some_and(|r| erased(r, "a", "crm") && r.fields.get("b") == Some(&json!("y"))),
        "a box holding a member the erase leaves keeps its key: the erase answered {report:?}, \
         the key store holding {held:?}, `q1` reading {q1:?}"
    );
    let report = store.erase_values(&field("b"), true, None, false).await;
    let report = report.must("erasing `q1`'s `b`, its values shredded")?;
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        boxed.len() == 1 && report.apart == boxed && held == both,
        "the erase that takes the box's last member destroys its key: the erase answered \
         {report:?}, the key store holding {held:?}"
    );
    let store = again(&reopen, store, with(&keys), "after the erases").await?;
    let q1 = at(&Lake::of(store.as_ref()), "pair", "q1", None).await?;
    ensure!(
        q1.as_ref()
            .is_some_and(|r| erased(r, "a", "crm") && erased(r, "b", "crm")),
        "a writer opened again reads `q1`'s members erased: {q1:?}"
    );
    Ok(())
}

check! { APART_ERASE_OWED = an_owed_erase_does_not_lend_its_key_to_the_next_call, "126 (lakelands#1935): `p1` is written in `d` by `crm`, sealed apart; its erase appends with the key store failing to destroy `d`'s key, the act owed; a writer opened again writes `p2` in `d`, under a new key; once the owed finish runs, `p2` reads its name and `p1` reads its name erased, and the key store holds the new key alone", reopens }

async fn an_owed_erase_does_not_lend_its_key_to_the_next_call(
    store: Store,
    reopen: Reopen,
) -> Held {
    let keys = Arc::new(Keys::default());
    let failing = Arc::new(FailingApart {
        keys: keys.clone(),
        ..FailingApart::default()
    });
    let seams = || Seams {
        keys: Some(failing.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams(), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let crm: SourceId = "crm".into();
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    apart(&l, "d", vec![p("p1", "Ada")]).await?;
    let made = keys.apart(store.lake(), &crm);
    let [a] = made.as_slice() else {
        fail!("`d` makes one key apart; the key store holds {made:?}");
    };
    failing.fails.store(true, Ordering::SeqCst);
    let stopped = store
        .erase_values(&rec("p1", None), false, None, false)
        .await;
    failing.fails.store(false, Ordering::SeqCst);
    let held = keys.apart(store.lake(), &crm);
    ensure!(
        stopped.is_err() && held == made,
        "the erase whose destroy fails answers {stopped:?}, and the key stays: {held:?}"
    );
    let store = again(&reopen, store, seams(), "after the stopped erase").await?;
    let l = Lake::of(store.as_ref());
    let mark = store.head().await.must("reading the head")?;
    apart(&l, "d", vec![p("p2", "Bea")]).await?;
    let sealed = seals(store.as_ref(), mark).await?;
    let fresh: Vec<_> = (sealed.iter()).flat_map(|(_, s)| s.apart.clone()).collect();
    ensure!(
        fresh.len() == 1 && !fresh.contains(a),
        "`p2`, written in `d` past the owed erase, is sealed under a new key, not {a}: {sealed:?}"
    );
    let read = async |l: &Lake, by: &str| {
        let p1 = at(l, "person", "p1", None).await?;
        let p2 = at(l, "person", "p2", None).await?;
        ensure!(
            p1.as_ref().is_some_and(|r| erased(r, "name", "crm"))
                && p2
                    .as_ref()
                    .is_some_and(|r| r.fields.get("name") == Some(&json!("Bea"))),
            "{by}, `p1` reads its name erased and `p2` reads Bea: {p1:?}, {p2:?}"
        );
        Ok::<_, Failure>(())
    };
    settles(6_000, Duration::from_millis(10), || async {
        let left = keys.apart(store.lake(), &crm);
        ensure!(
            left == fresh,
            "the owed finish destroys {a} alone: {left:?}"
        );
        read(&Lake::of(store.as_ref()), "after the owed finish").await
    })
    .await?;
    let store = again(&reopen, store, seams(), "after the finish").await?;
    read(&Lake::of(store.as_ref()), "a writer opened again").await?;
    store.rebuild().await.must("rebuilding")?;
    read(&Lake::of(store.as_ref()), "after a rebuild").await?;
    Ok(())
}

check! { APART_SHARED_ID = an_erase_destroys_no_key_of_another_source_with_its_id, "126 (lakelands#1935): under a key store that numbers each source's keys apart from `s1`, `crm` writes `p1` in `d` and `erp` writes `p1` and `p2` in `e`, both sealed apart, each under its key `s1`; the erase of `p1` names `s1` and destroys `crm`'s key alone: `erp`'s `s1`, which still seals `p2`, is held, and `p2` reads `Cy`, after the erase, after a writer opened again and the act's finish ran, and after a rebuild", reopens }

async fn an_erase_destroys_no_key_of_another_source_with_its_id(
    store: Store,
    reopen: Reopen,
) -> Held {
    let keys = Arc::new(Keys::default());
    let numbered = Arc::new(PerSource {
        keys: keys.clone(),
        ids: Mutex::default(),
    });
    let seams = || Seams {
        keys: Some(numbered.clone()),
        backings: backing::backings(),
        ..Seams::default()
    };
    let store = again(&reopen, store, seams(), "with a key store").await?;
    let l = Lake::of(store.as_ref());
    l.declare(person()).await?;
    let (crm, erp) = (SourceId::from("crm"), SourceId::from("erp"));
    let p = |k: &str, name: &str| source_record("person", k, json!({"id": k, "name": name}));
    apart(&l, "d", vec![p("p1", "Ada")]).await?;
    apart_from(&l, &erp, "e", vec![p("p1", "Bob"), p("p2", "Cy")]).await?;
    let report = (store
        .erase_values(&rec("p1", None), false, None, false)
        .await)
        .must("erasing `p1`")?;
    let named = report.apart.clone();
    let read = async |store: &Store, by: &str| {
        let (left, kept) = (
            keys.apart(store.lake(), &crm),
            keys.apart(store.lake(), &erp),
        );
        let p2 = at(&Lake::of(store.as_ref()), "person", "p2", None).await?;
        let name = p2.as_ref().and_then(|r| r.fields.get("name"));
        ensure!(
            named == [KeyId::from("s1")]
                && left.is_empty()
                && kept.len() == 1
                && name == Some(&json!("Cy")),
            "{by}, the erase of `p1` names {named:?} and destroys `crm`'s key alone: `crm` holds {left:?}, `erp` holds {kept:?}, and `p2` reads {name:?}"
        );
        Ok::<_, Failure>(())
    };
    read(&store, "after the erase").await?;
    let store = again(&reopen, store, seams(), "after the erase").await?;
    settles(6_000, Duration::from_millis(10), || async {
        read(&store, "after the act's finish").await
    })
    .await?;
    store.rebuild().await.must("rebuilding")?;
    read(&store, "after a rebuild").await
}

/// A host's key store that numbers each source's keys apart from `s1`,
/// so two sources hold a key of one id, over the suite's `keys`.
struct PerSource {
    keys: Arc<Keys>,
    ids: Mutex<BTreeMap<(SourceId, KeyId), KeyId>>,
}

impl PerSource {
    /// The suite's id of `source`'s key `id`.
    fn inner(&self, source: &SourceId, id: &KeyId) -> KeyId {
        let ids = lock(&self.ids);
        (ids.get(&(source.clone(), id.clone()))).map_or_else(|| id.clone(), Clone::clone)
    }
}

impl KeyStore for PerSource {
    fn create(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        self.keys.create(lake, source)
    }
    fn key(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<Option<DataKey>> {
        self.keys.key(lake, source, &self.inner(source, id))
    }
    fn destroy(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<()> {
        self.keys.destroy(lake, source)
    }
    fn destroy_version(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        self.keys.destroy_version(lake, source, id)
    }
    fn destroys_versions(&self) -> bool {
        true
    }
    fn ids(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<Vec<KeyId>> {
        self.keys.ids(lake, source)
    }
    fn create_apart(&self, lake: &LakeId, source: &SourceId) -> lakelands_api::Result<KeyId> {
        let inner = self.keys.create_apart(lake, source)?;
        let mut ids = lock(&self.ids);
        let n = ids.keys().filter(|(s, _)| s == source).count() + 1;
        let id = KeyId::from(format!("s{n}"));
        ids.insert((source.clone(), id.clone()), inner);
        Ok(id)
    }
    fn destroy_apart(
        &self,
        lake: &LakeId,
        source: &SourceId,
        id: &KeyId,
    ) -> lakelands_api::Result<()> {
        self.keys
            .destroy_apart(lake, source, &self.inner(source, id))
    }
}

/// The record selection of the person `key`, or of its `field`.
fn rec(key: &str, field: Option<&str>) -> Selection {
    Selection::Record {
        ty: "person".into(),
        key: key.into(),
        field: field.map(Into::into),
    }
}
