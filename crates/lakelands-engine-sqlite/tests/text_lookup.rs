//! At the head, a count and a page by key whose filter holds an exact
//! text are handed the records holding that text, not the type
//! (lakelands#574), and so is a page in the order of a field the lake
//! indexes, whether many records hold the text or few (lakelands#587).
//! The suite's check runs on the memory engine too, which keeps no index
//! of exact text and reads the type, so its bound cannot tell the index
//! from a walk of the type; this one can.

mod texts;

use std::path::PathBuf;

use lakelands_api::Location;
use lakelands_api::engine::{EngineOpener, OpenMode};
use lakelands_engine_sqlite::SqliteOpener;

#[test]
fn a_count_and_a_page_under_an_exact_text_are_handed_the_records_holding_it() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("text-lookup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = SqliteOpener
        .open(&Location::sqlite("texts", &dir), OpenMode::Create)
        .unwrap();
    texts::count_under_text(engine.as_ref());
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_page_in_a_fields_order_under_an_exact_text_is_handed_its_page() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("text-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = SqliteOpener
        .open(&Location::sqlite("texts", &dir), OpenMode::Create)
        .unwrap();
    texts::walk_under_each_text(engine.as_ref(), 500, || {});
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_find_and_a_count_by_a_text_key_read_its_record_by_key() {
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("text-key-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = SqliteOpener
        .open(&Location::sqlite("texts", &dir), OpenMode::Create)
        .unwrap();
    texts::read_by_key(engine.as_ref());
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);
}
