//! The log and the lease through the seam (`docs/log-format.md` §4,
//! `docs/decisions/008-one-writer-per-lake.md`).
//!
//! The store canonicalises and the engine keeps bytes: what the store
//! appended is what it reads back, member for member and byte for byte,
//! or the hash chain it verifies breaks on the first engine that tidies
//! an event up. The lease keeps the chain from forking: a held lease is
//! refused at once and names its holder, every take has a greater fence,
//! and an append under a lease that is no longer current is refused. An
//! append is whole or nothing, so a refused append leaves the tip where
//! it was.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lakelands_api::Error;
use lakelands_api::engine::{CanonicalEvent, Frame, LakeEngine, Lease, OpenMode};
use lakelands_api::error::{Flaw, Situation};
use lakelands_api::event::Digest;
use lakelands_api::id::Position;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::{EngineHarness, chain, event, seal};
use crate::fixture::{Must, is_invalid};
use crate::{Failure, Held};

engine_check! { BYTES_UNCHANGED = appended_bytes_come_back_unchanged, "log format §1.2: the engine keeps each event's canonical bytes and returns them unchanged, so the store can verify the hash chain over what it reads" }
engine_check! { IMPORT_KEEPS_FENCES = an_import_keeps_each_events_fence_and_the_next_lease_is_greater, "030 and log format §4.1: `import` stores events carried over from another lake with the fences they were written under, which never fall, refuses a fence below the one before it, and the next lease taken is greater than every fence imported" }
engine_check! { IMPORT_ONLY_INTO_IMPORTED = an_import_is_refused_once_the_log_holds_an_appended_event, "030: `import` continues only a log that holds nothing but imported events; once anything was appended, an import is refused and nothing of it is written" }
engine_check! { STALE_LEASE = a_stale_lease_cannot_append, "008: every append is checked against the current fencing token, so a writer that lost the lease cannot fork the chain" }
engine_check! { HELD_LEASE = a_held_lease_is_refused_at_once_naming_its_holder, "008: a second writer fails at once with an unavailable error that names the lease's holder; it never waits" }
engine_check! { RENEWED_IN_PLACE = reopening a_holder_renews_its_lease_in_place_above_every_fence, "008 (lakelands#2117): a take of the lease by the handle that holds it, for the same holder, renews it in place, its fence greater than every fence in the log, imported ones included; a second opener taking the lease while it is renewed and afterwards is refused as held, and a renewed lease is stale: an append under it is refused and its release changes nothing; a take on a handle whose lease was lost, for the same holder or another (lakelands#2170), is refused as stale, naming the lease's new holder" }
engine_check! { RENEWAL_WITHOUT_RECORD = reopening a_renewal_finding_no_record_of_its_lease_is_refused_stale, "008 (lakelands#2170): a holder's take that finds the lake keeps no record of its lease is refused as stale, naming no holder, and records no lease: a renewal never begins the lease anew" }
engine_check! { GREATER_FENCE = every_take_of_the_lease_has_a_greater_fence, "008: the fencing token increases with every new writer, which is what makes an older token stale" }
engine_check! { WHOLE_OR_NOTHING = an_append_with_a_gap_or_a_wrong_prev_is_refused_whole, "log format §4.1: an append whose positions do not continue the tip, or whose prev is not the hash before it, is refused, and none of it is appended" }
engine_check! { SEGMENT_DIGEST = a_sealed_segment_is_digested_over_its_events_as_they_restore, "log format §4.2: a segment's digest is SHA-256 over its events as they restore, each event's canonical bytes followed by a line feed, which for whole lines are its file's bytes, whatever the engine keeps them in" }
engine_check! { FRAMED_UNCHANGED = a_framed_append_comes_back_unchanged_read_from_within_it, "log format §1.5: an append stored as a block, its events' lines leaving out what the block decides, comes back unchanged, each event with its block, read from the block's first position, from within it and one event at a time, and restores to the events it was made from" }
engine_check! { FRAME_HELD_WHOLE = an_append_that_holds_a_frame_in_part_is_refused_whole, "log format §4.1 and §1.5: an append that does not hold each block its events share whole and in order, from the block's first position to its last, is refused as `append_frame` naming the position, and none of it is appended" }
engine_check! { BLOCK_DIGEST_OVER_RESTORED_EVENTS = reopening a_segment_of_whole_lines_and_framed_ones_is_digested_over_its_events_restored, "log format §1.5 and §4.2: a segment holding whole lines and blocks reads back as appended, and its digest is SHA-256 over its events as they restore, each event's canonical bytes followed by a line feed, never over a block's stored bytes, sealed by a writer that took the lease in the middle of the segment as by the one that began it" }
engine_check! { BLOCK_CHANGED_IS_A_BREAK = reopening a_framed_append_that_does_not_restore_comes_back_unchanged_and_is_refused_where_it_is_restored, "log format §1.5 and §4.2: the engine keeps a block and its lines as they are handed, so a line in a block that holds `hash`, `v` or a member its frame holds, and a frame line among a block's event lines, come back unchanged and do not restore, and a seal of their segment, which digests its events as restored, is refused as `damaged` at the position of the event that does not restore, naming its flaw, and seals nothing" }
engine_check! { RELEASE_STALE = releasing_a_stale_lease_leaves_the_current_holders_lease, "008: a writer that lost the lease cannot release its successor's, so the successor goes on appending" }
engine_check! { READ_BOUNDS = reading_past_the_tip_or_with_limit_zero_answers_nothing, "seams §LakeEngine: read answers at most `limit` events from `from` on, nothing past the tip or for a limit of 0, and an empty lake has no tip" }
engine_check! { FENCE_AT_ZERO = an_event_at_position_zero_with_a_fence_is_refused, "log format §4.1: the event at position 0 is written before any lease exists, under fence 0, and an engine refuses it under any other" }
engine_check! { SEALS = sealing_under_a_stale_lease_is_refused_and_two_seals_list_contiguous_ranges, "log format §4.2: only the writer seals, and the sealed segments' ranges start at 0 and follow each other with no gap" }
engine_check! { SEAL_OR_NOTHING = a_seal_that_cannot_begin_the_next_segment_leaves_the_log_as_it_was, "log format §4.2: a seal closes the active segment and begins the next with its first event in one step; one whose events do not continue the log by hash or by position, that is handed none, or whose events are imported behind appended ones is refused as invalid, one whose `first` answers an error answers that error, and one under a lease no longer current is unavailable before `first` is asked; each seals nothing and leaves the tip, with no segment sealed and behind a sealed one, and the next append lands in the segment that was active" }
engine_check! { OPENING = reopening opening_a_missing_lake_to_read_or_write_is_unavailable_and_create_opens_an_existing_one, "seams §EngineOpener: reading or writing a lake that does not exist is unavailable, and create opens a lake that exists, as it is" }
engine_check! { READ_ONLY_OPEN = reopening a_read_only_open_creates_and_changes_nothing, "008 and seams §EngineOpener: a reader opens a lake as it is; opening a missing lake read-only makes none, and a read-only handle writes neither the log nor the projection" }
engine_check! { DROPPED_WRITER = reopening a_dropped_writer_releases_its_lease, "008: a lake is closed when its last handle goes, so a writer that ends without closing does not keep every later writer out" }
engine_check! { HELD_LEASE_BESIDE_A_FOLD = reopening a_writer_opened_beside_a_folding_holder_is_refused_at_once, "008 (lakelands#1777): a handle opened for writing while the lease's holder is inside a projection transaction opens, and its take of the lease fails at once naming the holder; the holder's lock on the projection never makes it wait" }
engine_check! { READ_ONLY_HANDLE = reopening a_read_only_handle_refuses_the_lease_and_appends, "008: any number of readers may open a lake, and none of them can take the lease, append or seal, so only the writer extends the chain" }
engine_check! { LEASE_FREE = reopening a_read_only_handle_tells_whether_the_lease_is_free, "076 (lakelands#1395): `lease_free`, asked of a handle opened read-only, answers true while no handle holds the lease and false while one does, without taking it: the holder goes on appending, and once it gives the lease up, or its handle is dropped, the answer is true again" }
engine_check! { UNLEASED_HANDLE = reopening a_handle_that_never_took_the_lease_cannot_append_import_or_seal, "008: only the handle that took the lease extends the chain; another opened for writing, handed a copy of that lease, is refused an append, an import and a seal, and the writer goes on" }
engine_check! { APPENDED_OUTLIVES_ITS_HANDLE = reopening an_append_that_returned_is_read_by_the_next_handle, "seams, append, and 086: an append is durable before it returns, so the events are there, byte for byte and with the id, `prev`, `hash` and fence they were handed in with, for a handle opened after the writer's handle was dropped without closing: one event, a framed run, and a run across a seal" }

