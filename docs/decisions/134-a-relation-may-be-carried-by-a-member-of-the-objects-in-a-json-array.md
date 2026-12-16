# 134 — A relation may be carried by a member of the objects in a json array

## What is decided

**Proposed** on lakelands#2200, in the epic lakelands#2203 (2026-12-16).
It extends `docs/decisions/091-a-field-carried-relation-over-an-array-of-keys-yields-one-edge-per-key.md`
and `docs/decisions/044-a-relation-may-be-derived-from-matching-values.md`.
0.42.0 carries this record only; its build lands in a later round, and
the build rewrites the sections of 091 and 044 it changes where they
stand.

A host often keeps an aggregate in one record: a mandate lists its pots,
each pot an object with its name and its terms, because the rules across
the pots (weights that sum to at most 100, an account in one pot only)
need the whole list in one write. Each pot is also a record of its own,
keyed by its name. The one edge the host needs, mandate → pot, is the
one the lake cannot walk:

- 091 carries one edge for each *string* element of a `json` array, and
  an object element "is not searched for a key".
- 044 matches whole field values, so an array of objects matches
  nothing.

The host has two ways round it, and both are poor: a second field of
names beside the objects, which is a second truth it must keep equal to
the first, or the terms split into records of their own, which breaks
the aggregate its rules need. This record lets a relation name the
member of each object element that holds the key.

### A `via` relation may name the member that holds the key

A relation carried by a `via` field over a `json` field may name a
`member`:

```json
{"name": "pots", "target": "pot", "cardinality": "one_to_many",
 "via": "pots", "member": "name"}
```

- **What yields an edge.** Where the field holds an array, each element
  that is an object and whose `member` is a string yields one edge to
  the target record of that key, taken as written, the empty string
  included. Where the field holds one object, that object is read as an
  array of one.
- **What yields none.** An element that is no object (a string, a
  number, a boolean, `null`, an array), an object without the member,
  and an object whose member is no string. Nothing is refused: the field
  is `json`, and 091 already lets a value that names no key yield no
  edge. A string element yields none under a `member`: the relation
  names one shape of element, and a field that mixes two is read by one.
- **One member, one level.** `member` is one name, looked up in the
  object element itself. It is no path: a nested object is not searched,
  and an array inside the object is not flattened.
- **Everything else is 091's.** A key the array holds twice yields one
  edge; an empty array yields none; the edges are derived from the
  record's state by the one rule every engine applies
  (`lakelands_core::engines::links_of`), so a rewrite moves them at its
  position and an earlier position answers what its state held; a key
  with no record is kept and leads nowhere a reader is shown; the
  cardinality is told as declared, not judged; the rights judge the
  field, not its value; no element's place enters an edge or an answer.

### The declaration, and what it refuses

- `member` is declared only beside `via`, and only where the `via` field
  is of kind `json`. `declare` refuses a `member` without a `via`, over
  a field of another kind, or empty, naming the relation and the field.
- **`member` is part of the carrier.** A relation keeps its carrier
  (044, `docs/decisions/035-a-link-is-a-record.md`): a redeclaration
  that adds, changes or drops the `member` of a relation already
  declared is refused as a changed carrier, naming the relation. A host
  that changes the shape declares the relation under another name.
- **A step of the log format.** `member` is a new member of a relation
  declaration and of a match pair (below). A relation declaration
  refuses unknown members, so a reader of an earlier format would read
  the declaration as damage. The build rides the log-format step of its
  round, or takes one of its own.
- **No projection layout moves.** No relation declares a `member`
  before the build, so no edge an engine keeps changes for a lake an
  earlier release left, and nothing is rebuilt at the upgrade.

### A derived relation may match a member of the objects in a json array

A pair of a derived match (044) may name a `member` on its `from` side:

```json
{"name": "pot", "target": "pot",
 "derived": {"match": [{"from": "pots", "member": "name", "to": "name"}]}}
```

- **What connects.** The `from` field is a `json` field of the owning
  type. A record connects to each target record whose `to` value is
  identical to the `member` of one of its object elements, read as
  above: an array of objects, or one object; a string member only.
  Identity is 044's: the exact string, so `'010'` is not `'10'`.
- **A member pair stands alone.** A match that holds a member pair holds
  no other pair. With two pairs, "every pair holds" would have to say
  whether both are held by the same element or by any two, and neither
  reading is one a host asked for. `declare` refuses a member pair
  beside another pair, naming the relation.
- **What the `to` side may be.** A field of a kind whose stored value is
  a string: text or a reference. `declare` refuses another kind, naming
  both fields, as 044 refuses a pair of two kinds.
- **How a walk finds the edges.** Out of the owning record, a walk reads
  its keys and asks `scan` for the target records that hold each of them
  (`Scan.equal`), which SQLite and PostgreSQL answer from the text index
  they keep for every string field. Into a target record (an inverse
  step), no index holds the members of an array, so the walk scans the
  owning type: correct on every engine and slower at scale, as 044's
  match over numbers already is. No member index is kept. The seam gains
  no method.
- **Everything else is 044's.** Read-only and resolved when a walk reads
  it; a condition may stand beside it; the rights probe the matched
  fields on both sides; it stores nothing, and declaring, changing or
  dropping one is a `declare`, never a migration.

