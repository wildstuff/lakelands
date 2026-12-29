# 136 — The lake finishes the fields a declaration makes due by itself: a declaration answers once it is in force, and an embedding that failed for an outage is asked again

## What is decided

**Accepted** on lakelands#2265, lakelands#2266 and lakelands#2238 (2026-12-17),
in the epic lakelands#2203. It decides two things together, because they
meet in the same place, the lake's own task that makes the calls a write
left owed (`backed::apart`): a declaration stops waiting for its sweep, and
an embedding that failed for an outage is asked again by that task. It
extends 022 and supersedes two of its sentences, named below.
Built in 0.42.0 (lakelands#2302, lakelands#2289, lakelands#2311).

Neither adds a method to `LakeStore` or to an engine trait; the seam stays
at 116. Neither moves the log format: what is asked again is recorded as
any output is. On the wire three members are added, each additive:
`VectorCoverage.failed`, and the two `Limits` settings
`embed_retry_first_ms` and `embed_retry_max_ms` (WIT `limits`:
`embed-retry-first-ms`, `embed-retry-max-ms`), below. No door parameter is
added.

The host's case: a host that declares a type with an embedding over 100 000
records waited about 20 minutes in its caller's future for the sweep, and a
caller with a time limit that went away left the sweep owed, advancing one
batch per later write, on the time of callers who never asked for it. A
host whose embedder was unavailable for an hour found every text written
meanwhile out of meaning search for good: coverage stayed at 3 of 4 across
a healthy restart.

### A declaration answers once it is in force

A write whose events are declarations answers with its own last event's
position, once it is in the log and folded, as a write made with
`defer_computed_fields` does (022, "A write may answer before its computed
fields"). The sweep it owes is made by the lake's own task (`backed::apart`),
not in the caller's future. This covers `declare`, `apply`, `recompute`,
`add_field` and a migration's apply: all go through `Doors::write_settled`
(`crates/lakelands-store/src/doors.rs`). `reject` and `enact` are unchanged.
No signature changes and no method is added.

It supersedes 022, "A write waits for what it owes, not for what others
owe", in its sentence "a declaration answers once its sweep is done"; that
section gains one line pointing here.

A sweep is the type's, not the caller's. The writer turn that puts the
declaration in force has already cleared the type's vectors, so a read at
the answer finds the records with their fields waiting, as 022 describes: no
value and no `error`.

**Two host breaks, named for the release notes:**
- A host that reads what a declaration's sweep makes, right after the
  declaration answers, now waits for it: for vectors on `vector_coverage`;
  for a function-backed field by reading the record until the field holds
  a value or an `error`, as the reader of a `defer_computed_fields` write
  does (022); for a high-risk sweep's proposal by reading the proposals
  until it is there. No "sweep done" signal is added.
- A deferred `recompute` (and a declaration, an `apply`, an `add_field`, a
  migration's apply) is no longer refused `key_missing` or `key_other` by a
  call it made due. A write that answers once in force is not answered by
  such a refusal: its call stays owed until the key is given back, as for a
  write with `defer_computed_fields` (058, "A backed output's call meets
  the key at its own time").

### A newer declaration of a type replaces that type's sweep still owed

In the fold (`crates/lakelands-store/src/lake/fold.rs`, the `owing` loop that
pushes `Of::Sweep`), a declaration of a type that already has a sweep owed
replaces it instead of appending a second. A sweep walks every record of its
type and makes every call due there, so the newer covers what the older
left. If either sweep retries recorded failures (`retried` set), the
replacing one does. An older batch already in flight fills nothing whose
input has moved on (022, "Of two outputs recorded for one call, the later
holds").

### An embedding that failed for an outage is asked again by the lake

A transient failure is a recorded `{"error": …}` without `"refused": true`;
a refused one is final, as 0.41.0 made it. The lake asks a transient failure
again:

- at a writer's open with a backend bound;
- at `bind_embed`;
- while the lake stays open and bound, on a timer: first 1 minute after
  the failure, the delay doubling up to 1 hour and staying there until
  nothing failed is left, however long that takes. An open or a bind asks at
  once, and a failure then starts the delay over.

The two delays are the host's to set, per lake, in its `Location`: two
members are added to `Limits` (`crates/lakelands-api/src/location.rs`),
after `held_window_secs`, and to WIT's `limits` record as
`embed-retry-first-ms` and `embed-retry-max-ms`:

```rust
    /// How long, in milliseconds, an open lake bound to an embedder waits
    /// before it first asks again for the texts that failed for an outage.
    pub embed_retry_first_ms: u32, // default 60 000
    /// The longest wait, in milliseconds, between two such asks; the wait
    /// doubles from the first up to it.
    pub embed_retry_max_ms: u32, // default 3 600 000
```

`Limits` carries `#[serde(default)]`, so a location written before this
record reads with the defaults. They are additions to the host surface
(056): a constructible struct gains members, nothing is removed. The
conformance suite opens its lake with small values to see a timed retry
happen.

A retry that fails again records nothing, because the failure already
recorded says it. One that answers records its output, and the later output
holds. A refusal records `refused`. A good answer such a retry fails to
record appends nothing either, where a failure already stands: it is held,
and recorded by a later round without being asked for again. So the log does
not grow with an outage's length, and a replay still reads what was recorded.

It supersedes, for embeddings only, 022, "A failure is recorded as an
output, and the same call is not made again", and the bind section's "A
recorded failure is not called again … since a bind cannot tell a failure
recorded while the backend was away from one that is final". Since 0.41.0
the lake can tell them apart by `refused`. Backed functions other than
embeddings keep 022's rule.

### `VectorCoverage` counts the failed

`VectorCoverage` (`crates/lakelands-api/src/read.rs`) gains `failed: u64`,
with `#[serde(default)]`; the struct is `non_exhaustive`, so it is no Rust
break. It counts the live records whose recorded output for their current
input is a transient failure. `failed` is part of `due`, so `due` keeps its
meaning and a host that waits on `due` alone still waits. Records waiting
with no attempt yet are `due - failed`. `due` now falls by itself after an
outage, which is what its doc already promised. The wire docs and the WIT
record name the new member; `docs/refusals.md` is generated from the refusal
codes and has no coverage member, so it does not.

### The build, cut into two runs

Both runs own `crates/lakelands-store/src/backed.rs`, so they are serial,
after lakelands#2264.

- **A.** lakelands#2238 with lakelands#2266: the asked-again embeddings and
  `failed`.
- **B.** lakelands#2265: the declaration that answers once in force, and the
  replaced sweep.

Each run adds conformance checks that run on every engine:

- a declare answers before its sweep, and coverage reaches full by itself;
- two declarations in a row leave one sweep;
- a backend that fails as unavailable, then serves, fills every failed text
  after a bind, and within the timed retry without one;
- a refused text is never asked again;
- `failed` stays within `due`.

### What it costs

Measured on the run that put a declaration's answer in force (lakelands#2265):
31 product lines (129 911 to 129 942) and 245 specification lines (229 517 to
229 762), counted on the tree merged with develop. The estimate before it, 250 and 400 lines, counted the coverage
waits alone and missed three kinds of check that assumed the sweep ran
before the answer: those reading a high-risk sweep's proposal, those reading
a function-backed field, and those asserting the order of a backlog behind
a sweep. Each now waits through one shared helper that asks again what the
check reads, bounded at half a minute, and then asserts what it asserted
before. The specification base is raised to its measured count by the rule
in `docs/budgets.md`. The cfg-feature budget is untouched, the seam stays
at 116, and the log format does not move.

A key refusal (058) answers the write whose own call it stopped, and a
sweep the lake runs by itself has no write left to answer: the refusal
answers no one, and the call stays owed until the key is given back (058,
"A backed output's call meets the key at its own time"). The three checks
of 058's claim moved from a `recompute` onto an upsert, a plain write
that still waits for its calls, and keep their claims.

## Why

- **A sweep is the type's, not the caller's.** The sweep walks every record
  of a type for a change the caller made once. At 100 000 records it ran
  about 20 minutes; making a caller's future carry it ties the work to a
  lifetime that is not the work's. When the caller goes away the sweep is
  left owed and paid by others' writes.
- **Answering at the fold is already honest.** The fold distinguishes a
  field that waits from one that holds a value or an error, so a read never
  has to guess; 022 built the answer-before-fields path, and the declaration
  takes it over with the same task of the lake's.
- **A newer declaration makes the older sweep's inputs stale.** Two sweeps
  of one type do the older one's work for an input no longer in force.
- **The lake knows a failure was transient.** Since 0.41.0 a refusal is
  recorded as such, so the reason 022 gave for never asking again, that a
  bind cannot tell a failure of the backend's absence from a final one, is
  gone for embeddings. Asking where that distinction lives avoids a consumer
  recomputing every function of a type to retry a few embeddings.
- **A timer that does not give up, and no record of a repeated failure.** An
  outage has no end the lake can know, and a host cannot tell "a retry is
  coming" from "none is": a text that failed stays `failed` and `due` either
  way. So while an open, bound lake counts a failed text, a retry is coming.
  The capped backoff keeps the backend from being hammered, and recording
  nothing for a failure already recorded keeps the log's size independent of
  the outage's length.
- **`failed` inside `due`.** A host that waits on `due` keeps waiting, and a
  host that wants to tell an outage from a queue subtracts.

Rejected:

- **An option `defer_computed_fields` on `declare` and `apply`.** It changes
  signatures on every door, leaves the default that strands a sweep, and
  asks each caller to know what a sweep costs.
- **Retrying only at a bind or an open.** A lake that stays open through an
  outage and a recovery would stay without vectors until a restart.
- **Giving up after a number of rounds.** The lake would stop in silence, and
  its answer would still read as work to come until a bind, an open or a new
  failure.
- **Giving up and saying so.** A new member on the coverage answer, for a
  state the host could only answer with a bind.
- **Recording each failed retry.** The log would grow with the length of an
  outage, and a replay would read the same failure many times.
- **Leaving `failed` out and counting it in `due` alone.** A host cannot tell
  an outage from a queue.

## What it is not

- **Not a faster declaration.** The writer turn that puts a declaration in
  force stays linear in its type's records (`docs/hosting.md`: 4.1–4.5 s per
  100 000). A sublinear turn needs a record of its own.
- **Not where a declaration is judged.** A declaration with no embedding
  backend bound is taken, and its vectors wait (022, lakelands#2267).
- **Not a retry of a refusal.** A refused text is final.
- **Not a retry of other backings.** Backed functions other than embeddings
  keep 022's rule: a recorded failure is not called again except by a
  declaration or `recompute`.
- **Not an option or a door parameter.** Nothing is added to any door, and a
  caller that wants to wait for the sweep waits on `vector_coverage`.
- **Not a change to `reject` or `enact`.**

## Amendment (lakelands#2297): a call no caller waits for reads as failed

Some calls have no caller to answer: those `backed::apart` hands to the
lake's own task, the sweep a declaration makes and the calls of a write made
with `defer_computed_fields`, and the orphans, entries no caller waits for
any more, whether that task or a caller's write takes them up. Until this
amendment, such a call whose answer the lake failed to record
stopped where it was and stayed owed: a host reading the field saw it still
waiting, with nothing to tell a queue from a failure. Now the task that
drains them tells `backed::make` which entries are its own, and a call of
one of them, or of an entry no one waits for, whose answer the lake fails
to record records that failure as the call's output instead, the storage
error's own words without `refused`, and holds the answer it could not
record. The decision is taken on who waits, not on the kind of entry. No
channel, field or variant is added.

- **A function-backed field** reads the failure as its `error` (the field's
  `meta.<field>.error`). 022's rule holds: it is not called again except by a
  declaration or `recompute`, and while the process lives that call is
  answered by the held answer, not by the backing.
- **An embedding** takes the same path. Its output carries no `refused`, so
  by the rules above it counts in `vector_coverage`'s `failed` and is asked
  again by the lake. No conformance check of its own shows this yet; the one
  below shows the function-backed field.

What this does not change:

- A caller's write that makes its calls in line: `settle_after` answers it
  with its fields still waiting, unless the store refused a key, and records
  nothing for its own entries; each stays owed, an orphan, and the next write that takes it
  up records its failure if it fails again.
  Only a write that hands out an external verb answers the error. A high-risk
  decision carried out is made in line by the deciding write, so it is such a
  write too; before a decision its calls are proposed, read on the proposal
  list.
- A failure to record an entry a caller or another drain waits for, met in
  a batch, ends that batch as before, and a drain that made it stops; what
  is left owed is taken up by whoever still waits for it, else, as an orphan,
  by a later write that owes calls, which records its failure if it fails
  again.
- A key the store refuses stops its entry alone, owed until the key is back
  (lakelands#2302): that failure is the key's, not the call's.
- A failure met before any call is known, in reading what is owed or the
  view, and a failure to record the failure itself, leave the entry owed, as
  before; the writes after take it up as orphans. Recording one more output
  through a lake that cannot append would fail the same way.

The conformance check `UNWAITED_FAILURE_SEEN` fails the append that records
the answer of a declaration's sweep, of a deferred write, and of an orphan
a caller's write takes up, and reads each field's `error`, on every engine.

Rejected: a sweep status of its own (a new public member, for what `error`,
`vector_coverage` and the proposal list already carry), a branch on the kind
of entry (it misses a deferred write's calls, and changes the in-line
decision), and a failure written beside the log (a new channel, and one a
replay cannot read).

- Amended 2026-12-24 (lakelands#2343): the timer's count starts at the
  failure, and at the last failure of a call that had not failed before, so
  an outage in a lake open for hours is asked again like one at its open.
  A round without the lease asks nothing and the timer runs on. Held by
  `EMBED_RETRIED_FROM_FAILURE`, `EMBED_RETRY_BOUNDED` and
  `EMBED_RETRY_OUTLIVES_LEASE`.
- Amended 2026-12-25 (lakelands#2347): the timer no longer gives up after 8
  rounds. Its end was silent: a host cannot tell "a retry is coming" from
  "none is", so `failed` and `due` answered as if one were. An open, bound
  lake now asks, at most once every `limits.embed_retry_max_ms`, for as long
  as a text stays failed, and an unavailable backend is asked for that long by
  every such lake. Held by `EMBED_RETRY_UNBOUNDED` (in place of
  `EMBED_RETRY_BOUNDED`), `EMBED_RETRY_OUTLIVES_LEASE` and
  `EMBED_RETRY_ENDS_WITH_ITS_TEXTS`.
- Amended 2026-12-26 (lakelands#2351): this holds for a caller who leaves
  too. The write and the hand-over of its sweep run in a task of their own,
  which the caller awaits (`Doors::detached`), so a declaration in force has
  its sweep made wherever its caller stopped waiting. Until then the lake
  took the sweep over only once the caller had read the write's answer: a
  caller gone between the two left a declaration in force whose vectors
  waited for the next write that owed a call. `reject` and `enact` go the
  same way; what they answer, and when, is unchanged. Held by
  `EMBED_CALLER_LEFT`.
- Amended 2026-12-29 (lakelands#2367): the same holds for a record write,
  through the doors `upsert`, `retire`, `link` and `unlink`, alone or
  several queued as one entry. What follows the append, the hand-over of
  the calls the write made due and the index build a setting asked for,
  runs in a task the caller awaits (`Doors::alone`, `Doors::records`), so a
  stored record gets its embedding, and a stored setting its index,
  wherever the caller stopped waiting. A setting whose build fails is still
  answered with that failure, and the lake makes what the write owed.
  What a caller who stays is answered, and when, is unchanged. Held by
  `RECORD_CALLER_LEFT` and `SETTING_CALLER_LEFT`. Such a task, that of
  `Doors::detached` and of `accept_many` included, holds the lake and not
  its lease while it waits for a backend or a build: the lease lives while
  the caller holds the store or a door of it. A lake let go meanwhile opens
  again at once, and the embeddings, backings and builds the task left stay
  owed for that open. An executor's answer is owed to no open, so a write
  that hands an external verb out keeps the lease from its append until the
  answer is recorded: a lake let go during it opens again once the call has
  ended.
