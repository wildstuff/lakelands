//! The log as segment files, and the index beside them.
//!
//! **Segments.** The log is kept as `docs/log-format.md` §4.2 names it:
//! `log/<first position in 20 digits>.jsonl`, its stored form (§1.2), each
//! unit followed by one line feed, nothing else: an event's line as the
//! store handed it where an append is one event, and each block of an
//! append of more (§1.5) once, before the first event it holds; after
//! each append's units, its group's commit line, which holds the group's
//! index lines (§4.2) and no event. The last
//! file is the active segment and takes appends; every other file is
//! sealed and never changes. A lake directory can therefore be verified
//! by anyone holding the format, with nothing of this engine. A segment's
//! digest is over its events as the store restores them, not over the
//! file's bytes, and it is sealed by the bytes they restore to, not by
//! what its blocks store. The writer keeps the active segment's digest
//! running as it appends, so that a seal restores none of its events. A
//! handle that opened a segment already holding events keeps no digest
//! for it: its seal reads the segment whole, as it does where another
//! handle appended since.
//!
//! **A segment after the first comes to exist with its first events in
//! it.** A seal writes the next segment's index whole, its event lines
//! and their commit line, and syncs it and its name; then the segment's
//! lines, under a name no handle and no verifier lists
//! (`<first>.jsonl.partial`), synced; and the rename to the segment's
//! name is the step. Whoever lists `log/` before it reads the log as it
//! was; whoever lists it after finds the segment with its events
//! committed, so no later segment is ever empty. A seal that fails before
//! the rename takes its two files away and answers its error. A crash
//! there leaves them, read by nobody: a seal at that position writes over
//! both, and the next writer removes them as it takes the lease. After
//! the rename the seal stands, and an error says so: where the sync of
//! the segment's name fails the outcome is not known, as below for an
//! append; where the process ends before that sync nothing syncs the name
//! again, and a crash of the machine may still take the segment with it.
//!
//! **The index.** An append also hands the engine each event's position,
//! id, `prev`, `hash` and fence beside its bytes, and its block, and a
//! read must give them back unchanged. They are kept in
//! `index/<first>.idx`, one JSON line per event — its members and where
//! its bytes lie — and one commit line closing each append. An event a
//! line holds names its `id` empty: the line holds it, right after its
//! top-level `hash`, whose value the index line holds, and a read takes it
//! from there
//! (`docs/decisions/086-an-engine-keeps-an-events-id-once-and-its-hashes-as-bytes.md`).
//! An event a block holds names its `id` empty, and its `hash` too but at
//! the block's last event, whose hash is the block's; where its bytes lie
//! are the block's. A read inflates a block once, restores its events,
//! which gives each its `id` and `hash`, and takes each event's line from
//! it, the members its index line names checked against the block's. So
//! an index line costs a block's event about 37 bytes, not the 130 its
//! id and hash took. A block that does not restore to the
//! `id`, `prev` and `hash` its events were handed with, found so as
//! the append writes it, has lines that name `id` and `hash` each, so
//! that a read gives it back as handed and the seal finds its flaw. An
//! event line names `prev` only at a
//! segment's first event: every other one names it empty, and it is the
//! hash of the event before it. A reader takes an event line that names
//! `id` or `prev`, as an index of an earlier release wrote every one, and
//! a segment may hold lines of both.
//!
//! **An index line has the shapes 0.19.0 to 0.22.0 read.** Each reads a
//! lake's index far enough to find its first and last events, and then
//! judges their format; a line it does not know stops it first, and it
//! calls the lake damaged
//! (`docs/decisions/054-a-lake-is-written-in-one-format-a-release.md`).
//! Every index line keeps the eight members they read, an `id` and a
//! `prev` named empty among them, and a block's event's names the
//! block's offset and length. A block keeps a line for each of its
//! events, not one for all of them: each of those releases holds every
//! line it reads to name the position after the line before it, and
//! takes the count of a segment from the event line before its last
//! commit line, which is the block's last and names its hash. A line for
//! a block alone would make them call the lake damaged. Each reads the bytes an index line
//! points at as one line, and a block's are none: the active segment's
//! last group, where it is a block, fails the check of its hashes and is
//! a crash's tail to them, and the last event they count may be a block's
//! too, which they leave unread. The store writes the append that makes a
//! lake whole (`docs/log-format.md` §1.2), so they judge the format by
//! the first event's line, and refuse a lake of 23 by it.
//!
//! **All or none.** An append writes its lines and its group's commit
//! line to the segment, then its index lines and the commit line, and
//! flushes the segment alone: the one flush it waits for. The index is
//! the segment's copy, flushed at a seal, not at a release; what a power cut took of its
//! tail the writer writes again from the commit lines in the segment past
//! it as it opens. A group whose commit line in the segment is torn,
//! missing or names other lines is a crash's tail, cut as below, but a
//! missing one where the group before it had none too: a segment an
//! earlier build wrote holds none. Only
//! events before the last commit line exist, and a handle checks the
//! active segment's last group against its hashes as it first reads it;
//! what a crash left past it, or a group the check refuses, the next
//! writer cuts off. An open reads the log twice, its ends before the
//! handle, and checks the group once: the handle that read the ends keeps
//! the bytes of the group it checked, and the next handle on the
//! directory that finds the same lines over the same bytes takes the
//! check from it ([`Proven`]). Bytes that differ in one byte are checked
//! again, so damage is refused as before. How a failed sync, a crash
//! during the syncs and the lease's rewrite of the last group go is
//! `docs/decisions/060-an-append-syncs-its-two-files-at-once.md`. A lone
//! `lease_taken` is flushed by the handle's next flush, and a writer
//! finding the log where a release recorded it ended writes nothing again
//! (`docs/decisions/132-an-append-flushes-the-disk-once-and-a-clean-open-flushes-nothing.md`).
//!
//! **Nothing is written behind bytes that are no event.** A write can
//! fail after it wrote, as on a full disk, and the handle goes on under
//! its lease. So an append that fails reads what is committed and cuts
//! both files back to it before it answers its error, and every append
//! and every seal begins the same way, whoever left bytes there: an
//! offset the index names is the byte its event begins at, and a sealed
//! file holds its events' lines and nothing else. The cut takes the
//! index first, so the index never commits bytes the segment has lost,
//! and a file that ends before what is committed in it is damage: it is
//! refused, and nothing is written behind it.
//!
//! **A commit line that is whole is never cut,** but for a last group
//! the check refuses: another handle may have read its group, so where a
//! sync after it fails the append answers that its outcome is not known.
//!
//! **A segment without its index is damage.** The order above tells a
//! crash from a loss. A crash leaves an index shorter than its segment
//! or a torn line at its end,
//! its last group ahead of the segment, or a lake's first segment with no
//! bytes and no index yet. No crash
//! leaves a segment with lines and no index file, or a later segment
//! with none: every handle refuses such a log, naming the segment,
//! before anything is read or cut, where it was once read as empty and
//! the next writer cut it
//! (`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`).
//! What nothing in the files tells apart reads as a crash's tail: an
//! index file that is there and was shortened by hand, a byte changed by
//! hand in the last group's lines, and an index line made no JSON, where
//! the log ends for a reader until the writer writes it again.
//!
//! **The segments follow each other.** The first begins at position 0,
//! each later one at the position after the last of the one before it,
//! and its first event names that one's hash: a seal leaves them so. A
//! log that is otherwise lost a sealed segment or holds another log's,
//! and every handle refuses it as it reads the segments.
//!
//! Every handle reads the files, so a reader opened beside the writer
//! sees each append once it is committed.
//!
//! **What a handle holds.** Not the index: per segment, its first position
//! and how many events it has committed (positions within a segment follow
//! each other), where its committed bytes end, how far its index is read,
//! its last event's hash, the hash its first event names as the one
//! before it, and where its last read ended. The end of an index file
//! says the first four: the event line before the last commit line names
//! the last committed position, where its bytes lie and its hash. So an
//! open reads the last `BLOCK` bytes of each segment's index and the
//! first line of each after the first, and a block further back only
//! while it has met no commit line, which a group a crash left
//! uncommitted alone makes it do: what a lake holds does not lengthen
//! its open, and a handle's memory does not grow with the lake.
//! Afterwards a handle reads on from where its index is read, in the
//! last segment alone: one it has read to its end while a later one
//! existed is sealed, and its index is not opened again to look for new
//! lines.
//!
//! **A read** finds the line of the position it starts at by halving the
//! committed index by byte: every event line names its position, so the
//! first one after the middle says which half holds the line wanted. Within
//! `NEAR` bytes of it the read goes forward a line at a time, checks that
//! each event line is the position that follows, and reads the bytes the
//! line names. A read that starts where the segment's last one ended
//! begins at that line with no search, so a page of the store's sequential
//! reads costs one event line per event it answers and the commit lines
//! between. An index line that is short, unreadable or not the position
//! expected is a damaged index, never another event. It is found by the
//! read that meets it, and so by a read of the whole log; an open, which
//! reads an index's end, its first line and the active segment's last
//! group alone, finds there a line that names another position. A line
//! that is no JSON there, or past what is committed with no commit line
//! after it, is a crash's tear.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use std::sync::{Arc, Mutex, OnceLock};

use lakelands_api::engine::{CanonicalEvent, Frame};
use lakelands_api::error::Result;
use lakelands_api::event::{Digest, EventId, SegmentDigest};
use lakelands_api::id::Position;
use lakelands_core::log::{Block, COMMIT, Fault, Restoring, Unit, block_of, read_unit};
use sha2::{Digest as _, Sha256};

use lakelands_api::error::{Case, Detail, Doing, Error, Flaw, Left, Part, Situation};

use crate::{damaged as damaged_at, io_error};

/// How much of an index file's end is read at once.
const BLOCK: u64 = 64 * 1024;

