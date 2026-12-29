# 125 — An ingest may name the version each record expects, compare whole records, and write all or nothing

## What is decided

**Accepted** on lakelands#1948 and lakelands#1968 (2026-12-10, by the
operator), under lakelands#1977. It has been built since: an ingest
takes the members and the two switches named below. The reserve was
answered on lakelands#1977 the same day: cuts alone, so the build was to
land after lakelands#1958 and lakelands#1961 and raise no ceiling.

`upsert` can be told "write this only if the record is still at the
version I saw": `WriteOpts::expected_version`, compared under the write
and refused `conflict` when it does not hold. An ingest cannot be told
that. A caller that must not overwrite a record that changed since it
last looked reads first and ingests after, so a change that lands
between the two is overwritten silently. A write held for an operator's
approval and released later is the plainest case. Each of its records
carries the version it had when the write was held, or the fact that it
did not exist yet. On release, the caller needs each of those versions
compared, and often needs the release to write all of its records or
none of them (lakelands#1968).

An `insert_only` type (016 § "A type may be written once by its source")
answers a record sent again as a duplicate, and refuses one that differs
as `written_once`. "Differs" is judged over the fields the patch names,
so a record sent again with fewer fields is answered as a duplicate. A
source whose records are whole facts (a delivered fact, as an example)
needs "fewer fields" to count as a difference. It also needs to know, per
record, whether the record was appended or was already held
(lakelands#1948).

This record answers both issues with two members, two switches and no
new door:

| Where | Member | Says |
|---|---|---|
| `SourceRecord` | `expected_version: Option<Version>` | the version this record must be at, `Version(0)` for "no record at the key" |
| `IngestOpts` | `whole_records: bool` | a record of an `insert_only` type is compared whole |
| `IngestOpts` | `all_or_nothing: bool` | the call is one window: every record is written, or none |
| `Committed` | `held: Vec<u64>` | the stream index of each record of the window that was already held |

### A record of an ingest may name the version it expects, compared as `upsert` compares it

`SourceRecord` gains `expected_version: Option<Version>`. On the wire it
is a member of the record's line (`"expected_version": 3`) and is absent
where it is `None`. A record that names one is written only if the
record at its key is at that version when the record is judged, under
the writer. The comparison is the one `upsert` makes. The version is
the one held at the key, a retired record's included, and `Version(0)`
where the key holds none. A record the caller is not admitted to (051)
is a free key to it and is compared as `Version(0)`, so the comparison
discloses nothing a write would not. A record judged after another
record of the same key in the same window is compared with the version
that earlier record gives the key, because a record is judged over the
lake and the records before it (016).

A mismatch refuses the record `conflict`, the same `Error::Conflict {
expected, actual }` that `upsert` answers. The ingest wraps it as it
wraps every refusal (lakelands#1043): `index`, `from` and `record` name
the record, so the caller can tell which one moved. lakelands#1968 calls
this refusal `VersionConflict`. The tree's name is `conflict`, and no
second name is made.

The comparison sits where 016's record check 9 stands for `upsert`.
016's ingest order judges the record checks "the expected version
excepted"; that exception is lifted for a record that names one. A
record names its expected version, or it is not compared, as before.

### "Did not exist" is `Version(0)`, as on `upsert`

`WriteOpts` already spells "a record that must not exist yet" as
`Version(0)`, and `Error::Conflict` with `expected` 0 already reads "a
record with this key already exists". An ingest spells it the same way.
No second spelling is added (no `"absent"`, no separate flag), so one
reading of a version serves both write doors.

### A record that is already held is answered as held, before its version is compared

The duplicate test comes before the comparison. A record met by its
content id, or one that would leave the live record unchanged (016),
writes nothing. It is answered as already held whatever version it
named. Writing nothing overwrites nothing, which is all the comparison
guards. This keeps a re-sent call safe: a call that landed and is sent
again (the answer was lost, the caller timed out) finds its records
already held and answers so, rather than `conflict` against the versions
its own first sending made. If a later write changed a record between the
two sendings, the record is not unchanged, its version is compared, and
it is refused `conflict`. That is the right answer, because the record
moved since the caller saw it.

### An ingest may ask that a record of an `insert_only` type be compared whole

`IngestOpts` gains `whole_records: bool` (REST: `?whole_records`). It
binds the records of `insert_only` types only. Every other record of the
call is compared as today, because on a type a source rewrites, a field
the patch does not name is left unchanged (012), and a record with fewer
fields changes nothing.

On an `insert_only` type with the switch on, the record is compared
whole:

- The record that would be made is the patch completed as it would make
  the record on a free key: key fields and `initial` values filled.
- That record and the held record are compared over every field of
  authority `source` or `shared`. Two values are equal where both are
  the same value, or where neither holds one (absent and `null` alike).
- A field the held record holds and the made record would not is a
  difference, and so is the reverse.
- A field of authority `authored` that admits the source (069) is
  compared only where the patch names it, as today. A record's authors
  may write it beside the source, and their value is not the source's
  fact.
- A field the caller may not read is compared too, and is never named
  (below, "What is compared equal, and when the field is named").

Equal whole is already held: nothing is written, and the record is
counted in `duplicates` and listed in `held`. Any difference, fewer
fields included, is refused `written_once`, as a differing named field is
today. Without the switch, nothing changes.

### What is compared equal, and when the field is named

Amended on lakelands#2377, for records of `insert_only` types, with
`whole_records` or without it.

Two values of a field are equal as a uniqueness compares them, absent and
`null` alike: a `decimal` by its canonical notation, so `1.50` equals
`1.5`; a `number` by its normalised value, so `7` equals `7.0`; and every
other kind by its canonical bytes. A `number` that does not read as a
decimal, such as `1e30` or `1e-30`, makes no claim for a uniqueness, and
is compared here by its canonical bytes: it equals only the same value,
and another one, or `null`, differs. Inside a JSON value nothing is taken
for a decimal. An equal record is already held, and the notation held
stays.
On every other type the comparison is as it was: a source that sends
`1.50` where `1.5` stands writes a new version, since the record holds
the notation the source stated. Only an insert-only record had no way to
take it, and was refused.

`written_once` may carry `field`: the first field, in the order the type
declares them, that differs and that the caller may read on this record,
by the judgement a read of the record makes (type and field grants,
`only`, `hide_where`). It is absent where only fields the caller may not
read differ, and where nothing was compared (a retired record, a key
this window wrote); the answer does not say which. The field is told and
not stored: a quarantined record's refusal is kept without it, and a
record sent again is compared without it, because what a caller reads is
its own.

### Each window's answer names the records it found already held

`Committed` gains `held: Vec<u64>`, the stream index (from 0, as a
refusal's `index` and `quarantined` count it) of each record the window
answered as already held. It holds as many entries as `duplicates`
counts. On the wire it is a member of the window's line and is absent
where it is empty, as `quarantined` is. A window covers consecutive
records of the stream, so a record of the window is one of three
things: it was appended, its index is in `held`, or its index is in
`quarantined`. Together with the refusal that ends a stream (its
`index`, and `conflict` or `written_once` as its code), the caller has
an answer per record: appended, already held, or refused, with the
reason. This is what lakelands#1948 asks for, through the remote door as
well as the store.

### An ingest may ask to write all or nothing, and is then one window

`IngestOpts` gains `all_or_nothing: bool` (REST: `?all_or_nothing`).
Such a call is one commit window. The window closes when the stream
ends, not when it reaches `commit_window_events` or after a delay. It is
judged as every window is judged, record after record over the lake and
the records before it, under the writer. It is then appended as one
append at one position, and answered by one `Committed`, or refused
whole. A refusal of any record refuses the call: it names that record
(`index`, `record`) with `from` 0, so nothing of the call is written.
Without the switch, an ingest writes window by window, as today.

- **The bound.** The window holds at most the call's `commit_window`,
  else the lake's `limits.commit_window_max` (4096 unless set). This is
  the most that any window holds today, so the switch asks no engine to
  hold more in one append than it already can. When the stream reaches
  one record past the bound, the call is refused
  `all_or_nothing_over { max }`, naming that record, and nothing is
  written. A caller with more records splits them, or the lake's
  operator raises `limits.commit_window_max`. No call spans two windows
  and stays all or nothing.
- **No quarantine.** `quarantine_refused` keeps a refused record aside
  and goes on, which writes part of the call. A call that asks both is
  refused `all_or_nothing_quarantine` before any record is taken
  (`ingest_opts`, beside the `commit_window` range check).
- **No cost per engine beyond today's window.** A window is already one
  append on every engine: one transaction on SQLite and on PostgreSQL,
  and one append under the writer on the memory engine. No engine
  learns a second shape, and no transaction spans windows.
- **One position, one line on the change feed.** The feed sees one
  append, as for any window. A reader of the feed cannot tell an
  all-or-nothing call from a call that happened to fit one window. It
  does not need to.
- **The writer.** Records are held in memory until the stream ends, at
  most the bound, as a window holds them today, and judged under the
  writer once. A slow stream does not hold the writer. The REST answer's
  empty line every fifteen seconds keeps a long commit audible, as
  today.

### The refusals a host tells apart

| code | kind | parameters | When |
|---|---|---|---|
| `conflict` | (existing) | `expected`, `actual` | a record's expected version does not hold; wrapped with `index`, `from`, `record` |
| `written_once` | constraint (existing) | `type`, `key`, `field` where one may be named | an `insert_only` record differs from the held one, whole under `whole_records` |
| `all_or_nothing_over` | invalid (new) | `max` (u32) | an all-or-nothing call reaches one record past its bound; nothing is written |
| `all_or_nothing_quarantine` | invalid (new) | — | a call asks both `all_or_nothing` and `quarantine_refused` |

Under `all_or_nothing`, a refusal's `from` is always 0. A host can tell
"nothing was written" from the refusal alone.

The two new rows of `docs/refusals.md`, as they would read:

- `all_or_nothing_over` | `max` (u32) | an ingest that writes all or
  nothing holds at most {max} records, one window; nothing is written |
  An all-or-nothing ingest longer than one window may hold.
- `all_or_nothing_quarantine` | — | an ingest that writes all or nothing
  quarantines no refused record: keeping one aside would write the rest |
  An ingest that asks both `all_or_nothing` and `quarantine_refused`.

### Every door carries it, and the catalog is not touched

- **The store.** `Catalog::ingest_with` takes `IngestOpts` and a
  `SourceStream` of `SourceRecord`s, and answers `Committed`. All four
  members ride on those three types. No method is added.
- **REST.** `POST …/ingest/<source>` takes `?whole_records` and
  `?all_or_nothing` as flags beside `?quarantine_refused`, a line takes
  `"expected_version"`, and a window's line carries `"held"`.
- **The client.** It sends `IngestOpts` as the query and each record as
  its line, and reads each window's line into `Committed`. It carries
  the members as soon as the types do.
- **The generated tool catalog.** No LLM-facing tool ingests. The source
  door is a host's (016), and `expected_version` is already a parameter
  of the write tools, which go through `upsert`. Nothing is added to
  `crates/lakelands-api/src/tools.rs`.

Each door fails closed against a lake that predates this record. An
older server refuses an unknown query parameter (`no_parameter`), so it
does not ignore `?all_or_nothing` and write window by window. It refuses
a line with a member a source record does not have (`invalid`), so it
does not ignore `"expected_version"` and write unconditionally.

The wire change is additive. The Rust change is not, and the record
names it. `SourceRecord` and `Committed` derive no `Default` and are not
`non_exhaustive`, so a struct literal of either must name the new member.
Today that means `SourceRecord` literals in the core crates' tests (about
45, some 31 of them spreading from a base), `lakelands-door-checks` (22),
`lakelands-cli` (7), `lakelands-client` (4) and `lakelands-server` (2),
and one `Committed` literal in the store and one in the contract crate's
tests. A host that builds either type by a literal adds one line. This
is the same break lakelands#1601 made when it added `line` to
`SourceRecord`, and lakelands#1512 when it added `quarantined` to
`Committed`. 056's deprecation window does not apply: there is no old
spelling to keep. `IngestOpts` derives `Default`, so its two switches
break nothing.

### How it meets `insert_only`, idempotency, sealing apart, take-back and erasure

- **`insert_only`.** The order is: the duplicate test (whole under
  `whole_records`), then the expected version, then `insert_only`'s
  "a record stands at the key". A record that names `Version(0)` on an
  `insert_only` type asks what `insert_only` already enforces. It is
  refused `conflict` rather than `written_once` where a record stands,
  because the comparison comes first, and both say the key is taken.
- **Idempotency keys.** An ingest takes none, and gets none. It is
  idempotent by content: a call sent again answers its records as
  already held. This holds for an all-or-nothing call too, because a
  held record is answered before its version is compared.
  `WriteOpts::idempotency_key` stays an `upsert` matter.
- **Sealing apart (087).** The whole comparison reads the held values as
  the store reads them for the duplicate test today, under the source's
  keys. Sealing changes neither the comparison nor the version.
- **Take-back (065) and erasure (115).** A value taken back or erased is
  no value to the comparison. A patch that names such a field differs
  from the held record, as it does today, and under `whole_records` a
  held field that is now empty is compared as empty. The answer is the
  same whatever the removed value was, so no comparison tells a caller
  anything about a value the lake no longer answers. An expected version
  is compared with the version a read answers for the record. Whatever
  moved that version moved it for the comparison too, and nothing else
  does.

### A note for record 124

Record 124 weighs a rule judged over "the records of one commit window".
016 (lakelands#886) holds today that a window is the store's: no answer
turns on where it is cut, and a host cannot make records share one.
Under that rule, a check over a window's records would answer by an
accident of timing. This record changes one premise without deciding
124: an all-or-nothing call is one window by the host's ask, so its
records are a set the host chose, judged and appended together. If 124
wants a rule over a set of records a host names, this is the only set
the store would then know as one. A window cut by the store stays
outside any answer, as 016 says. Whether 124's rule reads only
all-or-nothing calls, or something else, is 124's to decide.

### It costs no seam method, no log format step, and no raise: the cuts pay it

No method is added to the store facade or to any `pub trait` in
`engine.rs`. The seam width stands at 116 of 116 (develop `31652f33`),
and this record leaves it there. The log format does not move.
`record_ingested` is unchanged, the window appends the events it appends
today, and none of the four members is written to the log: they are the
call's conditions and the answer's report, not facts of the lake.

**The estimate**, per part, before the factor of 1.35 that the round
reserves use:

| Part | Product | Specification |
|---|---|---|
| `expected_version` on `SourceRecord`, compared at check 9's place, wrapped as every ingest refusal | +25 | +150 (≈ 14 lines of literal churn included) |
| `whole_records`: the made record compared over `source` and `shared` fields | +25 | +90 |
| `held` on `Committed`, filled where `duplicates` counts | +15 | +40 |
| `all_or_nothing`: one window to the stream's end, its bound, two refusal cases | +40 | +120 |
| Sum | +105 | +400 |
| ×1.35 | ≈ +142 | ≈ +540 |

**Shipped work of like kind**, measured with `scripts/gates/core-size.sh`
on each merge commit and its first parent:

| Like | What it added | Product | Specification |
|---|---|---|---|
| lakelands#1532 | a per-record member of `SourceRecord` and a call option of `IngestOpts`, through every door (087) | +124 | +346 |
| lakelands#1053 | an ingest refusal wrapped to name its record (`index`, `from`, `record`) | +117 | +120 |
| lakelands#1048 | a window decided and sealed once | +107 | +47 |
| lakelands#1499 | a call option bounded by a lake limit (`commit_window`) | +39 | +116 |
| lakelands#1057 | the `insert_only` rule in the window's judge | +29 | +109 |

The parts here are smaller than lakelands#1532 each: no new key, no new
log member, no new door shape. Together they come to about that pull
request plus lakelands#1499, which is where the estimate lands.

**Room today** (develop `31652f33`): product 120 836 of 121 000 (164
lines), specification 211 499 of 211 500 (1 line).

- **Product** fits, at about 142 of 164, with little to spare. The cut
  that pays it is lakelands#1961 (the store's `pub` items with no outside
  user become `pub(crate)`, and the dead ones go). It should land
  first, or in the same round. lakelands#1960 is design-first and is not
  counted on.
- **Specification** does not fit. Its cut is lakelands#1958 (an
  `is(what, got, want)` helper, builders and table-driven checks for the
  conformance suite), estimated in October at −2 900 to −3 400 lines.
  That estimate must be re-measured before it is counted. The build
  waits for lakelands#1958 to land and needs no raise of any ceiling:
  the operator answered on lakelands#1977 (2026-12-10) that the cuts
  alone pay it. Should the room still not suffice after the cuts, the
  operator names further parts to defer.

### Four open questions, each with a recommendation

1. **Whole records per call, or per type?** A switch on the type's
   declaration (`insert_only: whole`) would bind every caller of the
   source, but it changes the ontology, its migration and `describe`. A
   per-call switch binds only the caller who asks, and a caller who
   forgets it gets today's answer. *Recommendation:* per call, as
   decided above. The caller who needs whole facts is the one who sends
   them, and the switch costs no declaration. If a second source needs
   it, a per-type form can follow in its own record.
2. **`held` always, or only when asked?** Listing every held record
   makes a re-sent body of many records answer longer lines. That
   presses on the REST answer bound for a client that reads nothing
   until it has sent everything (`server.bounds.body_bytes`, about 60 000
   one-record windows at 4 MiB). *Recommendation:* always, as
   `quarantined` is. The indexes are the per-record answer
   lakelands#1948 asks for, and a client that re-sends a large body is
   the client that reads while it writes. `docs/rest.md` says the cost
   once.
3. **A refused all-or-nothing call names the first refused record, or
   every one?** *Recommendation:* the first, as every refusal does
   (016's order). Judging past a refusal would judge records over a
   window that will not be written. The caller holds every version it
   sent and can re-read the rest.
4. **A record unchanged but at another version: already held, or
   `conflict`?** *Recommendation:* already held, as decided above. It
   writes nothing, so it overwrites nothing, and it makes a re-sent call
   safe without an idempotency key. A caller that must know that another
   writer touched the record reads its version, which is the read it
   makes today.

### The pages that would say it once it is built

- `docs/rest.md` § Ingest: the two flags, the line's
  `"expected_version"`, the window's `"held"`, and `from` 0 under
  `all_or_nothing`.
- `docs/refusals.md`: the two new rows above. `conflict` and
  `written_once` gain the ingest beside what they say today.
- `docs/decisions/016-two-write-doors-by-origin.md`: the ingest's
  refusal order without "the expected version excepted", and the window
  rule naming the one window a host asks for.
- `docs/conformance.md`, regenerated with the checks.

## Why

**One comparison, two doors.** `upsert` already compares a version under
the write. A host that releases a held write through the source door
should get the same comparison, the same refusal and the same spelling of
"did not exist", not a read before every write that a concurrent change
can slip past. Putting the version on the record, not beside the call,
lets one call carry many records that each expect their own version,
which is the shape a held write has.

**All or nothing is one window, because a window already is all or
nothing.** 016 made every window decided whole and appended once. The
only thing a caller could not ask for was that its records share one.
Making the call one window, bounded by the largest window a lake already
takes, gives atomicity with no new transaction shape, no second
position and no engine work. A bound the caller can read
(`commit_window_max`) is better than a call that silently spans windows
and is not atomic after all.

**Whole is the source's claim, not the store's guess.** `insert_only`
was decided for records written once. What counts as "the same record"
depends on whether the source sends whole facts or partial patches, and
only the source knows. A switch on the call says it where the records
are sent. A source that sends partial patches keeps today's answer.

**An answer per record is what makes a re-send safe.** A caller that is
told only "n duplicates" cannot tell which of its records were already
there. The indexes let it reconcile a lost answer, record by record,
without reading the lake.

## What it is not

- **Not a transaction across calls or across windows.** An
  all-or-nothing call is one window, bounded. Two calls are two
  appends, and nothing makes them one.
- **Not an idempotency key for ingest.** Re-sending stays safe by
  content, as it is today.
- **Not a change to what a window is for any other call.** Where a
  window is cut stays the store's, and no answer turns on it (016).
- **Not a replace mode.** `whole_records` compares; it never clears a
  field the patch leaves out, and it binds `insert_only` types only.
- **Not a rule over the records of a window.** That is record 124's
  question, and this record decides nothing of it.
- **Not a new tool.** The LLM-facing catalog does not ingest, and keeps
  `expected_version` on the write tools only.
- **Not a log format step and not a seam method.**

## How it came to be

- Record 135 (lakelands#2201), 2026-12-16, extends what a window of this
  record is: a call may be refused whole on a version conflict alone
  while its other refusals quarantine, and several calls may land as one
  window, whose staged records are judged together at its commit.
