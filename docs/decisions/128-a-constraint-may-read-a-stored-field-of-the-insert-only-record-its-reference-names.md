# 128 — A constraint may read a stored field of the insert-only record its reference names

## What is decided

**Accepted** on lakelands#2033 (2026-12-12, by the operator), in the
epic lakelands#2028, and **built** on lakelands#2033 in that round, in
format 29, but for one sentence: the referred type's description does
not yet tell `f` as read by another type's constraint ("What the
constraint reads, its writer must read, on both sides"). It is the
second draft:
the first opened only the key and the source fields of the referred
type, and the operator sent it back to open the fields a host keeps by
`upsert` as well ("How it came to be"). Its open questions are answered
as recommended, the refusal of a move of a read field included. It
amends `docs/decisions/059-a-type-declares-its-constraints.md`, which
refuses every path through a reference in a constraint. 059 carries a
note that names this record, and its rule is rewritten in place. The
operator raised the round's ceilings for the builds of records 127 and
128 (+2 000 product, +3 500 specification together); the rows ride with
the first pull request that builds either record. The last sections say
what the build costs.

A leg of a book entry is booked in its account's unit. The leg holds
`account`, a reference, and `unit`. The account holds `unit` and is
marked `insert_only`. The host makes the account at its door and keeps
`unit` by `upsert`, so `unit` is authored. The rule is one comparison of
one record: `unit = account.unit`. Today a host holds it at its own door
and checks it again in its own verification, so a writer at another
door of the lake can book a leg in one unit onto an account in another.
A set rule over the account (124) holds it, but reads every leg ever
booked on that account at each judge, so its cost grows with the
account. This record lets the constraint read the one field it needs,
and holds the rule when that field moves.

### What `insert_only` guarantees today, and what it does not

