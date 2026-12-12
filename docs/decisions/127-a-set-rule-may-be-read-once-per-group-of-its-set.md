# 127 — A set rule may be read once per group of its set, and its refusal names the parent and the group

## What is decided

**Accepted** on lakelands#2031 (2026-12-12, by the operator), with the
names `each` and `group` as written. It extends
`docs/decisions/124-a-type-may-declare-a-rule-over-the-records-that-share-a-reference.md`:
a set rule may name a field of its own type to group its set by, and
`holds` is then read once per parent and per value of that field. What
record 124 decides stands where this record says nothing.

A set rule reads `holds` once per parent, over the whole set. A rule
such as "the legs of an entry sum to zero per unit" cannot be said that
way: `sum(amount) = 0` over an entry adds the amounts of different units,
and an entry of `+5` in one unit and `−5` in another passes it. The sum
over all units is a consequence of the rule, not the rule. The lake
groups records already, for views; this record lets a set rule use the
same grouping with the parent as a first key.

### A set rule names its group with `each`

The constraint object of a type gains one member, `each`. It is read
only beside `over`:

```json
{ "name": "legs_balance_per_unit",
  "over": "entry",
  "each": "unit",
  "holds": "sum(amount) = 0",
  "description": "Per unit, the legs of one entry sum to exactly zero." }
```

- **`each`** is one identifier: the name of a stored field of the
  declaring type, the member type. It is not a path and not a list.
- **The groups** of a parent's set are the distinct values of `each`
  among its members, under the equality a view's grouping uses. A null
  is a value like any other: the members with no value form one group
  of their own, as they do in a view.
- **`holds`** is read once per group, over the group's members. Every
  aggregate a set rule reads (`count`, `sum`, `min`, `max`, `avg`,
  `first`, `last`) is read over the group, the same way it is read over
  the set today. No aggregate is added.
