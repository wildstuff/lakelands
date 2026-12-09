//! The file keyring: the key store Lakelands ships, for one machine and
//! for tests (`docs/decisions/058-a-source-may-be-forgotten.md`). A host's
//! own KMS plugs in through the same trait, [`KeyStore`].
//!
//! One SQLite file per lake, `<lake>.keys.db`, in a directory the operator
//! names and keeps outside every lake directory: a key in the lake could
//! not be destroyed. A row holds one key: its source, its id, whether it
//! is a version of the source's keys or the key of a delivery sealed apart
//! (065), its 32 bytes, and when it was made, as UTC text, for the
//! operator who looks at the file; a key moved from JSON, which never said
//! when it was made, says nothing. The order of a source's versions is the
//! order of their rows. Nothing a selection reads is kept here: no
//! delivery id, no time a record was seen, no position, no value of a
//! record. The log says what an act takes; a second record of it beside
//! the keys could disagree with it once a keyring is restored, and a
//! delivery id is often a person's. A destroyed source is a row of its own and holds no key,
//! so it is never given one again; a destroyed version goes with every
//! older one. Rows are found by source and id, so making, reading or
//! destroying one key costs the same however many the file holds, and
//! each change is one transaction: the keys of a window are one commit
//! whatever their count (087).
//!
//! The connection deletes with `secure_delete` on, so the pages that held
//! a destroyed key are overwritten in the file, and journals into a
//! rollback journal, not a WAL, so no page that held a key waits in a WAL
//! for a checkpoint; the journal holds a change's former pages until its
//! commit removes it. Removing a file frees its blocks and does not
//! overwrite them, and on an SSD or a copy-on-write file system an
//! overwrite may land on other blocks than the ones it replaces: no file
//! keyring promises more than that its file no longer holds the key.
//! SQLite's own locks keep two processes apart (a `serve` and a CLI on one
//! lake); a mutex keeps one process's calls apart on its connections. The
//! directory it makes, and the file and its journal, are their owner's
//! alone. A backup of the directory restores what it held: only the
//! operator can keep backups honest.
//!
//! A keyring of an earlier release kept a lake's keys in one JSON file,
//! `<lake>.keys.json`, read and written whole. The first use of a lake that
//! has one moves it: its keys are written into the database in the same
//! transaction that lays the database out, and the JSON file is removed
//! only after that commit. A process stopped before the commit leaves a
//! database that is not laid out, which the next use moves into again; a
//! database laid out stands, and a JSON file beside it is removed unread,
//! since it may hold a key destroyed since. Nothing here writes JSON: the
//! reader of it is kept for that move and for restoring a copy an earlier
//! release wrote.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use lakelands_api::error::{Case, Detail, Doing, Flaw, Part, Situation};
use lakelands_api::id::KeyId;
use lakelands_api::seam::{DataKey, KeyStore};
use lakelands_api::{Error, LakeId, Result, SourceId};
use ring::rand::SecureRandom as _;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, TransactionBehavior, params};
use serde::Deserialize;
use zeroize::{Zeroize as _, Zeroizing};

/// The layout of a keyring's database, its format version, kept as its
/// `user_version`; 0 is a database not laid out yet. A later change of the
/// file raises it, and a release refuses a layout it does not know, a newer
/// one above all, rather than read it. Neither it nor a key's time of
/// making is asked through [`KeyStore`].
const LAYOUT: i64 = 1;

/// The layout, set in the transaction that fills it, so a database laid out
/// holds every key it was moved or restored with. `n`, the row id, grows
/// with each key made, which orders a source's versions.
const SCHEMA: &str = "
    CREATE TABLE keys (
        n INTEGER PRIMARY KEY,
        source TEXT NOT NULL,
        id TEXT NOT NULL,
        apart INTEGER NOT NULL,
        key BLOB NOT NULL,
        made TEXT
    );
    CREATE UNIQUE INDEX keys_by_id ON keys (source, id);
    CREATE INDEX keys_by_kind ON keys (source, apart);
    CREATE TABLE destroyed (source TEXT PRIMARY KEY) WITHOUT ROWID;
    PRAGMA user_version = 1;
";

