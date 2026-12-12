//! An opener for tests that hold a lake's readers checked out, to count
//! them and to see what `release_idle` closes, reached as a host reaches
//! it: through `Seams.engines`, with no downcast.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

use lakelands_api::engine::{CanonicalEvent, EngineOpener, LakeEngine, OpenMode};
use lakelands_api::error::{Error, Result, Situation};
use lakelands_api::id::LakeId;
use lakelands_api::location::{Location, SqliteTuning};
use lakelands_core::engines::pool::{Held, Pool};
use rusqlite::Connection;

use crate::handle::SqliteLake;
use crate::{SqliteOpener, kept_in, lock};

/// An opener that opens a lake exactly as `SqliteOpener` does and lets a
/// test hold that lake's readers checked out.
#[derive(Debug, Default)]
pub struct SqliteHolding {
    opened: Mutex<Vec<Record>>,
}

/// A lake's readers as one open recorded them, with what a reader is
/// connected by.
#[derive(Debug)]
struct Record {
    lake: LakeId,
    readers: Weak<Pool<Connection>>,
    path: PathBuf,
    tuning: SqliteTuning,
}

impl EngineOpener for SqliteHolding {
    fn name(&self) -> &str {
        SqliteOpener.name()
    }

    fn log_ends(&self, location: &Location) -> Result<Option<(CanonicalEvent, CanonicalEvent)>> {
        SqliteOpener.log_ends(location)
    }

    fn open(&self, location: &Location, mode: OpenMode) -> Result<Box<dyn LakeEngine>> {
        let (dir, projection, tuning) = kept_in(location)?;
        let (lake, dirs) = (location.lake.clone(), (dir.clone(), projection.to_owned()));
        let handle = SqliteLake::open(lake.clone(), dirs, *tuning, mode)?;
        let (readers, path) = (
            Arc::downgrade(&handle.readers),
            projection.join("projection.db"),
        );
        lock(&self.opened).push(Record {
            lake,
            readers,
            path,
            tuning: *tuning,
        });
        Ok(Box::new(handle))
    }

    fn open_scratch(&self, location: &Location) -> Result<Box<dyn LakeEngine>> {
        SqliteOpener.open_scratch(location)
    }

    fn room(&self, location: &Location) -> Result<u64> {
        SqliteOpener.room(location)
    }
}

impl SqliteHolding {
    /// The newest record of `lake` whose pool is still open.
    fn newest(&self, lake: &LakeId) -> Option<(Arc<Pool<Connection>>, PathBuf, SqliteTuning)> {
        let opened = lock(&self.opened);
        let mut live = opened.iter().rev().filter(|r| &r.lake == lake);
        live.find_map(|r| Some((r.readers.upgrade()?, r.path.clone(), r.tuning)))
    }

    /// Checks one reader of `lake` out of the newest handle this opener
    /// opened that is still open, and holds it until the guard drops.
    /// It refuses with `Unavailable` when no handle is open or its pool is
    /// shut, and waits as a read does when every place is taken.
    pub fn hold(&self, lake: &LakeId) -> Result<ReaderHeld> {
        let Some((pool, path, tuning)) = self.newest(lake) else {
            let lake = lake.to_string();
            return Err(Error::unavailable(Situation::NoLake { lake, schema: None }));
        };
        let held = pool.hold(|| crate::handle::connect(&path, &tuning, false))?;
        Ok(ReaderHeld { _reader: held })
    }

    /// The readers that handle has open, idle and held together; 0 when no
    /// handle of `lake` opened by this opener is still alive.
    pub fn readers(&self, lake: &LakeId) -> usize {
        self.newest(lake).map_or(0, |(pool, ..)| pool.count())
    }
}

/// One reader held out of a lake's pool; it is given back on drop.
#[must_use]
pub struct ReaderHeld {
    _reader: Held<Connection>,
}

impl std::fmt::Debug for ReaderHeld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReaderHeld").finish_non_exhaustive()
    }
}
