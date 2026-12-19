# 132 — An append flushes the disk once, and a clean open flushes nothing

## What is decided

**Accepted** on lakelands#2093, in the epic lakelands#2125 (2026-12-15,
by the operator, who answered questions 1 to 4 as recommended, and
question 5 the same day after a second Linux disk). It extends
`docs/decisions/060-an-append-syncs-its-two-files-at-once.md`, and
as built (option D, "D as built" below) it **narrows** 060's first
rule. Before an append returns, the segment is on disk, and it holds
the group's index lines in its commit line; the index is not. The
index is owed a flush, which the next seal pays, and a writer's open
writes it again from the segment. 060's other rules stay: a failed sync
writes the group again and a second failure stops the handle, and
every open checks the last group's digest. Record 060 is not edited,
and its status does not change. This record changes how the files
reach the disk, and what a writer's open writes and flushes. The build
is lakelands#2176. Question 5's second answer, which took D in, is the
operator's; the topic leader recorded it on lakelands#2176
(https://github.com/wildstuff/lakelands/issues/2176#issuecomment-7752825659) and widened the
issue's Owns line to the log format and core's log reader and export
(see "The operator's answers").

### What it costs today

On the SQLite engine, the first durable apply costs about seven times
what it costs on memory, and opening an empty lake costs two hundred
times as much. Nearly all of the difference is waiting for the disk.

Measured on an Apple M4 Pro, internal SSD, APFS, release build of the
`apply-bench` binary on the `measure/apply-sqlite` branch, applied onto
`develop`. There were six runs, and each line in a run is the best of
three. Load average 1.56 to 1.68. The Linux column was measured in this pull
request on a Linux build host (24 cores, ext4 on NVMe, volatile write
cache, see "Linux measurement" below): two series of five runs, the median
and the range of all ten (the durable-step rows: one series of five), at
load average 7 to 13. The host is shared, so the series were not run
under a low load, and the two agree within a few percent.

| measure | macOS median | macOS range | Linux |
|---|---|---|---|
| first apply, durable step, memory | 1.97 ms | 1.93–2.07 | 3.00 ms (2.95–3.33) |
| first apply, durable step, SQLite | 13.60 ms | 13.04–13.77 | 15.13 ms (14.90–22.33) |
| open of an empty lake, memory, wall | 0.125 ms | 0.12–0.15 | 0.28 ms (0.20–0.39) |
| open of an empty lake, SQLite, wall | 24.84 ms | 24.16–25.20 | 39.2 ms (34.3–39.7) |
| of which `open.lease` (take, recover, settle) | 15.77 ms | 14.93–16.34 | not measured (see below) |
| of which `open.leased` (the `lease_taken` append) | 8.43 ms | 8.30–8.97 | not measured (see below) |
| of which CPU | 2.90 ms | 2.86–3.06 | 3.2 ms (2.97–3.48) |
| open of a lake that holds the bundle, SQLite, wall | 50.5 ms | 49.6–51.7 | 73.9 ms (71.6–78.3) |

The disk primitives on the same Mac come from `scripts/sync-bench.py`,
which is described below. It ran 200 timed iterations per case, six runs
per series, in two series. Each cell is the median of the six runs'
medians, followed by the range of those medians. Series 1 ran under high
load (load average 5.1 to 8.8), so series 2 repeated it at a lower load
(2.5 to 3.9). The two agree within a few percent.

| primitive (µs) | series 1, high load | series 2, repeat | Linux |
|---|---|---|---|
| one file, `fsync` | 45 (42–59) | 46 (39–67) | 6110 (6089–11991) |
| one file, `F_FULLFSYNC` | 4020 (3992–4063) | 4066 (4008–5370) | 6107 (6084–6169) |
| one file, `F_BARRIERFSYNC` | 354 (348–484) | 350 (207–466) | not run (macOS only) |
| pair, full beside full (today) | 8026 (8008–8968) | 8023 (7993–9964) | 12221 (12111–12287) |
| pair, full after full | 8008 | 8018 (8002–8744) | 7919 (7863–8081) |
| pair, `fsync` of the segment, then full of the index | 4065 | 4046 (4026–4862) | 7953 (7858–8027) |
| pair, `fsync` beside `fsync`, then full of the index | 4054 | 4076 (4012–4936) | 12624 (12503–12730) |
| one file that carries both, full | 4014 | 4070 (4005–4980) | 6142 (6097–6277) |
| pair, barrier of the segment, then full of the index | 5001 | 5171 (5006–5515) | not run (macOS only) |
| pair, barrier after barrier | 1090 (408–1250) | 1114 (342–2453) | not run (macOS only) |
| lease, truncate, write, full (today) | 4031 | 4108 (4010–4774) | 6187 (6100–6417) |
| lease, truncate, write, no sync | 42 (6–50) | 19 (6–48) | 12 (9–15) |
| lease, write in place, full | 4002 | 4033 (4001–5028) | 1756 (1734–1771) |
| lease, write in place, `fsync` | 58 (36–60) | 40 (33–58) | 6115 (6088–11811) |
| lease, write in place, barrier | 231 (147–292) | 240 (156–496) | not run (macOS only) |

The volume a flush carries does not change its price. A pair that
writes the first apply's real volume (a 20 694-byte segment and an
8 115-byte index) costs the same as one that writes 4 KiB and 128 bytes:
8.0 ms full beside full, 4.0 ms `fsync` then full. That was five runs
at load 2.9 to 3.0.

So, on this Mac:

- **The durable step.** It spends 8 ms on two device flushes, against
  memory's 2.0 ms. The remaining 2.6–3.6 ms is not flush volume (as just
  measured) and is not split here: it is the engine's own writing, the
  projection's commit, and the bookkeeping around them.
- **The open of an empty lake.** It flushes the device five times, about
  20 ms, against 4.7 ms of everything else, of which 2.9 ms is CPU:
  - the lease file is written and flushed (4 ms);
  - the settle rewrites the last group and flushes the pair (8 ms);
  - `lease_taken` is appended and flushes the pair (8 ms).
