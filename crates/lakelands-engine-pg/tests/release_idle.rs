//! `release_idle` on PostgreSQL (lakelands#2051). Reads that wait side by
//! side leave idle readers in the pool the process's lakes on the server
//! share; a call closes those above the floor of the handle, one on a
//! handle opened read-only, and answers how many; a second call answers 0.

mod common;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use lakelands_api::engine::{EngineOpener, LakeEngine, OpenMode};
use lakelands_api::id::{Position, RecordKey, TypeName};
use lakelands_api::location::Location;
use lakelands_conformance::fixture::stored_record;
use lakelands_engine_pg::PgOpener;

/// How many reader connections of this process are open on the server.
fn open_readers(url: &str) -> usize {
    let readers = format!("lakelands readers {}", std::process::id());
    let mut watch = postgres::Client::connect(url, postgres::NoTls).unwrap();
    let n: i64 = watch
        .query_one(
            "SELECT count(*) FROM pg_stat_activity WHERE application_name = $1",
            &[&readers],
        )
        .unwrap()
        .get(0);
    n as usize
}

/// A writer on a fresh schema that holds one record.
fn seeded(url: &str, lake: &str) -> (String, Location, Arc<dyn LakeEngine>) {
    let schema = common::fresh_schema();
    let location = common::location(url, lake, &schema);
    let writer: Arc<dyn LakeEngine> = PgOpener.open(&location, OpenMode::Create).unwrap().into();
    let p = writer.projection();
    p.begin().unwrap();
    p.put_record(&stored_record("t", "a", Default::default(), 1))
        .unwrap();
    p.commit(Position(1)).unwrap();
    (schema, location, writer)
}

fn read(engine: &dyn LakeEngine) {
    let view = engine.view(None).unwrap();
    view.get(&TypeName::from("t"), &RecordKey::from("a"))
        .unwrap()
        .unwrap();
}

/// Reads that overlap leave several readers idle; answers how many are open.
fn overlapped(url: &str, engine: &Arc<dyn LakeEngine>) -> usize {
    let reads: Vec<_> = (0..3)
        .map(|_| {
            let engine = engine.clone();
            thread::spawn(move || (0..50).for_each(|_| read(&*engine)))
        })
        .collect();
    for r in reads {
        r.join().unwrap();
    }
    thread::sleep(Duration::from_millis(20));
    let open = open_readers(url);
    assert!(open > 1, "overlapping reads left {open} readers open");
    open
}

#[test]
fn release_idle_closes_the_idle_readers_above_the_floor_once() {
    let Some(url) = common::url_or_skip("the pg release_idle test") else {
        return;
    };
    let (schema, location, writer) = seeded(&url, "idle");
    let reader: Arc<dyn LakeEngine> = PgOpener.open(&location, OpenMode::Read).unwrap().into();
    let open = overlapped(&url, &reader);

    let closed = reader.release_idle(Duration::ZERO).unwrap();
    assert_eq!(closed, open - 1, "one reader stays on a read-only handle");
    assert_eq!(open_readers(&url), 1);
    assert_eq!(reader.release_idle(Duration::ZERO).unwrap(), 0);
    // A read after it opens what it needs again.
    read(&*reader);
    drop((reader, writer));
    common::drop_schema(&url, &schema);
}

/// A writer's handle keeps one idle reader while it holds the lease, and
/// none once it released it.
#[test]
fn release_idle_keeps_one_reader_for_a_writer_and_none_after_its_lease() {
    let Some(url) = common::url_or_skip("the pg release_idle writer test") else {
        return;
    };
    let (schema, _, writer) = seeded(&url, "idle_w");
    let lease = writer.take_lease("idle").unwrap();
    let open = overlapped(&url, &writer);

    assert_eq!(writer.release_idle(Duration::ZERO).unwrap(), open - 1);
    assert_eq!(
        open_readers(&url),
        1,
        "a writer holding the lease keeps one"
    );
    assert_eq!(writer.release_idle(Duration::ZERO).unwrap(), 0);

    writer.release_lease(&lease).unwrap();
    assert_eq!(writer.release_idle(Duration::ZERO).unwrap(), 1);
    assert_eq!(open_readers(&url), 0, "a released lease keeps none");
    assert_eq!(writer.release_idle(Duration::ZERO).unwrap(), 0);
    drop(writer);
    common::drop_schema(&url, &schema);
}