/// How long a call waits for another process's transaction on the file.
const BUSY: Duration = Duration::from_secs(30);

/// A key store over files in one directory.
pub struct FileKeyring {
    dir: PathBuf,
    /// Each lake's connection, opened at its first use; held across each
    /// call, so two calls of one process do not interleave.
    open: Mutex<HashMap<LakeId, Connection>>,
}

/// Every key a keyring holds for one lake, and its destroyed sources:
/// what a move or a restore writes into a database not laid out yet.
#[derive(Default)]
struct Held {
    /// Oldest first, as the rows are written.
    keys: Vec<Kept>,
    destroyed: Vec<SourceId>,
}

struct Kept {
    source: SourceId,
    id: KeyId,
    apart: bool,
    key: Zeroizing<[u8; 32]>,
    /// When it was made, as the database says it; `None` for a key moved
    /// from JSON.
    made: Option<String>,
}

/// The JSON file of an earlier release, read and never written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ring {
    sources: BTreeMap<SourceId, Versions>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Versions {
    /// Each version's id and key, oldest first; empty once destroyed.
    keys: Vec<(KeyId, String)>,
    /// Each key of a delivery sealed apart, by id, outside the versions.
    #[serde(default)]
    apart: Vec<(KeyId, String)>,
    #[serde(default)]
    destroyed: bool,
}

/// A file's keys are wiped from memory once read.
impl Drop for Versions {
    fn drop(&mut self) {
        for (_, key) in self.keys.iter_mut().chain(&mut self.apart) {
            key.zeroize();
        }
    }
}

impl FileKeyring {
    /// The keyring of the files in `dir`, made at the first key.
    pub fn new(dir: impl Into<PathBuf>) -> FileKeyring {
        let (dir, open) = (dir.into(), Mutex::new(HashMap::new()));
        FileKeyring { dir, open }
    }