### What the build changes

1. `lakelands-api`: `RelationDecl.member` and `MatchPair.member`
   (`Option<FieldName>`, skipped when absent), and their docs; WIT
   carries both.
2. `lakelands_core::engines::links_of`, through the one function beside
   it that answers a value's keys: under a `member`, each object
   element's member string.
3. The derived walk: a member pair reads the near record's keys out of
   its array (out) and scans the owning type (in).
4. The declaration checks above, each with a unit test, and the log
   format's step (`docs/log-format.md`).
5. The purge report counts a record whose array's members name a purged
   record, once, as 091 extended it for string elements.

There is no new refusal case: every refusal above is a declaration's,
under the cases `declare` answers today. There is no catalog change.

## Why

The aggregate is the host's unit of consistency: its rules span the
list, so the list is one field written in one write. The key of each
element is already in it. Naming that key's member is the least the lake
can be told to walk it: no second field to keep equal, no split
aggregate, no new kind, and the edges come from the record's state as
091's already do, so a replay and a rebuild answer the same edges.

**One member, not a path.** A path syntax (`pots[].name`, a nested
`a.b`) is a small language over JSON, and the lake keeps one expression
grammar (`docs/decisions/017-one-expression-grammar.md`). One name, one
level, is what the host asked for and what a reader of the declaration
can check at a glance.

**The member is part of the carrier.** Changing it changes which records
every past position connects, under the same relation name. A relation
whose meaning moved under an unchanged name is what 044's carrier rule
refuses.

## Rejected

- **A path in `via`** (`"via": "pots[].name"`). `via` names a field, and
  every reader of it (the rights, `describe`, the purge report, the
  declaration checks) reads it as one. A second meaning inside the same
  string would make each of them parse it.
- **String and object elements together.** One relation reading both
  shapes would let a field drift between them unseen; the host that has
  both declares two relations.
- **A member pair beside other pairs.** Its meaning across elements is
  open (above), and no host asked for it.
- **An index of members.** It would serve the inverse walk of a derived
  member pair only. A host that needs the walk in from the target at
  scale declares the relation by `via` and `member`, whose edges every
  engine keeps.

## What it is not

- **Not a judged reference.** No member is looked up at the write.
- **Not a path across.** A condition, a derived field, a set or a
  trigger reads no edge of a `json` field (091,
  `docs/decisions/055-a-path-steps-through-a-reference.md`).
- **Not a rewritten key.** A rekey rewrites `reference` fields only; a
  key inside an object element stays as written.
- **Not a build in 0.42.0.** This round decides it; the build is cut
  into issues when a round takes it.

## Checks

On every engine. A type `mandate` with a `json` field `pots`, and a type
`pot` keyed by `name`. Pots `core`, `growth` and `cash` exist.

1. `walks::MEMBER_FIELD_EDGE_PER_KEY`: `mandate` carries `pots` to `pot`
   by `via: pots, member: name`. `m` holds
   `[{"name": "core"}, {"name": "growth"}, {"name": "growth"}, {"name": 7}, {"other": "cash"}, "cash", {"name": {"name": "cash"}}, null]`.
   A walk out of `m` answers `core` and `growth`, each once, and no other
   edge or node; a walk in from `cash` answers none. `n` holding the one
   object `{"name": "cash"}` answers its one edge. The same at a read as
   of after the writes, after `rebuild` and after a reopen.
2. `walks::MEMBER_FIELD_REWRITE_MOVES_EDGES`: `m` written again with
   `growth` dropped answers `core` alone out, and a read as of before the
   rewrite answers both.
3. `declare::MEMBER_REFUSED_WHERE_IT_CANNOT_CARRY`: a `member` without
   `via`, over a `text` field, or empty is refused; a redeclaration that
   adds, changes or drops a `member` is refused as a changed carrier.
4. `walks::DERIVED_MEMBER_PAIR`: a derived relation
   `{"from": "pots", "member": "name", "to": "name"}` answers out of `m`
   the pots `core` and `growth`, and in from `core` the mandate `m`, the
   same as case 1's walks. A member pair beside another pair is refused,
   and a `to` field of kind number is refused, naming both fields.
5. `purge::REFERENCES_IN_AN_ARRAY_OF_OBJECTS`: a purge that takes `core`
   and `growth` reports `m` once under `pots`.

Unit rows beside `src/`: the function that answers a value's keys, under
a `member`, at an array with every kind of element and a repeat, at one
object, at an empty array and at a value of each other kind.

## Cost

A first reckoning, sized against 091's build (product +20 to +50) and
044's member checks: product about +150 to +250 in the core crates (the
two members, `links_of`'s key reader, the derived walk's member path,
the declaration checks, the format step), specification about +300 to
+450 (the five checks and the unit rows). The seam width does not move,
the facade gains no method, and no projection layout moves. The round
that builds it sizes its raise from measured lines under
`docs/decisions/047-a-ceiling-is-raised-by-a-recorded-rule.md`.

## How it came to be

- A host that keeps an aggregate's list of parts in one record, each
  part also a record of its own, asked for the edge from the aggregate
  to its parts (lakelands#2200). The operator put the decision into
  0.42.0 and its build into a later round (2026-12-16).
