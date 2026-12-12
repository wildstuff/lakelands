# 124 — A type may declare a rule over the records that share a reference, and the lake judges it when the caller's write ends

## What is decided

**Accepted** on lakelands#1947 with lakelands#1955 (2026-12-10, by the
operator), for 0.38.0 (lakelands#1977). Nothing of it is built yet; the
build is filed under lakelands#1977. The reserve was answered on
lakelands#1977 the same day: cuts alone, with no new reserve, so
`highest` and `lowest` wait for the next round and the set rule is built
without them.

A constraint of
`docs/decisions/059-a-type-declares-its-constraints.md` reads one
record: its fields, its previous state, the write's clock, and the
record before it in its series (`preceding`). Some rules are about
several records at once. Here are two of them:

- the records that point at one parent hold values that add up to a
  value, either zero or a field of the parent;
- there are at least *n* such records.

A host that keeps such a rule today keeps it at its own door. A writer
that goes past that door, through another door of the lake, appends a
set of records that breaks it. Double-entry bookkeeping is the example
that shows it: the legs of one entry sum to zero, and an entry has at
least two legs. The record decides it without that domain. It states
the rule over records, fields, references and the caller's write.

A second rule reads one value of many records. A record's field is
above every value of that field that the lake already holds, as an
entry's number is above every number the book holds. `preceding` gives
the record before by an order field. It does not give the highest
value when records arrive out of order (lakelands#1955).

The words used below:

- A **set rule** is a constraint that names a reference field of its
  type in `over`.
- A record's **parent** is the record that the `over` field names.
- The **set** of a parent is every live record of the declaring type
  whose `over` field names that parent.
- A **unit** is the writes of one call that the lake accepts or refuses
  whole. Each door's unit is listed below.

### A set rule is a constraint of the type that holds the reference, with one more member

A set rule is declared on the type whose records point at the parent,
in that type's `constraints`. It takes 059's form, with one member
more:

```json
{ "name": "legs_balance",
  "over": "entry",
  "holds": "sum(amount) = 0 and count() >= 2",
  "description": "The legs of one entry sum to zero, and an entry has at least two." }
```

- **`over`** names a field of the declaring type whose kind is
  `reference`.
- **`holds`** is a condition of
  `docs/decisions/017-one-expression-grammar.md`, read once per
  parent, over that parent's set. It is read as a view's measure is
  read over a group. The aggregates `count`, `sum`, `min`, `max`,
  `avg`, `first` and `last` stand in it. Their arguments read the
  fields of each member, and they answer an empty set by their own
  rules: a `count` or `sum` of none is 0, and a `min`, `max` or `avg`
  of none is null. Inside an aggregate, a path one step through `over`
  reads the parent's stored field, as it does outside one:
  `sum(if(provider = entry.provider, 0, 1)) = 0` (lakelands#2032).
- **Outside an aggregate**, `holds` reads only literals and the parent's
  stored fields, through the `over` field, one step:
  `sum(amount) = entry.total`.
- **The rest of 059's members** keep their meaning: `name`,
  `description`, `at_ingest`. A set rule is not in the schema hash.

No new language comes with it. The set of functions does not grow for
a set rule. A set rule lets the aggregates, which today stand only
where a group is read, stand in one more place.

It is declared on the type that holds the reference, not on the parent:

- A set is defined by that reference.
- A parent type may be pointed at by many types. Each of them states its
  own rule over its own records.
- A rule on the parent would need to name the type and the field it is
  pointed at from. That is the `over` of the declaring type, written
  from the other end.

### The set is every live record that shares the reference, never the records of one window

The set of a parent is read at the head. The unit's own writes are laid
over the head, as a write's `preceding` already reads them. Every live
record of the declaring type whose `over` names the parent is a member:

- a member written in an earlier unit;
- a member written in this unit;
- a member's earlier version, which the unit rewrote, read as its new
  state.

Members leave the set in these ways:

- A member that is retired, or whose `over` the unit points at another
  parent, is no member. A unit that moves a member from one parent to
  another touches both sets, and both are judged.
- A member taken back under
  `docs/decisions/065-part-of-a-source-may-be-taken-back.md` is no member from
  the act on, as any record taken back is not held.
- A member erased under
  `docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`
  stays a member. An erasure never takes a key or a reference field. Its
  erased fields read as not held, and the aggregates pass over them as
  they pass over any null. A rule that needs every value held says so:
  `count(amount) = count()`.

A set is never "the records of one window".
`docs/decisions/016-two-write-doors-by-origin.md` keeps the window the
store's own: a host cannot make two records share one, and no answer
turns on how the store cuts its windows. A rule over a window would
turn on that cut. A rule over every held record that shares the
reference turns on nothing but the records.

So **balanced** means this: after every unit that touches the set, the
whole set holds the rule. Members written in two units are judged
together. A later unit that adds one member to a balanced set is judged
over the old members and the new one. If the set no longer balances, it
is refused. A set the caller builds across two units must hold the rule
after each of them.

### A set rule is judged once, at the end of the unit, under the write

A set rule is judged under the write, as 059 judges a constraint. It
runs after the unit's last write is judged alone and before the unit is
appended. It is judged once for each parent the unit touches. A unit
touches a parent where it does one of these:

- writes, retires or moves a member of the parent's set;
- writes the parent itself, where the rule reads a field of the parent.

A parent the unit does not touch is not judged. So a lake that already
holds a broken set, through `admit` or an act, keeps serving reads, and
the next unit that touches that set is judged. A set whose parent is
retired is not judged: by
`docs/decisions/032-a-reference-names-a-live-record.md`, no write names
that parent again.

A judge reads every member and every field the rule reads. Any of these
is refused `not_granted`, as 059 refuses a constraint that reads a field
the writer may not read:

- a member the writer is not answered, under an `only` grant of
  `docs/decisions/051-a-grant-may-admit-only-some-records.md`;
- a field the writer may not read;
- a field of the parent the writer may not read.

Then no refusal turns on what the writer cannot see. A writer kept to
part of a set cannot write into it.

### The unit at each door

| Door | Unit |
|---|---|
| `upsert`, `retire`, `link`, `unlink`, a verb's `call`, `accept` | the one record it writes |
| `accept_many` | the list, which `docs/decisions/117-several-proposals-are-accepted-as-one.md` accepts as one append, all or none |
| `ingest`, `ingest_with` | the call, where record 125 makes one ingest call all or none |
| a migration, `apply` | the walk of 059: every set the change reaches |

The store's own batching of record writes
(`docs/decisions/073-record-writes-share-one-append-in-a-batch.md`) is never
a unit. Each write in such a batch is its own caller's unit, judged
alone over those before it.

A unit of one record cannot build a set that needs two members. A host
whose rule says `count() >= 2` writes the set through `accept_many`, or
through an ingest call that record 125 makes whole. No write door of
many records is added this round (see the open questions).

**Ingest depends on record 125.** Lakelands#1948 asks record 125 to
answer whether one ingest call is all or none. This record does not
decide that question. It assumes the answer is yes, at least where the
caller asks for it.

- **Where the call is whole,** the set rule is judged at the call's end,
  over the sets the call touched. A call cut into several windows is
  still one unit, so 016's sentence stands: the rule is judged over the
  caller's call, never over a window.
- **Where record 125 answers no,** a record of a type with a set rule
  `at_ingest: refuse`, or of that rule's parent type, is refused `set_rule_needs_whole_call` at the
  ingest door, naming the rule. That refusal keeps any answer from
  turning on the store's cut.

`at_ingest: admit` keeps 059's meaning: the ingest writes and is not
judged, and the next unit at another door that touches the set is
judged.

### The refusal names the rule, the type and the parent, never a value

A broken set rule refuses the whole unit with a new `Case`,
`set_rule_broken`. Its members are:

- `constraint`, the rule's name;
- `ty`, the declaring type;
- `parent`, the parent's type and key.

It names no member's value, no sum and no count. A writer that reads the
set can read them for itself. A writer that may not read them was
already refused `not_granted`.

It is a case of its own, apart from `constraint_broken`, because the
key it names is the parent's, not the key of a record the unit wrote.
Where several parents break, it names the first in key order of the
parent type.

Each door answers it as follows:

- **`accept_many`** wraps it in `Error::Accepting`. The `index` is the
  last proposal of the list that touched the set.
- **An ingest refused whole** answers it for the call.
- **The REST door** answers it with the status and body that
  `constraint_broken` gets. Its members are carried as that case's
  members are.
- **The remote door, the client,** maps the body back to the same
  `Case`, so a host sees one answer whether it holds the store or
  calls it.
- **MCP** answers it as a tool error that names the same three members.

Every door gets its row in `docs/refusals.md`.

The acts of 065 and 115 never refuse for a set rule, as they never
refuse for a constraint. Their report lists each set rule a set is left
breaking, with its parent, beside the constraints it lists today. The
next unit that touches that set is judged.

### At the declaration, a set rule is checked as 059 checks a constraint, plus its own refusals

A declaration of a set rule is refused `constraint_reads_beyond`,
naming the part, where:

- `over` names no field of the type, or a field that is not a
  `reference`;
- `over` names a reference to a borrowed type of
  `docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`.
  Its parent is answered by another lake, so its set's judge would
  rest on another log;
- `holds` reads a member's field outside an aggregate;
- `holds` reads a parent's field outside one step through `over`, or a
  field of the parent that is computed at the read;
- `holds` reads `previous`, `changed`, the write's clock, `preceding`,
  `highest` or `lowest`. These read one record's write, and a set has
  none.

An aggregate in a constraint without `over` is still refused
`aggregate_here`, as today.

**A rule no set can pass is refused.** 059 refuses a constraint that
no create can pass. A set rule is refused where no set passes, an empty
set included: `count() < 0` is refused. A set rule that a set of one
cannot pass, such as `count() >= 2`, is admitted. A unit may hold
many members. The declaration's answer tells the host which doors can
write such a set.

**Added or tightened by a migration.** As 059 says for a constraint:

- a set rule added to a type that holds records, or changed, needs a
  migration (`constraint_needs_migrate`);
- the migration walks every parent that has members and judges its
  set;
- a broken set refuses the migration `constraint_left_broken`, with
  sample keys that are parents' keys.

A changed `over` is a new rule.

**Judged without being written.** `upsert_preflight`, `judge` and
`apply_dry_run` judge a set rule as the write would, over the unit they
are shown:

- for a lone record, that record over the head;
- for a dry run of a list, the list.

A dry run answers `set_rule_broken` or `not_granted` as the write
would. It is never answered by a later write.

### The highest or lowest held value is a function of the record's stream, and it waits for the next round

It waits for the next round (the reserve answer on lakelands#1977); what
follows is the shape it takes then.

Two functions are added to the closed set of 017, `highest` and
`lowest`: `highest(f, match…)` and `lowest(f, match…)`.

**What they answer.** `highest` answers the greatest `f`, and `lowest`
the least `f`, among the live records of the record's type, other than
this one, that hold this record's value in each `match` field. Records
the unit wrote earlier are laid over the head, as `preceding` lays
them. Where no such record holds `f`, the answer is null.

**Where they stand.** In a constraint without `over`, and in the `when`
of a trigger on a type that is no view, exactly where `preceding`
stands. Anywhere else they are refused `preceding_here`, as `preceding`
is there; that case gains the function's name as a member, so its text
names the one called.

**Arguments.**

- `f` is a path of one identifier, naming a field of an ordered kind:
  number, decimal, text, date-time or date.
- Each `match` is a path of one identifier, naming a text or reference
  field. Any other match is refused `preceding_unlooked`, as a
  `preceding` match is.

**The record's stream** is the same notion as `preceding`'s series: the
records of the type that hold this record's values in its match
fields. With no `match`, it is the type's one stream. That agrees with
lakelands#1954, which lets `preceding` with no match field read the
type's one stream.

The user story's rule is then:

```json
{ "name": "number_rises",
  "holds": "highest(number) is null or number > highest(number)" }
```

**Not the same as `preceding`.** `preceding(f, by…)` answers `f` on the
record just below this one by `by`. `highest(f…)` answers the top of
`f` over the stream, whatever order the records arrived in.

**On a type that is not `insert_only`.** A rewrite or a retirement can
lower a stream's highest value. The answer is read over the live
versions at the head every time. No running maximum is kept, so none
goes stale.

**Built this round.** It is small, it shares the log format step below,
and the user story of lakelands#1977 needs it. If the room of the open
question below is short, it is the part that waits, because nothing
else rests on it.

### What a judge costs, per engine

**A set.** A parent's set is one lookup of the exact-text index, which
every engine keeps on reference fields: the store looks up the records
that reference a key
(`docs/decisions/057-an-exact-text-index-is-kept-where-it-is-looked-up.md`).

- **mem:** its map from a value to its keys.
- **sqlite and pg:** the index table, keyed by type, field and value.

On every engine the judge then reads each member's latest state. A
judge costs time in proportion to the set's size, per parent touched,
per unit. The unit's own members are found in the unit's pending
writes, as `preceding` finds them.

That is cheap for a set of a few members, such as an entry's legs. It
is costly for a set of millions, such as an account's postings. A set
rule is for the first. A rule over the second is a kept view's work,
not a write's, and this record does not make it one.

**`highest` and `lowest`** cost what `preceding` costs, because they
read the same stream:

- **With `f` named in `sort_index.<type>`**
  (`docs/decisions/041-a-sorted-page-reads-its-page.md`), each engine
  reads its order index from the top, or from the bottom for `lowest`.
  The first record of the stream that is live and answered is the
  answer.
  - With no `match`, that is the first row that fits.
  - With a `match`, it passes over rows of other streams in pages that
    grow eightfold, as `preceding`'s read does.
- **Without that index,** the judge reads the whole stream:
  - with a match, through the exact-text index of the match field;
  - with no match, the whole type.

The declaration does not refuse a `highest` without the index. The
host's lever is the `sort_index` setting, which is logged as any
setting is.

A type that is not `insert_only` costs the same. The index rows follow
each record's latest state, as 041 keeps them.

### The declaration moves the log format one step

**Format 28.** 059's constraint object in a `type` declaration gains
the member `over`. Appendix B of `docs/log-format.md` closes where an
aggregate stands and which functions a declaration may call. A set
rule's aggregates and the functions `highest` and `lowest` change both
lists. The two parts move the format one step together, from 27 to 28.

A reader refuses either on an event of an earlier format as damage.
Lakes of formats 23 to 27 are read, and are carried up to 28 by a
writer's open. If record 125 moves the format in the same release, the
two share one step.

The release that carries it therefore carries:

- the format-28 vectors;
- the format-27 vectors kept;
- a kept lake of format 27 under `docs/log-format/lakes/`.

### It costs no seam method, one log format step, and room the budgets do not have

**Seam width.** The width stands at 116 of 116 at `31652f33`. No part
needs a method:

- **A set** is a `Scan` with `equal` on the `over` field, which every
  engine answers today.
- **A stream's top** is the order read that `preceding` and `in_force`
  already use (`at_or_below`), without its upper bound.
- **The unit's pending writes** are the store's own. They never cross
  an engine trait.
- **The doors** gain no catalog entry. The refusal is a `Case`, and a
  `Case` is not a method.

**Size.** Each part is sized against shipped work of like kind. Those
were measured as the net Rust lines of each merge over its first
parent, under the pathspecs of `scripts/gates/core-size.sh`. The
lakelands#N in each row is the pull request or issue that was measured.

The declaration of a set rule: `over`, the shape of `holds`, its
refusals and the check that no set can pass:

| Like | Product | Specification |
|---|---:|---:|
| a type declares its constraints, the base of 059 (lakelands#1122) | +404 | +556 |
| a constraint's reach, refused at the declaration (lakelands#1298) | +49 | +99 |
| this part: the constraint shape exists, so only `over` and the group reading are new | +200 | +300 |

The judge at the unit's end: the set read, the parent's fields, the
rights and `set_rule_broken`:

| Like | Product | Specification |
|---|---:|---:|
| `preceding` and the clock in a constraint, judged at the write (lakelands#1597) | +461 | +464 |
| this part | +300 | +350 |

The walk and the migration:

| Like | Product | Specification |
|---|---:|---:|
| a constraint holds on every walk (lakelands#1127) | +345 | +406 |
| this part, on that walk | +120 | +200 |

The units of `accept_many` and of a whole ingest call:

| Like | Product | Specification |
|---|---:|---:|
| `accept_many` of a declaration (lakelands#1821) | +88 | +104 |
| `accept_many`'s repeat and scope (lakelands#1840) | +71 | +167 |
| this part | +60 | +120 |

`highest` and `lowest`:

| Like | Product | Specification |
|---|---:|---:|
| `preceding` in a trigger's `when` (lakelands#1618) | +100 | +146 |
| this part, two directions over one read | +130 | +180 |

The log format step from 27 to 28:

| Like | Product | Specification |
|---|---:|---:|
| `asked_through`, 25 to 26 (lakelands#1920) | +69 | +201 |
| the `#<n>` key, 24 to 25 (lakelands#1873) | +115 | +233 |
| this part | +90 | +220 |

The other parts are outside the core crates and no core budget counts
them:

- the REST mapping and the client's mapping, in the server and client
  crates;
- the vectors, the kept lake and the pages.

**The sum.**

| | Product | Specification |
|---|---:|---:|
| the parts | +900 | +1 370 |
| without `highest` and `lowest` | +770 | +1 190 |
| count at `31652f33` | 120 836 | 211 499 |
| ceiling | 121 000 | 211 500 |
| room | 164 | 1 |

These parts are estimates, and shipped work has run past its estimates.
The reserves of `docs/budgets.md` were reckoned per pull request
×1.35. At that factor the parts would be about +1 215 and +1 850. The
factor is shown here as a range, and nothing below rests on it.

**Cutting comes first.** lakelands#1977 names three cuts:

| Cut | Product | Specification |
|---|---:|---:|
| lakelands#1958, conformance checks through one helper and builders (the October estimate, re-measured before it starts) | 0 | −2 900 to −3 400 |
| lakelands#1960, the fold orders a type's fields once | −100 to −135 | 0 |
| lakelands#1961, the store's pub items with no outside user narrowed, and the dead ones deleted | not yet measured | 0 |

**What is left after them,** at the low end of each cut:

- **Specification:** 211 499 + 1 370 − 2 900 = 209 969. That is under
  211 500 with about 1 500 to spare, and under it at the factor too
  (210 449). The specification is paid by lakelands#1958 alone.
- **Product:** 120 836 + 900 − 100 = 121 636. That is over 121 000 by
  636, or by about 950 at the factor. It is paid only if lakelands#1961
  measures that much. The review that found its 98 items gave no line
  count, so that is not known today.

Record 125 measures its own build against the same room. The reserve
was answered once, over both records, on lakelands#1977: cuts alone.
This round builds the parts without `highest` and `lowest` (+770 /
+1 190), paid by the cuts.

The decisive reason the rule of
`docs/decisions/047-a-ceiling-is-raised-by-a-recorded-rule.md` asks
for is item 1: the code carries a contract that a host depends on to
run on a lake, named in its issue. The contract is this: a rule over
records written together holds whoever writes them, through whichever
door. Item 2 is the cuts above. Item 3 is the measured size of the
pull requests that build it. Item 4 is the row each of them adds.

## Open questions

- **The product reserve: cuts alone, a new reserve, or both.**
  **Answered (2026-12-10):** cuts alone, no new reserve.
  **Superseded (2026-12-10):** the operator replaced "cuts alone" with a
  one-time product raise, 121 000 → 122 100
  (https://github.com/wildstuff/lakelands/issues/1977#issuecomment-7580756656).
  Recommended: both. Land the cuts first. Grant a product reserve of
  121 000 → 121 500, drawn on only for what lakelands#1961 does not
  pay. Grant no specification reserve, since lakelands#1958 pays it.
  The operator answers it once on lakelands#1977, after record 125 is
  measured.
- **Whether `highest` and `lowest` are built this round.**
  **Answered (2026-12-10):** they wait for the next round. Recommended:
  yes, as decided above. Should the answer on the reserve be "cuts
  alone" and lakelands#1961 measure under about 770 product lines,
  they are the part that waits for the next round. The set rule stands
  without them.
- **A write door of many records, so that a set of two can be written
  outside `accept_many` and ingest.** Recommended: no, not this round.
  The user story writes an entry and its legs in one call, which is an
  ingest call once record 125 makes it whole. A new door is a catalog
  entry and a contract of its own. If a host asks for it, it is a
  record of its own.
- **Record 125's answer to all or none for one ingest call.** This
  record depends on it and does not decide it. Recommended: yes, at
  least where the caller asks. If the answer is no, the fallback above
  stands: `set_rule_needs_whole_call` at the ingest door, and no set
  rule is judged over a window.

### What it changes in 059 and 016

**059.** Once this record is accepted and built, 059 says that a
constraint with `over` is a set rule, and that it is read over its set
as this record says. 059's members, its refusals and its walks stand.

**016.** "No rule is judged over a window" stands word for word. Its
paragraph names the caller's ingest call as the unit a set rule is
judged at, apart from the window.

The pull request that builds this changes those texts, not this record.

### The pages that would say it once it is built

The pull requests that build it change these pages. This record changes
none of them:

- **`docs/refusals.md`:** `set_rule_broken`, with its members and text,
  and `set_rule_needs_whole_call` if record 125 makes it needed.
- **`docs/hosting.md`:** a rule over several records, with the unit
  each door judges it at, and its cost per set's size.
- **`docs/rest.md`:** the refusal's body.
- **`docs/glossary.md`:** set rule, parent, set, unit.
- **`docs/log-format.md`:** `over` and the functions `highest` and
  `lowest`, as format 28.
- **059 and 016,** as above.

## Why

A rule the lake can state over its own records belongs in the lake.
A host that keeps it at its own door keeps it for the writers who pass
that door. Every other door appends what the rule forbids, and the log
then holds a state no reader can trust without checking it again.

Reading the set as every held record that shares the reference, and not
as the window's records, is what keeps the rule a fact about the
records. A window is the store's choice. Two hosts writing the same
records could be cut differently, and one would be refused where the
other was not. A set is the same set at every door, on every engine and
in every replay.

Judging at the end of a unit the caller chose is what makes a set of
many records writable at all. Judging after each record would refuse
the first leg of every entry. Judging at the store's window would make
the answer turn on the cut. The caller's unit is the only boundary that
is both all or none and the caller's own.

Declaring it on the type that holds the reference keeps it 059's
constraint, with one member more. There is one place to look, one walk,
one migration rule and one dry run. The aggregates it reads are the
ones a view already reads over a group.

`highest` reads the stream `preceding` reads, at the cost `preceding`
pays. A rule that needs the top of a stream should not pay for a
running maximum that a rewrite would leave stale.

## What it is not

- **Not a rule over a window.** No answer turns on how the store cuts
  its windows.
- **Not a join.** A set rule reads its members and its parent's stored
  fields, one step through `over`, and nothing beyond.
- **Not a rule across lakes.** No set over a borrowed reference, and no
  parent answered by another lake.
- **Not a kept aggregate.** A set is read again at each judge. A sum
  over a set of millions is a kept view's work.
- **Not a transaction across calls.** A set built across two units holds
  the rule after each of them.
- **No new write door.** A set of two is written by `accept_many`, or
  by an ingest call made whole by record 125.
- **No new language.** One member, `over`, and two functions in the
  closed set of 017.
- **No refusal of an act.** Taking back and erasing never refuse for a
  set rule, and their reports name the set left breaking.
- **No value in a refusal.** `set_rule_broken` names the rule, the type
  and the parent, never a sum or a count.
- **Not a domain feature.** Nothing in it knows an entry, a leg or a
  ledger. Those are the example, not the contract.
