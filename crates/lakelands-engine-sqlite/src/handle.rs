//! A handle onto one lake directory: the log and lease, the projection's
//! write side, the vector index.
//!
//! Handles share nothing but the directory: any number of them, in this
//! process or others, see one lake. Each keeps its own read of the log,
//! its own connections to the projection, its open transaction and the
//! lease it took, which it gives up when it is dropped. A handle opened
//! read-only refuses the lease, every append and every seal.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use fs4::{FileExt, TryLockError};
use lakelands_api::engine::{
    Applied, CanonicalEvent, Choose, Compact, Declared, LakeEngine, Lease, Look, OpenMode,
    ProjectionStore, ProjectionView, Ranked, Rankings, Reclaimed, StatesOf, VectorIndex,
};
use lakelands_api::error::Result;
use lakelands_api::event::{Digest, SegmentDigest};
use lakelands_api::id::{LakeId, Position, RecordKey, SourceId, TypeName};
use lakelands_api::location::SqliteTuning;
use lakelands_api::quarantine::Quarantined;
use lakelands_api::read::ThinnedAct;
use lakelands_api::record::{StoredRecord, Value};
use lakelands_api::time::Timestamp;
use lakelands_api::write::{Declaration, Proposal};
use lakelands_core::engines;
use lakelands_core::engines::pool::{self, Pool, Taken};
use lakelands_core::log::vector_blob;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags, params};

use crate::lease::{Held, LeaseFile};
use crate::log::Log;
use crate::projection::{self, MEMBERS, OUTPUTS, PROPOSALS, QUARANTINED};
use crate::scratch::{self, Building, Mark};
use crate::view::SqliteView;
use lakelands_api::error::{Case, Detail, Doing, Error, Part, Situation};

use crate::{NAME, REBUILD_RATE, io_error, lock, sql};

/// The open transaction of the fold: the latest position a put in it
/// names, which the commit must reach.
#[derive(Default)]
struct Transaction {
    latest: Option<Position>,
    /// The types declared in it, each with the position of its latest
    /// declaration: the commit indexes their older records under it.
    redeclared: BTreeMap<TypeName, Position>,
    /// The types `put_record` indexed a record under: each read once in
    /// the transaction, and all forgotten when a declaration or a
    /// `sort_index.<type>` setting is put, which may change one.
    kept: projection::Kept,
    /// The bases of the write it puts, inline until it shares them.
    sharing: engines::Sharing,
    /// The declarations and the `lookup_index.<type>` settings it put: the
    /// commit decides the exact-text index's fields again for what they move.
    relook: engines::Relook,
    /// Whether the lake holds no index mark nor index setting: read once,
    /// forgotten when a setting is put.
    quiet: Option<bool>,
}

/// One handle onto a lake kept by the SQLite engine.
pub struct SqliteLake {
    lake: LakeId,
    mode: OpenMode,
    path: PathBuf,
    pub(crate) log: Mutex<Log>,
    lease_file: LeaseFile,
    held: Mutex<Option<Held>>,
    /// The writer's connection, none on a handle opened read-only and
    /// none once its lease is released, until it takes one again.
    pub(crate) writer: Mutex<Option<Connection>>,
    pub(crate) readers: Arc<Pool<Connection>>,
    transaction: Mutex<Option<Transaction>>,
    /// The head's declarations as the last commit left them, and the
    /// position it folded through, for the next one's relook.
    heads: Mutex<Option<(Position, engines::Heads)>>,
    /// The projection's directory and the tuning its connections are made
    /// with, for a swap that connects again.
    dir: PathBuf,
    tuning: SqliteTuning,
    /// On a handle onto the scratch, its lock and mark (`scratch.rs`).
    building: Mutex<Option<Building>>,
    /// On a handle onto the projection, its hold on it ([`hold`]).
    opened: Option<File>,
}

/// How long a statement waits for another connection's lock.
const BUSY: Duration = Duration::from_secs(10);

/// How many compiled statements a connection keeps. The driver's own 16
/// is fewer than the texts one fold of one type runs, so a statement
/// was compiled again at almost every record; and the texts grow with
/// the declared types, each of which has statements of its own
/// (lakelands#2080).
pub(crate) const KEPT_STATEMENTS: usize = 256;

/// Open a connection to the projection with the tuning for its role. A
/// reader's connection is read-only: it never creates the file, never
/// changes its journal and never writes a page.
pub(crate) fn connect(
    path: &std::path::Path,
    tuning: &SqliteTuning,
    writer: bool,
) -> Result<Connection> {
    let flags = if writer {
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let conn =
        Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(sql)?;
    let cache = if writer {
        tuning.writer_cache_kb
    } else {
        tuning.reader_cache_kb
    };
    conn.busy_timeout(BUSY).map_err(sql)?;
    conn.set_prepared_statement_cache_capacity(KEPT_STATEMENTS);
    // A statement's plan is chosen from its text and the schema alone,
    // never from the values bound to it. The engine keeps no statistics
    // and binds no pattern, so no plan of its own changes; but a planner
    // free to look at the values marks a kept statement for compiling
    // again, and SQLite 3.54 does so whenever the cache clears its values,
    // at each run (lakelands#1378).
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)
        .map_err(sql)?;
    // The journal a release leaves outlives the connection (`release_lease`).
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .map_err(sql)?;
    let mut pragmas = format!(
        "PRAGMA cache_size = -{cache};
         PRAGMA mmap_size = {};",
        u64::from(tuning.mmap_mb) * 1024 * 1024,
    );
    if writer {
        // The journal and its synchronisation are fixed, not tuning: the
        // projection is rebuilt from the log, and the fold's crash safety
        // rests on a write-ahead journal committed whole. A new file is
        // made with pages of 4 KiB and incremental vacuum, which the file
        // holds; a file made before is left as it is, since setting either
        // again writes its header. A connection that deletes overwrites
        // what it deletes, so an erased value leaves the file with its
        // page: the setting is the connection's, not the file's.
        let pages: i64 = (conn.query_row("PRAGMA page_count", [], |r| r.get(0))).map_err(sql)?;
        if pages == 0 {
            pragmas += "PRAGMA page_size = 4096; PRAGMA auto_vacuum = INCREMENTAL;";
        }
        pragmas += &format!(
            "PRAGMA secure_delete = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA wal_autocheckpoint = {};",
            tuning.wal_autocheckpoint_pages
        );
    }
    conn.execute_batch(&pragmas).map_err(sql)?;
    Ok(conn)
}

