# 137 — A type may keep its current state alone: its projection drops a superseded state, and a read before the head is refused by name

## What is decided

**Accepted** on lakelands#2292 (2026-12-18, by the operator). It decides the projection side
of lakelands#2292 for 0.42.0: a type's declaration may say that the
projection keeps each record's current state alone. When such a record is
written again its superseded state is deleted, not closed with `until`; a
read that would need a superseded state is refused with a case of its own;
a rebuild and a refold keep the same rule; and a lake that held the type
before its declaration said so loses the superseded states it already
stored, once, without a rebuild.
Built in 0.42.0 (lakelands#2294).

The log does not change. It keeps every event a source delivered, and a
rebuild from it is what it was. The log side of lakelands#2292 is a later
part, for 0.43 (§ What it is not).

It adds no method to `LakeStore` or to an engine trait: the seam stays at
116. It adds one field to `TypeDecl`, one variant to `StatesOf` and two
`Case`s, `HeadOnlyPast` and `HeadOnlyKept`; each is a break of the public Rust API and the WIT, named in
§ The Rust and WIT break. The log format does not move, and no option, no
setting and no door parameter is added.

The host's case: a host keeps a derived read model, a type its own fold
writes again on every change of a value. Its lake grows with every change,
though no reader of that type reads a state it no longer holds. As the host
reported it, superseded states are read only by generic graph queries with
`as_of`; its feeds carry `{lake, type, key, op}` and no values; a history
read does not reach that lake.

### The shapes

```rust
// crates/lakelands-api/src/ontology.rs, in `TypeDecl`, after `insert_only`
/// Whether the projection keeps each record's current state alone: a
/// write of a key deletes the state it held, and a read before the head
/// is refused (`docs/decisions/137-a-type-may-keep-its-current-state-alone.md`).
/// The log keeps every state. Not part of the schema hash.
#[serde(default, skip_serializing_if = "std::ops::Not::not")]
pub head_only: bool,

// crates/lakelands-api/src/engine.rs, in `StatesOf`
/// The states of `ty` that are not its head: every key's, or one key's.
Superseded(&'a TypeName, Option<&'a RecordKey>),
```

```wit
// wit/types.wit, in `record type-decl`, after `insert-only`
/// Whether the projection keeps each record's current state alone.
head-only: bool,
```

The default is `false`, the projection keeping history as it does now. A
declaration without the field means `false`, and one with `false` is
written without it, so every declaration stored before this record reads
and hashes as it did. The field is not in the schema hash
(`crates/lakelands-api/src/shape.rs`): it changes what the projection
keeps, not what a record is. It is in the type's lineage, where
`insert_only` is (`describe` and `type-lineage`), and in a bundle's
declaration, where `insert_only` is.

The word is the one the lake already uses for its order names: a
*head-only* name keeps one state for each key (`seam::is_head_only`). A
type that says `head_only` keeps one state for each key in the same sense.

### Which way a declaration may change it

- **On, at a first declaration or a redeclaration.** Allowed. At a
  redeclaration the type's stored superseded states go (§ The shrink).
- **Off, once on.** Refused in 0.42. A projection that kept the head
  alone cannot answer before the declaration that turned history back on,
  and a read gate that knew the turn would have to read the declarations'
  history on every past read. A host that wants history back declares a
  new type and migrates to it. The refusal is made where a declaration
  and a migration are judged, beside the refusal of `insert_only` taken
  off (`writes/declaration.rs`, `steps_kept`, which `writes/migrate.rs`
  calls too): `Error::invalid` placed at the type, with a case of its own,
  `HeadOnlyKept` (§ The refusal), since an invalid declaration names its
  reason by a case and has no free text to name `head_only` with. A host vocabulary that differs at open in
  `head_only` is refused as any other difference of it, the part named
  `head_only` among `otherwise()`'s (`declare.rs`).
- **A migration** carries the flag of its `to` declaration, by the same
  two rules.

### The shrink

The shrink runs **with the declaration**, in the fold of the event that
turns the flag on: the fold, having put the declaration, asks the engine
to drop `StatesOf::Superseded(ty, None)` in the same transaction. A rebuild
folds that event again and drops what is superseded at that point; a
first declaration with the flag has nothing to drop. A second run drops
nothing, since every state left is a head.

A read while it runs answers as it did before or as it does after, as the
fold's transaction commits whole; and either way a read before the head
is already refused by the declaration in force (§ The refusal), so no read
answers from a state the shrink is taking.

Each engine drops in one statement or one pass, not one record at a time:

- **SQLite.** `DELETE FROM records WHERE ty = ?1 AND until IS NOT NULL`,
  on the index `records_at (ty, until, id)`, and the same of `vectors`.
- **PostgreSQL.** The same two deletes in the batch.
- **Memory.** Each key of the type keeps its latest state alone.

Its cost is the type's superseded rows, paid once in the declaration's
turn, under the writer. The rows go, but the file does not shrink with
them: the file's free pages come back only with the lake's compact, which
the host runs after the declaration. On SQLite, 200 000 superseded states
of one type (1 000 keys of 201 states each) go in 144 ms. That is the
reason it is not lake-owned work on the road, as a thinning is (102):
§ Why.

### The refusal

| Case | Message |
|---|---|
| `HeadOnlyPast { type, position }` | `` `{type}` keeps its current state alone and has changed since position {position}, so it is not read there: the log keeps every state it held `` |
| `HeadOnlyKept { type }` | `` `{type}` keeps its current state alone, and `head_only` is not taken off it: what it dropped is not brought back; declare a new type and migrate to it `` |

Code `head_only_past`. Fields: `type` (`TypeName`), `position` (the
position the read asked for). Code `head_only_kept`, the refusal of a
declaration or a migration that takes the flag off (§ Which way a
declaration may change it). Field: `type` (`TypeName`).

A read at a position `P` before the head reaches a `head_only` type `T`
through one view, the one `doors::reading` opens. When the declaration of
`T` in force at the head says `head_only`, that view refuses the first
read of `T` it is asked for if `T` has an event after `P`, and answers it
otherwise: a type unchanged since `P` holds at `P` exactly what it holds
at the head, so the read is answered right. Whether `T` changed after `P`
is asked once per type and read, of the feed index
(`ProjectionView::matching`, filter `types: [T]`, from `P + 1`, limit 1),
and of the log after what the index has decided, as a feed's poll does.
The answer is exact; it is never a guess from the projection, which no
longer knows when a deleted key was ended.

A cursor's next page is read at the cursor's position, so a list of a
`head_only` type that changed between its pages is refused on the next
page, as any past read is; a caller lists again from the head.

### What each part does for such a type

Read: the line names the code read. Reckoned: an estimate from it.

- **`as_of`, record reads and graph queries.** Refused as above, on every
  door that takes `as_of`, since they all open their view in
  `doors::reading`. A graph query reaching `T` refuses at its first read of
  `T`. Read.
- **A record's history.** The lake has no read of a record's history
  apart from a read as of a position: a history read is an `as_of` read,
  refused the same way at its first read of `T`. The log keeps every
  state, and an export carries them. Read.
- **Feeds and subscriptions from a position.** Unchanged. A feed is served
  from the feed index and the log, which keep every change, and carries
  `{lake, type, key, op}` with no values. Read: `doors.rs`, the poll.
- **Reactive flows.** A trigger and a set membership are decided when the
  write folds, against the head (`writes/sets.rs`, `was` read from the
  head view): no write-time flow reads a superseded state. Two acts decide
  a reaction again after the fact, and read the past: a reaction whose
  cause an erase takes back (`writes/stands.rs`), and a proposal read as
  of its position (`held_then`, `read_then`, a `Compute` proposal's
  version then, `reads/proposals.rs`). For a `head_only` type they take
  the answer the lake can stand behind: a reaction stands as its write
  decided it, and a proposal is judged by its own key alone: where that
  key changed since its position it is a `Conflict`, read exactly from
  the head state's position, and a write of another key of `T` leaves it
  acceptable. A change is anything that drops a state: a write, a step's
  values, a re-key of `T` or of a type `T` refers to (the step puts every
  record whose reference or key it rewrites), a rederive, an output
  recorded into the record and a function declared again over it. A proposal listing that cannot read what an
  entry reached then withholds the entry rather than show it unrestricted.
  Read; the branches are reckoned.
- **Derived relations and edges.** An edge a reference field of `T`
  carries is read from `T`'s state then, out of `T` and into its target
  alike, so a past walk over it after `T` changed would answer without the
  edge: it is refused `head_only_past`, by key where the view is a
  proposal's. A derived relation reads its two ends through `get` and
  `find`, refused there. A relation carried by links keeps its history in
  the link type, which the store declares without the flag, and
  a past walk over it answers what it held. The walks over a field's and
  a derived relation are probed on every engine; the links' case is read.
- **Views and merges.** A computed view over `T` read at the head reads
  `T`'s head; read before it, it is refused at its first read of `T`. A
  kept view keeps its own rows and is refolded from the head. Read.
- **Uniqueness and indexes.** The unique, sort, lookup, series and
  full-text indexes are of the head alone already; the write unindexes the
  prior state as it does now. Unchanged. Read.
- **Vectors and embeddings.** The prior state's vectors are deleted with
  it, not closed: on SQLite and PostgreSQL the closed rows of `vectors` go
  with the state; memory indexes vectors at the head only and has nothing
  to drop. Meaning search reads the head. Read.
- **Erase and take-back.** A take-back refolds what it touches. A scoped
  refold that would read `T` as of an earlier event falls back to a
  rebuild (`lake/scrub.rs`, a `Plan::why` reason), and a rebuild applies
  the rule by itself. A preflight that reads the past at a position
  (`remove.rs`, `forget.rs`, `purge.rs`) reads `T`'s head where `T` is
  unchanged since, and otherwise answers the act's own refusal of a stale
  past, as the act would at that position; it does not take the rebuild.
  Read; the fallbacks are reckoned.
- **Thinning.** A thinning reads and drops states at the head; a
  `head_only` type has only heads. It may be thinned as any type is; its
  `thinned` tombstones and stranded groups are kept as they are now. An
  owed act read again at its first position reads a key that only an
  output filled, or a function computed again, since as the head holds
  it: a write of a selected key is refused while the act is owed, so a
  fill or a value computed again is the one change the head can hold, and
  it leaves the record's instant where it was. A re-key
  that rewrote the record since leaves its instant too: it rewrites
  references and keys, never the field a thinning dates by nor `made`, so
  the act reads it at the head under the key it holds now. Read.
- **Compact.** Gives back the pages the deletes freed, as after any
  delete. Unchanged. Read.
- **`sys:order.*` and `sys:kept.*`.** They keep one state per key already,
  by name, and stay as they are. A `head_only` type is a declared type, not
  a reserved name: it is folded, indexed, read and refused as any declared
  type is, except that its superseded states go. Read.
- **Set memberships.** A set's membership rows keep their own history
  (`members`, with `since` and `until`). They are small, carry no value,
  and are not dropped in 0.42; a set read as of a position reads `T`'s
  records and is refused there. Read.

### How each engine keeps the rule

No engine reads the flag. The store does: after a write of a `head_only`
type folds (`StoredRecord` put through `ProjectionStore::put_record`), the
fold drops `StatesOf::Superseded(ty, Some(key))` in the same transaction.
The engine's write path is the general one: it closes the prior state and
unindexes it, and the drop deletes what was closed.

- **SQLite.** `DELETE FROM records WHERE id = (key's id) AND until IS NOT
  NULL`, and the same of `vectors` by `(ty, key)`.
- **PostgreSQL.** The same deletes, staged in the batch, after the batch's
  own put of the key.
- **Memory.** The key's states keep their latest alone; the feed's
  `routes` are not touched.

A rebuild and a scoped refold fold through the same path, so they keep
the rule without a branch of their own.

### The Rust and WIT break

- `TypeDecl.head_only` (Rust) and `type-decl.head-only` (WIT): a new field
  of a public struct and record. A host that builds a `TypeDecl` with a
  struct literal adds the field, or uses `..Default::default()`.
- `StatesOf::Superseded`: a new variant of a public enum an engine
  matches.
- `Case::HeadOnlyPast` and `Case::HeadOnlyKept`: new cases, additive on
  the wire, new arms for a host that matches every case.

They were released by the operator on 2026-12-18. They are additions,
which the host-surface tool accepts by itself, so none is listed in
`scripts/release/surface-accepted`, which refuses a line no change
answers.

### The build

One run, serial: it owns `ontology.rs`, `engine.rs`, `case.rs`, the three
engines' `drop_states` and the fold's declaration step, which no run of
the round should hold beside it. Its conformance checks run on every
engine:

- a key written N times keeps one state;
- a read as of a position before a change of the type is refused
  `head_only_past`, and one as of a position after its last change is
  answered;
- a `head_only` type beside a history-keeping one in the same lake: the
  second still answers as of;
- a rebuild keeps the rule;
- the shrink drops the stored superseded states once, and a second run
  drops nothing;
- turning the flag off is refused;
- an output recorded into a record changes the type: a read before it is
  refused, never answered without the record;
- a proposal is judged by its own key: a write of another key of the type
  leaves it acceptable;
- a re-key changes each `head_only` type it reaches, by a reference field
  or by its key: a read of either before it is refused;
- an owed thinning whose untaken records a function computed again since
  its first position takes each of them: a write at one is refused
  `thinned` while the act is owed, and the open finishes it;
- an erase that takes back the value a trigger read overrules the firing
  on a type that keeps its history and leaves the one on a `head_only`
  type standing;
- a removal under a preflight read before another source changed the
  `head_only` type at another key is refused `remove_report_stale`, and
  one under a preflight read after takes what it said;
- a past walk out of a `head_only` type over its field's relation or a
  derived one, or into the target over the field's, is refused
  `head_only_past`, and the same walks over a type that keeps its history
  answer the edges it held then;
- a proposed call on a `head_only` key written since with the same inputs
  is refused `Conflict` on accept, and nothing is called.

### What it costs

Measured by the run against develop: 599 product lines and 893
specification lines, net; at the first build, before the review's
changes, 361 product lines (api 22, core 4, store 239, the engines 96
together) and 600 specification lines (385 of them the conformance checks
and 211 the store's unit tests). The round's caps
(130 200 product, 229 500 specification) hold it. The cfg-feature budget is
untouched, the seam stays at 116, and the log format does not move.

## Why

- **The log is the history; the projection is the read model.** A host
  that reads a type at its head alone pays for every superseded state in
  the projection's size, its indexes and its vectors, and gains nothing by
  it. The log keeps every state, so nothing is lost that a rebuild of
  another declaration, an export or the 0.43 log side would need.
- **A read is refused, never answered wrong.** A projection without the
  superseded state answers a past read as absent or as the head. Either is
  a wrong answer that looks right. A named case tells the reader what the
  lake keeps and that the log keeps the rest; a type unchanged since the
  position is answered, because its head is its state there.
- **The flag is the declaration's, not a setting's.** What the projection
  keeps of a type is a property of the type, read where the type is read,
  carried by a bundle and a mirror with it, and judged with its other
  parts when it is declared again.
- **The rule lives in the store.** The engines already know how to drop a
  record's states (`StatesOf`); one more variant lets each delete what is
  superseded in one statement, and no engine reads a declaration to decide
  it. The kept names (098) put the rule inside the engines by name, which
  suits a reserved prefix and not a declared flag.
- **The shrink with the declaration.** Its work is one indexed delete per
  table, paid once. Done in the declaration's turn, the lake is shrunk
  when the declaration answers, a rebuild does it again by folding the
  same event, and nothing needs to remember that it is owed.

Rejected:

- **The shrink as lake-owned work on the road** (as 102's thinning or
  136's sweep). The log is unchanged, so what was shrunk would have to be
  remembered in the projection, and a writer's open would have to probe
  every `head_only` type for a superseded state to know whether work is
  owed. The work it would cut into parts is one delete.
- **The shrink at every writer's open.** Every open pays a walk for work
  done once.
- **Answering a past read from the head.** A wrong answer with no sign.
- **Refusing every past read of the type.** A type unchanged since the
  position is answered right, by the same view, at the cost of one probe
  of the feed index.
- **Allowing the flag off with history from that declaration on.** The
  read gate would have to know every turn of the flag; refused for 0.42,
  open again if a host asks.
- **The flag as a setting.** A setting is the operator's knob on a lake;
  what a type keeps is the type's author's.

## What it is not

- **Not the log side.** The log keeps every delivery of a `head_only`
  type. Keeping fewer of them in the log, so that a rebuild folds less
  and an export carries less, is lakelands#2292's later part, for 0.43.
- **Not a retention policy.** Nothing is dropped by age; a superseded
  state goes when its key is written again. Thinning by a horizon is 102's.
- **Not for sets' memberships, outputs, proposals or quarantine.** They
  keep their history as they do now.
- **Not a change to `sys:order.*` or `sys:kept.*`.** They keep one state
  per key by name, as they did.
- **Not a way back.** Turning the flag off is refused in 0.42.