- **The parallel pair costs nothing less on macOS.** Two `F_FULLFSYNC`s
  side by side cost exactly two in a row, because each flushes the whole
  device cache and the device does them one after the other. 060's gain
  from the parallel pair (lakelands#1037) was a Linux gain; on the
  measured Linux disk it does not show (see the Linux column).

### What the operating systems promise, and who keeps each promise

Rust's `File::sync_data` and `File::sync_all` are `F_FULLFSYNC` on
macOS (measured: 4 ms against the 45 µs of a plain `fsync`), and
`fdatasync` and `fsync` on Linux. The engine calls only those today.

| primitive | what it promises | whose promise |
|---|---|---|
| macOS `fsync` | the file's dirty pages are handed to the drive. The drive's volatile cache is not flushed, so a power cut can lose them, or write them out of order. | the OS's. Survival past a power cut is nobody's. |
| macOS `F_FULLFSYNC` | `fsync`, then the whole drive cache is flushed. It costs the same whatever the file wrote, and two of them do not overlap. | the OS sends the flush; the disk keeps it. Apple's internal SSDs honour it; an external disk may not. |
| macOS `F_BARRIERFSYNC` | `fsync`, then a barrier: what was written before it reaches the medium before what is written after. It does not flush, so it orders writes but does not make them durable. | the OS issues the barrier; the disk keeps the order. |
| APFS metadata (size, a new name, a rename) | made durable together with the file it belongs to by `F_FULLFSYNC` on that file or its directory. | the filesystem's. |
| Linux `fsync` | data and all metadata reach stable storage. On a disk with a volatile cache, the kernel sends a cache flush (and FUA where the disk has it). There is no Linux primitive that hands data to the drive without flushing it. | the OS sends the flush; the disk keeps it. |
| Linux `fdatasync` | `fsync`, but without metadata the data does not need. A file that grew still has its size written. | the same. |
| Linux, two `fdatasync`s side by side | ext4's journal (jbd2) and XFS's log can join them into one commit and one flush. That was 060's parallel gain. Measured on ext4 on a consumer NVMe with a volatile cache, they were not joined: 12.2 ms against 6.1 ms for one, and 7.9 ms in a row. | the filesystem's. It is not promised by POSIX, and it differs between filesystems. |
| Linux `sync_file_range` | starts or waits on writeback of a byte range. It neither writes the size nor flushes the cache. | nobody's durability. It is not used. |
| a failed sync on Linux | the kernel may mark the failed pages clean, so a second `fsync` can succeed without writing them. That is why 060 writes the group again rather than syncing again. | the OS's, as it behaves. |
| a disk with power-loss protection | it takes a cache flush as a no-op, because its cache survives the cut. Every flush is then cheap. | the disk's. |
| one 512-byte or 4 KiB sector written whole | most disks write an aligned sector all or nothing. NVMe states it as its atomic write unit. | the disk's. It is not the OS's or the filesystem's. |

### The options for the append's pair

These are the moments an append passes through. A crash is a process or
machine death at a moment; a power cut also loses whatever the drive
had not flushed.

- W1: the group is written to the segment.
- W2: the group's index lines and commit line are written to the index.
- S1: the segment is synced.
- S2: the index is synced.
- R: the append returns.

**A — full beside full (today).** Both files take `F_FULLFSYNC`
(`fdatasync` on Linux) on two threads. That is 8 ms on macOS, and on
Linux whatever ext4 or XFS join.

| crash after | on disk | what reopen proves or repairs |
|---|---|---|
| W1 | maybe some of the group in the segment; no commit line | the last commit line's group checks; the bytes past it are cut by the next writer |
| W2 | maybe a commit line whose group is not whole | the last group's digest fails, so the group was never answered; it is cut |
| S1 or S2 (one of them done) | the same, in either order | the same |
| R | both whole | the group is read |

**B — one device flush.** On macOS, the segment takes a plain `fsync`,
then the index takes `F_FULLFSYNC`, one after the other. The index's
flush empties the whole drive cache, so it also makes the segment's
bytes durable, which were handed to the drive first. That costs one
flush, 4.0–4.1 ms. On Linux the index's flush does not carry the
segment's pages, so there is no such split; and the Linux column shows
that two `fdatasync`s side by side are not joined on the measured disk
(12.2 ms, two flushes). So on Linux B means the segment's `fdatasync`,
then the index's, one after the other (7.9 ms measured). That is two
flushes, not one, and the segment is durable before the index line
that names it. Whether Linux should have one flush (D) is open
question 5.

| crash after | on disk | what reopen proves or repairs |
|---|---|---|
| W1, W2 | as in A | as in A |
| S1 (`fsync` of the segment) | the segment is at the drive and maybe in its cache. A power cut can lose it, while an index write the drive already took survives. | a commit line ahead of its bytes, which is the case 060 already handles: the digest fails and the group is cut. Nothing was answered. |
| S2 | both durable | the group is read |
| R | both durable | the group is read |

B makes no state reachable that A cannot reach. Under A, too, a
commit line can reach the medium before its group, because the two
flushes are independent. It keeps the promise at R whole, and it halves
the flushes.

**C — barrier, then flush.** The segment takes `F_BARRIERFSYNC`, the
index takes `F_FULLFSYNC`. That is 5.0–5.2 ms, slower than B, which
already gets the order from the single flush. Barrier after barrier
(1.1 ms) orders the segment before the index, but makes neither durable
at R. It is rejected unless the operator lowers the durability of a
returned append (open question 1).

**D — one segment that carries its index.** The commit line goes into
the segment, and one file takes one flush (4.0 ms on macOS, the same
as B). Its crash table is A's with W2 and S1 removed. It changes the
log's format, and every reader with it, and it buys nothing over B on
macOS. On Linux, it saves the second `fdatasync` only where the
filesystem was not joining the two. 060 declined it for the format
cost. It stays declined, unless the Linux column shows two `fdatasync`s
side by side costing clearly more than one. On the measured Linux disk
it does (12.2 ms against 6.1 ms), so that condition is met there and D
is open question 5; this record does not reopen it by itself. The
operator took D in (question 5's second answer); its build is "D as
built".

**E — Linux `sync_file_range` of the segment, `fdatasync` of the
index.** It is rejected: `sync_file_range` writes neither the segment's
new size nor a cache flush, so a segment that grew can come back short
behind a durable commit line on every crash, not just on a power cut.
What survives would depend on the filesystem.

**G — the drive level.** On macOS, both files take a plain `fsync` and
no flush, which is what SQLite itself does on macOS by default (its
`fullfsync` pragma is off). It costs about 0.1 ms. A returned append
survives a process or OS crash, but not a power cut on a drive with a
volatile cache. That gives up a promise 060 makes, so it is open
question 1, not a recommendation.

### The options for the settle at the lease's take

Today, `settle` writes the last group again from its checked start and
syncs the pair. That costs 8 ms on macOS at every writer's open,
including the open of a lake the last writer closed cleanly.

**S-a — today.** It always settles.

**S-b — skip the settle after a clean release.** `release` records in
the lease file where the log ended (the segment and its length). It is
written in place, with no flush. It reaches the medium only if that file
is itself written back; a flush of the segment or the index does not
carry it, and a crash or a power cut may lose it. At take, when the lease file names a clean
release, and the segment it names has exactly that length with a last
group that checks, there is nothing to settle. Any mismatch, or a lease
file with no clean release, settles as today. With B, that is one flush,
not two.

| crash after | on disk | what take does |
|---|---|---|
| the last append returned, before `release` | the log is durable; the lease file names no clean release | it settles, as today |
| `release` wrote the end, before the file was written back | the end may or may not have reached the medium | if it is lost: no clean release, so it settles. If it is kept, the end matches the durable log, so it skips. |
| an append after a recorded end (a lease that was not released, a fence taken over) | the log is longer than the recorded end | the lengths differ, so it settles |
| a power cut that took back log bytes a recorded end names | the segment is shorter than the end | the lengths differ, so it settles. The last-group check runs as at every open. |

A lost or stale clean-release record always falls back to today's
settle. The skip is safe because of the length check and the last
group's check against the segment, not because the record is durable.

**S-c — settle without a flush.** It writes the group again and lets the
next append's flush carry it. That is rejected: the settle is there to
make a group a crash left half-flushed durable before the new writer
answers anything on top of it. If the settle is not flushed, the next
append's commit line can be durable over a group that is not.

### The options for the lease file

Today, `write` truncates the file to zero, writes the JSON, and takes
`sync_all`, at take, release and `record_import`. That is 4 ms on macOS
at every take. Truncating first opens a crash window of its own. A crash
after the truncate leaves an empty file, which reads as fence 0, so the
next take gets fence 1, which is no greater than fences already in the
log. A torn write leaves JSON that does not parse, which reads as a
damaged lake. No suite check reaches either state.

**L-a — today.**

**L-b — write in place, fixed width.** The record is padded to a fixed
width that fits one sector, and written over the old one without a
truncate. A crash leaves the old record or the new one, as long as the
disk writes one sector all or nothing (the disk's promise; see the
table). It still takes a flush.

**L-c — the fence comes from the log, and take and release do not
flush.** On take, the new fence is the greatest of the lease file's
fence, the greatest fence in the log's last group (read by the recovery
that runs anyway), and `import_fence`, plus one. The lease file is then
written in place (L-b) with no flush. The fence exists to refuse a
writer whose lease was taken over. Every writer of a machine dies with
the machine, so after a crash, the new fence only has to exceed every
fence a durable append carries, and the log holds exactly those.
`record_import` keeps its flush. It is rare, and `import_fence` must
outlive a crash that the log alone cannot recall.

| crash after | on disk | what the next take does |
|---|---|---|
| the OS lock is taken, before the write | the old record | it takes fence max(old, log) + 1 |
| the write, before the file was written back | the old or the new record, whole | the same rule. The new record may be lost while appends already durable under the old fence stay: the last row covers it. |
| the first append under the new fence returned | the new record, if the file was written back, and the append | max(new fence, log) + 1 |
| a power cut took back the lease file to an older record, past durable appends | an older fence; the appends keep theirs | the log's fence wins, so the new fence is still greater (missing check 2) |

L-c is recommended together with L-b. On its own, it leaves today's
truncate window open.

### The options for `lease_taken`

The store appends `lease_taken` as the open's last step, and today it
flushes like any append (8 ms on macOS, 4 ms under B).

**T-a — today.** It flushes.

**T-b — its flush rides on the next one.** `lease_taken` is written,
group and commit line, and not flushed. The handle's next flush carries
it: the first append, a seal, or a release. The flush hangs on those
two: a seal flushes what is owed before it seals, and the end a release
records is written only after the owed flush, so a recorded end never
names a group that is not durable. No engine path backs up or exports
the log's files apart from these; one that is added flushes first.
A crash before that flush loses at most `lease_taken`. The next take's
fence still comes out greater (L-c), and the log reads without it, as a
lake whose open never finished. While it stands unflushed, a reader on
the same machine sees a group that a power cut could take back. That
window is new, and it is open question 2.

**T-c — `lease_taken` rides inside the first append's group.** It is
rejected: it changes what the log holds, and when, for every engine,
to save a flush on one.

## Why

The recommendation is **B + S-b + L-b + L-c + T-b**, on the SQLite
engine and every engine that keeps a log in files. B is `fsync` then
`F_FULLFSYNC` on macOS, and on Linux `fdatasync` of the segment then of
the index, in a row (7.9 ms against 12.2 ms side by side; open question
5 asks whether Linux wants one flush). The table is measured on this
Mac, and projected:

| step | today | recommended | flushes today → recommended |
|---|---|---|---|
| first apply, durable, SQLite | 13.6 ms | ≈ 9.6 ms | 2 → 1 |
| open of an empty lake after a clean release | 24.8 ms | ≈ 4.7 ms | 5 → 0 |
| open after a crash (settle needed) | 24.8 ms | ≈ 8.7 ms | 5 → 1 |

On the measured Linux disk the projection is smaller: the durable step
15.1 → ≈ 10.8 ms (the pair 12.2 → 7.9 ms, two flushes either way), and
the open of an empty lake 39.2 → ≈ 3.5 ms, 0 flushes (its CPU is 3.2 ms).

- **An append keeps 060's promise.** What has returned survives a power
  cut, on any disk that honours a flush. The single flush is the one
  that promise needs. The second one on macOS only flushed the cache
  again.
- **A clean open has nothing to make durable.** The release left the
  log durable and said where it ended. The fence can be derived from
  what is durable, and `lease_taken` is durable as soon as anything is
  answered after it.
- **The projection's journal is begun again at the release.** SQLite
  starts a truncated journal again at the next commit, and flushes its
  header and its directory as it does, so the fold of the open's own
  `lease_taken` cost two flushes. A release now truncates the journal
  and begins it again with one page, paying those flushes at the
  release; the next open reads one page of journal and its commits
  append to it without a flush (`synchronous = NORMAL`). Keeping the
  journal instead was refused: SQLite reads a kept journal in full at
  the next open, and an empty lake's is already 764 KB. A power cut may
  take back the projection's last commits; the open folds them again
  from the log, as after any cut.
- **A projection past the log is made again at the open.** The fold of
  an unflushed `lease_taken` commits to the projection's journal, and a
  power cut may keep that commit and take back the event: the store's
  open would then find the projection folded past the log's end and
  refuse the lake as damaged, a failure it did not have before. The
  fold marks such a commit `owed` at the position it folded through. A
  writer's open that finds the mark standing at the fold, and the log
  ending before it (read after the mark: a holder appends before it
  folds), drops the projection and makes it again under the writer's
  lock, and the store folds the log anew. The release clears the mark
  once it has flushed the owed group, so a log cut after a clean
  release is still refused. Only a writer's open repairs;
  a reader's open is not judged against the log's end.
- **Each skip falls back to today.** A lost clean-release record
  settles. A lost lease record is outvoted by the log. A lost
  `lease_taken` leaves a lake that reads as one whose open did not
  finish.

### Acceptance

The bar is a count: **a fresh lake's first durable step flushes the disk
once, and a clean open flushes nothing** (see "Flush count, Linux").
The timing below stays as a guide that depends on the machine and its
load, not as the pass condition. The issue's timing numbers were: **SQLite durable ≤ memory + 3 ms on a
first apply, and the open of an empty lake ≤ 5 ms wall.**

- **On Linux**, the Linux column shows the durable bar cannot be met on
  the measured disk: one flush is 6.1 ms, above the 3 ms margin by
  itself (SQLite 15.1 ms against memory 3.0 ms). The open bar can be met
  (3.2 ms of CPU, zero flushes). The Linux bar is the macOS rule
  (question 5): **SQLite durable ≤ memory + 3 ms + one `fdatasync`
  median**, measured in the same run, and **the open of an empty lake
  ≤ 5 ms wall with zero flushes**.
- **On macOS with `F_FULLFSYNC`**, the durable bar cannot be met by any
  option that keeps 060's promise: one flush is 4.0 ms, above the 3 ms
  margin on its own. The proposed macOS bar is **durable ≤ memory + 3 ms
  + one `F_FULLFSYNC` median** (measured by `scripts/sync-bench.py` on
  the same machine, in the same run), and **open of an empty lake ≤ 5 ms
  wall with zero flushes** after a clean release. The open bar is tight:
  its 4.7 ms of non-flush work leaves 0.3 ms. The build splits the ~1.9
  ms of that work that is not CPU before it claims the bar.
- **Under G** (open question 1), macOS meets memory + 3 only if the
  2.6–3.6 ms that is not split here is also cut.

### What the conformance suite already pins

The changes must keep green:

- in `crates/lakelands-core/src/conformance/engine/log.rs`:
  - the stale and held lease checks;
  - "every take of the lease has a greater fence";
  - the import that keeps fences;
  - the stale release;
  - the dropped writer;
  - "an appended event outlives its handle";
  - the unleased handle;
  - "a seal, or nothing";
- in `checks/export.rs`: the append torn between blocks and the torn
  backup;
- in `engine/projection.rs`: the rollback;
- in `checks/mod.rs`: the crashes of forget, scrub and remove.

The SQLite engine's own tests pin the log's crash states:

- in `src/log/tests.rs`:
  - a failed append never cuts a commit line that is whole;
  - a last group whose bytes are not whole was never answered;
  - a segment short of an earlier group is damaged;
  - a failed sync is written again, and a second failure stops the
    handle;
  - a lease writes the last group again, alone;
  - a commit line across two steps is found;
  - a reader checks until a group passes;
  - a torn line past the group the check passes is a crash;
- the integration tests `lake_directory.rs`, `log_index.rs`,
  `lost_index.rs`, `sealed_in_one_step.rs`, `failed_append.rs` and
  `fence_falls.rs`.

None of them cuts the power: each simulates a process crash, which
leaves every written byte in place.

### The checks the build adds

1. A returned append survives a power cut that drops every byte not yet
   flushed. This needs a sync hook that records what each flush
   covered, and a reopen over only that. It goes in the suite, for
   every engine with a log in files.
2. A lease file rolled back to an older record (or empty) still yields a
   fence greater than every fence in the log.
3. A clean release at the exact end skips the settle. A recorded end
   that differs from the log (shorter, longer, another segment)
   settles. Both count flushes through the sync hook.
4. A `lease_taken` that is lost before its flush: the next take's fence
   is greater, the log reads without it, a seal taken before any append
   flushes it first, and a projection that kept its fold is made again
   at the next open.
5. The flush count: one per append, the segment's (one `F_FULLFSYNC`
   on macOS, one `fdatasync` on Linux, the index none), and none for a
   clean open (`an_append_flushes_its_segment_once`).