/// Make the projection `conn` opens with this build's tables and mark; for
/// the writer that holds the lease (`leased`), also rebuild from the head,
/// once, an order index or text statistics a writer did not keep (a binary
/// that lacks them folded past their mark or wrote their setting).
fn make(conn: &Connection, leased: bool) -> Result<()> {
    let (schema, mark) = (projection::SCHEMA, projection::mark());
    conn.execute_batch(&format!("BEGIN IMMEDIATE; {schema} {mark} COMMIT;"))
        .map_err(sql)?;
    if leased {
        projection::catch_up_sorted(conn)?;
        projection::catch_up_text_stats(conn)?;
    }
    Ok(())
}

/// The statements that drop the projection's tables and make them again.
fn remade() -> String {
    let dropped = projection::TABLES.map(|t| format!("DROP TABLE IF EXISTS {t};"));
    let (schema, mark) = (projection::SCHEMA, projection::mark());
    format!("{} {schema} {mark}", dropped.concat())
}

/// Hold the projection in `dir` against a swap: a shared lock on the
/// lake's name file, which every handle onto `projection.db` takes before
/// it connects and keeps while it lives, and a swap takes exclusively. A
/// handle that opens while a swap holds it waits for the swap, and then
/// connects to the file the swap put in place. The name file is there in
/// every lake, so a reader's hold makes nothing.
fn hold(dir: &std::path::Path) -> Result<File> {
    let file = File::open(dir.join("lake")).map_err(|e| io_error(Doing::Open, Part::File, e))?;
    FileExt::lock_shared(&file).map_err(|e| io_error(Doing::Lock, Part::Projection, e))?;
    Ok(file)
}

impl SqliteLake {
    /// Where the log ends, as a release records it.
    fn ended(&self) -> Option<(u64, u64)> {
        lock(&self.log).end()
    }

    pub(crate) fn open(
        lake: LakeId,
        (dir, projection): (PathBuf, PathBuf),
        tuning: SqliteTuning,
        mode: OpenMode,
    ) -> Result<SqliteLake> {
        let create = mode == OpenMode::Create;
        // A log that is there is judged before anything is made beside
        // it, and a directory with no segment file holds no lake: only an
        // open to create makes anything in it.
        let log = if crate::log::kept(&dir)? {
            let log = Log::open(&dir, false)?;
            check_name(&dir, &lake, create)?;
            log
        } else if create {
            std::fs::create_dir_all(&dir).map_err(|e| io_error(Doing::Create, Part::File, e))?;
            check_name(&dir, &lake, create)?;
            Log::open(&dir, true)?
        } else {
            let (lake, schema) = (lake.to_string(), None);
            return Err(Error::unavailable(Situation::NoLake { lake, schema }));
        };
        let path = projection.join("projection.db");
        if mode != OpenMode::Read || path.is_file() {
            check_name(&projection, &lake, mode != OpenMode::Read)?;
        }
        let opened = hold(&dir)?;
        let no_projection = || {
            let lake = lake.to_string();
            Error::unavailable(Situation::NoProjection { lake })
        };
        // A handle opened read-only creates and changes nothing in the
        // directory: it needs the projection a writer made.
        let writer = match mode {
            OpenMode::Read if !path.is_file() => return Err(no_projection()),
            OpenMode::Read => None,
            OpenMode::Write | OpenMode::Create => {
                let conn = connect(&path, &tuning, true)?;
                // A projection is read only by the layout it was made
                // with; one that holds no table yet is made with this
                // build's. Nothing else is written before the lease is
                // taken ([`make`]): a holder inside a long
                // transaction would keep this open waiting on its lock,
                // and fail it as the storage's, where the lease's refusal
                // names the holder at once.
                if projection::made(&conn)? {
                    engines::layout(&lake, projection::layout(&conn)?, projection::LAYOUT)?;
                    // A projection past the log is made again under the writer's
                    // lock (a failure drops it with the connection); the store refolds.
                    if projection::past_log(&conn, &dir)? {
                        conn.execute_batch("BEGIN IMMEDIATE").map_err(sql)?;
                        if projection::past_log(&conn, &dir)? {
                            conn.execute_batch(&remade()).map_err(sql)?;
                        }
                        conn.execute_batch("COMMIT").map_err(sql)?;
                    }
                } else {
                    make(&conn, false)?;
                }
                Some(conn)
            }
            // Whatever layout made the projection, nothing is read from it
            // or made in it before `clear` makes it anew.
            OpenMode::Rebuild => Some(connect(&path, &tuning, true)?),
        };
        let reader = connect(&path, &tuning, false)?;
        // Between a maker's connect and its tables a reader finds no
        // table: no projection yet, as the moment before.
        if mode == OpenMode::Read && !projection::made(&reader)? {
            return Err(no_projection());
        }
        if mode != OpenMode::Rebuild {
            engines::layout(&lake, projection::layout(&reader)?, projection::LAYOUT)?;
        }
        Ok(SqliteLake {
            lease_file: LeaseFile::new(&dir),
            lake,
            mode,
            path,
            log: Mutex::new(log),
            held: Mutex::new(None),
            writer: Mutex::new(writer),
            readers: Arc::new(Pool::new(vec![reader], pool::per_core())),
            transaction: Mutex::new(None),
            heads: Mutex::new(None),
            dir: projection,
            tuning,
            building: Mutex::new(None),
            opened: Some(opened),
        })
    }

    /// A handle onto the scratch of the lake in `dir`: it reads the log as
    /// a reader does, and folds into the scratch, never the projection.
    /// A scratch unfit to keep is removed and made anew.
    pub(crate) fn open_scratch(
        lake: LakeId,
        (dir, projection): (PathBuf, PathBuf),
        tuning: SqliteTuning,
    ) -> Result<SqliteLake> {
        if !crate::log::kept(&dir)? {
            let (lake, schema) = (lake.to_string(), None);
            return Err(Error::unavailable(Situation::NoLake { lake, schema }));
        }
        let mut log = Log::open(&dir, false)?;
        check_name(&dir, &lake, false)?;
        check_name(&projection, &lake, true)?;
        let mut building = scratch::lock(&projection)?.ok_or_else(|| scratch::rebuilding(&lake))?;
        if building.fit(&lake, &mut log, false)?.is_none() {
            building.remove()?;
        }
        let path = building.path();
        let conn = connect(&path, &tuning, true)?;
        make(&conn, true)?;
        let reader = connect(&path, &tuning, false)?;
        Ok(SqliteLake {
            lease_file: LeaseFile::new(&dir),
            lake,
            mode: OpenMode::Read,
            path,
            log: Mutex::new(log),
            held: Mutex::new(None),
            writer: Mutex::new(Some(conn)),
            readers: Arc::new(Pool::new(vec![reader], pool::per_core())),
            transaction: Mutex::new(None),
            heads: Mutex::new(None),
            dir: projection,
            tuning,
            building: Mutex::new(Some(building)),
            opened: None,
        })
    }