fn an_append_that_returned_is_read_by_the_next_handle(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let writer = harness
        .reopen(engine.lake(), OpenMode::Write)
        .map_err(|e| Failure::new(format!("opening a handle for writing: {e}")))?;
    let lease = writer.take_lease("the writer").must("taking the lease")?;
    // One event, a framed run, and a run across a seal (086).
    let mut events = chain(0, 1, &Digest::zero(), &lease);
    let (run, _) = framed(FORMAT, 1, 4, &events[0].hash, &lease);
    let first = chain(5, 2, &run[3].hash, &lease);
    let more = chain(7, 2, &first[1].hash, &lease);
    (writer.append(&lease, &events))
        .and_then(|()| writer.append(&lease, &run))
        .and_then(|()| seal(writer.as_ref(), &lease, &first).map(drop))
        .and_then(|()| writer.append(&lease, &more))
        .must("appending one event, a framed run and a run across a seal")?;
    events.extend(run.into_iter().chain(first).chain(more));
    // The writer ends without releasing its lease or closing the lake.
    drop(writer);
    let next = harness
        .reopen(engine.lake(), OpenMode::Read)
        .map_err(|e| Failure::new(format!("opening the next handle: {e}")))?;
    let read = next
        .read(Position(0), 100)
        .must("reading through the next handle")?;
    ensure!(
        read == events,
        "one event, a framed run and a run across a seal were appended and the appends \
         returned; the writer's handle was then dropped without closing, and a handle opened \
         after it reads {} event(s){}",
        read.len(),
        if read.len() == events.len() {
            " whose id, prev, hash, fence or bytes differ"
        } else {
            ""
        }
    );
    Ok(())
}

fn a_dropped_writer_releases_its_lease(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let writer = harness
        .reopen(engine.lake(), OpenMode::Write)
        .map_err(|e| Failure::new(format!("opening a second handle for writing: {e}")))?;
    writer
        .take_lease("the first writer")
        .must("taking the lease on the second handle")?;
    drop(writer);
    engine.take_lease("the next writer").map_err(|e| {
        Failure::new(format!(
            "the handle that held the lease was dropped without releasing it, and taking the \
             lease again was refused: {e}; a dropped handle must give its lease up"
        ))
    })?;
    Ok(())
}

fn a_writer_opened_beside_a_folding_holder_is_refused_at_once(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let holder = "writer 7 on host lake-a";
    engine.take_lease(holder).must("taking the lease")?;
    let projection = engine.projection();
    projection
        .begin()
        .must("beginning a projection transaction")?;
    let started = Instant::now();
    let answer = harness
        .reopen(engine.lake(), OpenMode::Write)
        .and_then(|second| second.take_lease("a second writer"));
    let waited = started.elapsed();
    projection.rollback();
    let refused = answer.must_fail("opening a second writer and taking the held lease")?;
    ensure!(
        match refused.situation() {
            Some(Situation::LeaseHeld { holder: h, .. }) => h == holder,
            Some(Situation::LeaseLocked { holder: h, .. }) => h.as_deref() == Some(holder),
            _ => false,
        } && waited < Duration::from_secs(1),
        "the holder `{holder}` is inside a projection transaction, and a second writer's open \
         and take of the lease answered \"{refused}\" after {waited:?}; it must be the lease's \
         refusal naming the holder, at once"
    );
    Ok(())
}

fn a_read_only_handle_refuses_the_lease_and_appends(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let first = chain(0, 2, &Digest::zero(), &lease);
    engine.append(&lease, &first).must("appending two events")?;
    let reader = harness
        .reopen(engine.lake(), OpenMode::Read)
        .map_err(|e| Failure::new(format!("opening a read-only handle: {e}")))?;
    ensure!(
        reader
            .read(Position(0), 10)
            .must("reading through the reader")?
            == first,
        "a read-only handle does not read the events the writer appended"
    );
    ensure!(
        reader.take_lease("a reader").is_err(),
        "a handle opened read-only took the lease"
    );
    let next = chain(2, 1, &first[1].hash, &lease);
    ensure!(
        reader.append(&lease, &next).is_err(),
        "a handle opened read-only appended under the writer's lease"
    );
    ensure!(
        seal(reader.as_ref(), &lease, &next).is_err(),
        "a handle opened read-only sealed a segment"
    );
    let log = engine.read(Position(0), 10).must("reading the log")?;
    ensure!(
        log == first,
        "the log holds {} events after the reader's refused append; it must hold the writer's 2",
        log.len()
    );
    Ok(())
}