### The size of the build, a first reckoning

*Stale:* this was reckoned before D. As built, against `develop` at
the branch's last merge: the SQLite engine's `src` (its `tests.rs`
left out) +489 −256 lines, net +233; the core +20 −2 for the commit
line's skip (`log/block.rs`, `export.rs`); no line in the store facade
or the engine traits. The specification: `checks/flushes.rs` 360 lines,
its registration in `checks/mod.rs` 7, and the engine's own tests +169
−151. The product base was raised 126 500 → 127 000 for it
(`docs/budgets.md`). The first reckoning follows as it was written.

- **Product:** about 220 lines in the SQLite engine, with nothing new
  in the store facade or the engine traits:
  - the pair's split, about 25;
  - the settle's skip, about 30;
  - the lease file in place with the derived fence, about 60;
  - the recorded end at release, about 25;
  - the deferred `lease_taken` and its flush at a seal or the end,
    about 80.
- **Specification:** about 500 lines: the five checks, about 350, and
  the power-cut sync hook, about 150.

The cfg-feature budget is untouched. As built there is no macOS
split: the segment's flush is `File::sync_data` on every target, which
the standard library makes `F_FULLFSYNC` on Apple and `fdatasync` on
Linux, so the engine carries no `cfg(target_os)` and no rustix
dependency of its own.