    /// Close this handle's connections to its projection, so that its file
    /// can be replaced or removed, once the reads on them have ended; a
    /// read waits until the readers are opened again.
    fn disconnect(&self) {
        *lock(&self.transaction) = None;
        *lock(&self.heads) = None;
        drop(lock(&self.writer).take());
        self.readers.shut();
    }

    /// A reader connection of this handle's own, for one read.
    pub(crate) fn reader(&self) -> Result<Taken<'_, Connection>> {
        self.readers
            .take(|| connect(&self.path, &self.tuning, false))
    }

    /// Put the scratch in the projection's place, checked as
    /// [`LakeEngine::swap`] says. The swap takes the projection's hold
    /// ([`hold`]) exclusively, so no other handle of this engine has the
    /// file open when it is replaced, and none connects until it is in
    /// place. A process that takes no hold (a release before this one) is
    /// kept out as far as SQLite can: the projection is taken out of its
    /// write-ahead journal, which SQLite allows only to the one connection
    /// that has it open. The rename is one step of the directory, synced.
    fn swapping(&self, lease: &Lease) -> Result<Option<Position>> {
        let _held = self.check_lease(lease)?;
        let mut building =
            scratch::lock(&self.dir)?.ok_or_else(|| scratch::rebuilding(&self.lake))?;
        let no_scratch = || {
            Error::unavailable(Situation::NoScratch {
                lake: self.lake.to_string(),
            })
        };
        let mut log = lock(&self.log);
        log.refresh()?;
        let mark = building
            .fit(&self.lake, &mut log, false)?
            .ok_or_else(no_scratch)?;
        let tip = log.tip();
        drop(log);
        if Mark::of_tip(&self.lake, tip.as_ref()) != mark {
            return Err(Error::unavailable(Situation::ScratchBehind {
                lake: self.lake.to_string(),
                marked: mark.position.map(Position),
                tip: tip.map(|(p, _)| p),
            }));
        }
        building.settle(&self.lake)?;
        self.disconnect();
        let replaced = (|| {
            let opened = self.opened.as_ref().ok_or_else(|| self.read_only())?;
            match FileExt::try_lock(opened) {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => {
                    let lake = self.lake.to_string();
                    return Err(Error::unavailable(Situation::SwapBusy { lake }));
                }
                Err(TryLockError::Error(e)) => {
                    return Err(io_error(Doing::Lock, Part::Projection, e));
                }
            }
            let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let live = Connection::open_with_flags(&self.path, flags).map_err(sql)?;
            live.busy_timeout(Duration::ZERO).map_err(sql)?;
            let mode = live.query_row("PRAGMA journal_mode = DELETE", [], |r| {
                r.get::<_, String>(0)
            });
            if mode.ok().as_deref() != Some("delete")
                || live.execute_batch("BEGIN EXCLUSIVE").is_err()
            {
                let lake = self.lake.to_string();
                return Err(Error::unavailable(Situation::SwapBusy { lake }));
            }
            for end in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(self.dir.join(format!("projection.db{end}")));
            }
            std::fs::rename(building.path(), &self.path)
                .and_then(|()| crate::log::sync_dir(&self.dir))
                .map_err(|e| io_error(Doing::Rename, Part::Projection, e))?;
            drop(live);
            building.set(None)
        })();
        // The writer puts the file back in its write-ahead journal while the
        // hold is still exclusive: a handle that waits on the hold, a
        // writer's open the lease then refuses among them, would otherwise
        // change the journal or write beside it, and SQLite answers one of
        // two such connections busy without waiting (lakelands#1485).
        // Taking the hold exclusively may have given up the shared one,
        // whether it was taken or not: it is taken again, and the reads are
        // let in whether either failed or not.
        let back = connect(&self.path, &self.tuning, true).map(|c| *lock(&self.writer) = Some(c));
        let shared = self.opened.as_ref().map_or(Ok(()), |opened| {
            FileExt::lock_shared(opened).map_err(|e| io_error(Doing::Lock, Part::Projection, e))
        });
        self.readers.open();
        back?;
        shared?;
        replaced?;
        drop(building);
        projection::folded(&*self.reader()?)
    }

    /// Run `f` on the writer connection; a handle opened read-only has
    /// none, and writes nothing.
    fn write<R>(&self, f: impl FnOnce(&Connection) -> Result<R>) -> Result<R> {
        let writer = lock(&self.writer);
        match writer.as_ref() {
            Some(conn) => f(conn),
            None => Err(self.read_only()),
        }
    }

    /// The refusal of a write through a handle opened read-only.
    fn read_only(&self) -> Error {
        let (lake, leased_elsewhere) = (Some(self.lake.to_string()), false);
        Error::unavailable(Situation::ReadOnly {
            lake,
            leased_elsewhere,
        })
    }

    /// Refuses a write to the log through a handle opened read-only.
    fn writable(&self) -> Result<()> {
        match self.mode {
            OpenMode::Read => Err(self.read_only()),
            OpenMode::Write | OpenMode::Create | OpenMode::Rebuild => Ok(()),
        }
    }

    /// Refuses a handle opened read-only, and a lease that is not the one
    /// this handle holds, or whose fencing token the lease file no longer
    /// records: the lock can be lost without the process knowing, and the
    /// token is what says so.
    ///
    /// The answer is the lease this handle holds, locked: while the caller
    /// keeps it, this handle cannot give the lease up, so the check and
    /// what the caller then cuts and writes are one step. The lease
    /// file's lock, which the lease held keeps from `take_lease` to its
    /// release, lets no other handle take the lease meanwhile.
    fn check_lease(&self, lease: &Lease) -> Result<MutexGuard<'_, Option<Held>>> {
        self.writable()?;
        let mut held = lock(&self.held);
        // The fence is read through the file this handle holds locked: a
        // second handle is refused the read on Windows while the lock is
        // held. One that holds no lease reads the path, and is told the
        // lease is stale, unnamed, when that read is refused the same way.
        let (fence, holder) = match held.as_mut() {
            Some(h) => self.lease_file.recorded(h)?,
            None => self.lease_file.current()?,
        };
        if held.as_ref().is_some_and(|h| h.lease == *lease) && fence == lease.fence {
            return Ok(held);
        }
        Err(engines::lease_stale(lease.fence, holder, fence))
    }

    /// Run `write`, which adds imported events to the log and answers the
    /// last one's position and fence: refused unless the log holds nothing
    /// but imported events, and what it added is recorded in the lease
    /// file.
    fn importing<R>(
        &self,
        lease: &Lease,
        write: impl FnOnce(&mut Log) -> Result<(R, Option<(u64, u64)>)>,
    ) -> Result<R> {
        let mut held = self.check_lease(lease)?;
        let held = held.as_mut().ok_or_else(|| {
            let (fence, undone) = (None, None);
            Error::unavailable(Situation::LeaseNotHeld { fence, undone })
        })?;
        let mut log = lock(&self.log);
        log.refresh()?;
        if let Some((tip, _)) = log.tip()
            && self.lease_file.imported(held)? != Some(tip.0)
        {
            return Err(Error::invalid(Case::ImportIntoHeld { tip }));
        }
        let (answer, last) = write(&mut log)?;
        if let Some((position, fence)) = last {
            self.lease_file.record_import(held, position, fence)?;
        }
        Ok(answer)
    }

    /// The projection's storage in bytes: `projection.db` and its
    /// write-ahead journal.
    fn size(&self) -> Result<u64> {
        let wal = self.path.with_extension("db-wal");
        [&self.path, &wal]
            .into_iter()
            .try_fold(0, |sum, p| match std::fs::metadata(p) {
                Ok(m) => Ok(sum + m.len()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(sum),
                Err(e) => Err(io_error(Doing::Measure, Part::File, e)),
            })
    }

    /// Hold a put for the open transaction.
    fn stage(
        &self,
        position: Position,
        f: impl FnOnce(&Connection, &mut Transaction) -> Result<()>,
    ) -> Result<()> {
        let mut transaction = lock(&self.transaction);
        let t = transaction.as_mut().ok_or_else(engines::unstaged)?;
        t.latest = t.latest.max(Some(position));
        self.write(|conn| f(conn, t))
    }
}

