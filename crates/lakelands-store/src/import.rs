//! Import: a lake born from an export
//! (`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`).
//!
//! An export is a lake's log as segment files, and it verifies without
//! Lakelands. An import opens a new lake from one, on any engine, with
//! every event unchanged and at its position, so the lake it makes is the
//! exported lake: the same chain, the same head, the same answers, and an
//! export of it writes the same files.
//!
//! **Everything is read before anything is written.** The export is
//! verified whole (`lakelands_core::export::verify`: canonical lines, consecutive
//! positions, the hash chain, every checkpoint against the files before
//! it, every line in a format this release reads and none below an event
//! before it, no member where a reader refuses it: an ingest
//! sealed under another source's key among them), then read once more
//! for what only an import needs: every event belongs to the lake the
//! location names, its `id` is of the form `docs/log-format.md` §3 gives
//! it, which a reader does not judge and an engine keeps as its bytes,
//! and every fence is the one its writer held
//! (`docs/log-format.md` §4.1: 0 at position 0, each `lease_taken`
//! carrying the fence it names, every other event the fence of the
//! `lease_taken` before it). A fault in the files refuses the
//! import before the new lake holds anything.
//!
//! **The target must be empty,** and a lake that is there is not opened.
//! The opener is asked for the ends of the target's log first, as an open
//! asks it
//! (`docs/decisions/054-a-lake-is-written-in-one-format-a-release.md`): a
//! lake written in another format is refused for its format, and a log
//! that holds anything refuses the import, naming its head. Neither opens
//! the engine, so an import onto a lake in use takes no lease and changes
//! nothing of it: an import is a lake's birth, not a merge. Where there is
//! no lake the engine is opened `Create` and the lease taken; a
//! projection found there with no log under it is another lake's, or
//! what is left of one, and refuses the import as damaged before an
//! event is carried.
//!
//! **Then the events, as they are.** Each file's events are restored from
//! its lines and blocks (`docs/log-format.md` §1.2, §1.5) and appended as
//! the lake it came from appended them: the blocks of one append are one
//! append, and each event alone on its line one of its own, stored as the
//! store stores one, so the imported lake's feed tells the same appends
//! (083) and the stored form is the new lake's own. The first file's
//! events go to `LakeEngine::import` in batches of at most [`BATCH`]
//! bytes, each append whole, one larger than that alone, so what an
//! import holds follows the copy's largest append. Each later file starts with its `checkpoint`:
//! its first batch is handed to `LakeEngine::seal_segment`, which closes
//! the segment before it and begins the next with that batch in one step,
//! once the digest the engine takes of that segment, over its restored
//! events, is the file's; the
//! rest follows through `import`.
//! The projection is folded under the import's lease as a rebuild folds
//! it, and nothing is appended: the head is the export's. No segment is
//! sealed by size.
//!
//! **A host may say the keys were left behind.** An import asked with
//! [`ImportOptions::left_behind_by`] lists, per source, the keys its check
//! would refuse as missing instead of refusing them, and once the export's
//! events are carried appends one block, all or nothing: its own
//! `lease_taken`, under a lease taken again after the carry so its fence
//! is above every fence the export holds, then one `keys_left_behind` a
//! listed source, by the principal given, a human or a service. The block
//! is in the log before the fold, which reads the values under those keys
//! as no value; the head is the export's (or the position a restore stops
//! at) plus one plus one a listed source. Nothing missing, nothing is
//! appended
//! (`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`).
//! The lease is given up, and the host opens the lake as always; that
//! open takes a lease greater than every fence in the log and continues
//! it, and may seal a segment past its bound
//! (`docs/decisions/074-a-segment-is-sealed-by-size.md`).
//!
//! **A restore may stop at a position.** Given one, the import reads the
//! prefix of the export through it and no more: the files that start at or
//! before it, the last read through the append that ends there, so every
//! read of the directory (verification, the scan, the carry) is bounded
//! alike and a fault past the position is never met. The lake's head is the
//! position; a position inside an append or past the head is refused by
//! the verification before anything is written
//! (`docs/decisions/077-a-backup-is-an-export-that-grows.md`).
//!
//! **A failure is loud.** Once the first event is written, what can still
//! fail is the target's storage. The error names the position the import
//! reached and the file it was reading; the lake then holds a true prefix
//! of the export, which is not the source, and refuses another import,
//! naming its head. The host removes it (its file or schema) and imports
//! again.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lakelands_api::engine::{CanonicalEvent, Lease, OpenMode};
use lakelands_api::error::{Case, Detail, Doing, Flaw, Part, Said, Situation};
use lakelands_api::event::{Digest, EventBody};
use lakelands_api::id::KeyId;
use lakelands_api::location::Location;
use lakelands_api::principal::PrincipalKind;
use lakelands_api::seam::Seams;
use lakelands_api::{Error, LakeId, Position, Principal, Result, SourceId};
use lakelands_core::log::Fault;
use serde::Deserialize as _;
use sha2::{Digest as _, Sha256};

