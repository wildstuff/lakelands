# 130 — A vector output is kept as its bytes, and an output no field holds leaves the projection

## What is decided

**Accepted** on lakelands#1900 and lakelands#1901 (2026-12-14, by the
operator), in the epic lakelands#2125. Its open questions are answered
as recommended: no horizon for history now, no store-side byte limit,
and the log's format step rides with the next step that opens for
another reason. Nothing is built in 0.40.0; the build issues are filed
for the round after it.

An embedding of 1 024 numbers is stored twice today, both times as JSON
text. The log's `output_recorded` holds the array: 22 267 bytes per
event, as lakelands#1900 measured it. The projection's `outputs` table
holds the same array again as JSON in `state`. The vector the field
search reads is a third copy, and it is already dense: since
`docs/decisions/072-a-vector-is-stored-once.md`, SQLite and PostgreSQL
keep it once, as raw little-endian `f32` in `vectors`. Nothing a
recorded output holds ever leaves the projection.
`compact_step` promises never to drop it
(`docs/decisions/040-maintenance-never-changes-an-answer.md`). On the
lake measured in lakelands#1901, all 7 065 output rows were open
(`until IS NULL`), 8 035 superseded vectors held 4 KB each, and
19 938 rows of record history were kept. A title update grew the
projection by about 28 KB.

This record decides five things. Each claim is marked **measured**,
**read** (in the code at `249fa501`) or **reckoned**.

### A vector output is stored as little-endian `f32` bytes in the projection, and the log keeps its JSON in this round

**Recommendation: the projection stores the value of an `embed:<model>`
output as a blob of little-endian `f32` (4 bytes per number), not as
JSON text. The log does not change in 0.40.0.**

- **Where.** The `outputs` table on SQLite and PostgreSQL gets a blob
  column for the dense value, and `state` is left empty for such a row.
  The column has the same byte form as `vectors.data`, through the same
  codec (`vector_bytes` / `vector_of` in
  `crates/lakelands-core/src/engines.rs`, read). A row whose value is an
  error (`{"error": …}`) or anything other than one array of finite
  numbers keeps its JSON in `state`. The memory engine keeps its `Value`
  as it is: memory takes no disk.
- **Answers do not change.** `ProjectionView::output` answers the same
  `(Position, Value)`. A number read back from `f32` and widened to a
  double is the value the log holds, because the log already writes
  each element as an `f32` widened to the shortest double
  (`docs/log-format.md` §5, read). The suite compares the output reads
  of every engine with replay, and keeps doing so.
- **How it lands.** It is a new projection layout: SQLite goes from 12
  to 13, PostgreSQL from 14 to 15 (`LAYOUT` in each engine's
  `projection.rs`, read). A writer's open of an older layout rebuilds
  from the log, as `docs/decisions/004-the-change-feed-is-the-log.md`
  and its upgrade row already require. A host that cannot wait for that
  rebuild builds the new layout ahead, beside the old one
  (`docs/decisions/071-a-rebuild-builds-beside-the-projection.md`).
- **What it saves (reckoned from the measurement below).** About 17.6 KB
  per embedding in the projection. That is 21 671 bytes of JSON against
  4 096 of blob, before SQLite's page overhead.

**The measurement.** One 1 024-number output, measured over twenty
vectors so that the size does not depend on one draw. Method: a Python
3 script, run in isolation, drew 1 024 Gaussian numbers, scaled the
vector to unit length (the usual form of an embedding), rounded each
number to `f32`, and widened it again. It then encoded the vector in
each form and measured the bytes. For JSON it wrote the array with the
shortest round-trip doubles, as §1.2 and §5 of the log format require
(`0.10000000149011612`). It compressed each form with zlib at level 6,
which is how the log stores a block of two or more events (§1.5): a
record write and its `output_recorded` are such a block. **Measured**
(mean of twenty, range where it varies):