    /// Answer `f` over `lake`'s connection, opened (and moved from JSON)
    /// at the first use; `None`, and nothing made, where the keyring holds
    /// nothing for the lake and `make` is false.
    fn with<T>(
        &self,
        lake: &LakeId,
        make: bool,
        f: impl FnOnce(&mut Connection) -> Result<T>,
    ) -> Result<Option<T>> {
        let mut open = lakelands_core::lock(&self.open);
        if !open.contains_key(lake) {
            let json = json_path(&self.dir, lake);
            let moving = json.exists();
            if !make && !moving && !db_path(&self.dir, lake).exists() {
                return Ok(None);
            }
            let read = || moving.then(|| read_json(&json)).transpose();
            let (conn, _) = self.connect(lake, read)?;
            if moving {
                // Moved now, or by another process, or a stale copy beside
                // a database laid out: the database stands either way.
                match fs::remove_file(&json) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                        return Err(lakelands_core::io_failed(Doing::Write, Part::File, &e));
                    }
                    _ => sync_dir(&self.dir)?,
                }
            }
            open.insert(lake.clone(), conn);
        }
        let conn = open.get_mut(lake).expect("opened above");
        f(conn).map(Some)
    }

    /// Open `lake`'s database, making it where absent, and lay it out
    /// filled with what `seed` answers where it is not laid out yet, in one
    /// transaction. Answers whether this call laid it out.
    fn connect(
        &self,
        lake: &LakeId,
        seed: impl FnOnce() -> Result<Option<Held>>,
    ) -> Result<(Connection, bool)> {
        let mut conn = open_file(&self.dir, &db_path(&self.dir, lake))?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| sql(Doing::Open, &e))?;
        let layout: i64 = tx
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(|e| sql(Doing::Open, &e))?;
        let laid = match layout {
            0 => {
                tx.execute_batch(SCHEMA)
                    .map_err(|e| sql(Doing::Write, &e))?;
                if let Some(held) = seed()? {
                    fill(&tx, &held)?;
                }
                true
            }
            LAYOUT => false,
            _ => {
                return Err(failed(
                    Doing::Open,
                    Detail::scrubbed(not_this_layout(layout)),
                ));
            }
        };
        tx.commit().map_err(|e| sql(Doing::Write, &e))?;
        Ok((conn, laid))
    }

    /// Whether this keyring holds a file for `lake`: its database, laid
    /// out, or the JSON file a first use moves. A file that does not open
    /// as this layout is not held: it is refused in words and left.
    fn holds(&self, lake: &LakeId) -> Result<bool> {
        let db = db_path(&self.dir, lake);
        if db.exists() {
            // Opened to write, so a journal left hot is rolled back first.
            let conn = open_file(&self.dir, &db)?;
            let layout: i64 = conn
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .map_err(|e| sql(Doing::Open, &e))?;
            match layout {
                0 => {}
                LAYOUT => return Ok(true),
                _ => {
                    let why = Detail::scrubbed(not_this_layout(layout));
                    return Err(failed(Doing::Open, why));
                }
            }
        }
        Ok(json_path(&self.dir, lake).exists())
    }

    /// Copy `lake`'s database into `dir`, a consistent copy taken in one
    /// read, readable by its owner alone, and answer the file written;
    /// `None`, and nothing written, where this keyring holds no file for
    /// the lake. A copy an earlier release wrote there as JSON is removed:
    /// this one replaces it. `dir` is kept apart from the lake's backup: a
    /// backup that holds both holds what forgetting destroys
    /// (`docs/decisions/077-a-backup-is-an-export-that-grows.md`).
    ///
    /// `dir` is kept apart from this keyring's own directory: writing the
    /// copy there renames it over the live database, and the open
    /// connection stays cached on the replaced inode, so the next write
    /// (a running `serve`'s) fails until a restart. A `dir` that
    /// canonicalises to this keyring's is refused in words.
    pub fn back_up(&self, lake: &LakeId, dir: &Path) -> Result<Option<PathBuf>> {
        let (live, there) = (fs::canonicalize(&self.dir).ok(), fs::canonicalize(dir).ok());
        if live.is_some() && live == there {
            return Err(failed(
                Doing::Write,
                Detail::scrubbed(
                    "the copy's directory is the keyring's own: the copy would replace the live \
                     database under its open connection, a running serve's next write would fail, \
                     and reopening here would not save that one; keep it apart",
                ),
            ));
        }
        let (to, next) = (db_path(dir, lake), dir.join(format!("{lake}.keys.db.next")));
        let copied = self.with(lake, false, |conn| {
            let fresh = make_dir(dir).and_then(|()| match fs::remove_file(&next) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => own_file(&next),
            });
            fresh.map_err(|e| lakelands_core::io_failed(Doing::Write, Part::File, &e))?;
            let Some(into) = next.to_str() else {
                let not_utf8 = std::io::ErrorKind::InvalidInput.into();
                return Err(failed(Doing::Write, Detail::io(&not_utf8)));
            };
            conn.execute("VACUUM INTO ?1", [into])
                .map_err(|e| sql(Doing::Write, &e))?;
            let placed = (|| {
                fs::File::open(&next)?.sync_all()?;
                fs::rename(&next, &to)?;
                match fs::remove_file(json_path(dir, lake)) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
                fs::File::open(dir)?.sync_all()
            })();
            placed.map_err(|e| lakelands_core::io_failed(Doing::Write, Part::File, &e))
        })?;
        Ok(copied.map(|()| to))
    }

    /// Remove `lake`'s database, which [`Self::restore`] put back for an
    /// import that was then refused, and the journals beside it.
    pub fn unrestore(&self, lake: &LakeId) -> Result<()> {
        let mut open = lakelands_core::lock(&self.open);
        drop(open.remove(lake));
        // The journals go first: one outliving its database would be read
        // beside the next file of that name.
        for journal in ["-journal", "-wal", "-shm"] {
            match fs::remove_file(self.dir.join(format!("{lake}.keys.db{journal}"))) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(failed(Doing::Write, Detail::io(&e)));
                }
                _ => {}
            }
        }
        let path = db_path(&self.dir, lake);
        fs::remove_file(path).map_err(|e| failed(Doing::Write, Detail::io(&e)))?;
        sync_dir(&self.dir)
    }

    /// Put `lake`'s keys back from the copy in `dir` (the database
    /// [`Self::back_up`] writes, or the JSON file an earlier release
    /// wrote), into a database of this keyring's, only where this keyring
    /// holds no file: its own file holds destroys an older copy may not.
    /// `false`, and nothing written, where it holds one. A copy that does
    /// not read as a keyring is refused as damaged.
    pub fn restore(&self, lake: &LakeId, dir: &Path) -> Result<bool> {
        let mut open = lakelands_core::lock(&self.open);
        if self.holds(lake)? {
            return Ok(false);
        }
        let (db, json) = (db_path(dir, lake), json_path(dir, lake));
        let held = match db.exists() {
            true => read_db(&db)?,
            // A copy that is not there restores nothing, rather than no keys.
            false => parse_json(&read_bytes(&json)?).map_err(damaged_copy)?,
        };
        let (conn, laid) = self.connect(lake, || Ok(Some(held)))?;
        open.insert(lake.clone(), conn);
        Ok(laid)
    }

    /// Make a key of each of `sources`, a version or one apart, as `apart`
    /// says, in one transaction.
    fn made(
        &self,
        lake: &LakeId,
        sources: &[SourceId],
        apart: bool,
    ) -> Result<Vec<(KeyId, DataKey)>> {
        let random = ring::rand::SystemRandom::new();
        let mut made = Vec::with_capacity(sources.len());
        for _ in sources {
            // A key's id is random too, so a keyring that lost its file
            // never gives a new key the id of one it lost.
            let (mut key, mut id) = (Zeroizing::new([0u8; 32]), [0u8; 16]);
            let filled = random.fill(&mut *key).and_then(|()| random.fill(&mut id));
            let io = || failed(Doing::Create, Detail::io(&std::io::ErrorKind::Other.into()));
            filled.map_err(|_| io())?;
            made.push((KeyId::from(lakelands_api::canonical::hex(&id)), key));
        }
        let made = self.with(lake, true, |conn| {
            let tx = immediate(conn)?;
            for source in sources {
                if is_destroyed(&tx, source)? {
                    let source = source.clone();
                    return Err(Error::invalid(Case::KeyDestroyed { source }));
                }
            }
            {
                let mut insert = tx
                    .prepare_cached(
                        "INSERT INTO keys (source, id, apart, key, made) \
                         VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                    )
                    .map_err(|e| sql(Doing::Create, &e))?;
                for (source, (id, key)) in sources.iter().zip(&made) {
                    let row = params![source.as_str(), id.as_str(), apart, &key[..]];
                    insert.execute(row).map_err(|e| sql(Doing::Create, &e))?;
                }
            }
            tx.commit().map_err(|e| sql(Doing::Create, &e))?;
            let of = |(id, key): &(KeyId, Zeroizing<[u8; 32]>)| (id.clone(), DataKey(**key));
            Ok(made.iter().map(of).collect())
        })?;
        Ok(made.expect("a keyring asked to make one is opened"))
    }
}