/// How much is read at once to find where one line begins.
const LINE: u64 = 512;

/// How near the line a read starts at the halving of the index ends.
const NEAR: u64 = 8 * 1024;

/// A commit line, from the line feed of the event line it follows.
const COMMITTED: &[u8] = b"\n[\"c\"]\n";

/// What a segment's file is named instead of `jsonl` until its seal's
/// rename.
const PARTIAL: &str = "jsonl.partial";

/// One event's index line, as read from the file.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    position: u64,
    fence: u64,
    offset: u64,
    len: u64,
    id: String,
    /// The `prev` it names: a segment's first event line names it, and
    /// any other's is the hash of the event line before it.
    prev: Option<String>,
    hash: String,
}

/// One index line.
#[derive(Clone, Debug)]
enum Line {
    /// An event's.
    Event(Entry),
    /// A commit line, closing an append.
    Commit,
}

/// Where a read goes on from in a segment's index: the position the next
/// event line names, the byte its line begins at, and the hash of the
/// event before it.
#[derive(Clone, Debug, Default)]
struct Resume {
    expected: u64,
    at: u64,
    hash: Option<String>,
}

impl Resume {
    /// Reads on over `line`: an event line, its `prev` found, is answered.
    /// A short event line with no event line before it names no `prev`,
    /// and is damage. After a block's event whose line names its hash
    /// empty, the `prev` found is empty too, and the block gives it.
    fn take(&mut self, path: &Path, line: Line) -> Result<Option<Entry>> {
        let Line::Event(mut e) = line else {
            return Ok(None);
        };
        let prev = e.prev.take().or_else(|| self.hash.clone());
        e.prev = Some(prev.ok_or_else(|| damaged(path, Flaw::UnknownLine))?);
        self.expected = e.position + 1;
        self.hash = Some(e.hash.clone());
        Ok(Some(e))
    }
}

/// One segment, as a handle keeps it: its span and where to find its
/// events, not the events.
#[derive(Debug, Default)]
struct Segment {
    first: u64,
    /// How many events it has committed: positions `first..first + count`.
    count: u64,
    /// The byte where its committed events end in the segment file.
    end: u64,
    /// The last committed event's hash.
    last_hash: Option<String>,
    /// The hash its first event line names as the one before it, for a
    /// segment after the first.
    prev: Option<String>,
    /// Bytes of the index file read through its last commit line.
    index_read: u64,
    /// Whether its last committed group closes with a commit line: every
    /// group after one does (module doc).
    lined: bool,
    /// Where the last read ended.
    resume: Resume,
    /// The digest, once the segment is sealed and it was computed.
    digest: Option<Digest>,
    /// Whether the groups a refresh reads are checked before they count:
    /// the active segment's last, as a handle first reads it, until one
    /// passes (module doc).
    unproven: bool,
    /// Where its committed bytes and its index ended before its last
    /// group: what a writer's lease writes again.
    checked: (u64, u64),
    /// The bytes its committed events restore to, through the byte of the
    /// file it is measured to: each line's and each block's `raw`. The
    /// writer measures it as it recovers, an append adds its own, and any
    /// other handle measures it as it is asked
    /// ([`Log::active_raw`]).
    raw: Option<(u64, u64)>,
    /// Its digest as the writer keeps it running (module doc).
    running: Option<Running>,
}

/// A segment's digest kept running by the writer: the hash over the
/// canonical bytes of its committed events through byte `through` of its
/// file, none where one of them did not restore, which the seal then
/// reads again to say where; and the reader that keeps the block an
/// append's events were restored from.
#[derive(Debug, Default)]
struct Running {
    through: u64,
    hash: Option<Sha256>,
    restorer: lakelands_core::log::Restorer,
}

impl Running {
    /// Adds the events of an append that ends at byte `through`, each of
    /// its blocks restoring to what it was handed with where `restore`
    /// says so. One that does not is digested as the file holds it, so the
    /// seal reads the segment whole.
    fn add(&mut self, events: &[CanonicalEvent], through: u64, restore: bool) {
        self.through = through;
        if !restore {
            self.hash = None;
        }
        let Some(hash) = self.hash.as_mut() else {
            return;
        };
        for event in events {
            // As `lakelands_core::log::digest_of` restores each event.
            match self.restorer.restore_json(event) {
                Ok((_, true)) => hash.update(&event.bytes),
                Ok((restored, false)) => hash.update(lakelands_core::canonical::to_vec(&restored)),
                Err(_) => {
                    self.hash = None;
                    return;
                }
            }
            hash.update(b"\n");
        }
    }
}

impl Segment {
    /// The last committed position, if any.
    fn last(&self) -> Option<u64> {
        (self.count > 0).then(|| self.first + self.count - 1)
    }
}

/// An index line that does not say what it must: the index is damaged.
/// The path is the operator's, not the answer's.
fn damaged(_: &Path, flaw: Flaw) -> lakelands_api::Error {
    damaged_at(Part::LogIndex, None, flaw)
}

/// One index line: an event's, naming its `prev` or naming it empty, or
/// a commit line.
fn parse_line(path: &Path, line: &[u8]) -> Result<Line> {
    let not_json = |e| {
        damaged(
            path,
            Flaw::NotJson {
                detail: Detail::json(&e),
            },
        )
    };
    let parsed: serde_json::Value = serde_json::from_slice(line).map_err(not_json)?;
    match parsed.as_array().map(Vec::as_slice) {
        Some([kind]) if kind == "c" => Ok(Line::Commit),
        Some([kind, rest @ ..]) if kind == "e" => {
            let (position, fence, offset, len, id, prev, hash): (_, _, _, _, _, String, _) =
                serde_json::from_value(serde_json::Value::Array(rest.to_vec()))
                    .map_err(not_json)?;
            Ok(Line::Event(Entry {
                position,
                fence,
                offset,
                len,
                id,
                prev: (!prev.is_empty()).then_some(prev),
                hash,
            }))
        }
        _ => Err(damaged(path, Flaw::UnknownLine)),
    }
}

/// The digest of a segment's committed events as they restore from its
/// lines and blocks (`docs/log-format.md` §4.2), read a unit at a time: a
/// segment is never held whole. A unit that does not restore is damage at
/// the position it holds.
fn digest_of(dir: &Path, segment: &Segment) -> Result<Digest> {
    hash_of(dir, segment).map(|hash| Digest(lakelands_core::canonical::hex(&hash.finalize())))
}

/// [`digest_of`] before it is finished, which more events can extend.
fn hash_of(dir: &Path, segment: &Segment) -> Result<Sha256> {
    let path = segment_path(dir, segment.first);
    let reading = |e| io_error(Doing::Read, Part::Log, e);
    let file = File::open(&path).map_err(reading)?;
    let mut units = Restoring::new(std::io::BufReader::new(file.take(segment.end)), false);
    let mut hash = Sha256::new();
    let mut next = segment.first;
    loop {
        let flawed = |flaw| damaged_at(Part::Segment, Some(Position(next)), flaw);
        match units.next_event() {
            Ok(Some(event)) => {
                hash.update(&event.bytes);
                hash.update(b"\n");
                next += 1;
            }
            Ok(None) => break,
            Err(Fault::Io(e)) => return Err(reading(e)),
            Err(Fault::Short) => return Err(short(&path)),
            Err(Fault::Flaw(flaw)) => return Err(flawed(flaw)),
        }
    }
    if units.read() != segment.end {
        return Err(short(&path));
    }
    let flawed = |flaw| damaged_at(Part::Segment, Some(Position(next)), flaw);
    units.end().map_err(flawed)?;
    Ok(hash)
}

/// The bytes the units of a segment file from byte `from` to `end`
/// restore to: each line's and its line feed, each block's `raw`, its
/// stored bytes not inflated.
fn raw_of(path: &Path, from: u64, end: u64) -> Result<u64> {
    let reading = |e| io_error(Doing::Read, Part::Log, e);
    let mut file = File::open(path).map_err(reading)?;
    file.seek(SeekFrom::Start(from)).map_err(reading)?;
    let mut units = std::io::BufReader::new(file.take(end - from));
    let mut raw = 0;
    loop {
        match read_unit(&mut units) {
            Ok(Some(unit)) => raw += unit.raw(),
            Ok(None) => return Ok(raw),
            Err(Fault::Io(e)) => return Err(reading(e)),
            Err(Fault::Short) => return Err(short(path)),
            Err(Fault::Flaw(flaw)) => return Err(damaged_at(Part::Segment, None, flaw)),
        }
    }
}

/// A file of the log that ends before what is committed in it.
fn short(_: &Path) -> lakelands_api::Error {
    damaged_at(Part::Segment, None, Flaw::Truncated)
}

