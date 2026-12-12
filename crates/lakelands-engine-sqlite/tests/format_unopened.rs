//! `lakelands_store::lake_format` on a location with no lake answers none and
//! makes nothing: no directory, no file, no projection directory.

use std::path::PathBuf;
use std::sync::Arc;

use lakelands_api::Location;
use lakelands_api::seam::Seams;
use lakelands_engine_sqlite::SqliteOpener;

#[test]
fn an_absent_lake_answers_none_and_the_location_holds_nothing_new() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("format-unopened-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let dir = root.join("absent");
    let seams = Seams {
        engines: vec![Arc::new(SqliteOpener)],
        ..Seams::default()
    };
    for _ in 0..2 {
        let found = lakelands_store::lake_format(&Location::sqlite("absent", &dir), &seams);
        assert_eq!(found.unwrap(), None);
    }
    assert!(!dir.exists(), "the lake's directory was made");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
}