The mark binds the source door alone
(`docs/decisions/016-two-write-doors-by-origin.md`, "A type may be
written once by its source"). An ingest at a key that stands, live or
retired, or that the same window wrote, is refused `written_once`. That
is the store's only check of the mark, at the ingest. An author's write
is taken as before. The suite's `insert_only` row shows an `upsert` of
an authored field of such a record after its ingest, and that field
moves.

So, of a referred `insert_only` record:
- a field of the key moves only by a re-key;
- a field of `authority: source` moves only by the one ingest that makes
  the record, the fold's `initial` at that make, and the acts and
  migrations named below;
- an `authored` field moves at every author's `upsert`, verb or accept,
  and so does a `shared` field after the make. An `authored` field that
  `admits` a source (069) is written by the source only at the make,
  since the mark refuses its later ingests, and then by its authors;
- a `verb` field moves by its verbs and by an aging rule, which no
  writer writes;
- a `derived` field moves with a declaration that computes it again.

The first draft read only the first two, which no write moves. The
fields the operator asks for move. This record therefore decides what a
move of one does while a record refers to it.

### A constraint reads one step through a reference, onto a stored field of an insert-only type

`holds` may hold a path of one step, `r.f`, wherever it may name a
field of the record, where:
- `r` is a reference field of the declaring type;
- the type `r` names is marked `insert_only`, is stored in this lake and
  is not borrowed
  (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`);
- `f` is a field of that type's key, or a stored field of
  `authority: source`, `authored` (with or without `admits`) or
  `shared`.

The constraint object gains no member. The path is the one 055 reads
in a verb's `requires`
(`docs/decisions/055-a-path-steps-through-a-reference.md`), so the
expression language gains no form.

The mark still matters. It keeps the referred record from being made
twice at the source door and from being written at that door after its
make, so after the make the only write that moves `f` is a write the
store can judge for the constraint: a re-key or an author's write. It
also keeps the referred type's records made once, so a referring
record names a record that was not formed by a source's later window.

### What the declaration refuses

The declaration refuses `constraint_reads_beyond`, naming the
constraint and what it reads, as 059 does, for a path:
- of more than one step;
- through a reference to a type that is not marked `insert_only`;
- through a reference to a borrowed type;
- onto a `verb` field: an aging rule moves it, and that move has no
  writer whose write could be refused;
- onto a `derived` or a `writer` field;
- onto a field computed at the read, or outside the store;
- inside `previous`, `changed` or `preceding`, which read one record's
  write.

A set rule's `holds` keeps 124's own rule for its parent. This record
does not widen it.

Each refusal gets its own reason under `constraint_reads_beyond`, so
the message says which of these the author must change. A path onto a
field the referred type does not have is `unknown_field`, naming that
type, as in 055. An author who does not read `r`, or the referred
field, is refused `not_granted`, naming nothing, as for a field of the
record (059).

059's section "A constraint a create can never pass" treats `r.f` as a
field a create can send, since a create sends `r`. The constraint is
never `initial_breaks`, and `describe_type` tells `r` as
`required_at_create` where the constraint so asks.

### A write of the referring record is judged where it creates the record or moves what the constraint reads

A write of the referring record is judged by such a constraint when it
creates the record, or moves `r` or another field the constraint reads,
by the rules of 059. What a write may move is read from the
declaration, never from the values. `r.f` is no field of the record and
no write of the record moves it.

The referred record is read under the writer's lock, at the head, with
what the same append has written laid over it, as 055 reads a path in
`requires`. An ingest that brings an account and its legs in one window
judges the legs against the account it brings.

A reference the write sends names a live record its writer is answered
(`docs/decisions/032-a-reference-names-a-live-record.md`). That is
judged before the constraint, in its own words. A reference the write
neither moves nor sends is not judged again (032), so a write that
moves `unit` on a leg whose account is retired reads that account as
it is stored. A reference that is null reads null, and a field the
referred record does not hold, or holds no more after an erase, reads
as not held: a comparison with it is false, as in every condition of
the lake (059). `account is null or unit = account.unit` says what an
optional reference holds.

A write that would break the constraint is refused `constraint_broken`,
naming the constraint, the type and the key of the record written. It
names neither the referred key nor a value. The write appends nothing.
An ingest under a constraint that `admit`s lets the record in, as 059
says.

`upsert_preflight`, a proposal's accept and a migration's preflight of
the referring type judge it by the same path.

### A write that moves a read field of the referred record is refused while a referring record would break

This is the case the operator's decision adds. A host's `upsert` of
`book_account.unit` changes what every leg of that account reads. Three
answers were weighed:
- **Judge again and take.** Take the write and leave the legs that now
  break standing, listed somewhere. The constraint would then say what
  held once, not what holds, and a reader could not rely on it. This is
  what the acts do (below), because they must not be refused. A write
  can be refused.
- **Refuse every move of a read field.** The declaration would forbid
  every write of `f` while the constraint stands. This rule is cheap and
  plain, but it takes from the host the field it asked to keep: an
  account with no legs yet could not have its unit corrected.
- **Refuse the move while a referring record would break.** Chosen.

At every write of a referred record that moves a field a constraint of
another type reads through a reference (an author's `upsert`, a verb, a
proposal's accept, a migration's preflight that writes it), the store
steps back along `r` and judges the constraint on each live record that
refers to it, with the new value. It is the step back 055 takes for a
set's `where` across an edge: one scan of the referring type by the
reference's key, with what the same append has written laid over it.
So an append that moves an account's `unit` and the `unit` of each of
its legs together holds, and a host corrects a unit by one `transact`.
A write that moves no field such a constraint reads, as the declaration
tells, steps back over nothing.

The first live referring record that would break refuses the write
`constraint_broken`, naming the constraint, the referring type and that
record's key, to a writer told the constraint. That is the refusal a
leg's own write gets, and the case gains no member. The write appends
nothing. The step stops at the first break, so a move refused by
equality pays one record. The full walk is paid only by a move that
every referring record holds, which is the rare move.

The records judged count against the lake's `max_set_changes`, together
with the set changes and firings of the same append, as 055 counts
them. Past it, the write is refused `too_large`, naming the constraint
and the ceiling to a writer told the constraint, and nothing to another.
A host that must move the field of an account with more legs than that
takes the constraint off, writes, and adds it back by a migration whose
preflight lists the `breaches`.

A retired referring record is not judged. It holds a value a write
could not move without being judged itself, and the step back reads
the live ones, as 055's does.

### What the constraint reads, its writer must read, on both sides

**At a write of the referring record.** A writer that does not read
`r`, the referred field `f`, and every other field the constraint
reads, is refused `not_granted` for a write the constraint judges,
whether the write would hold or not, as in 059. This is decided from
the declaration and the grants. The referred record is read only where
the writer is answered it. A record held from the writer (006), outside
its `only` (051), or one whose `f` a hiding lowers for it (104, 109)
refuses the write `not_granted`, whatever `f` holds. A refusal that
depended on the value would tell the writer of a field it may not read.
At accept, the record must be answered to both the proposer and the
reviewer, and the field read by both, as 059 decides for `preceding`.

**At a write of the referred record that moves `f`.** The writer that
moves the account's `unit` may not read the legs. A refusal naming a
leg, or one that came only when a leg referred, would tell it that a
leg exists and what it holds. So this is decided before any referring
record is read, from the declaration and the grants alone. The writer
must be one to whom nothing of the referring type is held: one who
holds `restricted` and has no `only` on that type, and who reads every
field the constraint reads, on both types. That is the rule 055 gives a
set's reader across an edge ("Whose it is"). Another writer is refused
`not_granted` for every write that moves `f`, naming nothing, whether
any record refers to the account or not. So the refusal tells nothing
it was not already told by its grants. A writer that moves no read
field is not affected.

A host whose door writes accounts under a narrow grant gives that door
the reading rights the rule needs, or keeps the field at a door that
has them.

So the constraint reads nothing its writer may not read, on either
side, and a refusal names nothing the writer is not shown.
`describe_type` tells the constraint, on the referring type, only to one
who reads every field it reads, `r.f` included. On the referred type,
`describe_type` tells `f` as read by a constraint of another type only
to one so told; that is not built yet, and until it is the referred
type's description tells it to no one. Another reader learns that `f` is guarded only by a
`not_granted` it can read from its own grants.

### The referred type's declarations and migrations while the constraint stands

The rule that makes the path safe is a declaration of the other type,
so that type's declarations and migrations are checked as well:
- moving `f` among the readable authorities (`source`, `authored`,
  `shared`, with or without `admits`) is taken. It moves no value, so
  nothing is judged, and the next write of `f` is judged by the rule
  above;
- moving `f` to `verb`, `derived` or `writer`, or taking `insert_only`
  off, is refused while the constraint stands;
- converting, renaming, filling, re-typing or dropping `f`, and a value
  type's migration whose renames reach `f`, are refused while the
  constraint stands.

It is refused `constraint_reads_beyond`, naming the constraint and its
type, to an author who is told the constraint (059: one who reads every
field it reads). Any other author is refused `not_granted`, naming
nothing, so a refusal never tells of a constraint the author may not
know of.

A migration that converts or fills `f` moves it on every record of the
type at once. Judging each of those against every record that refers
to it would make one type's migration pay for the constraints of every
type that refers to it. The host removes the constraint first (a
loosening, taken by `declare`), migrates the referred type, and adds
the constraint again by a migration of the referring type, whose
preflight judges every live referring record against the referred
records as they now are and lists `breaches` as 059 does.

A re-key of the referred type rewrites the references to the moved
records (059, "Every walk that changes stored records holds them").
That walk moves `r` on each referring record, so it judges the
constraint there already, with `r.f` read on the record re-keyed.

### Retire, erase and purge of the referred record

**Retire.** Retiring a referred record moves none of its fields, so no
referring record is judged again, and none needs to be: what the
constraint read still holds. Revival moves none either. No new write
names the retired record, by 032. A write that moves a field the
constraint reads on a record that still names it reads its last stored
values, as above.

This differs from 055 on purpose. A verb's `requires` refuses a far
record that is retired `not_live`, naming the reference and the key,
because the verb chooses that read at its call and acts on it. A
constraint reads what its record names. Where the write sends or moves
`r`, 032 has already refused a retired target, so the two agree there.
Where it does not, 032 does not judge `r` again, and refusing would stop
every later correction of an old leg of a closed account for a record
the write does not name. The retired record's values stay stored, and
the constraint reads them. 055's rule is kept as it is.

**Erase, take-back and purge.** An erase
(`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`),
a take-back (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`)
and a source's purge (`docs/decisions/039-a-source-is-retracted-as-one.md`)
can take `f` from a referred record, or the record itself. That is so
for an authored `f` as well: an erase takes any field, and a purge takes
back what its source wrote, an admitted authored value included. These
acts never refuse for a constraint, and they still do not. They exist
so a lake can give up what it must not hold, and a rule over other
records cannot keep it. Afterwards `f` reads as not held, and a record
the act removed reads as not there. A referring record that held is
not judged again until a write moves what its constraint reads. That
write is judged against what is left, and is refused unless the
condition says what it holds then (`account.unit is null or …`).

Each act's report already names, in `references`, the live records
left naming a record it removes. Its `breaches` lists, in the same way,
each constraint of a referring type that live referring records would
be left breaking: the constraint, its type, the count, and the first
keys its reader is answered. A reader who does not read every field the
constraint reads is not told it, as 059 says. The act is not refused.

**Migration.** A migration of the referring type judges each live
record with `r.f` read at the head, and `breaches` lists what would
break, as 059 says.

### The log format moves one step, the next format, shared with record 127

The constraint object gains no member and no node of the typed form
changes. Yet Appendix B of `docs/log-format.md` lists where a path steps
through a reference: a verb's `requires` and set values, a set's
`where` and a trigger's `when` (055). A constraint's `holds` joins that
list. A reader of format 28 would read `account.unit` in a constraint
as a member of a value, and judge the write by another rule. That is a
change of the format (`docs/log-format.md` §6), as 124's change to the
lists of Appendix B was.

The refusal of a move of the referred record is a judge at the door. It
appends nothing when it refuses, and what it takes is an ordinary
write, so it adds nothing to the format beyond that step.

The release that builds this record therefore writes **the next
format**, one step above 28. Record 127 (lakelands#2031) is written in
parallel. If it also adds a member to a declaration, or changes what a
declaration may hold, both land under the same next format: one step,
not two. Either way the release carries:
- the vectors of the next format;
- the format-28 vectors, kept;
- a kept lake of format 28 under `docs/log-format/lakes/`.

A reader refuses a constraint that steps through a reference on an
event of format 28 or below as damage. Lakes of formats 23 to 28 are
read, and are carried up to the next format by a writer's open.

### It needs no seam method

The seam stands at 116 of 116 methods. No part needs one:
- the declaration checks are the ontology's, beside `constraint_reach`;
- the write of the referring record reads the referred record by the
  read a verb's `requires` already makes under the writer (055);
- the write of the referred record steps back by the step a set's
  `where` across an edge already makes at each write of a far record
  (055), over the scan of the referring type by the reference's key
  that the store already makes, and in the same pass, so no write reads
  the referring type twice;
- the acts find referring records by the lookup their `references`
  already makes.

Should the build find that one of these needs a method of the store
facade or an engine trait, it stops and asks for the raise with its
measured need before it builds (`docs/budgets.md`).

### The conformance rows and the pages it changes

The suite gains, on every engine:
- the declaration: each refusal above, one row each, and the leg's rule
  taken over a source, an authored, an admitted and a shared `f`;
- the referred type's declarations: a move among the readable
  authorities taken, each other move and migration refused while the
  constraint stands, told and not told;
- the referring write: created holding, created breaking, `r` moved,
  `unit` moved, a null reference, a retired account, account and leg in
  one window, the refusal naming neither the account nor a value,
  preflight and accept;
- the referred write: `unit` moved with no leg, moved with every leg
  holding, refused naming the first breaking leg, the account and its
  legs moved in one append, a retired leg not judged, a write moving no
  read field untouched, `too_large` past the ceiling, through a verb and
  an accept;
- rights: on the leg's side, `r` or `f` not read, the account withheld,
  outside `only` or `f` hidden, each `not_granted` whatever the value; on
  the account's side, a writer with an `only` on the legs, or without
  `restricted`, or not reading a field the constraint reads, refused
  `not_granted` with and without legs, and no refusal naming a leg to
  one not told;
- the acts: an erase, a take-back and a purge of `f`, an authored `f`
  among them, each leaving the leg standing, listed in `breaches`, and
  the next write refused;
- the format: the next format's vectors, and a lake of format 28 read
  and carried up.

Pages that would say it once built: 059 (rewritten here), 016's
`insert_only` section (taking the mark off may be refused, and a read
field's author write may be), 055 (a constraint's `holds` joins where a
path steps, and its step back judges a constraint), `docs/refusals.md`'s
`constraint_reads_beyond`, `constraint_broken`, `not_granted` and
`too_large` rows, Appendix B of `docs/log-format.md`, and the reports
of 065, 115 and 039.

### What it costs to build

Each part is sized against shipped work of like kind: the net Rust lines
of their merges over the first parent, under the pathspecs of
`scripts/gates/core-size.sh`. The siblings are the constraint work that
059's history holds, and the work across an edge that 055's holds.

| Like | Product | Specification |
|---|---:|---:|
| a constraint's reach refused at the declaration (lakelands#1298) | +49 | +99 |
| `preceding` in a trigger's `when` (lakelands#1618) | +100 | +146 |
| `preceding` and the clock judged at a write, read under the writer with its rights (lakelands#1597) | +461 | +464 |
| a constraint held on every walk (lakelands#1127) | +345 | +406 |
| a forgetting reaches the edges, over the step back (lakelands#1128) | +58 | +104 |
| a set's `where` across an edge, the step back built (lakelands#1107) | +921 | +890 |
| a log format step (lakelands#1920) | +69 | +201 |
| a log format step (lakelands#1873) | +115 | +233 |

lakelands#1107 is shown for scale and not counted: it built the step
back this record reuses, and the referred write's judge needs none of
it built again.

**Low:** the reach opened and its other side (lakelands#1298), the
referring write reusing 055's path read (lakelands#1618), the referred
write's judge as one more user of the step back (lakelands#1128), a
small format step (lakelands#1920): **+276 product, +550
specification.**

**High:** the reach (lakelands#1298), a read under the writer with every
right as `preceding` takes (lakelands#1597), the acts' reports and
preflights as the walks (lakelands#1127), the referred write's judge, its
rights and its bound as a second walk of that size (lakelands#1127
again), a larger format step (lakelands#1873): **+1 315 product, +1 608
specification.**

At the ×1.35 overrun record 126 shows, the low end is about +373 and
+743, and the high end about +1 775 and +2 171. The factor is shown only
as a range, and nothing below rests on it. The format step is counted
once: if record 127 moves the format too, its row is counted here or
there, not in both.

| | Product | Specification |
|---|---:|---:|
| count at `6cd4d3a2` | 121 943 | 211 678 |
| base | 122 000 | 212 000 |
| ceiling | 122 100 | 213 730 |
| room to the ceiling | 157 | 2 052 |
| this build, low to high | +276 to +1 315 | +550 to +1 608 |
| at ×1.35 | +373 to +1 775 | +743 to +2 171 |

The product side does not fit even at the low end. The specification
fits under the ceiling at both ends but not under the base, and its
high end at ×1.35 passes the ceiling. **Cutting comes first**
(`docs/budgets.md`). This record finds no cut in the core crates. The
diet inventory of both budgets is the round's sizing run, and these
numbers go into its one ask for the reserve. Should the reserve not
cover it, the operator names what waits. No ceiling is raised without
its recorded row.

The files the build owns, each on `origin/develop` at `6cd4d3a2`:
- `crates/lakelands-api/src/ontology.rs` (`constraint_reach`, and the
  check of the referred type's declarations);
- `crates/lakelands-api/src/expr/check.rs`, `crates/lakelands-api/src/expr/mod.rs`;
- `crates/lakelands-api/src/error/case.rs` (the reasons of `Beyond`);
- `crates/lakelands-store/src/writes/record.rs` (the judge at a write of
  either record, at the call that steps across edges);
- `crates/lakelands-store/src/writes/across.rs` (the step back judging a
  constraint, and its count against the ceiling);
- `crates/lakelands-core/src/rights.rs` (the referred writer's rights,
  if the grants' check is not already there);
- `crates/lakelands-store/src/erase.rs`, `crates/lakelands-store/src/remove.rs`,
  `crates/lakelands-store/src/purge.rs` (the acts' `breaches`);
- `crates/lakelands-core/src/conformance/checks/constraints.rs`, with
  `erase.rs` and `purge.rs` beside it;
- `docs/log-format.md` and `docs/log-format/lakes/`;
- `docs/refusals.md`.

## Open questions

Answered at the acceptance, each as recommended:

1. **A move of a read field is refused while a referring record would
   break.** *Recommended:* refuse, as above. The alternatives are to
   take the move and list what it leaves breaking, so the rule no longer
   holds, or to forbid every move of `f`, so the host cannot correct an
   account without legs.
2. **The step back counts against `max_set_changes`.** *Recommended:*
   share that ceiling, so one append has one bound for every walk across
   an edge it pays. A ceiling of its own would be one more member of the
   lake's config for one rule.
3. **The referred writer must read the referring type whole.**
   *Recommended:* keep it, as 055 does for a set's reader. A door that
   writes accounts under a narrow grant cannot move a read field, and
   its refusal tells it nothing.
4. **The acts' reports list the referring breaches.** *Recommended:*
   list them. A host that erases an account's unit learns which legs it
   left breaking, and the lookup is the one `references` makes. The cut
   is the alternative: about the lakelands#1127 share off the high end.
5. **The room.** The build does not fit the product room at either end.
   *Recommended:* count it in the round's one ask for the reserve, beside
   record 127.
6. **One format step with record 127.** *Recommended:* one step, the next
   format. Whichever record lands first writes the vectors and the kept
   lake of format 28, and the other joins it.

## Why

A rule the store does not hold is held at the doors a host remembers
(059). A host keeps an account's unit by `upsert`, and a leg's rule
reads it, so a constraint that reads only what no write moves would not
serve the host that asked. A constraint that reads the field one step
away, judged when the leg is written and again when the field moves,
holds the rule at every door and judges one record per leg write.

The cost goes where it is rare. A leg is written often and pays one
read. An account's unit moves seldom, and pays a step back over its
legs only when it moves, stopping at the first leg it would break.

A refusal on either side is decided from the declaration and the
grants before any value is read, so it tells no writer of a record or
a value it may not read.

The acts may take such a field, and they do not refuse, because a lake
must be able to give up what it may not keep. Their reports say what
they leave breaking, so the host sees it.

A migration of the referred type is refused rather than walked. A
type's migration should not have to judge every type that refers to
it. The host takes the constraint off and puts it back, and the
migration that puts it back judges every record.

## What it is not

- No general join: one step, one reference, one field.
- No path of two steps, and no path through a relation's links or a
  derived relation.
- No read of a type that is not marked `insert_only`, nor of a `verb`,
  `derived` or `writer` field.
- No set rule, and no aggregate over the records that refer to one
  (124, and 127 for a rule per group).
- No new refusal: `constraint_broken`, `not_granted`, `too_large` and
  `constraint_reads_beyond` as 059 and 055 have them.
- No new member of the constraint object, no new expression form, no
  new query language.
- No method of the store facade or of an engine trait.
- No walk of referring records at a migration of the referred type, nor
  at an act.
- Not built in this release.

## How it came to be

- Proposed on lakelands#2033: a constraint of a leg could not read its
  account's unit, and a set rule over the account that could read it
  grew with every leg booked on it. The first draft opened only the key
  and the source fields of an `insert_only` type.
- On 2026-12-12 the operator accepted the direction, and asked that the
  fields a host keeps on such a type be readable too. The decision went
  back for rework, since it means more code and questions of rights and
  of change, with the build later. This second draft opens authored and
  shared fields, refuses a move of one while a referring record would
  break, and decides the rights of the writer that moves it.
- On 2026-12-12 the operator accepted the second draft, with every open
  question answered as recommended, and granted its build room in the
  same round.