| Form | Bytes | zlib level 6 |
|---|---:|---:|
| JSON array, the log's form today | 21 671 (21 638–21 709) | 10 052 |
| raw little-endian `f32` | 4 096 | 3 845 |
| canonical padded base64 of it, quotes included | 5 466 | 4 122 |
| `f16`, for comparison only: lossy, not proposed | 2 048 | — |

The JSON mean matches the 21.7 KB of lakelands#1900. Uncompressed, JSON
is 5.3 times the raw bytes and 4.0 times the base64. In the log's
compressed blocks the gap narrows to 2.4 times (10 052 against 4 122).
The log on disk therefore gains less than the raw numbers suggest, and
the projection, which is not compressed, gains the most.

### The log moves in a later round, by one format step, and old logs stay readable

**Recommendation: decide the step now and build it in the first round
after 0.40.0 that opens a format step. The epic lakelands#2125 rules out
a log-format move in 0.40.0.**

- **The step.** The next format number after the one the tree writes
  then (30, if nothing else moves first) adds one form and changes
  nothing else. From that format on, a value of the `vector` kind is
  written as a JSON string holding the canonical padded base64 of its
  elements as little-endian `f32`. This covers the `output` of an
  `output_recorded` whose value is a vector, and a vector field in a
  record's state. The checks stay as they are: a length that is a
  multiple of 4, finite numbers only, and the field's declared
  dimension. The verifier already decodes canonical base64 for the
  `bytes` kind (§5), so it still needs one codec per kind *in each
  format*. That is the reason §5 gives for having a single form.
- **What format 31 builds.** The `output` of an `output_recorded`
  (lakelands#2140). A vector field in a record's state keeps its array.
- **Old logs.** These are the rules of §6, unchanged. A release that
  writes the new format reads every format from `OLDEST_LOG_FORMAT` up,
  and so reads both forms: a vector event of an older format is read as
  its array. It writes only the new form. Events already written keep
  their bytes and their hashes, because a hash chain cannot be
  re-encoded. A lake of an older format is read as it stands, and the
  writer's open carries it up. A base64 vector in an event of an older
  format is refused as `member_since`, in the same way as every other
  form a format added. There is no downgrade.
- **What it saves (reckoned from the measurement).** About 5.9 KB per
  embedding event on disk (10 052 → 4 122 compressed), and about
  16.2 KB in an export or a feed line that is not compressed
  (21 671 → 5 466).
- **Why projection-only is enough for now.** The projection's form is
  local and disposable: it changes with a rebuild and binds no
  verifier. In this round, the projection is where the growth of
  lakelands#1901 can be reduced without breaking the round's rule.

### The projection drops the value of an embedding output that no head vector came from, and keeps the rest of history

**Recommendation: one retention rule, which changes no answer:**

> The value of a recorded `embed:<model>` output leaves the projection
> once no head vector row was filled from it. Its row stays, with its
> seam, input and position. A read of it is answered from the log, at
> that position.

- **Why it changes no answer.** The log is the truth and keeps every
  event. The row keeps the position of the `output_recorded`, or of the
  event an `output_at` names
  (`docs/decisions/053-a-recorded-output-is-recorded-once.md`). The
  engine holds both the log and the projection, so its view reads the
  event at that position and answers the same `(Position, Value)`.
  Every reader that relies on the output is still served: the fold that
  fills a field again when a text comes back, the writer that decides
  `output_at` against the projection, and an as-of read. Their answers
  do not change. Only the path to the value does. A dropped value costs
  one read of a log block (at most 1 MiB, decompressed) when it is next
  wanted, and that happens only when a text returns (reckoned).
- **How a cold output is found.** The fold that fills a field from an
  output notes the output's row on the vector row it writes (one
  integer column). An output is cold when no head vector row names it.
  The fold already writes that vector row, so finding cold outputs
  needs no scan of the log.
