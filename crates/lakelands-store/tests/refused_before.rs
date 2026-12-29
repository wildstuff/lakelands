//! A log whose quarantined records keep their refusal whole, as an older
//! build wrote them, opens, verifies and answers as before
//! (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`,
//! extended). This build writes no such refusal, so the test writes the
//! older log through the engine seam, from one of its own.
//!
//! So too a log that declares a type whose key is computed from an
//! erasable field, which this build refuses to declare
//! (`docs/decisions/058-a-source-may-be-forgotten.md`, extended).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use lakelands_api::engine::{CanonicalEvent, EngineOpener, OpenMode};
use lakelands_api::event::{Digest, EventBody, EventId};
use lakelands_api::id::KeyId;
use lakelands_api::ontology::TypeDecl;
use lakelands_api::quarantine::{QuarantineFilter, QuarantineId, Quarantined};
use lakelands_api::seam::{DataKey, KeyStore, Seams};
use lakelands_api::write::{Committed, Declaration, IngestOpts, Migration};
use lakelands_api::{
    Catalog, Error, LakeId, LakeStore, Location, Position, Result, SourceId, Timestamp,
    WriteContext,
};
use lakelands_conformance::fixture::{owner_of, source_record, upsert};
use lakelands_core::{canonical, engines, log};
use lakelands_engine_mem::MemoryOpener;
use lakelands_store::log::{Draft, seal};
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

