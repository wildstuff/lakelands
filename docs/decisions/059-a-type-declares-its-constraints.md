# 059 — A type declares its constraints

> Amended by 128 (lakelands#2033), built: a constraint may read, one step through a reference of its record, a field of the key or a stored source, authored or shared field of an `insert_only` type; a write that moves such a field is refused while a live referring record would break, and a declaration of that type that would move it out of reach is refused while the constraint stands (`docs/decisions/128-a-constraint-may-read-a-stored-field-of-the-insert-only-record-its-reference-names.md`).

## What is decided

Decided on lakelands#1119; built in 0.15.0. A type names what every
record of it holds, and the store holds it at every door a record is
written through. Before this, a host held such a rule in its own code,
at the doors it remembered. A rule held there is skipped by an import,
a source or an agent that writes directly, and the lake cannot say that
its records hold it.

### A constraint is a condition over the record, named and declared on its type

A type declares `constraints`. Each one has:
- a `name`, an identifier unique within the type;
- `holds`, a condition in the store's expression language;
- a `description`, if any;
- `at_ingest`: `refuse` (the default) or `admit`.

A record holds a constraint when its condition is true on the record
as written. A comparison with a value the record does not hold is
false, as in every condition of the lake. A constraint over an
optional field says what it holds when the field is absent:
`paid is null or paid <= amount`.

The constraints are not in the schema hash. Like `insert_only`, they
judge writes and leave a record's shape alone.

### A constraint reads its record, the write's clock and the record before it

A constraint reads:
- the record's own fields, as stored or as computed at the write;
- `previous(f)` and `changed(f)`, so a transition can be ruled;
- the write's clock, `now()` or `today()`, compared with the record
  (lakelands#1556);
- `preceding(f, by, match…)`, the record before this one in a series
  of its type (lakelands#1552), or with no match in the type's one
  series (lakelands#1954);
- `r.f`: one step through a reference field `r` of the record onto a
  field of the key, or a stored field of `authority: source`, `authored`
  or `shared`, of an `insert_only` type of this lake, not borrowed; the
  referred record is read at the head with the write's unit laid over,
  and a null or missing reference compares false. A write that moves
  that field is judged against the live records referring to it, and
  refused naming the first that breaks; its writer holds `restricted`,
  no `only` on the referring type, and reads every field the constraint
  reads (record 128 says what that write, its rights, retire, erase,
  purge and migration of that type mean). The steps judged count
  against `max_set_changes`, past it `too_large`.

The declaration refuses `constraint_reads_beyond`, naming the
constraint and what it reads, when the condition reads something that
can change without a write of the record:
- a path through a reference, but the one step above: past one step
  (`past_one_step`), through a reference to a type not `insert_only`
  (`step_not_insert_only`) or borrowed (`step_borrowed`), onto a field a
  verb moves (`step_onto_verb`) or the store fills (`step_onto_filled`),
  or inside `previous`, `changed`, `preceding`, `highest` or `lowest`
  (`step_in_one_write`); a declaration of the referred type that would
  move the field out of that reach is refused `step_moved` while the
  constraint stands;
- an object set (`in_set`) or `exists`;
- a setting;
- a field computed at the read;
- a field computed outside the store: an embedding, or a function a
  backing serves.

Anything else would make a record break a constraint with no write to
refuse.

### The clock a constraint reads is the write's

`datum <= today()` says that no reading is dated ahead of the day it
is written. Its answer changes with the clock, so it cannot be held of
a record as it rests; it can be held of a write. The clock a constraint
reads is the write's instant, the one a field computed at the write
reads, and the constraint judges that write and no other.

The clock appears only as a clock term, `now()` or `today()`, alone or
with a duration added or taken away, on one side of a comparison whose
other side is a field of the record, alone or with a duration added or
taken away, and nothing else. Anywhere else it could decide a write by
the clock alone: `today() > '2027-01-01'` under `or` as much as
`now() > now()`, and `today() > datum - datum + '2027-01-01'`, which
names a field and reads none of its value. The declaration refuses each
`clock_not_compared`, naming the constraint.

### `preceding` reads the record before this one in a series

A meter's readings rise; a ledger's balance moves from the last one.
Such a rule reads a record other than the one written, and only one:
the record before it in a series of its type. `preceding(stand, datum,
meter)` is the value of `stand` on the live record of the type, other
than this one, that holds this record's value in each matched field
(`meter`; one or more) and whose `by` field (`datum`) is the greatest
below this record's; among records with the same `by`, the first in
key order, as every read of the lake orders. It is null where none is,
where this record's `by` or a matched field is null, or where that
record's field is. Every argument names a field of the type, and there
are two or more.

With two, `preceding(n, n)`, nothing is matched and the type is one
series: the value is read from the live record of the type, other than
this one, whose `by` is the greatest below this record's, ties in key
order, and it is null where the longer form is. A ledger whose entry
number must rise needs no field that every entry holds alike to say so.
Such a write reads the type by its `by`, which an engine orders as it
orders every read, and no match index is kept for it.

- Extended by lakelands#1954: two arguments, the type as one series.

`preceding` is a constraint's and a trigger's guard's alone (004,
extended, lakelands#1604): anywhere else, a filter, a derived field, a
guard on a view, it is refused `preceding_here`. The declaration refuses
a series it cannot read cheaply: a matched field that is not text or a
reference, which no exact-text index keeps, `preceding_unlooked`, and a
`by` field the lake does not sort, `preceding_unordered`, each naming
the declaration and the field. A field matched on is looked up, so an
engine keeps the index for it from the declaration on (057, extended):
the write reads one series, never more of the type than that.

The write reads the series in its own decision, under the writer's
lock, at the head with what the same append has written laid over it.
Two readings of one meter in one delivery are judged in their order,
the second against the first, and of two writers the later is judged
against the earlier one's reading. The record before is the one the
writer's own `find` would answer first: a record it is not answered,
withheld by `only` or restricted without the grant, is passed over, and
so is one whose `by` or a matched field a hiding lowers, so neither a
refusal nor which record is read tells of a value the writer cannot
see. A field the constraint reads there that a hiding lowers on that
record is read as one the writer may not read, and the write is
`not_granted`, as for the record it writes.

At accept the write is the proposer's, and the reviewer is told what it
decides. The record before is therefore one both are answered: a record
either of them is not answered, or whose `by` or a matched field a
hiding lowers for either, is passed over, and a field the constraint
reads there that a hiding lowers for either makes the accept
`not_granted`. A refusal never tells of a record to the one it is told.

### Only the write judges its clock and the record before it

What the write's clock and the record before it decide was decided by
that write. Nothing judges it again: not a write of another record of
the series, which may land before an earlier one and leave a later one
lower, nor a walk, nor a migration. A walk and a migration's preflight
judge the rest of the condition: each conjunct that reads neither the
clock nor `preceding`, and only these decide which walk reaches it and
what its author must read: an author masked from the field a clock
term is compared with may still walk a field the rest reads. A
constraint with no such conjunct is judged by no walk, grants none and
lists no breach. A write of the record that moves nothing
the constraint reads is not judged by it either, so a record dated
ahead before the constraint was added takes every such write.

### Every write door judges a write that moves what a constraint reads

`upsert`, a verb's write, a reaction's write and `ingest` judge each
constraint on the record as the write leaves it, with `previous` as it
was before. A write is judged by a constraint when it creates the
record, or when it moves a field the constraint reads: directly,
through a derived field or a field an `expr` function computes at the
write, or through a field the fold clears when its inputs change. What
a write may move is read from the declaration, never from the values,
so whether a write is judged tells nothing of the record. A relation's
link fields declare no constraints, since a link type is made from its
relation, so a link's write is judged by none. A write that moves
nothing a constraint reads is not judged by it.

A write that would break a constraint is refused
`constraint_broken`. The refusal names the constraint, the type and the
key, never a value. The write appends nothing.

### Ingest refuses a breaking record, or admits it

A constraint that refuses at ingest refuses a source's record as it
refuses an author's write. One that admits lets the source's record in:
a source states what is, and a lake that refused it would hold less
than the source says. A record admitted while it breaks a constraint
takes every write that leaves what the constraint reads as it was. Of
what it reads, it takes only a write that makes it hold.

### A verb or an upsert admits a breach

A host's automation may have to record what has happened, as a source
does: a payment that arrived is a fact, whatever the rule says of the
sum. So a verb or an `upsert` may write a record that breaks a
constraint, where three conditions meet (lakelands#2355):
- the constraint is declared `at_ingest: admit`;
- the call asks, with the write option `admit_breaches`;
- the principal's grants hold the right `admit_breaches`.

The right is on the lake, beside `ingest`, and is off unless granted; an
owner's grants hold it, and an owner's call still has to ask. A person's
write that does not ask is refused as before, on the same rule and the
same record.

The answer names in `breaches` each admitted constraint the write left
broken, once, in the order the type declares them, and never a value. An
answer that is `replayed` names none: the log does not hold them. Nothing
of the admission is in the log. The record says what it holds, and the
rule says whether that is a breach, so a rebuild and an import give the
same records and the same breaches.

A call that asks without the right is refused `not_granted`, whether or
not a rule breaks. With the right, a call that would be a proposal (a
verb above `low` risk, a proposed verb or `upsert`) is refused
`admit_breaches_proposed`: a reviewer would accept a breach the proposal
does not show. Neither appends anything.

Only a rule over the record's own fields, as the record stands, is
admitted. Refused as before, asked or not:
- a constraint that is `at_ingest: refuse`;
- one over a transition (`previous`, `changed`, `preceding`, `highest`,
  `lowest`), and one that reads the clock: whether the record breaks it
  cannot be read from the record afterwards;
- one that reads through a reference, and one of a record that refers to
  the record written (128);
- a set rule (124).

A write that breaks an admitted rule and a refused one is refused.
Preconditions, uniqueness, an expected version and the checks of a value
refuse as before, and so does the section below: a writer kept from a
field the rule reads is `not_granted`. The admitted record then stands as
one a source wrote: it takes every write that leaves what the rule reads
as it was, and otherwise one that makes the rule hold, or one that asks
again.

The lake keeps no list of breaches. A host declares an object set over
`not(<the rule>)`, and a repaired record leaves it. The set also holds a
record on which the rule is not true because a value is absent.

### One who does not read every field a constraint reads is not granted a write it judges

A writer that does not read every field a constraint reads is refused
`not_granted` for a write that constraint judges, whether the write
would hold or not. A refusal that depended on the value would tell the
writer something about a field it may not read. Its writes that move
nothing the constraint reads are judged as before.

A constraint is told by `describe_type` to one who reads every field it
reads. To any other author, kept from such a field or shown it masked
or write-only, it does not exist: a declaration or a migration that
leaves it out leaves it as declared, as a field the author may not know
of is left (024 and 027, extended), and a migration's preview names it
nowhere, neither in `breaches` nor in `restated`. A declaration or a
migration whose constraint bears its name is not granted, naming
nothing, as a name a hidden field holds is.

At accept, a proposal whose write now breaks a constraint is refused
`constraint_broken` to a reviewer who reads every field the constraint
reads. Any other reviewer is told `write_changed_since_proposed`, as
for every refusal it may not be told (013).

### A constraint a create can never pass is refused at the declaration; one it can is told

A constraint judges the record a create leaves, which holds each field's
`initial` or none. Where the constraint reads only fields no create can
send, those only verbs write and those computed from them through derived
fields and `expr` functions, that record is the same for every create, so
a constraint it breaks could never be passed, and the declaration is
refused `initial_breaks`, or `no_initial_breaks` where a field has no
`initial`, naming the field verbs write that the constraint reads
(lakelands#1130, lakelands#1169). A constraint that an ingest admits a
breach of is taken. A condition that reads a setting or the clock,
itself or through a field computed from one, or the record before it,
is not decided by the record, so it is the write's to judge, here and in what `describe_type`
tells below; a condition beside it under `and` that the record decides
is still judged.

Where the constraint reads a field a create can send, the declaration is
taken as it was: `positive: size > 0` over a `size` whose `initial` is 0
says that a create must send `size`. `describe_type` tells it: each
field that feeds a constraint the create's record breaks, followed
through the derived fields to the fields they are computed from, is
`required_at_create`, to a reader shown the field and the constraint, and
the generated `upsert` tool says a create sends the authored ones. A
derived field is not told, the fields it is computed from are. A field
only verbs write is told where it has no `initial`, as one no create can
give, and not where it has one, a choice no create changes, so the field
asked for is another. A create without it is refused `constraint_broken`.

`describe_type` tells too whether a create can be made, beside `upsert`,
which keeps its meaning, updates included: `may.create` is false where the
declaration shows that no create the principal can send is taken
(lakelands#1188). That is so where a constraint the create's record
breaks is fed by none of the fields the principal may send, those it is
granted of the authored ones, or joins by `and` a condition so fed and
broken; where a required field with no `initial`, or a field of the key,
which a create fills from its key, is one it may not send;
and where a constraint reads a field it may not read, which the write
refuses whatever the create holds. It says why in one sentence that
names no field and no constraint, so a reader learns no more than the
write's own refusal tells. A create the declaration cannot rule out
leaves `create` true, and the write is the judge: `describe` is never
stricter than the door.

### A constraint is added or changed by a migration

`declare` refuses a constraint added to a type already declared, or
tightened there, with `constraint_needs_migrate`, naming the type and
the constraint. It takes a loosening, which breaks no record that held
before:
- a removal;
- the same condition in other words, compared by its parsed form;
- another `description`;
- a move from `refuse` to `admit` at ingest.

A migration whose `to` declares constraints lists, in `breaches`, each
constraint that live records would break once converted and filled. An
entry holds the number of records and the first keys its reader is
answered. A constraint that refuses at ingest makes the migration lossy
when it has an entry, so its apply is refused. One that admits is
listed and applies. A reader who does not read every field a
constraint reads is not told its entry, and is told `more`.

A migration's preflight judges each record as the migration leaves it:
converted and filled, computed again where the migration changes what
the type computes, and with its references to moved keys rewritten
where it re-keys.

What a migration may move of its own type is told by its declaration
alone: a field it converts, fills, renames or adds, one it computes
again, a reference it may rewrite. An author who does not read every
field read by a constraint that refuses and that the migration may move
is refused `not_granted`, naming nothing, before any record is read. No
constraint its author is not told is counted for it, so neither
`lossless` nor `more` answers by a value it may not read.

### A set rule is walked by a migration too

A constraint that names `over` is a set rule
(`docs/decisions/124-a-type-may-declare-a-rule-over-the-records-that-share-a-reference.md`).
Added or changed, it needs a migration as any constraint does, and the
migration walks every parent that has members and judges its set, not
each record alone. A broken set refuses the migration
`constraint_left_broken`, with sample keys that are the parents' keys. A
set rule that admits at ingest is listed in `breaches` as any other.

### Every walk that changes stored records holds them

The lake changes stored records without a write of them in three more
ways, and each judges them as it would leave them:
- a declaration that computes a type's records again: a changed
  expression, a function declared again, `recompute`;
- a value type's migration that renames what records hold;
- a re-key that rewrites another type's references to a moved key.

What a walk may move is told by the declarations alone: the fields a
type computes, the fields of the value type the renames reach, the
references to a type whose key may move. A constraint is judged by a
walk that may move a field it reads, directly or through the fields
that feed it, where such a field moved. A walk is no transition, so
`previous(f)` reads the record as the walk leaves it.

An author who does not read every field read by a constraint that
refuses and that the walk may move is refused `not_granted`, naming
nothing, before any record is read: the answer is the same whether a
record would break the constraint or not, as at a write door.

A walk that would leave a record breaking a constraint that refuses is
refused `constraint_left_broken`, naming the constraint, the type and
the number of records, and appends nothing; the host fixes the records
first. A constraint that admits at ingest admits what a walk leaves, as
it admits what a source sends, and a report names it: a value type's
migration and a re-key list in `breaches` each such constraint with its
type, the count and the first keys their reader is answered.

### A write is judged without being written

A host that shows its user a write before it is saved asks whether the
save would land. It asks the store, never a copy of the store's rules:
a copy drifts from the store the day a rule's judgement changes. So
`upsert_preflight` is `upsert`'s own decision, the same path up to its
append, and appends nothing: the patch folded onto the live record,
its initial values and derived fields filled, every constraint in
force judged as the write judges it, and every other refusal the
write's path reaches before its append given in the write's words. It
reads the head as a read does and holds no lock, so the answer is the
write's at that head: a write made later is judged again where it
lands, and what only the writer's lock decides (its lease, a retry
under an idempotency key) is the write's alone.
Its clock is the wall clock when it reads, where the write's never runs
behind the last `known_at` the log holds: on a host whose clock has gone
back, a constraint that reads the time, or a field's `known_at` or
`seen_at`, may be judged at an earlier instant than the write judges it.

## How it came to be

- lakelands#2355: a verb or an `upsert` admits a breach of a constraint
  that is `at_ingest: admit`, where the call asks and the principal is
  granted it.
- Built on lakelands#2033 (record 128): a constraint may
  read one step through a reference onto a stored field of an
  `insert_only` type, its source's or one a host keeps by `upsert`
  (second draft, after the operator's decision of 2026-12-12).