/// `lake`'s database in `dir`.
fn db_path(dir: &Path, lake: &LakeId) -> PathBuf {
    dir.join(format!("{lake}.keys.db"))
}

/// `lake`'s JSON file in `dir`, as an earlier release wrote it.
fn json_path(dir: &Path, lake: &LakeId) -> PathBuf {
    dir.join(format!("{lake}.keys.json"))
}

/// Make `dir`, its owner's alone, where it is not there.
fn make_dir(dir: &Path) -> std::io::Result<()> {
    let mut make = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(make.recursive(true), 0o700);
    make.recursive(true).create(dir)
}

/// Make the file at `path` where absent, its owner's alone either way.
fn own_file(path: &Path) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    drop(file);
    Ok(())
}

fn sync_dir(dir: &Path) -> Result<()> {
    let synced = fs::File::open(dir).and_then(|d| d.sync_all());
    synced.map_err(|e| lakelands_core::io_failed(Doing::Write, Part::File, &e))
}

/// Open the database at `path`, making it and `dir` where absent, set up
/// as the module doc says. SQLite makes the journal with the file's own
/// permissions.
fn open_file(dir: &Path, path: &Path) -> Result<Connection> {
    let made = !path.exists();
    let file = make_dir(dir).and_then(|()| own_file(path));
    file.map_err(|e| lakelands_core::io_failed(Doing::Write, Part::File, &e))?;
    if made {
        sync_dir(dir)?;
    }
    let conn = Connection::open(path).map_err(|e| sql(Doing::Open, &e))?;
    conn.busy_timeout(BUSY).map_err(|e| sql(Doing::Open, &e))?;
    conn.execute_batch(
        "PRAGMA secure_delete = ON;
         PRAGMA journal_mode = DELETE;
         PRAGMA synchronous = FULL;",
    )
    .map_err(|e| sql(Doing::Open, &e))?;
    Ok(conn)
}

