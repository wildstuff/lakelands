# 131 — A relation may hold its target, and a purge that would strand it is refused whoever asks

## What is decided

**Accepted** on lakelands#1851 (2026-12-14, by the operator), in the epic
lakelands#2125. Its open questions are answered as recommended: `holds`
is declared per relation and false by default; a value take-back that
retires a record obeys the same rule in the same build, a forgetting
does not; and the `unshown` flag stays beside the shown counts. It is
built in 0.40.0, with lakelands#1907.

A purge retires every live record one source brought in
(`docs/decisions/039-a-source-is-retracted-as-one.md`). The records of
other hands that still name a record it takes are left behind, naming a
retired record. Record 039 decided that such a reference is reported and
never refused, and that a host with a stricter rule reads the report and
does not purge. Since record 116, a principal may ask that report too.
The report then keeps only the references that principal is shown. A
host that judges "would this purge strand a record?" from a principal's
report misses every reference the principal cannot see, and would let
the purge go ahead. So a host that holds the stricter rule has to ask
the host-wide report and keep a rule of its own. That works around
visibility to keep an integrity rule, and the store answers it
differently depending on who asks.

This record moves the stricter rule into the store, where it is
declared. A relation may say that it **holds** its target. A purge that
would leave a live record naming a retired target over such a relation
is refused. The act judges this alone, whoever asked the preflight, and
a principal's preflight is refused on the same rule. The refusal names
only what the asker is shown, and says in one flag, without a count,
that records it is not shown hold the purge too.

### 1. The rule: a relation may hold its target

**The declaration.** `RelationDecl` gains one member, `holds: bool`,
false by default and left out of the wire when false. A relation that
holds its target says that the record carrying the reference depends on
the target: a purge may not retire the target out from under it.

- Only a relation with a stored carrier can hold. That is a relation
  carried by a `via` field, alone or over an array of keys
  (`docs/decisions/091-a-field-carried-relation-over-an-array-of-keys-yields-one-edge-per-key.md`),
  or a relation carried by link records
  (`docs/decisions/035-a-link-is-a-record.md`). A derived relation
  (`docs/decisions/044-a-relation-may-be-derived-from-matching-values.md`)
  stores no edge, so nothing is left naming a retired record. A relation
  whose target is borrowed from another lake
  (`docs/decisions/123-a-lake-may-borrow-a-type-of-another-lake-and-that-lake-answers-it.md`)
  names records this lake never purges. Declaring `holds` on either is
  refused at the declaration, with a new case, `relation_cannot_hold`
  (`type`, `relation`).
- `holds` is not part of the schema hash. It changes no stored shape
  and nothing the fold computes. It governs only the purges after it, as
  `authority` governs only the writes after it. Declaring it, or taking
  it back, is a declaration change with a plan
  (`docs/decisions/062-a-change-plans-before-it-acts.md`) and needs no
  migration. A relation that comes to hold while records already name
  retired targets refuses nothing about the past.
- The relation is named as the schema names it: the referring type, the
  type that declares the relation, and the relation's name. For a
  relation carried by links, the links of its link type are the
  referring records, as they are in the report today.

**What strands.** A purge strands a record over a holding relation when
the record is live, the purge does not take it, and it names a record
the purge takes: its `via` field holds that record's key, alone or as
an element of an array, or it is a link record with an end the purge
takes. This is the same relation the report's `references` already
counts. A record the purge takes itself, a retired record, and a link
the source brought in, which the purge takes along, strand nothing. A
restricted record strands like any other: the act belongs to the host.

**The act refuses.** `purge_source` judges stranding over every holding
relation at its first turn, under the writer, over the selection it
takes. That is the same place where it judges a record another hand has
come to hold. A purge that strands one record is refused whole and
appends nothing. A new case, `purge_strands`, carries:

| Field | Meaning |
|---|---|
| `source` (SourceId) | the source purged |
| `type` (TypeName, optional) | the one type the purge was of |
| `held` (list of `PurgeReference`) | per holding relation, in type then relation order, the records it strands: the referring type, the relation, how many, and the first ten in key order, the same entry the report's `references` carries |
| `unshown` (bool) | records the asker is not shown are stranded too; see § 2 |

The refusal's sentence names each relation and its count, and the
remedy: retire or repoint the referring records, take the `holds` off
the relation, or purge again once they are gone. Its order among the
act's refusals: a stale id first, then `purge_shared`, then
`purge_strands`, then `too_large`. A shared record refuses the purge
whatever it strands, and what a purge sets off is counted only for a
purge that may run.