/// The lake a directory holds is named in its `lake` file; a directory
/// opened under another name is refused.
fn check_name(dir: &std::path::Path, lake: &LakeId, create: bool) -> Result<()> {
    let path = dir.join("lake");
    match std::fs::read_to_string(&path) {
        Ok(name) if name.trim_end() == lake.as_str() => Ok(()),
        Ok(name) => {
            let (schema, held, lake) = (None, name.trim_end().to_owned(), Box::new(lake.clone()));
            Err(Error::invalid(Case::LakeOther { schema, held, lake }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && create => {
            let made = std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(&path, format!("{lake}\n")));
            made.map_err(|e| io_error(Doing::Write, Part::File, e))
        }
        Err(e) => Err(io_error(Doing::Read, Part::File, e)),
    }
}

impl Drop for SqliteLake {
    /// A handle that is dropped gives up the lease it holds, as a process
    /// that ends does, and a handle onto the scratch removes it unless it
    /// is marked built through the position it is folded through.
    fn drop(&mut self) {
        if let Some(held) = lock(&self.held).take() {
            let _ = self.lease_file.release(held, self.ended());
        }
        if let Some(mut building) = lock(&self.building).take() {
            self.disconnect();
            let log = self
                .log
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !matches!(building.fit(&self.lake, log, false), Ok(Some(_))) {
                let _ = building.remove();
            }
        }
    }
}

impl LakeEngine for SqliteLake {
    fn name(&self) -> &str {
        NAME
    }

    fn rebuild_rate(&self) -> u64 {
        REBUILD_RATE
    }

    fn lake(&self) -> &LakeId {
        &self.lake
    }

    fn take_lease(&self, holder: &str) -> Result<Lease> {
        self.writable()?;
        let mut held = lock(&self.held);
        if let Some(h) = held.as_mut() {
            // A renewal under the kept lock has nothing to recover.
            // A take for another holder is refused as held while this
            // handle's lease stands, and as stale once it was lost: the
            // handle still keeps the lock, and no other may take it until
            // it lets the lost lease go (lakelands#2170).
            if h.lease.holder != holder {
                let (fence, current) = self.lease_file.recorded(h)?;
                if fence != h.lease.fence {
                    return Err(engines::lease_stale(h.lease.fence, current, fence));
                }
                return Err(engines::lease_held(&h.lease.holder, h.lease.fence));
            }
            if self.lease_file.renew(h)? {
                lock(&self.log).opened = Some(h.lease.fence);
                return Ok(h.lease.clone());
            }
            let (fence, current) = self.lease_file.recorded(h)?;
            return Err(engines::lease_stale(h.lease.fence, current, fence));
        }
        // A writer's uncommitted tail is cut off before this one appends, its last
        // group written again unless a release flushed it; the token is past the log's.
        let mut log = lock(&self.log);
        let taken = self.lease_file.take(holder, || {
            log.recover()?;
            log.tip().map_or(Ok(0), |(at, _)| log.fence_at(at.0))
        })?;
        log.settle(taken.ended)?;
        log.sweep()?;
        // A scratch an earlier builder left unfit to swap in is removed by
        // the next writer once it holds the lease: an open the lease then
        // refuses never locks the scratch the holder is about to swap in
        // (lakelands#1485).
        scratch::sweep(&self.dir, &self.lake, &mut log)?;
        log.opened = Some(taken.lease.fence);
        drop(log);
        // The projection is brought to this build's under the lease, before
        // the holder folds; a rebuild's is cleared and made anew instead.
        // A handle whose lease was released has closed its writer; the
        // next holder connects it again.
        let mut writer = lock(&self.writer);
        if writer.is_none() {
            *writer = Some(connect(&self.path, &self.tuning, true)?);
        }
        drop(writer);
        if self.mode != OpenMode::Rebuild {
            self.write(|conn| make(conn, true))?;
        }
        let lease = taken.lease.clone();
        *held = Some(taken);
        Ok(lease)
    }

    fn release_lease(&self, lease: &Lease) -> Result<()> {
        let mut held = lock(&self.held);
        if held.as_ref().is_some_and(|h| h.lease == *lease) {
            // A session that appended nothing but its `lease_taken` owes the
            // disk nothing: no flush, no journal checkpoint, and its `owed`
            // mark stays, so a power cut that loses the event is found by
            // the next open (132). Any other close deletes the mark, truncates
            // the journal, not waiting for a reader's snapshot (the next
            // release or `compact` does it), and begins it again with one
            // page, its header and directory flushed now.
            let idle = lock(&self.log).lone();
            let ended = self.ended();
            let owed = ended.map_or("", |_| "DELETE FROM meta WHERE k = 'owed';");
            if !idle {
                let _ = self.write(|conn| {
                    conn.busy_timeout(Duration::ZERO).map_err(sql)?;
                    let truncated = truncate_journal(conn);
                    conn.busy_timeout(BUSY).map_err(sql)?;
                    conn.execute_batch(&format!("{owed} PRAGMA user_version = 0"))
                        .map_err(sql)?;
                    truncated
                });
            }
            // A closed lake writes nothing until a lease is taken again: its
            // writer's connection, and the cache it keeps, is let go.
            *lock(&self.transaction) = None;
            *lock(&self.heads) = None;
            drop(lock(&self.writer).take());
            self.lease_file
                .release(held.take().expect("checked above"), ended)?;
        }
        Ok(())
    }

    /// An open lake keeps one idle reader, so the next read connects to
    /// nothing; a closed one, whose writer is closed, keeps none.
    fn release_idle(&self, older_than: Duration) -> Result<usize> {
        let open = self.mode == OpenMode::Read || lock(&self.writer).is_some();
        let closed = self.readers.trim(older_than, usize::from(open));
        let mut released = Ok(());
        self.readers.each_idle(|conn| {
            if released.is_ok() {
                released = conn.release_memory();
            }
        });
        if let Some(conn) = lock(&self.writer).as_ref() {
            released = released.and_then(|()| conn.release_memory());
        }
        released.map_err(sql)?;
        Ok(closed)
    }

    fn lease_free(&self) -> Result<bool> {
        self.lease_file.free()
    }

    fn tip(&self) -> Result<Option<(Position, Digest)>> {
        let mut log = lock(&self.log);
        log.refresh()?;
        Ok(log.tip())
    }

    fn append(&self, lease: &Lease, events: &[CanonicalEvent]) -> Result<()> {
        let _held = self.check_lease(lease)?;
        lock(&self.log).append(Some(lease.fence), events)
    }

    fn import(&self, lease: &Lease, events: &[CanonicalEvent]) -> Result<()> {
        self.importing(lease, |log| {
            log.append(None, events)?;
            Ok(((), events.last().map(|e| (e.position.0, e.fence))))
        })
    }

    fn read(&self, from: Position, limit: u32) -> Result<Vec<CanonicalEvent>> {
        lock(&self.log).read(from, limit)
    }

    fn seal_segment(
        &self,
        lease: &Lease,
        imported: bool,
        first: &mut dyn FnMut(&SegmentDigest) -> Result<Vec<CanonicalEvent>>,
    ) -> Result<Option<SegmentDigest>> {
        if !imported {
            let _held = self.check_lease(lease)?;
            return lock(&self.log).seal(Some(lease.fence), first);
        }
        self.importing(lease, |log| {
            let mut last = None;
            let sealed = log.seal(None, &mut |sealed| {
                let events = first(sealed)?;
                last = events.last().map(|e| (e.position.0, e.fence));
                Ok(events)
            })?;
            Ok((sealed, last))
        })
    }

    fn segments(&self) -> Result<Vec<SegmentDigest>> {
        lock(&self.log).segments()
    }

    fn active_segment_bytes(&self) -> Option<u64> {
        lock(&self.log).active_raw()
    }

    fn projection(&self) -> &dyn ProjectionStore {
        self
    }

    fn view(&self, as_of: Option<Position>) -> Result<Box<dyn ProjectionView + '_>> {
        let folded = projection::folded(&*self.reader()?)?;
        let at = engines::view_at(as_of, folded)?;
        Ok(Box::new(SqliteView { lake: self, at }))
    }

    /// One read transaction holds the position and every list.
    fn ranked(&self, ty: &TypeName, asked: &Rankings, k: u32) -> Result<Ranked> {
        let conn = self.reader()?;
        conn.execute_batch("BEGIN").map_err(sql)?;
        let ranked = projection::folded(&conn).and_then(|position| {
            let mut lists = Vec::new();
            if asked.text.is_some() {
                lists.push(crate::view::lexical(&conn, ty, asked, k)?);
            }
            let decl = match &asked.seen {
                Some(_) if !asked.vectors.is_empty() => projection::type_at(&conn, ty, position)?,
                _ => None,
            };
            let seen = asked.seen.as_ref().map(|s| (s, decl.as_ref()));
            let at = position.map_or(0, |p| p.0 as i64);
            for (field, query) in &asked.vectors {
                let read = |keys: Vec<RecordKey>| {
                    let head = |key: RecordKey| {
                        let at = params![ty.as_str(), key.as_str(), at];
                        projection::records(&conn, crate::view::RECORD_AT, at)
                    };
                    Ok(keys
                        .into_iter()
                        .map(head)
                        .collect::<Result<Vec<_>>>()?
                        .concat())
                };
                let top = |m| nearest(&conn, ty, field, query, m);
                lists.push(engines::rank_seen(k, seen, top, read)?);
            }
            let judged = asked.seen.is_some();
            Ok(Ranked {
                position,
                lists,
                judged,
            })
        });
        let _ = conn.execute_batch("COMMIT");
        ranked
    }

    fn vectors(&self) -> Option<&dyn VectorIndex> {
        Some(self)
    }

    /// Checkpoints the scratch's journal into its file, then writes the
    /// mark: a mark that is there names a scratch whole through it.
    fn mark_built(&self) -> Result<Option<Position>> {
        let mut building = lock(&self.building);
        let Some(building) = building.as_mut() else {
            let lake = self.lake.to_string();
            return Err(Error::unavailable(Situation::NoScratch { lake }));
        };
        *lock(&self.transaction) = None;
        let folded = self.write(|conn| {
            abandon(conn)?;
            if !truncate_journal(conn)? {
                let lake = self.lake.to_string();
                return Err(Error::unavailable(Situation::Busy { lake }));
            }
            projection::folded(conn)
        })?;
        let at = match folded {
            Some(p) => {
                let at = lock(&self.log)
                    .read(p, 1)?
                    .pop()
                    .filter(|e| e.position == p);
                let tip = || lock(&self.log).tip().map(|(p, _)| p);
                let lake = self.lake.to_string();
                Some(at.ok_or_else(|| {
                    Error::unavailable(Situation::ScratchBehind {
                        lake,
                        marked: folded,
                        tip: tip(),
                    })
                })?)
            }
            None => None,
        };
        building.set(Some(&Mark::of(&self.lake, at.as_ref())))?;
        Ok(folded)
    }

    fn swap(&self, lease: &Lease) -> Result<Option<Position>> {
        self.swapping(lease)
    }

    /// Tries the projection's hold exclusively, as the swap takes it, and
    /// takes it shared again: false while another handle of this engine
    /// holds it. A process that takes no hold is not seen here; the swap
    /// still refuses it.
    fn may_swap(&self) -> Result<bool> {
        let Some(opened) = &self.opened else {
            return Ok(true);
        };
        let free = match FileExt::try_lock(opened) {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => false,
            Err(TryLockError::Error(e)) => return Err(io_error(Doing::Lock, Part::Projection, e)),
        };
        FileExt::lock_shared(opened).map_err(|e| io_error(Doing::Lock, Part::Projection, e))?;
        Ok(free)
    }
}

impl ProjectionStore for SqliteLake {
    /// Opens a transaction. Beginning while one is open abandons the open
    /// one, as a rollback would.
    fn begin(&self) -> Result<()> {
        let mut transaction = lock(&self.transaction);
        self.write(|conn| {
            abandon(conn)?;
            conn.execute_batch("BEGIN IMMEDIATE").map_err(sql)
        })?;
        *transaction = Some(Transaction::default());
        Ok(())
    }

    fn commit(&self, through: Position) -> Result<()> {
        let owed = lock(&self.log).owed == 2;
        let mut transaction = lock(&self.transaction);
        let t = transaction
            .take()
            .ok_or_else(|| Error::invalid(Case::CommitUnbegun))?;
        let kept = lock(&self.heads).take();
        let heads = self.write(|conn| {
            let folded = projection::folded(conn)?;
            if let Some(refused) = engines::commit_refusal(folded, t.latest, through) {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(refused);
            }
            let held = |(at, _): &(Position, _)| Some(*at) == folded;
            let mut heads = kept.filter(held).map(|(_, heads)| heads);
            if t.relook.any() {
                let read = || projection::head_declarations(conn);
                let (after, moved) = t.relook.heads(heads, read)?;
                projection::relook(conn, &after, moved.as_ref())?;
                heads = Some(after);
            }
            for (ty, at) in &t.redeclared {
                projection::index_older(conn, ty, *at)?;
            }
            projection::set_folded(conn, through, owed)?;
            projection::mark_sorted(conn, folded, through)?;
            projection::mark_text_stats(conn, folded, through)?;
            conn.execute_batch("COMMIT").map_err(sql)?;
            Ok(heads)
        })?;
        *lock(&self.heads) = heads.map(|heads| (through, heads));
        Ok(())
    }

    fn rollback(&self) {
        *lock(&self.transaction) = None;
        let _ = self.write(abandon);
    }

    fn folded_through(&self) -> Result<Option<Position>> {
        projection::folded(&*self.reader()?)
    }

    fn put_declaration(
        &self,
        declaration: &Declaration,
        version: u32,
        schema_hash: Option<&str>,
        at: Position,
    ) -> Result<()> {
        let d = Declared {
            declaration: declaration.clone(),
            version,
            schema_hash: schema_hash.map(str::to_owned),
            since: at,
        };
        self.stage(at, |conn, t| {
            t.kept.clear();
            t.relook.declared(&d.declaration);
            let redeclared = projection::put_declaration(conn, &d, &mut t.quiet)?;
            t.redeclared.extend(redeclared.map(|ty| (ty, at)));
            Ok(())
        })
    }

    fn put_record(&self, record: &StoredRecord) -> Result<()> {
        self.put_record_for(record, true)
    }

    fn put_record_for(&self, record: &StoredRecord, whole: bool) -> Result<()> {
        // A live `lookup_index.<type>` setting is built beside the writer:
        // the fold marks its fields, and the commit does not decide the
        // exact-text index again for it.
        let beside = !whole
            && !record.retired
            && lakelands_core::engines::lookup_index_type(record).is_some();
        self.stage(record.position, |conn, t| {
            if record.ty.as_str() == lakelands_api::seam::SETTING_TYPE {
                t.quiet = None;
            }
            if !beside {
                t.relook.record(record);
            }
            projection::put_record(conn, (&mut t.kept, &mut t.sharing), record, whole)
        })
    }

    fn end_head_only(&self, name: &TypeName, at: Position) -> Result<()> {
        engines::head_only(name)?;
        self.stage(at, |conn, _| {
            let gone = "DELETE FROM records WHERE ty = ?1; DELETE FROM keys WHERE ty = ?1";
            for statement in gone.split("; ") {
                conn.execute(statement, [name.as_str()]).map_err(sql)?;
            }
            Ok(())
        })
    }

    fn put_order(&self, name: &TypeName, key: &RecordKey, entry: Option<&[u8]>) -> Result<()> {
        self.stage(Position::GENESIS, |conn, _| {
            projection::put_order(conn, name, key, entry)
        })
    }

    fn end_order(&self, name: &TypeName) -> Result<()> {
        self.stage(Position::GENESIS, |conn, _| {
            projection::end_order(conn, name)
        })
    }

    fn drop_states(&self, of: StatesOf<'_>) -> Result<()> {
        self.stage(Position::GENESIS, |conn, t| match of {
            StatesOf::Record(ty, key) => projection::drop_record(conn, ty, key),
            StatesOf::Superseded(ty, key) => projection::drop_superseded(conn, ty, key),
            StatesOf::Output(seam, input) => projection::drop_output(conn, seam, &input.0),
            // A row the write kept may go: its later states count afresh.
            StatesOf::Bases(ids, past) => {
                t.sharing = engines::Sharing::default();
                projection::drop_bases(conn, ids, past)
            }
        })
    }

    fn states(
        &self,
        ty: &TypeName,
        key: &RecordKey,
        after: Option<Position>,
        through: Position,
        limit: u32,
    ) -> Result<Vec<StoredRecord>> {
        let after = after.map_or(-1, |p| p.0 as i64);
        self.write(|conn| {
            projection::records(
                conn,
                "SELECT r.ty, k.key, r.since, r.state FROM keys k CROSS JOIN records r \
                 ON r.ty = k.ty AND r.id = k.id WHERE k.ty = ?1 AND k.key = ?2 \
                 AND r.since > ?3 AND r.since <= ?4 ORDER BY r.since LIMIT ?5",
                params![ty.as_str(), key.as_str(), after, through.0 as i64, limit],
            )
        })
    }

    fn put_thinned_act(&self, act: &ThinnedAct, at: Position) -> Result<()> {
        self.stage(at, |conn, _| {
            projection::run(
                conn,
                "INSERT INTO thinned_types (ty, \"by\", \"before\", at, through, gone) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT (ty, \"by\", \"before\") DO UPDATE SET \
                 through = excluded.through, gone = excluded.gone",
                params![
                    act.ty.as_str(),
                    act.by.as_str(),
                    act.before.0,
                    at.0 as i64,
                    act.through.0 as i64,
                    act.gone as i64,
                ],
            )
        })
    }

    fn put_thinned(
        &self,
        ty: &TypeName,
        key: &RecordKey,
        before: Timestamp,
        at: Position,
    ) -> Result<()> {
        self.stage(at, |conn, _| {
            projection::run(
                conn,
                "INSERT INTO thinned (ty, key, \"before\", at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (ty, key) DO NOTHING",
                params![ty.as_str(), key.as_str(), before.0, at.0 as i64],
            )
        })
    }

    fn put_proposal(&self, proposal: &Proposal, at: Position) -> Result<()> {
        let state = serde_json::to_string(proposal).expect("a proposal serialises");
        self.stage(at, |conn, _| {
            PROPOSALS
                .put(conn, &[&proposal.id.as_str()], at, &state)
                .map(drop)
        })
    }

    fn put_quarantined(&self, row: &Quarantined, at: Position) -> Result<()> {
        let state = serde_json::to_string(row).expect("a quarantined record serialises");
        let (source, delivery) = (row.id.source.as_str(), row.id.delivery.as_str());
        let ix = row.id.index as i64;
        self.stage(at, |conn, _| {
            QUARANTINED
                .put(conn, &[&source, &delivery, &ix], at, &state)
                .map(drop)
        })
    }

    fn put_membership(
        &self,
        set: &str,
        ty: &TypeName,
        key: &RecordKey,
        member: bool,
        at: Position,
    ) -> Result<()> {
        self.stage(at, |conn, _| {
            MEMBERS
                .put(conn, &[&set, &ty.as_str(), &key.as_str()], at, &member)
                .map(drop)
        })
    }

    fn put_output(&self, seam: &str, input: &Digest, output: &Value, at: Position) -> Result<()> {
        // An embedding is kept as the bytes of its `f32`s, as a vector is
        // (lakelands#2137); anything else, and a state, as JSON.
        let blob = seam
            .starts_with("embed:")
            .then(|| vector_blob(output))
            .flatten();
        let state = match blob {
            Some(_) => String::new(),
            None => serde_json::to_string(output).expect("a value serialises"),
        };
        self.stage(at, |conn, _| {
            let columns: [(&str, &dyn rusqlite::ToSql); 2] = [("state", &state), ("data", &blob)];
            OUTPUTS
                .put_row(conn, &[&seam, &input.0.as_str()], at, &columns)
                .map(drop)
        })
    }

    fn mark_applied(&self, applied: &Applied) -> Result<()> {
        let at = applied.at.0 as i64;
        self.stage(applied.at, |conn, _| {
            if applied.id.of_form() {
                let insert = "INSERT OR IGNORE INTO applied (id, at) VALUES (unhex(?1), ?2)";
                projection::run(conn, insert, params![applied.id.0, at])?;
            }
            let mut route = conn
                .prepare_cached(
                    "INSERT INTO routes (at, kind, ty, key, source) VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(sql)?;
            let kind = engines::kind_code(applied.kind).expect("a kind the format lists");
            let source = applied.source.as_ref().map(SourceId::as_str);
            let source = source.map(|s| projection::name_id(conn, s)).transpose()?;
            for a in &applied.about {
                let ty = a.ty.as_ref().map(|t| projection::name_id(conn, t.as_str()));
                let named = a.ty.as_ref().map_or("", TypeName::as_str);
                let key =
                    (a.key.as_ref()).map(|k| projection::make_key_id(conn, named, k.as_str()));
                let key = key.transpose()?.map(|(id, _)| id);
                route
                    .execute(params![at, kind, ty.transpose()?, key, source])
                    .map_err(sql)?;
            }
            Ok(())
        })
    }

    /// Drops the projection, its kept history and the vector index, and
    /// makes the projection's tables again at this build's layout, marked
    /// with it; the log and the lease stay. An open transaction is
    /// abandoned.
    fn clear(&self) -> Result<()> {
        *lock(&self.transaction) = None;
        self.write(|conn| {
            abandon(conn)?;
            let remade = remade();
            conn.execute_batch(&format!("BEGIN IMMEDIATE; {remade} COMMIT;"))
                .map_err(sql)
        })
    }

    /// [`Compact::Whole`] truncates the write-ahead journal, rewrites
    /// `projection.db` without its free pages (`VACUUM`), and truncates the
    /// journal again. [`Compact::Journal`] truncates the journal alone, and
    /// [`Compact::Pages`] gives back at most its bytes of free pages
    /// (`incremental_vacuum`, which the file's `auto_vacuum` allows), the
    /// journal truncated after the last; each says whether free pages are
    /// left. [`Compact::Beside`] needs the
    /// writer's lock, so it does nothing. The log is not touched. `VACUUM`
    /// is one transaction: when it fails, the projection is as it was.
    fn compact_step(&self, how: Compact) -> Result<Reclaimed> {
        if how == Compact::Beside {
            return Ok(Reclaimed::nothing());
        }
        let transaction = lock(&self.transaction);
        if transaction.is_some() {
            return Err(Error::invalid(Case::CompactInTransaction));
        }
        let busy = || {
            let lake = self.lake.to_string();
            Error::unavailable(Situation::Busy { lake })
        };
        self.write(|conn| {
            // A transaction a failed commit left open is abandoned, as
            // `begin` and `clear` abandon it.
            abandon(conn)?;
            let before = self.size()?;
            let free = || -> Result<i64> {
                (conn.query_row("PRAGMA freelist_count", [], |r| r.get(0))).map_err(sql)
            };
            let was = free()?;
            let mut cold = None;
            match how {
                Compact::Outputs(n) => cold = Some(cool(self, conn, n)?),
                Compact::Pages(bytes) => {
                    let size: i64 =
                        (conn.query_row("PRAGMA page_size", [], |r| r.get(0))).map_err(sql)?;
                    let pages = (bytes / u64::try_from(size).unwrap_or(1).max(1)).max(1);
                    let vacuum = format!("PRAGMA incremental_vacuum({pages})");
                    conn.execute_batch(&vacuum).map_err(sql)?;
                }
                _ if !truncate_journal(conn)? => return Err(busy()),
                Compact::Whole => {
                    conn.execute_batch("VACUUM").map_err(|e| {
                        let detail = Detail::scrubbed(crate::told(&e));
                        let lake = self.lake.to_string();
                        Error::unavailable(Situation::CompactFailed { lake, detail })
                    })?;
                    // The rewrite is committed. A reader that holds a
                    // snapshot now keeps the journal from being truncated,
                    // and the journal still holds the pages the rewrite
                    // freed: the compact answers busy, so what is owed of it
                    // (058) stays owed, and the next one truncates. No
                    // answer has changed.
                    if !truncate_journal(conn)? {
                        return Err(busy());
                    }
                }
                _ => {}
            }
            // A file made without incremental vacuum, before it was the
            // default or by a rebuild in place, keeps its free pages under
            // `incremental_vacuum`: a pages step that gave none back is the
            // last, or the act's turns would never end.
            let left = free()?;
            let more = cold.unwrap_or(left > 0 && (how == Compact::Journal || left < was));
            // The pages given back went through the journal: the last step
            // truncates it again, unless a reader holds it, so `after` is
            // the file without them.
            if matches!(how, Compact::Pages(_)) && !more {
                truncate_journal(conn)?;
            }
            Ok(Reclaimed {
                before: Some(before),
                after: Some(self.size()?),
                more,
            })
        })
    }

    /// One step of a chosen order index, in a transaction of its own
    /// (`projection::choose_order`), outside the fold's.
    fn choose_order(&self, ty: &TypeName, step: &Choose) -> Result<Option<RecordKey>> {
        let transaction = lock(&self.transaction);
        if transaction.is_some() {
            return Err(Error::invalid(Case::CompactInTransaction));
        }
        self.write(|conn| {
            abandon(conn)?;
            projection::choose_order(conn, ty, step)
        })
    }

    fn look_index(&self, ty: &TypeName, step: &Look) -> Result<Option<RecordKey>> {
        let transaction = lock(&self.transaction);
        if transaction.is_some() {
            return Err(Error::invalid(Case::CompactInTransaction));
        }
        self.write(|conn| {
            abandon(conn)?;
            projection::look_index(conn, ty, step)
        })
    }
}

/// Roll back the transaction `conn` holds open, if any.
fn abandon(conn: &Connection) -> Result<()> {
    if !conn.is_autocommit() {
        conn.execute_batch("ROLLBACK").map_err(sql)?;
    }
    Ok(())
}

/// Checkpoint the write-ahead journal into `projection.db` and truncate
/// it; `false` when a reader holding a snapshot past the busy timeout kept
/// it from being truncated. Either way no answer has changed.
fn truncate_journal(conn: &Connection) -> Result<bool> {
    let busy: i64 = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .map_err(sql)?;
    Ok(busy == 0)
}

/// The `k` vectors of one field nearest to `query`, read through `conn`,
/// by brute force with the one cosine every engine uses
/// (`lakelands_api::query::cosine`), so its answers are those of every
/// other engine to the last bit. It steps through every vector of the
/// field and keeps only the best `k` (`lakelands_core::engines::TopK`), so
/// its cost grows linearly with them and what it holds does not: the
/// ceiling `docs/seams.md` states.
fn nearest(
    conn: &Connection,
    ty: &TypeName,
    field: &str,
    query: &[f32],
    k: u32,
) -> Result<Vec<(RecordKey, f64)>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT key, single, data FROM vectors WHERE ty = ?1 AND field = ?2 \
             AND until IS NULL ORDER BY key",
        )
        .map_err(sql)?;
    let rows = stmt
        .query_map(params![ty.as_str(), field], |r| {
            let e = engines::Elements::new(r.get(1)?, r.get(2)?);
            Ok((r.get::<_, String>(0)?, e))
        })
        .map_err(sql)?;
    let mut top = lakelands_core::engines::TopK::new(k);
    for row in rows {
        let (key, e) = row.map_err(sql)?;
        let v = e.ranked();
        if v.len() != query.len() {
            return Err(engines::dimensions(query.len(), v.len(), ty, field));
        }
        top.push(
            &RecordKey::from(key),
            lakelands_api::query::cosine(query, &v),
        );
    }
    Ok(top.into_ranked())
}