/// Every key of a database copy, opened only to be read.
fn read_db(path: &Path) -> Result<Held> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).map_err(|e| sql(Doing::Read, &e))?;
    let layout: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| not_copied(&e))?;
    if layout != LAYOUT {
        let why = Detail::scrubbed(not_this_layout(layout));
        // A copy is always laid out; another layout is another release's.
        return Err(match layout {
            0 => damaged_copy(why),
            _ => failed(Doing::Read, why),
        });
    }
    let read = || -> rusqlite::Result<Held> {
        let tx = conn.unchecked_transaction()?;
        let mut held = Held::default();
        let mut rows = tx.prepare("SELECT source, id, apart, key, made FROM keys ORDER BY n")?;
        let mut rows = rows.query([])?;
        while let Some(row) = rows.next()? {
            let (source, id): (String, String) = (row.get(0)?, row.get(1)?);
            let key = row.get_ref(3)?.as_blob()?;
            let Ok(key) = <[u8; 32]>::try_from(key) else {
                return Err(rusqlite::Error::InvalidColumnType(
                    3,
                    "key".to_owned(),
                    rusqlite::types::Type::Blob,
                ));
            };
            let (source, id, apart) = (SourceId::from(source), KeyId::from(id), row.get(2)?);
            let (key, made) = (Zeroizing::new(key), row.get(4)?);
            held.keys.push(Kept {
                source,
                id,
                apart,
                key,
                made,
            });
        }
        let mut rows = tx.prepare("SELECT source FROM destroyed")?;
        let sources = rows.query_map([], |r| r.get::<_, String>(0))?;
        for source in sources {
            held.destroyed.push(SourceId::from(source?));
        }
        Ok(held)
    };
    read().map_err(|e| not_copied(&e))
}

/// A failed read of a database copy: the copy itself where it is not a
/// database, or holds what a keyring does not write.
fn not_copied(e: &rusqlite::Error) -> Error {
    use rusqlite::Error as E;
    use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
    let damaged = matches!(e.sqlite_error_code(), Some(DatabaseCorrupt | NotADatabase))
        || matches!(
            e,
            E::InvalidColumnType(..) | E::FromSqlConversionFailure(..) | E::Utf8Error(..)
        );
    match damaged {
        true => damaged_copy(said(e)),
        false => sql(Doing::Read, e),
    }
}

/// A copy of a keyring that does not read as one, which reading it again
/// does not mend.
fn damaged_copy(detail: Detail) -> Error {
    let what = "keys".to_owned();
    lakelands_core::damaged(Part::File, None, Flaw::Unreadable { what, detail })
}

/// Every key of a JSON file an earlier release wrote.
fn read_json(path: &Path) -> Result<Held> {
    parse_json(&read_bytes(path)?).map_err(|why| failed(Doing::Read, why))
}

fn read_bytes(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let bytes = fs::read(path).map_err(|e| failed(Doing::Read, Detail::io(&e)))?;
    Ok(Zeroizing::new(bytes))
}

/// The keys the bytes of a JSON file hold. A file of the wrong shape is
/// refused in words that name the form and never a value.
fn parse_json(bytes: &[u8]) -> std::result::Result<Held, Detail> {
    let value = serde_json::from_slice::<serde_json::Value>(bytes).map_err(|e| Detail::json(&e))?;
    let ring: Ring =
        lakelands_api::strict::from_value(value).map_err(|e| Detail::shape(e.inner()))?;
    let mut held = Held::default();
    for (source, versions) in &ring.sources {
        if versions.destroyed {
            held.destroyed.push(source.clone());
        }
        let all = (versions.keys.iter().map(|k| (k, false)))
            .chain(versions.apart.iter().map(|k| (k, true)));
        for ((id, hex), apart) in all {
            let key = from_hex(hex).ok_or_else(|| {
                let not_a_key = std::io::ErrorKind::InvalidData.into();
                Detail::io(&not_a_key)
            })?;
            let (source, id) = (source.clone(), id.clone());
            held.keys.push(Kept {
                source,
                id,
                apart,
                key,
                made: None,
            });
        }
    }
    Ok(held)
}