use crate::LeftBehind;
use crate::lake::Lake;
use crate::log::Draft;

/// How many bytes of events an import hands the engine at a time, each
/// event counted by its line and the id and hashes it carries beside it:
/// each batch is one durable append, so the batch is far larger than a
/// write's commit window, and small enough that what it holds does not
/// matter beside a page of the fold. It is bounded in bytes, not events:
/// a driver keeps the buffers it grew for the largest statement it sent
/// until its connection closes, so what an import holds follows its
/// largest batch, and events grow larger as a lake does. On PostgreSQL a
/// batch of 2 048 events held 5.4 MiB after the first segment and
/// 10.8 MiB after the second, whose first batch was 13% larger, through
/// the fold that follows (lakelands#1241).
const BATCH: usize = 512 << 10;

/// What `event` counts against a [`BATCH`].
fn weight(event: &CanonicalEvent) -> usize {
    event.bytes.len() + event.id.0.len() + event.prev.0.len() + event.hash.0.len()
}

/// Hands `appends` on in batches of at most `limit` bytes by [`weight`],
/// each append whole: a batch is handed before the append that would take
/// it over, so only an append heavier than `limit` makes a larger one,
/// and goes alone.
fn batched(
    appends: impl Iterator<Item = Result<Vec<CanonicalEvent>>>,
    limit: usize,
    hand: &mut dyn FnMut(&[CanonicalEvent]) -> Result<()>,
) -> Result<()> {
    let (mut batch, mut weighed) = (Vec::new(), 0);
    for append in appends {
        let append = append?;
        let weighs: usize = append.iter().map(weight).sum();
        if !batch.is_empty() && weighed + weighs > limit {
            hand(&batch)?;
            batch.clear();
            weighed = 0;
        }
        weighed += weighs;
        batch.extend(append);
    }
    if batch.is_empty() {
        return Ok(());
    }
    hand(&batch)
}

/// The appends of a file's `events`, each the events the blocks of one
/// append hold or one event alone on its line, stored as the store's
/// writer stores an append: an import keeps the appends the lake it came
/// from wrote, as its feed tells them (083).
fn appends(
    mut events: impl Iterator<Item = Result<(CanonicalEvent, Position)>>,
) -> impl Iterator<Item = Result<Vec<CanonicalEvent>>> {
    std::iter::from_fn(move || {
        let mut append = Vec::new();
        for event in events.by_ref() {
            let (event, end) = match event {
                Ok(read) => read,
                Err(e) => return Some(Err(e)),
            };
            let last = event.position >= end;
            append.push(event);
            if last {
                break;
            }
        }
        if append.is_empty() {
            return None;
        }
        lakelands_core::log::frame_append(&mut append);
        Some(Ok(append))
    })
}