**What does not change.** A relation that does not hold is reported as
record 039 says, never refused. A retraction the host owes is not held
back unless the lake declared that it is. Retiring a referenced record
through the doors stays allowed
(`docs/decisions/032-a-reference-names-a-live-record.md`). `holds` binds
the purge, the source's take-back as one act, and nothing else (but see
open question 2).

### 2. The same rule whoever asks, and nothing leaks beyond one bit

**The act has no principal.** `purge_source` is the host's alone (116),
so the rule it applies cannot depend on a principal: it reads every
live record. Its `purge_strands` is the host's answer, with every
relation and every count. That is right for the host, which sees
everything. It is wrong to relay to a person, as the act's other
bookkeeping is (116, "What it is not").

**A preflight is refused as the act would be.** Both preflights
(`LakeStore::purge_preflight`, the host's, and
`Catalog::purge_preflight`, a principal's) select through the same
function as the act. They judge stranding by the same predicate over
**every** live record, never only over the ones the asker sees. Whether
a preflight is refused for stranding does not depend on who asks. That
is the point of this record. The fields of the refusal do:

- **Asked by the host**, the preflight is refused with the act's own
  fields.
- **Asked by a principal**, `held` keeps an entry only for a relation
  the principal is shown, on a type it is shown, and counts and names
  only the referring records it is answered. This is the cut the
  report's `references` gets today (116). An entry left with no record
  is dropped. `unshown` is true when any stranded record was left out:
  a record it is not answered, a relation or type it is not shown, or
  a type secret to it (lakelands#1902). It is the only thing said about
  those records. There is no count, no type and no relation, and the
  flag is one per refusal, not per relation.

**Why one bit is acceptable, and no count is.** Referential integrity
over records the asker cannot see is unavoidable. If those records did
not block the preflight, the preflight and the act would disagree, and
a host would act on an answer the store then refuses. That disagreement
is the fault this record removes. So the refusal itself tells the asker
one thing about records it is not shown: that some exist. It cannot do
less. A count would tell more, how many records it may not read point
at the source, and could be read again after each change the asker
makes to learn their number. The flag says only what the refusal
already says. This is the rule lakelands#1907 asks for ("counts only
shown records"), so the two issues are built as one story: a refusal
reveals no more than the asker's own reads would, beyond the one bit
that the refusal is.

`unshown` is not `beyond_sight`. `beyond_sight` (116) is decided by the
grant and the declaration alone, never by the rows, and sits on an
answered report. `unshown` depends on rows, and it appears only on a
refusal that the rows have already made unavoidable. The record keeps
the two names apart so neither one's guarantee is weakened.

### 3. Preflight and act agree, and the report id binds no reference

- **A preflight that answers** found nothing stranded over a holding
  relation, among every live record. Its `references` still list what
  it would leave over the relations that do not hold, cut to the asker
  as today. A preflight never answers a report that a holding relation
  would refuse, so the host need not search the report for one.
- **The report id is unchanged.** It is the position the report was
  read at, plus a digest of the selection (039, 116): the host's id,
  whoever asked. It binds the selection, not the references into it.
  A record that comes to name the selection after the report is a write
  elsewhere, and does not make the id stale. The act judges stranding
  again at its first turn under the writer, against the head. A purge
  repeating a clean report's id is refused `purge_strands` if a holding
  reference was written since, not `purge_report_stale`. The id says
  that the selection is the one reported. The rule says that taking it
  strands nothing now. That is how the act already treats a record
  another hand has come to hold.
- **A narrower principal's report cannot open the act.** The preflight
  that answered a narrowed principal judged stranding over every record,
  so it could not have answered while a hidden reference held. And the
  act judges again in any case. A host may take a report from whoever
  it likes. The act refuses on the store's rule, never on the report's
  word.
- **The host's door.** A host that words a refusal for a person relays
  the refusal of that person's preflight, not the act's. The act's
  refusal carries the host's counts. A host door that runs the act on a
  person's behalf asks the person's preflight first and relays that
  refusal. Should the act still refuse after a clean preflight, because
  a holding reference was written in between, the host says that the
  purge was refused and asks again, rather than relaying the act's
  counts.

### 4. The refusals, and the checks the suite must prove

**Refusals.** `docs/refusals.md` gains two rows in `Case`, written by
the build from `case.rs` as every row is:

- `purge_strands` — `source` (SourceId), `type` (TypeName, optional),
  `held` (list of PurgeReference), `unshown` (bool). A purge that would
  leave a live record naming a record it takes, over a relation that
  holds its target.
- `relation_cannot_hold` — `type` (TypeName), `relation`
  (RelationName). `holds` declared on a relation with no stored carrier,
  or one whose target is borrowed.

`PurgeReference` becomes a parameter type of the page, beside the
other structured fields.

**Conformance checks.** In the suite's `stranded` module, which runs on
every engine:

- `PURGE_REFUSED_WHERE_IT_STRANDS`: a purge whose source's partner is
  still named by an author's bill, over a relation that holds, is refused
  `purge_strands`. The refusal names the relation and the count, and the
  head does not move. The same purge over a relation that does not hold
  runs, and its report lists the reference (039 stands).
- `PURGE_STRANDS_WHOEVER_ASKS`: the acceptance's test. A bill the asking
  principal is not answered, because its rows are narrowed, still
  refuses that principal's preflight. The refusal has `unshown` set, an
  empty `held`, and no count or key of the bill. The host's preflight
  and the act are refused with the bill counted. The same holds where
  the bill's type is one the principal is not shown.
- `PURGE_STRANDS_COUNTS_ONLY_SHOWN`: with one bill the principal is
  answered and one it is not, its refusal counts one and sets `unshown`.
  The host's counts two.
- `PURGE_STRANDS_AFTER_ITS_REPORT`: a clean preflight's id, repeated
  after a holding reference is written, is refused `purge_strands`, not
  `purge_report_stale`. Repeated after that reference is retired, the
  purge runs.
- `PURGE_TAKES_WHAT_IT_HOLDS`: a reference from a record the purge takes
  itself, from a retired record, over a derived relation, or a link the
  source brought in strands nothing. A purge of one type is refused for
  the source's own records in its other types that name it over a
  holding relation.
- `RELATION_HOLDS_A_STORED_CARRIER`: `holds` on a derived relation, and
  on a relation to a borrowed type, is refused `relation_cannot_hold`,
  and the ontology does not move. On a `via` relation and on a link
  relation it is declared, and the schema hash does not move.

The suite moves to its own crate this round. These checks are named by
their constants, and the build puts them where the suite is when it
lands.

### 5. Additive for the host surface; a release-notes line for hosts

Under record 056's rule every part of this is an addition:

- `RelationDecl.holds` is a field of a struct a host may build;
- `Case::PurgeStrands` and `Case::RelationCannotHold` are variants;
- no signature changes: `purge_source`, both `purge_preflight`s and
  `PurgeReport` keep their shapes.

The WIT `relation-decl` record gains the member, and the package
version moves at the next release (034).

**Behaviour.** A lake that declares no `holds` purges exactly as before,
so no host's behaviour changes until it declares one. A host that keeps
its own stranding check at its door goes on working. Its check becomes
a second opinion that can only refuse more. The release notes carry one
line under "Changes a host may make" (not "must"): declare `holds` on
the relations the host refused to strand, and drop the check that read
the host-wide report to get around the principal's cut. A host that
words lakelands#1907's sentence takes its counts from a principal's
`purge_strands`, and its "and records you are not shown" from
`unshown`.

### 6. What the build is

One pull request in the P2 run with lakelands#1907. It adds `holds` to
`RelationDecl`, with its declare check and `relation_cannot_hold`. It
adds `purge_strands`, judged by one function that both preflights and
the act's first turn under the writer call (never the walk off it, so
a reference written since the report refuses the act and does not
stale it), over every live record, with `held` cut to the asker and
`unshown` beside it. A take-back of values that retires a record calls
the same function at its preflights and its first turn. It writes the
six checks above, both rows of `docs/refusals.md`, and the WIT member.
The host-change line of § 5 rides in the pull request's body, and the
release notes take it from there, since no file in the tree holds that
section. In record 039 it amends "A reference is reported,
never a refusal" to "unless its relation holds its target (131)". In
record 032 it adds a line under "What it is not" saying that a purge
over a holding relation is the one place a retirement is refused for
the records that name it. It owns `crates/lakelands-api/src/ontology.rs`,
`error/case.rs` and the WIT, `crates/lakelands-store/src/purge.rs` and
the declare check beside the relation's others, the suite's `stranded`
module, and `docs/refusals.md`. lakelands#1907's wording of the count
falls out of § 2 and rides in the same pull request.

**What it costs.** Sized against shipped work of like kind, measured as
the net Rust lines of their merges over the first parent, under the
core-size pathspecs:

| Like | Product | Specification |
|---|---:|---:|
| a preflight's cut to the principal and its flag (lakelands#1899) | +116 | +90 |
| a value take-back's preflight asked by a principal (lakelands#1848) | +146 | +232 |
| this build: the member and its declare check, the refusal, the shared judgement and its cut | +170 | +420 |

Measured with `scripts/gates/core-size.sh` on `develop` at `249fa501`,
product 125 428 of a base of 126 100 (room 672) and specification
218 167 of 218 730 (room 563). The build fits under both bases, with
lakelands#1907's wording inside the same estimate, and this record
raises nothing. Should the specification come in above its room, the
cut is `PURGE_STRANDS_COUNTS_ONLY_SHOWN`, folded into
`PURGE_STRANDS_WHOEVER_ASKS` as a second asker. That saves about 60
lines.

## Questions the operator answered

Each was answered as recommended (2026-12-14):

1. **Declared per relation, or every stored relation holds?** The other
   answer drops `holds` and makes every relation with a stored carrier
   hold. It is simpler, with no member and no declare check, but it
   reverses record 039 for every host at once. A source's take-back that
   a host owes, a wrong feed or a source the lake stops trusting, would
   then be held back by any record of another hand that names it.
   Breaking behaviour too, by record 056's rule, so it needs a release
   of notice. A lake-wide setting in server configuration was also
   considered. It is too coarse: whether a reference may be left
   dangling is a property of the relation, as the host's own marking of
   its relations already shows. **Recommendation: declared per
   relation, `holds`, false by default.**
2. **Does a value take-back that retires a record obey the same rule?**
   `remove_values` retires a record whose values all came from the
   source, and a forgetting erases. Recommendation: **the take-back,
   yes, in the same build.** It is the same source act in parts, and
   lakelands#1907 already owns `remove.rs` and words both refusals. It
   answers `purge_strands` under the same rule. **Forgetting, no.** An
   erasure the host is bound to perform is not held back by a
   declaration. Its plan names what it leaves, as today.
3. **Should `unshown` be withheld too, refusing a principal's preflight
   with no fields at all when anything it is not shown strands?** That
   leaks the same one bit, since the refusal still happens, and hides
   the shown counts the asker could read for itself. **Recommendation:
   no. Keep the shown counts and the flag**, which is what
   lakelands#1907 asks of the host's sentence.

## Why

Whether a purge strands a record is a fact about the lake. It is not a
fact about the person looking at it. A rule that a host derives from a
report cut to a person either misses what the person cannot see or
forces the host to ask past the person, keeping an integrity rule
outside the store that owns the records. Declaring the rule on the
relation puts it where the reference is declared and lets the act
enforce it. Every preflight then gives the same verdict as the act,
because they share one predicate over every record.

Record 039 was right that a retraction a host owes must not be held
back by default. This record keeps that default. A relation holds only
where the lake says it does, so the lakes that wanted the stricter rule
get it from the store, and no other lake changes.

The cut to the asker follows record 116. A person is told what their
own reads would tell them. Hidden rows are reduced to the one bit the
refusal cannot help giving, and that keeps a preflight from becoming a
counter of records the person may not read.

## What it is not

- It is not referential integrity over time. Retiring a referenced
  record through the doors stays allowed (032), and a record whose
  target is retired by any other act is not refused.
- It is not a cascade. The purge never retires the records that name
  what it takes. A host decides them by the ordinary doors and purges
  again.
- It is not a principal's purge. `purge_source` stays the host's (116).
  "Whoever asks" means whoever asks the preflight, and any principal a
  later record gives the act.
- It does not change the report id, `beyond_sight`, or what a report
  says over a relation that does not hold.
- It does not reach across lakes. A borrowing lake's references to a
  lender's record are not the lender's to read (123).

## How it came to be

- Proposed at lakelands#1851, in the epic lakelands#2125. A host found,
  in its own review, that it judged stranding on the host-wide report
  because a principal's report drops references the principal cannot
  see. The neighbouring rule for the refusal's count is lakelands#1907.

Accepted by the operator on 2026-12-14, with the three open questions
answered as recommended. Built in 0.40.0 with lakelands#1907.