fn a_read_only_handle_tells_whether_the_lease_is_free(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let reader = harness
        .reopen(engine.lake(), OpenMode::Read)
        .map_err(|e| Failure::new(format!("opening a read-only handle: {e}")))?;
    let free = |when: &str| reader.lease_free().must(&format!("asking {when}"));
    ensure!(
        free("before any writer took the lease")?,
        "no handle took the lease, yet a read-only handle says it is held"
    );
    let lease = engine.take_lease("the writer").must("taking the lease")?;
    ensure!(
        !free("while the writer holds the lease")?,
        "the writer holds the lease, yet a read-only handle says it is free"
    );
    let events = chain(0, 2, &Digest::zero(), &lease);
    engine
        .append(&lease, &events)
        .must("appending under the lease after it was asked about")?;
    ensure!(
        !free("again while the writer holds the lease")?,
        "the writer still holds the lease, yet asked again a read-only handle says it is free"
    );
    engine.release_lease(&lease).must("giving the lease up")?;
    ensure!(
        free("once the writer gave the lease up")?,
        "the writer gave the lease up, yet a read-only handle says it is held"
    );
    let writer = harness
        .reopen(engine.lake(), OpenMode::Write)
        .map_err(|e| Failure::new(format!("opening a second handle for writing: {e}")))?;
    writer
        .take_lease("the next writer")
        .must("taking the lease on the second handle")?;
    ensure!(
        !free("while the second handle holds the lease")?,
        "a second handle holds the lease, yet a read-only handle says it is free"
    );
    drop(writer);
    ensure!(
        free("once the second handle was dropped")?,
        "the handle that held the lease was dropped, yet a read-only handle says it is held"
    );
    Ok(())
}

fn a_handle_that_never_took_the_lease_cannot_append_import_or_seal(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let lease = engine.take_lease("the writer").must("taking the lease")?;
    let other = harness
        .reopen(engine.lake(), OpenMode::Write)
        .map_err(|e| Failure::new(format!("opening a second handle for writing: {e}")))?;
    let imported = other.import(&lease, &another_lakes_log());
    let tip = engine.tip().must("reading the tip")?;
    ensure!(
        matches!(imported, Err(Error::Unavailable { .. })) && tip.is_none(),
        "a handle opened for writing that never took the lease imported under the writer's \
         lease, answering {imported:?}, and the log ends at {tip:?}; it must be unavailable and \
         leave the lake empty"
    );
    let first = chain(0, 2, &Digest::zero(), &lease);
    engine.append(&lease, &first).must("appending two events")?;
    let next = chain(2, 1, &first[1].hash, &lease);
    let appended = other.append(&lease, &next);
    ensure!(
        matches!(appended, Err(Error::Unavailable { .. })),
        "a handle opened for writing that never took the lease appended under the writer's \
         lease, answering {appended:?}; it must be unavailable"
    );
    let sealed = seal(other.as_ref(), &lease, &next);
    ensure!(
        matches!(sealed, Err(Error::Unavailable { .. })),
        "a handle opened for writing that never took the lease sealed under the writer's \
         lease, answering {sealed:?}; it must be unavailable"
    );
    drop(other);
    let log = engine.read(Position(0), 10).must("reading the log")?;
    let sealed = engine.segments().must("listing the segments")?;
    ensure!(
        log == first && sealed.is_empty(),
        "after the other handle's refused append and seal the log holds {} event(s) and {} \
         sealed segment(s); it must hold the writer's 2 and none",
        log.len(),
        sealed.len()
    );
    engine
        .append(&lease, &next)
        .must("appending under the writer's lease after the other handle was dropped")?;
    Ok(())
}

fn appended_bytes_come_back_unchanged(engine: &dyn LakeEngine) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    // Traps for an engine that parses and re-serialises: a member name
    // beyond the basic plane sorts before one inside it in canonical
    // order and after it in byte order; a large number is written with
    // an explicit exponent sign; the text holds non-ASCII letters, quotes,
    // a backslash, a control character and a line separator.
    let odd = json!({
        "kind": "note",
        "\u{FF61}": 1,
        "\u{1F600}": 2,
        "large": 1.5e300,
        "text": "café \"quoted\" back\\slash \u{7} \u{2028} Grüße 🌊",
    });
    // Position 0 is written before any lease exists, under fence 0.
    let first = event(0, &Digest::zero(), 0, odd);
    let second = event(1, &first.hash, lease.fence, json!({"kind": "note", "n": 1}));
    let appended = vec![first, second];
    engine
        .append(&lease, &appended)
        .must("appending two events")?;

    let whole = engine.read(Position(0), 10).must("reading the log")?;
    ensure!(
        whole == appended,
        "the log read back is not what was appended; the engine must store and return \
         each event's members and bytes unchanged. appended {:?}, read {:?}",
        render(&appended),
        render(&whole)
    );
    let tail = engine
        .read(Position(1), 10)
        .must("reading from position 1")?;
    ensure!(
        tail == appended[1..],
        "reading from position 1 answered {:?}; it must answer the one event there",
        render(&tail)
    );
    let one = engine.read(Position(0), 1).must("reading one event")?;
    ensure!(
        one == appended[..1],
        "reading at most one event answered {} events",
        one.len()
    );
    let tip = engine.tip().must("reading the tip")?;
    ensure!(
        tip == Some((Position(1), appended[1].hash.clone())),
        "the tip after two events is {tip:?}; it must be position 1 and the second event's hash"
    );
    Ok(())
}

/// The events' bytes as text, for a failure message.
fn render(events: &[CanonicalEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| String::from_utf8_lossy(&e.bytes).into_owned())
        .collect()
}

fn a_stale_lease_cannot_append(engine: &dyn LakeEngine) -> Held {
    let old = engine.take_lease("first writer").must("taking the lease")?;
    engine.release_lease(&old).must("releasing the lease")?;
    let new = engine
        .take_lease("second writer")
        .must("taking the lease again")?;

    // The lake exists; the fence matters from position 1 on.
    let created = chain(0, 1, &Digest::zero(), &new);
    engine
        .append(&new, &created)
        .must("creating the lake under the current lease")?;
    let stale = chain(1, 1, &created[0].hash, &old);
    let refused = engine
        .append(&old, &stale)
        .must_fail("appending under a released lease")?;
    ensure!(
        matches!(refused, Error::Unavailable { .. }),
        "an append under a stale lease was refused as {refused:?}; it must be unavailable"
    );
    let wrong_fence = engine
        .append(&new, &stale)
        .must_fail("appending events that carry the old fence under the new lease")?;
    ensure!(
        is_invalid(&wrong_fence),
        "an event carrying another fence was refused as {wrong_fence:?}; it must be invalid"
    );
    let tip = engine.tip().must("reading the tip")?;
    ensure!(
        tip.as_ref().map(|t| t.0) == Some(Position(0)),
        "the stale appends were refused but the log now ends at {tip:?}; nothing may be appended"
    );
    engine
        .append(&new, &chain(1, 1, &created[0].hash, &new))
        .must("appending under the current lease")?;
    Ok(())
}

fn a_held_lease_is_refused_at_once_naming_its_holder(engine: &dyn LakeEngine) -> Held {
    let holder = "writer 7 on host lake-a";
    engine.take_lease(holder).must("taking the lease")?;
    let started = Instant::now();
    let refused = engine
        .take_lease("a second writer")
        .must_fail("taking a lease that is held")?;
    let waited = started.elapsed();
    let Some(Situation::LeaseHeld { holder: named, .. }) = refused.situation() else {
        return Err(Failure::new(format!(
            "taking a held lease was refused as {refused:?}; it must be unavailable, the lease \
             held"
        )));
    };
    ensure!(
        named == holder,
        "taking a held lease answered \"{refused}\", which does not name the holder \
         `{holder}`; the operator must learn who holds the lake"
    );
    ensure!(
        waited < Duration::from_secs(1),
        "taking a held lease took {waited:?} to be refused; it must fail at once, never wait"
    );
    Ok(())
}

