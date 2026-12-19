# 133 — A type may declare fields no two records in force share, and a write may address a record by them

## What is decided

**Accepted** on lakelands#2180 (proposed 2026-12-15, in the epic
lakelands#2178; accepted as written by the operator on 2026-12-16, for
the epic lakelands#2203). 0.41.0 carries this record only. The build
is cut into issues at the end of this record (lakelands#2202) and lands
in 0.42.0, because it moves the log format and 0.41.0 keeps its one
format step (30, lakelands#2175).

A host that takes records in from a source often knows them by a natural
identifier: an e-mail address, a tax number, an order number of the
upstream system. Today it has two ways to keep one record per such
identifier, and both are poor:

- **It makes the identifier the key.** The key then holds the
  identifier, and a key that holds personal data cannot be forgotten
  without rekeying the record and every reference to it. Record
  `docs/decisions/058-a-source-may-be-forgotten.md` advises a
  surrogate key for such a type.
- **It looks the identifier up before every write.** The look-up and the
  write are two calls, so two writers can both find nothing and both
  create. The lake's one writer
  (`docs/decisions/008-one-writer-per-lake.md`) could close that gap,
  but only if the check is made inside the write.

This record lets the type declare the identifier as a uniqueness, and
lets a write address a record by it. The lake checks the uniqueness in
the write itself, and a write that addresses by it updates the record
that holds the value or creates a new one under a key the host gives.

### A uniqueness is a named list of fields, declared on the type

`TypeDecl` gains one member, `unique`: a list of uniquenesses, each with
a name and a list of fields. A single field is a list of one. In JSON:

```json
"unique": [
  { "name": "by_email", "fields": ["email"] },
  { "name": "by_tax",   "fields": ["country", "tax_id"] }
]
```

In `lakelands-api` (`crates/lakelands-api/src/ontology.rs`), after
`constraints`:

```rust
/// Sets of fields whose values no two records in force share.
#[serde(default, skip_serializing_if = "Vec::is_empty")]
pub unique: Vec<UniqueDecl>,

/// Fields whose values, taken together, no two records of the type in
/// force share.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UniqueDecl {
    /// The uniqueness's name, distinct from the type's constraints.
    pub name: ConstraintName,
    /// The fields, in the order the address names their values.
    pub fields: Vec<FieldName>,
}
```

In WIT (`wit/types.wit`), `type-decl` gains a member after
`constraints: list<constraint-decl>,`, and a record follows
`constraint-decl`:

```wit
        /// Sets of fields whose values no two records in force share.
        unique: list<unique-decl>,

    /// Fields whose values, taken together, no two records of the type
    /// in force share.
    record unique-decl {
        name: constraint-name,
        fields: list<field-name>,
    }
```

The drift test in `wit.rs` gets a fixture that sets `unique` non-empty,
so that the two shapes cannot drift apart unseen.

The bundle format carries the member too: a type document states `unique`
as a mapping from the uniqueness's name to a field or a list of fields, and
the bundle is refused by the same check as the declare door's.

The name shares the namespace of the type's constraints, so it is a
`ConstraintName`. One name means one rule in a refusal, whether it was a
constraint, a set rule or a uniqueness.

### The declaration is refused where the index could not carry it

A declaration with a `unique` member is refused as invalid, the way 059
refuses a broken constraint
(`docs/decisions/059-a-type-declares-its-constraints.md`), if a
uniqueness:

- **has no fields, or names a field twice;**
- **names a field the type does not declare, or a field that is not
  stored:** a computed field, or a field derived from others;
- **names a field whose kind cannot make a key part:** the kinds are
  those `key_component` takes (text, reference, decimal, number,
  boolean, date_time, date). A list, an object, a vector or a blob is
  refused.
- **is made only of boolean, date and date_time fields.** The exact-text
  index narrows a write's look-up only through a text, reference,
  number or decimal field. A uniqueness without one would make every
  write scan the type.
- **names a reference to a borrowed type.** The value is the lender's
  key, and the lender may rekey it; this round does not judge across
  lakes.
- **shares its name with another uniqueness or a constraint of the
  type.**

A borrowed type declares no `unique`. Its declaration is its name, its
lender and its key's shape
(`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`),
and the lender's own uniquenesses hold in the lender.

### The declaration moves the log format one step: 31, in the round after

`TypeDecl` is `deny_unknown_fields`, so a reader of format 30 refuses a
declaration that carries `unique`. The member is therefore a format
step, as 124's `over` was
(`124 § The declaration moves the log format one step`). Format 30 is
lakelands#2175's, in 0.41.0. This step is **format 31**, in the release
that ships the build.

A reader refuses `unique` on an event of an earlier format as damage.
Lakes of formats 23 to 30 are read, and are carried up to 31 by a
writer's open. The release carries the format-31 vectors, keeps the
format-30 vectors, and adds a kept lake of format 30 under
`docs/log-format/lakes/`.

Nothing else moves the format. The index is not in the log, the address
of a write is not in the log, and a refusal appends nothing.

### Values are compared in one canonical form per field

Two records share a uniqueness when every field of it holds a value in
both, and the values are equal field by field:

- **text and reference:** equal as exact strings. Nothing is folded:
  case, whitespace and Unicode normal form are the host's to settle
  before it writes, because a fold the lake chose would be wrong for
  some identifier.
- **decimal:** equal in canonical decimal form, so `12450.00` and
  `12450` are one value. The tree already has this form, as a private
  function `canonical` in `crates/lakelands-core/src/borrow.rs`. The
  build moves it to `lakelands_api::canonical`, so that the judge and
  the borrow read one rule. A comparison by the stored JSON alone would
  keep the two strings apart.
- **number, boolean, date, date_time:** equal as the key rule compares
  them. A date_time is already held in one form.

A field that is absent, null or erased holds no claim. A record with
such a field shares the uniqueness with nobody, and any number of
records may lack the value.

### It is checked inside the write, against the records in force

A uniqueness is judged in the lake's one writer, at the end of the
caller's unit and before the append, where 124 judges a set rule. A
write is judged only when it brings a record into force (creates or
revives it), or moves a field of one of the type's uniquenesses on a
record in force.

For each such record and uniqueness, the judge reads the type's head
once: a `Scan` whose filter is the conjunction `field = value` over the
uniqueness's fields and "not retired", with a small limit. The unit's
own pending writes are laid over the scan as `set_of` lays them
(`crates/lakelands-store/src/writes/sets.rs`). The exact canonical
comparison follows in the store, so an engine's comparison of stored
values never decides alone.

The judge passes when the only record in force holding the values is
the record written. Within one unit, the final state is judged, not the
steps. Two records that swap their values in one unit pass. Two records
in one unit that end up claiming one value are refused.

A write that would make a second holder is refused with its own case:

```text
unique_held { unique, type, key, holder: Option<RecordKey>, unshown: bool }
```

- `unique` names the uniqueness, `type` and `key` the record written.
- `holder` names the record in force that holds the values, if the
  caller may read it. If the caller may not, `holder` is absent and
  `unshown` is true, as `purge_strands` tells the unseen apart (131).
- **An unshown holder still tells something.** A caller who may not read
  the field learns that some record in force holds the values it chose.
  This is the sight rule of 131 as it stands, which also lets a caller
  learn that an unseen record exists; the refusal reveals no key and no
  value beyond the caller's own.
- **The value is never named.** It is the caller's own, and naming it
  would turn the refusal into a read of a field the caller may not see.

The case travels every door as 124's refusal does
(`124 § The refusal names the rule, the type and the parent, never a value`):

- `accept_many` wraps it in `Error::Accepting`;
- an ingest refused whole answers it;
- REST answers it with `constraint_broken`'s status and its own body,
  and the client maps it back;
- MCP gives it as a tool error.

Each door gets its row in `docs/refusals.md`. The acts of 065 and 115
never refuse; they free values and do not claim them.

At ingest, a record refused as `unique_held` is a refusal by a rule of
the record. It may be quarantined under
`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`
and run again once the holder has let the value go.

### A type that already holds duplicates is refused the declaration

When a declaration adds a uniqueness, or makes one stricter (it drops a
field from the list, or changes a field's kind), the declaration walks
the type's records in force once. This is the walk 059 makes for a new
constraint. If two records share the values, the declaration is refused:

```text
unique_left_broken { unique, type, records: u64, pairs: Vec<(RecordKey, RecordKey)>, unshown: bool }
```

- `records` counts the records in force that share a value with another.
- `pairs` names the first sixteen pairs in key order, under the same
  sight rule as `holder`. `unshown` says that pairs were left out
  because the caller may not read them.
- No value is named.

A proposal that adds a uniqueness is walked when it is accepted, not
when it is proposed, because the records may change in between.

The rest of the migration:

- **A rename of a field** carries the new name into the uniqueness.
- **Dropping a field** that a uniqueness names is refused until the
  uniqueness is dropped or changed.
- **Adding a field** to a uniqueness makes it looser, so nothing is
  walked.
- **Dropping a uniqueness** walks nothing and frees every value.

### The index is the exact-text index, a projection, and costs no seam method

The fields of every uniqueness join the type's set of looked-up fields
(`looked_up` in `crates/lakelands-core/src/engines.rs`). This extends
`docs/decisions/057-an-exact-text-index-is-kept-where-it-is-looked-up.md`
and `docs/decisions/097-a-read-in-a-window-walks-its-window.md`: today a
declaration admits only text and reference fields into the set, and a
number or decimal field comes in only through the `lookup_index.<type>`
setting. A uniqueness admits a number or decimal field too, because the
type asked for it.

A type whose key is a single text field keeps no rows for that field:
`text_key` makes the value the key itself, and `looked_up` leaves it out
of the set. A uniqueness over that field alone gets no rows either and
needs none. It says only what the key already says, since no two records
in force share a key, and the judge reads the head at that key.

The rows are filled as 057 fills them, once, at the commit that puts the
declaration. They live in the projection only, so the uniqueness has no
durable state of its own:

- **A rebuilt projection rebuilds them** from the log.
- **A value is freed when its record leaves force.** A retire, a
  remove, a purge or a take-back
  (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`) frees it
  at once.
- **An erase frees it**, under
  `docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`,
  and so does a source forgotten under 058. A record revived afterwards
  is judged like any write that brings a record into force.

**No fingerprint reserves an erased value.** A hash of an e-mail address
or a tax number is still personal data, because the input can be
guessed and the hash checked. Keeping one to block the value's reuse
would undo the erasure 115 promises.

**A uniqueness holds over the records in force, not over history.** An
`as_of` read may show two records that held one value at different
times. That is the history of a value that was let go and claimed again,
not a broken rule.

**Seam width.** The width stands at 116 of 116, and no part of this
record needs a method:

- **The judge's read** is a `Scan` with `equal` over the head. Every
  engine answers it today, and the index makes it a point read.
- **The rows** are filled by the code that fills 057's rows already.
- **The pending overlay** is the store's own and never crosses an
  engine trait.
- **The refusals** are `Case`s, and a `Case` is not a method.

The build may batch one uniqueness's checks for many records into one
`Scan` with `equal_any`, where the fields are text or reference. That is
a choice inside the store, not a seam change.

### A write may address a record by a uniqueness and a candidate key

`WriteOpts` and `SourceRecord` each gain one member:

```rust
/// Address the record by this uniqueness's values in the patch: a
/// record in force that holds them is written; if none does, the
/// record is created under the key given.
#[serde(default, skip_serializing_if = "Option::is_none")]
pub by: Option<ConstraintName>,
```

The key the write carries is the **candidate**: the key a new record
gets. Lakelands mints no key. The host mints it, as it mints every key
of a type without key fields.

The addressed write resolves to one key inside the writer, before
anything else is judged:

- **The values come from the patch.** Every field of the uniqueness must
  be present in the patch and not null. Otherwise the write is refused
  as `address_incomplete { unique, type, field }`, naming the first
  field missing.
- **A match in force** is written under the holder's key. The candidate
  is dropped, and from there on the write is a write to the holder. The
  following are judged against the holder, unchanged:
  - `expected_version`, against the holder's version;
  - `key_disagrees`, where the type has key fields;
  - `insert_only`, so a record already held answers as held, per
    `125 § A record that is already held is answered as held, before its version is compared`;
  - every constraint, set rule and uniqueness.
- **No match** creates the record under the candidate. If a record in
  force already holds the candidate key, the write is refused as
  `candidate_held { unique, type, key }`, so that an address never
  overwrites a record it did not match. A retired record under the
  candidate is revived as an upsert to that key revives it today.

A write that takes no address — anything but a record write and an ingest
record — and still names `by` is refused as `by_on_unaddressed`, so that an
address is never silently dropped.

The write is judged on its resolved key, so the uniqueness check that
follows is the ordinary one. A patch that moves the uniqueness's own
fields to values another record holds is refused as `unique_held`.

**The answer names the resolved key.**

- `Outcome::Applied` gains `key: Option<RecordKey>`. It is set on an
  addressed write, to the key written: the holder's or the candidate.
- `Committed` gains `addressed: Vec<(u64, RecordKey)>`. It holds the
  line of each record of the window that matched a holder whose key is
  not its candidate, with the holder's key. A host that keeps a map from
  its own ids to keys reads it from there.

**At ingest**, each record resolves in window order, against the head
and the window's pending writes. A later record of the window that
addresses the same values finds the earlier one. The per-record
delivery of
`docs/decisions/087-an-ingest-may-carry-a-delivery-per-record-each-sealed-apart-under-a-key-of-its-own.md`
is unchanged; it seals under the resolved key.

**The ingest id is made from the resolved key**, not from the candidate.
`log::ingest_id` and `log::boxed_ingest_id`
(`crates/lakelands-core/src/log.rs`) take a record key already, and their
inputs do not change. What changes is the key their call sites in
`crates/lakelands-store/src/ingest.rs` pass them: today the record's own
`r.key`, after this record the key the address resolved to. A
redelivery that mints a fresh candidate therefore finds the holder and
answers as a duplicate, or as held, exactly as if it had carried the
holder's key. This is an acceptance check of the build.

**Quarantine.** An addressed record refused at ingest is quarantined
under its candidate key, and 085's "its key lands" closes it when a
record lands under the candidate. The entry keeps its `by`, so it
resolves again when it is run again.

**A proposed write** keeps its address and resolves when it is
accepted, against the records in force then.

**The write event carries no address.** It names the resolved key and the
fields as written, so a reader of the log never needs the uniqueness to
replay a write. The one event that keeps `by` is a quarantine entry's, so
that the entry resolves again when it is run again; it rides on log format
31, this round's step, and the format step stays the declaration's.

**Borrowed types** take no write, so they take no addressed write.

### Every door carries the address, and the catalog gains no name

The doors carry `by` as record 125 carried `expected_version`
(`125 § Every door carries it, and the catalog is not touched`):

- **REST** takes it as a query parameter on the record write and as a
  member of an ingest line. A door that does not know it fails closed:
  `no_parameter` for an unknown parameter, `invalid` for an unknown line
  member.
- **The client** sets it, and maps `unique_held`, `unique_left_broken`,
  `address_incomplete`, `candidate_held` and `by_on_unaddressed` back to
  their cases.
- **The write tool** gains a `by` parameter, made by the catalog
  generator. No tool name is added, and no LLM tool ingests.

**The Rust break.** `SourceRecord` has no `Default` and is not
`non_exhaustive`, so a struct literal of it breaks when `by` is added.
`Committed` and `Outcome::Applied` gain members, so a literal or a
pattern without `..` breaks too. `TypeDecl` derives `Default`; a literal
that spells every member breaks as well. These are the breaks
lakelands#1601 (`line`) and lakelands#1512 (`quarantined`) made. The
deprecation window of
`docs/decisions/056-the-host-surface-changes-by-one-release-of-deprecation.md`
does not apply to a new member, and the release notes name each break.

### How it meets what the lake already does

- **Relations** are carried by key and stay so. A uniqueness is how a
  host finds a key, not a second key a relation could name.
- **Rekey** moves keys under a mapping that is one-to-one, and rewrites
  every reference whose value is a moved key. Two records that held
  different values hold different values after it, including in a
  reference field. Rekey therefore needs no judge, and none is added.
- **Retire, remove, purge, take-back, erase, forget** free values, as
  above. Bringing a record back into force is judged.
- **Writes that touch only their fields**
  (`docs/decisions/012-writes-touch-only-their-fields.md`) still do. A
  patch that moves none of a uniqueness's fields is not judged on it.
- **Borrowed types** declare no uniqueness and take no addressed write.
  A reference to a borrowed type cannot be part of a uniqueness this
  round.
- **Quarantine** keeps a refused record under its candidate, as above.

### There is no second record id beside the key

The record keeps one identity, the key. A second id, minted by the lake
or declared by the host, is not added:

- **058 and 123 already give the answer to personal data in keys.** It
  is a surrogate key the host mints. A uniqueness lets the host keep the
  natural identifier in a field, where it can be erased, and still find
  the record by it.
- **A second identity doubles every place a record is named.** Each
  would then have two names:
  - the addresses of the write and read doors;
  - the targets of relations;
  - the keys of borrowed reads (123), which a lender would have to
    answer under both;
  - the engine seam, which is full.
- **A write is addressed, not a record.** The candidate key and the
  uniqueness are inputs to one write. Once it is resolved, there is one
  key, and everything downstream sees only that.

### The build, cut into issues

The leader files these issues for the round after 0.41.0. Each lists its
acceptance and the paths it owns.

**A. The declaration, format 31 and WIT.**
- Acceptance:
  - `TypeDecl.unique` and `UniqueDecl` exist as above, and the WIT drift
    test passes with `unique` set.
  - Every refusal of the declaration in this record has a unit test.
  - A reader of format 30 refuses `unique` as damage.
  - The format-31 vectors and a kept lake of format 30 are in the tree,
    and `vectors-kept` is green.
- Owns: `crates/lakelands-api/src/ontology*`, `wit/types.wit`,
  the store's declaration checks, `docs/log-format.md`,
  `docs/log-format/`.

**B. The judge, `unique_held`, the canonical decimal and the index.**
- Acceptance:
  - A write that would make a second holder is refused with
    `unique_held`, holder named or `unshown` by sight.
  - Swaps within a unit pass, and two claims within a unit are refused.
  - `12450.00` and `12450` collide.
  - A uniqueness's number and decimal fields are in `looked_up`.
  - `canonical` for decimals lives in `lakelands_api::canonical`, and
    the borrow reads it from there.
  - The seam width is 116.
- Owns: `crates/lakelands-store/src/writes/` (the judge),
  `crates/lakelands-api/src/error/case.rs` (the case),
  `crates/lakelands-api/src/canonical*`,
  `crates/lakelands-core/src/engines.rs` (`looked_up`),
  `crates/lakelands-core/src/borrow.rs`.

**C. The walk, the migration and `unique_left_broken`.**
- Acceptance:
  - Declaring a uniqueness on a type with duplicates is refused, naming
    the count and the first sixteen pairs by sight.
  - A proposal is walked at its accept.
  - Rename, drop-field and kind-change behave as stated.
- Owns: the store's declaration walk and migration code.

**D. The addressed write.**
- Acceptance:
  - `WriteOpts.by` and `SourceRecord.by` resolve to the holder or the
    candidate as above.
  - `address_incomplete` and `candidate_held` are refused as stated.
  - `Outcome::Applied.key` and `Committed.addressed` are filled.
  - The ingest id comes from the resolved key: a redelivery with a
    fresh candidate is a duplicate.
  - A proposed write resolves at its accept.
  - A quarantined addressed record keeps its `by`.
- Owns: `crates/lakelands-api/src/write*`,
  `crates/lakelands-api/src/record*`,
  `crates/lakelands-store/src/ingest*`, the store's upsert path. Not
  `crates/lakelands-core/src/log.rs`: the inputs of `ingest_id` and
  `boxed_ingest_id` do not change, only the key the call sites pass.

**E. The doors.**
- Acceptance:
  - REST, the client and MCP carry `by` and the cases `unique_held`,
    `unique_left_broken`, `address_incomplete`, `candidate_held` and
    `by_on_unaddressed`, and `strict-doors` is green.
  - `docs/refusals.md` has every row, and `refusals` is green.
  - The catalog generator makes the write tool's `by` parameter, and
    `single-catalog` is green.
- Owns: the REST door, the client crate, the MCP door,
  `docs/refusals.md`.

**F. The conformance suite.**
- Acceptance: every behaviour of this record is a check in
  `crates/lakelands-conformance`, run on memory, SQLite and PostgreSQL.
  That includes the erasure rule (a value is free after
  `values_erased` and after `source_forgotten`) and the as-of rule.
- Owns: `crates/lakelands-conformance/src/checks/` (a new module).

**G. The budget.**
- Acceptance: the cuts are landed first, then a row in
  `docs/budgets.md` under
  `docs/decisions/047-a-ceiling-is-raised-by-a-recorded-rule.md`, sized
  from A to F's measured lines, or an operator reserve. `core-size` is
  green with the row.
- Owns: `docs/budgets.md`, `scripts/gates/core-size.*.base`.

A to C are serial on the core ladder. D needs B. E and F follow D. G is
filed with A and closed last.

### What it costs, a first reckoning

Each part is sized against shipped work of like kind. The like-builds
were measured as the net Rust lines of each merge over its first parent,
under the core crates' paths. Conformance, `tests.rs` and `tests/` count
as specification.

| Part | Like-build measured | Like: product / spec | This part: product / spec |
|---|---|---:|---:|
| A. declaration and format 31 | `each`, a constraint member (lakelands#2057); the base of 059 (lakelands#1122) | +141 / +545; +404 / +556 | +250 / +450 |
| B. judge, case, canonical, index | set rules judged, format 28 (lakelands#2006) | +753 / +785 | +380 / +460 |
| C. walk and migration | a constraint holds on every walk (lakelands#1127) | +345 / +406 | +150 / +250 |
| D. addressed write | host quarantine, `line` on `SourceRecord` (lakelands#1601) | +250 / +578 | +250 / +300 |
| E. doors, in the core crates | — | — | +40 / 0 |
| F. conformance | set-rule conformance (lakelands#2007) | 0 / +1 725 | 0 / +1 100 |
| **Sum** | | | **≈ +1 070 / ≈ +2 560** |

With a margin of ×1.35 for a first reckoning's overrun,
the build lands somewhere between **+1 070 and +1 445 product** and
**+2 560 and +3 456 specification**.

The gate at `dd586a96` (after 0.40.0) measures:

| | Count | Ceiling | Room |
|---|---:|---:|---:|
| Product | 126 134 | 127 000 | 866 |
| Specification | 220 998 | 221 000 | 2 |

Neither budget holds the build. Under 047, cuts come first, and the
raise is sized at the build from measured lines, not from this table.
If the cuts pay nothing, the raise this table predicts is about
**127 000 → 128 000** product and **221 000 → 224 000** specification,
recorded by issue G. The decisive reason it would cite: a host that
dedupes by a natural identifier needs the check inside the write, and
nothing outside the core can give it.

The cfg-feature budget is untouched. The seam stays at 116.

## Why

- **Only the writer can make the check atomic.** A look-up and a write
  are two calls. The lake has one writer per lake, so a check inside it
  sees every write in order, and no lock or retry is needed.
- **The key stays a key.** A surrogate key keeps personal data out of
  the one identity that relations, borrowed reads and the log carry. A
  uniqueness lets a host have that and still find a record by its
  natural identifier.
- **The index is the one the lake already keeps.** 057's rows are made
  for exact look-ups. A uniqueness is an exact look-up the lake makes for
  itself, so it rides on them without a new store, a new engine method
  or a new kind of durable state.
- **Erasure stays real.** Because the index is a projection and no
  fingerprint is kept, an erased value leaves no trace that could block
  or reveal it.
- **The refusal leaks nothing.** It names the rule and, by sight, the
  holder. Never the value: the caller wrote it and knows it, and someone
  reading the refusal later may not be allowed to see it.

## What it is not

- **Not a second key.** There is one key per record. An address resolves
  to it inside one write and is gone.
- **Not a key minted by the lake.** The candidate is the host's.
- **Not a fold or a normaliser.** Text is compared exactly. Lower-casing
  an e-mail address is the host's choice, made before it writes.
- **Not a rule over history.** `as_of` reads may show a value held by
  two records at different times.
- **Not across lakes.** A borrowed type declares none, and a reference to
  one is not part of a uniqueness this round.
- **Not a new query language or a new tool.** The address is one write
  option. The catalog gains a parameter from its generator, and no name.
- **Not in 0.41.0.** This record is the round's; the build and format 31
  are the next round's.