/// How an import is asked: by default the whole export, every key it
/// names given by the key store.
#[derive(Clone, Debug, Default)]
pub struct ImportOptions {
    /// The position the lake's head is, where given, and nothing past it
    /// is read (077 § A restore may stop at a position).
    pub through: Option<Position>,
    /// Who says the keys the key store does not give were left behind
    /// (module doc), a human or a service; with none such a key is
    /// refused `KeyMissing`.
    pub left_behind_by: Option<Principal>,
}

/// What an import made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    /// The lake.
    pub lake: LakeId,
    /// Its head: the export's last position, or the last of the block an
    /// import with [`ImportOptions::left_behind_by`] appended.
    pub through: Position,
    /// The hash of the event at `through`.
    pub hash: Digest,
    /// How many events it holds.
    pub events: u64,
    /// How many segment files it came from.
    pub files: usize,
    /// What the block said left behind, a source at a time in id order;
    /// empty where nothing was appended.
    pub left: Vec<LeftBehind>,
}

/// A refusal of the import as asked: the export or the target is not
/// one it can make a lake from, and asking again changes nothing.
fn precondition(said: impl Into<Said>) -> Error {
    let said = Box::new(said.into());
    Error::refused(None, lakelands_api::Refusal::Precondition(said))
}

/// The export's files failed `doing`; the path is the operator's, not
/// the answer's.
fn io(doing: Doing, _: &Path, e: std::io::Error) -> Error {
    lakelands_core::io_failed(doing, Part::Export, &e)
}

/// What an import reads of a line beyond its bytes; the whole export was
/// verified before (canonical lines, the chain, every hash), so the rest
/// of an event need not be opened again.
#[derive(serde::Deserialize)]
struct Envelope {
    position: Position,
    id: lakelands_api::event::EventId,
    prev: Digest,
    hash: Digest,
    fence: u64,
    lake: LakeId,
    body: Body,
    /// The event's source, for a sealed ingest.
    #[serde(default)]
    source: Option<SourceId>,
    /// What a source's key sealed in it (058).
    #[serde(default)]
    sealed: Option<Sealed>,
}

/// Of an event's body, its kind, the fence a `lease_taken` names, the
/// source a `source_forgotten` forgot or a `values_removed` took from, and
/// the versions of its key and the keys sealed apart the latter, or a
/// `values_erased`, destroyed.
#[derive(serde::Deserialize)]
struct Body {
    kind: String,
    #[serde(default)]
    fence: Option<u64>,
    #[serde(default)]
    source: Option<SourceId>,
    #[serde(default)]
    keys: Vec<lakelands_api::id::KeyId>,
    #[serde(default)]
    apart: Vec<lakelands_api::id::KeyId>,
    /// A `values_erased`'s selection, read for the source of the
    /// quarantined row it names.
    #[serde(default)]
    selection: Option<Erased>,
}

/// Of a `values_erased`'s selection, the quarantined id's source, where it
/// names one.
#[derive(serde::Deserialize)]
struct Erased {
    #[serde(default)]
    quarantined: Option<Quarantined>,
}

/// The source of a quarantined id.
#[derive(serde::Deserialize)]
struct Quarantined {
    source: SourceId,
}

/// Of an event's `sealed`, the version of the key and the source of a
/// recorded output.
#[derive(serde::Deserialize)]
struct Sealed {
    key: lakelands_api::id::KeyId,
    #[serde(default)]
    source: Option<SourceId>,
    /// The keys of a delivery sealed apart it is sealed under too (065).
    #[serde(default)]
    apart: Vec<lakelands_api::id::KeyId>,
}

/// An event of an export as [`events`] reads it.
type Read = (CanonicalEvent, Envelope, Position);

