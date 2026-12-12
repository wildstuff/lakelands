# 128 — A constraint may read a source field of the insert-only record its reference names

## What is decided

**Proposed** on lakelands#2033; not accepted, not built. It amends
`docs/decisions/059-a-type-declares-its-constraints.md`, which refuses
every path through a reference in a constraint. 059 carries a note that
names this record, and its rule is rewritten in place. Nothing of it is
built in this release. The record decides the rules and sizes the
build; the last sections say what it costs and what the operator is
asked.

A leg of a book entry is booked in its account's unit. The leg holds
`account`, a reference, and `unit`; the account holds `unit` and is
written once by its source. The rule is one comparison of one record:
`unit = account.unit`. Today a host holds it at its own door and reads
it again in its own verification, and a writer at another door of the
lake books one unit onto an account of another. A set rule over the
account (124) holds it, but reads every leg ever booked on that account
at each judge, so its cost grows with the account. This record lets the
constraint read the one field it needs.

### A constraint reads one step through a reference, onto a field its source writes once

`holds` may hold a path of one step, `r.f`, wherever it may name a
field of the record, where:
- `r` is a reference field of the declaring type;
- the type `r` names is marked `insert_only`
  (`docs/decisions/016-two-write-doors-by-origin.md`, "A type may be
  written once by its source"), is stored in this lake and is not
  borrowed (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`);
- `f` is a field of that type's key, or a stored field of
  `authority: source`.

The constraint object gains no member. The path is the one 055 reads
in a verb's `requires`
(`docs/decisions/055-a-path-steps-through-a-reference.md`), so the
expression language gains no form.

The narrow field is the point. The mark binds the source door alone: an
author's write of an authored field of an `insert_only` record is taken
as before, so an authored, `shared`, verb-written or `admits` field
(069) of such a record moves without a write of the record that refers
to it. A derived field moves with a declaration that computes it again.
A field of the key moves only by a re-key, and a source field only by
the one ingest that makes the record, by the fold's `initial` at that
make, and by the acts and migrations named below. Neither moves by any
write of any door. So a constraint that reads one is judged where the
write of its own record is judged, and nothing else has to be judged
for a field that cannot move.

### What the declaration refuses

The declaration refuses `constraint_reads_beyond`, naming the
constraint and what it reads, as 059 does, for a path:
- of more than one step;
- through a reference to a type that is not marked `insert_only`;
- through a reference to a borrowed type;
- onto a field that is neither of the key nor of `authority: source`:
  authored, `shared`, verb-written, derived, or one that admits a
  source;
- onto a field computed at the read, or outside the store;
- inside `previous`, `changed` or `preceding`, which read one record's
  write.

A set rule's `holds` keeps 124's own rule for its parent; this record
does not widen it.

Each refusal gets its own reason under `constraint_reads_beyond`, so
the message says which of these the author must change. A path onto a
field the referred type does not have is `unknown_field`, naming that
type, as in 055. An author who does not read `r`, or the referred
field, is refused `not_granted`, naming nothing, as for a field of the
record (059).

What a create can pass (059, "A constraint a create can never pass")
treats `r.f` as a field a create can send, since a create sends `r`:
the constraint is never `initial_breaks`, and `describe_type` tells `r`
as `required_at_create` where the constraint so asks.

### The referred type cannot move what such a constraint reads while the constraint stands

The rule that makes the path safe is a declaration of the other type,
so that type's declarations and migrations are checked as well. A
declaration or a migration of the referred type is refused when it
would leave a constraint of another type reading beyond:
- taking `insert_only` off;
- moving `f` off `authority: source`;
- converting, renaming, filling, re-typing or dropping `f`;
- a value type's migration whose renames reach `f`.

It is refused `constraint_reads_beyond`, naming the constraint and its
type, to an author who is told the constraint (059: one who reads every
field it reads). Any other author is refused `not_granted`, naming
nothing, so a refusal never tells of a constraint the author may not
know of.

The host removes the constraint first (a loosening, taken by
`declare`), changes the referred type, and adds the constraint again
by a migration of the referring type. That migration's preflight judges
every live referring record against the referred records as they now
are, and lists `breaches` as 059 does. The other road, a migration of
the referred type that walks every record referring to it, would make
each migration of a type pay for the constraints of every type that
refers to it. The road chosen leaves a walk where it is today.

A re-key of the referred type rewrites the references to the moved
records (059, "Every walk that changes stored records holds them").
That walk moves `r` on each referring record, so it judges the
constraint there already, with `r.f` read on the record re-keyed.

### A write is judged where it creates the record or moves what the constraint reads

A write of the referring record is judged by such a constraint when it
creates the record, or moves `r` or another field the constraint reads,
by the rules of 059. What a write may move is read from the
declaration, never from the values. `r.f` is no field of the record and
no write of it moves it.

The referred record is read under the writer's lock, at the head, with
what the same append has written laid over it, as 055 reads a path in
`requires`. An ingest that brings an account and its legs in one window
judges the legs against the account it brings.

A reference the write sends names a live record its writer is answered
(`docs/decisions/032-a-reference-names-a-live-record.md`); that is
judged before the constraint, in its own words. A reference the write
neither moves nor sends is not judged again (032), so a write that
moves `unit` on a leg whose account is retired reads that account as
it is stored. The values of a retired record stay, and a refusal for a
record the write does not name would stop every change to the old
records of a closed account. A reference that is null reads null, and
a field the referred record does not hold, or holds no more after an
erase, reads as not held: a comparison with it is false, as in every
condition of the lake (059). `account is null or unit = account.unit`
says what an optional reference holds.

A write that would break the constraint is refused `constraint_broken`,
naming the constraint, the type and the key of the record written. It
names neither the referred key nor a value. The write appends nothing.
An ingest under a constraint that `admit`s lets the record in, as 059
says.

`upsert_preflight`, a proposal's accept and a migration's preflight of
the referring type judge it by the same path.

### What the constraint reads, its writer must read

A writer that does not read `r`, the referred field `f`, and every
other field the constraint reads, is refused `not_granted` for a write
the constraint judges, whether the write would hold or not, as in 059.
This is decided from the declaration and the grants.

The referred record is read only where the writer is answered it. One
held from the writer (006), outside its `only` (051), or one whose `f`
a hiding lowers for it (104, 109) refuses the write `not_granted`,
whatever `f` holds. A refusal that depended on the value would tell
the writer of a field it may not read. At accept, the record must be
answered to both the proposer and the reviewer, and the field read by
both, as 059 decides for `preceding`.

So the constraint reads nothing its writer may not read, and a refusal
names nothing the writer is not shown. `describe_type` tells the
constraint only to one who reads every field it reads, `r.f` included.

### Retire, erase and migration of the referred type

**Retire.** Retiring a referred record moves none of its fields. No
standing referring record is judged again, and none needs to be: what
the constraint read still holds. No new write names the retired record,
by 032. A write that moves a field the constraint reads on a record
that still names it reads its last stored values, as above.

**Erase, take-back and purge.** An erase
(`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`),
a take-back (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`)
and a source's purge (`docs/decisions/039-a-source-is-retracted-as-one.md`)
can take `f` from a referred record, or the record itself. These acts
never refuse for a constraint, and they still do not: they exist so a
lake can give up what it must not hold, and a rule over other records
cannot keep it. Afterwards `f` reads as not held, and a record the act
removed reads as not there. A referring record that held is not
judged again until a write moves what its constraint reads. That write
is judged against what is left, and is refused unless the condition
says what it holds then (`account.unit is null or …`).

Each act's report already names, in `references`, the live records
left naming a record it removes. Its `breaches` lists, in the same way,
each constraint of a referring type that live referring records would
be left breaking: the constraint, its type, the count, and the first
keys its reader is answered. A reader who does not read every field the
constraint reads is not told it, as 059 says. The act is not refused.

**Migration.** A migration of the referred type that would move `f` is
refused while a constraint reads it, by the section above. A migration
of the referring type judges each live record with `r.f` read at the
head, and `breaches` lists what would break.

### The log format moves one step, the next format, shared with record 127

The constraint object gains no member and no node of the typed form
changes. Yet Appendix B of `docs/log-format.md` lists where a path steps
through a reference: a verb's `requires` and set values, a set's
`where` and a trigger's `when` (055). A constraint's `holds` joins that
list. A reader of format 28 would read `account.unit` in a constraint
as a member of a value, and judge the write by another rule. That is a
change of the format (`docs/log-format.md` §6), as 124's change to the
lists of Appendix B was.

The release that builds this record therefore writes **the next
format**, one step above 28. Record 127 (lakelands#2031) is written in
parallel. If it also adds a member to a declaration, or changes what a
declaration may hold, both land under the same next format, one step,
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
- the write reads the referred record by the read a verb's `requires`
  already makes under the writer (055);
- the acts find referring records by the lookup their `references`
  already makes.

Should the build find that one of these needs a method of the store
facade or an engine trait, it stops and asks the raise with its
measured need before it builds (`docs/budgets.md`).

### The conformance rows and the pages it changes

The suite gains, on every engine:
- the declaration: each refusal above, one row each, and the leg's rule
  taken;
- the other side: each declaration and migration of the referred type
  refused while the constraint stands, told and not told;
- the write: created holding, created breaking, `r` moved, `unit`
  moved, a null reference, a retired account, account and leg in one
  window, the refusal naming neither the account nor a value, preflight
  and accept;
- rights: `r` or `f` not read; the account withheld, outside `only` or
  `f` hidden, each `not_granted` whatever the value;
- the acts: an erase, a take-back and a purge of `f`, each leaving the
  leg standing, listed in `breaches`, and the next write refused;
- the format: the next format's vectors, and a lake of format 28 read
  and carried up.

Pages that would say it once built: 059 (rewritten here), 016's
`insert_only` section (taking the mark off may be refused), 055 (a
constraint's `holds` joins where a path steps), `docs/refusals.md`'s
`constraint_reads_beyond` row and its reasons, Appendix B of
`docs/log-format.md`, and the reports of 065, 115 and 039.

### What it costs to build

Each part is sized against shipped work of like kind: the net Rust lines
of their merges over the first parent, under the pathspecs of
`scripts/gates/core-size.sh`. The siblings are the constraint work that
059's history holds.

| Like | Product | Specification |
|---|---:|---:|
| a constraint's reach refused at the declaration (lakelands#1298) | +49 | +99 |
| `preceding` in a trigger's `when` (lakelands#1618) | +100 | +146 |
| `preceding` and the clock judged at a write, read under the writer with its rights (lakelands#1597) | +461 | +464 |
| a constraint held on every walk (lakelands#1127) | +345 | +406 |
| a log format step (lakelands#1920) | +69 | +201 |
| a log format step (lakelands#1873) | +115 | +233 |

**Low:** the reach opened and its other side (lakelands#1298), the write
reusing 055's path read (lakelands#1618), a small format step
(lakelands#1920): **+218 product, +446 specification.**

**High:** the reach (lakelands#1298), a read under the writer with every
right as `preceding` takes (lakelands#1597), the acts' reports and
preflights as the walks (lakelands#1127), a larger format step
(lakelands#1873): **+970 product, +1 202 specification.**

At the ×1.35 overrun record 126 shows, the high end is about +1 310 and
+1 623. The factor is shown only as a range, and nothing below rests on
it. The format step is counted once: if record 127 moves the format too,
its row is counted here or there, not in both.

| | Product | Specification |
|---|---:|---:|
| count at `6cd4d3a2` | 121 943 | 211 678 |
| base | 122 000 | 212 000 |
| ceiling | 122 100 | 213 730 |
| room to the ceiling | 157 | 2 052 |
| this build, low to high | +218 to +970 | +446 to +1 202 |

The product side does not fit even at the low end; the specification
fits under the ceiling but not under the base. **Cutting comes first**
(`docs/budgets.md`). No cut in the core crates is found by this record;
the diet inventory of both budgets is the round's sizing run, and these
numbers go into its one ask for the reserve. Should the reserve not
cover it, the operator names what waits. No ceiling is raised without
its recorded row.

The files the build owns, each on `origin/develop` at `6cd4d3a2`:
- `crates/lakelands-api/src/ontology.rs` (`constraint_reach`, and the
  check of the referred type's declarations);
- `crates/lakelands-api/src/expr/check.rs`, `crates/lakelands-api/src/expr/mod.rs`;
- `crates/lakelands-api/src/error/case.rs` (the reasons of `Beyond`);
- `crates/lakelands-store/src/writes/record.rs` (the judge at a write);
- `crates/lakelands-store/src/erase.rs`, `crates/lakelands-store/src/remove.rs`,
  `crates/lakelands-store/src/purge.rs` (the acts' `breaches`);
- `crates/lakelands-core/src/conformance/checks/constraints.rs`, with
  `erase.rs` and `purge.rs` beside it;
- `docs/log-format.md` and `docs/log-format/lakes/`;
- `docs/refusals.md`.

## Open questions

These are the operator's. Each has a recommendation.

1. **Only source and key fields.** An account's `unit` the host writes
   by `upsert` is authored, and an author may change it, mark or not.
   *Recommended:* keep the narrow field. The host ingests its accounts
   as their source, or declares `unit` `authority: source`. A wider
   field would need the reverse walk this record avoids.
2. **The acts' reports list the referring breaches.** *Recommended:*
   list them. A host that erases an account's unit learns which legs it
   left breaking, and the lookup is the one `references` makes. The cut
   is the alternative: about the lakelands#1127 share off the high end.
3. **The room.** The build does not fit the product room at either end.
   *Recommended:* count it in the round's one ask for the reserve, beside
   record 127.
4. **One format step with record 127.** *Recommended:* one step, the next
   format, whichever record lands first writes the vectors and the kept
   lake of format 28, and the other joins it.

## Why

A rule the store does not hold is held at the doors a host remembers
(059). A field written once by its source does not move under the
record that refers to it, so a constraint that reads it judges one
record at one write and stays true after. That is the same reach 059
gives a constraint over its own fields. Only the source and key fields
of an `insert_only` type qualify, because the mark binds the source
door alone; every other field of such a type moves under an author's
write.

The acts may take such a field, and they do not refuse, because a lake
must be able to give up what it may not keep. Their reports say what
they leave breaking, so the host sees it.

A declaration of the referred type is refused rather than walked. A
type's migration should not have to judge every type that refers to
it; the host takes the constraint off and puts it back, and the
migration that puts it back judges every record.

## What it is not

- No general join: one step, one reference, one field.
- No path of two steps, and no path through a relation's links or a
  derived relation.
- No read of a type that can change, nor of an author's field of an
  `insert_only` type.
- No set rule, and no aggregate over the records that refer to one
  (124, and 127 for a rule per group).
- No new refusal at the write: `constraint_broken` as 059 has it.
- No new member of the constraint object, no new expression form, no
  new query language.
- No method of the store facade or of an engine trait.
- No reverse walk of referring records at a migration or an act.
- Not built in this release.

## How it came to be

- Proposed on lakelands#2033: a constraint of a leg could not read its
  account's unit, and a set rule over the account that could read it
  grew with every leg booked on it.
