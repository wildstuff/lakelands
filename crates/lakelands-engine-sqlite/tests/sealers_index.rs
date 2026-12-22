//! A projection laid out before it listed the sources that sealed
//! (lakelands#1881): a writer's open proves every version a sealing
//! source's key store gives against the log, by that list, so a projection
//! of layout 11, which lacks it, is rebuilt at the writer's open, and the
//! next open with other bytes under a version is refused `key_other`.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use lakelands_api::engine::OpenMode;
use lakelands_api::error::Situation;
use lakelands_api::id::KeyId;
use lakelands_api::ontology::{FieldDecl, StorageKind::Text};
use lakelands_api::seam::{DataKey, KeyStore, Seams};
use lakelands_api::{LakeId, LakeStore, Location, Result, SourceId};
use lakelands_conformance::fixture::{Lake, source_record, sourced, type_decl};
use lakelands_engine_sqlite::SqliteOpener;
use serde_json::json;

/// The last layout without the list of the sources that sealed.
const BEFORE_SEALERS: i64 = 11;

/// Keys kept in memory, one version a source.
#[derive(Default)]
struct Keys(Mutex<BTreeMap<String, [u8; 32]>>);

impl KeyStore for Keys {
    fn create(&self, _: &LakeId, source: &SourceId) -> Result<KeyId> {
        let mut keys = self.0.lock().unwrap();
        keys.insert(source.to_string(), [source.as_str().len() as u8; 32]);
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
        Ok(held
            .then(|| KeyId::from("k1".to_owned()))
            .into_iter()
            .collect())
    }
}

async fn open(location: &Location, keys: &Arc<Keys>, mode: OpenMode) -> Result<Arc<dyn LakeStore>> {
    let seams = Seams {
        engines: vec![Arc::new(SqliteOpener)],
        keys: Some(keys.clone()),
        ..Seams::default()
    };
    lakelands_store::open(location.clone(), seams, mode).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_projection_without_the_sealers_is_rebuilt_and_other_bytes_are_then_refused() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("sealers-index-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let location = Location::sqlite("sealers", &dir);
    let keys = Arc::new(Keys::default());
    let store = open(&location, &keys, OpenMode::Create).await.unwrap();
    let l = Lake::of(store.as_ref());
    let title = FieldDecl {
        erasable: true,
        ..sourced("title", Text)
    };
    l.declare(type_decl("note", vec![title])).await.unwrap();
    let a = source_record("note", "a", json!({"title": "kept"}));
    l.ingest("crm", vec![a]).await.unwrap();
    store.close().await.unwrap();
    drop((l, store));
    // The projection as layout 11 left it: no list of the sources that sealed.
    let db = rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let listed = r#"DELETE FROM outputs WHERE seam = 'sys:sealed' AND json(state) = '["crm"]'"#;
    assert_eq!(db.execute(listed, []).unwrap(), 1);
    let back = format!(
        "UPDATE meta SET v = {BEFORE_SEALERS} WHERE k = 'layout';
        ALTER TABLE outputs DROP COLUMN data"
    );
    db.execute_batch(&back).unwrap();
    drop(db);
    let store = open(&location, &keys, OpenMode::Write).await.unwrap();
    let why = store.rebuilt_at_open();
    assert!(
        why.as_ref()
            .is_some_and(|w| w.contains(&format!("layout {BEFORE_SEALERS}"))),
        "the writer's open of layout {BEFORE_SEALERS} rebuilds it: {why:?}"
    );
    store.rebuild().await.unwrap();
    let note = Lake::of(store.as_ref()).read("note", "a").await.unwrap();
    assert_eq!(note.fields["title"], "kept");
    store.close().await.unwrap();
    drop(store);
    keys.0.lock().unwrap().get_mut("crm").unwrap()[0] ^= 0xff;
    let refused = open(&location, &keys, OpenMode::Write).await.err();
    assert!(
        matches!(refused.as_ref().and_then(|e| e.situation()),
            Some(Situation::KeyOther { source, .. }) if source.as_str() == "crm"),
        "the open with other bytes under `crm`'s key is refused `key_other`: {refused:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