/// Whether the segment beginning at `first` holds each of `group`'s lines
/// and blocks whole: their bytes, the line feed after them, a block's
/// inflating to its lines, and the event each restores to hashing to the
/// hash its index line names, or its block where the line leaves it to
/// the block. A crash can leave a commit line ahead of
/// the bytes it commits (module doc).
fn whole(dir: &Path, first: u64, group: Vec<Entry>, held: &mut Option<Inflated>) -> Result<bool> {
    let reading = |e| io_error(Doing::Read, Part::Log, e);
    let file = File::open(segment_path(dir, first)).map_err(reading)?;
    let len = file.metadata().map_err(reading)?.len();
    for e in &group {
        if e.offset.saturating_add(e.len) >= len
            || bytes_at(&file, e.offset + e.len, 1).map_err(reading)? != b"\n"
        {
            return Ok(false);
        }
    }
    let mut restorer = lakelands_core::log::Restorer::default();
    // One block's entries at a time, so that the block each restored from
    // is the one `held` keeps when its events are checked, and stays held
    // for the read that follows an open.
    let mut group = group.into_iter().peekable();
    while let Some(head) = group.next() {
        let mut unit = vec![head];
        while let Some(next) = group.next_if(|n| n.offset == unit[0].offset) {
            unit.push(next);
        }
        let events = match events_at((&file, first), unit, held) {
            Err(e) if matches!(e.situation(), Some(Situation::Damaged { .. })) => return Ok(false),
            read => read?,
        };
        // An event of a block that restored has its `hash` from the block,
        // which the index line's was held to: restoring it again proves
        // nothing more.
        let restored = |e: &CanonicalEvent| {
            e.frame.is_some()
                && held.as_ref().is_some_and(|h| {
                    h.events.is_ok() && h.frame == e.frame.clone().expect("framed")
                })
        };
        for event in events.iter().filter(|e| !restored(e)) {
            let restored = restorer.restore_json(event);
            if !restored.is_ok_and(|(r, _)| lakelands_core::engines::hash_of(r) == event.hash.0) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// A block read and inflated: where its bytes begin in its segment, its
/// frame as the seam holds it, its lines, and where each event's line
/// begins among them, the one past the last too; and the hash before it
/// and each event's `id` and `hash` as the block restores them, which a
/// thin index names for none of its events but the last, or the flaw
/// that keeps it from restoring.
#[derive(Debug)]
pub(crate) struct Inflated {
    at: (u64, u64),
    frame: Arc<Frame>,
    raw: Vec<u8>,
    starts: Vec<usize>,
    prev: Digest,
    events: std::result::Result<Vec<(EventId, Digest)>, Flaw>,
}

impl Inflated {
    /// The block whose bytes, `bytes`, begin at byte `offset` of the
    /// segment beginning at `segment`, inflated.
    fn of(at: (u64, u64), bytes: Vec<u8>) -> std::result::Result<Inflated, Flaw> {
        let feed = bytes
            .iter()
            .position(|b| *b == b'\n')
            .ok_or(Flaw::NotABlock)?;
        let head = serde_json::from_slice(&bytes[..feed]).map_err(|e| Flaw::NotJson {
            detail: Detail::json(&e),
        })?;
        let (block, v) = Block::of(&head)?;
        let raw = lakelands_core::log::inflate(&block, &bytes[feed + 1..])?;
        let mut starts = vec![0];
        starts.extend(
            raw.iter()
                .enumerate()
                .filter(|(_, b)| **b == b'\n')
                .map(|(i, _)| i + 1),
        );
        let framed = raw.starts_with(b"{\"events\":");
        if framed {
            starts.remove(0);
        }
        if starts.len() as u64 != block.events + 1 {
            return Err(Flaw::BlockBytes);
        }
        let events = u32::try_from(block.events).map_err(|_| Flaw::NotABlock)?;
        let frame = Arc::new(Frame {
            first: block.first,
            events,
            bytes,
        });
        let prev = block.prev.clone();
        let events = lakelands_core::log::block_events_raw(block, v, &raw);
        let events = events.map(|(_, events)| events);
        Ok(Inflated {
            at,
            frame,
            raw,
            starts,
            prev,
            events,
        })
    }

    /// The `id`, `prev` and `hash` of the event at `position`, as the
    /// block restores them: none where it does not hold it, the flaw where
    /// it does not restore.
    fn event(&self, position: u64) -> std::result::Result<Option<(EventId, Digest, Digest)>, Flaw> {
        let events = self.events.as_ref().map_err(Clone::clone)?;
        let Some(i) =
            (position.checked_sub(self.frame.first.0)).and_then(|i| usize::try_from(i).ok())
        else {
            return Ok(None);
        };
        let Some((id, hash)) = events.get(i).cloned() else {
            return Ok(None);
        };
        let prev = match i.checked_sub(1) {
            None => self.prev.clone(),
            Some(before) => events[before].1.clone(),
        };
        Ok(Some((id, prev, hash)))
    }

    /// The line of the event at `position`, if the block holds it.
    fn line(&self, position: u64) -> Option<Vec<u8>> {
        let i = usize::try_from(position.checked_sub(self.frame.first.0)?).ok()?;
        let (from, to) = (*self.starts.get(i)?, *self.starts.get(i + 1)?);
        Some(self.raw[from..to - 1].to_vec())
    }
}

/// The events `entries` of the segment beginning at `first` name, their
/// `prev` found, read from the segment file `file`: each line's bytes,
/// and each block's once, inflated and restored, the last one kept in
/// `held` for the read after. A block's event takes its `id`, `prev` and
/// `hash` from the block; what its index line names of them must agree.
fn events_at(
    (file, first): (&File, u64),
    entries: Vec<Entry>,
    held: &mut Option<Inflated>,
) -> Result<Vec<CanonicalEvent>> {
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let position = Position(e.position);
        let flawed = |flaw| damaged_at(Part::Segment, Some(position), flaw);
        let read = |from, len| {
            bytes_at(file, from, len).map_err(|err| match err.kind() {
                io::ErrorKind::UnexpectedEof => flawed(Flaw::Truncated),
                _ => io_error(Doing::Read, Part::Log, err),
            })
        };
        let at = (first, e.offset);
        if !held.as_ref().is_some_and(|h| h.at == at) {
            let bytes = read(e.offset, e.len)?;
            match bytes.starts_with(b"{\"block\":") {
                false => {
                    let id = match e.id.is_empty() {
                        true => id_in(&bytes, &e.hash),
                        false => e.id,
                    };
                    out.push(CanonicalEvent {
                        position,
                        id: EventId(id),
                        prev: Digest(e.prev.unwrap_or_default()),
                        hash: Digest(e.hash),
                        fence: e.fence,
                        bytes,
                        frame: None,
                    });
                    continue;
                }
                true => *held = Some(Inflated::of(at, bytes).map_err(flawed)?),
            }
        }
        let h = held.as_ref().ok_or_else(|| flawed(Flaw::Disagrees))?;
        let bytes = h.line(e.position).ok_or_else(|| flawed(Flaw::Disagrees))?;
        let line_prev = e.prev.unwrap_or_default();
        let whole = !(e.id.is_empty() || e.hash.is_empty() || line_prev.is_empty());
        let (id, prev, hash) = match h.event(e.position) {
            // A block that does not restore to what it was handed with was
            // indexed whole, and is given back as handed.
            _ if whole => (EventId(e.id), Digest(line_prev), Digest(e.hash)),
            Err(flaw) => return Err(flawed(flaw)),
            Ok(None) => return Err(flawed(Flaw::Disagrees)),
            Ok(Some((id, prev, hash))) => {
                // An empty member is one the index leaves to the block.
                let named = |line: &str, block: &str| line.is_empty() || line == block;
                if !named(&e.id, &id.0) || !named(&e.hash, &hash.0) || !named(&line_prev, &prev.0) {
                    return Err(flawed(Flaw::Disagrees));
                }
                (id, prev, hash)
            }
        };
        out.push(CanonicalEvent {
            position,
            id,
            prev,
            hash,
            fence: e.fence,
            bytes,
            frame: Some(h.frame.clone()),
        });
    }
    Ok(out)
}

/// The `id` an event's line holds, where its index line names it empty.
/// Canonical order puts it right after the top-level `hash`, whose value
/// the index line holds; a line where it is not found so, or holds an
/// escape, is parsed. A line that holds none answers it empty, which the
/// store's check of the event it restores refuses.
fn id_in(line: &[u8], hash: &str) -> String {
    let after = format!("\"hash\":\"{hash}\",\"id\":\"");
    let at = line
        .windows(after.len())
        .position(|w| w == after.as_bytes());
    let rest = at.map(|at| &line[at + after.len()..]);
    let id = rest.and_then(|r| r.iter().position(|b| *b == b'"').map(|end| &r[..end]));
    match id.filter(|id| !id.contains(&b'\\')) {
        Some(id) => String::from_utf8_lossy(id).into_owned(),
        None => serde_json::from_slice::<serde_json::Value>(line)
            .ok()
            .and_then(|v| v.get("id")?.as_str().map(str::to_owned))
            .unwrap_or_default(),
    }
}

/// The `len` bytes of `file` from `from` on.
fn bytes_at(mut file: &File, from: u64, len: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; len as usize];
    file.seek(SeekFrom::Start(from))?;
    file.read_exact(&mut bytes).map(|()| bytes)
}

/// Up to `len` bytes of the file at `path` from byte `from`: fewer where
/// it ends first.
fn held_at(path: &Path, from: u64, len: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|mut file| file.seek(SeekFrom::Start(from)).map(|_| file))
        .and_then(|file| file.take(len).read_to_end(&mut bytes))
        .map_err(|e| io_error(Doing::Read, Part::Log, e))?;
    Ok(bytes)
}

/// One index line, an event line checked to name `expected`.
fn parse_at(path: &Path, line: &[u8], expected: u64) -> Result<Line> {
    let line = parse_line(path, line)?;
    let found = match &line {
        Line::Event(e) => e.position,
        Line::Commit => return Ok(line),
    };
    if found != expected {
        let (expected, found) = (Position(expected), Some(Position(found)));
        return Err(damaged(path, Flaw::Position { expected, found }));
    }
    Ok(line)
}

/// Where `wanted` last begins in the first `end` bytes of `file`, read
/// `step` bytes at a time from the end and never whole: after a crash the
/// lines without a commit line can be most of the active segment's index.
/// The steps overlap by `wanted` less a byte, so what lies across two is
/// found.
fn last_of(mut file: &File, mut end: u64, wanted: &[u8], step: u64) -> io::Result<Option<u64>> {
    loop {
        let at = end.saturating_sub(step);
        let mut block = Vec::new();
        file.seek(SeekFrom::Start(at))?;
        file.take(end - at).read_to_end(&mut block)?;
        if let Some(i) = block.windows(wanted.len()).rposition(|w| w == wanted) {
            return Ok(Some(at + i as u64));
        }
        if at == 0 {
            return Ok(None);
        }
        end = at + wanted.len() as u64 - 1;
    }
}

