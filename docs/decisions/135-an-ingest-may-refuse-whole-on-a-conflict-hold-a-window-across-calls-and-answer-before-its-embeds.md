# 135 — An ingest may refuse whole on a conflict, hold a window across calls, and answer before its embeds

## What is decided

**Accepted** on lakelands#2201 (proposed 2026-12-16, in the epic
lakelands#2203; accepted as written by the operator on 2026-12-16, with
both choices of "Settled at acceptance" taken as written: two
configurable `Limits` members, 0 turning the window off, and the REST
names `window` and `window_end`).
It decides three options of `IngestOpts` together, because they meet in
the same place, the ingest's windows: lakelands#2197 (a version conflict
refuses a quarantining ingest whole), lakelands#2201 (several calls land
as one window) and lakelands#1845 (an ingest answers before its computed
fields). It extends 125, 016, 085 and 022, and names what 008's one
writer per lake does under a window held open.
Built in 0.42.0 (lakelands#2241, lakelands#2258, lakelands#2276).

None of the three adds a method to `LakeStore` or to an engine trait;
the seam stays at 116. None moves the log format: what a held window
stages lives in the store's memory, and what lands is one ordinary
append. On the wire every new member of `IngestOpts` and `Limits` is
additive, with a serde default, and no existing member changes meaning.
In Rust and in WIT it is not additive: the break is named under
**The Rust and WIT break** below.

At acceptance 016, 085 and 022 each gained a line under "How it came
to be" naming this record and its issue, as 016 recorded its
commit-window extension (lakelands#1496); 125 gained a section with
that line.

The host's case: a release of a product catalog arrives in groups,
several ingest calls long. It must land whole or not at all; a record
whose expected version is stale means the release was built on an old
read and must not land; a record that is merely malformed may wait in
quarantine; and a release that carries text with embeddings should not
hold its caller until every vector is made.

### The shapes

Three members are added to `IngestOpts` (`crates/lakelands-api/src/write.rs`),
after `all_or_nothing`:

```rust
pub struct IngestOpts {
    // … the members of today, unchanged …

    /// A version conflict refuses the whole call, quarantine or not.
    /// The call is one window, bounded as `all_or_nothing` is (125).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conflicts_refuse_whole: bool,

    /// The call stages into, or ends, a window held across calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<IngestWindow>,

    /// The call answers at each window's append; computed fields the
    /// window's records feed are filled after it (022).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub defer_computed_fields: bool,
}

/// A window an ingest holds across calls, named by its caller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IngestWindow {
    /// The caller's name for the window, in the form of a delivery id.
    pub id: WindowId,
    /// What this call does with it.
    #[serde(default)]
    pub end: WindowEnd,
}

/// A held window's name: not empty, no NUL, not `d` and digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WindowId(pub String);

/// What a call naming a held window does with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowEnd {
    /// Begin the window and stage this call's records in it.
    Open,
    /// Stage this call's records in the window.
    #[default]
    Hold,
    /// Judge the window with this call's records and append it once.
    Commit,
    /// Drop the window; nothing of it is written.
    Abandon,
}
```

Two members are added to `Limits` (`crates/lakelands-api/src/location.rs`),
after `commit_window_max`, and to WIT's `limits` record as
`held-window-records` and `held-window-secs`:

```rust
    /// The most records the lake's held ingest windows stage together,
    /// each window open counted as at least one. Past it the call is
    /// refused `ingest_window_over` and its window dropped, or not
    /// opened. 0 turns held windows off.
    pub held_window_records: u32, // default 65 536
    /// How long a held window may stay idle before it is dropped.
    pub held_window_secs: u32, // default 600
```

`Limits` already carries `#[serde(default)]` on the struct, so a
location written before this record reads with the defaults.

`IngestOpts` in WIT (`record ingest-opts`) gains nothing this round, as
`whole_records` and `all_or_nothing` did not: these are a host's write
door options, carried by Rust and by REST. The WIT drift test's
exhaustive `IngestOpts { .. }` literal names the three new members.

Four cases are added to `Case`, snake_case on the wire:

| Case | Message |
|---|---|
| `IngestWindowOpen` | a window by this name is held already; open another name, or commit or abandon it |
| `IngestWindowUnknown` | no window by this name is held for this caller: it was never opened, was committed, abandoned, dropped by a refusal, expired, or the lake was reopened or lost its lease; nothing more of it is written by this call |
| `IngestWindowMismatch { option: String }` | a call naming a held window carries the options it was opened with; `{option}` differs, and the window is dropped |
| `IngestWindowOver { max: u32 }` | the lake's held windows hold at most `{max}` units together: one unit for each staged record, and at least one for each open window; this window is dropped and nothing of it is written |

`conflicts_refuse_whole` and `defer_computed_fields` need no case of
their own: the first answers `conflict` and 125's `all_or_nothing_over`,
the second answers nothing new.

**The Rust and WIT break.** None of these is a deprecation, so the
window of
`docs/decisions/056-the-host-surface-changes-by-one-release-of-deprecation.md`
does not apply; the release notes name each break. None needs a line in
`scripts/release/surface-accepted`: the surface gate counts the Rust
ones as additions, though a host may have to change for them, and does
not read the WIT.

- `IngestOpts` derives `Default` but is not `non_exhaustive`: a struct
  literal that names every member, without `..Default::default()`,
  breaks when the three members are added (the WIT drift test's literal
  is one).
- `Limits` is an exhaustive pub struct: a literal or a pattern without
  `..` breaks when its two members are added.
- `Case` is an exhaustive pub enum: a `match` without a wildcard breaks
  when its four variants are added.
- WIT's `record limits` in the package `lakelands:data` gains
  `held-window-records` and `held-window-secs`: a component built
  against the package must be built again. This is a contract change,
  not an addition.

These are the breaks lakelands#1601 (`line`) and lakelands#1512
(`quarantined`) made, plus the WIT record.

### `conflicts_refuse_whole`: a conflict is not quarantined

Under 085, `quarantine_refused` keeps every refused record apart except
gate failures and an unavailable or unbound engine, and a version
`conflict` is quarantined like any other refusal. That is right for a
redelivery, wrong for a release: a stale expected version says the
release was built on a read that no longer holds, and landing the rest
of it is landing a release nobody built.

With `conflicts_refuse_whole`:

- **The call is one window**, exactly as under `all_or_nothing` (125):
  bounded by its `commit_window` or else `limits.commit_window_max`, the
  2 ms window deadline off, and refused `all_or_nothing_over { max }`
  with `from` 0 past the bound, nothing written.
- **Every version compare is made before the call is refused for
  anything else.** The judge walks the whole window. A record with an
  `expected_version` whose type and target resolve has its version
  compared against its target even when its content is refused
  (`PatchEmpty`, a check failed, a field it may not write): the compare
  is `writes::cas(expected, target.own())`, made before the record is
  quarantined.
- **A conflict refuses the whole call.** It escapes quarantine as a gate
  failure does. The conflict named is the first by stream index;
  `index` is its index in the call, `from` is 0. Nothing is written,
  nothing is quarantined.
- **The other refusals keep their door.** With `quarantine_refused`, a
  content refusal in a call with no conflict is quarantined and the
  rest lands. Without it, under `all_or_nothing`, the first content
  refusal is remembered and the judge goes on comparing versions; a
  conflict anywhere in the window is named in its place.
- **A held duplicate is still answered held** before its version is
  compared (125): an unchanged record carries no claim on a version.
- **Combining with `quarantine_refused` is the point**, and is not
  refused, unlike `all_or_nothing` with it (`all_or_nothing_quarantine`,
  125). `all_or_nothing` with `conflicts_refuse_whole` is accepted and
  means `all_or_nothing`: there every refusal refuses whole already,
  and the conflict is preferred in the naming.

Without the flag nothing changes.

### `window`: several calls land as one window

A held window is staged in the lake's memory, judged once and appended
once. It is a third kind of window beside the store's own (016) and
125's one-window call, and it is the only one that outlives a call.

**What each call does.**

- **`Open`** begins the window under its id and stages the call's
  records. An id already held for this caller is refused
  `ingest_window_open`; the held window is kept and nothing is staged.
- **`Hold`** stages the call's records. They are read whole and
  counted, and checked only for their form (the line, the source, the
  delivery id); their content is judged at the commit. The answer is a
  stream that ends with no `Committed`: nothing was written.
- **`Commit`** stages the call's own records last, then takes the
  writer, judges every staged record in the order staged as one window,
  appends it once and drops the window. It answers one `Committed`, its
  `records`, `duplicates`, `quarantined` and `held` indexed across the
  window: the first call's records first, from 0. A refusal names that
  index with `from` 0, and the window is dropped.
  A host whose `Commit` answer was lost and that retries it is refused
  `ingest_window_unknown`: the window may have landed or not. It
  recovers by delivering the release again, in a new window; that is
  idempotent by content, since a record that landed is answered held
  as a duplicate (125) and lands nothing twice.
- **`Abandon`** drops the window and answers an empty stream.
  Abandoning a window not held answers the same empty stream,
  whatever its options or context: a host that retries an abandon is
  never refused. An abandon carries no records. One whose stream holds
  a record is refused `ingest_window_mismatch { option: "records" }`:
  none of its records is read further or staged, and the window is
  dropped as the abandon asked.

**How a window is judged at its commit.** As one window under one
writer, so every expected version is compared at the same position.

- Without `quarantine_refused` it is `all_or_nothing`: any refusal
  refuses the window, and with `conflicts_refuse_whole` a conflict is
  preferred in the naming.
- With `quarantine_refused` and `conflicts_refuse_whole`, a conflict
  refuses the window and every other refusal is quarantined: the host's
  release case.
- With `quarantine_refused` alone, every refusal is quarantined, and the
  rest lands at one position.

**A caller is judged at every call, and an open window costs the
bound.** The ingest grant is judged at every call that names a window,
by the one check an ingest call without a window makes: an `Open`, a
`Hold` or a `Commit` by a principal without it is refused as not
granted before anything is staged. An `Abandon` needs no grant, since
it only lets go of what was held: it ends the window and answers
empty. Each record an `Open` or a `Hold` stages is judged as it is
staged by the rights of its type its `Commit` judges, whether the
caller may write any record of that type at all, and answered there as
its `Commit` would answer it: a type its grants keep from it, by a
type grant or by the lake's default, is refused as not granted naming
the type; a type whose `writes_only` pairs cannot be applied to it is
refused invalid, `writes_only_unappliable` naming the type; and a type
it is shown but may write no record of is refused as not granted. A
type the lake does not have, or one secret from the caller, is left to
the `Commit`, which answers it as not there. A refused `Open` holds
nothing, and a refused later call drops its window, as any refusal
does, so a caller found without the right keeps nothing held. The
content of the records, and which of them the grant's field pairs
admit, are still judged at the `Commit` alone, under the writer. And a
held window costs `limits.held_window_records` one unit for each
record it stages and never less than one, from its `Open` until it is
committed, abandoned, dropped or expired: an `Open` past the bound is
refused `ingest_window_over { max }` and holds nothing. So what a
caller may hold before the store has judged it is only what its grants
allow, in a bounded number of windows; windows opened and left empty
fill the bound as staged records do.

**Options that refuse together refuse at `Open`.** Every call's
options are checked before anything is staged, so a window opened with
both `all_or_nothing` and `quarantine_refused` is refused
`all_or_nothing_quarantine` (125) at its `Open`, and no window is
held.

**The window's options are its opening call's.** A later call carries
the same `delivery`, `sealed_apart`, `quarantine_refused`,
`whole_records`, `all_or_nothing`, `conflicts_refuse_whole` and
`defer_computed_fields`, and the same source; one that differs is
refused `ingest_window_mismatch`, naming the first member that differs.
A call naming a window may not set `commit_window` (the window is its
own bound) or `run` (a run re-judges quarantine of the store's, inside
one call, 085); either is refused `ingest_window_mismatch` naming it.

**Who holds it.** A window is keyed by the lake, the caller's
`Principal` and the id. Another principal naming the same id finds no
window and is refused `ingest_window_unknown`; it learns nothing of
whether one is held.

**A refused call ends its window.** Any refusal of a call naming a held
window, other than `ingest_window_open` and `ingest_window_unknown`,
drops it, so a window is never left half staged after a refusal the
host has to read. The host opens again.

**A repeated `Hold`** stages its records again. At the commit, a record
identical to one staged before it in the window is judged a duplicate
and held, as one call delivering a record twice is today.

**The bounds.**

- `limits.held_window_records` (65 536, sixteen times
  `commit_window_max`) bounds the records staged across all the lake's
  held windows, each window counted as at least one. A call that
  would pass it is refused `ingest_window_over { max }` and its own
  window dropped; other windows are kept. The case's message counts
  open windows as well as staged records.
- `limits.held_window_secs` (600) drops a window whose last call is
  older. The sweep is lazy: made at every call that names a window,
  before that call's staging is counted against `held_window_records`,
  and at no other time; no task of the lake's is started for it. An
  expired window therefore keeps its memory until some call naming a
  window sweeps it, but it never causes another window's
  `ingest_window_over`.
- `held_window_records` 0 turns held windows off: every call naming one
  is refused `ingest_window_over { max: 0 }`.

**One writer per lake (008), under a window held open.**

- **Other writers** are not blocked while a window stages: staging
  takes no writer. The commit holds the writer for its judge and its
  one append, as an `all_or_nothing` call does today, for a window up
  to `held_window_records` long.
- **Readers**, the window's own caller included, see nothing of the
  window before its commit, and all of it at one position after. Every
  expected version is compared at the commit's position, never at the
  staging calls'.
- **A crash** loses what was staged: nothing of it had landed. The
  next call naming the window is refused `ingest_window_unknown`, and
  the host starts again with `Open`. No recovery reads the log for it.
- **A lease loss** drops every held window of the lake, where the
  writer is marked lost (`Lake::unleased`); a window never crosses a
  fence. The next call naming one is refused `ingest_window_unknown`.
  A lease lost during the commit's append is refused by the engine's
  fence, as any append is, and the window is dropped.
- **A window nobody commits** expires after `held_window_secs` idle. It
  counts against `held_window_records` until then, and its memory is
  freed when the next call naming a window sweeps it. A lake that is
  closed or reopened holds none.

**The tension with 016.** 016 bounds a window by
`limits.commit_window_max` because a window is held in memory whole
while it is decided, and a crash check on open reads the last append
whole. A committed held window is one append past that bound. The new
limit is where the operator weighs the same two costs: the memory of
the staged and judged window, and the length of the open's crash
check after a crash right behind such an append. A lake that will not
pay them sets `held_window_records` to `commit_window_max`, or 0.

### `defer_computed_fields`: an ingest answers before its embeds

022 lets a record write answer before its computed fields with
`WriteOpts::defer_computed_fields`. An ingest carries no such option,
so a delivered ingest of text waits for every embedding of every
window before its answer.

With `IngestOpts::defer_computed_fields` each window answers at its
append: the filling of the computed fields its records feed is handed
to a task of the lake's own, as a deferred write's is, instead of
being awaited. Its `Committed.position` is the append's; the fields
are filled after it, and read there with no value and no error until
they are. Ingest calls no external verb, so nothing waits on one.
Without the flag nothing changes. With a held window it applies to
the commit's one append.

### Every door

- **Rust:** the members above.
- **REST** (`POST …/ingest`): the flag `?conflicts_refuse_whole`;
  `?window=<id>` with `?window_end=open|hold|commit|abandon` (`hold`
  when absent). The flag and text kinds the route reads today carry
  them. `defer_computed_fields` stays in-process, as 022 has it for a
  write ("the network doors do not carry it"); a network door for it is
  a later decision of its own, not this record's.
- **WIT and the MCP tools:** none, as for `all_or_nothing`. The catalog
  gains no name and no parameter: an ingest is a host's write door,
  not an agent's.
- **The door checks** gain one walk each for a held window and a
  conflict refusing whole, beside 125's walk.

### Settled at acceptance

Two choices in this record were a product's, not the store's; the
operator settled them with its acceptance:

- **The WIT break.** Taken as written: `held_window_records` and
  `held_window_secs` are two configurable `Limits` members, 0 turns the
  window off, and the WIT `record limits` changes.
- **The names and the semantics on the host's door.** Taken as written:
  REST `window` and `window_end`, an explicit `Open`, a refusal that
  drops the window, and a window keyed by its principal.

### The build, cut into issues

The leader files these issues. Each lists its acceptance and the paths
it owns.

**A. `defer_computed_fields` on an ingest.**
- Acceptance:
  - With a slow embedder, a deferred ingest answers at its append, the
    `vec` there holding no value and no error, and filled after.
  - Without the flag, an ingest answers after its embeds, as today.
- Owns: `crates/lakelands-api/src/write.rs` (the member),
  `crates/lakelands-store/src/ingest.rs` (`run`, the settle),
  `crates/lakelands-conformance/src/checks/embeddings.rs`.

**B. `conflicts_refuse_whole`.**
- Acceptance:
  - With `quarantine_refused`, a conflict refuses the call whole,
    nothing written and nothing quarantined; with no conflict, content
    refusals are quarantined and the rest lands.
  - A content-refused record whose version is stale is named a
    conflict, not quarantined.
  - The first conflict by index is named, with `from` 0.
  - Past the bound, `all_or_nothing_over`.
  - A held duplicate with a stale version is held, not a conflict.
- Owns: `crates/lakelands-api/src/write.rs` (the member),
  `crates/lakelands-store/src/ingest.rs` (`judge`, `step`),
  `crates/lakelands-store/src/doors.rs` (`ingest_opts`),
  `crates/lakelands-server/src/rest.rs`,
  `crates/lakelands-conformance/src/checks/ingest_condition.rs`.

**C. The held window.**
- Acceptance: every check of the window listed below is green on every
  engine; a lost lease drops the lake's windows; an idle window
  expires; the four cases have samples and `docs/refusals.md` rows.
- Owns: `crates/lakelands-api/src/write.rs` (the types),
  `crates/lakelands-api/src/location.rs` and `settings.rs` (the limits),
  `crates/lakelands-api/src/error/case.rs` and `case/samples.json`,
  `wit/types.wit` (`limits`), `crates/lakelands-api/tests/wit.rs`,
  `crates/lakelands-store/src/ingest.rs` and a new
  `crates/lakelands-store/src/ingest/held.rs` (the staging),
  `crates/lakelands-store/src/lake.rs` (the map, `unleased`),
  `crates/lakelands-store/src/doors.rs`,
  `crates/lakelands-server/src/rest.rs`,
  `crates/lakelands-conformance/src/checks/ingest_window.rs`,
  `docs/refusals.md`, `docs/hosting.md`. The breaks named above
  (`constructible_struct_adds_field` for `IngestOpts` and `Limits`,
  `enum_variant_added` for `Case`) need no line in
  `scripts/release/surface-accepted`.

**D. The door walks and the budget row.**
- Acceptance: the two door walks pass on REST; the budget row, if a
  raise is needed, is recorded under 047.
- Owns: `crates/lakelands-door-checks/src/walks.rs` and `checks.rs`,
  `docs/budgets.md`, `scripts/gates/core-size.sh`.

### The conformance checks

In `ingest_condition.rs` (B):

- `CONFLICT_REFUSES_WHOLE = a_conflict_refuses_a_quarantining_ingest_whole_and_writes_none_of_it`
- `CONFLICT_BEFORE_CONTENT = a_stale_version_is_named_before_the_content_refusal_of_its_record`
- `CONFLICT_FIRST_NAMED = the_first_conflict_of_an_ingest_refusing_whole_is_named_from_its_start`
- `CONFLICT_WHOLE_BOUNDED = an_ingest_refusing_whole_on_a_conflict_holds_at_most_one_window`
- `CONFLICT_HELD_DUPLICATE = a_held_duplicate_is_not_a_conflict_of_an_ingest_refusing_whole`
- `CONFLICT_QUARANTINES_THE_REST = an_ingest_refusing_whole_on_a_conflict_quarantines_its_other_refusals`

In `ingest_window.rs` (C), new:

- `WINDOW_LANDS_ONCE = a_held_window_lands_at_one_position_on_its_commit`
- `WINDOW_UNSEEN = a_held_window_is_read_by_nobody_before_its_commit`
- `WINDOW_REFUSED_WHOLE = a_refusal_at_a_windows_commit_writes_none_of_it_and_names_its_index_across_calls`
- `WINDOW_CONFLICT = a_conflict_at_commit_refuses_a_quarantining_window_whole`
- `WINDOW_ABANDONED = an_abandoned_window_writes_nothing_and_abandoning_again_answers_empty`
- `WINDOW_UNKNOWN = a_call_naming_a_window_never_opened_is_refused_unknown`
- `WINDOW_OPEN_TWICE = opening_a_held_window_again_is_refused_and_keeps_it`
- `WINDOW_MISMATCH = a_call_whose_options_differ_from_its_windows_opening_is_refused_and_drops_it`
- `WINDOW_OVER = a_window_past_the_lakes_held_records_is_refused_and_dropped`
- `WINDOW_OPENINGS_COUNTED = empty_windows_fill_the_lakes_held_records`
- `WINDOW_OPEN_GRANTED = a_caller_that_may_not_ingest_opens_no_window`
- `WINDOW_STAGE_GRANTED = a_call_whose_caller_may_no_longer_ingest_drops_its_window`
- `WINDOW_STAGE_TYPE_GRANTED = a_record_of_a_type_its_caller_may_write_none_of_drops_its_window`
- `WINDOW_OTHER_PRINCIPAL = a_window_is_unknown_to_another_principal`
- `WINDOW_REOPENED = a_window_held_when_its_lake_is_reopened_is_unknown`

In `embeddings.rs` (A), beside `EMBED_DEFERRED`:

- `INGEST_DEFERRED = an_ingest_that_defers_its_computed_fields_answers_before_them`

The store's unit tests (C), in `crates/lakelands-store/src/lake/tests.rs`:
`a_lost_lease_drops_the_lakes_held_windows`, `an_idle_window_expires`.

The door walks (D): `a_held_window_lands_whole_on_its_commit`,
`a_conflict_refuses_a_quarantining_ingest_whole`.

### What it costs, a first reckoning

Each part is sized against shipped work of like kind. The like-builds
were measured as the net Rust lines of each merge over its first parent,
under the core crates' paths. Conformance, `tests.rs` and `tests/` count
as specification.

| Part | Like-build measured | Like: product / spec | This part: product / spec |
|---|---|---:|---:|
| A. defer on an ingest | `defer_computed_fields` on a write (lakelands#1576) | +34 / +317 | +25 / +110 |
| B. conflicts refuse whole | an ingest names expected versions, writes all or nothing (lakelands#2003) | +73 / +216 | +80 / +260 |
| C. held window | a delivery per record (lakelands#1532); an ingest refusal names its record (lakelands#1053) | +124 / +346; +117 / +130 | +260 / +480 |
| D. door walks | — | — | 0 / 0 |
| **Sum** | | | **≈ +365 / ≈ +850** |

Parts A and B, built together (lakelands#1845, lakelands#2197), measured
+342 specification (223 990 → 224 332 on the merged head) and +47 product
(127 288 → 127 335): the sizing of part B above held for the product, whose
ratchet base rose by the measure, and ran over for the specification; the
budget rows record both.

Part C, built by lakelands#2201, measured +302 product (127 538 →
127 840) and +479 specification (224 816 → 225 295): inside its sizing
with the margin below for the product, and under it for the
specification. Its additions to the host surface need no line in
`scripts/release/surface-accepted`, which lists only what is not an
addition.

With a margin of ×1.35 for a first reckoning's overrun, the build lands
somewhere between **+365 and +495 product** and **+850 and +1 150
specification**.

The gate at `9327f281` measures:

| | Count | Ceiling | Room |
|---|---:|---:|---:|
| Product | 126 419 | 127 000 | 581 |
| Specification | 221 595 | 222 000 | 405 |

The product budget holds the build. The specification budget does not.
Under 047, cuts come first, and the raise is sized at the build from
measured lines, not from this table. If the cuts pay nothing, the raise
this table predicts is about **222 000 → 223 000** specification,
recorded by issue D. The room is measured against the product base of
127 000 on develop at the time of writing (the 0.41 round's raise; the
specification base there is 222 500), and the build re-measures against
the bases it finds before issue D sizes any raise. The decisive reason
it would cite: a release that must land whole across calls needs the
judge and the writer to see it as one window, and nothing outside the
core can give it.

The cfg-feature budget is untouched. The seam stays at 116. The log
format does not move.

## Why

- **A conflict is about the release, a content refusal about a
  record.** A malformed record may wait in quarantine while the rest
  lands; a stale version means the whole release was built on a read
  that no longer holds. One flag tells them apart without a second
  quarantine.
- **Every compare at one position.** Comparing versions under one
  writer at the commit is what makes a held window's expected versions
  mean anything: a version compared at a staging call could be stale by
  the commit.
- **Memory, not the log, until the commit.** Staging in the store's
  memory needs no seam method, no log form and no recovery: what a
  crash or a lease loss takes was never written, and the host already
  knows how to redeliver.
- **Explicit open.** A window begins only when a call says `Open`, so a
  host that crashed between two groups and resumes with `Hold` is
  refused, never committing half a release under a window that began
  again silently.
- **A refusal ends the window.** A host reads one refusal and starts
  over; it never has to reason about which staged groups survived it.
- **Defer is the write door's, on the host's door.** 022 already says
  what an answer before its computed fields reads like; the ingest
  takes it over, with the same task of the lake's.

Rejected:

- **An engine transaction held across calls.** It would need begin and
  commit methods on the engine seam, which is at its budget of 116, and
  it would hold the writer, and so every other writer of the lake, for
  as long as the host takes between its calls.
- **Append each group, mark it provisional, confirm or cancel later.**
  It needs a log form for the mark and the confirmation, and readers
  that skip provisional appends: a format step, and every reader
  changed.
- **Compensating deletes after a failed release.** Readers would see the
  half release and then its removal, and an erased value cannot be put
  back.
- **The host loops over `all_or_nothing` calls.** Each call is whole on
  its own; a refusal of the third leaves the first two landed.
- **A window opened implicitly by its first `Hold`.** After a crash, the
  host's next `Hold` would begin a new window and its `Commit` land half
  a release.
- **One large `commit_window` on one call.** It caps at
  `commit_window_max` and needs the whole release in one request, which
  the host's sources do not give it.

## What it is not

- **Not a transaction.** Nothing is locked while a window stages, and
  other writers carry on. The window is judged against the lake as it
  stands at the commit.
- **Not durable before its commit.** A crash, a lease loss, a reopen or
  an idle expiry drops it, and the host starts again.
- **Not shared.** A window is one principal's; it is not a channel
  between callers.
- **Not across lakes.** A window lands in the lake it was opened on.
- **Not a new tool or a new query language.** The catalog gains no name
  and no parameter.
- **Not a log form.** What lands is one ordinary append.
- **Not a change to a call that sets none of the three.** Every
  existing option keeps its meaning.
