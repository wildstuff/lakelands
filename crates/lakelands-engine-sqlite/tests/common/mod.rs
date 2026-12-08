//! What the tests of this engine share: the seams that carry it, and a
//! directory of a test's own under the target's scratch.

#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use lakelands_api::seam::Seams;
use lakelands_engine_sqlite::SqliteOpener;

pub fn seams() -> Seams {
    Seams {
        engines: vec![Arc::new(SqliteOpener)],
        ..Seams::default()
    }
}

/// `<prefix>-<name>-<pid>`, emptied.
pub fn scratch(prefix: &str, name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("{prefix}-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}
