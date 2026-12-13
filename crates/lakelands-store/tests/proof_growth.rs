//! What a version's proof walk costs over values crypto-shredded
//! (lakelands#2098): a value under a key apart the key store no longer
//! gives is skipped, so a writer's open walks the version from its first
//! use to the log's end. The walk opens its events through one restorer,
//! each block inflated once, and asks the key store once a key apart; if
//! it opened each event afresh, every event would inflate its whole block
//! again, if it asked the key store at every value, the asks would grow
//! with the values, and if it held one answer a walk, the second key
//! apart would go unasked.
//!
//! The guard counts, never times: N records in two deliveries sealed
//! apart, each name a kilobyte, are ingested a commit window, one block,
//! a delivery, both deliveries taken back, their two keys apart
//! destroyed, and the lake opened again as a writer, whose open proves
//! the version over every value. At N = 100 and N = 400 it counts the
//! key store's asks of each key apart, which must be one a key, and the
//! bytes the open allocates a value, which must not grow by half. The kilobyte makes the block's inflate
//! the larger part of a value's cost where each event inflates it again.
//!
//! Measured on mem, a debug build (bytes allocated by the open, a value):
//!
//! | build                         | asks of a1, a2   | N = 100 | N = 400 | ratio |
//! |-------------------------------|------------------|---------|---------|-------|
//! | one restorer, asks held a key | 1, 1; 1, 1       |  65.0 K |  57.7 K |  0.89 |
//! | a restorer an event           | 1, 1; 1, 1       | 241.9 K | 470.8 K |  1.95 |
//! | the key store asked a value   | 50, 50; 200, 200 |  65.0 K |  57.7 K |  0.89 |
//! | one answer held a walk        | 1, 0; 1, 0       |  65.0 K |  57.7 K |  0.89 |

use std::alloc::System;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use lakelands_api::engine::OpenMode;
use lakelands_api::id::KeyId;
use lakelands_api::ontology::{FieldDecl, StorageKind::Text, TypeDecl};
use lakelands_api::seam::{DataKey, KeyStore, Seams};
use lakelands_api::write::Declaration;
use lakelands_api::write::{IngestOpts, Selection};
use lakelands_api::{LakeId, Location, Result, SourceId};
use lakelands_core::conformance::fixture::{Lake, source_record, sourced, type_decl};
use lakelands_engine_mem::MemoryOpener;
use serde_json::json;
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};

/// The system's allocator, counting every byte allocated.
#[global_allocator]
static HEAP: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

/// One version `k1` a source, never destroyed, and keys apart `a<n>`, each
/// its own bytes, destroyed one by one; it counts the asks of each key.
#[derive(Default)]
struct Keys {
    made: AtomicUsize,
    destroyed: Mutex<Vec<KeyId>>,
    asked: Mutex<BTreeMap<KeyId, usize>>,
}

impl KeyStore for Keys {
    fn create(&self, _: &LakeId, _: &SourceId) -> Result<KeyId> {
        Ok(KeyId::from("k1"))
    }
    fn key(&self, _: &LakeId, _: &SourceId, id: &KeyId) -> Result<Option<DataKey>> {
        *self.asked.lock().unwrap().entry(id.clone()).or_default() += 1;
        let gone = self.destroyed.lock().unwrap().contains(id);
        let byte = id.as_str().bytes().fold(7u8, |a, b| a.wrapping_mul(31) ^ b);
        Ok((!gone).then_some(DataKey([byte; 32])))
    }
    fn destroy(&self, _: &LakeId, _: &SourceId) -> Result<()> {
        unreachable!("the guard destroys no source")
    }
    fn ids(&self, _: &LakeId, _: &SourceId) -> Result<Vec<KeyId>> {
        Ok(vec![KeyId::from("k1")])
    }
    fn create_apart(&self, _: &LakeId, _: &SourceId) -> Result<KeyId> {
        let n = self.made.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(KeyId::from(format!("a{n}")))
    }
    fn destroy_apart(&self, _: &LakeId, _: &SourceId, id: &KeyId) -> Result<()> {
        self.destroyed.lock().unwrap().push(id.clone());
        Ok(())
    }
}