/// What the end of its index says of a segment this handle has not read:
/// the event line before a commit line names the last position committed
/// through it, where its bytes end and its hash. The commit line is the
/// last, or the one before it where the segment's last group is to be
/// checked: the lines after it are read as a later append's are. An index
/// that holds no such commit line says nothing.
fn read_end(path: &Path, mut file: &File, lines: &Path, segment: &mut Segment) -> Result<()> {
    let reading = |e| io_error(Doing::Read, Part::Log, e);
    let mut len = file.metadata().map_err(reading)?.len();
    if segment.unproven {
        len = last_of(file, len, COMMITTED, BLOCK)
            .map_err(reading)?
            .unwrap_or(0);
    }
    let Some(feed) = last_of(file, len, COMMITTED, BLOCK).map_err(reading)? else {
        return Ok(());
    };
    let begins = last_of(file, feed, b"\n", LINE).map_err(reading)?;
    let begins = begins.map_or(0, |at| at + 1);
    let mut line = vec![0; (feed + 1 - begins) as usize];
    file.seek(SeekFrom::Start(begins))
        .and_then(|_| file.read_exact(&mut line))
        .map_err(reading)?;
    let last = match parse_line(path, &line)? {
        Line::Event(e) if e.position >= segment.first => e,
        _ => return Err(damaged(path, Flaw::CommitWithoutEvent)),
    };
    // The group's event lines begin after the commit line before it; its
    // commit line in the segment, where it closes with one, holds them
    // (`commit_of`).
    let group = last_of(file, feed, COMMITTED, BLOCK).map_err(reading)?;
    let group = feed + 1 - group.map_or(0, |at| at + COMMITTED.len() as u64);
    let ends = last.offset + last.len + 1;
    segment.lined = held_at(lines, ends, 1)? == b"[";
    segment.count = last.position - segment.first + 1;
    segment.end = ends + if segment.lined { group + 8 } else { 0 };
    segment.last_hash = Some(last.hash);
    segment.index_read = feed + COMMITTED.len() as u64;
    segment.checked = (segment.end, segment.index_read);
    Ok(())
}

/// The hash the first event line of a segment's index names as the one
/// before it: the last of the segment before, which [`Log::follows`]
/// holds it to. An index with no whole first line names none.
fn first_prev(path: &Path, mut file: &File, first: u64) -> Result<Option<String>> {
    let reading = |e| io_error(Doing::Read, Part::Log, e);
    file.seek(SeekFrom::Start(0)).map_err(reading)?;
    let mut line = Vec::new();
    let mut lines = std::io::BufReader::new(file);
    lines.read_until(b'\n', &mut line).map_err(reading)?;
    if line.last() != Some(&b'\n') {
        return Ok(None);
    }
    match parse_at(path, &line, first)? {
        Line::Event(e) => Ok(e.prev),
        Line::Commit => Ok(None),
    }
}

/// Where a read of position `start` in a segment's committed index goes
/// on from: the segment's first line, or the line after a commit line
/// whose event line before it names a position before `start`, as the
/// position that follows, the byte the line begins at, and that event
/// line's hash, the line wanted no more than `NEAR` bytes and an append's
/// lines after it.
fn line_near(path: &Path, mut file: &File, segment: &Segment, start: u64) -> Result<Resume> {
    // The line wanted begins at `found.at` or after it, and at `end` or
    // before it.
    let (mut found, mut end) = (
        Resume {
            expected: segment.first,
            ..Resume::default()
        },
        segment.index_read - 1,
    );
    while end.saturating_sub(found.at) > NEAR {
        let middle = found.at + (end - found.at) / 2;
        file.seek(SeekFrom::Start(middle))
            .map_err(|e| io_error(Doing::Read, Part::Log, e))?;
        let mut lines = std::io::BufReader::new(file);
        let (mut at, mut line, mut last) = (middle, Vec::new(), None::<Entry>);
        let landed = loop {
            let begins = at;
            line.clear();
            at += lines
                .read_until(b'\n', &mut line)
                .map_err(|e| io_error(Doing::Read, Part::Log, e))? as u64;
            if at == begins || begins > end {
                break None;
            }
            // The first line read is the rest of the one `middle` lies in.
            if begins == middle {
                continue;
            }
            match parse_line(path, &line)? {
                Line::Commit => {
                    if let Some(e) = last.take() {
                        break Some(Resume {
                            expected: e.position + 1,
                            at,
                            hash: Some(e.hash),
                        });
                    }
                }
                Line::Event(e) => last = Some(e),
            }
        };
        match landed {
            Some(line) if line.expected <= start => found = line,
            _ => end = middle,
        }
    }
    Ok(found)
}

/// What a harness has called with each path flushed ([`on_flush`]).
static FLUSHED: OnceLock<fn(&Path)> = OnceLock::new();

/// Have `hook` called with each file and directory of a log a flush made
/// durable, for the process, as the conformance suite counts them.
#[doc(hidden)]
pub fn on_flush(hook: fn(&Path)) {
    let _ = FLUSHED.set(hook);
}

/// Say that `path` was flushed ([`on_flush`]).
pub(crate) fn flushed(path: &Path) {
    if let Some(hook) = FLUSHED.get() {
        hook(path);
    }
}

/// Flush a file of the log: its data to the medium, on macOS past the
/// drive's cache too, the one flush an append waits for.
fn flush(_: &Path, file: &File) -> io::Result<()> {
    file.sync_data()
}

/// A write of the log's files; an error says whether a flush failed.
type Put = std::result::Result<(), (io::Error, bool)>;

/// One lake's log, as this handle has read it.
#[derive(Debug)]
pub(crate) struct Log {
    dir: PathBuf,
    segments: Vec<Segment>,
    /// How many segments a refresh that did not fail has read to their end
    /// while a later one was listed: they are sealed, their indexes do not
    /// change, and they are not opened again to look for new lines.
    sealed: usize,
    /// How a file of the log is synced: `sync_data`, a fault in a test.
    sync: fn(&Path, &File) -> io::Result<()>,
    /// Whether a sync failed on this handle and writing it again failed
    /// too: it writes nothing more (module doc).
    unsynced: bool,
    /// How many of the active segment's two files, counted from the index,
    /// are written past their last flush: 1 after an append, which flushes
    /// the segment, 2 after a lone `lease_taken`, which flushes none
    /// (module doc).
    pub(crate) owed: u8,
    /// Set by `take_lease` to the fence of the lease it answered; cleared by
    /// the first append, a `seal` or an import: that append is `lease_taken`.
    pub(crate) opened: Option<u64>,
    /// The block the last read inflated, which the next read most often
    /// goes on in.
    held: Option<Inflated>,
    /// Where it is `Some`, the handle keeps there the group its refresh
    /// checked whole, for the next handle on its directory ([`ends`]).
    proven: Option<Option<Proven>>,
}

/// The most bytes a group can span and be kept as [`Proven`]: a larger
/// one is checked again.
const PROVEN_BYTES: u64 = 4 << 20;

/// How many groups are kept as [`Proven`] at once, of as many
/// directories: an ends read whose open never followed leaves its group
/// behind, and the oldest goes.
const PROVEN_KEPT: usize = 4;

/// The groups handles that read a log's ends checked whole, which the
/// next handle on the same directory takes.
// INTERIM: lakelands#2091 — goes when the store passes its handle on from the ends read.
static PROVEN: Mutex<Vec<Proven>> = Mutex::new(Vec::new());

/// A group of the active segment that a handle checked whole ([`whole`]):
/// the directory and the segment, the group's index lines, and the
/// segment's bytes they span, from byte `from` up to the line feed after
/// the last. The check is a function of those lines and bytes alone, so a
/// handle that finds both again needs it no more; the block the handle
/// read last, where it lies among those bytes, is taken with it.
#[derive(Debug)]
struct Proven {
    dir: PathBuf,
    first: u64,
    group: Vec<Entry>,
    from: u64,
    bytes: Vec<u8>,
    held: Option<Inflated>,
}

impl Proven {
    /// The bytes of the segment beginning at `first` that `group` spans,
    /// where they are few enough to keep and all there.
    fn span(dir: &Path, first: u64, group: &[Entry]) -> Option<(u64, Vec<u8>)> {
        let from = group.iter().map(|e| e.offset).min()?;
        let to = group.iter().map(|e| e.offset + e.len + 1).max()?;
        if to - from > PROVEN_BYTES {
            return None;
        }
        let file = File::open(segment_path(dir, first)).ok()?;
        Some((from, bytes_at(&file, from, to - from).ok()?))
    }

    /// Keep `self` for the next handle on its directory, in place of any
    /// one kept for it before.
    fn keep(self) {
        let mut kept = PROVEN.lock().unwrap_or_else(|e| e.into_inner());
        kept.retain(|p| p.dir != self.dir);
        if kept.len() >= PROVEN_KEPT {
            kept.remove(0);
        }
        kept.push(self);
    }

    /// Whether a handle on `dir` checked `group` of the segment beginning
    /// at `first` whole over the bytes it spans now, and if so the block
    /// it read last among them. What is kept for `dir` is taken either
    /// way: it serves one handle.
    fn take(dir: &Path, first: u64, group: &[Entry]) -> Option<Option<Inflated>> {
        let proven = {
            let mut kept = PROVEN.lock().unwrap_or_else(|e| e.into_inner());
            let at = kept.iter().position(|p| p.dir == dir)?;
            kept.remove(at)
        };
        if proven.first != first || proven.group != group {
            return None;
        }
        let (from, bytes) = Proven::span(dir, first, group)?;
        if from != proven.from || bytes != proven.bytes {
            return None;
        }
        let to = from + bytes.len() as u64;
        let among = |h: &Inflated| h.at.0 == first && (from..to).contains(&h.at.1);
        Some(proven.held.filter(among))
    }
}