fn a_holder_renews_its_lease_in_place_above_every_fence(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let (holder, other) = ("conformance import", "a second opener");
    let first = engine.take_lease(holder).must("taking the lease")?;
    let log = another_lakes_log();
    engine
        .import(&first, &log)
        .must("importing fences up to 9")?;
    let second = harness
        .reopen(engine.lake(), OpenMode::Write)
        .map_err(|e| Failure::new(format!("opening a second handle for writing: {e}")))?;
    let held = |r: Result<Lease, Error>| {
        matches!(&r, Err(e) if match e.situation() {
            Some(Situation::LeaseHeld { holder: h, .. }) => h == holder,
            Some(Situation::LeaseLocked { holder: h, .. }) => h.as_deref() == Some(holder),
            _ => false,
        })
        .then_some(())
        .ok_or_else(|| {
            Failure::new(format!(
                "a second opener's take answered {r:?}; the lease is held by `{holder}` throughout"
            ))
        })
    };
    // A renewal that frees the lease for a moment lets the racer in.
    let stop = AtomicBool::new(false);
    let (leases, raced) = std::thread::scope(|s| {
        let racer = s.spawn(|| {
            loop {
                held(second.take_lease(other))?;
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
            }
        });
        let leases: Result<Vec<_>, _> = (0..24).map(|_| engine.take_lease(holder)).collect();
        stop.store(true, Ordering::Relaxed);
        (
            leases,
            racer
                .join()
                .unwrap_or_else(|_| Err(Failure::new("the racer panicked"))),
        )
    });
    raced?;
    let leases = [
        vec![first],
        leases.must("renewing the lease by its holder's take")?,
    ]
    .concat();
    let fences: Vec<u64> = leases.iter().map(|l| l.fence).collect();
    ensure!(
        fences.windows(2).all(|w| w[0] < w[1])
            && fences[1] > 9
            && leases.iter().all(|l| l.holder == holder),
        "renewals after importing fences up to 9 answered {leases:?}; each above the one before and every fence in the log, for `{holder}`"
    );
    let tip = &log[log.len() - 1];
    let under = |lease: &Lease| chain(tip.position.0 + 1, 1, &tip.hash, lease);
    let (renewed, stale) = leases.split_last().expect("the first lease is there");
    for old in stale {
        let refused = engine
            .append(old, &under(old))
            .must_fail("appending under a renewed lease")?;
        ensure!(
            matches!(refused, Error::Unavailable { .. }),
            "an append under the renewed lease {old:?} was refused as {refused:?}, not as stale"
        );
        engine
            .release_lease(old)
            .must("releasing a renewed lease")?;
    }
    held(second.take_lease(other))?;
    engine
        .append(renewed, &under(renewed))
        .must("appending under the renewed lease")?;
    // A holder whose lease was lost is told so, not handed a new one.
    let taker = "a writer that took over";
    second
        .release_lease(renewed)
        .must("releasing as the holder")?;
    let lost = second.take_lease(taker).is_ok() || harness.lose_lease(engine.lake());
    ensure!(lost, "no second handle could take the lease over");
    let refused = engine
        .take_lease(holder)
        .must_fail("retaking a lost lease")?;
    ensure!(
        matches!(refused.situation(), Some(Situation::LeaseStale { fence, holder: Some(h), .. })
            if *fence == renewed.fence && h == taker),
        "the holder's take after `{taker}` took its lease over answered {refused:?}, not stale"
    );
    // So is a take for another holder: the handle holds a lease that is
    // no longer current, whoever it is asked for.
    let refused = engine
        .take_lease(other)
        .must_fail("taking a lost lease for another holder")?;
    ensure!(
        matches!(refused.situation(), Some(Situation::LeaseStale { fence, holder: Some(h), .. })
            if *fence == renewed.fence && h == taker),
        "a take for `{other}` on the handle whose lease `{taker}` took over answered {refused:?}, not stale"
    );
    Ok(())
}

fn a_renewal_finding_no_record_of_its_lease_is_refused_stale(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let holder = "conformance renewal";
    let lease = engine.take_lease(holder).must("taking the lease")?;
    if !harness.forget_lease(engine.lake()) {
        let second = harness
            .reopen(engine.lake(), OpenMode::Write)
            .map_err(|e| Failure::new(format!("opening a second handle for writing: {e}")))?;
        second
            .release_lease(&lease)
            .must("releasing as the holder")?;
    }
    let refused = engine
        .take_lease(holder)
        .must_fail("renewing a lease the lake keeps no record of")?;
    ensure!(
        matches!(refused.situation(), Some(Situation::LeaseStale { fence, holder: None, .. })
            if *fence == lease.fence),
        "the holder's renewal after its lease's record went answered {refused:?}, not stale naming no holder"
    );
    Ok(())
}

fn every_take_of_the_lease_has_a_greater_fence(engine: &dyn LakeEngine) -> Held {
    let mut fences = Vec::new();
    for holder in ["one", "two", "three"] {
        let lease = engine.take_lease(holder).must("taking the lease")?;
        fences.push(lease.fence);
        engine.release_lease(&lease).must("releasing the lease")?;
    }
    ensure!(
        fences.windows(2).all(|w| w[0] < w[1]),
        "three takes of the lease got fences {fences:?}; each must be greater than the one before"
    );
    Ok(())
}

fn an_append_with_a_gap_or_a_wrong_prev_is_refused_whole(engine: &dyn LakeEngine) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let first = chain(0, 2, &Digest::zero(), &lease);
    engine.append(&lease, &first).must("appending two events")?;
    let tip_hash = first[1].hash.clone();

    let gap = chain(3, 2, &tip_hash, &lease);
    engine
        .append(&lease, &gap)
        .must_fail("appending from position 3 when the next position is 2")?;
    let overlap = chain(1, 2, &tip_hash, &lease);
    engine
        .append(&lease, &overlap)
        .must_fail("appending from position 1 when the next position is 2")?;
    let mut wrong_prev = chain(2, 3, &tip_hash, &lease);
    wrong_prev[2].prev = Digest::zero();
    engine
        .append(&lease, &wrong_prev)
        .must_fail("appending three events whose last names the wrong prev")?;
    let off_tip = chain(2, 1, &Digest::zero(), &lease);
    engine
        .append(&lease, &off_tip)
        .must_fail("appending an event whose prev is not the tip's hash")?;

    let log = engine.read(Position(0), 100).must("reading the log")?;
    ensure!(
        log == first,
        "after four refused appends the log holds {} events; a refused append must append \
         nothing, not even its valid first events",
        log.len()
    );
    Ok(())
}

