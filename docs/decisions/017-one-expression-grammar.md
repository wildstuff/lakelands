# 017 — One expression grammar

## What is decided

### Every expression is written in one language

Lakelands has one expression language. Filters on `find`, on pattern
steps and on object sets, trigger guards, derived fields, value-type
constraints, verb preconditions and view measures are all written in it.
Its typed core is `lakelands_api::expr::Expr`; its text form is the
grammar in that module's documentation, parsed into the core and printed
from it. A caller passes either form.

### The set of functions is closed, and where a function may stand is part of the contract

The set of functions is closed and part of the contract. Aggregates may
appear only where a set of records is in scope.

A new function is a contract change. Where it may stand is part of
that contract, and a function that only reads moves no log format. What
a declaration may call is the log format's concern: the log keeps a
declaration's expressions, and the format closes the functions they may
call (`docs/log-format.md` Appendix B).

`setting` takes one argument, a quoted key, or two: the key and `at`,
any expression, whose UTC day picks the value the key holds on it. An
`at` that is null answers null, one that is no instant is a misfit, and
one the kind checker knows to be a boolean, a number or a duration is
refused where it is written. It is an argument and no new function
(`docs/decisions/090-a-setting-value-may-hold-from-a-date.md`).

### In what the fold evaluates, `now()` and `today()` are the event's `known_at`

In anything the fold evaluates (derived fields, constraints, guards),
`now()` and `today()` mean the `known_at` of the event being folded, so
replay reproduces them.

`now()` and `today()` are the fold's clock in a derived field computed
at the write (052), the `known_at` of the event folded: a derived "days
overdue" is as of the record's last write. A read that computes it asks
as of the read: under the instant `valid_at` names, else as of a
position under that event's `known_at`, else the wall clock (052).

`in_set('<set>')` binds the set's `where` where it is read. In a read
that is the read's clock, so a set decided at the read, which keeps no
membership, may call `now()` and `today()`; a kept set, whose members
the fold decides, may not
(`066 § A set may be decided at the read`).

### A duration divides by a duration, and multiplies and divides by a number

The difference of two instants is a duration. Could nothing be done with
one but add it to an instant, a host that asks for the days between two
instants would find no spelling that answers: `(today() - due_on) / 1d`
would fail for every record, which a read shows as no match and a null
key, and a derived field as a field never filled.

Three operations have a meaning:

| operation | answer |
|---|---|
| a duration `/` a duration | a number, exact: how many of the one the other holds |
| a duration `/` a number, a duration `*` a number, a number `*` a duration | a duration, to the microsecond |

So the days between two instants are `(paid_on - due_on) / 1d`, the
hours `/ 1h`, the weeks `/ 7d`: one spelling for every unit, and no
function a unit. One function goes with them, `floor(n)`, the greatest
whole number not above `n`: the whole days that have passed are
`floor((now() - due_on) / 1d)`, where `round` would count a day from its
noon on.

### `date_bucket` answers the start of the bucket holding an instant, by a calendar unit or by a width and its origin

`date_bucket(x, unit)` answers the instant at which the UTC bucket
holding `x` starts (`day`, `week` from Monday as ISO counts weeks,
`month`, `quarter`, `year`). It serves `find`'s `where`, an aggregate's
named group keys and a pattern's `where`. The log format admits
`date_bucket` in every expression a declaration keeps (a derived field,
a view's `where` and measures, a value type's constraint, a verb's
`requires` and assignments, a trigger's `when`, an object set's filter,
an expression function). A derived bucket field is then found and
grouped by as any other field.

By its unit `date_bucket` knows the calendar's five. A host that groups
invoices into windows of thirty days from a date it names would have the
formula, as durations divide, and nothing shorter.

`date_bucket(x, width, origin)` answers the start of the window of that
width holding `x`: `origin + floor((x - origin) / width) * width`. The
windows are counted from the origin in both directions, so an instant
before it falls in the window that starts before it, and none is lost.

- **The width is a duration, as the grammar writes one** (`30d`, `12h`),
  above zero. A quoted `'30d'` is refused, and its refusal names the
  unquoted form: a quoted second argument is a calendar unit.
- **A width takes its origin.** No default is chosen for it: counted
  from 1970, a week would begin on a Thursday and thirty days on a date
  nobody picked. `date_bucket(x, 30d)` is refused, naming the form with
  three arguments.
- **A calendar unit takes no origin, but may take a zone.** A month has
  no width to count from an origin. A third argument after a unit is
  the time zone the calendar is cut in, quoted as the IANA time-zone
  database names it: `date_bucket(x, 'day', 'Europe/Berlin')` answers
  the instant of the local midnight that starts `x`'s local day, so a
  day is 23 or 25 hours long where the offset changes, a `week` starts
  on the local Monday and a `month` on the local first. A `date` has no
  time of day: it is that same date in the zone, never the instant its
  UTC midnight names, so `2030-07-15` is a day of July 15th in New York
  as in Berlin. Only the copy of that database built into Lakelands is
  read, never the host's, so every engine and every host cuts the same
  instant. That copy is pinned with the release. A kept view a zone
  cuts records the copy that cut it, and a writer's open under another
  folds it again (098); a derived field a zone cut at the write is cut
  again only by a rebuild. A zone the
  database does not name is refused `bucket_zone` where the expression
  is declared or read, naming it; a quoted origin after a unit is
  refused so. A width takes no zone: its windows are counted from an
  instant.