/// Each event of `path`, restored from its line or its block
/// (`docs/log-format.md` §1.2, §1.5), as the event the store would append,
/// its bytes the event's canonical bytes and framed by none, with its
/// envelope and the last position of its append, its own where it is
/// alone on its line, in order. A file that ends inside an append is
/// refused.
///
/// With `through`, the iterator ends after the event at that position,
/// whatever the file holds past it (077 § A restore may stop at a
/// position): a fault past the position is never read.
fn events(
    path: &Path,
    through: Option<Position>,
) -> Result<impl Iterator<Item = Result<Read>> + '_> {
    let file = fs::File::open(path).map_err(|e| io(Doing::Open, path, e))?;
    let mut events = lakelands_core::log::Restoring::new(BufReader::new(file), true);
    let mut done = false;
    let damaged = |flaw| lakelands_core::damaged(Part::Export, None, flaw);
    Ok(std::iter::from_fn(move || {
        if done {
            return None;
        }
        let read = match events.next_event() {
            Ok(Some(read)) => read,
            Ok(None) => {
                done = true;
                return events.end().err().map(|flaw| Err(damaged(flaw)));
            }
            Err(fault) => {
                done = true;
                return Some(Err(match fault {
                    Fault::Io(e) => io(Doing::Read, path, e),
                    Fault::Short => damaged(Flaw::Truncated),
                    Fault::Flaw(flaw) => damaged(flaw),
                }));
            }
        };
        // The parser's own words, which name the member it does not know:
        // an import's caller is the operator, and the export is its own.
        let e = match Envelope::deserialize(&read.event) {
            Ok(e) => e,
            Err(err) => {
                let detail = Detail::scrubbed(err);
                return Some(Err(damaged(Flaw::NotAnEvent { detail })));
            }
        };
        let stored = CanonicalEvent {
            position: e.position,
            id: e.id.clone(),
            prev: e.prev.clone(),
            hash: e.hash.clone(),
            fence: e.fence,
            bytes: read.bytes,
            frame: None,
        };
        done = through == Some(e.position);
        Some(Ok((stored, e, read.end)))
    }))
}

/// What only an import checks, over the whole export, before anything is
/// written: every event is `lake`'s, and every fence is its writer's; and
/// every key a sealed value names, of a source the export does not forget,
/// is one the bound key store gives. With none bound such a value is
/// refused as unbound, and a key the store does not give as missing: the
/// value would be lost (058). A forgotten source's values arrive erased,
/// and so do those under a key an act of removal destroyed, a version or
/// one of a delivery sealed apart, though their other keys are gone too
/// (065).
/// Answers each file's digest, over the events it restores, and, where
/// `listing`, the keys the store does not give instead of their refusal:
/// a source's versions in the order the export first used them, its keys
/// apart in id order, the sources in id order (129).
fn check(
    files: &[PathBuf],
    lake: &LakeId,
    keys: Option<&dyn lakelands_api::seam::KeyStore>,
    through: Option<Position>,
    listing: bool,
) -> Result<(Vec<Digest>, Vec<LeftBehind>)> {
    let (digests, needed, firsts) = scan(files, lake, through)?;
    // Of each source, its versions with where the export first used them,
    // and its keys apart.
    type Missing = (Vec<(Position, KeyId)>, Vec<KeyId>);
    let mut missing: BTreeMap<SourceId, Missing> = BTreeMap::new();
    for (source, key) in needed {
        let Some(keys) = keys else {
            return Err(Error::unbound(lakelands_api::error::Seam::KeyStore));
        };
        if keys.key(lake, &source, &key)?.is_some() {
            continue;
        }
        if !listing {
            return Err(Error::unavailable(Situation::KeyMissing { source, key }));
        }
        let first = firsts.get(&(source.clone(), key.clone())).copied();
        let (versions, apart) = missing.entry(source).or_default();
        match first {
            Some(at) => versions.push((at, key)),
            None => apart.push(key),
        }
    }
    let left = missing.into_iter().map(|(source, (mut versions, apart))| {
        versions.sort();
        let keys = versions.into_iter().map(|(_, k)| k).collect();
        LeftBehind {
            source,
            keys,
            apart,
        }
    });
    Ok((digests, left.collect()))
}

