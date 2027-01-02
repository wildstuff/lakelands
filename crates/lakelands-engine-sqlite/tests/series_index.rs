//! A `series_index.<type>` setting keeps an order index within each series
//! (`docs/decisions/097-a-read-in-a-window-walks-its-window.md` §The
//! series index). Its rows sit in `sort_index` under a derived field, the
//! series first hashed and then the order value, and the pair's state sits
//! in `series.<type>`: made whole at a setting folded from the log, built
//! from `Start` beside the writer, put back to `Start` by a redeclaration,
//! and never touched by a `sort_index` rebuild.

use std::path::PathBuf;

use lakelands_api::Location;
use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_api::id::Position;
use lakelands_api::record::Value;
use lakelands_conformance::checks::series_guard::upgraded_lake;
use lakelands_conformance::fixture::{
    build_series_pair, drop_series_pair, fold_series_setting_first, fold_series_setting_last,
    series_book, series_book_reshaped, series_field, setting_record,
};
use lakelands_engine_sqlite::SqliteOpener;
use serde_json::json;

#[test]
fn a_series_pair_is_filled_whole_kept_and_put_back_to_start() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("series-index-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let location = Location::sqlite("series", &dir);
    let engine = SqliteOpener.open(&location, OpenMode::Create).unwrap();
    let db = || rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let rows = || -> i64 {
        db().query_row(
            "SELECT count(*) FROM sort_index WHERE ty = 'book' AND field = ?1",
            [series_field().as_str()],
            |r| r.get(0),
        )
        .unwrap()
    };
    let state = || -> Option<serde_json::Value> {
        db().query_row("SELECT v FROM meta WHERE k = 'series.book'", [], |r| {
            r.get::<_, String>(0)
        })
        .ok()
        .map(|v| serde_json::from_str(&v).unwrap())
    };
    let kept = json!([{"series": "series", "order": "at"}]);
    let pairs = |key: &str| state().map(|s| s[key].clone()).unwrap_or(Value::Null);

    // A setting folded from the log fills the pair whole at its event.
    let p = engine.projection();
    fold_series_setting_last(p);
    assert_eq!(rows(), 4, "a row a book, the one with no order value too");
    assert_eq!(pairs("kept"), kept, "the pair is whole at the setting");
    assert_eq!(pairs("building"), json!([]));

    // The rows: the series' hash, then the order key, or `0xFF` for none.
    let row = |key: &str| -> Vec<u8> {
        db().query_row(
            "SELECT sort_key FROM sort_index WHERE ty = 'book' AND field = ?1 AND key = ?2",
            rusqlite::params![series_field().as_str(), key],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(row("k1")[..8], row("k2")[..8], "one series, one hash");
    assert_ne!(row("k1")[..8], row("k3")[..8], "another series, elsewhere");
    assert_eq!(row("k4")[8..], [0xFF], "no order value ranks above one");

    // Taken back a chunk a call, the pair leaves with its last chunk.
    drop_series_pair(p);
    assert_eq!(rows(), 0);
    assert!(state().is_none(), "no pair, no row");

    // Folded from the log again, it is whole again.
    p.begin().unwrap();
    p.put_record(&setting_record(
        "series_index.book",
        json!([["series", "at"]]),
        2,
    ))
    .unwrap();
    p.commit(Position(2)).unwrap();
    assert_eq!(rows(), 4);
    assert_eq!(pairs("kept"), kept);

    // A `sort_index` rebuild leaves the pair's rows.
    p.begin().unwrap();
    p.put_record(&setting_record("sort_index.book", json!(["title"]), 3))
        .unwrap();
    p.commit(Position(3)).unwrap();
    assert_eq!(rows(), 4, "an order index of the lake's leaves the pair's");

    // Declared again in the same shape, the type keeps its pair.
    p.begin().unwrap();
    p.put_declaration(&series_book(), 2, None, Position(4))
        .unwrap();
    p.commit(Position(4)).unwrap();
    assert_eq!(pairs("kept"), kept);

    // A redeclaration that moves the shape puts the pair back to `Start`:
    // no reader takes it until its `Keep`, and the rows its declaration may
    // have moved are written again under the one now in force.
    p.begin().unwrap();
    p.put_declaration(&series_book_reshaped(), 3, None, Position(5))
        .unwrap();
    p.commit(Position(5)).unwrap();
    assert_eq!(rows(), 4, "the pair's rows follow the declaration");
    assert_eq!(pairs("kept"), json!([]));
    assert_eq!(pairs("building"), kept);
    build_series_pair(p);
    assert_eq!(rows(), 4);
    assert_eq!(pairs("kept"), kept);
    assert_eq!(pairs("building"), json!([]));

    // A setting put beside the writer takes its pair back in that write,
    // and the pair's rows go with it.
    p.begin().unwrap();
    p.put_record_for(&setting_record("series_index.book", Value::Null, 6), false)
        .unwrap();
    p.commit(Position(6)).unwrap();
    assert_eq!(rows(), 0, "a pair taken back leaves no row");
    assert!(state().is_none(), "no pair, no row");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A setting folded before the declaration it names starts its pair at the
/// declaration that first declares the fields, and fills its rows there.
#[test]
fn a_setting_put_before_the_declaration_starts_its_pair() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("series-early-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let location = Location::sqlite("series", &dir);
    let engine = SqliteOpener.open(&location, OpenMode::Create).unwrap();
    let p = engine.projection();
    let db = || rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let rows = || -> i64 {
        db().query_row(
            "SELECT count(*) FROM sort_index WHERE ty = 'book' AND field = ?1",
            [series_field().as_str()],
            |r| r.get(0),
        )
        .unwrap()
    };
    let state = || -> Value {
        let text: String = db()
            .query_row("SELECT v FROM meta WHERE k = 'series.book'", [], |r| {
                r.get(0)
            })
            .unwrap();
        serde_json::from_str(&text).unwrap()
    };
    let building = json!([{"series": "series", "order": "at"}]);
    // The log: the setting at 1, the declaration and its records at 2.
    fold_series_setting_first(p);
    assert_eq!(rows(), 4, "the declaration starts the pair and its rows");
    assert_eq!(state()["kept"], json!([]));
    assert_eq!(state()["building"], building, "the pair waits on its build");

    // A re-fold of the same log leaves the pair the same way.
    p.clear().unwrap();
    fold_series_setting_first(p);
    assert_eq!(rows(), 4, "the re-fold starts the pair at the declaration");
    assert_eq!(state()["kept"], json!([]));
    assert_eq!(
        state()["building"],
        building,
        "and the pair waits on its build again"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stage asks once whether the lake holds a mark or a setting, and asks
/// again after a setting put in it: a type redeclared after one is marked.
#[test]
fn a_setting_put_between_two_declarations_of_one_stage_marks_the_type() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("series-quiet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let location = Location::sqlite("series", &dir);
    let engine = SqliteOpener.open(&location, OpenMode::Create).unwrap();
    let p = engine.projection();
    let bare = serde_json::from_value(json!({"declare": "type", "name": "book", "fields": []}));
    p.begin().unwrap();
    p.put_declaration(&bare.unwrap(), 1, None, Position(0))
        .unwrap();
    p.put_record(&setting_record("sort_index.book", json!(["title"]), 1))
        .unwrap();
    p.put_record(&setting_record(
        "series_index.book",
        json!([["series", "at"]]),
        1,
    ))
    .unwrap();
    p.put_declaration(&series_book(), 2, None, Position(1))
        .unwrap();
    p.commit(Position(1)).unwrap();
    let db = rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let q = "SELECT group_concat(k, ' ') FROM (SELECT k FROM meta \
             WHERE k IN ('sorted.book', 'series.book') ORDER BY k)";
    let marks: Option<String> = db.query_row(q, [], |r| r.get(0)).unwrap();
    assert_eq!(marks.as_deref(), Some("series.book sorted.book"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn an_upgraded_lake_builds_a_triggers_pair_beside_the_writer() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("series-upgraded-{}", std::process::id()));
    let mut location = Location::sqlite("upgraded", &dir);
    location.limits.order_chunk = 1;
    let seams = || lakelands_api::seam::Seams {
        engines: vec![std::sync::Arc::new(SqliteOpener)],
        ..Default::default()
    };
    let open = async |mode| {
        let opened = lakelands_store::open(location.clone(), seams(), mode);
        opened.await.unwrap()
    };
    upgraded_lake(open, || {
        let db = rusqlite::Connection::open(dir.join("projection.db")).unwrap();
        let rows = "DELETE FROM sort_index WHERE ty = 'tick' AND instr(field, char(31))";
        assert!(db.execute(rows, []).unwrap() > 0, "the pair's rows");
        let mark = "DELETE FROM meta WHERE k = 'series.tick'";
        assert_eq!(db.execute(mark, []).unwrap(), 1, "the pair's mark");
    })
    .await
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