/// The vector index's write side and its size: the rows the records'
/// states hold in force, each field's ranked together, in the fold's
/// transaction. The state's row holds a vector the fold puts already; one
/// put or removed after it holds over the state's until the record's next
/// state.
impl VectorIndex for SqliteLake {
    fn put(&self, ty: &TypeName, key: &RecordKey, field: &str, vector: &[f32]) -> Result<()> {
        self.write(|conn| projection::put_vector(conn, (ty.as_str(), key.as_str(), field), vector))
    }

    fn remove(&self, ty: &TypeName, key: &RecordKey, field: &str) -> Result<()> {
        self.write(|conn| projection::remove_vector(conn, (ty.as_str(), key.as_str(), field)))
    }

    fn count(&self, ty: &TypeName, field: &str) -> Result<u64> {
        self.reader()?
            .prepare_cached(
                "SELECT count(*) FROM vectors WHERE ty = ?1 AND field = ?2 AND until IS NULL",
            )
            .and_then(|mut s| s.query_row(params![ty.as_str(), field], |r| r.get::<_, i64>(0)))
            .map(|n| n as u64)
            .map_err(sql)
    }
}

/// One step of [`Compact::Outputs`]: the value of at most `n` outputs
/// of an embedding that no head vector came from goes, each read back
/// from the log first. An output the log holds only sealed stays as it
/// is, marked so that no later step reads it again. Answers whether
/// more may go.
fn cool(lake: &SqliteLake, conn: &Connection, n: u32) -> Result<bool> {
    use lakelands_api::error::{Flaw, Part, damaged};
    use lakelands_core::log::{OUTPUT_IN_LOG, OUTPUT_PINNED, output_held};
    let mut log = lock(&lake.log);
    let mut dropped = 0;
    while dropped < n {
        let mut stmt = conn
            .prepare_cached(
                "SELECT seam, input, since FROM outputs o WHERE state = ?2 \
                 AND data IS NOT NULL AND NOT EXISTS (SELECT 1 FROM vectors v \
                 WHERE v.out = o.since AND v.until IS NULL) ORDER BY since LIMIT ?1",
            )
            .map_err(sql)?;
        let rows = stmt.query_map(params![n - dropped, OUTPUT_IN_LOG], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        });
        let rows: Vec<_> = rows.and_then(Iterator::collect).map_err(sql)?;
        if rows.is_empty() {
            break;
        }
        for (seam, input, since) in rows {
            let at = Position(since as u64);
            let events = log.read(at, 1)?;
            let Some(event) = events.iter().find(|e| e.position == at) else {
                return Err(damaged(Part::Log, Some(at), Flaw::NoEvent { position: at }));
            };
            let held = output_held(event)
                .map_err(|flaw| damaged(Part::Log, Some(at), flaw))?
                .is_some();
            // A pinned row keeps its bytes: its state is no longer `OUTPUT_IN_LOG`.
            let (set, mark) = match held {
                true => ("data = NULL", OUTPUT_IN_LOG),
                false => ("state = ?4", OUTPUT_PINNED),
            };
            let q =
                format!("UPDATE outputs SET {set} WHERE seam = ?1 AND input = ?2 AND since = ?3");
            let mut st = conn.prepare_cached(&q).map_err(sql)?;
            match held {
                true => st.execute(params![seam, input, since]),
                false => st.execute(params![seam, input, since, mark]),
            }
            .map_err(sql)?;
            dropped += u32::from(held);
        }
    }
    Ok(dropped == n && n > 0)
}
