# 054 — A lake is written in one format a release

## What is decided

### There are two halves, and the operator names the release at which the first gives way to the second

There are two halves, and the operator names the release at which the
first gives way to the second.

This replaces the versioning rule of `docs/log-format.md` §6 as it stood
through format 14's first writing, and the sentences of other records
that restated it.

### Until the first release with real installations, there is one log format a release, and no older lake is read

- **A release reads and writes one format version,**
  `LOG_FORMAT_VERSION`. Every event of a lake carries it as `v`, from
  position 0, and `lake_created.format` says the same number
  (`docs/log-format.md` §6).
- **The number rises by one in a release that changes the format, and
  only there.** One step a release, whatever the release adds. A release
  that changes nothing of the format keeps the number and reads the
  lakes of the release before it. A number that rose at every release
  would be a release number, and would refuse lakes for nothing.
- **Between two releases the format is open.** The first change after a
  release raises the number, and later ones change the format under the
  same number. A lake written by a build between two releases may stop
  opening; that price is paid in development alone.
- **A lake in another format is refused, older or newer, and never read
  in part.**
  - An open, in any mode, judges the lake's format before the lake's
    engine is opened. The store asks the opener for the log's first and
    last event (`EngineOpener::log_ends`, which reads the log and makes
    and changes nothing) and judges three numbers: the first
    event's `v`, the format its `lake_created` says, and the last
    event's `v`. Where the three numbers do not contradict each other —
    its first event and its `lake_created` name one format, and the last
    event's `v` is not lower than the first's — another format is
    refused as the situation `log_format`, naming the lake, the first of
    the three that is another and the one read. The engine's `open` is
    not called, so no projection is judged or touched, no lease taken,
    nothing cleared, folded or appended: a lake the release before left
    is told its format, and never that its projection's layout is
    unknown. Such a lake is not damaged and restoring it would not help,
    so it is not said to be.
  - Two ends that contradict each other in a way no release writes are
    damage, not another release's lake: a `lake_created` whose `format`
    is not its own line's `v` (one release wrote both at once), and a
    tip older than the first event (a release appends only onto a lake
    whose first event it reads). Such a lake is refused as `damaged` at
    the event that carries the contradiction, naming its position and
    the flaw; restoring it from a backup is the remedy.
  - An import asks the same before it opens its target. Onto a lake of
    another format it is refused as `log_format`; onto a lake of this
    format as `import_not_empty`, naming the tip. The engine is opened
    for neither, so an import takes no lease on a lake that is there
    and changes nothing of it.
  - A place holds no lake when it holds no committed event and nothing
    that was made from one. Part of a lake without its events is not
    "no log": an engine refuses it as `damaged` where it can tell (a
    SQLite segment without its index, a projection with no segment
    file,
    `docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`),
    and the store refuses, on every engine, a projection folded past
    the log's tip, at a reader's open, a writer's and an import. A
    writer is asked before it takes the lease, since an engine may cut
    its log as it hands the lease out, so a lake that is refused is
    left as it was found. A rebuild is not asked: it makes the
    projection from the log as it stands (lakelands#865).
  - Every other read of the log (the feed, `verify`, a rebuild, an
    import, the verification of an export) opens its events through one
    check, which refuses an event in another format at its position as
    the flaw `format_other`, naming both numbers. A log that mixes
    formats is refused at its first event of another, a format the
    release does not read; one carried up from 23 to 24 is read, and an
    event in a format below one before it is refused as `format_falls`
    (lakelands#1824). An open judges
    the two ends alone; an event of another format between them is
    `verify`'s, a writer's fold's and a rebuild's to find.
  - A `lake_created` that says another format than the release's is
    refused where it is read as the flaw `created_in_another`, at
    whatever position it stands (a store writes it at position 0
    alone): its lake was made by another release. A line whose own `v`
    is another is refused for that first, as `format_other`. That
    member is where an upgrade starts, so both verifiers of an export
    hold it.

### From the first release with real installations on, every change of the format carries its upgrade path

The operator's green field of 2026-10-31 (098) ends this for formats
before 23: an older format is refused, and nothing is upgraded. 115,
accepted by the operator on 2026-11-11, ends it for 23 as well: 0.24.0
through 0.26.0 read and write format 24 alone, and a host re-ingests. The operator's
decision of 2026-11-21 (lakelands#1824) reopens it for 23 alone: from
0.27.0 a lake of format 23 is read and carried up to 24 by a writer's
open, as below, since format 24 only adds to 23 and every event 23 wrote
folds as 24 folds it. The release after 0.31.0 writes format 25, which
adds the occurrence component of a key to 24 (lakelands#1872), and reads
and carries up lakes of 23 and 24 the same way. The release after 0.35.0
writes format 26, which adds `context.asked_through` (lakelands#1906); it
reads 23 to 26 and carries 23 to 25 up on a writer's open.

How a lake the release before wrote becomes one the new release reads is
then part of the change, and the suite proves it on a lake the release
before wrote. Upgrading is then a commitment of the first rank, not an
option a release may leave out. The operator named 0.14.0 that release,
and its format 15 the first step: 0.14.0 reads 14 and 15 and writes 15.
0.15.0 takes the second, to 16, once, by a step of its own before any
change that writes a form 15 does not hold: it reads 14 to 16 and writes
16, so a 0.14.0 binary refuses its lakes by their number
(lakelands#1096). 0.16.0 takes the third, to 17, the same way: it reads
14 to 17 and writes 17, so a 0.15.0 binary refuses its lakes by their
number (lakelands#1164). 0.17.0 takes the fourth, to 18: it reads 14 to
18 and writes 18, so a 0.16.0 binary refuses its lakes by their number
(lakelands#1214). 0.18.0 takes the fifth, to 19: it reads 14 to 19 and
writes 19, so a 0.17.0 binary refuses its lakes by their number
(lakelands#1330). 0.20.0 takes the sixth, to 20: it reads 14 to 20 and
writes 20, so a 0.19.0 binary refuses its lakes by their number
(lakelands#1409). Its SQLite index keeps the two line shapes 0.19.0
reads, so that binary reaches the ends and judges them (lakelands#1468).
The append that begins a lake's format, its creation or its upgrade, is
stored whole, each line its event's canonical bytes, so a binary of the
format before reads that append as lines of its own while it is still
the last, and names the format the lake is in; framed, it would take
that append for a crash's tail and judge the lake by the format before
(lakelands#1477, `docs/log-format.md` §1.2). Its one step carries also a new
stored form of the log and a record's values sealed in one box,
accepted as 083
(`docs/decisions/083-a-log-stores-what-an-append-shares-once-and-seals-a-records-values-in-one-box.md`,
lakelands#1413), and a lake of 19 is read without a rewrite.

**0.19.0 on a lake that 0.20.0 upgraded.** On PostgreSQL, 0.19.0 does
not name format 20 for such a lake: it refuses the schema as one that
holds tables that are not a lake's (it names `bases`, `frames`, …), and
it writes nothing. On SQLite it names format 20 (lakelands#1473,
lakelands#1479). Neither is a way back: do not restore a backup over
the upgraded lake, and open it with 0.20.0, which finishes the upgrade.
The way back to 0.19.0 is a backup taken before the upgrade, restored
into a lake of its own.

0.21.0 takes the seventh step, to 21: it reads 14 to 21 and writes 21,
so a 0.20.0 binary refuses its lakes by their number (lakelands#1547).

**0.20.0 on a lake that 0.21.0 upgraded.** On PostgreSQL, 0.20.0 does
not name format 21 for such a lake: it refuses the schema as one that
holds tables that are not a lake's (it names `quarantined`), and it
writes nothing. On SQLite it names format 21. Neither is a way back: do
not restore a backup over the upgraded lake, and open it with 0.21.0.
There is no 0.20.1; the way back to 0.20.0 is a backup taken before the
upgrade, restored into a lake of its own.

0.22.0 takes the eighth step, to 22: it reads 14 to 22 and writes 22,
so a 0.21.x binary refuses its lakes by their number. The step adds one
member, `context.occasion` (088, lakelands#1584). The way back to
0.21.x is a backup taken before the upgrade, restored into a lake of its
own.

**0.21.x on a lake that 0.22.0 wrote.** It refuses the lake by its log
format, naming 22, on SQLite and on PostgreSQL, and writes nothing. Do
not restore a backup over the lake, and open it with 0.22.0. Format 22
is the one develop `2df88393` writes, and 0.22.0 only adds to it: a
binary built from that commit is not to open a lake that 0.22.0 has
written, which may hold a line it adds (a host's quarantined record keyed
by its run and line, `preceding` in a constraint or a trigger, `first`
and `last`, `in_force`), and is not supported. It does not refuse the
lake, because both write format 22. It serves such a lake, and what it
serves is not the lake. Describe lists no constraint or trigger that reads
`preceding`. A record answers without its `in_force` field, though
describe still lists the field. A view over `first` or `last` is refused,
and kept views are described as computed. A write is refused: where a
trigger reads `preceding`, every write of every type is answered 422
`not_parsed`, naming the lake's own expression as if the input were bad; a
write of a type with an `in_force` field is answered 503, a damaged
projection, with the advice to rebuild. Neither is so: the input is good,
nothing is damaged, and a rebuild does not help. Its `verify` and its
other commands exit 0. It appends only `lease_taken`, so 0.22.0 opens the
lake again whole, and that is the way out. The way back is a backup taken
before 0.22.0's first open of the lake.

**0.22.x on a lake that 0.23.0 wrote.** It does not refuse the lake by
its format as the rule above says, but by its projection's layout:
`verify` exits 3 and `export` exits 1, both answering "lake `kept23`'s
projection has layout 11, and this build reads layout 8; nothing was
read from it: rebuild it from the log with `lakelands rebuild`", and
neither writes a byte. The rebuild it advises is destruction, not a way
in: on a copy of the lake, `rebuild` exited 0, said it had rebuilt the
projection "from the log through position 3", and left the log
rewritten in format 22 with four events where 26 stood — 13 380 bytes
to 3 761, and the index 2 038 to 435 — the events from position 4 gone
with the format-23 lines. Do not run it. The lake's exported form it
refuses by its number: `restore --check` says "the backup is damaged at
position 0: written in log format 23, which this release does not read;
it writes format 22" (exit 1), and an import into an empty lake says
the export is damaged at position 0 for the same reason (exit 1),
writing no log. Do not restore a backup over the lake, and open it with
0.23.0. The way back is a backup taken before 0.23.0's first open of
the lake.

**0.23.0 on a lake that 0.22.0 wrote.** It refuses the lake by its log
format, judged on the log and not on the projection, and it names the
way: `verify` exits 3 and `export` exits 1, both answering "lake
`liquidity` is written in log format 22, and this release reads log
formats 23 to 23 and writes 23; nothing was read from it and nothing
appended", with the advice "open it with a release that reads log format
22; restoring it would not help, it is not damaged"; nothing is written.
`restore --check` on the lake, and `restore` and `import` of an export
0.22.0 wrote, refuse the archive as a log format too, not as damage:
each answers "lake `liquidity` is written in log format 22, and this
release reads log formats 23 to 23 and writes 23; nothing was read from
it and nothing appended", with the advice "restore it with a release
that reads log format 22; it is not damaged" (`import` says to import
it), exits 1 and writes no log. There is no upgrade and no translation:
a host opens the lake with a release that reads format 22, or brings its
data into a lake of its own.

**0.23.x on a lake that 0.24.0 wrote.** It refuses the lake by its log
format: `verify` exits 3 and `export` exits 1, both answering "lake
`kept24` is written in log format 24, and this release reads log formats
23 to 23 and writes 23; nothing was read from it and nothing appended",
with the advice "open it with a release that reads log format 24;
restoring it would not help, it is not damaged"; no byte of the lake
moves. `restore --check` and `import` of the lake's export refuse it the
same way, by the number and not as damage (exit 1 each), and write no
log. There is no downgrade: the way back from a lake 0.24.0 wrote is the
format-23 lake a host kept beside it, opened with 0.23.x, and the 0.24.0
lake's data brought into it again by the host.

**0.24.0 on a lake that 0.23.0 wrote.** It refuses the lake by its log
format, as 0.23.0 refuses one of 22: `verify` exits 3 and `export` exits
1, both answering "lake `liquidity` is written in log format 23, and
this release reads log formats 24 to 24 and writes 24; nothing was read
from it and nothing appended", with the advice "open it with a release
that reads log format 23; restoring it would not help, it is not
damaged"; `restore --check` and `import` of an export 0.23.0 wrote
answer the same, with "restore it" or "import it with a release that
reads log format 23; it is not damaged", exit 1 and write no log.
Nothing is translated (115): a host keeps its format-23 lake with the
0.23.x binary and brings its data into a new lake of 0.24.0.

**0.27.0 on a lake that 0.23.0 wrote** (lakelands#1824). It reads the
lake: `verify`, `export`, a reader's open, `restore --check` and an
import answer it as 0.23.0 did, every event keeping its `v`, its bytes
and its hash. A writer's open carries it up: its `lease_taken` is written
in format 24 onto the format-23 tip, and the lake is written in 24 from
there; nothing else is appended and no projection is rebuilt, since 24
folds every event of 23 as 23 did. The store answers the format it
carried the lake up from at that open (`upgraded_at_open`, 23), so a
host can say so; a second open finds a tip of 24 and answers none. A
reader, an export and an import append nothing, so a lake only read
stays in 23. Formats before 23 are refused as before.

**How a lake is upgraded** (`docs/log-format.md` §6):

- **The log is never rewritten.** Each format step from 14 on ships a
  converter, a function over an event's members as the earlier format
  wrote them. A reader runs the converters from an event's `v` up to the
  release's, and the event keeps its `v`, its bytes and its hash. Every
  hash, checkpoint and export a host already holds stays true; a log
  that replaced the events with new ones would be a second truth (001).
  A step that changes how events are stored, as 083 accepts for 20,
  changes it only for the lines written after it: a line of an earlier
  format is a full event, read as it stands beside the new ones in one
  segment, and a value sealed in an earlier format opens by its event's
  `v`. What an engine keeps beside the log is its own: as 086 decides
  for 0.21.0, the first writer's open of 0.21.0 on PostgreSQL converts
  the log's `id`, `prev` and `hash` columns from text to their bytes in
  place, under the lease and before any append, in one transaction,
  and not again; every event's bytes, hash and id stay as they were
  (`docs/decisions/086-an-engine-keeps-an-events-id-once-and-its-hashes-as-bytes.md`).
- **A writer's open upgrades.** It appends, after its `lease_taken`, one
  `lake_upgraded` from the older format to the release's, and the lake
  is written in the new one from there (the carries from 23 and 24 have no
  such kind, which would itself change the format: the `lease_taken`
  written in the release's format is the step, and `upgraded_at_open`
  reports it); a step that changes a fold also has the open rebuild the projection. `lakelands upgrade` is that open
  as a command, with `--check` to say what it would do. A read-only open
  of such a lake is refused, naming the way. An import of an older
  export upgrades the new lake the same way.
- **A format changes only where a new writer upgrades it**, at its
  `lease_taken` followed by the `lake_upgraded`, and never falls; both
  verifiers refuse an event in a format below one before it as
  `format_falls`.
- **There is no downgrade.** A backup taken before the upgrade is the
  way back.
- **The proof on a lake the release before wrote**: through 0.22.0,
  `docs/log-format/lakes/14/`, a small lake v0.13.1 made through its
  doors, with what that release answered of it, and the lakes 15 to 22,
  each made by the release of its format, were imported, upgraded and
  read the same on every engine, and the vectors of each older format
  were imported and upgraded on every engine too. 0.23.0 is the release
  at which the operator's green field ends that path: the formats 14 to
  22 are history that no binary of this tree reads, neither their lakes
  nor their vectors are in the tree, and `scripts/gates/vectors-kept.sh`
  holds from format 23 on. `docs/log-format/lakes/23/`, the lake v0.23.0
  made, is kept as its bytes, refused as `log_format` on every engine by
  0.24.0 through 0.26.0, which read format 24 alone (115), and from 0.27.0 read as
  0.23.0 answered it and carried up by a writer's open on every engine
  (lakelands#1824).
  `docs/log-format/lakes/24/`, the lake v0.24.0 made, is kept, read as
  it was answered and, from the release after 0.31.0, carried up by a
  writer's open on every engine.

At 100 000 events a step that changes no fold costs one append, and
about 5 µs an event at each later read of an older event; one that
changes a fold costs a rebuild, about 7 s on SQLite and 35 s on
PostgreSQL. Rewriting the log would cost an export, the conversion and
an import, about 14 s and 44 s, and would move every hash.

**What was kept so that the path is cheap:**

- `v` on every event and `lake_created.format`, so a lake says what
  wrote it without being read further;
- a refusal that names both numbers, at the one place an open decides
  it: that is where the upgrade's instruction will stand;
- one check on every read of the log, so no reader takes an event of
  another format for one of its own;
- the vectors as one lake's log, in a directory a format
  (`docs/log-format/vectors/<N>/`): a format step copies the newest to
  the next number and stamps the copy by one command (`verify.py --stamp
  N`), so a step is that command and the store's agreement with it; the
  directory of every format a release shipped stays as its tag holds it,
  byte for byte (`scripts/gates/vectors-kept.sh`), and every later
  release runs it.

### An import, a mirror and a moved pin stop at a format this release does not read

Each of these is refused in the words above and never done in part,
where the other format is one the release does not read; one from 14 on
that is older is upgraded instead, and a mirror's source is opened as a
reader, so it is upgraded first:

- **An import of an export another release wrote.** The export's lines
  are in that release's format; the import verifies the whole export
  before it writes, and refuses it at its first line.
- **A mirror whose source is a lake of another format.** A connection's
  source is a lake of the same root, opened by the process that mirrors
  it (`docs/decisions/042-water-crosses-only-as-a-mirror.md`): that
  open is refused, and no mirror of it starts.
- **A host that moves its pin across a format step.** Its lakes do not
  open under the new release. Until the second half holds, such a host
  starts the new release on fresh lakes; what it needs from the old ones
  it writes again through the doors.

### The refusals that have nothing left to say are withdrawn from the catalog

The refusals that told of a range of formats, of a format going down
along a log and of a member carried below its version have nothing left
to say. They are withdrawn by the rule of
`docs/decisions/015-errors-are-a-closed-set-writes-answer-an-outcome.md`
("A code leaves by a recorded withdrawal"), and `docs/refusals.md` lists
them.

## Why

- **Nothing reads an older lake today.** No installation holds data of
  its own yet. A lake that wrote "the lowest version each event needs"
  kept every reader able to read every older log: a table of what each
  version added, a check of every event against it, a refusal for each
  member carried too early, and a test for each of those. That was about
  a thousand lines kept true for lakes that do not exist.
- **The rule it replaces was also the harder one to keep.** A lake's
  format depended on its history: which append first held which member.
  Two lakes of one release differed, and a reader's refusal depended on
  where in the log it stood. One number a release is a rule a host can
  hold in its head.

## What it is not

- **The second half was not built early.** An upgrade path written
  before a format it must upgrade from was real would have been written
  against a guess. It was written with the first change that needed it,
  the step from 14 to 15.
- **A refusal, not a repair.** A release that read an older format in
  part would answer from a log it does not fully understand. Refusing
  the lake whole, by name and with both numbers, is the one answer that
  cannot be wrong.

## How it came to be

- The vectors of each format a release shipped are kept in a directory
  of their own, as its tag holds them, and run by every later release;
  before, one directory was stamped again in place at each step, and
  nothing of an older format was kept (lakelands#962).
- The second half is built: a release reads every format from 14 on,
  each older event through its format's converter, and a writer's open
  upgrades a lake with `lake_upgraded`; a reader of such a lake is
  refused with the way, and a lake's format changes only where it is
  marked. Before, a lake of format 14 was refused under 0.14.0's format
  15 (lakelands#962).
- 0.16.0's step, to 17, is taken as 0.15.0's to 16 was: one step of its
  own before any form it adds, the vectors of 16 kept as v0.15.0 holds
  them (lakelands#1164).
- 0.17.0's step, to 18, is taken as 0.16.0's to 17 was: one step of its
  own before any form it adds, the vectors of 17 kept as v0.16.0 holds
  them (lakelands#1214).
- 0.18.0's step, to 19, is taken as 0.17.0's to 18 was: one step of its
  own before any form it adds, the vectors of 18 kept as v0.17.0 holds
  them (lakelands#1330).
- 0.20.0's step, to 20, changing also how the log stores events, a
  lake of 19 keeping its lines as they stand, accepted with 083
  (lakelands#1413).
- The append that creates a lake or upgrades it is stored whole, so
  0.19.0 names 20 from that append on; before, it read a lake whose
  only append of 20 was the last as a lake of 19 with a crash's tail,
  refused its projection's layout and advised a rebuild that cut that
  append (lakelands#1477).
- Amended by 098 (lakelands#1652), proposed for 0.23.0.
- Amended by 115 (lakelands#1736), accepted for 0.24.0 by the operator
  on 2026-11-11: its step to 24
  raises the oldest format read with it, so no format before 24 is read.
  `docs/log-format/lakes/23/` stays as its bytes, and every engine
  refuses it as `log_format`, as an older lake is refused.
- Amended by the operator's decision of 2026-11-21 (lakelands#1824),
  for 0.27.0: format 23 is read again and carried up to 24 by a writer's
  open, reported by `upgraded_at_open`; formats never fall
  (`format_falls`).
- Amended for the release after 0.31.0 (lakelands#1872): format 25;
  lakes of 23 and 24 are read and carried up to it by a writer's open.
- Amended for the release after 0.35.0 (lakelands#1906): format 26;
  lakes of 23 to 25 are read and carried up to it by a writer's open.
- Amended by 123 (lakelands#1930): format 27; a `borrow` declaration is
  a new kind of `declare`, which a reader of 26 refuses as damage. Lakes
  of 23 to 26 are read and carried up to it by a writer's open.
- Amended by 124 (lakelands#1989): format 28; a constraint's `over`
  makes it a set rule, which a reader refuses as damage on an event of
  27 or earlier. Lakes of 23 to 27 are read and carried up to it by a
  writer's open.
- Amended by 127 (lakelands#2031): format 29; a constraint's `each`
  makes a set rule read once per group, which a reader refuses as damage
  on an event of 28 or earlier. Lakes of 23 to 28 are read and carried
  up to it by a writer's open.
- Amended by lakelands#2144: format 30; a recorded failure may carry
  `refused`, which says the refusal is permanent, and which a reader
  refuses as damage on an event of 29 or earlier. Lakes of 23 to 29 are
  read and carried up to it by a writer's open.
- Amended by 133 (lakelands#2204) and 130 (lakelands#2140): format 31; a
  type may declare `unique`, and the output of an embedding call is
  written as the base64 of its `f32`s. A reader refuses either on an
  event of 30 or earlier as damage. Lakes of 23 to 30 are read and
  carried up to it by a writer's open.
- Amended by lakelands#2288: format 32; a declaration may call
  `add_months` and `end_of`, which a reader refuses as damage on an
  event of 31 or earlier. Lakes of 23 to 31 are read and carried up to
  it by a writer's open.
- Amended by lakelands#2332 and lakelands#2384: format 33; a shared
  field may be withdrawn and a type declaration may carry
  `refusal_causes`, either of which a reader refuses as damage on an
  event of 32 or earlier. Lakes of 23 to 32 are read and carried up to
  it by a writer's open.