### The micro-bench

`scripts/sync-bench.py` is outside the product code, and Python because
the workspace forbids `unsafe` and no dependency in the tree exposes
`F_BARRIERFSYNC` safely.

To run it:

```sh
python3 scripts/sync-bench.py DIR [ITERATIONS]
```

`DIR` is a scratch directory on the disk to measure. The default is 200
iterations after 10 for warm-up. It prints the median and the 10th and
90th percentiles of each case in µs. On Linux, "full" is `fdatasync`,
and the barrier cases are skipped.

### Linux measurement

These commands, run on a Linux host and pasted into this pull request,
fill the column marked "measured on Linux in this pull request":

```sh
uptime; findmnt -no SOURCE,FSTYPE,OPTIONS --target "$DIR"
cat /sys/block/<device>/queue/write_cache     # "write back" or "write through"
git fetch origin && git switch --detach origin/develop
cargo build --release -p lakelands-store --example apply_bench
for i in 1 2 3 4 5; do uptime; target/release/examples/apply_bench "$DIR/apply"; done
for i in 1 2 3 4 5; do uptime; python3 scripts/sync-bench.py "$DIR/sync" 200; done
```

The bench is `crates/lakelands-store/examples/apply_bench.rs`; CI
compiles it with the rest of the workspace's targets. It uses the public
door only, so it times the outer step of each row. The fold/commit split
and the open's lease phases, which earlier series read from timing hooks
in the store, are not reachable from there without a seam in the product;
the durable step is the SQLite step less the memory one, as the series
below read it.