/// Every event in the export in `dir` checked as an import checks it, for
/// `lake`, without a key store: what `restore --check` runs after `verify`.
/// Through `through` where it is given, and no further.
pub fn check_events(dir: &Path, lake: &LakeId, through: Option<Position>) -> Result<()> {
    let files = lakelands_core::export::prefix_files(dir, through)?;
    scan(&files, lake, through).map(drop)
}

type Needed = BTreeSet<(SourceId, KeyId)>;

/// Of each version of a source's key, the position of its first use.
type Firsts = BTreeMap<(SourceId, KeyId), Position>;

/// Each file's digest, the keys the export's sealed values need, and
/// where each version was first used.
fn scan(
    files: &[PathBuf],
    lake: &LakeId,
    through: Option<Position>,
) -> Result<(Vec<Digest>, Needed, Firsts)> {
    let (mut sealed, mut forgot, mut shredded) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let (mut erased, mut left) = (BTreeSet::new(), BTreeSet::new());
    let mut fence = 0;
    let mut firsts = Firsts::new();
    let mut digests = Vec::with_capacity(files.len());
    for path in files {
        // Over the events it restores, as an engine digests a segment
        // (§4.2), hashed as they are read, so a segment is never held whole.
        let mut hasher = Sha256::new();
        for event in events(path, through)? {
            let (stored, event, _) = event?;
            hasher.update(&stored.bytes);
            hasher.update(b"\n");
            if event.lake != *lake {
                let (position, held) = (event.position, Box::new(event.lake.clone()));
                let lake = Box::new(lake.clone());
                let case = Case::ImportOtherLake {
                    position,
                    held,
                    lake,
                };
                return Err(precondition(case));
            }
            if event.body.kind == "lease_taken"
                && let Some(taken) = event.body.fence
            {
                fence = taken;
            }
            if let Some(s) = &event.sealed
                && let Some(source) = s.source.clone().or_else(|| event.source.clone())
            {
                let keys: Vec<_> = std::iter::once(&s.key).chain(&s.apart).cloned().collect();
                let version = (source.clone(), s.key.clone());
                firsts.entry(version).or_insert(event.position);
                sealed.insert((source, keys));
            }
            if event.body.kind == "source_forgotten" {
                forgot.extend(event.body.source.clone());
            }
            // A version an act of removal destroyed arrives erased (065).
            if event.body.kind == "values_removed"
                && let Some(source) = &event.body.source
            {
                let taken = (event.body.keys.iter()).chain(&event.body.apart);
                shredded.extend(taken.map(|k| (source.clone(), k.clone())));
            }
            // A key the host said was left behind is not asked for (129).
            if event.body.kind == "keys_left_behind"
                && let Some(source) = &event.body.source
            {
                let listed = (event.body.keys.iter()).chain(&event.body.apart);
                left.extend(listed.map(|k| (source.clone(), k.clone())));
            }
            // The apart keys an erase destroyed are the delivery's own: of
            // the quarantined id's source, and of none for a record's (115).
            if event.body.kind == "values_erased" {
                let of = (event.body.selection.as_ref()).and_then(|s| s.quarantined.as_ref());
                match of {
                    Some(q) => {
                        let apart = event.body.apart.iter();
                        shredded.extend(apart.map(|k| (q.source.clone(), k.clone())));
                    }
                    None => erased.extend(event.body.apart.iter().cloned()),
                }
            }
            // PostgreSQL keeps an id as its 16 bytes (086); a log another
            // writer made may hold one of another form.
            if !event.id.of_form() {
                let flaw = Flaw::IdNotOfForm;
                let at = Some(event.position);
                return Err(lakelands_core::damaged(Part::Export, at, flaw));
            }
            if event.fence != fence {
                let (carried, lease) = (event.fence, fence);
                let flaw = Flaw::FenceMismatch { carried, lease };
                return Err(lakelands_core::damaged(
                    Part::Export,
                    Some(event.position),
                    flaw,
                ));
            }
        }
        digests.push(Digest(lakelands_core::canonical::hex(&hasher.finalize())));
    }
    let kept = |(s, ks): &(SourceId, Vec<KeyId>)| {
        !forgot.contains(s)
            && !ks
                .iter()
                .any(|k| erased.contains(k) || shredded.contains(&(s.clone(), k.clone())))
    };
    let needed: BTreeSet<_> = (sealed.into_iter().filter(kept))
        .flat_map(|(s, ks)| ks.into_iter().map(move |k| (s.clone(), k)))
        .filter(|k| !left.contains(k))
        .collect();
    Ok((digests, needed, firsts))
}

