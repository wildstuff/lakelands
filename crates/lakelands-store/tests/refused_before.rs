//! A log whose quarantined records keep their refusal whole, as an older
//! build wrote them, opens, verifies and answers as before
//! (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`,
//! extended). This build writes no such refusal, so the test writes the
//! older log through the engine seam, from one of its own.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use lakelands_api::engine::{CanonicalEvent, EngineOpener, OpenMode};
use lakelands_api::event::{Digest, EventId};
use lakelands_api::id::KeyId;
use lakelands_api::quarantine::{QuarantineFilter, QuarantineId, Quarantined};
use lakelands_api::seam::{DataKey, KeyStore, Seams};
use lakelands_api::write::{Committed, IngestOpts};
use lakelands_api::{
    Catalog, Error, LakeId, LakeStore, Location, Position, Result, SourceId, WriteContext,
};
use lakelands_conformance::fixture::{owner_of, source_record};
use lakelands_core::{canonical, engines, log};
use lakelands_engine_mem::MemoryOpener;
use serde_json::{Value, json};

const LAKE: &str = "refused-before";
const VALUES: [&str; 2] = ["first of May", "second of May"];

/// Keys kept in memory, one version a source.
#[derive(Default)]
struct Keys(Mutex<BTreeMap<String, [u8; 32]>>);

impl KeyStore for Keys {
    fn create(&self, _: &LakeId, source: &SourceId) -> Result<KeyId> {
        self.0.lock().unwrap().insert(source.to_string(), [7; 32]);
        Ok(KeyId::from("k1".to_owned()))
    }
    fn key(&self, _: &LakeId, source: &SourceId, _: &KeyId) -> Result<Option<DataKey>> {
        let keys = self.0.lock().unwrap();
        Ok(keys.get(source.as_str()).copied().map(DataKey))
    }
    fn destroy(&self, _: &LakeId, source: &SourceId) -> Result<()> {
        self.0.lock().unwrap().remove(source.as_str());
        Ok(())
    }
    fn ids(&self, _: &LakeId, source: &SourceId) -> Result<Vec<KeyId>> {
        let held = self.0.lock().unwrap().contains_key(source.as_str());
        let id = KeyId::from("k1".to_owned());
        Ok(held.then_some(id).into_iter().collect())
    }
}

async fn opened(at: &MemoryOpener, keys: &Arc<Keys>, mode: OpenMode) -> Arc<dyn LakeStore> {
    let seams = Seams {
        engines: vec![Arc::new(at.clone())],
        keys: Some(keys.clone()),
        ..Seams::default()
    };
    let store = lakelands_store::open(Location::memory(LAKE), seams, mode).await;
    store.expect("the lake opens")
}

/// Send the two members, each with a date that is none.
async fn sent(cat: &dyn Catalog) -> Vec<Committed> {
    let member = |(i, born): (usize, &str)| {
        let key = format!("m{i}");
        let mut r = source_record("member", &key, json!({"id": key, "born": born}));
        r.line = Some(i as u64);
        r
    };
    let opts = IngestOpts {
        delivery: Some("mon".into()),
        quarantine_refused: true,
        ..IngestOpts::default()
    };
    let members = VALUES.into_iter().enumerate().map(member).collect();
    let owner = owner_of(LAKE);
    let sent = lakelands_api::ingest_all_with(cat, &owner, &"crm".into(), opts, members).await;
    sent.expect("the members are quarantined")
}

async fn listed(cat: &dyn Catalog) -> Vec<Quarantined> {
    let owner = owner_of(LAKE);
    let rows = cat.quarantined(&owner, QuarantineFilter::default());
    rows.await.expect("the rows are listed").data
}