/// `person`, its `name` erasable.
fn person() -> TypeDecl {
    let id = FieldDecl {
        required: true,
        ..sourced("id", Text)
    };
    let name = FieldDecl {
        erasable: true,
        ..sourced("name", Text)
    };
    TypeDecl {
        key: vec!["id".into()],
        ..type_decl("person", vec![id, name])
    }
}

/// The asks of the keys apart `a1` and `a2` and the bytes allocated by a
/// writer's open of a lake whose `n` values of `crm`, a block for each of
/// two deliveries sealed apart, are shredded.
async fn walked(n: usize) -> ([usize; 2], usize) {
    let keys = Arc::new(Keys::default());
    let opener = Arc::new(MemoryOpener::new());
    let seams = || Seams {
        engines: vec![opener.clone()],
        keys: Some(keys.clone()),
        ..Seams::default()
    };
    let location = Location::memory(format!("proof-{n}").as_str());
    let store = lakelands_store::open(location.clone(), seams(), OpenMode::Create);
    let store = store.await.expect("a fresh memory lake");
    let l = Lake::of(store.as_ref());
    let declared = l.cat.declare(&l.own, Declaration::Type(person())).await;
    declared.expect("`person` is declared");
    let crm = SourceId::from("crm");
    let deliveries = ["late", "later"];
    for (d, delivery) in deliveries.iter().enumerate() {
        let records = (d * n / 2..(d + 1) * n / 2).map(|i| {
            let key = format!("p{i}");
            source_record(
                "person",
                &key,
                json!({"id": key, "name": format!("{i:'>1000}")}),
            )
        });
        let opts = IngestOpts {
            delivery: Some((*delivery).into()),
            sealed_apart: true,
            commit_window: Some(u32::try_from(n / 2).unwrap()),
            ..IngestOpts::default()
        };
        let fed =
            lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, records.collect());
        let windows = fed.await.expect("the delivery is ingested").len();
        assert_eq!(windows, 1, "one window a delivery");
    }
    let apart = [KeyId::from("a1"), KeyId::from("a2")];
    for (delivery, key) in deliveries.iter().zip(&apart) {
        let taken = Selection::Delivery((*delivery).into());
        let done = store.remove_values(&crm, &taken, true, None).await;
        let done = done.expect("the delivery is taken back").apart;
        assert_eq!(done, vec![key.clone()]);
    }
    drop((l, store));
    keys.asked.lock().unwrap().clear();
    let region = Region::new(HEAP);
    let opened = lakelands_store::open(location, seams(), OpenMode::Write).await;
    let bytes = region.change().bytes_allocated;
    drop(opened.expect("a writer's open over the shredded values"));
    let asked = keys.asked.lock().unwrap();
    let asked = apart.map(|k| asked.get(&k).copied().unwrap_or(0));
    (asked, bytes)
}

#[tokio::test(flavor = "current_thread")]
async fn a_walk_over_shredded_values_asks_once_a_key_apart_and_grows_with_them() {
    let (asked, small) = walked(100).await;
    let (asked_large, large) = walked(400).await;
    let (per_small, per_large) = (small / 100, large / 400);
    eprintln!(
        "100: {asked:?} asks, {per_small} B a value; 400: {asked_large:?} asks, {per_large} B a value"
    );
    assert!(
        asked == [1, 1] && asked_large == [1, 1],
        "the key store was asked for the destroyed keys apart a1, a2 {asked:?} times over \
         100 values and {asked_large:?} over 400, not once a key"
    );
    assert!(
        2 * per_large < 3 * per_small,
        "the open allocated {per_large} B a value over 400 shredded values, \
         {per_small} B over 100: the cost of a value grows with their number"
    );
}