/// Import the export in `dir` as a new lake at `location` (module doc), as
/// `options` asks: through its position where it gives one, the lake's
/// head then that position, and nothing past it read; with the block of
/// keys left behind where it names who says so and a key is missing.
pub fn import(
    location: &Location,
    seams: Seams,
    dir: &Path,
    options: &ImportOptions,
) -> Result<Imported> {
    let through = options.through;
    // Refused before anything is read, as the act refuses it.
    if let Some(by) = &options.left_behind_by
        && !matches!(by.kind, PrincipalKind::Human | PrincipalKind::Service)
    {
        return Err(Error::invalid(Case::LeftBehindBy { by: by.writer() }));
    }
    let verified = lakelands_core::export::verify_through(dir, through)?;
    let files = lakelands_core::export::prefix_files(dir, through)?;
    let listing = options.left_behind_by.is_some();
    let keys = seams.keys.as_deref();
    let (digests, left) = check(&files, &location.lake, keys, through, listing)?;
    let opener = crate::lake::opener(location, &seams)?;
    if let Some(ends) = opener.log_ends(location)? {
        crate::log::one_format(&location.lake, Some(&ends))?;
        let (lake, head) = (Box::new(location.lake.clone()), ends.1.position);
        return Err(precondition(Case::ImportNotEmpty { lake, head }));
    }
    let engine: Arc<dyn lakelands_api::engine::LakeEngine> =
        Arc::from(opener.open(location, OpenMode::Create)?);
    // A projection with no log under it is not a place with no lake. It
    // is asked before the lease is taken, as an open asks it: taking the
    // lease may cut the log.
    crate::lake::ends(engine.as_ref())?;
    let mut lease = engine.take_lease(&format!("lakelands import {}", std::process::id()))?;
    let mut head = (verified.through, verified.hash.clone());
    let written = (|| {
        // A lake another writer made since the ends were asked for.
        if let (_, Some((head, _))) = crate::lake::ends(engine.as_ref())? {
            let lake = Box::new(location.lake.clone());
            return Err(precondition(Case::ImportNotEmpty { lake, head }));
        }
        carry(engine.as_ref(), &lease, &files, &digests, location, through)?;
        if let Some(by) = options.left_behind_by.as_ref().filter(|_| !left.is_empty()) {
            head = block(
                engine.as_ref(),
                &mut lease,
                &location.lake,
                &head,
                &left,
                by,
            )?;
        }
        let mut lake = Lake::assemble(location, seams.clone(), engine.clone(), Some(lease.clone()));
        let lake = lake.turn();
        lake.catch_up().map_err(|e| {
            let cause = Box::new(e);
            Error::unavailable(Situation::ImportNotFolded { cause })
        })?;
        // A forgetting the export holds is finished here, as a writer's
        // open would: a key store restored from a backup has the source's
        // keys destroyed again, and no read of the new lake answers what
        // they sealed (058).
        lake.finish_forgetting(&mut lake.writer()).map(drop)
    })();
    let released = engine.release_lease(&lease);
    written?;
    released?;
    drop(engine);
    let (through, hash) = head;
    Ok(Imported {
        lake: location.lake.clone(),
        through,
        hash,
        events: through.0 + 1,
        files: files.len(),
        left,
    })
}