/// A key written as 64 hex digits; `None` for anything else.
fn from_hex(hex: &str) -> Option<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    if hex.len() != 64 {
        return None;
    }
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(key)
}

/// Write `held` into a database being laid out, in its transaction.
fn fill(tx: &rusqlite::Transaction<'_>, held: &Held) -> Result<()> {
    let filled = (|| {
        let mut insert = tx.prepare(
            "INSERT INTO keys (source, id, apart, key, made) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for k in &held.keys {
            insert.execute(params![
                k.source.as_str(),
                k.id.as_str(),
                k.apart,
                &k.key[..],
                k.made
            ])?;
        }
        let mut insert = tx.prepare("INSERT OR IGNORE INTO destroyed (source) VALUES (?1)")?;
        for source in &held.destroyed {
            insert.execute([source.as_str()])?;
        }
        Ok(())
    })();
    filled.map_err(|e: rusqlite::Error| sql(Doing::Write, &e))
}

fn immediate(conn: &mut Connection) -> Result<rusqlite::Transaction<'_>> {
    conn.transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| sql(Doing::Write, &e))
}

fn is_destroyed(conn: &Connection, source: &SourceId) -> Result<bool> {
    let mut found = conn
        .prepare_cached("SELECT 1 FROM destroyed WHERE source = ?1")
        .map_err(|e| sql(Doing::Read, &e))?;
    found
        .exists([source.as_str()])
        .map_err(|e| sql(Doing::Read, &e))
}

/// Why a database of `layout` is not read: a newer one was written by a
/// later release, which is the one to open it with.
fn not_this_layout(layout: i64) -> String {
    let this = format!("layout {LAYOUT}, the one this release reads");
    if layout > LAYOUT {
        format!(
            "the keyring's database is of layout {layout}, newer than {this}: \
             a later release wrote it, and it is left unread"
        )
    } else {
        format!("the keyring's database is of layout {layout}, not {this}")
    }
}

/// The keyring's file could not be read or written.
fn failed(doing: Doing, detail: Detail) -> Error {
    let part = Part::File;
    Error::unavailable(Situation::Storage {
        doing,
        part,
        detail,
    })
}

/// A failed SQLite call, said by its code and SQLite's own message, which
/// name no bound value, so never a key; a disk with no room is named as
/// that. Of a driver error, only its kind.
fn sql(doing: Doing, e: &rusqlite::Error) -> Error {
    let detail = said(e);
    if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) {
        let part = Some(Part::File);
        return Error::unavailable(Situation::NoRoom { part, detail });
    }
    failed(doing, detail)
}

fn said(e: &rusqlite::Error) -> Detail {
    Detail::scrubbed(match e {
        rusqlite::Error::SqliteFailure(f, message) => {
            let message = message.clone().unwrap_or_else(|| f.to_string());
            format!("SQLite {}: {message}", f.extended_code)
        }
        e => {
            let kind = format!("{e:?}");
            let kind = kind.split(|c: char| !c.is_alphanumeric()).next();
            kind.unwrap_or_default().to_owned()
        }
    })
}

impl KeyStore for FileKeyring {
    fn create(&self, lake: &LakeId, source: &SourceId) -> Result<KeyId> {
        let made = self.made(lake, std::slice::from_ref(source), false)?;
        Ok(made.into_iter().next().expect("one key made").0)
    }

