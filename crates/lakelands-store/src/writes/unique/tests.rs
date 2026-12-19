use std::sync::Arc;

use lakelands_api::engine::OpenMode;
use lakelands_api::seam::Seams;
use lakelands_api::write::{Declaration, WriteOpts};
use lakelands_api::{LakeStore, Location, Patch};
use lakelands_engine_mem::MemoryOpener;
use serde_json::json;

use super::*;
use crate::doors::Store;
use crate::lake::Lake;

/// A bulk ingest under a decimal uniqueness reads rows by the engine's
/// index, never the type per write (133, lakelands#2254): the rows read
/// stay a few per write, where a scan reads the type each time.
#[tokio::test]
async fn a_bulk_ingest_under_a_decimal_uniqueness_does_not_scan_the_type() {
    let seams = Seams {
        engines: vec![Arc::new(MemoryOpener::new())],
        ..Seams::default()
    };
    let lake = Lake::open(&Location::memory("bulk"), seams, OpenMode::Create);
    let lake = Arc::new(lake.expect("the lake opens"));
    let cat = Store { lake, owns: false }.catalog(WriteContext::default());
    let own = lakelands_conformance::fixture::owner_of("bulk");
    let d = json!({"declare": "type", "name": "account", "fields": [
        {"name": "amount", "type": {"kind": "decimal"}, "authority": "authored"}],
        "unique": [{"name": "by_amount", "fields": ["amount"]}]});
    let d: Declaration = serde_json::from_value(d).expect("a declaration");
    cat.declare(&own, d).await.expect("declaring");
    const N: u64 = 100;
    let before = lakelands_core::engines::rows_read_in_process();
    for i in 0..N {
        let fields = json!({"amount": format!("{i}.50")});
        let patch: Patch = serde_json::from_value(fields).expect("a patch");
        let (ty, key) = (TypeName::from("account"), format!("B-{i}").into());
        cat.upsert(&own, &ty, &key, patch, WriteOpts::default())
            .await
            .expect("a fresh value");
    }
    let read = lakelands_core::engines::rows_read_in_process() - before;
    assert!(
        read < 10 * N,
        "{N} writes read {read} rows: a scan per write"
    );
}