/// Append the block of keys left behind after `head`, the import's
/// carried log (module doc): the lease is given up and taken again, its
/// fence then above every fence the engine was handed, and the block is
/// sealed under it and appended in one append. Answers the new head.
fn block(
    engine: &dyn lakelands_api::engine::LakeEngine,
    lease: &mut Lease,
    lake: &LakeId,
    head: &(Position, Digest),
    left: &[LeftBehind],
    by: &Principal,
) -> Result<(Position, Digest)> {
    // No later than the export's last event, so the log's time runs on.
    let last = engine.read(head.0, 1)?;
    let since = last.first().map(crate::log::open).transpose()?;
    let clock = crate::lake::wall_clock();
    let now = since.map_or(clock, |e| clock.max(e.known_at));
    engine.release_lease(lease)?;
    *lease = engine.take_lease(&lease.holder.clone())?;
    let (fence, holder) = (lease.fence, lease.holder.clone());
    let by = by.writer();
    let acts = left.iter().map(|l| {
        let body = EventBody::KeysLeftBehind {
            source: l.source.clone(),
            keys: l.keys.clone(),
            apart: l.apart.clone(),
            by: by.clone(),
        };
        Draft::system(now, body)
    });
    let taken = Draft::system(now, EventBody::LeaseTaken { fence, holder });
    let (mut position, mut prev) = (head.0, head.1.clone());
    let mut stored = Vec::with_capacity(left.len() + 1);
    for draft in std::iter::once(taken).chain(acts) {
        position = position.next();
        let (event, sealed, fault, _) =
            crate::log::seal_judged(lake, position, &prev, fence, draft);
        if let Some(case) = fault {
            return Err(Error::invalid(case));
        }
        prev = event.hash;
        stored.push(sealed);
    }
    lakelands_core::log::frame_append(&mut stored);
    engine.append(lease, &stored)?;
    Ok((position, prev))
}

/// Hand every file's events to the engine a batch at a time; the first
/// batch of each file after the first enters with the seal of the file
/// before it.
fn carry(
    engine: &dyn lakelands_api::engine::LakeEngine,
    lease: &Lease,
    files: &[PathBuf],
    digests: &[Digest],
    location: &Location,
    through: Option<Position>,
) -> Result<()> {
    let mut reached = Position::GENESIS;
    let stopped = |_: &Path, reached: Position, e: Error| {
        let (lake, cause) = (location.lake.to_string(), Box::new(e));
        Error::unavailable(Situation::ImportStopped {
            reached,
            lake,
            cause,
        })
    };
    for (i, path) in files.iter().enumerate() {
        // A file after the first begins a segment: its first events enter
        // with the seal of the one before, whose digest is checked against
        // that file's before anything is sealed.
        let mut seals = i > 0;
        // Each batch holds whole appends, each framed as the store's
        // writer frames one.
        let mut hand = |batch: &[CanonicalEvent]| -> Result<()> {
            if !std::mem::take(&mut seals) {
                return engine.import(lease, batch);
            }
            let before = &digests[i - 1];
            let sealed = engine.seal_segment(lease, true, &mut |sealed| {
                if &sealed.digest == before {
                    return Ok(batch.to_vec());
                }
                let (engine, file) = (sealed.digest.0.clone(), before.0.clone());
                let flaw = Flaw::DigestDiffers { engine, file };
                Err(lakelands_core::damaged(Part::Export, None, flaw))
            })?;
            sealed
                .map(drop)
                .ok_or_else(|| lakelands_core::damaged(Part::Log, None, Flaw::NothingToSeal))
        };
        let read = events(path, through)?.map(|event| event.map(|(event, _, end)| (event, end)));
        batched(appends(read), BATCH, &mut |batch| {
            hand(batch).map_err(|e| stopped(path, reached, e))?;
            reached = batch.last().expect("not empty").position.next();
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