It is the one function with two arguments more, and no new unit. A read
and a declaration may call it.

### `add_months` moves by calendar months, `end_of` names a unit's last day

`add_months(x, n)` is `x` moved by `n` calendar months, `n` any expression
answering a whole number, negative and zero included. A day the target
month lacks becomes that month's last day (31 January + 1 month is 28
February, in a leap year the 29th), and the clamp is not remembered:
two calls of one month each are not one call of two. A duration cannot
say this, a month having no width.

`end_of(x, unit)` is the start of the **last day** of the unit holding
`x`, the units those of `date_bucket`; a week ends on Sunday and `'day'`
answers that day. So `end_of(d, 'month')` of a February of 2028 is
2028-02-29 and fits a `date` field. It is not the unit's last instant:
`at <= end_of(at, 'month')` leaves out most of the last day. The whole
unit is, in UTC, `at < end_of(at, 'month') + 1d`.

Both answer an instant, as `date_bucket` does, and may be called
wherever it is called as a value; a kept view's group term stays
`date_bucket` alone. Without a zone the calendar is UTC's and the time
of day stays. With one, quoted as for `date_bucket`, the local date
moves and the local time of day stays; a local time the zone skips or
repeats is read by the time-zone library's `compatible` rule (the later
instant for a skipped one, the earlier for a repeated one). A `date` is
that date: its UTC midnight without a zone, and with one the instant
the resulting date starts there. A kept view such a zone cuts records
the database's copy as for `date_bucket` (098). A zoned answer is an
instant, so it leaves a `date` field empty unless it is UTC midnight,
as a zoned `date_bucket`'s does.

A call whose form is wrong (`end_of` without a quoted unit, a zone not
quoted, a number literal for `n` that is not whole) is refused
`calendar_arguments` where it is declared or read; an `n` of a kind
that is certainly no number, `kind_takes_number`; a unit or zone not
known, `bucket_unit` and `bucket_zone`. At evaluation an `n` that is no
whole number is `months_not_whole`: a verb that computes it refuses,
while a derived field, a filter and a group answer null, as for any
value they cannot compute. A missing `x` or `n`, or an `x` that is no
instant, answers null.

## Why

A caller should learn `where` once. When filters, guards and derived
fields each have their own syntax, every one of them has its own edge
cases, its own evaluator and its own bugs, and a rename has to be
applied in three places. One grammar with one evaluator makes an
expression mean the same thing everywhere, lets a filter that works in
`find` be copied into a trigger unchanged, and gives the conformance
suite one semantics to check on every engine.

Making the function set closed keeps every evaluator, and every engine
that pushes filters down into its own query language, complete.

## What it is not

- It is not a query language. It has no subqueries and no statements,
  and no join: where a path steps through a reference it reads the one
  record the reference names
  (`docs/decisions/055-a-path-steps-through-a-reference.md`); walking
  relations is the pattern query's job (018).
- It is not extensible by a bundle. A new function is a contract change.
- The text form is not a second language beside the typed form. Both
  are the same expressions.

## How it came to be

- The first version: one language in a typed and a text form, a closed
  set of functions, and the fold's clock.
- The function set grew on the read side by `date_bucket`, for `find`'s
  `where`, an aggregate's named group keys and a pattern's `where`
  (lakelands#145).
- `add_months` and `end_of`: a date some months on and a unit's last
  day could not be said (lakelands#2288).
- The log format admitted `date_bucket` in every expression a
  declaration keeps (lakelands#174).
- Three operations on a duration got a meaning, and `floor` was added;
  the grammar stayed as it was. Until then nothing could be done with a
  duration but add it to an instant, and `(today() - due_on) / 1d`
  failed for every record (lakelands#549).
- `date_bucket` takes a width and its origin; until then it knew the
  calendar's five units alone (lakelands#559).
- The sentences that said in which format version a declaration's call
  of `date_bucket` is written left: a lake is written in one format a
  release (lakelands#801).
- A calendar unit may take a time zone, read from the database built
  in; until then every calendar bucket was cut in UTC. A `date` is the
  same date in the zone (lakelands#1667).
- A kept view a zone cuts records the copy of the time-zone database
  that cut it, and a writer under another copy folds it again at its
  open (098, lakelands#1677).
- Corrected at the rewrite (lakelands#817): "`now()` and `today()` are
  the fold's clock in a derived field" was said of every derived field;
  052 computes one at the read, with the read's clock.
- A path may step through a reference to the one record it names, in a
  verb's `requires` and set values; "no joins" became "no join", the
  step reading one record (lakelands#567).
- `exists(<relation>)`, in a verb's `requires` and set values only:
  whether a path that begins at the relation reaches its one record
  (lakelands#960).
- `in_set` binds a set's `where` where it is read, and a set decided at
  the read may read the clock (lakelands#1412).