/// `stored` with each quarantined member's refusal whole, its id, `prev`
/// and hash made again as the log format defines them.
fn whole(stored: &[CanonicalEvent]) -> Vec<CanonicalEvent> {
    let (mut prev, mut out) = (None, Vec::new());
    for e in stored {
        let (mut event, _) = log::restore(e).expect("an event restores");
        if event["body"]["kind"] == "record_quarantined" {
            let index = event["body"]["id"]["index"].as_u64().expect("an index");
            let value = VALUES[index as usize].to_owned();
            let case = lakelands_api::error::Case::NotDate { value };
            let refusal = Error::refused(
                Some("born".into()),
                lakelands_api::Refusal::Constraint(Box::new(case.into())),
            );
            event["body"]["refusal"] = serde_json::to_value(refusal).expect("a refusal");
            let id = log::derived_id(&event).expect("a version's id");
            event["id"] = json!(id.0);
        }
        if let Some(prev) = prev {
            event["prev"] = json!(prev);
        }
        let hash = engines::hash_of(event.clone());
        event["hash"] = json!(hash);
        let text = |name: &str| event[name].as_str().unwrap_or_default().to_owned();
        out.push(CanonicalEvent {
            position: e.position,
            id: EventId(text("id")),
            prev: Digest(text("prev")),
            hash: Digest(hash.clone()),
            fence: e.fence,
            bytes: canonical::to_vec(&event),
            frame: None,
        });
        prev = Some(hash);
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_an_older_log_keeps_whole_is_read_as_before() {
    let (now, before) = (MemoryOpener::new(), MemoryOpener::new());
    let keys = Arc::new(Keys::default());
    let owner = owner_of(LAKE);
    {
        let store = opened(&now, &keys, OpenMode::Create).await;
        let cat = store.catalog(WriteContext::default());
        let member = json!({"declare": "type", "name": "member", "key": ["id"], "fields": [
            {"name": "id", "type": {"kind": "text"}, "authority": "source"},
            {"name": "born", "type": {"kind": "date"}, "authority": "source", "erasable": true}]});
        let member = serde_json::from_value(member).expect("a type");
        cat.declare(&owner, member).await.expect("it is declared");
        sent(cat.as_ref()).await;
        let id = QuarantineId {
            source: "crm".into(),
            delivery: "mon".into(),
            index: 1,
        };
        let gone = cat.dismiss_quarantined(&owner, &id).await;
        gone.expect("the second is dismissed");
    }
    let location = Location::memory(LAKE);
    let engine = now.open(&location, OpenMode::Read).expect("its engine");
    let stored = engine.read(Position(0), 100).expect("its events");
    let older = whole(&stored);
    let says = |events: &[CanonicalEvent], value: &str| {
        let holds = |e: &&CanonicalEvent| {
            let (event, _) = log::restore(e).expect("an event restores");
            event.to_string().contains(value)
        };
        events.iter().filter(holds).count()
    };
    assert_eq!(VALUES.map(|v| says(&stored, v)), [0, 0]);
    assert_eq!(VALUES.map(|v| says(&older, v)), [1, 1]);
    {
        let engine = before.open(&location, OpenMode::Create).expect("an engine");
        let lease = engine.take_lease("an older writer").expect("the lease");
        engine.append(&lease, &older).expect("the older log");
        engine.release_lease(&lease).expect("it lets go");
    }

    let store = opened(&before, &keys, OpenMode::Write).await;
    let checked = store.verify(None, None).await.expect("its chain verifies");
    assert!(checked.through >= older.last().expect("an event").position);
    let cat = store.catalog(WriteContext::default());
    let rows = listed(cat.as_ref()).await;
    let refusal = |i: usize| serde_json::to_value(&rows[i].refusal).expect("a refusal");
    let open: Vec<bool> = rows.iter().map(|q| q.closed.is_none()).collect();
    assert_eq!(open.iter().filter(|open| **open).count(), 1, "{rows:?}");
    let first = open.iter().position(|open| *open).expect("an open row");
    let said: Value = refusal(first);
    assert_eq!(said["reason"]["value"], VALUES[0], "{said}");

    let head = store.head().await.expect("a head");
    let again = sent(cat.as_ref()).await;
    let held: u32 = again.iter().map(|w| w.duplicates).sum();
    assert_eq!(held, 2, "open and dismissed, each is a duplicate");
    let after = store.head().await.expect("a head");
    assert_eq!(after, head, "a duplicate appends nothing");

    store.rebuild().await.expect("it rebuilds");
    assert_eq!(listed(cat.as_ref()).await, rows);
}