    fn key(&self, lake: &LakeId, source: &SourceId, id: &KeyId) -> Result<Option<DataKey>> {
        let key = self.with(lake, false, |conn| {
            let mut found = conn
                .prepare_cached("SELECT key FROM keys WHERE source = ?1 AND id = ?2")
                .map_err(|e| sql(Doing::Read, &e))?;
            let key = found
                .query_row([source.as_str(), id.as_str()], |row| {
                    let bytes = row.get_ref(0)?.as_blob().ok();
                    Ok(bytes
                        .and_then(|b| <[u8; 32]>::try_from(b).ok())
                        .map(DataKey))
                })
                .optional()
                .map_err(|e| sql(Doing::Read, &e))?;
            match key {
                Some(None) => {
                    let not_a_key = std::io::ErrorKind::InvalidData.into();
                    Err(failed(Doing::Read, Detail::io(&not_a_key)))
                }
                Some(key) => Ok(key),
                None => Ok(None),
            }
        })?;
        Ok(key.flatten())
    }

    fn destroy(&self, lake: &LakeId, source: &SourceId) -> Result<()> {
        self.with(lake, true, |conn| {
            let tx = immediate(conn)?;
            let gone = (|| {
                tx.execute(
                    "INSERT OR IGNORE INTO destroyed (source) VALUES (?1)",
                    [source.as_str()],
                )?;
                tx.execute("DELETE FROM keys WHERE source = ?1", [source.as_str()])
            })();
            gone.map_err(|e| sql(Doing::Write, &e))?;
            tx.commit().map_err(|e| sql(Doing::Write, &e))
        })?;
        Ok(())
    }

    fn destroy_version(&self, lake: &LakeId, source: &SourceId, id: &KeyId) -> Result<()> {
        let not_held = || {
            let (source, key) = (source.clone(), id.clone());
            Error::invalid(Case::KeyVersionNotHeld { source, key })
        };
        let destroyed = self.with(lake, false, |conn| {
            let tx = immediate(conn)?;
            let at: Option<i64> = tx
                .query_row(
                    "SELECT n FROM keys WHERE source = ?1 AND id = ?2 AND apart = 0",
                    [source.as_str(), id.as_str()],
                    |r| r.get(0),
                )
                .optional()
                .map_err(|e| sql(Doing::Read, &e))?;
            let Some(at) = at else {
                return Err(not_held());
            };
            tx.execute(
                "DELETE FROM keys WHERE source = ?1 AND apart = 0 AND n <= ?2",
                params![source.as_str(), at],
            )
            .map_err(|e| sql(Doing::Write, &e))?;
            tx.commit().map_err(|e| sql(Doing::Write, &e))
        })?;
        destroyed.ok_or_else(not_held)
    }

    fn destroys_versions(&self) -> bool {
        true
    }

    fn ids(&self, lake: &LakeId, source: &SourceId) -> Result<Vec<KeyId>> {
        let ids = self.with(lake, false, |conn| {
            let mut versions = conn
                .prepare_cached("SELECT id FROM keys WHERE source = ?1 AND apart = 0 ORDER BY n")
                .map_err(|e| sql(Doing::Read, &e))?;
            let ids = versions
                .query_map([source.as_str()], |r| r.get::<_, String>(0))
                .and_then(|ids| ids.map(|id| id.map(KeyId::from)).collect());
            ids.map_err(|e| sql(Doing::Read, &e))
        })?;
        Ok(ids.unwrap_or_default())
    }

    fn create_apart(&self, lake: &LakeId, source: &SourceId) -> Result<KeyId> {
        let made = self.made(lake, std::slice::from_ref(source), true)?;
        Ok(made.into_iter().next().expect("one key made").0)
    }

    /// Every key in one transaction, so a window's keys cost one commit.
    fn create_apart_many(
        &self,
        lake: &LakeId,
        sources: &[SourceId],
    ) -> Result<Vec<(KeyId, DataKey)>> {
        self.made(lake, sources, true)
    }

    fn destroy_apart(&self, lake: &LakeId, source: &SourceId, id: &KeyId) -> Result<()> {
        self.with(lake, false, |conn| {
            let tx = immediate(conn)?;
            let gone = tx.execute(
                "DELETE FROM keys WHERE source = ?1 AND id = ?2 AND apart = 1",
                [source.as_str(), id.as_str()],
            );
            gone.map_err(|e| sql(Doing::Write, &e))?;
            tx.commit().map_err(|e| sql(Doing::Write, &e))
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