/// Whether `group` of the segment beginning at `first` is whole
/// ([`whole`]), taken from a handle on `dir` that checked the same lines
/// over the same bytes where one did ([`Proven`]). One checked here is
/// kept in `proven` where it is `Some`.
fn proved(
    (dir, first): (&Path, u64),
    group: Vec<Entry>,
    held: &mut Option<Inflated>,
    proven: Option<&mut Option<Proven>>,
) -> Result<bool> {
    if let Some(block) = Proven::take(dir, first, &group) {
        if block.is_some() {
            *held = block;
        }
        return Ok(true);
    }
    let kept = proven.is_some().then(|| group.clone());
    if !whole(dir, first, group, held)? {
        return Ok(false);
    }
    if let (Some(proven), Some(group)) = (proven, kept)
        && let Some((from, bytes)) = Proven::span(dir, first, &group)
    {
        let dir = dir.to_owned();
        let held = None;
        *proven = Some(Proven {
            dir,
            first,
            group,
            from,
            bytes,
            held,
        });
    }
    Ok(true)
}

fn segment_path(dir: &Path, first: u64) -> PathBuf {
    dir.join("log").join(format!("{first:020}.jsonl"))
}

fn index_path(dir: &Path, first: u64) -> PathBuf {
    dir.join("index").join(format!("{first:020}.idx"))
}

/// The names in `dir`. An entry that cannot be read fails the listing: a
/// segment passed over would be read as absent, and its index removed.
fn names(dir: &Path) -> Result<Vec<String>> {
    let read = fs::read_dir(dir).and_then(Iterator::collect::<io::Result<Vec<_>>>);
    let entries = read.map_err(|e| io_error(Doing::Read, Part::Log, e))?;
    let names = entries.iter().map(|e| e.file_name().into_string().ok());
    Ok(names.flatten().collect())
}

/// Sync a directory, so a file created in it survives a crash.
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Whether `dir` holds a segment file. A directory that holds a
/// projection and none is refused: the projection is made after the
/// first segment, so no crash leaves the two so, and what is there is a
/// lake that lost its log. The projection is looked for first and the
/// segments second, the reverse of the order a making writes them in:
/// beside a lake being made, whoever finds the projection finds its
/// segment. Asked before anything is read or made in the directory.
pub(crate) fn kept(dir: &Path) -> Result<bool> {
    let projection = dir.join("projection.db").is_file();
    let log = dir.join("log");
    let segments = log.is_dir() && names(&log)?.iter().any(|n| n.ends_with(".jsonl"));
    if projection && !segments {
        return Err(damaged_at(Part::Log, None, Flaw::NoSegmentFile));
    }
    Ok(segments)
}

/// The first and the last committed event of the log in `dir`, read
/// from its files alone: no file is made or changed, and a directory
/// with no log answers none.
pub(crate) fn ends(dir: &Path) -> Result<Option<(CanonicalEvent, CanonicalEvent)>> {
    if !kept(dir)? {
        return Ok(None);
    }
    let mut log = Log::opened(dir, false, true)?;
    let Some((tip, _)) = log.tip() else {
        return Ok(None);
    };
    let mut at = |position| log.read(position, 1).map(|mut e| e.pop());
    let ends = at(Position(0))?.zip(at(tip)?);
    if let Some(mut proven) = log.proven.take().flatten() {
        proven.held = log.held.take();
        proven.keep();
    }
    Ok(ends)
}

/// The lines `events` add to a segment file from byte `offset` on, each
/// block's bytes once, before its first event's index line, and their
/// index lines, closed by one commit line. An event a line holds names
/// its `id` empty in the index, which the line holds (module doc). One a
/// block holds names its `id` empty too, and its `hash` but at the
/// block's last event, whose hash is the block's: the block restores
/// both; its offset and length are the block's. A block that does not
/// restore to what its events were handed with names both for each of
/// them, so that it is read back as it was handed. An index line names
/// `prev` where the event is its segment's first, at `first`; any other's
/// is the hash of the event before it. The last of the three is whether
/// every block restores so.
fn lines_of(events: &[CanonicalEvent], mut offset: u64, first: u64) -> (Vec<u8>, Vec<u8>, bool) {
    let (mut lines, mut index, mut block) = (Vec::new(), Vec::new(), (offset, 0, true));
    let mut restore = true;
    for event in events {
        let (at, len, last) = match &event.frame {
            Some(frame) => {
                if frame.first == event.position {
                    lines.extend_from_slice(&frame.bytes);
                    lines.push(b'\n');
                    block = (offset, frame.bytes.len() as u64, restores(frame, events));
                    restore &= block.2;
                    offset += block.1 + 1;
                }
                let last = frame.first.0 + u64::from(frame.events) - 1;
                (block.0, block.1, event.position.0 == last || !block.2)
            }
            None => {
                lines.extend_from_slice(&event.bytes);
                lines.push(b'\n');
                let len = event.bytes.len() as u64;
                offset += len + 1;
                (offset - len - 1, len, true)
            }
        };
        let (position, fence) = (event.position.0, event.fence);
        let hash = if last { &event.hash.0[..] } else { "" };
        let prev = if position == first {
            &event.prev.0[..]
        } else {
            ""
        };
        let id = if event.frame.is_some() && !block.2 {
            &event.id.0[..]
        } else {
            ""
        };
        let line = serde_json::json!(["e", position, fence, at, len, id, prev, hash]);
        index.extend_from_slice(line.to_string().as_bytes());
        index.push(b'\n');
    }
    if !index.is_empty() {
        lines.extend_from_slice(&commit_of(&index));
    }
    index.extend_from_slice(&COMMITTED[1..]);
    (lines, index, restore)
}

/// A group's index lines and their entries, from its commit line in the
/// segment, read on by `walk`; none where the line does not hold them as
/// [`commit_of`] writes them.
fn group_of(index: &Path, line: &[u8], walk: &mut Resume) -> Option<(Vec<u8>, Vec<Entry>)> {
    let value: serde_json::Value = serde_json::from_slice(line).ok()?;
    let held = value.get(1)?.as_array()?.iter();
    let lines: Vec<u8> = held.flat_map(|l| format!("{l}\n").into_bytes()).collect();
    if lines.is_empty() || commit_of(&lines) != [line, b"\n"].concat() {
        return None;
    }
    let mut entries = Vec::new();
    for line in lines.split_inclusive(|&b| b == b'\n') {
        let parsed = parse_at(index, line, walk.expected).ok()?;
        entries.extend(walk.take(index, parsed).ok()?);
    }
    (!entries.is_empty()).then_some((lines, entries))
}

/// The commit line that closes a group in its segment, from the group's
/// index lines: one array holding them, which a writer that finds the
/// index short of it writes into the index again (module doc).
fn commit_of(index: &[u8]) -> Vec<u8> {
    let mut line = b"[\"c\",[".to_vec();
    let body = index.strip_suffix(b"\n").unwrap_or(index);
    line.extend(body.iter().map(|&b| if b == b'\n' { b',' } else { b }));
    line.extend_from_slice(b"]]\n");
    line
}

/// Whether the block `frame` holds restores to the `id`, `prev` and
/// `hash` its events among `events` were handed with.
fn restores(frame: &Arc<Frame>, events: &[CanonicalEvent]) -> bool {
    let Ok((block, restored)) = lakelands_core::log::block_events(frame) else {
        return false;
    };
    let held = |e: &&CanonicalEvent| {
        (e.frame.as_ref()).is_some_and(|f| Arc::ptr_eq(f, frame) || f == frame)
    };
    let held: Vec<&CanonicalEvent> = events.iter().filter(held).collect();
    held.first().is_some_and(|e| e.prev == block.prev)
        && held.len() == restored.len()
        && (held.iter().zip(&restored)).all(|(e, (id, hash))| e.id == *id && e.hash == *hash)
}

impl Log {
    /// The log in `dir`. `make` makes its two directories and the first,
    /// empty segment: it is asked only where `dir` holds no segment file
    /// ([`kept`]), so nothing is made beside a log that is there.
    pub(crate) fn open(dir: &Path, make: bool) -> Result<Log> {
        Log::opened(dir, make, false)
    }

    /// The log in `dir`, as [`Log::open`] gives it, keeping the group its
    /// refresh checks whole where `prove` ([`Proven`]).
    fn opened(dir: &Path, make: bool, prove: bool) -> Result<Log> {
        let mut log = Log {
            dir: dir.to_owned(),
            segments: Vec::new(),
            sealed: 0,
            sync: flush,
            unsynced: false,
            owed: 0,
            opened: None,
            held: None,
            proven: prove.then_some(None),
        };
        if make {
            for sub in ["log", "index"] {
                let d = dir.join(sub);
                fs::create_dir_all(&d).map_err(|e| io_error(Doing::Create, Part::Log, e))?;
            }
            log.start_segment(0)?;
        }
        log.refresh()?;
        Ok(log)
    }

