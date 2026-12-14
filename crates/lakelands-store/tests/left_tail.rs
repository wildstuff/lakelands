//! What an open's fold reads of the log after a host's keys-left-behind
//! act (lakelands#2108,
//! `docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`).
//!
//! The act clears the projection, so the next writer's open folds the
//! log again and meets every value the left version sealed before the
//! act that says so. The first such value looks ahead in the log for an
//! act that erased the version and then for the act that left it, and the
//! version is then known left: every later value under it is answered by
//! what the fold knows. If the fold forgot what it learnt, each value
//! would look ahead again, and the events the open reads would grow with
//! the values times the log.
//!
//! The act retires a build ahead with the projection, and is refused
//! while a builder holds one (lakelands#2121): the last test.
//!
//! The guard counts, never times: N values of `crm` under one version,
//! then a tail of `web`'s, the version lost and left behind, and the
//! events the next open reads from the engine, against the log's length.
//!
//! Measured on mem (events read by the open, over the log's length):
//!
//! | build                          | N = 40, tail 400 | N = 160, tail 400 |
//! |--------------------------------|------------------|-------------------|
//! | what the fold learnt is kept   |             2.0  |              2.0  |
//! | each value looks ahead again   |           114.4  |            409.5  |
//! | three look aheads (before)     |             4.0  |              4.0  |
//!
//! The open reads the log twice: the fold's own pass and one look ahead,
//! which finds the removals, the forgetting and the acts that left
//! versions behind in the same pass.

mod probed;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lakelands_api::engine::OpenMode;
use lakelands_api::id::KeyId;
use lakelands_api::ontology::{FieldDecl, StorageKind::Text, TypeDecl};
use lakelands_api::seam::{DataKey, KeyStore, Seams};
use lakelands_api::write::{Declaration, IngestOpts};
use lakelands_api::{LakeId, Location, Result, SourceId};
use lakelands_conformance::fixture::{Lake, owner_of, source_record, sourced, type_decl};
use lakelands_engine_mem::MemoryOpener;
use probed::{Probe, ProbedOpener};
use serde_json::json;

/// One version a source, `<source>-1`, whose `crm` version is given
/// until `lost` is set.
#[derive(Default)]
struct Keys {
    lost: AtomicBool,
    made: Mutex<BTreeMap<SourceId, KeyId>>,
}

