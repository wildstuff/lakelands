use std::sync::{Arc, Mutex};
use std::time::Duration;

use lakelands_api::engine::{EngineOpener, LakeEngine, Lease, OpenMode, Rankings};
use lakelands_api::error::{Part, Situation};
use lakelands_api::id::{LakeId, Position, RecordKey, TypeName};
use lakelands_api::location::{Location, SqliteTuning};
use lakelands_api::record::StoredRecord;
use lakelands_conformance::fixture::stored_record;
use lakelands_core::engines::pool::Pool;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{Error, StatementStatus, ffi, params};

use crate::SqliteHolding;
use crate::handle::SqliteLake;

/// Neither a driver error nor a failure SQLite reports quotes a statement
/// or a value (lakelands#739).
#[test]
fn a_sqlite_error_says_no_statement_and_no_value() {
    let (sql, msg) = ("SELECT 'a secret'".into(), "near \"a secret\"".into());
    let input = Error::SqlInputError {
        error: ffi::Error::new(1),
        msg,
        sql,
        offset: 7,
    };
    let unique = ffi::Error::new(ffi::SQLITE_CONSTRAINT_UNIQUE);
    let failure = Error::SqliteFailure(unique, Some("UNIQUE constraint failed: t.k".into()));
    let value = Error::IntegralValueOutOfRange(0, 9_007_199_254_740_993);
    let says = [
        ": IntegralValueOutOfRange",
        ": SqlInputError",
        ": SQLite 2067",
    ];
    for (e, says) in [value, input, failure].into_iter().zip(says) {
        let told = super::sql(e).to_string();
        let quotes = told.contains("9007199254740993") || told.contains("secret");
        assert!(told.contains(says) && !quotes, "answered {told}");
    }
}

/// A statement over tables of another layout is damage a rebuild mends,
/// not an outage to wait out (lakelands#2324).
#[test]
fn a_column_the_projection_lacks_is_read_as_damage() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let lacks = conn.prepare("SELECT gone FROM sqlite_master").unwrap_err();
    let told = super::sql(lacks);
    let damaged = matches!(
        told.situation(),
        Some(Situation::Damaged {
            part: Part::Projection,
            ..
        })
    );
    assert!(damaged, "answered {told:?}");
}

/// A projection's write SQLite finds no room for is named as that: the
/// file may grow no further, as on a full disk (lakelands#1568).
#[test]
fn a_projection_write_with_no_room_left_is_named_as_that() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t (v BLOB); PRAGMA max_page_count = 2;")
        .unwrap();
    let full = conn.execute("INSERT INTO t VALUES (zeroblob(100000))", []);
    let told = super::sql(full.unwrap_err()).to_string();
    assert!(
        told.contains("there is no room left to write the projection"),
        "{told}"
    );
}

/// What the traced connection runs once, when its read of the folded
/// position has finished.
static AFTER_FOLDED: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

fn after_folded(event: TraceEvent<'_>) {
    if let TraceEvent::Profile(statement, _) = event
        && statement.sql().contains("'folded'")
        && let Some(write) = AFTER_FOLDED.lock().unwrap().take()
    {
        write();
    }
}

/// A fold of one vector, (1, 0) at `key`, through `through`.
fn fold(lake: &SqliteLake, key: &str, through: u64) {
    let p = lake.projection();
    p.begin().unwrap();
    let index = lake.vectors().expect("the engine keeps vectors");
    index
        .put(&"t".into(), &key.into(), "e", &[1.0, 0.0])
        .unwrap();
    p.commit(Position(through)).unwrap();
}