Each series is reported as its median and its range, with the load it
ran under. A series under high load is run again.

What ran, and on what:

- **The host.** A Linux build host, 24 cores, a Samsung 980 PRO 2 TB
  NVMe SSD (consumer, no power-loss protection) behind LVM, **ext4**
  mounted `rw,relatime`, on the real disk (not tmpfs). The device's
  `write_cache` is **write back**, so every `fdatasync` sends a cache
  flush. A release build of `apply-bench` on develop at the merge of
  release 0.39.0's round, with `measure/apply-sqlite` cherry-picked and
  develop's side taken in the three conflicting files.
- **Load.** The host was shared and busy: load average 13 to 12.7 for
  the first apply series and the first primitive series, 8.1 to 7.0 for
  the repeat. Both were high; the repeat was as low as the host would
  go. The two agree within a few percent, and a flush's price was the
  same at both loads.
- **A gap.** Taking develop's side of `lake/open.rs` removed the probe
  calls on the open path, so the `open.lease` and `open.leased` rows are
  not measured. The open's wall time less its CPU (39.2 − 3.2 = 36 ms)
  is the device's: five flushes at 6.1–7.9 ms each.

What the Linux column says:

- **One flush is 6.1 ms**, `fsync`, `fdatasync` and a one-file pair
  alike. It is half as dear again as macOS's 4.0 ms `F_FULLFSYNC`.
- **Two `fdatasync`s side by side cost two, not one**: 12.2 ms against
  6.1 ms. ext4 did not join them on this device. Two in a row cost 7.9
  ms (the second flush finds little to write).
- **A lease written in place costs 1.76 ms** with `fdatasync`, against
  6.19 ms for today's truncate, write and sync, because no size or
  metadata changes. `fsync` of the same write costs 6.1 ms.
- **The durable step**, SQLite against memory: 15.1 − 3.0 = 12.1 ms.
  The two flushes are 12.2 ms of it.

### Linux measurement, second disk

The same commands as above, on a second Linux host with a different
disk. Nothing was changed in the bench or the record's method except as
noted under "What ran".

What ran, and on what:

- **The host.** A Linux workstation, 12 logical cores (Intel Core
  i7-5930K), a Samsung 850 SATA SSD (consumer, SATA interface, no
  NVMe) under LVM (`ubuntu-vg/ubuntu-lv` on the partition `sda3`),
  **ext4** mounted `rw,noatime`, on the real disk (not tmpfs). The
  `write_cache` of both members of the stack, the LVM device (`dm-0`)
  and the disk (`sda`), is **write back**, so every `fdatasync` sends a
  cache flush. `DIR` was a directory under `$HOME` on that volume. A
  release build of `apply-bench` on develop at the merge of release
  0.40.0, with `measure/apply-sqlite` cherry-picked and develop's side
  taken in `lake/open.rs`, `writes/declaration.rs` and `writes/plan.rs`.
  The bench's import of the fixture had moved to the conformance crate,
  so that one `use` line and its dependency were changed in the
  measuring checkout only (nothing of this is committed). The `open.lease`
  and `open.leased` rows are not measured, as on the first disk.
- **The filesystem.** This disk is ext4 again, so it does not meet the
  issue's ask for a different filesystem. No XFS disk was available;
  the operator's standing decision (board question 15080233) accepted
  ext4 on this disk. What this section adds is a second device, not a
  second filesystem.
- **Load.** The host is shared. Each series waited for a one-minute load
  under 4. The apply series ran at 3.6 to 3.7 (five runs). The first
  primitive series ran at 2.9, 3.7, 4.2, 4.5 and 4.8: the first two
  under 4, the last three a little over, because the bench's own
  waiting `fdatasync`s count in the load average. A repeat of the
  primitive series ran at 2.4, 6.1, 8.2, 7.1 and 7.9, after the load
  rose from other users, and is reported as the repeat. A first apply
  series was thrown away for a wrong binary path.