impl KeyStore for Keys {
    fn create(&self, _: &LakeId, source: &SourceId) -> Result<KeyId> {
        let id = KeyId::from(format!("{source}-1"));
        self.made.lock().unwrap().insert(source.clone(), id.clone());
        Ok(id)
    }
    fn key(&self, _: &LakeId, source: &SourceId, id: &KeyId) -> Result<Option<DataKey>> {
        let lost = source.as_str() == "crm" && self.lost.load(Ordering::SeqCst);
        let byte = id.as_str().bytes().fold(7u8, |a, b| a.wrapping_mul(31) ^ b);
        Ok((!lost).then_some(DataKey([byte; 32])))
    }
    fn destroy(&self, _: &LakeId, _: &SourceId) -> Result<()> {
        unreachable!("the guard destroys no source")
    }
    fn ids(&self, _: &LakeId, source: &SourceId) -> Result<Vec<KeyId>> {
        Ok(self
            .made
            .lock()
            .unwrap()
            .get(source)
            .cloned()
            .into_iter()
            .collect())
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

/// The events the writer's open after the act read, and the log's
/// length: `n` values of `crm`, then `tail` of `web`'s.
async fn read_after_the_act(n: usize, tail: usize) -> (usize, usize) {
    let (keys, probe) = (Arc::new(Keys::default()), Arc::new(Probe::default()));
    let opener = Arc::new(ProbedOpener(MemoryOpener::new(), probe.clone()));
    let seams = || Seams {
        engines: vec![opener.clone()],
        keys: Some(keys.clone()),
        ..Seams::default()
    };
    let name = format!("left-{n}-{tail}");
    let location = Location::memory(name.as_str());
    let store = lakelands_store::open(location.clone(), seams(), OpenMode::Create);
    let store = store.await.expect("a fresh memory lake");
    let l = Lake::of(store.as_ref());
    let declared = l.cat.declare(&l.own, Declaration::Type(person())).await;
    declared.expect("`person` is declared");
    for (source, count) in [("crm", n), ("web", tail)] {
        let records = (0..count).map(|i| {
            let key = format!("{source}{i}");
            source_record("person", &key, json!({"id": key, "name": "Ada"}))
        });
        let source = SourceId::from(source);
        let fed = lakelands_api::ingest_all_with(
            l.cat.as_ref(),
            &l.own,
            &source,
            IngestOpts::default(),
            records.collect(),
        );
        fed.await.expect("the values are ingested");
    }
    drop(l);
    store.close().await.expect("the lake closes");
    keys.lost.store(true, Ordering::SeqCst);
    let crm = Some(SourceId::from("crm"));
    let left =
        lakelands_store::keys_left_behind(location.clone(), seams(), crm, owner_of(name), false);
    assert_eq!(left.await.expect("the act lists `crm`'s version").len(), 1);
    probe.events_read.store(0, Ordering::SeqCst);
    let store = lakelands_store::open(location, seams(), OpenMode::Write).await;
    let store = store.expect("the lake opens after the act");
    let read = probe.events_read.load(Ordering::SeqCst);
    let head = lakelands_api::catalog::head_hash(store.as_ref()).await;
    let length = usize::try_from(head.expect("the log's head").0.0).unwrap();
    (read, length)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_after_the_act_reads_the_log_a_bounded_number_of_times() {
    for n in [40, 160] {
        let (read, length) = read_after_the_act(n, 400).await;
        println!("n = {n}: {read} events read, a log of {length}");
        assert!(
            read <= 2 * length,
            "the open after the act read {read} events of a log of about {length}, \
             {n} values under the left version: each value looked ahead again"
        );
    }
}

/// A builder holding the build ahead while the act is made (lakelands#2121):
/// the act is refused as rebuilding and appends nothing, so the act made
/// once the builder let it go lists `crm`'s version still.
#[tokio::test(flavor = "multi_thread")]
async fn the_act_is_refused_while_a_builder_holds_the_build_ahead() {
    use lakelands_api::engine::EngineOpener;
    use lakelands_api::error::Situation;
    let keys = Arc::new(Keys::default());
    let opener = Arc::new(lakelands_engine_sqlite::SqliteOpener);
    let seams = || Seams {
        engines: vec![opener.clone()],
        keys: Some(keys.clone()),
        ..Seams::default()
    };
    let name = format!("left-held-{}", std::process::id());
    let dir = std::env::temp_dir().join(&name);
    let location = Location::sqlite(name.as_str(), dir.clone());
    let store = lakelands_store::open(location.clone(), seams(), OpenMode::Create).await;
    let store = store.expect("a fresh sqlite lake");
    let l = Lake::of(store.as_ref());
    let declared = l.cat.declare(&l.own, Declaration::Type(person())).await;
    declared.expect("`person` is declared");
    let r = source_record("person", "p1", json!({"id": "p1", "name": "Ada"}));
    let crm = SourceId::from("crm");
    let opts = IngestOpts::default();
    let fed = lakelands_api::ingest_all_with(l.cat.as_ref(), &l.own, &crm, opts, vec![r]);
    fed.await.expect("the value is ingested");
    drop(l);
    store.close().await.expect("the lake closes");
    keys.lost.store(true, Ordering::SeqCst);
    let act = || {
        let crm = Some(SourceId::from("crm"));
        let by = owner_of(name.as_str());
        lakelands_store::keys_left_behind(location.clone(), seams(), crm, by, false)
    };
    let held = opener
        .open_scratch(&location)
        .expect("the builder's scratch");
    let refused = act()
        .await
        .expect_err("the act while a builder holds the scratch");
    let rebuilding = matches!(refused.situation(), Some(Situation::Rebuilding { .. }));
    assert!(rebuilding, "refused as rebuilding: {refused:?}");
    drop(held);
    let listed = act().await.expect("the act once the builder let go");
    assert_eq!(listed.len(), 1, "the refused act appended nothing");
    let _ = std::fs::remove_dir_all(dir);
}