fn a_sealed_segment_is_digested_over_its_events_as_they_restore(engine: &dyn LakeEngine) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let events = chain(0, 3, &Digest::zero(), &lease);
    let empty = seal(engine, &lease, &events).must("sealing an empty segment")?;
    let tip = engine.tip().must("reading the tip")?;
    ensure!(
        empty.is_none() && tip.is_none(),
        "sealing an empty active segment answered {empty:?} and left the tip {tip:?}; there is \
         nothing to seal, and the events that would begin the next segment are not added"
    );
    engine
        .append(&lease, &events)
        .must("appending three events")?;
    let next = chain(3, 1, &events[2].hash, &lease);
    let mut handed = None;
    let sealed = engine
        .seal_segment(&lease, false, &mut |closed| {
            handed = Some(closed.clone());
            Ok(next.clone())
        })
        .must("sealing the segment")?
        .ok_or_else(|| Failure::new("sealing a segment of three events answered none"))?;

    let mut file = Vec::new();
    for e in &events {
        file.extend_from_slice(&e.bytes);
        file.push(b'\n');
    }
    let digest = lakelands_core::canonical::hex(&Sha256::digest(&file));
    ensure!(
        sealed.first == Position(0) && sealed.last == Position(2) && sealed.digest.0 == digest,
        "the sealed segment is {sealed:?}; it must run from 0 to 2 with digest {digest}"
    );
    let segments = engine.segments().must("listing the segments")?;
    let begun = engine.read(Position(3), 10).must("reading the log")?;
    ensure!(
        segments == vec![sealed.clone()] && handed.as_ref() == Some(&sealed) && begun == next,
        "the segments listed are {segments:?}, `first` was handed {handed:?} and the next \
         segment holds {begun:?}; they must be the one just sealed, twice, and the event the \
         seal was handed"
    );
    Ok(())
}

fn releasing_a_stale_lease_leaves_the_current_holders_lease(engine: &dyn LakeEngine) -> Held {
    let old = engine.take_lease("first writer").must("taking the lease")?;
    engine.release_lease(&old).must("releasing the lease")?;
    let new = engine
        .take_lease("second writer")
        .must("taking the lease again")?;
    engine
        .release_lease(&old)
        .must("releasing the stale lease again")?;
    engine
        .append(&new, &chain(0, 2, &Digest::zero(), &new))
        .must("appending under the current lease after a stale release")?;
    let held = engine.take_lease("a third writer");
    ensure!(
        held.is_err(),
        "after the stale lease was released a third writer took the lease: {held:?}; the \
         current holder must keep it"
    );
    Ok(())
}

fn reading_past_the_tip_or_with_limit_zero_answers_nothing(engine: &dyn LakeEngine) -> Held {
    let empty = engine.tip().must("reading the tip of an empty lake")?;
    ensure!(
        empty.is_none(),
        "an empty lake has the tip {empty:?}; it has none"
    );
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let events = chain(0, 3, &Digest::zero(), &lease);
    engine
        .append(&lease, &events)
        .must("appending three events")?;
    for (from, limit, expected) in [
        (0, 0, 0),
        (3, 10, 0),
        (u64::MAX, 10, 0),
        (1, 1, 1),
        (1, 10, 2),
    ] {
        let got = engine
            .read(Position(from), limit)
            .must(&format!("reading from {from}, at most {limit}"))?;
        ensure!(
            got.len() == expected && got.first().is_none_or(|e| e.position == Position(from)),
            "reading from {from}, at most {limit}, of a log holding 0 to 2 answered {} event(s) \
             starting at {:?}; it must answer {expected} starting at {from}",
            got.len(),
            got.first().map(|e| e.position)
        );
    }
    Ok(())
}

fn an_event_at_position_zero_with_a_fence_is_refused(engine: &dyn LakeEngine) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let fenced = event(0, &Digest::zero(), lease.fence, json!({"kind": "note"}));
    let refused = engine
        .append(&lease, &[fenced])
        .must_fail("appending position 0 under the lease's fence")?;
    ensure!(
        is_invalid(&refused),
        "the event at position 0 carrying fence {} was refused as {refused:?}; it must be invalid",
        lease.fence
    );
    let tip = engine.tip().must("reading the tip")?;
    ensure!(tip.is_none(), "the refused event left the tip {tip:?}");
    Ok(())
}

fn sealing_under_a_stale_lease_is_refused_and_two_seals_list_contiguous_ranges(
    engine: &dyn LakeEngine,
) -> Held {
    let old = engine.take_lease("first writer").must("taking the lease")?;
    engine.release_lease(&old).must("releasing the lease")?;
    let lease = engine
        .take_lease("second writer")
        .must("taking the lease again")?;
    let first = chain(0, 2, &Digest::zero(), &lease);
    engine.append(&lease, &first).must("appending two events")?;
    let more = chain(2, 3, &first[1].hash, &lease);
    let stale = seal(engine, &old, &more);
    ensure!(
        matches!(stale, Err(Error::Unavailable { .. })),
        "sealing under a released lease answered {stale:?}; it must be unavailable"
    );
    seal(engine, &lease, &more).must("sealing the first segment")?;
    let last = chain(5, 1, &more[2].hash, &lease);
    seal(engine, &lease, &last).must("sealing the second segment")?;
    let ranges: Vec<(u64, u64)> = engine
        .segments()
        .must("listing the segments")?
        .iter()
        .map(|s| (s.first.0, s.last.0))
        .collect();
    ensure!(
        ranges == [(0, 1), (2, 4)],
        "two seals listed the ranges {ranges:?}; they must start at 0 and follow each other: \
         [(0, 1), (2, 4)]"
    );
    Ok(())
}