Medians and ranges of five runs (primitives: the first series, in µs
converted to ms; the repeat's median in the last column):

| row | median | range | repeat's median |
|---|---|---|---|
| one flush (`fdatasync`) | 10.98 ms | 10.78–11.23 | 11.72 ms |
| one flush (`fsync`) | 10.87 ms | 10.80–11.35 | 11.48 ms |
| two `fdatasync`s side by side (pair, today) | 20.72 ms | 12.70–20.96 | 23.89 ms |
| two in a row | 15.97 ms | 15.82–16.43 | 20.22 ms |
| one file that carries both | 11.47 ms | 11.25–11.62 | 11.76 ms |
| lease written in place (`fdatasync`) | 4.82 ms | 4.31–4.94 | 4.84 ms |
| lease, today's truncate, write, sync | 10.86 ms | 10.57–11.20 | 10.91 ms |
| first apply, durable step, memory | 5.96 ms | 5.91–6.00 | |
| first apply, durable step, SQLite | 38.39 ms | 37.20–39.51 | |
| open of an empty lake, memory, wall | 0.35 ms | 0.34–0.36 | |
| open of an empty lake, SQLite, wall (CPU 3.76 ms) | 64.25 ms | 60.60–68.14 | |
| open of a lake that holds the bundle, SQLite, wall | 90.43 ms | 87.75–96.78 | |

The durable-step rows are `app.durable` of the first apply on a fresh
lake, as the first disk's rows are read. One run of the "side by side"
row (12.70 ms) is far under the rest; the others are 20.7 to 21.0 ms.

Against the first disk, row by row: one flush is 11.0 ms here against
6.1 ms on the NVMe, nearly twice as long, with `fsync` and `fdatasync`
alike. Two `fdatasync`s side by side cost 20.7 ms against 11.0 ms for
one, so they were **not joined in four of the five runs** (two flushes, as
on the NVMe: 12.2 against 6.1 ms); the fifth run, at 12.7 ms, looks
joined once. The repeat's median was 23.9 ms.
Two in a row cost 16.0 ms, less than side by side as on the NVMe, but
by a smaller share (23% here, 35% there), and one file that carries
both costs 11.5 ms, the same as one flush, as there. The lease written
in place costs 4.8 ms against 10.9 ms for today's, a saving of 6.0 ms
against 4.4 ms on the NVMe, and in place it costs less than one flush
on both disks. The durable step is 38.4 ms in SQLite against 6.0 ms in
memory (a difference of 32.4 ms), against 12.1 ms on the NVMe; the
memory engine's own step is also dearer here (6.0 against 3.0 ms), and
the SQLite step is more than the two flushes of the pair, so it holds
more flushes than the pair here. The open of an empty lake is 64.3 ms
wall for 3.8 ms of CPU, so 60 ms is the device's, against 36 ms on the
NVMe. This section states numbers only; the Linux bar is the
operator's.

### macOS measurement, real NVMe disk

The bench's command from "Linux measurement", run on a Mac with a real
NVMe disk, on develop and on the commit before the SQLite first-fold cut
(the first parent of the merge of lakelands#2228). Nothing of the Linux
tables above is changed or mixed with this one.

What ran, and on what:

- **The machine.** macOS 27.0.1, an NVMe SSD, **APFS**, on the real disk
  (not tmpfs). `DIR` was a scratch directory on that volume. A release
  build of `apply_bench`, run three times per tree (`apply_bench DIR 1`,
  so a run is one pass of each row), in one sitting.
- **The earlier tree.** It has no bench. The bench example alone was
  copied onto it in a throwaway worktree (its `lakelands-conformance`
  dev-dependency was already there); no product file was touched, and
  nothing of it is committed.
- **Load.** The machine is shared with a desktop user: load average 10.1
  at the start, 9.4 at the primitive series. That is high.
- **Run 1 of each tree.** Its memory first apply on a fresh lake is
  27.4 ms (develop) and 24.3 ms (earlier tree) against 10 to 11 ms in
  runs 2 and 3: a cold first pass. It makes that run's "durable step,
  first apply, fresh lake" negative (−9.03, −5.55 ms). The medians below
  are of all three runs, as asked.
- **The flush.** `scripts/sync-bench.py` at 200 iterations, same sitting:
  one file `F_FULLFSYNC` median 3 999 µs, the pair side by side 7 995 µs,
  `fsync` 46 µs. The bar's flush allowance is therefore 4.0 ms.

Median of three runs, with the range of the three (ms):

| row | develop | before lakelands#2228 |
|---|---|---|
| first apply, memory, fresh lake | 11.16 (10.37–27.43) | 10.60 (10.32–24.27) |
| first apply, SQLite, fresh lake | 18.47 (18.40–19.75) | 18.93 (18.72–19.06) |
| durable step, first apply, fresh lake (SQLite less memory, per run) | 7.31 (−9.03–9.38) | 8.46 (−5.55–8.61) |
| open of an empty lake, memory | 0.14 (0.13–0.21) | 0.14 (0.14–0.17) |
| open of an empty lake, SQLite | 4.04 (3.72–4.57) | 3.47 (3.41–3.50) |
| first apply, memory, reopened lake | 10.48 (9.58–10.88) | 9.82 (9.54–10.02) |
| first apply, SQLite, reopened lake | 20.42 (19.40–20.54) | 19.73 (19.43–19.88) |
| durable step, first apply, reopened lake | 9.82 (9.54–10.06) | 9.86 (9.61–10.19) |
| open of a lake that holds the bundle, memory | 1.24 (1.17–1.25) | 1.16 (1.14–1.20) |
| open of a lake that holds the bundle, SQLite | 10.23 (10.06–10.60) | 9.96 (9.81–10.16) |
| apply in force, SQLite, fresh lake | 5.50 (5.50–5.71) | 5.33 (5.24–5.34) |
| apply in force, SQLite, reopened lake | 3.44 (3.36–3.47) | 3.32 (3.32–3.40) |

Against the macOS bar (durable ≤ 3 ms + one `F_FULLFSYNC` median, so
7.0 ms here; open of an empty lake ≤ 5 ms wall):

- **The open bar is met** on both trees: 4.04 ms on develop (3.72–4.57),
  3.47 ms before. Wall time is checked; the flush count is not readable
  from the public door.
- **The durable bar is not met on develop on a fresh lake**: 7.31 ms
  median, with 7.31 and 9.38 ms in the two warm runs, against 7.0 ms.
  The earlier tree reads 8.46 ms (8.61 and 8.46 warm). The two trees do
  not differ outside the spread of a loaded machine. On a reopened lake
  neither is near the bar: 9.8 ms on both.
- The bar is not loosened here.

### Flush count, Linux

The timings above cannot tell one flush from two on a loaded machine
(macOS section: 7.31 ms against a 7.0 ms bar, 8.46 ms before
lakelands#2228, inside one another's spread). This section counts the
flushes instead.

How it was counted, on the Linux machine of the tables above:

- `strace -f -y -k -c -e trace=fsync,fdatasync,sync_file_range,msync` on
  a release build of `apply_bench`, run with `DIR 1 PHASE ENGINE` (the
  bench's one-phase mode). The count per phase is read from the trace
  with `unlink` added to the filter: the bench unlinks a marker file
  that is not there at the start and end of its open and of its close,
  so each flush is placed before the open, in the open, in the apply, or
  in the close. Every row was run three times; the three runs gave the
  same count each time.
- Two trees: `develop`, and the first parent of the merge of
  lakelands#2228, with the bench copied onto it in a throwaway worktree
  (no product file touched, nothing committed).
- The memory engine's rows are zero in every phase: it never calls a
  flush primitive.

Flushes (`fsync` + `fdatasync`; no `sync_file_range` or `msync` call
occurred), SQLite engine:

| phase | develop | before lakelands#2228 |
|---|---|---|
| open that creates a fresh lake | 15 | 15 |
| **first apply on a fresh lake (the durable step)** | **1** | **1** |
| close after that apply | 3 | 3 |
| **open of a reopened, empty lake** | **0** | **0** |
| **first apply on a reopened lake** | **1** | **1** |
| close of a reopened lake that took the apply | 4 | 4 |
| close of a reopened lake that took nothing | 6 | 6 |
| memory engine, every phase | 0 | 0 |

The durable step's one flush is an `fdatasync` of the segment file
made by `Log::put` through `flush` (`crates/lakelands-engine-sqlite/src/log.rs:872`);
the SQLite projection's commit in that step issues none. The open that
creates a lake is a one-time cost of its own and is not the first
apply's step.

Outcome: **a fresh lake's first durable step flushes the disk exactly
once on develop, and the same on the tree before lakelands#2228**, and a
clean open of a reopened lake flushes nothing. The count does not differ
between the trees, so lakelands#2228's effect on the durable step is not
in the flush count; its timing effect, if any, is inside the spread of
the timings. The miss of the macOS durable bar in lakelands#2250 (7.31
against 7.0 ms) is therefore not a second flush: it is the load of that
machine (load average about 10) on a step whose flush count is one.

No macOS count was taken. The store reaches the flush through the same
code path on both systems (`flush`, which calls `sync_data`); only the
primitive under it differs (`F_FULLFSYNC` there, `fdatasync` here), so
the Linux count holds for the path that issues it.

## What it is not

- **No change to what an append promises.** The promise lowers only if
  the operator chooses G.
- **No new log format.** D stays declined.
- **Nothing for PostgreSQL.** Its append is one WAL flush, and its lease
  already rides on it (`docs/decisions/061-a-projection-commit-waits-for-no-flush.md`).
- **No change to the projection.** SQLite's projection keeps WAL mode
  with `synchronous=NORMAL`, and its commit waits for no flush.
- **No `syncfs` and no group commit across appends.** One append is one
  flush. Joining appends that wait together is a later record, if the
  numbers ask for it.

## The operator's answers to the open questions

1. **The level of durability on macOS.** Should a returned append survive
   a power cut (`F_FULLFSYNC`, one per append under B, 4 ms), or only an
   OS crash (`fsync`, G, about 0.1 ms, the level SQLite chooses on macOS
   by default)? *Recommended:* the power cut, as today. A store for
   agents' memory that loses a returned event on a power cut is not
   durable. G could come later as a lake's own configuration, named for
   what it gives up.
   *Answer (2026-12-15):* the power cut. A returned append survives it
   on macOS (`F_FULLFSYNC`).

2. **Can `lease_taken` stand unflushed until the next flush (T-b)?** A
   reader on the same machine can see it before a power cut takes it
   back. *Recommended:* yes. It is the writer's own bookkeeping; the
   fence does not depend on it under L-c; and a seal and the recorded
   end flush it first.
   *Answer (2026-12-15):* yes, as recommended (T-b).

3. **Where is acceptance judged?** *Recommended:* the issue's numbers
   on the Linux column, and on macOS the issue's numbers plus one
   measured `F_FULLFSYNC` for the durable step, with zero flushes for a
   clean open. The build reports both.
   *Answer (2026-12-15):* as recommended.

4. **Is a torn lease file a disk promise the store may rest on (L-b)?**
   *Recommended:* yes. A record that fits one aligned sector, written
   in place, is whole or old on every disk the store supports, and the
   derived fence covers an old one. A record that does not parse stays a
   damaged lake, as today.

   *Answer (2026-12-15):* yes, as recommended (L-b).

5. **Does the Linux column change the recommendation?** Yes, on this
   host. The recommended row now has B as the pair in a row on Linux;
   D is the open choice. *Recommended:* judge it
   on a second Linux disk before the build, then decide. The numbers
   (ext4 on a consumer NVMe with a volatile cache, ten runs):
   - Two `fdatasync`s side by side cost 12.2 ms, two flushes, against
     6.1 ms for one. Option A's "join" does not happen here, so 060's
     parallel gain (lakelands#1037) is not a Linux gain on this disk.
     Sequential (segment, then index) costs 7.9 ms, less than side by
     side.
   - Option D's declined condition ("unless the Linux column shows two
     `fdatasync`s side by side costing clearly more than one") is met on
     this disk: one file that carries both costs 6.1 ms against 12.2 ms.
   - The durable bar (memory + 3 ms) cannot be met on this Linux disk
     either: one flush is 6.1 ms by itself. B on Linux (the
     pair in a row) brings the step to about 10.8 ms, two flushes. Only
     one flush for both files (D) would reach about 9 ms.
   - The open bar (≤ 5 ms with zero flushes) can be met: the open's CPU
     is 3.2 ms. Today's 39.2 ms is five flushes. The lease in place
     (1.76 ms) is cheaper than macOS's.
   - So the acceptance in question 3 does not hold as written on Linux:
     "judged on the Linux column" would fail the durable bar on this
     disk. The operator chooses whether the bar becomes memory + 3 ms
     + one flush median here too (the same rule as macOS), or whether
     D is reopened.

   *Answer (2026-12-15):* the Linux numbers were measured on a second
   Linux disk first ("Linux measurement, second disk" above). Then the
   operator decided: the Linux bar is the macOS rule. **SQLite durable ≤
   memory + 3 ms + one `fdatasync` median**, measured in the same run,
   and **the open of an empty lake ≤ 5 ms wall with zero flushes**.

   *Answer, second (2026-12-15), recorded on lakelands#2176 by the
   topic leader:* D is in, in 0.41.0. The bar stays as
   the first answer set it, and the bar needs an append that waits for
   one flush, which only D gives on Linux: B is two flushes in a row
   there. Format 30 has not shipped, and a release writes one format, so
   D extends format 30 and adds no format of its own. How D is built is
   "D as built" below.

## D as built

**The layout.** After each append's events, its segment holds the
group's commit line: `["c",[<the group's index lines>]]`, one line,
each index line as the index holds it, without its line feed, joined by
commas (`docs/log-format.md` §4.2). The index keeps its lines and its
own commit line as before. An append writes the segment's group with
its commit line, then the index's lines, and flushes the segment alone:
one `fdatasync` on Linux, one `F_FULLFSYNC` on macOS. The index is owed
a flush, which the next seal pays. A release records the log's end
without it: the segment, flushed, holds the index's lines, so a power
cut after the release costs the next writer's open one derive, not
every release one flush, and a clean open still flushes nothing. A
failed flush is written again as 060 says, both files then.

**What an open proves does not shrink.** A group is committed in the
segment when its commit line follows its events whole and names exactly
the index lines that end there. A handle reads the index first, as
before, and checks a group's commit line in the segment against the
index lines it read. A commit line that is missing after a group that
had one, torn, or naming another end is the case of a torn tail today:
the group was never answered, every handle reads the log before it, and
the next writer cuts it off. A segment's group with no commit line after
a group with none (a segment of format 29 or older, carried up in place)
is read as before, by its index alone; so is the first group of a
segment, whose events are whole, where its commit line is missing: the
last group's digest check decides it, as today.

**The index is derived from the segment.** A power cut may keep the
segment's group and its commit line and take the index's lines back. A
writer's open then reads the active segment past the index's end and,
for each whole commit line whose events are whole at the offsets it
names and pass the check of their hashes, writes those lines and the
index's commit line to the index and flushes it, before it cuts and
takes the lease. A reader does not derive: it reads what the index
commits, which is the log before such a group, until a writer opens.
The answered group is never lost: its commit line was flushed with it.

**The power-cut checks** in `checks/flushes.rs` hold the single flush
for every engine whose log is in files: an append flushes once, and a
power cut that keeps the log and takes the index's last lines back
reopens to the full log. The suite sees only the flush count and the
reopen; the SQLite file layout (segment, index, lease, projection) is
in the engine's own harness, `tests/conformance/disk.rs`
(lakelands#2226).

**How the engine tells the `lease_taken`.** By place, never by bytes. The
store hands the engine the lease's fence with every append; the first
append under a lease that `take_lease` answered (a fresh take or a
renewal) opens it, and its first event is the lease's `lease_taken`
(`docs/log-format.md` §2.1). The SQLite handle marks the fence at the
take and the first append under it consumes the mark: where that append
holds one event, the next append, seal or release carries its flush; any
other append flushes before it returns, whatever its bytes hold. A seal
or an import clears the mark. The engine no longer searches an event's
bytes or parses its JSON. A field on the event (a kind or a "carried"
flag) was refused: it breaks every event literal, and it is no property
of the stored event, which `read` must give back unchanged. An argument
to `append` was refused as a signature change to every engine, and a
second provided method as a seam method past the budget. The contract
says only that an engine may carry that first event, in
`LakeEngine::append`'s doc (lakelands#2225).

**Against the bar** (this Linux host's NVMe, five runs, lakelands#2192):
the first durable apply on a reopened lake is 13.61 ms against
2.69 + 3 + 8.7 = 14.4 ms, met; on a fresh lake it is 16.44 ms against
14.5 ms, **not met**, 2.0 ms over. That gap was there before D (25.7
against 22.6 ms) and is not a flush: strace shows the append's one
`fdatasync` and nothing else. It is carried to lakelands#2092, the cost
of the first fold. The open of an empty lake is 1.83 ms with zero
flushes, met.

**A clean close flushes nothing.** The mirror of a clean open
(lakelands#2255): a session that appended nothing but the lone
`lease_taken` of its lease owes the disk nothing, so its release pays
no flush of the segment or the index and no checkpoint of the
projection, and leaves the `owed` mark where it was. The log's end is
recorded as it is. A power cut that takes the lone `lease_taken`
leaves the projection ahead of the log by exactly it, which the mark
names, and the next writer's open settles as it does for any lost
`lease_taken`. A session that appended anything else is flushed and
checkpointed at its release, as before.

## How it came to be

- lakelands#2069, on the apply's speed, measured the first apply on the
  SQLite engine (diagnosis comment, 2026-12-13, bench on
  `measure/apply-sqlite`). The operator held 0.39.0's apply targets on
  the memory engine and made the SQLite parts their own tasks.
- lakelands#2093 asked for the sync policy of an append, a lease and a
  settle as one record, measured, before any code.
- Proposed in the epic lakelands#2125, with the build left to a later
  run.
- Accepted on 2026-12-15 by the operator: questions 1 to 4 as
  recommended, question 5 open on a second Linux disk.
- Question 5 answered the same day, after the second disk: the Linux
  bar is the macOS rule. Built in lakelands#2176, with the five checks
  in the conformance suite (`checks/flushes.rs`).
- The same day the operator took D into 0.41.0 (question 5's second
  answer), built on the same branch. The topic leader recorded that
  answer on lakelands#2176.
