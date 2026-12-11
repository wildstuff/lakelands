//! The order index keeps the fields a lake's `sort_index.<type>` setting
//! names, and is used only while it describes the head
//! (`docs/decisions/041-a-sorted-page-reads-its-page.md`). A lake whose
//! index a writer did not keep, one written by a binary without it,
//! answers field-ordered pages by sorting until a writer's take of the
//! lease has rebuilt the index, and the same afterwards.

use std::path::PathBuf;

use lakelands_api::Location;
use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_api::id::Position;
use lakelands_api::record::StoredRecord;
use lakelands_core::conformance::engine::order_index::*;
use lakelands_engine_sqlite::SqliteOpener;
use serde_json::json;

#[test]
fn a_stale_order_index_is_not_read_and_a_writers_open_rebuilds_it() {
    // What a writer without the index leaves: rows gone or wrong, and the
    // type's mark behind the fold (it folded on) or gone (it wrote the
    // setting).
    for (i, (tamper, left)) in [
        (
            "UPDATE meta SET v = 0 WHERE k = 'sorted.t'",
            "the mark behind the fold",
        ),
        ("DELETE FROM meta WHERE k = 'sorted.t'", "no mark"),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("order-index-{}-{i}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let location = Location::sqlite("sorted", &dir);
        fill(
            SqliteOpener
                .open(&location, OpenMode::Create)
                .unwrap()
                .as_ref(),
        );
        let db = || rusqlite::Connection::open(dir.join("projection.db")).unwrap();
        db().execute_batch(&format!(
            "DELETE FROM sort_index WHERE unicode(substr(key, -1)) % 2 = 0; \
             UPDATE sort_index SET sort_key = x'00'; {tamper};"
        ))
        .unwrap();
        let reader = SqliteOpener.open(&location, OpenMode::Read).unwrap();
        walks_as_one_scan(reader.as_ref(), &format!("read-only, {left}"));
        let writer = SqliteOpener.open(&location, OpenMode::Write).unwrap();
        writer.take_lease("writer").unwrap();
        let (sorted, rows): (Option<i64>, i64) = db()
            .query_row(
                "SELECT (SELECT v FROM meta WHERE k = 'sorted.t'), \
                 (SELECT count(*) FROM sort_index)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (sorted, rows),
            (Some(1), holding("v") + holding("w")),
            "{left}: a writer's open rebuilds the index from the head and marks it kept \
             through the fold"
        );
        walks_as_one_scan(writer.as_ref(), &format!("{left}, after the writer's open"));
        walks_as_one_scan(
            reader.as_ref(),
            &format!("{left}, read-only, the index rebuilt"),
        );
        drop((reader, writer));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A view's setting asks for its kept name's index, and the view's own
/// name keeps no field. A writer's open rebuilds nothing while the kept
/// name's index is kept through the fold, and rebuilds it when its mark is
/// gone.
#[test]
fn a_writers_open_catches_up_a_kept_names_index_and_not_its_views_name() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("order-index-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let location = Location::sqlite("sorted", &dir);
    let kept = fill_view(
        SqliteOpener
            .open(&location, OpenMode::Create)
            .unwrap()
            .as_ref(),
    );
    let db = || rusqlite::Connection::open(dir.join("projection.db")).unwrap();
    let held = |when: &str| -> (Option<i64>, i64, i64) {
        db().query_row(
            &format!(
                "SELECT (SELECT v FROM meta WHERE k = 'sorted.{kept}'), \
                 (SELECT count(*) FROM sort_index WHERE ty = '{kept}'), \
                 (SELECT count(*) FROM sort_index WHERE ty = 'w')"
            ),
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap_or_else(|e| panic!("{when}: {e}"))
    };
    // A row under the view's own name, which a rebuild of that name drops.
    db().execute_batch(
        "INSERT INTO sort_index (ty, field, key, sort_key) VALUES ('w', 'v', 'k0', x'00')",
    )
    .unwrap();
    take_and_drop(&location);
    assert_eq!(
        held("built"),
        (Some(1), 3, 1),
        "an open after the index is built rebuilds nothing"
    );
    db().execute_batch(&format!(
        "DELETE FROM sort_index WHERE ty = '{kept}'; DELETE FROM meta WHERE k = 'sorted.{kept}'"
    ))
    .unwrap();
    take_and_drop(&location);
    assert_eq!(
        held("mark lost"),
        (Some(1), 3, 1),
        "an open with the kept name's mark gone rebuilds its index"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_setting_keeps_the_rows_of_the_fields_it_names_and_no_others() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("order-fields-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = SqliteOpener
        .open(&Location::sqlite("sorted", &dir), OpenMode::Create)
        .unwrap();
    fill(engine.as_ref());
    let rows = || -> (Option<i64>, i64, i64) {
        rusqlite::Connection::open(dir.join("projection.db"))
            .unwrap()
            .query_row(
                "SELECT (SELECT v FROM meta WHERE k = 'sorted.t'), \
                 (SELECT count(*) FROM sort_index WHERE field = 'v'), \
                 (SELECT count(*) FROM sort_index WHERE field = 'w')",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
    };
    assert_eq!(
        rows(),
        (Some(1), holding("v"), holding("w")),
        "the setting on `v` and `w`"
    );
    ask(engine.as_ref(), json!(["v"]), 2);
    assert_eq!(
        rows(),
        (Some(2), holding("v"), 0),
        "the setting's write without `w` drops the rows of `w`"
    );
    walks_as_one_scan(engine.as_ref(), "the setting on `v` alone");
    let p = engine.projection();
    p.begin().unwrap();
    p.put_record(&StoredRecord {
        retired: true,
        ..setting(json!(["v"]), 3)
    })
    .unwrap();
    p.commit(Position(3)).unwrap();
    assert_eq!(
        rows(),
        (None, 0, 0),
        "the setting retired drops every row and the type's mark"
    );
    walks_as_one_scan(engine.as_ref(), "the setting retired");
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_field_ordered_page_reads_its_page_not_the_type() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("order-page-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = SqliteOpener
        .open(&Location::sqlite("sorted", &dir), OpenMode::Create)
        .unwrap();
    fill(engine.as_ref());
    // The last record in either direction holds no `v`; a state no read
    // can decode there fails any read that reaches it.
    let last = last_missing();
    rusqlite::Connection::open(dir.join("projection.db"))
        .unwrap()
        .execute(
            "UPDATE records SET state = 'unreadable' WHERE id = (SELECT id FROM keys WHERE ty = 't' AND key = ?1)",
            [&last],
        )
        .unwrap();
    first_pages_answer(engine.as_ref());
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A setting may be written before the declaration that first declares
/// its fields, in the same transaction or in one before. The setting's
/// write finds no field to keep and leaves no mark; the declaration,
/// whose records fill the index, marks it, so a view reads the index from
/// that commit on.
#[test]
fn a_setting_written_before_its_fields_are_declared_is_marked_by_the_declaration() {
    for (apart, how) in [
        (false, "before the declaration, in its transaction"),
        (true, "in the transaction before the declaration's"),
    ] {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("order-declared-{}-{apart}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let engine = SqliteOpener
            .open(&Location::sqlite("sorted", &dir), OpenMode::Create)
            .unwrap();
        let p = engine.projection();
        p.begin().unwrap();
        p.put_record(&setting(json!(["v", "w"]), 1)).unwrap();
        if apart {
            p.commit(Position(1)).unwrap();
            p.begin().unwrap();
        }
        p.put_declaration(&declaration(), 1, None, Position(1))
            .unwrap();
        for r in states() {
            p.put_record(&r).unwrap();
        }
        p.commit(Position(2)).unwrap();
        let (sorted, rows): (Option<i64>, i64) =
            rusqlite::Connection::open(dir.join("projection.db"))
                .unwrap()
                .query_row(
                    "SELECT (SELECT v FROM meta WHERE k = 'sorted.t'), \
                     (SELECT count(*) FROM sort_index)",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
        assert_eq!(
            (sorted, rows),
            (Some(2), holding("v") + holding("w")),
            "the setting {how}: the declaration marks the index its records fill, kept \
             through the commit"
        );
        walks_as_one_scan(engine.as_ref(), how);
        drop(engine);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A writer's open of the lake at `location` that takes the lease.
fn take_and_drop(location: &Location) {
    let writer = SqliteOpener.open(location, OpenMode::Write).unwrap();
    writer.take_lease("writer").unwrap();
}