fn a_seal_that_cannot_begin_the_next_segment_leaves_the_log_as_it_was(
    engine: &dyn LakeEngine,
) -> Held {
    let old = engine.take_lease("first writer").must("taking the lease")?;
    engine.release_lease(&old).must("releasing the lease")?;
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let mut log = chain(0, 2, &Digest::zero(), &lease);
    engine.append(&lease, &log).must("appending two events")?;
    let fails = Error::unavailable(Situation::Moved);
    // With nothing sealed, and again behind a sealed segment.
    for sealed in [vec![], vec![(0, 2)]] {
        let (at, last) = (log.len() as u64, log.len() - 1);
        let next = |at, prev: usize| Ok(chain(at, 1, &log[prev].hash, &lease));
        let (own, import, stale) = ((&lease, false), (&lease, true), (&old, false));
        for (what, (held, imported), answer) in [
            ("a `prev` other than the tip's hash", own, next(at, 0)),
            ("a position past the next", own, next(at + 1, last)),
            ("no event", own, Ok(vec![])),
            ("an error from `first`", own, Err(fails.clone())),
            ("an import behind appended events", import, next(at, last)),
            ("its events under a stale lease", stale, next(at, last)),
        ] {
            let (mut asked, invalid) = (false, answer.is_ok() && held == &lease);
            let mut answer = Some(answer);
            let refused = engine.seal_segment(held, imported, &mut |_| {
                asked = true;
                answer.take().unwrap_or_else(|| Ok(vec![]))
            });
            let as_it_must = match &refused {
                Err(e) if invalid => is_invalid(e),
                Err(e) => matches!(e, Error::Unavailable { .. }) && asked == (held == &lease),
                Ok(_) => false,
            };
            let segments = engine.segments().must("listing the segments")?;
            let ranges: Vec<_> = segments.iter().map(|s| (s.first.0, s.last.0)).collect();
            let tip = engine.tip().must("reading the tip")?;
            let want = Some((Position(at - 1), log[last].hash.clone()));
            ensure!(
                as_it_must && ranges == sealed && tip == want,
                "a seal handed {what} answered {refused:?} (`first` asked: {asked}) and left the \
                 segments {ranges:?} and the tip {tip:?}; it must be refused (invalid for \
                 events that cannot enter and for none, `first`'s own error, unavailable under \
                 a stale lease before `first` is asked) and leave {sealed:?} and {want:?}"
            );
        }
        if sealed.is_empty() {
            let more = chain(2, 1, &log[1].hash, &lease);
            engine.append(&lease, &more).must("appending behind them")?;
            let next = chain(3, 1, &more[0].hash, &lease);
            let closed = seal(engine, &lease, &next).must("sealing after them")?;
            log = [log, more, next].concat();
            let read = engine.read(Position(0), 10).must("reading the log")?;
            ensure!(
                closed.as_ref().map(|s| (s.first.0, s.last.0)) == Some((0, 2)) && read == log,
                "after the refused seals the next one closed {closed:?} and the log reads \
                 {read:?}; the append between landed in the first segment, closed as one, 0 to 2"
            );
        }
    }
    Ok(())
}

fn opening_a_missing_lake_to_read_or_write_is_unavailable_and_create_opens_an_existing_one(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let missing = lakelands_api::id::LakeId::from(format!("{}-never-created", engine.lake()));
    for mode in [OpenMode::Read, OpenMode::Write] {
        let opened = harness.reopen(&missing, mode).map(|e| e.lake().clone());
        ensure!(
            matches!(opened, Err(Error::Unavailable { .. })),
            "opening a lake that does not exist {mode:?} answered {opened:?}; it must be \
             unavailable"
        );
    }
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let events = chain(0, 2, &Digest::zero(), &lease);
    engine
        .append(&lease, &events)
        .must("appending two events")?;
    let again = harness
        .reopen(engine.lake(), OpenMode::Create)
        .map_err(|e| Failure::new(format!("creating a lake that exists failed: {e}")))?;
    let tip = again.tip().must("reading the tip through the new handle")?;
    ensure!(
        tip.as_ref().map(|t| t.0) == Some(Position(1)),
        "create on an existing lake opened it with the tip {tip:?}; it must open it as it is, \
         ending at 1"
    );
    Ok(())
}

fn a_read_only_open_creates_and_changes_nothing(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let missing = lakelands_api::id::LakeId::from(format!("{}-read-only", engine.lake()));
    for attempt in ["first", "second"] {
        let opened = harness
            .reopen(&missing, OpenMode::Read)
            .map(|e| e.lake().clone());
        ensure!(
            matches!(opened, Err(Error::Unavailable { .. })),
            "the {attempt} read-only open of a lake that does not exist answered {opened:?}; it \
             must be unavailable, and create nothing a later open would find"
        );
    }
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let events = chain(0, 2, &Digest::zero(), &lease);
    engine
        .append(&lease, &events)
        .must("appending two events")?;
    let p = engine.projection();
    p.begin().must("beginning a transaction")?;
    p.commit(Position(1)).must("committing through 1")?;
    let reader = harness
        .reopen(engine.lake(), OpenMode::Read)
        .map_err(|e| Failure::new(format!("opening a read-only handle: {e}")))?;
    let begun = reader.projection().begin();
    ensure!(
        matches!(begun, Err(Error::Unavailable { .. })),
        "a read-only handle began a projection transaction: {begun:?}; it must be unavailable"
    );
    let cleared = reader.projection().clear();
    ensure!(
        matches!(cleared, Err(Error::Unavailable { .. })),
        "a read-only handle cleared the projection: {cleared:?}; it must be unavailable"
    );
    let tip = engine.tip().must("reading the tip")?;
    let folded = engine
        .projection()
        .folded_through()
        .must("reading the folded position")?;
    ensure!(
        tip.as_ref().map(|t| t.0) == Some(Position(1)) && folded == Some(Position(1)),
        "after a read-only handle opened, the log ends at {tip:?} and the projection is folded \
         through {folded:?}; both must be as the writer left them, at 1"
    );
    Ok(())
}

/// The events of another lake's log: fence 0 at position 0, then two
/// writers' events under fences 5 and 9.
fn another_lakes_log() -> Vec<CanonicalEvent> {
    let mut out: Vec<CanonicalEvent> = Vec::new();
    for (position, fence) in [(0, 0), (1, 5), (2, 5), (3, 9), (4, 9)] {
        let prev = out.last().map_or_else(Digest::zero, |e| e.hash.clone());
        out.push(event(
            position,
            &prev,
            fence,
            json!({"kind": "note", "n": position}),
        ));
    }
    out
}

fn an_import_keeps_each_events_fence_and_the_next_lease_is_greater(
    engine: &dyn LakeEngine,
) -> Held {
    let lease = engine
        .take_lease("conformance import")
        .must("taking the lease")?;
    let log = another_lakes_log();
    engine
        .import(&lease, &log[..3])
        .must("importing the first three events")?;
    let falling = event(3, &log[2].hash, 4, json!({"kind": "note", "n": 3}));
    let refused = engine
        .import(&lease, &[falling])
        .must_fail("importing an event whose fence falls below the one before it")?;
    ensure!(
        matches!(refused, lakelands_api::Error::Refused { .. }),
        "an imported event whose fence falls was refused as {refused:?}; it must be invalid"
    );
    engine
        .import(&lease, &log[3..])
        .must("importing the rest")?;
    let read = engine.read(Position(0), 10).must("reading the log")?;
    ensure!(
        read == log,
        "the imported log reads back as {:?}; it must be the events imported, fences and bytes \
         unchanged: {:?}",
        render(&read),
        render(&log)
    );
    engine.release_lease(&lease).must("releasing the lease")?;
    let next = engine
        .take_lease("conformance")
        .must("taking the lease again")?;
    ensure!(
        next.fence > 9,
        "the lease taken after an import of fences up to 9 has fence {}; it must be greater",
        next.fence
    );
    Ok(())
}

fn an_import_is_refused_once_the_log_holds_an_appended_event(engine: &dyn LakeEngine) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let first = event(0, &Digest::zero(), 0, json!({"kind": "note", "n": 0}));
    engine
        .append(&lease, std::slice::from_ref(&first))
        .must("appending position 0")?;
    let carried = event(1, &first.hash, 5, json!({"kind": "note", "n": 1}));
    let refused = engine
        .import(&lease, &[carried])
        .must_fail("importing into a log that holds an appended event")?;
    ensure!(
        matches!(refused, lakelands_api::Error::Refused { .. }),
        "an import into a log that holds an appended event was refused as {refused:?}; it \
         must be invalid"
    );
    let log = engine.read(Position(0), 10).must("reading the log")?;
    ensure!(
        log == [first],
        "the log holds {} events after the refused import; it must hold the one appended",
        log.len()
    );
    Ok(())
}