- **What is never dropped.** `sys:` seams, which are kept in the
  projection only and have no event to read back (§2.5). Verb outputs,
  which a retry under its key must answer as recorded and which are
  small. `function:` outputs, which are small, so dropping them saves
  too little. Errors, likewise. A row removed by forgetting
  (`docs/decisions/058-a-source-may-be-forgotten.md`) stays removed:
  with no row, nothing is read back.
- **When.** In the compact the host already runs: under the writer's
  lock and in steps (`docs/decisions/099-work-beside-the-writer-runs-in-parts.md`).
  The writer's decision to use `output_at` reads the row, so the drop
  must not race it, and it is not done beside the writer
  (`Compact::Beside`). A rebuild writes every value again, and the
  next compact drops the cold ones again.
- **What it saves (reckoned from lakelands#1901).** About 28 KB per title
  update today. The blob form brings the output to about 4 KB, and this
  rule removes even that once the title changes again. What remains
  per update is the superseded vector row (4 KB), the record's history
  row (about 2 KB) and a small output row. That is about 6 KB, a fifth
  of today's growth.
- **History stays in scope only as it is.** Superseded vector rows and
  record history are *not* dropped. Every answer `as_of` an earlier
  position is served from that history and compared with replay
  (`docs/decisions/009-every-response-carries-its-position.md`). A vector
  search as of a position joins the vector row that held there (072).
  Dropping either would change an answer, and 040 forbids that.
  Dropping history past a horizon the host declares is a separate
  decision with its own refusals, as thinning a series is
  (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`). It is
  open question 1 below, not part of this rule.

**The seam stays at 116 methods.** No trait gains a method. The
contracts of two existing methods change, and one public enum gains a
variant:

- `ProjectionStore::compact_step` (`engine.rs:458`, read) still
  changes nothing a view answers. Its promise not to drop "no recorded
  output" becomes: it may drop the *value* of a cold embedding output
  from the projection, keeping its row, because the view still answers
  that value from the log. `Compact` gains `Outputs(u32)`, at most that
  many values per step.
- `ProjectionView::output` (`engine.rs:1107`, read) keeps its signature.
  Its contract gains: on an engine that dropped the value, the view
  reads it from the log at the row's position.
- 040 is amended to say the same. Recorded outputs are still content,
  and still answered. A compact may move where the answer is read
  from, but never what it says.

### The store reports what its projection takes through the host's meter, and the host refuses writes

**Recommendation: the store reports and the host decides. No tool, no
door and no seam method is added.**

- **What is reported.** The bytes the projection takes, as a new level
  `lakelands_projection_bytes` on the host's meter
  (`docs/decisions/079-a-lake-is-measured-through-a-meter-the-host-binds.md`;
  `Level` in `crates/lakelands-api/src/seam.rs`, read). The value comes
  from `EngineOpener::room` (`engine.rs:1230`, read). That method
  already answers these bytes without opening the projection, and the
  CLI and `room_ahead` use it today. It is set at the writer's open,
  after every seal and after every compact step. Seals come by size
  (`docs/decisions/074-a-segment-is-sealed-by-size.md`), so the
  interval follows the rate of writes, not the clock.
- **Why the projection, and not the log.** The log grows by what
  callers write, and the host already sees that: it chose the
  directory or the database, and it measures there, as `size_bytes` in
  `docs/soak.md` does. The projection grows by what the store *decides*
  to keep, and only the store can say what that is.
- **Who refuses.** The host compares the level with the disk budget it
  sets for the lake and stops admitting writes before the disk fills.
  The store keeps its own last line, the `no_room` outage, which a
  write meets only when the disk is already full. A store-side limit
  that refuses writes is open question 2.
- **No new name in a catalog.** A meter level is not an LLM-facing tool
  name, so the catalog generator is not involved. `describe` stays the
  metadata read for agents, and lake bytes are a host's concern.

### What is built in which round

0.40.0 accepts this record and builds nothing. The lead files these
issues for the next round (title, then scope):

1. **Store an embedding output as its bytes in the projection.** A
   blob column in `outputs` on SQLite (layout 13) and PostgreSQL
   (layout 15), the 072 codec, JSON left for errors and non-vectors. A
   suite row: output reads are equal to replay after a rebuild into the
   new layout.
2. **Drop the value of an embedding output no head vector came from.**
   The output's row noted on the vector row, `Compact::Outputs(n)`, and
   the view reading a dropped value from the log. Amend 040 and
   `compact_step`'s doc. Suite rows: `output`, `output_at` and as-of
   reads are unchanged after a compact step. Verb, `function:`, `sys:`
   and error rows are never dropped.
3. **Report the projection's bytes through the meter.** Level
   `lakelands_projection_bytes`, fed from `room`, set at open, seal and
   compact. A line in `docs/hosting.md` on refusing writes against a
   disk budget.
4. **Log format step: a vector is written as base64 of little-endian
   `f32`** (labelled for the round that opens a format step). Write
   only the new form, read both, add the test vectors of the new
   format, and the verifier checks the kind by format.
5. Not filed (open question 1 was answered no): **a declared horizon for
   vector and record history**, as its own record first.

### Questions the operator answered

Each was answered as recommended (2026-12-14):

1. **A horizon for history.** Should a host be able to declare that
   vector and record history older than a horizon may leave the
   projection, with `as_of` reads before it refused by name?
   Recommendation: not now. The two drops above cut the growth to about
   a fifth while changing no answer. A horizon changes answers and needs
   its own record, its own refusals and a measurement on a lake that
   has the two drops.
2. **A store-side limit.** Should the store refuse writes past a
   lake-setting byte limit, besides reporting? Recommendation: no. The
   disk budget belongs to the host, which knows what else shares the
   disk. A store-side limit would be a second, weaker copy of that
   decision.
3. **When the log step comes.** Should the format step (item 4) wait
   for a round that moves the format for other reasons, or open a step
   of its own? Recommendation: let it ride with the next format step
   whatever opens it. On its own, about 5.9 KB per embedding event on
   disk does not justify a release that every reader must follow.

## Why

The projection exists to answer fast. It is not a second log. A value
that the log holds verbatim, and that only a returning text reads
again, is not worth 21.7 KB of JSON in an uncompressed table. Storing
it once as bytes, then dropping it when it goes cold, attacks the
growth where it is: in the projection, which this round may change.

Retention is limited to what changes no answer. Every answer carries
its position (009), and maintenance never changes one (040). Under
those two commitments, history can be dropped only by a declared act
with a declared horizon, so this record does not slip it in through
compaction. The size report goes to the host because the disk is the
host's, and the meter is the way the store already tells the host what
it measures.

The log's form waits because 0.40.0 is a consolidation round with no
new format. The step is decided now so that the round that opens one
does not have to re-argue it. It also stays one codec per kind for
each format, which is the reason the log gave for a single form.

## What it is not

- It is not a change to the log in 0.40.0. No event, no hash and no
  export byte changes before the format step of item 4.
- It is not pruning of history. Superseded vectors, record history,
  applied ids and verb outputs stay, as 040 requires.
- It does not change when an embedding is computed. It is already
  computed only when its text changes, and 053 keeps one recording per
  input.
- It is not a quantised or lossy vector. Every form here gives back the
  same `f32` bits. `f16` is measured for comparison only.
- It is not a new tool, door or seam method. The meter's level is for
  the host, and the seam stays at 116.
- It is not a disk quota. The store reports, and the host refuses.

## How it came to be

Proposed on lakelands#1900 (vector outputs stored as JSON, twice) and
lakelands#1901 (nothing superseded leaves the projection), as item 7 of
the epic lakelands#2125: decided in 0.40.0, built in the next round.

Accepted by the operator on 2026-12-14, with the three open questions
answered as recommended.