/// `stored` with each quarantined record's refusal whole, as `of` says it
/// of the record's place, its id, `prev` and hash made again as the log
/// format defines them.
fn whole(stored: &[CanonicalEvent], of: impl Fn(usize) -> Error) -> Vec<CanonicalEvent> {
    let (mut prev, mut out) = (None, Vec::new());
    for e in stored {
        let (mut event, _) = log::restore(e).expect("an event restores");
        if event["body"]["kind"] == "record_quarantined" {
            let index = event["body"]["id"]["index"].as_u64().expect("an index");
            let refusal = of(index as usize);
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
    let older = whole(&stored, no_date);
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

/// The refusal 0.44.0 and 0.44.1 made of a member whose date is none.
fn no_date(index: usize) -> Error {
    let value = VALUES[index].to_owned();
    let case = lakelands_api::error::Case::NotDate { value };
    let refusal = lakelands_api::Refusal::Constraint(Box::new(case.into()));
    Error::refused(Some("born".into()), refusal)
}

/// Records refused as `written_once` on a type with an erasable field, the
/// log keeping the refusal whole, as 0.44.0 wrote it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_written_once_refusal_0_44_0_kept_whole_holds_its_record() {
    let (now, before) = (MemoryOpener::new(), MemoryOpener::new());
    let keys = Arc::new(Keys::default());
    let owner = owner_of(LAKE);
    let records = |born: &str| {
        let member = |i: usize| {
            let key = format!("m{i}");
            let mut r = source_record("member", &key, json!({"id": key, "born": born}));
            r.line = Some(i as u64);
            r
        };
        vec![member(0), member(1)]
    };
    let kept = IngestOpts {
        delivery: Some("tue".into()),
        quarantine_refused: true,
        ..IngestOpts::default()
    };
    let send = async |cat: &dyn Catalog, born: &str, opts: IngestOpts| {
        lakelands_api::ingest_all_with(cat, &owner, &"crm".into(), opts, records(born)).await
    };
    let mut refusals = Vec::new();
    {
        let store = opened(&now, &keys, OpenMode::Create).await;
        let cat = store.catalog(WriteContext::default());
        let member = json!({"declare": "type", "name": "member", "key": ["id"], "insert_only": true,
            "fields": [{"name": "id", "type": {"kind": "text"}, "authority": "source"},
            {"name": "born", "type": {"kind": "text"}, "authority": "source", "erasable": true}]});
        let member = serde_json::from_value(member).expect("a type");
        cat.declare(&owner, member).await.expect("it is declared");
        let first = send(cat.as_ref(), "May", IngestOpts::default()).await;
        first.expect("the members land");
        // As the caller is told it, less the field, which 0.44.0 had not.
        for r in records("June") {
            let one = lakelands_api::ingest_all(cat.as_ref(), &owner, &"crm".into(), vec![r]).await;
            let Err(Error::Ingested { error, .. }) = one else {
                panic!("it is refused: {one:?}");
            };
            let mut error = *error;
            if let Error::Refused {
                reason: lakelands_api::Refusal::Constraint(said),
                ..
            } = &mut error
                && let lakelands_api::error::Case::WrittenOnce { field, .. } = &mut said.case
            {
                *field = None;
            }
            refusals.push(error);
        }
        let quarantined = send(cat.as_ref(), "June", kept.clone()).await;
        quarantined.expect("the others are quarantined");
        let id = QuarantineId {
            source: "crm".into(),
            delivery: "tue".into(),
            index: 1,
        };
        let gone = cat.dismiss_quarantined(&owner, &id).await;
        gone.expect("the second is dismissed");
    }
    let location = Location::memory(LAKE);
    let engine = now.open(&location, OpenMode::Read).expect("its engine");
    let stored = engine.read(Position(0), 100).expect("its events");
    let older = whole(&stored, |i| refusals[i].clone());
    assert!(older.iter().zip(&stored).any(|(a, b)| a.bytes != b.bytes));
    {
        let engine = before.open(&location, OpenMode::Create).expect("an engine");
        let lease = engine.take_lease("an older writer").expect("the lease");
        engine.append(&lease, &older).expect("the older log");
        engine.release_lease(&lease).expect("it lets go");
    }
    let store = opened(&before, &keys, OpenMode::Write).await;
    store.verify(None, None).await.expect("its chain verifies");
    let cat = store.catalog(WriteContext::default());
    let head = store.head().await.expect("a head");
    let again = send(cat.as_ref(), "June", kept.clone()).await;
    let again = again.expect("they are taken");
    let held: u32 = again.iter().map(|w| w.duplicates).sum();
    assert_eq!(held, 2, "open and dismissed, each is a duplicate");
    assert_eq!(store.head().await.expect("a head"), head);
}

/// A time in the one form a write stores.
const SINCE: &str = "2026-01-01T00:00:00.000000Z";

/// A type keyed by `k`, `lower(raw)`, with `raw` erasable, a time
/// whose `initial` is spelled as said, and the fields `more`.
fn keyed(initial: &str, more: &[&str]) -> TypeDecl {
    let mut fields = vec![
        json!({"name": "raw", "type": {"kind": "text"}, "authority": "source",
               "required": true, "erasable": true}),
        json!({"name": "k", "type": {"kind": "text"}, "authority": "derived",
               "derived": "lower(raw)", "depends_on": ["raw"], "required": true}),
        json!({"name": "since", "type": {"kind": "date_time"}, "initial": initial}),
    ];
    fields.extend(
        more.iter()
            .map(|f| json!({"name": f, "type": {"kind": "text"}})),
    );
    let t = json!({"name": "person", "key": ["k"], "fields": fields});
    serde_json::from_value(t).expect("a type")
}

/// `t` with its key sent by the source, not computed.
fn sent_key(mut t: TypeDecl) -> TypeDecl {
    let k = json!({"name": "k", "type": t.fields[1].ty, "authority": "source", "required": true});
    t.fields[1] = serde_json::from_value(k).expect("a field");
    t
}

/// The person `ada`, whose `raw` is as said, from the source.
async fn ingested(cat: &dyn Catalog, fields: Value) {
    let (owner, crm) = (owner_of(LAKE), "crm".into());
    let ada = vec![source_record("person", "ada", fields)];
    let sent = lakelands_api::ingest_all_with(cat, &owner, &crm, IngestOpts::default(), ada);
    sent.await.expect("its record lands");
}

/// The log of a lake in which a source sent the key, and an older build
/// then declared `t`, which computes it.
async fn declared_by_an_older_build(at: &MemoryOpener, keys: &Arc<Keys>, t: TypeDecl) {
    {
        let store = opened(at, keys, OpenMode::Create).await;
        let cat = store.catalog(WriteContext::default());
        let first = Declaration::Type(sent_key(t.clone()));
        let first = cat.declare(&owner_of(LAKE), first).await;
        first.expect("a key its source sends is declared");
        ingested(cat.as_ref(), json!({"k": "ada", "raw": "Ada"})).await;
    }
    let declared = EventBody::Declared {
        schema_hash: lakelands_core::shape::schema_hash(&t).ok(),
        declaration: Declaration::Type(t),
        version: 2,
        with_the_set: false,
    };
    written_by_an_older_build(at, vec![declared]);
}

/// Appends `bodies` as an older build wrote them, none of them judged.
fn written_by_an_older_build(at: &MemoryOpener, bodies: Vec<EventBody>) {
    let location = Location::memory(LAKE);
    let engine = at.open(&location, OpenMode::Write).expect("an engine");
    let lease = engine.take_lease("an older writer").expect("the lease");
    let (tip, mut prev) = engine.tip().expect("a tip").expect("a log");
    let taken = EventBody::LeaseTaken {
        fence: lease.fence,
        holder: lease.holder.clone(),
    };
    let bodies = std::iter::once(taken).chain(bodies);
    let mut stored = Vec::new();
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().expect("a time");
    let now = Timestamp(now.as_micros() as i64);
    for (i, body) in (1..).zip(bodies) {
        let draft = Draft::system(now, body);
        let (event, canon) = seal(
            &location.lake,
            Position(tip.0 + i),
            &prev,
            lease.fence,
            draft,
        );
        prev = event.hash.clone();
        stored.push(canon);
    }
    engine.append(&lease, &stored).expect("the older log");
    engine.release_lease(&lease).expect("it lets go");
}

/// Exports the lake to a directory of the name `to` and imports it.
async fn moved(store: &dyn LakeStore, keys: &Arc<Keys>, to: &str) {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("refused-before-{to}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = lakelands_core::export::write(store, &dir).await;
    out.expect("it exports");
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        keys: Some(keys.clone()),
        ..Seams::default()
    };
    let back = lakelands_store::import(Location::memory(LAKE), seams, dir.clone()).await;
    back.expect("its export is imported");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_an_older_log_computes_from_an_erasable_field_is_kept_until_its_type_changes() {
    let (at, keys, owner) = (
        MemoryOpener::new(),
        Arc::new(Keys::default()),
        owner_of(LAKE),
    );
    declared_by_an_older_build(&at, &keys, keyed(SINCE, &[])).await;
    let ty = "person".into();
    // Opened, and opened again on what it wrote.
    for raw in ["ada", "ADA"] {
        let store = opened(&at, &keys, OpenMode::Write).await;
        let cat = store.catalog(WriteContext::default());
        // A host declares its types at each start, alone or as a set.
        let head = store.head().await.expect("a head");
        for initial in [SINCE, "2026-01-01T00:00:00Z"] {
            let same = Declaration::Type(keyed(initial, &[]));
            let alone = cat.declare(&owner, same.clone()).await;
            alone.expect("the type as it stands is taken");
            let set = cat.apply(&owner, vec![same]).await;
            set.expect("and in a set");
        }
        assert_eq!(store.head().await.expect("a head"), head);
        // Changed, it is held to the rule.
        let more = Declaration::Type(keyed(SINCE, &["note"]));
        let note = serde_json::from_value(json!({"name": "note", "type": {"kind": "text"}}));
        for refused in [
            cat.declare(&owner, more.clone()).await,
            cat.apply(&owner, vec![more]).await,
            cat.add_field(&owner, &ty, note.expect("a field")).await,
        ] {
            let e = refused.expect_err("a changed type is refused");
            let case = e.case().map(|s| &s.case);
            assert!(
                matches!(case, Some(lakelands_api::error::Case::ErasableKey)),
                "{e:?}"
            );
        }
        assert_eq!(store.head().await.expect("a head"), head);

        ingested(cat.as_ref(), json!({"raw": raw})).await;
        let get = || serde_json::from_value(json!({"key": "ada"})).expect("a get");
        let got = cat.get(&owner, &ty, get()).await.expect("a record").data;
        assert_eq!(json!(got.fields)["raw"], raw);
        store.verify(None, None).await.expect("it verifies");
        store.rebuild().await.expect("it rebuilds");
        let rebuilt = cat.get(&owner, &ty, get()).await.expect("a record").data;
        assert_eq!(rebuilt, got);

        if raw == "ADA" {
            moved(store.as_ref(), &keys, "key").await;

            store
                .forget_source(&"crm".into(), None)
                .await
                .expect("its source is forgotten");
            let gone = cat.get(&owner, &ty, get()).await;
            assert!(!format!("{gone:?}").contains("ADA"), "{gone:?}");
            store.rebuild().await.expect("it rebuilds, forgotten");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_an_older_log_computes_from_an_erasable_field_is_cured_by_a_changed_type() {
    let (at, keys, owner) = (
        MemoryOpener::new(),
        Arc::new(Keys::default()),
        owner_of(LAKE),
    );
    declared_by_an_older_build(&at, &keys, keyed(SINCE, &[])).await;
    let store = opened(&at, &keys, OpenMode::Write).await;
    let cat = store.catalog(WriteContext::default());
    let cured = sent_key(keyed(SINCE, &["note"]));
    let cured = cat.declare(&owner, Declaration::Type(cured)).await;
    cured.expect("a type whose key its source sends is taken");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_an_older_log_computes_from_an_erasable_field_is_not_kept_by_a_migration() {
    let (at, keys, owner) = (
        MemoryOpener::new(),
        Arc::new(Keys::default()),
        owner_of(LAKE),
    );
    // A relation that a matching value gives, then the field that holds it:
    // all the migration changes, and what it may where `declare` may not.
    let person = |carried: Value| {
        let mut t = keyed(SINCE, &["boss"]);
        let boss = json!({"kind": "reference", "target": "person"});
        for i in [1, 3] {
            t.fields[i].ty = serde_json::from_value(boss.clone()).expect("a type of field");
        }
        let mut r = json!({"name": "led_by", "target": "person", "cardinality": "many_to_one"});
        for (name, how) in carried.as_object().expect("a carrier") {
            r[name] = how.clone();
        }
        t.relations = vec![serde_json::from_value(r).expect("a relation")];
        t
    };
    let matched = json!({"derived": {"match": [{"from": "boss", "to": "k"}]}});
    declared_by_an_older_build(&at, &keys, person(matched)).await;
    let store = opened(&at, &keys, OpenMode::Write).await;
    let cat = store.catalog(WriteContext::default());
    let to = Migration::to(person(json!({"via": "boss"})));
    let e = cat.migrate(&owner, to).await.expect_err("it is refused");
    let case = e.case().map(|s| &s.case);
    assert!(
        matches!(case, Some(lakelands_api::error::Case::ErasableKey)),
        "{e:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_set_and_a_trigger_an_older_log_keys_by_an_erasable_field_are_kept_as_they_stand() {
    let (at, keys, owner) = (
        MemoryOpener::new(),
        Arc::new(Keys::default()),
        owner_of(LAKE),
    );
    let read = |d: Value| serde_json::from_value::<Declaration>(d).expect("a declaration");
    let reader = |i: usize, least: u32| {
        let r = [
            json!({"declare": "object_set", "name": "often", "of": "seen", "where": format!("n >= {least}")}),
            json!({"declare": "trigger", "name": "noted", "on": "seen", "when": format!("n >= {least}")}),
        ];
        read(r[i].clone())
    };
    {
        let store = opened(&at, &keys, OpenMode::Create).await;
        let cat = store.catalog(WriteContext::default());
        let view = json!({"declare": "type", "name": "seen", "key": ["raw"], "fields": [
            {"name": "raw", "type": {"kind": "text"}}, {"name": "n", "type": {"kind": "number"}}],
            "view": {"source": "person", "group_by": ["raw"],
                     "measures": [{"name": "n", "expr": "count()"}]}});
        let kept = json!({"key": "view_kept.seen", "value": true});
        let person = Declaration::Type(sent_key(keyed(SINCE, &[])));
        for d in [person, read(view)] {
            cat.declare(&owner, d).await.expect("it is declared");
        }
        let set = upsert(cat.as_ref(), &owner, "sys.setting", "view_kept.seen", kept).await;
        set.expect("the view is kept");
        ingested(cat.as_ref(), json!({"k": "ada", "raw": "Ada"})).await;
    }
    let declared = |i| EventBody::Declared {
        schema_hash: None,
        declaration: reader(i, 1),
        version: 1,
        with_the_set: false,
    };
    let joined = EventBody::ObjectSetChanged {
        set: "often".into(),
        ty: "seen".into(),
        key: serde_json::from_value(json!("Ada")).expect("a key"),
        joined: true,
    };
    written_by_an_older_build(&at, vec![declared(0), joined, declared(1)]);
    for raw in ["Bea", "Cyd"] {
        let store = opened(&at, &keys, OpenMode::Write).await;
        let cat = store.catalog(WriteContext::default());
        let head = store.head().await.expect("a head");
        for i in [0, 1] {
            let alone = cat.declare(&owner, reader(i, 1)).await;
            alone.expect("as it stands it is taken");
            let set = cat.apply(&owner, vec![reader(i, 1)]).await;
            set.expect("and in a set");
            let e = cat.declare(&owner, reader(i, 2)).await;
            let e = e.expect_err("changed, it is refused");
            let case = e.case().map(|s| &s.case);
            assert!(
                matches!(case, Some(lakelands_api::error::Case::ErasableKey)),
                "{e:?}"
            );
        }
        assert_eq!(store.head().await.expect("a head"), head);
        let mut other = sent_key(keyed(SINCE, &[]));
        other.description = Some(raw.into());
        let other = cat.declare(&owner, Declaration::Type(other)).await;
        other.expect("a change of the source that brings no other field is taken");
        ingested(cat.as_ref(), json!({"k": "ada", "raw": raw})).await;
        let get = || serde_json::from_value(json!({"key": raw})).expect("a get");
        let of = "seen".into();
        let seen = || cat.get(&owner, &of, get());
        let got = seen().await.expect("its group").data;
        store.verify(None, None).await.expect("it verifies");
        store.rebuild().await.expect("it rebuilds");
        assert_eq!(seen().await.expect("its group").data, got);
        if raw == "Cyd" {
            moved(store.as_ref(), &keys, "set").await;
            let gone = store.forget_source(&"crm".into(), None).await;
            gone.expect("its source is forgotten");
            seen().await.expect_err("its group is gone");
            store.rebuild().await.expect("it rebuilds, forgotten");
        }
    }
}