/// The format the frames here are written in.
const FORMAT: u64 = lakelands_api::event::LOG_FORMAT_VERSION as u64;

/// `n` chained events of format `v` from position `start`, following
/// `prev`, under `lease`, sharing `known_at` and their body's `kind`, as
/// one append stores them (`lakelands_core::log::frame_append`), and the events
/// they restore to.
fn framed(
    v: u64,
    start: u64,
    n: u64,
    prev: &Digest,
    lease: &Lease,
) -> (Vec<CanonicalEvent>, Vec<serde_json::Value>) {
    let mut prev = prev.clone();
    let (mut stored, mut events) = (Vec::new(), Vec::new());
    for p in start..start + n {
        // Position 0 is written before any lease exists, under fence 0.
        let fence = if p == 0 { 0 } else { lease.fence };
        let mut event = json!({
            "body": {"kind": "note", "n": p},
            "fence": fence,
            "id": format!("{p:032x}"),
            "known_at": "2026-01-01T00:00:00.000000Z",
            "position": p,
            "prev": prev.0,
            "v": v,
        });
        let hash = Digest(lakelands_core::canonical::sha256_hex(&event));
        event["hash"] = json!(hash.0);
        stored.push(CanonicalEvent {
            position: Position(p),
            id: lakelands_api::event::EventId(format!("{p:032x}")),
            prev: prev.clone(),
            hash: hash.clone(),
            fence,
            bytes: lakelands_core::canonical::to_vec(&event),
            frame: None,
        });
        events.push(event);
        prev = hash;
    }
    lakelands_core::log::frame_append(&mut stored);
    (stored, events)
}

/// The events `stored` restore to, or the first flaw.
fn restored_all(
    stored: &[CanonicalEvent],
) -> std::result::Result<Vec<serde_json::Value>, lakelands_api::error::Flaw> {
    let mut restorer = lakelands_core::log::Restorer::default();
    stored
        .iter()
        .map(|e| restorer.restore_json(e).map(|(event, _)| event))
        .collect()
}

fn a_framed_append_comes_back_unchanged_read_from_within_it(engine: &dyn LakeEngine) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let first = chain(0, 1, &Digest::zero(), &lease);
    engine.append(&lease, &first).must("appending one event")?;
    let (stored, events) = framed(FORMAT, 1, 4, &first[0].hash, &lease);
    ensure!(
        stored.iter().all(|e| e.frame.is_some()),
        "four events that share members are stored with a frame, and they are \
         stored as {:?}",
        render(&stored)
    );
    engine
        .append(&lease, &stored)
        .must("appending four events framed")?;
    let whole = [first, stored.clone()].concat();
    for (from, limit) in [(0, 10), (1, 10), (2, 2), (4, 10)] {
        let read = engine
            .read(Position(from), limit)
            .must(&format!("reading from position {from}"))?;
        let want = &whole[from as usize..whole.len().min(from as usize + limit as usize)];
        ensure!(
            read == want,
            "reading {limit} from position {from} answered {:?}; it must answer the events as \
             appended, each with its frame, {:?}",
            render(&read),
            render(want)
        );
    }
    for at in 1..5 {
        let one = engine
            .read(Position(at), 1)
            .must(&format!("reading position {at}"))?;
        let back = restored_all(&one);
        ensure!(
            one == whole[at as usize..=at as usize]
                && back.as_ref().ok() == Some(&events[at as usize - 1..at as usize].to_vec()),
            "the event at {at}, read alone, comes back with its frame and restores to the event \
             it was made from; it answered {:?}, which restores to {back:?}",
            render(&one)
        );
    }
    Ok(())
}

fn an_append_that_holds_a_frame_in_part_is_refused_whole(engine: &dyn LakeEngine) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let (stored, _) = framed(FORMAT, 0, 3, &Digest::zero(), &lease);
    let refused = |answer: lakelands_api::Result<()>, position: u64, what: &str| -> Held {
        let case = crate::fixture::invalid_case(&answer);
        ensure!(
            case == Some(&lakelands_api::error::Case::AppendFrame {
                position: Position(position)
            }),
            "{what} is refused as `append_frame` at {position}, and it answered {answer:?}"
        );
        Ok(())
    };
    refused(
        engine.append(&lease, &stored[..2]),
        0,
        "an append of two of the three events a frame covers",
    )?;
    let mut unframed = stored.clone();
    unframed[1].frame = None;
    refused(
        engine.append(&lease, &unframed),
        1,
        "an append whose second event lacks the frame its first carries",
    )?;
    let tip = engine.tip().must("reading the tip")?;
    ensure!(
        tip.is_none(),
        "a refused append appends nothing, and the tip is {tip:?}"
    );
    // The first event alone, whole, and then the frame's later events.
    let mut whole = stored[0].clone();
    (whole.bytes, whole.frame) = (
        lakelands_core::canonical::to_vec(
            &restored_all(&stored[..1]).map_err(|f| Failure::new(format!("{f:?}")))?[0],
        ),
        None,
    );
    engine
        .append(&lease, &[whole])
        .must("appending the first event whole")?;
    refused(
        engine.append(&lease, &stored[1..]),
        1,
        "an append of a frame's events after its first",
    )?;
    let log = engine.read(Position(0), 10).must("reading the log")?;
    ensure!(
        log.len() == 1,
        "a refused append appends nothing, and the log holds {} events",
        log.len()
    );
    Ok(())
}