    /// Create the files of a new lake's first segment, empty.
    fn start_segment(&self, first: u64) -> Result<()> {
        for path in [segment_path(&self.dir, first), index_path(&self.dir, first)] {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|f| f.sync_all())
                .map_err(|e| io_error(Doing::Create, Part::Log, e))
                .map(|()| flushed(&path))?;
        }
        ["log", "index"].iter().try_for_each(|sub| {
            let dir = self.dir.join(sub);
            let synced = sync_dir(&dir).map_err(|e| io_error(Doing::Sync, Part::Log, e));
            synced.map(|()| flushed(&dir))
        })
    }

    /// The first positions of the segment files, in order.
    fn files(&self) -> Result<Vec<u64>> {
        let mut firsts: Vec<u64> = names(&self.dir.join("log"))?
            .iter()
            .filter_map(|name| {
                let stem = name.strip_suffix(".jsonl")?;
                (stem.len() == 20).then(|| stem.parse().ok())?
            })
            .collect();
        firsts.sort_unstable();
        Ok(firsts)
    }

    /// Read what other handles committed since this one last looked.
    pub(crate) fn refresh(&mut self) -> Result<()> {
        for first in self.files()? {
            if !self.segments.iter().any(|s| s.first == first) {
                self.segments.push(Segment {
                    first,
                    resume: Resume {
                        expected: first,
                        ..Resume::default()
                    },
                    ..Segment::default()
                });
            }
        }
        let count = self.segments.len();
        for (at, segment) in (self.sealed..).zip(&mut self.segments[self.sealed..]) {
            let path = index_path(&self.dir, segment.first);
            let mut file = match File::open(&path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // Only a lake's first segment, still empty, has none
                    // (module doc): any other lost its index. A making
                    // writes the index before the segment's first line,
                    // so the segment's length is read first and the index
                    // looked for again after it: beside a lake being
                    // made, whoever finds lines finds their index.
                    let lines = segment_path(&self.dir, segment.first);
                    let held = fs::metadata(&lines)
                        .map_err(|e| io_error(Doing::Read, Part::Log, e))?
                        .len();
                    if segment.first == 0 && held == 0 {
                        continue;
                    }
                    match File::open(&path) {
                        Ok(f) => f,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            let name = lines.file_name().unwrap_or_default();
                            let name = name.to_string_lossy().into_owned();
                            return Err(damaged(&path, Flaw::IndexMissing { name }));
                        }
                        Err(e) => return Err(io_error(Doing::Read, Part::Log, e)),
                    }
                }
                Err(e) => return Err(io_error(Doing::Read, Part::Log, e)),
            };
            if segment.first > 0 && segment.prev.is_none() {
                segment.prev = first_prev(&path, &file, segment.first)?;
            }
            if segment.index_read == 0 {
                // The active segment's last group is read below, as a later
                // append's is, and checked (module doc).
                segment.unproven = at + 1 == count;
                read_end(
                    &path,
                    &file,
                    &segment_path(&self.dir, segment.first),
                    segment,
                )?;
            }
            file.seek(SeekFrom::Start(segment.index_read))
                .map_err(|e| io_error(Doing::Read, Part::Log, e))?;
            // What follows is read a line at a time, never whole: after a
            // crash it can be most of the active segment.
            let mut tail = std::io::BufReader::new(file);
            let mut line = Vec::new();
            // What the lines since the last commit line add, kept until
            // their commit line is read: a group never committed is no
            // event.
            let mut pending = 0u64;
            let mut last: Option<Entry> = None;
            // The group's lines, kept only while they are to be checked.
            let mut group = Vec::new();
            let mut walk = Resume {
                hash: segment.last_hash.clone(),
                ..Resume::default()
            };
            // The group's event lines, kept while its commit line in the
            // segment is to be checked against them.
            let mut lines = Vec::new();
            let mut read = 0u64;
            loop {
                line.clear();
                let n = tail
                    .read_until(b'\n', &mut line)
                    .map_err(|e| io_error(Doing::Read, Part::Log, e))?;
                if n == 0 || line.last() != Some(&b'\n') {
                    break;
                }
                read += line.len() as u64;
                let expected = segment.first + segment.count + pending;
                let parsed = parse_at(&path, &line, expected);
                // A line that is no JSON in the active segment is one a
                // crash tore: its index is owed a flush until a seal pays
                // it, and what it holds from there on is the writer's to
                // write again from the segment (module doc). In a sealed
                // segment, and a line that names another position, it
                // stays damage.
                let torn = |e: &lakelands_api::Error| {
                    matches!(
                        e.situation(),
                        Some(Situation::Damaged {
                            flaw: Flaw::NotJson { .. } | Flaw::UnknownLine,
                            ..
                        })
                    )
                };
                if at + 1 == count && parsed.as_ref().is_err_and(torn) {
                    break;
                }
                match parsed? {
                    Line::Commit => {
                        let ends = last.as_ref().map(|e| e.offset + e.len + 1);
                        // The group's commit line in the segment: its event
                        // lines, comma-joined, in `["c",[` and `]]`. Where
                        // the segment holds none, the group is one written
                        // before them, and every group before it too.
                        let commit = commit_of(&lines);
                        let lines_at = segment_path(&self.dir, segment.first);
                        let held = match ends {
                            Some(at) => held_at(&lines_at, at, commit.len() as u64)?,
                            None => Vec::new(),
                        };
                        let lined = held.first() == Some(&b'[');
                        if segment.unproven {
                            let taken = std::mem::take(&mut group);
                            let at = (self.dir.as_path(), segment.first);
                            let closed =
                                ends.is_none() || held == commit || !(lined || segment.lined);
                            if !closed || !proved(at, taken, &mut self.held, self.proven.as_mut())?
                            {
                                break;
                            }
                            segment.unproven = false;
                        }
                        lines.clear();
                        segment.checked = (segment.end, segment.index_read);
                        segment.count += pending;
                        if let (Some(e), Some(at)) = (last.take(), ends) {
                            segment.end = at + if lined { commit.len() as u64 } else { 0 };
                            segment.lined = lined;
                            segment.last_hash = Some(e.hash);
                        }
                        segment.index_read += read;
                        pending = 0;
                        read = 0;
                    }
                    parsed => {
                        lines.extend_from_slice(&line);
                        let line = parsed;
                        pending += u64::from(matches!(line, Line::Event(_)));
                        if segment.unproven
                            && let Some(e) = walk.take(&path, line.clone())?
                        {
                            group.push(e);
                        }
                        if let Line::Event(e) = line {
                            last = Some(e);
                        }
                    }
                }
            }
        }
        self.follows()?;
        self.sealed = self.segments.len().saturating_sub(1);
        Ok(())
    }

    /// Refuses a log whose segments do not follow each other: the first
    /// begins at position 0, each later one at the position after the
    /// last of the one before it, and its first event names that one's
    /// hash. A seal leaves them so, so a log that is otherwise lost a
    /// sealed segment or holds another log's. Asked of the segments a
    /// refresh read, from what a handle holds of each.
    fn follows(&self) -> Result<()> {
        let gap = |expected: u64, found: u64| {
            let (expected, found) = (Position(expected), Some(Position(found)));
            damaged_at(Part::Log, None, Flaw::Position { expected, found })
        };
        match self.segments.first() {
            Some(s) if s.first != 0 => return Err(gap(0, s.first)),
            _ => {}
        }
        for pair in self.segments[self.sealed..].windows(2) {
            let (before, next) = (&pair[0], &pair[1]);
            if before.first + before.count != next.first {
                return Err(gap(before.first + before.count, next.first));
            }
            if next.prev.is_some() && next.prev != before.last_hash {
                let at = Some(Position(next.first));
                return Err(damaged_at(Part::Log, at, Flaw::PrevHash));
            }
        }
        Ok(())
    }

    /// Read what is committed, then cut off what lies past it in the
    /// active segment. Only the writer does this, holding the lease, and
    /// not on a handle that writes nothing more: one whose append's sync
    /// failed and whose second write of that group then failed in any
    /// way, before its sync or at it
    /// (`docs/decisions/060-an-append-syncs-its-two-files-at-once.md`).
    pub(crate) fn recover(&mut self) -> Result<()> {
        if self.unsynced {
            return Err(Error::unavailable(Situation::Unsynced));
        }
        self.refresh()?;
        if self.derive()? {
            self.refresh()?;
        }
        self.cut()?;
        self.measure()?;
        self.run();
        Ok(())
    }

    /// Writes into the active segment's index the groups its segment
    /// commits past what the index does: a power cut can lose the index
    /// lines an append did not wait for, never the segment's, which
    /// closes each group with them (module doc). A group counts only
    /// whole: its commit line read through its line feed, its lines naming
    /// the positions that follow and the bytes from the last group's end
    /// to the commit line, and its events restoring to the hashes they
    /// name. The first that does not ends what is derived, and the cut
    /// takes the rest. Whether any group was.
    fn derive(&mut self) -> Result<bool> {
        let (dir, reading) = (self.dir.clone(), |e| io_error(Doing::Read, Part::Log, e));
        let Some(active) = self.segments.last() else {
            return Ok(false);
        };
        let (first, index) = (active.first, index_path(&dir, active.first));
        let Ok(mut file) = File::open(segment_path(&dir, first)) else {
            return Ok(false);
        };
        file.seek(SeekFrom::Start(active.end)).map_err(reading)?;
        let (mut units, mut start, mut derived) =
            (io::BufReader::new(file), active.end, Vec::new());
        let mut walk = Resume {
            expected: first + active.count,
            hash: active.last_hash.clone(),
            ..Resume::default()
        };
        while let Ok(Some(Unit::Line(line) | Unit::Block(_, _, line, _))) = read_unit(&mut units) {
            let at = units.stream_position().map_err(reading)?;
            if !line.starts_with(COMMIT) {
                continue;
            }
            let Some((lines, group)) = group_of(&index, &line, &mut walk) else {
                break;
            };
            let last = &group[group.len() - 1];
            if group[0].offset != start
                || last.offset + last.len + line.len() as u64 + 2 != at
                || !proved((&dir, first), group, &mut self.held, None)?
            {
                break;
            }
            derived.extend_from_slice(&lines);
            derived.extend_from_slice(&COMMITTED[1..]);
            start = at;
        }
        if derived.is_empty() {
            return Ok(false);
        }
        let read = active.index_read;
        let opened = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&index);
        opened
            .and_then(|mut file| {
                file.set_len(read)?;
                file.seek(SeekFrom::Start(read))?;
                file.write_all(&derived)?;
                file.sync_data()
            })
            .map_err(|e| io_error(Doing::Write, Part::Log, e))?;
        flushed(&index);
        Ok(true)
    }

    /// Starts the active segment's running digest where the writer does
    /// not keep it through the segment's committed end: an empty segment
    /// is kept from its first event; one already holding events is kept
    /// none, and its seal reads it whole, as it does where another handle
    /// appended since. Events that do not restore are refused by the seal.
    fn run(&mut self) {
        let Some(active) = self.segments.last_mut() else {
            return;
        };
        if active
            .running
            .as_ref()
            .is_some_and(|r| r.through == active.end)
        {
            return;
        }
        // A segment already holding events is not read here: its digest is
        // left to the seal, which reads it whole where it is asked for, as
        // it does one that did not restore.
        let hash = (active.end == 0).then(Sha256::new);
        active.running = Some(Running {
            through: active.end,
            hash,
            ..Running::default()
        });
    }

    /// Measures what the active segment's committed events restore to
    /// where this handle has not: from the byte it measured through, or
    /// from the segment's first where it measured none or past its end.
    fn measure(&mut self) -> Result<()> {
        let Some(active) = self.segments.last_mut() else {
            return Ok(());
        };
        let (through, raw) = active
            .raw
            .filter(|(t, _)| *t <= active.end)
            .unwrap_or((0, 0));
        let more = match through < active.end {
            true => raw_of(&segment_path(&self.dir, active.first), through, active.end)?,
            false => 0,
        };
        active.raw = Some((active.end, raw + more));
        Ok(())
    }

    /// Cut the active segment's two files back to their committed lengths,
    /// as this handle has read them: the index first, which commits
    /// nothing the segment then loses. A file shorter than that is
    /// refused as damaged, a segment before either file is cut.
    fn cut(&self) -> Result<()> {
        let Some(active) = self.segments.last() else {
            return Ok(());
        };
        let lines = segment_path(&self.dir, active.first);
        let held = fs::metadata(&lines).ok().filter(fs::Metadata::is_file);
        if held.is_some_and(|m| m.len() < active.end) {
            return Err(short(&lines));
        }
        for (path, len) in [
            (index_path(&self.dir, active.first), active.index_read),
            (segment_path(&self.dir, active.first), active.end),
        ] {
            // A crash between creating a segment and its index leaves no
            // index; the writer creates it empty.
            let file = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .map_err(|e| io_error(Doing::Open, Part::Log, e))?;
            let now = file
                .metadata()
                .map_err(|e| io_error(Doing::Read, Part::Log, e))?
                .len();
            if now < len {
                return Err(short(&path));
            }
            if now > len {
                file.set_len(len)
                    .and_then(|()| file.sync_all())
                    .map_err(|e| io_error(Doing::Truncate, Part::Log, e))?;
                flushed(&path);
            }
        }
        Ok(())
    }

    /// The bytes the active segment's committed events restore to, through
    /// what this handle last read: each line's and each block's `raw`
    /// (`docs/log-format.md` §1.5). A writer measures them as it recovers
    /// and adds each append's; any other handle measures what it has not
    /// as it is asked, and answers none where that read fails.
    pub(crate) fn active_raw(&mut self) -> Option<u64> {
        self.measure().ok()?;
        self.segments.last()?.raw.map(|(_, raw)| raw)
    }

    /// The last event's position and hash.
    pub(crate) fn tip(&self) -> Option<(Position, Digest)> {
        self.segments
            .iter()
            .rev()
            .find_map(|s| Some((Position(s.last()?), Digest(s.last_hash.clone()?))))
    }

    /// Where the log ends, `(first, end)`, unless a flush failed: an index a
    /// power cut shortened is written again from it (`derive`). A lone
    /// `lease_taken` still owed its flush ends it too: a close owes it
    /// nothing, the mirror of a clean open, and a power cut that loses it
    /// leaves the end unmatched, so the next taker settles (132).
    pub(crate) fn end(&self) -> Option<(u64, u64)> {
        let active = self.segments.last()?;
        (!self.unsynced).then_some((active.first, active.end))
    }

    /// Whether the session appended nothing but the lone `lease_taken` of
    /// its lease, whose flush waits: a close pays no flush for it.
    pub(crate) fn lone(&self) -> bool {
        self.owed == 2 && !self.unsynced
    }

    /// Flush the last group where it is owed its flush, before anything
    /// copies it or the lease is given up; a failure stops the handle.
    pub(crate) fn flush_owed(&mut self) -> Result<()> {
        let Some(active) = self.segments.last().filter(|_| self.owed > 0) else {
            return Ok(());
        };
        let first = active.first;
        let paths = [segment_path(&self.dir, first), index_path(&self.dir, first)];
        for path in &paths[2 - usize::from(self.owed.min(2))..] {
            let opened = OpenOptions::new().write(true).open(path);
            if let Err(e) = opened.and_then(|f| (self.sync)(path, &f)) {
                self.unsynced = true;
                return Err(io_error(Doing::Sync, Part::Log, e));
            }
            flushed(path);
        }
        self.owed = 0;
        Ok(())
    }

    /// Append `events`, whose lease the caller checked: each carrying
    /// `fence`, the lease's, or, with none, as an import does, each keeping
    /// its own fence, never below the one before it.
    pub(crate) fn append(&mut self, fence: Option<u64>, events: &[CanonicalEvent]) -> Result<()> {
        self.recover()?;
        self.continues(fence, events)?;
        if events.is_empty() {
            return Ok(());
        }
        let active = self.segments.last().ok_or_else(|| {
            Error::unavailable(Situation::Unmade {
                part: Part::Segment,
            })
        })?;
        let (segment_path, index_path) = (
            segment_path(&self.dir, active.first),
            index_path(&self.dir, active.first),
        );
        // An active segment holding nothing is named by the position its
        // first event takes; one named otherwise is not this log's.
        if active.count == 0 && events[0].position.0 != active.first {
            let (named, position) = (Position(active.first), events[0].position);
            return Err(Error::invalid(Case::ActiveSegmentNamed { named, position }));
        }
        let (lines, index, restore) = lines_of(events, active.end, active.first);
        let parts = [
            (segment_path.as_path(), &lines[..], active.end),
            (index_path.as_path(), &index[..], active.index_read),
        ];
        // The segment's flush commits the group; the index is written after
        // it is (module doc). A failed flush is written again (from a group
        // whose segment is owed its flush, where one is) and both files
        // flushed; a second failure stops the handle. A lone `lease_taken` waits.
        let first = self.opened.take().is_some_and(|f| fence == Some(f));
        let flushing = usize::from(!(first && events.len() == 1));
        let mut written = self.put(parts, flushing);
        let again = matches!(written, Err((_, true)));
        if again {
            written = match self.owed {
                2 => self.again([&lines, &index]),
                _ => self.put(parts, 2),
            };
        }
        if let Err((e, _)) = written {
            let e = self.failed(events, &e, again);
            self.unsynced = again;
            return Err(e);
        }
        self.owed = if again { 0 } else { 2 - flushing as u8 };
        let active = self.segments.last_mut().expect("checked above");
        // A group this handle wrote needs no check.
        (active.checked, active.unproven) = ((active.end, active.index_read), false);
        active.index_read += index.len() as u64;
        active.count += events.len() as u64;
        active.raw = active
            .raw
            .filter(|(t, _)| *t == active.end)
            .map(|(t, raw)| {
                let added: u64 = events
                    .iter()
                    .map(|e| match &e.frame {
                        Some(f) if f.first == e.position => {
                            block_of(f).and_then(Result::ok).map_or(0, |b| b.raw)
                        }
                        Some(_) => 0,
                        None => e.bytes.len() as u64 + 1,
                    })
                    .sum();
                (t + lines.len() as u64, raw + added)
            });
        let through = active.end + lines.len() as u64;
        active.running = active.running.take().filter(|r| r.through == active.end);
        if let Some(running) = active.running.as_mut() {
            running.add(events, through, restore);
        }
        active.end = through;
        active.last_hash = events.last().map(|e| e.hash.0.clone());
        Ok(())
    }

    /// Write each of `parts`, a file of the log, its bytes and the offset
    /// they begin at, the segment first, then flush the first `flush` of
    /// them in that order, one after the other.
    fn put(&self, parts: [(&Path, &[u8], u64); 2], flush: usize) -> Put {
        let mut files = Vec::new();
        for (path, bytes, at) in parts {
            let fail = |e| (e, false);
            let mut file = OpenOptions::new().write(true).open(path).map_err(fail)?;
            file.seek(SeekFrom::Start(at))
                .and_then(|_| file.write_all(bytes))
                .map_err(fail)?;
            files.push(file);
        }
        for ((path, ..), file) in parts.iter().zip(&files).take(flush) {
            (self.sync)(path, file).map_err(|e| (e, true))?;
            flushed(path);
        }
        Ok(())
    }

    /// Write the active segment's last group again from where it was checked,
    /// then `after` (the segment's bytes, the index's), and flush both.
    fn again(&self, after: [&[u8]; 2]) -> Put {
        let Some(active) = self.segments.last() else {
            return Ok(());
        };
        let (from, indexed) = active.checked;
        let (lines, index) = (
            segment_path(&self.dir, active.first),
            index_path(&self.dir, active.first),
        );
        let read = |path: &Path, from: u64, to: u64| bytes_at(&File::open(path)?, from, to - from);
        let mut bytes = read(&lines, from, active.end).map_err(|e| (e, false))?;
        let mut entries = read(&index, indexed, active.index_read).map_err(|e| (e, false))?;
        bytes.extend_from_slice(after[0]);
        entries.extend_from_slice(after[1]);
        let parts = [
            (lines.as_path(), &bytes[..], from),
            (index.as_path(), &entries[..], indexed),
        ];
        self.put(parts, 2)
    }

    /// Write the active segment's last group again and sync it as a writer
    /// takes the lease (bytes whose sync failed may be held in memory, module
    /// doc), unless the last release recorded the log `ended` there, checked.
    pub(crate) fn settle(&self, ended: Option<(u64, u64)>) -> Result<()> {
        let Some(active) = self.segments.last() else {
            return Ok(());
        };
        let clean = ended == Some((active.first, active.end));
        if active.end <= active.checked.0 || clean && (!active.unproven || active.count == 0) {
            return Ok(());
        }
        let doing = |flushing: bool| if flushing { Doing::Sync } else { Doing::Read };
        self.again([&[], &[]])
            .map_err(|(e, flushing)| io_error(doing(flushing), Part::Log, e))
    }

    /// Refuse `events` unless they continue the log as this handle has
    /// read it, under `fence` as [`Self::append`] takes it.
    fn continues(&mut self, fence: Option<u64>, events: &[CanonicalEvent]) -> Result<()> {
        let first = self.tip().map_or(0, |(p, _)| p.0 + 1);
        let prev = self.tip().map_or_else(Digest::zero, |(_, h)| h);
        let floor = match (fence, first) {
            (None, 1..) => self.fence_at(first - 1)?,
            _ => 0,
        };
        lakelands_core::engines::append_fault(events, first, prev, fence, floor)?;
        lakelands_core::log::frame_fault(events)
    }

    /// The error of an append of `events` whose write to a file of the
    /// log failed with `e`. What it left is read, then cut, before the
    /// error is answered: a group whose commit line is whole stays, and
    /// its outcome is not known. Where the cut fails, the next append or
    /// seal cuts before it writes, or is refused. One that found no room
    /// and left nothing is named as that, unless it wrote `again` after a
    /// failed sync: the handle then writes nothing more.
    fn failed(
        &mut self,
        events: &[CanonicalEvent],
        e: &io::Error,
        again: bool,
    ) -> lakelands_api::Error {
        let last = events.last().map(|e| (e.position, e.hash.clone()));
        let (left, cut) = match self.recover() {
            Ok(()) if self.tip() == last => (Left::Unsure, None),
            Ok(()) => (Left::Nothing, None),
            Err(cut) => (Left::Uncut, Some(Box::new(cut))),
        };
        let detail = Detail::io(e);
        if !again && left == Left::Nothing && lakelands_api::error::no_room(e) {
            let part = Some(Part::Log);
            return Error::unavailable(Situation::NoRoom { part, detail });
        }
        Error::unavailable(Situation::AppendFailed { detail, left, cut })
    }

    /// The fence of the event at `position`.
    pub(crate) fn fence_at(&mut self, position: u64) -> Result<u64> {
        self.read(Position(position), 1)?
            .first()
            .map(|e| e.fence)
            .ok_or_else(|| {
                let flaw = Flaw::NoEvent {
                    position: Position(position),
                };
                damaged_at(Part::Log, None, flaw)
            })
    }

    /// At most `limit` events from `from` on, as appended.
    pub(crate) fn read(&mut self, from: Position, limit: u32) -> Result<Vec<CanonicalEvent>> {
        self.refresh()?;
        let mut out = Vec::new();
        for segment in &mut self.segments {
            let Some(last) = segment.last() else {
                continue;
            };
            let start = from.0.max(segment.first);
            if start > last || out.len() >= limit as usize {
                continue;
            }
            let wanted =
                Self::entries_of(&self.dir, segment, start, limit as u64 - out.len() as u64)?;
            let path = segment_path(&self.dir, segment.first);
            let file = File::open(&path).map_err(|e| io_error(Doing::Read, Part::Log, e))?;
            out.extend(events_at((&file, segment.first), wanted, &mut self.held)?);
            if out.len() >= limit as usize {
                break;
            }
        }
        Ok(out)
    }

    /// At most `n` of a segment's committed event lines from position
    /// `start` on, each with its `prev`: from where the segment's last read
    /// ended, when that is `start`, and else from a line near it, each line
    /// checked to be the position that follows the one before.
    fn entries_of(dir: &Path, segment: &mut Segment, start: u64, n: u64) -> Result<Vec<Entry>> {
        let path = index_path(dir, segment.first);
        let last = segment.last().unwrap_or(segment.first);
        let mut file = File::open(&path).map_err(|e| io_error(Doing::Read, Part::Log, e))?;
        let mut resume = match &segment.resume {
            resume if resume.expected == start => resume.clone(),
            _ => line_near(&path, &file, segment, start)?,
        };
        file.seek(SeekFrom::Start(resume.at))
            .map_err(|e| io_error(Doing::Read, Part::Log, e))?;
        let mut lines = std::io::BufReader::new(file);
        let mut line = Vec::new();
        let (mut out, wanted) = (Vec::<Entry>::new(), n as usize);
        while resume.expected <= last && out.len() < wanted {
            line.clear();
            let read = lines
                .read_until(b'\n', &mut line)
                .map_err(|e| io_error(Doing::Read, Part::Log, e))?;
            if read == 0 || line.last() != Some(&b'\n') {
                let position = Position(resume.expected);
                return Err(damaged(&path, Flaw::EndsBefore { position }));
            }
            resume.at += read as u64;
            let parsed = parse_at(&path, &line, resume.expected)?;
            if let Some(e) = resume.take(&path, parsed)?
                && e.position >= start
            {
                out.push(e);
            }
        }
        segment.resume = resume;
        Ok(out)
    }

    /// Close the active segment, if it holds any event, and begin the next
    /// with the events `first` answers for it, under `fence` as
    /// [`Self::append`] takes it, in one step: the rename that gives the
    /// next segment its name (module doc). An error before it leaves the
    /// log as it was; an error after it says that the seal stands.
    pub(crate) fn seal(
        &mut self,
        fence: Option<u64>,
        first: &mut dyn FnMut(&SegmentDigest) -> Result<Vec<CanonicalEvent>>,
    ) -> Result<Option<SegmentDigest>> {
        self.recover()?;
        self.flush_owed()?;
        self.opened = None;
        let Some(active) = self.segments.last() else {
            return Ok(None);
        };
        let Some(last) = active.last() else {
            return Ok(None);
        };
        // The digest the writer kept running restores nothing; one not
        // kept through the committed end is read whole.
        let digest = match &active.running {
            Some(Running {
                through,
                hash: Some(hash),
                ..
            }) if *through == active.end => {
                Digest(lakelands_core::canonical::hex(&hash.clone().finalize()))
            }
            _ => digest_of(&self.dir, active)?,
        };
        let sealed = SegmentDigest {
            first: Position(active.first),
            last: Position(last),
            digest: digest.clone(),
        };
        let events = lakelands_core::engines::first_of_next(first, &sealed)?;
        self.continues(fence, &events)?;
        let (lines, index, _) = lines_of(&events, 0, last + 1);
        let (segment, index_path) = (
            segment_path(&self.dir, last + 1),
            index_path(&self.dir, last + 1),
        );
        let partial = segment.with_extension(PARTIAL);
        let write = |path: &Path, part: Part, bytes: &[u8]| {
            File::create(path)
                .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
                .map_err(|e| io_error(Doing::Write, part, e))
                .map(|()| flushed(path))
        };
        let (log, beside) = (self.dir.join("log"), self.dir.join("index"));
        // The index and its name are durable before the segment's name
        // exists: a segment that is listed has its events committed.
        let written = write(&index_path, Part::LogIndex, &index)
            .and_then(|()| sync_dir(&beside).map_err(|e| io_error(Doing::Sync, Part::LogIndex, e)))
            .map(|()| flushed(&beside))
            .and_then(|()| write(&partial, Part::Segment, &lines))
            .and_then(|()| {
                fs::rename(&partial, &segment).map_err(|e| io_error(Doing::Rename, Part::Log, e))
            });
        if let Err(e) = written {
            let _ = fs::remove_file(&partial);
            let _ = fs::remove_file(&index_path);
            return Err(e);
        }
        let sealed_one = self.segments.last_mut().expect("checked above");
        (sealed_one.digest, sealed_one.running) = (Some(digest), None);
        // The rename was the step: an error from here on says so.
        sync_dir(&log).map_err(|e| {
            let detail = Detail::io(&e);
            Error::unavailable(Situation::SealUnsure { detail })
        })?;
        flushed(&log);
        self.refresh().map_err(|e| {
            let (last, cause) = (Position(last), Box::new(e));
            Error::unavailable(Situation::SealedNotRead { last, cause })
        })?;
        Ok(Some(sealed))
    }

    /// Take away what a seal that never reached its rename left behind a
    /// crash: a segment's lines under their other name, and an index whose
    /// segment does not exist. No handle reads either, so one that cannot
    /// be removed is passed over and refuses no lease. Only the writer
    /// does this, as it takes the lease.
    pub(crate) fn sweep(&self) -> Result<()> {
        let firsts = self.files()?;
        for sub in ["log", "index"] {
            let dir = self.dir.join(sub);
            for name in names(&dir)? {
                let of_no_segment = |first: &str| first.parse().is_ok_and(|f| !firsts.contains(&f));
                if name.ends_with(PARTIAL) || name.strip_suffix(".idx").is_some_and(of_no_segment) {
                    let _ = fs::remove_file(dir.join(&name));
                }
            }
        }
        Ok(())
    }

    /// Every sealed segment, oldest first.
    pub(crate) fn segments(&mut self) -> Result<Vec<SegmentDigest>> {
        self.refresh()?;
        let sealed = self.segments.len().saturating_sub(1);
        let mut out = Vec::with_capacity(sealed);
        for segment in &mut self.segments[..sealed] {
            let Some(last) = segment.last() else {
                continue;
            };
            let digest = match &segment.digest {
                Some(d) => d.clone(),
                None => digest_of(&self.dir, segment)?,
            };
            segment.digest = Some(digest.clone());
            out.push(SegmentDigest {
                first: Position(segment.first),
                last: Position(last),
                digest,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