- **Outside an aggregate**, `holds` reads what record 124 lets it read
  (literals, and the parent's stored fields one step through `over`)
  and, besides, the `each` field: there it is the group's value, as a
  view's measure reads its group key.
- **A parent with no members** has no group, and nothing is judged for
  it. A group is never empty, so the empty set no longer passes or fails
  a grouped rule: it is not read.

A rule is read either over the whole set or per group, never both. A
type that wants both says two rules: one without `each`
(`count() = entry.legs and count() >= 2`), one with it
(`sum(amount) = 0`). Each is named, judged and refused by its own name.

### What the declaration refuses

`declare` refuses, as `constraint_reads_beyond` naming the part, as it
refuses the other parts of a set rule it cannot judge:

- **`each` without `over`.** A group is a group of a set; a constraint
  of one record has no set.
- **`each` that names no field of the type**, or a field computed at the
  read, or a field outside the lake (of a borrowed type). The group must
  be stored on the member, where the write that moves a record between
  groups is seen.
- **`each` of a kind with no string form.** It is the kind a view may
  group by and a record key may be made of: text, reference, decimal,
  number, boolean, date-time, date. A list, an object or a blob is
  refused.
- **`each` equal to `over`.** Every member of a set shares its parent;
  such a group is the set, and the rule is said without `each`.
- **A rule no group can pass.** Record 124's check that no set can pass
  is read over a group, which holds at least one member: `count() < 1`
  is refused under `each`, where it is admitted without it only for the
  empty set. `count() >= 2` is admitted, as it is today.

Adding `each` to a rule, removing it, or changing the field it names
makes a new rule. On a type that holds records it is a migration, as a
new set rule is: every group of every parent is walked, and a rule that
some group breaks is refused as `constraint_left_broken`, with the
parents' sample keys record 124 gives. `each`, like `over`, is not part
of the schema hash.

### When it is judged

Nothing about when changes. A grouped rule is judged once at the end of
the caller's unit, per touched parent, as record 124 judges a set rule:

- **Touched** is what it is today: a member written, retired or moved
  between parents, or the parent written where the rule reads a parent
  field. A member whose `each` changes is a member written; both the
  group it left and the group it joined are in the same set, and the
  set is judged whole.
- **Every group** of a touched parent is judged, not only the groups the
  unit wrote. A parent's set is read once; its groups are formed of
  that read, with the unit's writes laid over it.
- **The order** is parents in key order, then each parent's groups in
  the order of their value's canonical bytes, which is the order a view
  lists its groups in. The first group that breaks refuses the unit.
- **Read rights** are record 124's, with `each` among the fields read: a
  writer who cannot read `each` on every member of a touched set is
  refused as `not_granted`, before anything is judged.

### The refusal names the parent and the group

The refusal is record 124's `set_rule_broken`, with one member more:

- **`group`**: the value of `each` that broke the rule, in the form the
  value takes on a read (a reference as the reference, a null as null).
  It is absent on a rule without `each`, and the refusal then reads
  exactly as today.
- **Its message** names the group after the parent: the `posting`
  records of entry `e-17` with `unit` `u-2` would break
  `legs_balance_per_unit`.

It names a value, where record 124's refusal names none, and that is
within what a reader may be shown: the writer was refused as
`not_granted` unless it can read `each` on every member, so the group's
value is one the writer could read anyway. It still names no sum, no
count and no other member's field. A field marked `sensitive` is masked
for a principal who may not read it; such a principal never reaches the
refusal, because it is refused as `not_granted` first.

The doors carry the member as they carry the refusal today:
`accept_many` names it in `Error::Accepting` with the index; REST
answers the same status with the member in the body; the client maps it
back; the MCP tool error carries it. The acts that never refuse
(take-back, erasure) list the sets they leave breaking with the group
beside the parent. The dry runs (`upsert_preflight`, `judge`,
`apply_dry_run`) judge per group and name it alike.

### How it meets the rest of record 124

- **`over`, aggregates and the parent's fields** are read per group as
  they are read per set. A rule that reads a parent's stored field reads
  the same value in every group of that parent.
- **`preceding`, `highest`, `lowest`, `previous`, `changed` and the
  clock** stay refused in a set rule, grouped or not. A group is a part
  of the set at the end of the unit; it has no history of its own.
- **The fix of lakelands#2032**, which lets a set rule read the parent's
  stored field inside an aggregate, reads it per group the same way. It
  amends record 124 in its own pull request; this record adds nothing to
  that.
- **Erasure.** An erased member stays in its set with its erased fields
  null, as record 124 says. If `each` is erasable, the erased member
  moves to the null group, and the take-back report names the groups
  the erasure leaves breaking.

### The declaration moves the log format one step

**The next format.** The constraint object in a `type` declaration
gains the member `each`. The constraint object refuses members it does
not know, so a reader of format 28 cannot read it, and the step is one
format: from 28 to the next.

If record 128 (lakelands#2033) adds a member to a declaration in the
same release, both land under the same number, the next format, and
share one step, one set of vectors and one kept lake. Neither build
names the number before the other has merged; the first to land takes
it, the second adds its member under it.

A reader refuses `each` on an event of format 28 or earlier as damage,
as it refuses `over` before format 28. Lakes of formats 23 to 28 are
read, and are carried up to the next format by a writer's open.

The release that carries it therefore carries:

- the next format's vectors;
- the format-28 vectors kept;
- a kept lake of format 28 under `docs/log-format/lakes/`.

### It costs no seam method

**Seam width.** The width stands at 116 of 116. No part needs a method:

- **A set** is read as it is today, a `Scan` with `equal` on the `over`
  field. Its groups are formed by the store, of that read, with the
  grouping a view uses.
- **The refusal** is a `Case`, and a `Case` is not a method. The doors
  gain no catalog entry.

**The host surface.** The member `each` is a new public field of
`ConstraintDecl`, and `group` a new member of `Case::SetRuleBroken`.
Both are additive on the wire. On the Rust surface they are the same
kind of change `over` was in 0.38.0. If the surface gate names either
as a break, the build pull request names it and asks, under record 056,
rather than hide it behind a new type.

### Its size is measured against record 124's build

Each part is sized against the build of record 124, measured as the net
Rust lines of each merge over its first parent, under the pathspecs of
`scripts/gates/core-size.sh`:

| Like | Product | Specification |
|---|---:|---:|
| declare a set rule (lakelands#1998) | +217 | +194 |
| set rules judged per parent; format 28 (lakelands#2006) | +753 | +785 |
| conformance of set rules, the share of record 124 (lakelands#2021) | 0 | ≈ +900 |

This record's parts are smaller cuts of each:

| Part | Product | Specification |
|---|---:|---:|
| `each`, its refusals at the declaration | +40 to +70 | +80 to +140 |
| judging per group, migration and order | +60 to +110 | +140 to +260 |
| the `group` member, its message and the doors | +20 to +40 | +40 to +80 |
| the format step, its damage check and kept lake | +30 to +60 | +60 to +160 |
| conformance rows, on every engine | 0 | +250 to +400 |
| **the sum** | **+150 to +280** | **+570 to +1 040** |

With record 126's allowance for overrun, ×1.35, the build would be
+200 to +380 product and +770 to +1 400 specification. That range is
shown only as a range, and nothing below rests on it. The format step is
shared with record 128 when both land in one release; the row above is
then paid once.

On `develop` at the time of writing the core crates count:

| Budget | Count | Base | Ceiling | Room to the ceiling |
|---|---:|---:|---:|---:|
| product | 121 943 | 122 000 | 122 100 | 157 |
| specification | 211 678 | 212 000 | 213 730 | 2 052 |

The specification fits. The product fits only at the low end of the
sum and not with the overrun. Cutting comes first, as `docs/budgets.md`
says: the build looks for its lines in the files it touches before it
asks for a raise, and a raise, if one is asked, carries its row.

The operator accepted it with room for its build: the round's reserve
for the builds of records 127 and 128 (lakelands#2028) raises the
product and specification ceilings, and its rows ride with the first
pull request that builds this record.

### Files the build owns

- `crates/lakelands-api/src/ontology.rs` and its `tests.rs`: the member
  and the declaration checks.
- `crates/lakelands-api/src/expr/mod.rs`: the no-group-can-pass check.
- `crates/lakelands-api/src/error/case.rs`: the `group` member.
- `crates/lakelands-api/src/event.rs`: the format number.
- `crates/lakelands-core/src/log.rs` and its `tests.rs`: the damage
  check for `each`.
- `crates/lakelands-store/src/writes/sets.rs` and its `tests.rs`,
  `writes/migrate.rs`, `declare.rs`: judging per group.
- `crates/lakelands-core/src/conformance/checks/set_rules.rs`,
  `set_rules_units.rs` and `kept_lake.rs`.
- `docs/refusals.md`, `docs/log-format.md` and its vectors and lakes,
  `docs/glossary.md`; the REST, client and MCP doors where they spell
  the refusal out.

## Why

A rule over a set is often a rule over parts of the set. Money is
neither made nor lost by a booking in any one unit; the lines of an
order are counted per warehouse; a shift has one lead per site. Each is
a rule a view could already show, grouped by parent and by one field,
and a lake that can show a breach and cannot refuse it leaves the rule
to every door that writes. A writer that reaches the lake through
another door writes a breach the lake takes.

The grouping is the one views use, so the rule's groups and a view's
groups agree on what a group is: the same equality, the same null, the
same order. The set is still read once per touched parent; grouping
adds no read, only a split of what was read.

One field, stored on the member, is the smallest form that says the
case. A path through a reference would group by something the member's
write does not move, and the lake would have to judge sets on writes to
other types. Several fields would be one field more than the case needs.
Either can be a later record; neither is refused by this shape.

The refusal names the group because "the entry breaks the rule" does
not tell the writer which of its lines to fix, and the value it names
is one the writer could already read.

## What it is not

- **Not a path or several keys.** `each` is one stored field of the
  member type.
- **Not a new aggregate**, and not a new place for one. A set rule
  reads the aggregates record 124 lets it read.
- **Not a rule across parents.** Every group lies within one parent's
  set; a rule over a unit across all entries is not this.
- **Not a change to when a set rule is judged**, to what touches it, or
  to who may write it.
- **Not a reading of history.** A group is read at the end of the unit,
  as the set is.
- **Not a new query language.** `each` is a field name; `holds` is the
  condition language as record 124 has it.
- **Not a seam method.**