fn a_segment_of_whole_lines_and_framed_ones_is_digested_over_its_events_restored(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    let lease = engine.take_lease("conformance").must("taking the lease")?;
    let whole = chain(0, 2, &Digest::zero(), &lease);
    let read = |e: &CanonicalEvent| serde_json::from_slice::<serde_json::Value>(&e.bytes);
    let events: std::result::Result<Vec<_>, _> = whole.iter().map(read).collect();
    let mut events = events.map_err(|e| Failure::new(format!("a line is JSON: {e}")))?;
    ensure!(
        whole.iter().all(|e| e.frame.is_none()),
        "events appended one by one are stored as whole lines, and they are stored as {:?}",
        render(&whole)
    );
    for line in whole.chunks(1) {
        engine.append(&lease, line).must("appending one event")?;
    }
    let (newer, more) = framed(FORMAT, 2, 3, &whole[1].hash, &lease);
    engine
        .append(&lease, &newer)
        .must("appending three events framed")?;
    events.extend(more);
    // The writer stops in the middle of the segment; another handle takes
    // the lease, appends the rest and seals it.
    engine.release_lease(&lease).must("releasing the lease")?;
    let writer = harness
        .reopen(engine.lake(), OpenMode::Write)
        .map_err(|e| Failure::new(format!("opening a second handle for writing: {e}")))?;
    let lease = writer
        .take_lease("the next writer")
        .must("taking the lease on the second handle")?;
    let (later, more) = framed(FORMAT, 5, 3, &newer[2].hash, &lease);
    writer
        .append(&lease, &later)
        .must("appending three more events framed")?;
    events.extend(more);
    let next = chain(8, 1, &later[2].hash, &lease);
    let sealed = seal(writer.as_ref(), &lease, &next)
        .must("sealing the segment")?
        .ok_or_else(|| Failure::new("sealing a segment of eight events answered none"))?;
    let mut file = Vec::new();
    for e in &events {
        file.extend(lakelands_core::canonical::to_vec(e));
        file.push(b'\n');
    }
    let digest = lakelands_core::canonical::hex(&Sha256::digest(&file));
    ensure!(
        (sealed.first, sealed.last, &sealed.digest.0) == (Position(0), Position(7), &digest),
        "the sealed segment is {sealed:?}; it must run from 0 to 7 with the digest of its events \
         as restored, {digest}"
    );
    let log = writer.read(Position(0), 10).must("reading the log")?;
    let want = [whole, newer, later, next].concat();
    ensure!(
        log == want,
        "the log reads back {:?}; it must be what was appended, {:?}",
        render(&log),
        render(&want)
    );
    Ok(())
}

/// The line of the event at `at` among `stored`, edited by `edit`, both
/// as its event holds it and inside the block they share, whose stored
/// bytes are compressed again and its `raw` and `stored` theirs, so that
/// only the line is wrong.
fn edit_line(stored: &mut [CanonicalEvent], at: usize, edit: impl FnOnce(&mut Value)) -> Held {
    use std::io::Write as _;
    let broken = |what: &str| Failure::new(format!("a framed append's block {what}"));
    let mut line: Value = serde_json::from_slice(&stored[at].bytes)
        .map_err(|e| Failure::new(format!("a stored line is JSON: {e}")))?;
    edit(&mut line);
    let edited = lakelands_core::canonical::to_vec(&line);
    let frame = stored[at]
        .frame
        .clone()
        .ok_or_else(|| broken("is carried"))?;
    let block = lakelands_core::log::block_of(&frame).and_then(|b| b.ok());
    let block = block.ok_or_else(|| broken("is one"))?;
    let feed = frame.bytes.iter().position(|b| *b == b'\n').unwrap_or(0);
    let raw = lakelands_core::log::inflate(&block, &frame.bytes[feed + 1..])
        .map_err(|_| broken("inflates"))?;
    let mut lines: Vec<&[u8]> = raw[..raw.len() - 1].split(|b| *b == b'\n').collect();
    let framed = usize::from(
        lines
            .first()
            .is_some_and(|l| l.starts_with(b"{\"events\":")),
    );
    lines[at - (frame.first.0 - stored[0].position.0) as usize + framed] = &edited;
    let mut raw = Vec::new();
    for l in lines {
        raw.extend_from_slice(l);
        raw.push(b'\n');
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
    let z = z
        .write_all(&raw)
        .and_then(|()| z.finish())
        .map_err(|_| broken("compresses"))?;
    let (raw, stored_bytes) = (raw.len() as u64, z.len() as u64);
    let mut bytes = lakelands_core::log::Block {
        raw,
        stored: stored_bytes,
        ..block
    }
    .line(FORMAT);
    bytes.push(b'\n');
    bytes.extend(z);
    let edited_frame = std::sync::Arc::new(Frame {
        bytes,
        ..Frame::clone(&frame)
    });
    stored[at].bytes = edited;
    for e in stored
        .iter_mut()
        .filter(|e| e.frame.as_ref() == Some(&frame))
    {
        e.frame = Some(edited_frame.clone());
    }
    Ok(())
}

fn a_framed_append_that_does_not_restore_comes_back_unchanged_and_is_refused_where_it_is_restored(
    engine: &dyn LakeEngine,
    harness: &dyn EngineHarness,
) -> Held {
    type Plant = fn(&mut [CanonicalEvent]) -> Held;
    let breaks: [(&str, u64, Flaw, Plant); 4] = [
        (
            "the second event's line holds `known_at`, which its frame holds",
            1,
            Flaw::FramedTwice {
                member: "known_at".into(),
            },
            |s| {
                edit_line(s, 1, |l| {
                    l["known_at"] = json!("2026-01-01T00:00:00.000000Z")
                })
            },
        ),
        (
            "the second event's line holds `hash`, which its block decides",
            1,
            Flaw::FramedTwice {
                member: "hash".into(),
            },
            |s| edit_line(s, 1, |l| l["hash"] = json!(Digest::zero().0)),
        ),
        (
            "the second event's line holds `v`, which its block decides",
            1,
            Flaw::FramedTwice { member: "v".into() },
            |s| edit_line(s, 1, |l| l["v"] = json!(FORMAT - 1)),
        ),
        (
            "the second event's line holds `frame`, as a frame line does",
            1,
            Flaw::FrameInFrame,
            |s| edit_line(s, 1, |l| l["frame"] = json!({})),
        ),
    ];
    for (i, (what, at, flaw, plant)) in breaks.into_iter().enumerate() {
        // Each break on a lake of its own: a seal refused leaves it active.
        let own = match i {
            0 => None,
            _ => Some(
                harness
                    .fresh()
                    .map_err(|e| Failure::new(format!("opening a fresh lake: {e}")))?,
            ),
        };
        let engine = own.as_deref().unwrap_or(engine);
        let lease = engine.take_lease("conformance").must("taking the lease")?;
        let (mut stored, _) = framed(FORMAT, 0, 3, &Digest::zero(), &lease);
        plant(&mut stored)?;
        engine
            .append(&lease, &stored)
            .must(&format!("appending three events framed where {what}"))?;
        let read = engine.read(Position(0), 10).must("reading the log")?;
        let back = lakelands_core::log::restore_json(&read[at as usize]);
        ensure!(
            read == stored && back.as_ref().err() == Some(&flaw),
            "where {what}, the log reads back {:?}, as appended, and the event at {at} is \
             refused as {flaw:?} where it is restored; it restores to {back:?}",
            render(&read)
        );
        let next = chain(3, 1, &stored[2].hash, &lease);
        let sealed = seal(engine, &lease, &next);
        let damaged = match sealed.as_ref().err().and_then(Error::situation) {
            Some(Situation::Damaged { position, flaw, .. }) => Some((*position, flaw)),
            _ => None,
        };
        let segments = engine.segments().must("listing the segments")?;
        let tip = engine.tip().must("reading the tip")?;
        ensure!(
            damaged == Some((Some(Position(at)), &flaw))
                && segments.is_empty()
                && tip.as_ref().map(|(p, _)| *p) == Some(Position(2)),
            "where {what}, sealing the segment is refused as `damaged` at {at}, naming \
             {flaw:?}, and seals nothing; it answered {sealed:?}, with the segments {segments:?} \
             and the tip {tip:?}"
        );
    }
    Ok(())
}