/// `ranked` reads its position and its lists in one read transaction
/// (`docs/seams.md` §`ranked`, lakelands#826). A reader in WAL mode never
/// waits for a writer, so no other connection can hold one call between
/// two of its statements; the reader's own trace does. When the call's
/// read of the folded position has finished, a fold commits from the
/// writer's connection. The vector's list, read after that commit, does
/// not hold the fold's vector, and the position is the one before it. The
/// call after it holds both.
#[test]
fn a_fold_committed_inside_one_ranked_call_is_in_none_of_its_lists() {
    let dir = std::env::temp_dir().join(format!("lakelands-ranked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let tuning = Default::default();
    let dirs = (dir.clone(), dir.clone());
    let lake = SqliteLake::open("ranked".into(), dirs, tuning, OpenMode::Create).unwrap();
    let lake = Arc::new(lake);
    fold(&lake, "a", 1);
    let writer = lake.clone();
    *AFTER_FOLDED.lock().unwrap() = Some(Box::new(move || fold(&writer, "b", 2)));
    // On the one idle reader, which the call takes.
    lake.reader()
        .unwrap()
        .trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(after_folded))
        .unwrap();
    let asked = Rankings {
        vectors: vec![("e".into(), vec![1.0, 0.0])],
        ..Rankings::default()
    };
    let read = || {
        let ranked = lake.ranked(&TypeName::from("t"), &asked, 10).unwrap();
        let keys = |l: &Vec<(RecordKey, f64)>| -> Vec<String> {
            l.iter().map(|(k, _)| k.to_string()).collect()
        };
        (
            ranked.position,
            ranked.lists.iter().map(keys).collect::<Vec<_>>(),
        )
    };
    let inside = read();
    assert!(
        AFTER_FOLDED.lock().unwrap().is_none(),
        "the fold committed inside the call"
    );
    assert_eq!(inside, (Some(Position(1)), vec![vec!["a".to_owned()]]));
    let after = read();
    assert_eq!(
        after,
        (
            Some(Position(2)),
            vec![vec!["a".to_owned(), "b".to_owned()]]
        )
    );
    drop(lake);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The state of key `k<at>` that a put at `at` makes.
fn state(at: u64) -> StoredRecord {
    stored_record(
        "t",
        format!("k{at:03}"),
        serde_json::from_value(serde_json::json!({"n": at})).unwrap(),
        at,
    )
}

/// A page under a text more than `FEW_HOLDERS` records hold walks every
/// order row it passes, and runs the count of that walk only while a check
/// asked for walks (`docs/decisions/097-a-read-in-a-window-walks-its-window.md`
/// §What `rows_read` counts, and what is added): the switch keeps a product
/// read from paying a statement a batch.
#[test]
fn a_many_holders_walk_is_counted_only_when_a_check_asks() {
    use lakelands_api::engine::Scan;
    use lakelands_api::read::{Direction, OrderBy};
    use lakelands_api::write::Declaration;
    use lakelands_conformance::fixture::order;

    let dir = std::env::temp_dir().join(format!("lakelands-walked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let tuning = SqliteTuning::default();
    let lake = SqliteLake::open(
        "walked".into(),
        (dir.clone(), dir.clone()),
        tuning,
        OpenMode::Create,
    )
    .unwrap();
    let decl: Declaration = serde_json::from_value(serde_json::json!({
        "declare": "type", "name": "t",
        "fields": [
            {"name": "v", "type": {"kind": "number"}},
            {"name": "s", "type": {"kind": "text"}}
        ]
    }))
    .unwrap();
    let p = lake.projection();
    p.begin().unwrap();
    p.put_declaration(&decl, 1, None, Position(0)).unwrap();
    for i in 0..4_200 {
        p.put_record(&stored_record(
            "t",
            format!("k{i:04}"),
            serde_json::from_value(serde_json::json!({"v": i, "s": "many"})).unwrap(),
            1,
        ))
        .unwrap();
    }
    p.commit(Position(1)).unwrap();
    p.begin().unwrap();
    p.put_record(&stored_record(
        lakelands_api::seam::SETTING_TYPE,
        "sort_index.t",
        serde_json::from_value(serde_json::json!({
            "key": "sort_index.t", "value": ["v"]
        }))
        .unwrap(),
        2,
    ))
    .unwrap();
    p.commit(Position(2)).unwrap();
    p.begin().unwrap();
    p.put_record(&stored_record(
        lakelands_api::seam::SETTING_TYPE,
        "lookup_index.t",
        serde_json::from_value(serde_json::json!({
            "key": "lookup_index.t", "value": ["s"]
        }))
        .unwrap(),
        3,
    ))
    .unwrap();
    p.commit(Position(3)).unwrap();
    let view = lake.view(None).unwrap();
    let filter = lakelands_core::expr::parse("s = 'many'").unwrap();
    let scan = Scan {
        order_by: vec![order("v", OrderBy::Value, Direction::Asc)],
        filter: Some(filter),
        limit: 10,
        ..Scan::default()
    };
    let read = |counting: bool| {
        lakelands_core::engines::count_walks(counting);
        let before = lakelands_core::engines::rows_walked();
        let rows = view.scan(&TypeName::from("t"), &scan).unwrap();
        let walked = lakelands_core::engines::rows_walked() - before;
        lakelands_core::engines::count_walks(false);
        (rows.len(), walked)
    };
    let (rows, walked) = read(false);
    assert_eq!((rows, walked), (10, 0), "no check asked for walks");
    let (rows, walked) = read(true);
    assert_eq!(
        (rows, walked),
        (10, 10),
        "a check asked: the count of the range walked is the page"
    );
    drop(view);
    drop(lake);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A statement the engine keeps prepared is compiled once: taken from the
/// connection's cache again and run with other values, it keeps its
/// plan. On SQLite 3.54 a kept statement with an equality on a column its
/// index does not consume was compiled again at every run, once the cache
/// had cleared its values, which made a rebuild, a full-text search and a
/// filtered `nearest()` 14 to 30 % slower (lakelands#1378). Counted here
/// in SQLite's own count of a statement's recompilations, for the two
/// statements a fold and a read at a position run once for each record,
/// each run as the engine runs it, on a connection the engine makes, for
/// every key at its own position (a put's ending by the key's id); the put's ending statement is rolled
/// back.
#[test]
fn a_kept_statement_run_again_with_other_values_is_not_compiled_again() {
    const RECORDS: u64 = 100;
    let dir = std::env::temp_dir().join(format!("lakelands-kept-plan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let tuning = SqliteTuning::default();
    let dirs = (dir.clone(), dir.clone());
    let lake = SqliteLake::open("kept".into(), dirs, tuning, OpenMode::Create).unwrap();
    let p = lake.projection();
    p.begin().unwrap();
    for at in 1..=RECORDS {
        p.put_record(&state(at)).unwrap();
    }
    p.commit(Position(RECORDS)).unwrap();
    drop(lake);
    let path = dir.join("projection.db");
    let mut conn = crate::handle::connect(&path, &tuning, true).unwrap();
    let tx = conn.transaction().unwrap();
    for at in 1..=RECORDS {
        let [read, ending] = crate::seek_statements();
        let mut s = tx.prepare_cached(&read).unwrap();
        let mut rows = s
            .query(params!["t", format!("k{at:03}"), at as i64])
            .unwrap();
        while rows.next().unwrap().is_some() {}
        drop(rows);
        let mut s = tx.prepare_cached(&ending).unwrap();
        s.execute(params![at as i64, at as i64]).unwrap();
    }
    let compiled: Vec<i32> = crate::seek_statements()
        .iter()
        .map(|s| tx.prepare_cached(s).unwrap())
        .map(|s| s.get_status(StatementStatus::RePrepare))
        .collect();
    drop(tx);
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        compiled,
        [0, 0],
        "the recompilations of the read of one record at a position and of a put's ending \
         statement, each run for {RECORDS} keys"
    );
}

/// A connection the engine makes keeps as many compiled statements as
/// `KEPT_STATEMENTS` says, a writer's and a reader's alike: the first of
/// that many texts is still the statement that ran, and one text more
/// puts it out. The driver's own cache holds 16, fewer than one fold's
/// texts, which cost a fifth of a fold's work in compiling them again
/// (lakelands#2080). Read in SQLite's own count of a statement's runs,
/// which a statement compiled anew starts at nought.
#[test]
fn a_connection_keeps_its_statements_compiled() {
    let dir = std::env::temp_dir().join(format!("lakelands-kept-count-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("projection.db");
    let tuning = SqliteTuning::default();
    let text = |n: usize| format!("SELECT {n}");
    let runs_of_the_first = |conn: &rusqlite::Connection, texts: usize| {
        conn.flush_prepared_statement_cache();
        for n in 0..texts {
            let mut s = conn.prepare_cached(&text(n)).unwrap();
            s.query_row([], |_| Ok(())).unwrap();
        }
        let first = conn.prepare_cached(&text(0)).unwrap();
        first.get_status(StatementStatus::Run)
    };
    let kept = crate::handle::KEPT_STATEMENTS;
    let writer = crate::handle::connect(&path, &tuning, true).unwrap();
    let reader = crate::handle::connect(&path, &tuning, false).unwrap();
    let seen =
        [&writer, &reader].map(|c| (runs_of_the_first(c, kept), runs_of_the_first(c, kept + 1)));
    drop((writer, reader));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(kept >= 64, "one fold of one type runs more than 16 texts");
    assert_eq!(
        seen,
        [(1, 0), (1, 0)],
        "the runs of the first of {kept} texts and of {kept} and one, on a writer and a reader"
    );
}

/// file holds pages of 4 KiB and incremental vacuum
/// (`ERASED_VALUE_LEAVES_THE_FILE`): a writer's connection, which the
/// writer, a scratch's fold and the writer after a swap each make, reads
/// `secure_delete` on, which no file holds for the next connection; a
/// reader's deletes nothing and is left as SQLite makes it.
#[test]
fn a_connection_that_deletes_overwrites_what_it_deletes() {
    let dir = std::env::temp_dir().join(format!("lakelands-secure-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("projection.db");
    let tuning = SqliteTuning::default();
    let read = |conn: &rusqlite::Connection, pragma: &str| -> i64 {
        conn.query_row(&format!("PRAGMA {pragma}"), [], |r| r.get(0))
            .unwrap()
    };
    let writer = crate::handle::connect(&path, &tuning, true).unwrap();
    writer.execute_batch("CREATE TABLE t (x)").unwrap();
    let settings = |conn| {
        (
            read(conn, "secure_delete"),
            read(conn, "page_size"),
            read(conn, "auto_vacuum"),
        )
    };
    assert_eq!(settings(&writer), (1, 4096, 2), "the writer's connection");
    let again = crate::handle::connect(&path, &tuning, true).unwrap();
    assert_eq!(
        settings(&again),
        (1, 4096, 2),
        "a second writer's connection"
    );
    let plain = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        read(&plain, "secure_delete"),
        0,
        "the file holds no `secure_delete`: only the connection's setup sets it"
    );
    drop((writer, again, plain));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lake whose four readers were held at once and given back, its lease
/// released first when `close`, then idle `idle` seconds on a clock the
/// test moves; with what `release_idle` closed and the readers left open.
fn idle_for(name: &str, close: bool, idle: u64) -> (SqliteLake, Lease, usize, usize) {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    let dir = std::env::temp_dir().join(format!("lakelands-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let dirs = (dir.clone(), dir);
    let mut lake =
        SqliteLake::open(name.into(), dirs, Default::default(), OpenMode::Create).unwrap();
    let (secs, start) = (Arc::new(AtomicU64::new(0)), Instant::now());
    let at = secs.clone();
    let now = move || start + Duration::from_secs(at.load(Ordering::SeqCst));
    lake.readers = Arc::new(Pool::new(Vec::new(), 4).clocked(now));
    let lease = lake.take_lease("idle").unwrap();
    drop((0..4).map(|_| lake.reader().unwrap()).collect::<Vec<_>>());
    if close {
        lake.release_lease(&lease).unwrap();
    }
    secs.store(idle, Ordering::SeqCst);
    let closed = lake.release_idle(Duration::from_secs(60)).unwrap();
    secs.store(idle + 3600, Ordering::SeqCst);
    let open = lake.readers.trim(Duration::ZERO, 0);
    (lake, lease, closed, open)
}

/// An open lake keeps one reader of those idle past the age, and closes
/// none short of it (lakelands#1919).
#[test]
fn an_open_lake_keeps_one_idle_reader() {
    let (_, _, closed, open) = idle_for("keeps-one", false, 61);
    assert_eq!((closed, open), (3, 1), "past the age");
    let (_, _, closed, open) = idle_for("keeps-all", false, 59);
    assert_eq!((closed, open), (0, 4), "short of it");
}

/// A closed lake closes its writer and keeps no idle reader; a read opens
/// one again, a write stays refused, and the next lease connects the
/// writer again (lakelands#1919).
#[test]
fn a_closed_lake_keeps_no_connection_but_reads() {
    let (lake, lease, closed, open) = idle_for("keeps-none", true, 61);
    assert_eq!((closed, open), (4, 0), "past the age");
    assert!(
        lake.writer.lock().unwrap().is_none(),
        "the writer is closed"
    );
    assert_eq!(lake.tip().unwrap(), None, "a read answers");
    let refused = lake.append(&lease, &[]).unwrap_err().to_string();
    assert!(refused.contains("lease"), "a write is refused: {refused}");
    let again = lake.take_lease("again").unwrap();
    assert!(lake.writer.lock().unwrap().is_some(), "the writer connects");
    lake.release_lease(&again).unwrap();
}

/// A lake opened through `SqliteHolding` for the test, in a directory of
/// its own.
fn holding_open(name: &str) -> (SqliteHolding, Location, Box<dyn LakeEngine>) {
    let dir = std::env::temp_dir().join(format!("lakelands-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (holding, location) = (SqliteHolding::default(), Location::sqlite(name, dir));
    let lake = holding.open(&location, OpenMode::Create).unwrap();
    (holding, location, lake)
}

/// A test holds two readers, counts them, and `release_idle` closes one
/// of an open lake and the last of a closed one (lakelands#1964).
#[test]
fn a_test_holds_two_readers_and_counts_them() {
    let (holding, _, lake) = holding_open("holds-two");
    let id = LakeId::from("holds-two");
    let lease = lake.take_lease("holder").unwrap();
    let (a, b) = (holding.hold(&id).unwrap(), holding.hold(&id).unwrap());
    drop((a, b));
    assert_eq!(holding.readers(&id), 2);
    assert_eq!(lake.release_idle(Duration::ZERO).unwrap(), 1);
    assert_eq!(holding.readers(&id), 1, "an open lake keeps one");
    lake.release_lease(&lease).unwrap();
    assert_eq!(lake.release_idle(Duration::ZERO).unwrap(), 1);
    assert_eq!(holding.readers(&id), 0, "a closed lake keeps none");
}

/// With no lake open there is nothing to hold, and the refusal does not
/// wait.
#[test]
fn a_hold_with_no_lake_open_is_refused() {
    let (holding, _, lake) = holding_open("holds-none");
    let id = LakeId::from("holds-none");
    drop(lake);
    assert_eq!(holding.readers(&id), 0);
    assert!(
        holding
            .hold(&id)
            .unwrap_err()
            .to_string()
            .contains("no lake")
    );
    assert!(holding.hold(&LakeId::from("never-opened")).is_err());
}

/// A hold lands on the newest handle still open: after a close and a
/// reopen through the same opener, the new one.
#[test]
fn a_hold_follows_a_reopen() {
    let (holding, location, lake) = holding_open("holds-reopen");
    let id = LakeId::from("holds-reopen");
    drop(lake);
    let _lake = holding.open(&location, OpenMode::Write).unwrap();
    let held = holding.hold(&id).unwrap();
    assert_eq!(holding.readers(&id), 1, "the new handle's one reader");
    drop(held);
}
