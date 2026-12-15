//! A writer that lost its lease drops the error its engine reports for
//! letting the lost lease go: the seam releases the lease always and
//! reports only that it could not clear the holder's record, so the
//! writer's next write takes the lease again and lands (lakelands#2171).
//! The engine is the memory engine behind the wrapper of `probed`, which
//! releases one lease and answers its release as failed.

mod probed;

use std::sync::Arc;

use lakelands_api::Location;
use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_api::seam::Seams;
use lakelands_conformance::fixture::Lake;
use lakelands_engine_mem::MemoryOpener;
use probed::{Probe, ProbedOpener};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_lease_whose_release_reports_a_failure_keeps_no_write_out() {
    let (probe, opener) = (Arc::new(Probe::default()), MemoryOpener::new());
    let seams = Seams {
        engines: vec![Arc::new(ProbedOpener(opener.clone(), probe.clone()))],
        ..Seams::default()
    };
    let location = Location::memory("lost-release");
    let store = lakelands_store::open(location.clone(), seams, OpenMode::Create)
        .await
        .expect("a new lake");
    let l = Lake::of(store.as_ref());
    let text = json!({"name": "n", "type": {"kind": "text"}});
    l.declare_json(json!({"declare": "type", "name": "doc", "fields": [text]}))
        .await
        .expect("declaring `doc`");
    l.upsert("doc", "d1", json!({"n": "a"}))
        .await
        .expect("the first write");

    // Another writer comes between: the store's lease goes, another's is
    // taken and let go.
    let held = probe
        .leases
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("the store's lease");
    let other = opener
        .open(&location, OpenMode::Write)
        .expect("another handle");
    other
        .release_lease(&held)
        .expect("the store's lease let go");
    let between = other.take_lease("another writer").expect("another's lease");
    other
        .release_lease(&between)
        .expect("another's lease let go");

    *probe.refuse_release.lock().unwrap() = Some(1);
    let lost = l.upsert("doc", "d2", json!({"n": "b"})).await;
    let stale = matches!(&lost, Err(f) if format!("{f:?}").contains("LeaseStale"));
    assert!(
        stale,
        "the write under a lost lease is refused as stale: {lost:?}"
    );
    assert_eq!(
        *probe.refuse_release.lock().unwrap(),
        None,
        "the lost lease's release was asked for and answered as failed"
    );

    let again = l.upsert("doc", "d2", json!({"n": "b"})).await;
    assert!(
        again.is_ok(),
        "the write after the failed release takes the lease again and lands: {again:?}"
    );
    let taken = probe
        .leases
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("a lease");
    assert!(taken.fence > between.fence, "{taken:?} after {between:?}");
}
