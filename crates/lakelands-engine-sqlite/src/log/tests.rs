//! What a crash or a failed sync leaves in the log's files, and how a
//! handle reads it: the files are broken by hand, and a sync fails where
//! a test gives the log [`flaky`] to sync with.

use std::io::{self, Write};
use std::path::Path;

use lakelands_api::engine::{CanonicalEvent, Lease};
use lakelands_api::event::Digest;
use lakelands_api::id::Position;
use lakelands_conformance::engine::chain;

use super::{COMMITTED, Log, index_path, last_of, segment_path};

/// `n` events chained from position 0 under one writer's lease.
fn chained(n: u64) -> Vec<CanonicalEvent> {
    let (fence, holder) = (1, "writer".into());
    chain(0, n, &Digest::zero(), &Lease { fence, holder })
}

/// An empty directory of the test's own, named `name`.
fn fresh(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lakelands-log-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A group whose commit line is whole may have been read by another
/// handle: the append whose sync failed after it cuts nothing of it, holds
/// it as every reader does, and says that its outcome is not known. Where
/// the cut fails, the error says what the next append does, and it does.
#[test]
fn an_append_that_failed_never_cuts_a_commit_line_that_is_whole() {
    let dir = fresh("failed");
    let events = chained(6);
    let mut writer = Log::open(&dir, true).unwrap();
    writer.append(Some(1), &events[..2]).unwrap();
    // The group as a write leaves it whose sync alone fails: whole in both
    // files, and not in the writer's memory.
    let mut the_write = Log::open(&dir, false).unwrap();
    the_write.append(Some(1), &events[2..4]).unwrap();
    let mut reader = Log::open(&dir, false).unwrap();
    assert_eq!(reader.read(Position(0), 9).unwrap(), events[..4]);
    let sync = io::Error::other("the sync failed");
    let e = writer.failed(&events[2..4], &sync, false);
    assert!(e.to_string().contains("the outcome is not known"), "{e}");
    assert_eq!(reader.read(Position(2), 9).unwrap(), events[2..4]);
    assert_eq!(writer.tip().map(|t| t.0), Some(Position(3)));
    // One that found no room and left nothing says so, unless it wrote
    // again after a failed sync (lakelands#1568).
    let full = io::Error::from(io::ErrorKind::StorageFull);
    let mut no_room = |again| writer.failed(&events[4..], &full, again).to_string();
    assert!(no_room(false).contains("there is no room left"));
    assert!(!no_room(true).contains("there is no room left"));

    // Half a line is left, and the segment cannot be opened to cut it.
    let (segment, aside) = (segment_path(&dir, 0), dir.join("aside"));
    let mut file = std::fs::OpenOptions::new().append(true).open(&segment);
    file.as_mut().unwrap().write_all(b"{\"half").unwrap();
    std::fs::rename(&segment, &aside).unwrap();
    std::fs::create_dir(&segment).unwrap();
    let e = writer.failed(&events[4..], &sync, false);
    assert!(e.to_string().contains("or is refused"), "{e}");
    assert!(writer.append(Some(1), &events[4..]).is_err(), "it wrote");
    std::fs::remove_dir(&segment).unwrap();
    std::fs::rename(&aside, &segment).unwrap();
    writer.append(Some(1), &events[4..]).unwrap();
    assert_eq!(reader.read(Position(0), 9).unwrap(), events);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lake whose log holds `events` in groups of two, as one writer
/// appended them, in a directory of its own.
fn appended(name: &str, events: &[CanonicalEvent]) -> std::path::PathBuf {
    let dir = fresh(name);
    let mut writer = Log::open(&dir, true).unwrap();
    events
        .chunks(2)
        .for_each(|group| writer.append(Some(1), group).unwrap());
    dir
}

/// Where each group of a segment file ends, its commit line with it.
fn group_ends(segment: &[u8]) -> Vec<usize> {
    let line = |i: usize| segment[i..].iter().position(|b| *b == b'\n').unwrap();
    let commits = (0..segment.len()).filter(|&i| segment[i..].starts_with(b"\n[\"c\","));
    commits.map(|i| i + 2 + line(i + 1)).collect()
}

/// Zeroes the first index line of the last group, its line feed too.
fn tear(bytes: &mut [u8]) {
    let commit: &[u8] = b"[\"c\"]\n";
    let end = bytes.len() - if bytes.ends_with(commit) { 6 } else { 0 };
    let from = 6 + bytes[..end].windows(6).rposition(|w| w == commit).unwrap();
    let to = from + bytes[from..].iter().position(|b| *b == b'\n').unwrap();
    bytes[from..=to].fill(0);
}

/// A crash during an append's sync can leave its group's bytes short,
/// zeroed, or another event's (132). Every open checks the active
/// segment's last group: a reader reads the log as ending before it, the
/// writer cuts it off, and the reader then reads what the writer appends
/// in its place. Where the group is the segment's only one, the log reads
/// as empty. An index line torn, its commit line kept or lost (the index
/// is not flushed with its append), ends the log there for a reader too,
/// and the writer writes the group's index lines again from the segment.
#[test]
fn a_last_group_whose_bytes_are_not_whole_was_never_answered() {
    let events = chained(8);
    type Break = fn(&mut Vec<u8>, usize);
    let cases: [(&str, usize, Break); 6] = [
        ("short", 6, |bytes, from| bytes.truncate(from + 9)),
        ("zeroed", 6, |bytes, from| bytes[from..].fill(0)),
        ("another's", 6, |bytes, from| {
            let tail = bytes.split_off(from);
            let half = tail.len() / 2;
            bytes.extend_from_slice(&tail[half..]);
            bytes.extend_from_slice(&tail[..half]);
        }),
        ("the only", 2, |bytes, _| bytes.fill(0)),
        ("torn index", 6, |bytes, _| tear(bytes)),
        ("torn index, its end lost", 6, |bytes, _| {
            bytes.truncate(bytes.len() - 6);
            tear(bytes);
        }),
    ];
    for (what, n, broken) in cases {
        let dir = appended(&what.replace(['\'', ' '], ""), &events[..n]);
        let segment = segment_path(&dir, 0);
        let torn = what.starts_with("torn index");
        let index = index_path(&dir, 0);
        let file = if torn { &index } else { &segment };
        let whole = std::fs::read(&segment).unwrap();
        let ends = group_ends(&whole);
        let from = ends.len().checked_sub(2).map_or(0, |g| ends[g]);
        let mut bytes = std::fs::read(file).unwrap();
        broken(&mut bytes, from);
        std::fs::write(file, bytes).unwrap();
        let mut reader = Log::open(&dir, false).unwrap();
        let before = n as u64 - 2;
        let tip = before.checked_sub(1).map(Position);
        assert_eq!(reader.tip().map(|t| t.0), tip, "{what}");
        let read = reader.read(Position(0), 9).unwrap();
        assert_eq!(read, events[..n - 2], "{what}");
        let again = reader.read(Position(0), 9).unwrap();
        assert_eq!(again, events[..n - 2], "{what}: read again before the cut");
        let mut writer = Log::open(&dir, false).unwrap();
        writer.recover().unwrap();
        let held = std::fs::metadata(&segment).unwrap().len();
        if torn {
            assert_eq!(held, whole.len() as u64, "{what}: the writer cut it");
        } else {
            assert_eq!(held, from as u64, "{what}: the writer cut it");
            writer.append(Some(1), &events[n - 2..n]).unwrap();
        }
        assert_eq!(reader.read(Position(0), 9).unwrap(), events[..n], "{what}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A seal pays the index's flush, so an index line torn in a sealed
/// segment is damage, not the log's end, to a reader refreshing past it.
#[test]
fn a_torn_index_line_in_a_sealed_segment_is_damaged() {
    let events = chained(8);
    let dir = appended("torn-sealed", &events[..2]);
    let mut reader = Log::open(&dir, false).unwrap();
    let mut writer = Log::open(&dir, false).unwrap();
    writer.recover().unwrap();
    writer.append(Some(1), &events[2..6]).unwrap();
    let sealed = writer.seal(Some(1), &mut |_| Ok(events[6..].to_vec()));
    sealed.unwrap().expect("a segment sealed");
    let index = index_path(&dir, 0);
    let mut bytes = std::fs::read(&index).unwrap();
    tear(&mut bytes);
    std::fs::write(&index, bytes).unwrap();
    let e = reader.refresh().unwrap_err();
    assert!(format!("{e:?}").contains("NotJson"), "{e:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only the last group can be ahead of its bytes: a segment shorter than
/// an earlier group is damage, refused to the writer's cut and to the
/// read that meets it.
#[test]
fn a_segment_short_of_an_earlier_group_is_damaged() {
    let events = chained(6);
    let dir = appended("earlier", &events);
    let segment = segment_path(&dir, 0);
    let mut bytes = std::fs::read(&segment).unwrap();
    bytes.truncate(events[0].bytes.len() + 1 + 9);
    std::fs::write(&segment, bytes).unwrap();
    let mut reader = Log::open(&dir, false).unwrap();
    let e = reader.read(Position(0), 9).unwrap_err();
    assert!(e.to_string().contains("damaged"), "{e}");
    let index = index_path(&dir, 0);
    let indexed = std::fs::metadata(&index).unwrap().len();
    let e = Log::open(&dir, false).unwrap().recover().unwrap_err();
    assert!(e.to_string().contains("damaged"), "{e}");
    let after = std::fs::metadata(&index).unwrap().len();
    assert_eq!(after, indexed, "the index cut before the refusal");
    let _ = std::fs::remove_dir_all(&dir);
}

/// How many syncs [`flaky`] fails from now on, of files with which
/// extension.
static FAILING: std::sync::Mutex<(usize, &str)> = std::sync::Mutex::new((0, ""));

/// How many syncs [`flaky`] was asked for.
static ASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A sync that fails while [`FAILING`] counts down, for its files.
fn flaky(path: &Path, file: &std::fs::File) -> io::Result<()> {
    ASKED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let mut failing = FAILING.lock().unwrap();
    let fails = failing.0 > 0 && path.extension().is_some_and(|x| x == failing.1);
    failing.0 -= usize::from(fails);
    drop(failing);
    match fails {
        true => Err(io::Error::other("the sync failed")),
        false => file.sync_data(),
    }
}

/// A failed flush of the segment, the one an append waits for (132), is
/// written again and both files flushed (060). Failing once, the append
/// answers as written. Failing twice, its outcome is not known, and the
/// handle appends, seals and leases no more; the lake opened again checks
/// the group, keeps it, writes it again, syncs both files and goes on.
#[test]
fn a_failed_sync_is_written_again_and_a_second_failure_stops_the_handle() {
    use std::sync::atomic::Ordering::SeqCst;
    let events = chained(8);
    let file = "jsonl";
    let dir = appended(&format!("unsynced-{file}"), &events[..2]);
    let mut writer = Log::open(&dir, false).unwrap();
    writer.sync = flaky;
    *FAILING.lock().unwrap() = (1, file);
    writer.append(Some(1), &events[2..4]).unwrap();
    let read = Log::open(&dir, false).unwrap().read(Position(0), 9);
    assert_eq!(read.unwrap(), events[..4], "{file}: written again");
    *FAILING.lock().unwrap() = (2, file);
    let e = writer.append(Some(1), &events[4..6]).unwrap_err();
    let e = e.to_string();
    assert!(e.contains("the outcome is not known"), "{file}: {e}");
    *FAILING.lock().unwrap() = (0, "");
    let refused = [
        writer.append(Some(1), &events[6..]),
        writer
            .seal(Some(1), &mut |_| Ok(events[6..].to_vec()))
            .map(|_| ()),
        writer.recover(),
    ];
    for e in refused.map(Result::unwrap_err) {
        assert!(e.to_string().contains("open the lake again"), "{file}: {e}");
    }
    let mut again = Log::open(&dir, false).unwrap();
    again.recover().unwrap();
    assert_eq!(again.read(Position(0), 9).unwrap(), events[..6], "{file}");
    again.sync = flaky;
    let asked = ASKED.load(SeqCst);
    again.settle(None).unwrap();
    let synced = ASKED.load(SeqCst) - asked;
    assert_eq!(synced, 2, "{file}: the last group synced again");
    again.append(Some(1), &events[6..]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a writer's lease writes again is the last group alone, for a
/// handle that appended many and for one that read them.
#[test]
fn a_lease_writes_again_the_last_group_alone() {
    let events = chained(10);
    let dir = appended("settled", &events[..2]);
    let mut writer = Log::open(&dir, false).unwrap();
    let mut reader = Log::open(&dir, false).unwrap();
    events[2..]
        .chunks(2)
        .for_each(|g| writer.append(Some(1), g).unwrap());
    reader.read(Position(0), 10).unwrap();
    let ends = group_ends(&std::fs::read(segment_path(&dir, 0)).unwrap());
    let before = ends[ends.len() - 2] as u64;
    for (who, log) in [("the writer", &writer), ("a reader", &reader)] {
        let checked = log.segments.last().unwrap().checked.0;
        assert_eq!(checked, before, "{who} would write again from {checked}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A commit line that lies across two of the steps an index's end is read
/// in is found, so a handle's first read steps back to the commit line
/// before the last group and no further.
#[test]
fn a_commit_line_across_two_steps_is_found() {
    let dir = fresh("across");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("index");
    std::fs::write(&path, [&[b'a'; 20][..], COMMITTED, &[b'b'; 13]].concat()).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    assert_eq!(last_of(&file, 40, COMMITTED, 16).unwrap(), Some(20));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reader whose check refused a group checks the next one it reads, and
/// once one passes reads on: a byte flipped by hand in a later group is
/// the read's to meet, not a stall at the tip.
#[test]
fn a_reader_checks_until_a_group_passes() {
    let events = chained(8);
    let dir = appended("passes", &events[..4]);
    let segment = segment_path(&dir, 0);
    let mut bytes = std::fs::read(&segment).unwrap();
    let last = bytes.len() - 9;
    bytes[last] ^= 1;
    std::fs::write(&segment, &bytes).unwrap();
    let mut reader = Log::open(&dir, false).unwrap();
    assert_eq!(reader.read(Position(0), 9).unwrap(), events[..2]);
    let mut writer = Log::open(&dir, false).unwrap();
    writer.recover().unwrap();
    events[2..]
        .chunks(2)
        .for_each(|g| writer.append(Some(1), g).unwrap());
    let mut bytes = std::fs::read(&segment).unwrap();
    let last = bytes.len() - 9;
    bytes[last] ^= 1;
    std::fs::write(&segment, &bytes).unwrap();
    assert_eq!(reader.tip().map(|t| t.0), Some(Position(1)));
    reader.refresh().unwrap();
    let tip = reader.tip().map(|t| t.0);
    assert_eq!(tip, Some(Position(7)), "the reader stalled");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `n` chained events from position 0 in the format this build writes,
/// hashed as the log hashes them, as an append hands them over.
fn versioned(n: u64) -> Vec<CanonicalEvent> {
    let mut prev = Digest::zero();
    let event = |p: u64, prev: &Digest| {
        let mut event = serde_json::json!({
            "body": {"kind": "note", "n": p},
            "fence": p.min(1),
            "id": format!("{p:032x}"),
            "known_at": "2026-01-01T00:00:00.000000Z",
            "position": p,
            "prev": prev.0,
            "v": lakelands_api::event::LOG_FORMAT_VERSION,
        });
        let hash = Digest(lakelands_core::canonical::sha256_hex(&event));
        event["hash"] = serde_json::json!(hash.0);
        CanonicalEvent {
            position: Position(p),
            id: lakelands_api::event::EventId(format!("{p:032x}")),
            prev: prev.clone(),
            hash,
            fence: p.min(1),
            bytes: lakelands_core::canonical::to_vec(&event),
            frame: None,
        }
    };
    (0..n)
        .map(|p| {
            let e = event(p, &prev);
            prev = e.hash.clone();
            e
        })
        .collect()
}

/// A block keeps an index line for each of its events, in the shape the
/// releases before it read: its `id` named empty, and its `hash` named at
/// the block's last event alone. A read takes both from the block, and an
/// index line that names another hash is damage, never another event.
#[test]
fn a_blocks_events_are_indexed_thin_and_read_from_the_block() {
    let dir = fresh("thin");
    let mut events = versioned(6);
    lakelands_core::log::frame_append(&mut events[1..5]);
    assert!(events[1..5].iter().all(|e| e.frame.is_some()), "a block");
    let mut writer = Log::open(&dir, true).unwrap();
    for group in [&events[..1], &events[1..5], &events[5..]] {
        writer.append(Some(1), group).unwrap();
    }
    let index = std::fs::read_to_string(index_path(&dir, 0)).unwrap();
    let lines = index.lines().map(|l| serde_json::from_str(l).unwrap());
    let lines: Vec<serde_json::Value> = lines.filter(|l: &serde_json::Value| l[0] == "e").collect();
    let named: Vec<_> = lines.iter().map(|l| (l[5] != "", l[7] != "")).collect();
    let thin = (false, false);
    let hashed = (false, true);
    assert_eq!(named, [hashed, thin, thin, thin, hashed, hashed]);
    let mut reader = Log::open(&dir, false).unwrap();
    assert_eq!(reader.read(Position(0), 9).unwrap(), events);
    for at in 1..6 {
        let one = Log::open(&dir, false).unwrap().read(Position(at), 1);
        assert_eq!(one.unwrap(), events[at as usize..][..1], "at {at}");
    }
    let hash = format!(",\"\",\"\",\"{}\"]", "0".repeat(64));
    let damaged = index.replacen(",\"\",\"\",\"\"]", &hash, 1);
    std::fs::write(index_path(&dir, 0), damaged).unwrap();
    let mut reader = Log::open(&dir, false).unwrap();
    let e = reader.read(Position(0), 9).unwrap_err();
    assert!(e.to_string().contains("damaged"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A block handed with an event it does not restore to, here one whose
/// `id` is not its line's, is indexed whole and read back as handed, by
/// the handle that wrote it and by another.
#[test]
fn a_block_handed_other_than_it_restores_is_indexed_whole_and_read_as_handed() {
    let dir = fresh("whole");
    let mut events = versioned(4);
    lakelands_core::log::frame_append(&mut events[1..4]);
    events[2].id = lakelands_api::event::EventId(format!("{:032x}", 99));
    let mut writer = Log::open(&dir, true).unwrap();
    writer.append(Some(1), &events[..1]).unwrap();
    writer.append(Some(1), &events[1..]).unwrap();
    let index = std::fs::read_to_string(index_path(&dir, 0)).unwrap();
    let lines = index.lines().map(|l| serde_json::from_str(l).unwrap());
    let lines: Vec<serde_json::Value> = lines.filter(|l: &serde_json::Value| l[0] == "e").collect();
    let named: Vec<_> = lines.iter().map(|l| (l[5] != "", l[7] != "")).collect();
    let whole = (true, true);
    assert_eq!(named, [(false, true), whole, whole, whole]);
    assert_eq!(writer.read(Position(0), 9).unwrap(), events);
    let mut reader = Log::open(&dir, false).unwrap();
    assert_eq!(reader.read(Position(2), 1).unwrap(), events[2..3]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lake whose last group is a block, in a directory of its own.
fn blocked(name: &str) -> (std::path::PathBuf, Vec<CanonicalEvent>) {
    let dir = fresh(name);
    let mut events = versioned(5);
    lakelands_core::log::frame_append(&mut events[1..5]);
    let mut writer = Log::open(&dir, true).unwrap();
    writer.append(Some(1), &events[..1]).unwrap();
    writer.append(Some(1), &events[1..]).unwrap();
    (dir, events)
}

/// Names `hash` for the index line of the event at `at` where its line names
/// one now, and in the commit line that holds it.
fn rehashed(dir: &Path, at: usize, hash: &str) {
    let path = index_path(dir, 0);
    let index = std::fs::read_to_string(&path).unwrap();
    let mut seen = 0;
    let lines: Vec<String> = index
        .lines()
        .map(|l| match serde_json::from_str::<serde_json::Value>(l) {
            Ok(v) if v[0] == "e" => {
                seen += 1;
                match (seen - 1 == at, v[7].as_str()) {
                    (true, Some(h)) if !h.is_empty() => l.replace(h, hash),
                    _ => l.to_owned(),
                }
            }
            _ => l.to_owned(),
        })
        .collect();
    assert_ne!(lines.join("\n") + "\n", index, "a line was changed");
    std::fs::write(path, lines.join("\n") + "\n").unwrap();
    // The group's commit line in the segment holds the same line (132).
    let segment = segment_path(dir, 0);
    let mut held = std::fs::read(&segment).unwrap();
    for (was, is) in index.lines().zip(&lines).filter(|(w, i)| w != i) {
        let at = held
            .windows(was.len())
            .rposition(|w| w == was.as_bytes())
            .unwrap();
        held.splice(at..at + was.len(), is.bytes());
    }
    std::fs::write(segment, held).unwrap();
}

/// A block that restores is not hashed again event by event at open, but
/// the index line of its last event is still held to the block. The handle
/// takes the check of the group from the read of the ends before it over
/// the same lines and bytes alone: an index line that names another hash,
/// or one byte of the block changed since, refuses the group.
#[test]
fn a_last_block_whose_index_names_another_hash_is_refused_at_open() {
    let kept = |dir: &Path| super::PROVEN.lock().unwrap().iter().any(|p| p.dir == dir);
    for damage in ["kept", "named", "byte"] {
        let (dir, events) = blocked(damage);
        assert!(super::ends(&dir).unwrap().is_some() && kept(&dir));
        let segment = segment_path(&dir, 0);
        let mut bytes = std::fs::read(&segment).unwrap();
        // A byte of the block, before the group's commit line.
        let at = bytes.windows(6).rposition(|w| w == b"\n[\"c\",").unwrap() - 8;
        bytes[at] ^= 1;
        match damage {
            "named" => rehashed(&dir, 4, &"0".repeat(64)),
            "byte" => std::fs::write(&segment, bytes).unwrap(),
            _ => {}
        }
        let mut reader = Log::open(&dir, false).unwrap();
        assert!(!kept(&dir), "the handle took the check: {damage}");
        let n = if damage == "kept" { 5 } else { 1 };
        assert_eq!(reader.read(Position(0), 9).unwrap(), events[..n]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The segment of `blocked(name)` with its block's lines changed by `edit`
/// and stored again as valid zlib under a head, index lines and a commit
/// line that say so: what only the lines, their events' hashes and the
/// block's can refuse.
fn reblocked(
    name: &str,
    edit: impl Fn(&str) -> String,
) -> (std::path::PathBuf, Vec<CanonicalEvent>) {
    use std::io::Write;
    let (dir, events) = blocked(name);
    let path = segment_path(&dir, 0);
    let bytes = std::fs::read(&path).unwrap();
    let at = bytes.windows(8).position(|w| w == b"{\"block\"").unwrap();
    let head_end = at + bytes[at..].iter().position(|b| *b == b'\n').unwrap();
    let mut head: serde_json::Value = serde_json::from_slice(&bytes[at..head_end]).unwrap();
    let stored = head["block"]["stored"].as_u64().unwrap() as usize;
    let z = &bytes[head_end + 1..head_end + 1 + stored];
    let raw = edit(&std::io::read_to_string(flate2::read::ZlibDecoder::new(z)).unwrap());
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
    out.write_all(raw.as_bytes()).unwrap();
    let z2 = out.finish().unwrap();
    head["block"]["raw"] = raw.len().into();
    head["block"]["stored"] = z2.len().into();
    let mut changed = bytes[..at].to_vec();
    changed.extend(lakelands_core::canonical::to_vec(&head));
    changed.push(b'\n');
    changed.extend(&z2);
    // The block's index lines, and the commit line after it that holds
    // them, name where it begins and its bytes.
    let len = |end: usize| format!(",{at},{},", end - at);
    let (was, is) = (len(head_end + 1 + stored), len(changed.len()));
    let tail = std::str::from_utf8(&bytes[head_end + 1 + stored..]).unwrap();
    changed.extend(tail.replace(&was, &is).bytes());
    std::fs::write(path, changed).unwrap();
    let index = index_path(&dir, 0);
    let lines = std::fs::read_to_string(&index).unwrap();
    assert!(lines.contains(&was), "the index names the block");
    std::fs::write(index, lines.replace(&was, &is)).unwrap();
    (dir, events)
}

/// A block re-deflated with one event changed, its zlib and its head valid,
/// and a block whose event carries the `hash` the block leaves out, are
/// refused at open: only the event of the append before it is served. The
/// block stored again unchanged is served whole.
#[test]
fn a_block_changed_under_a_valid_head_or_holding_a_hash_is_refused_at_open() {
    type Change = fn(&str) -> String;
    let changes: [(&str, Change); 3] = [
        ("unchanged", |raw| raw.to_owned()),
        ("changed", |raw| raw.replacen("\"n\":2", "\"n\":9", 1)),
        // The last line is an event's (the first is the frame's), written
        // canonical again so that only the member it holds is at fault.
        ("hash", |raw| {
            let at = raw.trim_end().rfind('\n').unwrap() + 1;
            let mut event: serde_json::Value = serde_json::from_str(raw[at..].trim_end()).unwrap();
            event["hash"] = "00".into();
            let line = lakelands_core::canonical::to_vec(&event);
            format!("{}{}\n", &raw[..at], String::from_utf8(line).unwrap())
        }),
    ];
    for (name, edit) in changes {
        let (dir, events) = reblocked(name, edit);
        let mut reader = Log::open(&dir, false).unwrap();
        let n = if name == "unchanged" { 5 } else { 1 };
        assert_eq!(reader.read(Position(0), 9).unwrap(), events[..n], "{name}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What a read of the ends kept serves the next handle on the same segment
/// and group alone, with the block it read last where that lies among the
/// group's bytes; of more directories than are kept the oldest goes, and a
/// group that spans more bytes than are kept is not kept (lakelands#2091).
#[test]
fn a_kept_check_serves_its_own_group_alone() {
    use super::{Entry, PROVEN, PROVEN_BYTES, PROVEN_KEPT, Proven};
    let (dir, _) = blocked("taken");
    let ended = |dir: &Path| {
        super::ends(dir).unwrap();
        let kept = PROVEN.lock().unwrap();
        kept.iter().find(|p| p.dir == dir).unwrap().group.clone()
    };
    let g = ended(&dir);
    let take = |first, g: &[Entry]| Proven::take(&dir, first, g).map(|b| b.is_some());
    std::fs::copy(segment_path(&dir, 0), segment_path(&dir, 1)).unwrap();
    assert_eq!(take(1, &g), None, "another segment");
    std::fs::remove_file(segment_path(&dir, 1)).unwrap();
    ended(&dir);
    assert_eq!(take(0, &g[1..]), None, "another group");
    ended(&dir);
    assert_eq!(take(0, &g), Some(true), "the block read last");
    ended(&dir);
    let mut kept = PROVEN.lock().unwrap();
    let p = kept.last_mut().unwrap();
    let to = p.from + p.bytes.len() as u64;
    p.held.as_mut().unwrap().at.1 = to;
    drop(kept);
    assert_eq!(take(0, &g), Some(false), "a block past the group");
    ended(&dir);
    let others: [_; PROVEN_KEPT] = std::array::from_fn(|n| blocked(&format!("kept{n}")).0);
    others.iter().for_each(|d| drop(ended(d)));
    assert!(PROVEN.lock().unwrap().iter().map(|p| &p.dir).eq(&others));
    let mut e = [g[0].clone()];
    (e[0].offset, e[0].len) = (1, PROVEN_BYTES - 1);
    let big = std::fs::File::create(segment_path(&dir, 2)).unwrap();
    big.set_len(PROVEN_BYTES + 2).unwrap();
    let kept = Proven::span(&dir, 2, &e).is_some();
    e[0].len += 1;
    let over = Proven::span(&dir, 2, &e).is_none();
    assert!(kept && over, "the most bytes, and one more");
    for d in others.iter().chain([&dir]) {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// An event that is a line of its own, not a block's, is hashed at open
/// as the last group's: an index line that names another hash for it
/// refuses the group.
#[test]
fn a_last_line_whose_index_names_another_hash_is_refused_at_open() {
    let events = chained(3);
    let dir = appended("line", &events);
    rehashed(&dir, 2, &"0".repeat(64));
    let mut reader = Log::open(&dir, false).unwrap();
    assert_eq!(reader.read(Position(0), 9).unwrap(), events[..2]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A line after a block that restored is hashed itself: the block held from
/// before vouches for its own events only.
#[test]
fn a_last_line_after_a_block_is_hashed_at_open() {
    let dir = fresh("after");
    let mut events = versioned(5);
    lakelands_core::log::frame_append(&mut events[1..4]);
    let mut writer = Log::open(&dir, true).unwrap();
    writer.append(Some(1), &events[..1]).unwrap();
    writer.append(Some(1), &events[1..4]).unwrap();
    writer.append(Some(1), &events[4..]).unwrap();
    rehashed(&dir, 4, &"0".repeat(64));
    let mut reader = Log::open(&dir, false).unwrap();
    assert_eq!(reader.read(Position(0), 9).unwrap(), events[..4]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the writer seals is the digest of the segment's events whichever
/// way it came by it: kept running through its own appends, or, for a
/// handle that opened a segment already holding events, read whole at the
/// seal, and again where another handle appended since.
#[test]
fn a_seal_after_an_open_holds_the_digest_the_appends_wrote() {
    let events = chained(8);
    let next = |_: &lakelands_api::event::SegmentDigest| Ok(events[6..].to_vec());
    // The handle that appended seals with the digest it kept running.
    let dir = fresh("sealed-kept");
    let mut writer = Log::open(&dir, true).unwrap();
    events[..6]
        .chunks(2)
        .for_each(|group| writer.append(Some(1), group).unwrap());
    let kept = writer.seal(Some(1), &mut { next }).unwrap();
    let kept = kept.expect("a segment sealed").digest;
    let _ = std::fs::remove_dir_all(&dir);
    // Opened over events another handle appended.
    let dir = appended("sealed-opened", &events[..6]);
    let mut opened = Log::open(&dir, false).unwrap();
    let sealed = opened.seal(Some(1), &mut { next }).unwrap().unwrap();
    assert_eq!(sealed.digest, kept, "read whole at the seal");
    let _ = std::fs::remove_dir_all(&dir);
    // Opened, then appended to by another handle before it seals.
    let dir = appended("sealed-behind", &events[..4]);
    let mut behind = Log::open(&dir, false).unwrap();
    behind.recover().unwrap();
    let mut other = Log::open(&dir, false).unwrap();
    other.recover().unwrap();
    other.append(Some(1), &events[4..6]).unwrap();
    let sealed = behind.seal(Some(1), &mut { next }).unwrap().unwrap();
    assert_eq!(sealed.digest, kept, "read whole past another's append");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A writer's open derives the index from the segment group by group and
/// stops at the first whose commit line does not prove it: one naming
/// positions that do not follow, an offset not where the group before it
/// ends, a length not reaching the commit line, or a hash its event does
/// not restore to. Nothing past it is derived; the cut takes it.
#[test]
fn deriving_the_index_stops_at_the_first_group_it_cannot_prove() {
    let events = chained(6);
    type Break = fn(&mut serde_json::Value);
    let cases: [(&str, Break); 4] = [
        ("positions", |c| {
            c[1].as_array_mut()
                .unwrap()
                .iter_mut()
                .for_each(|e| e[1] = (e[1].as_u64().unwrap() + 2).into())
        }),
        ("offset", |c| {
            c[1][0][3] = (c[1][0][3].as_u64().unwrap() + 1).into()
        }),
        ("length", |c| {
            c[1][1][4] = (c[1][1][4].as_u64().unwrap() + 1).into()
        }),
        ("hash", |c| c[1][1][7] = "0".repeat(64).into()),
    ];
    for (what, broken) in cases {
        let dir = appended(&format!("derive-{what}"), &events);
        let (segment, index) = (segment_path(&dir, 0), index_path(&dir, 0));
        let whole = std::fs::read(&segment).unwrap();
        let ends = group_ends(&whole);
        let line = whole[ends[1]..ends[2] - 1]
            .rsplit(|b| *b == b'\n')
            .next()
            .unwrap();
        let mut commit: serde_json::Value = serde_json::from_slice(line).unwrap();
        broken(&mut commit);
        let at = ends[2] - 1 - line.len();
        let bytes = [&whole[..at], &serde_json::to_vec(&commit).unwrap(), b"\n"].concat();
        std::fs::write(&segment, bytes).unwrap();
        let kept = std::fs::read(&index).unwrap();
        let one = kept.windows(6).position(|w| w == &COMMITTED[1..]).unwrap() + 6;
        std::fs::write(&index, &kept[..one]).unwrap();
        let mut writer = Log::open(&dir, false).unwrap();
        writer.recover().unwrap();
        let held = std::fs::metadata(&segment).unwrap().len();
        assert_eq!(held, ends[1] as u64, "{what}: the cut takes the group");
        let mut reader = Log::open(&dir, false).unwrap();
        assert_eq!(reader.read(Position(0), 9).unwrap(), events[..4], "{what}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The first append under a lease `take_lease` answered, alone, is carried
/// whatever its bytes hold; the next append flushes it, and so does any
/// other lone append: the place decides (132).
#[test]
fn a_lone_first_append_under_a_lease_is_carried_by_its_place() {
    let events = chained(4);
    let dir = fresh("opens");
    let mut log = Log::open(&dir, true).unwrap();
    log.opened = Some(1);
    log.append(Some(1), &events[..1]).unwrap();
    assert_eq!(log.owed, 2, "the lease's first event is carried");
    log.append(Some(1), &events[1..2]).unwrap();
    assert_eq!(log.owed, 1, "a second lone append flushes");
    log.opened = Some(2);
    log.append(Some(1), &events[2..3]).unwrap();
    assert_eq!(log.owed, 1, "another lease's fence opens nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A seal or an import after a take writes under the lease first: the
/// mark goes, and the next lone append flushes.
#[test]
fn a_seal_or_an_import_clears_the_mark_of_an_opened_lease() {
    let events = chained(6);
    let dir = appended("cleared", &events[..2]);
    let mut log = Log::open(&dir, false).unwrap();
    log.opened = Some(1);
    log.append(None, &events[2..3]).unwrap();
    assert_eq!((log.opened, log.owed), (None, 1));
    log.opened = Some(1);
    log.seal(Some(1), &mut |_| Ok(events[3..4].to_vec()))
        .unwrap();
    assert_eq!(log.opened, None);
    log.append(Some(1), &events[4..5]).unwrap();
    assert_eq!(log.owed, 1, "a lone append after the seal flushes");
    let _ = std::fs::remove_dir_all(&dir);
}
