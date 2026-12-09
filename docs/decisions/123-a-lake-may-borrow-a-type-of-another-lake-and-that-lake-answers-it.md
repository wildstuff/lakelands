# 123 — A lake may borrow a type of another lake, and that lake answers it

## What is decided

**Accepted** on lakelands#1925 (2026-12-08, by the operator). It is
built: the borrowing side (lakelands#1930: the `borrow` declaration, the
reference across lakes and the log format 27), the lender's read
(lakelands#1931), and the doors and pages (lakelands#1932,
lakelands#1933): REST, MCP and the client read a borrowed type, and
`docs/decisions/042-water-crosses-only-as-a-mirror.md` and
`docs/decisions/032-a-reference-names-a-live-record.md` are restated.

One host keeps a lake per business domain of one company: one lake
holds the customers, and a second lake holds work about them. That
second lake's records must name a customer, and its readers must see
the customer's name and state beside the work. A mirror would keep
every customer twice, under two sets of grants, two retentions and two
erasures. A text field holding the key is an address the store knows
nothing about. This record lets the second lake hold an address that
the store checks, and lets the first lake answer what is read through
it.

The lake that holds the type is the **lender**. The lake that names it
is the **borrowing lake**. The type, as the borrowing lake declares it,
is a **borrowed type**. A field of the borrowing lake that holds an
address of one of its records is a **reference across lakes**.

### A borrowed type is declared by its name, its lender and its key's shape, and nothing else

The borrowing lake declares a borrowed type through its own `declare`
door. The declaration holds three things:

- the type's name, as the lender names it;
- the lender's lake;
- its key's shape: the name and kind of each key field, in order.

It holds no fields, no records, no copy and no index of the lender's
type. It does not pin the lender's schema hash
(`docs/decisions/007-schema-hash-covers-shape.md`). A read always
answers the lender's shape at the lender's position, so a field added
to or migrated in the lender is read as the lender now declares it.

The key's shape is the one thing the borrowing lake pins. It needs that
shape to check an address with its own state alone (below). The lender
may later re-key the type, so that its key no longer has the declared
shape. That is found at the resolution, from the lender's own answer
(below), and never from a declaration read in the lender. A rename in
the lender is followed as any read of the lender follows it.

A borrowed type grants nothing. A grant of the borrowing lake that
names it is refused at the grant, naming the type. What a reader may
see of the lender's records is decided once, in the lender.

### A reference across lakes is a `reference` whose target is a borrowed type, and it holds an address

A reference across lakes is no new storage kind. It is a `reference`
whose `target` is a borrowed type, so its kind is already part of the
schema hash. It holds the lender's lake and type (both from the
declaration) and the record's key (its value). It holds nothing of the
record's values.

**At a write**, the borrowing lake checks the key's shape against the
declared shape and nothing more. It does not check that the record
exists, because the lender's state is not the borrowing lake's to read
at its write door. The rule of
`docs/decisions/032-a-reference-names-a-live-record.md` (a reference
names a live record, judged at every write door) holds for references
within a lake. For a reference across lakes it narrows to a
well-formed address, and a dangling one is a state a reader can list,
not a fault (below).

**The borrowing lake answers `eq` and `in` over the field** from its
own records, since the address is its own value. A host can therefore
list or count the records that name a given record of the lender, for
instance before the lender retires it. Order, ranges and text functions
over the field are refused, naming the field: at a read where the read
asks for them, and at a declaration where one declares them.

**Nothing steps through it.** Each of these is refused at its
declaration, naming the field, when it would step through a reference
across lakes:

- a path, a walk or a pattern;
- a derived relation;
- a set;
- a trigger condition;
- a kept view, or a computed field.

**It is never a key.** A reference across lakes is refused as a key
field, or as a key source, naming the field. A key that rested on
another lake would make a record's identity, and whether its type may
be named to a reader (below), depend on state the borrowing lake does
not hold.

### The lender answers a read of a borrowed type, through its own doors, beside the lakes

A read of a borrowed type is a read of the lender alone. It covers
`get`, `find` with its filter, sort, page and `total`, and search. Each
is asked whole of the lender's store and answered as the lender's own
reads answer it. The borrowing lake's engine answers none of it and
reads nothing of the lender.

The read is a function over the lender's store facade, beside the
lakes, as an export is
(`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`).
It costs no method on the engine seam or the facade. The lender is a
lake the process holds, or one it opens read-only by its `Location`,
which takes no lease
(`docs/decisions/033-a-process-holds-a-lake-once.md`). A lender that
only another server serves is not a lender this round can name; a host
reads it through that server's REST route itself.

### Many references are resolved in one call, bounded as a page is

A page of the borrowing lake's records names many records of the
lender. The function resolves them in one call. It is given:

- the borrowed type;
- a set of keys, at most the lender's `max_limit` of them;
- an optional `as_of` in the lender.

It reads them with one `find` of the lender, filtered by `in` over the
key, or by an `or` of `eq` per key where the key has several fields.
Both filters exist today. The caller's credential is resolved in the
lender first, so a caller who holds nothing there learns nothing of the
lender, its bound included. A set larger than the bound is refused
`too_large`, never cut. A key the declared key cannot hold (a composite
key with the wrong number of parts, or a part that is not of its kind)
is never asked: its entry is `borrowed_gone`. Where no key is left, no
`find` is asked of the lender. The lender is asked only whether it
shows the caller the type, which opens its projection for the shape and
reads no record. A caller it does not show the type is told
`borrowed_not_shown` for every key, as below; any other caller is
answered at the lender's head, or the `as_of` asked.

A key part is asked as the lender keys it. A number is put in its
canonical form. A decimal is kept as written, because the lender holds
a decimal as its text and keys the record by that text: `12450` and
`12450.00` are two keys there, each answered by its own record. The
lender's filter matches a decimal by its number, so it may answer the
other spelling beside the one asked; that row is passed over, never
read as a re-key. A decimal part is held as text, as the lender's own
write holds it, so a JSON number in a decimal key field is another kind.

The lender is asked for a list of records, never for groups. An answer
with groups is the store failing, not an empty answer: the whole call
is `unavailable`, the store's work stopped unexpectedly.

**A re-key is found in the lender's own answer.** The lender's store
facade answers no declaration except to a principal: its one read of a
type's shape is `describe_type`, and that read is judged by the
caller's grants as any other. So the resolution reads no declaration of
the lender at all. Its filter names the key fields by the declared
names and holds values of the declared kinds. The lender judges that
`find` as it judges any, under the caller's rights:

- if the caller is not shown the type, the lender answers as it does to
  any such caller, and every key's entry is `borrowed_not_shown`. Nothing
  about the key's shape is judged, so nothing of it is told;
- if a declared key field is gone, the lender refuses the filter as
  `unknown_field` naming that field. That refusal, and only it, is read
  as a re-key; every other refusal of the lender passes through
  unchanged;
- if a key field holds another kind, the function finds it in the rows
  answered: a value the declared kind cannot hold. The kinds are judged
  as the answer's JSON shows them, so a text, a date and a decimal
  written as text read alike, and a change among them is not seen;
- if the fields are still there but are no longer the key, the function
  compares the key of each record answered with the key it asked for,
  and finds they differ.

The three refuse the whole resolution as `invalid`,
`borrowed_rekeyed`, naming the lake and the borrowed type by the
borrowing lake's own name. They are
reached only by a caller the lender has shown the type to. The host
then declares the borrowed type again.

The answer has one entry per key asked, in the order asked. An entry is
the record as the lender's reader sees it, or one of the two unresolved
answers below. A host asks once per page, never once per row.

### The caller is resolved once in the lender, and the lender's grants decide

A principal names one lake and holds no grant in another
(`docs/decisions/006-grants-not-roles.md`). That stays. The host's
`PrincipalResolver` resolves the caller's credential once in the lender.
The lender's part is read by the principal the lender answered, under
all of the lender's rules:

- its masks;
- its `only`
  (`docs/decisions/051-a-grant-may-admit-only-some-records.md`);
- its retention holds;
- its renames;
- its probes.

The borrowing lake's declaration grants nothing in the lender, and
nothing widens a grant.

### Resolving is a second call, and each answer carries its own lake's position

A read of the borrowing lake's records answers at the borrowing lake's
position, as it does today. Resolving their references is a second call
the host makes, and it answers at the lender's position. Every answer
carries its position
(`docs/decisions/009-every-response-carries-its-position.md`). So a
host that read a page and resolved it holds one position per lake, each
part at its own, as 075 planned. The two calls are not one instant, and
no cut across lakes is promised.

An `as_of` pins the lender's part, so a repeat of the call at the same
position by the same principal answers the same, save what a hold
placed since withholds. A resolve call has no cursor: its set of keys
is bounded by a page, so it is never paged. The borrowing lake's cursor
is the one it has today.

### A target that cannot be read leaves the borrowing record whole, and each case has its own answer

Resolving never refuses the borrowing lake's read. A borrowing record
is answered whole, with its address. Its resolution says, for each key,
why the record is not there. Three cases have stable ids, and each
English text names the lake; a fourth, the re-key above, refuses the
whole resolution:

| Case | Id | How it is answered | Text |
|---|---|---|---|
| The lender is not there, or cannot be opened or answer now | `lender_unreachable` | the whole call, as `unavailable` | the lake `{lake}` that lends `{ty}` cannot answer now |
| The caller holds nothing in the lender, or is not shown the type | `borrowed_not_shown` | each key's entry | the lake `{lake}` shows you nothing at this address |
| The lender shows the caller no record at the key | `borrowed_gone` | each key's entry | the lake `{lake}` holds no record `{key}` of `{ty}` you are shown |
| The lender keys the type otherwise, to a caller it shows the type | `borrowed_rekeyed` | the whole call, as `invalid` | the lake `{lake}` no longer keys `{ty}` as this lake borrows it |

The third case covers three causes: the record was retired, it was
erased under `docs/decisions/058-a-source-may-be-forgotten.md`, or the
lender's `only` does not admit it. The lender's own `get` does not tell
these causes apart (051), so the entry does not either.

A dangling reference is therefore a state a reader can list. The host
lists the borrowing records with `eq` or `in`, resolves them, and reads
the entries marked `borrowed_gone`.

### `lender_unreachable` is a `Situation`, and `Situation` is marked `#[non_exhaustive]` first (lakelands#1887)

A lender that cannot answer now is the lender's situation, seen from
the borrowing side. Retrying may help, which is what a `Situation` says.
It is one new variant, and it names the lender's lake and nothing of
the lender's state.

The lender is opened before the caller's credential is resolved in it,
so the caller this situation reaches may hold nothing in the lender. The
lender's own situation could be a lease another process holds or a log
format the process cannot read, and that is the lender's state. So the
variant does not wrap it, and its text does not show it. The text names
two things, and the caller already knows both from the borrowing lake:

- the lake, which is in the borrowing lake's declaration;
- the type, by the borrowing lake's own name for it.

The lender's own situation goes where the host opened the lender: to
the host, which sees it as at any open. It never goes into an answer.
Thus `lender_unreachable` is no more of an oracle than
`borrowed_not_shown`: it reads the same whatever is wrong in the lender.

A new enum variant is a free addition under
`docs/decisions/056-the-host-surface-changes-by-one-release-of-deprecation.md`. Even so,
a host's exhaustive `match` on `Situation` stops compiling when one is
added. `Situation` is therefore marked `#[non_exhaustive]` in a pull
request of its own, before the variant, as one break. That break is:

- named in the release notes;
- listed in the reviewed exception list of the host-surface check;
- checked against the host's own matches.

After that mark, every later situation is an addition that breaks
nothing.

`borrowed_not_shown` and `borrowed_gone` are not situations, since
retrying does not change them, and not refusals of the call. They are
entries of the answer, as a page's rows are.

**How the refusal catalog carries them.** Each unresolved entry holds a
`Case` of the closed catalog, as a refusal's `Said` does, so
both ids are two new codes of that catalog. Each has its parameters,
`lake`, and `lake`, `ty` and `key`, and its one template. So:

- `docs/refusals.md` lists them as it lists every code, from the
  catalog;
- `scripts/gates/refusals.sh` judges them as any code: their templates,
  their parameters, that no two templates say the same sentence, and
  that a released code is never withdrawn without its row.

That they are answered in an entry and never as the whole call's error
is said where each code is documented. The gate needs no change for it.

### An address names a key, and a key made again names the record made there

An address names a key in the lender, as a reference within a lake
names a key in its own lake. The lender may retire the record at that
key and later make a record again at the same key. That record goes on
with the key's version
(`docs/decisions/009-every-response-carries-its-position.md`). The
address then resolves to it, as a reference within a lake does. Each
resolved entry carries the record's version, so a host that kept the
version it last saw can tell that the version moved. It cannot tell a
record made again from one changed.

A host whose addresses must never come to name a second record keys
the lender's type by a surrogate key it never makes twice. Nothing new
is decided for it here.

### A key that is personal data stays in the borrowing lake after the lender forgets

Forgetting a source
(`docs/decisions/058-a-source-may-be-forgotten.md`) erases values and
never keys: a key is plaintext in every event and every reference. An
address holds the key, so a key that is itself personal data is held,
plaintext, in the borrowing lake's log. Forgetting in the lender does
not reach it, as it reaches no copy outside the lender.

So a type that is lent is given a surrogate key whenever its key would
hold personal data, as `docs/hosting.md` already asks of any such type.
That page will say it of lent types too. After the lender forgets, the
address resolves to whatever the lender still answers at the key, under
the rules above. The borrowing lake still holds the key, and it holds
nothing else of the record.

### What a reference into a `secret` type discloses is one rule, inside a lake and across lakes (lakelands#1909)

A name is disclosed only through what its reader is shown.

**Inside a lake.**

- A reference field that is not a key is a field. A reader not shown its
  target is not shown the field, as the store already hides a reference
  to an unshown type. The type that holds it then names nothing of its
  target, and a refusal that names that type discloses nothing of a
  `secret` one.
- A key cannot be hidden: it is the record's identity, shown wherever
  the record is.
- So `describe::secret` follows **keys** into a `secret` type and fails
  closed. A type keyed by a reference into a `secret` type, or one whose
  key source is a `secret` type, is itself secret: kept from a reader,
  it answers as a type not declared, never refused by name.
- `describe::secret` does **not** follow a reference that is not a key.
- `SECRET_OR_NAMED` pins both: the key followed, the field hidden.
- A type keyed by a field its reader holds at `none` is not this
  record's question. It stays as
  `docs/decisions/120-a-closed-type-is-refused-by-name-unless-it-is-secret.md`
  has it.

**Across lakes.**

- A reference across lakes is never a key (above). So `describe::secret`
  never needs to judge another lake's mark, and the borrowing lake's own
  types stay secret or not by its own declarations alone.
- The borrowed type's name in the borrowing lake is the borrowing lake's
  own declaration, written by its own author, and naming it discloses
  nothing the lender holds.
- What the lender holds is the lender's to judge. A caller the lender
  does not show the type to, whether the type is `secret` there or the
  caller holds nothing there, gets `borrowed_not_shown`. Its text names
  the lake and never a type, a field or a key. It reads the same for a
  `secret` type and for an unshown one, so it is no oracle of the
  lender's marks.

### The borrowed declaration is one step of the log format

A borrowed declaration is a new kind of `declare` in the `declared`
event. Under `docs/log-format.md` § 6, a new kind is a format change,
and a reader refuses it on an event of an older format as damage. The
format steps once, from 26 to 27. The reference across lakes adds
nothing to the log: it is a `reference` whose `target` names a type, as
today.

A `withdraw` of a borrow works as a withdrawn type does: it is refused
`withdrawn_in_use` while a field of the lake still references the
borrowed type.

The release that carries it therefore carries:

- the format-27 vectors;
- the format-26 vectors kept;
- a kept lake of format 26 under `docs/log-format/lakes/`, so the
  oldest readable format and every format since are opened in the suite.

### It costs no seam method, one log format step, and a raise of both budgets

**Seam width.** The width stands at 116 of 116, and no part needs a
method:

- the read is a function over the lender's facade;
- the resolution is one `find`;
- the open of the lender is the read-only open there is today.

**Size.** Each part is sized against shipped work of like kind. Those
were measured as the net Rust lines of their merges over the first
parent, under the pathspecs of `scripts/gates/core-size.sh`. The
lakelands#N in each row is the issue or pull request that was measured.

The `Situation` mark (lakelands#1887):

| Like | Product | Specification |
|---|---:|---:|
| one attribute on one enum, no check | +5 | 0 |

The borrowed declaration and the reference across lakes, with their
refusals at the declaration:

| Like | Product | Specification |
|---|---:|---:|
| a field mark refused at key, view and derived (lakelands#1910) | +55 | +259 |
| a type mark (lakelands#1908) | +55 | +258 |
| this part, both together and the address check | +150 | +450 |

The log format step from 26 to 27:

| Like | Product | Specification |
|---|---:|---:|
| `asked_through`, 25 to 26 (lakelands#1920) | +69 | +201 |
| the `#<n>` key, 24 to 25 (lakelands#1873) | +115 | +233 |
| this part | +90 | +220 |

The vectors and the kept lake are documentation, which no budget
counts.

The function beside the stores, its resolution and `lender_unreachable`:

| Like | Product | Specification |
|---|---:|---:|
| a principal-asked door (lakelands#1848) | +146 | +232 |
| a set over a kept view (lakelands#1221), the upper bound | +997 | +1 376 |
| this part: no merge and no cursor, but the key's comparison and the mapping of the lender's refusal to `invalid` | +330 | +500 |

The rule of lakelands#1909 in `describe::secret` and `SECRET_OR_NAMED`:

| Like | Product | Specification |
|---|---:|---:|
| `may_read` without a key (lakelands#1893) | +27 | +79 |
| this part | +20 | +90 |

The catalog's generated tool row and its door, inside the core crates.
The REST route and the clients are outside them:

| Like | Product | Specification |
|---|---:|---:|
| the catalog door and tool row of lakelands#1844 | +17 | +8 |
| this part | +40 | 0 |

**The sum.**

| | Product | Specification |
|---|---:|---:|
| the parts | +635 | +1 260 |
| count at `5d512a61` | 119 735 | 208 962 |
| ceiling | 120 000 | 209 000 |
| room | 265 | 38 |

These parts are estimates. Shipped work has run past its estimates.
That is why the operator's reserves in `docs/budgets.md` (the rows of
2026-10-30, 2026-10-31 and 2026-11-01) were reckoned per pull request
×1.35. At that factor, the parts would be about +857 and +1 701. The
factor is shown here only as a range, and nothing below rests on it.

**Cutting comes first.** Two surface items have been deprecated for
more than one release, so 056 lets them leave. Each removal is a break
named in the same release notes as the `Situation` mark.

| Cut | Product | Specification |
|---|---:|---:|
| `settings::kept`, deprecated since 0.17.0 (its doc and body; its unit test) | −73 | −40 |
| `Choose::Drop`, deprecated since 0.23.0 (the variant, its arm in three engines; its conformance step) | −30 | −12 |
| both | −103 | −52 |

No diet inventory of either budget is open, so these two are the cuts
found.

**What is left after them:**

- product: 119 735 + 635 − 103 = 120 267;
- specification: 208 962 + 1 260 − 52 = 210 170.

Both are over their ceilings, even without the factor. The round needs
a raise of both by the rule of
`docs/decisions/047-a-ceiling-is-raised-by-a-recorded-rule.md`. As
item 3 of that rule says, each raise is sized from the measured lines
of the pull requests that build the parts, rounded up to the next 500,
and recorded in them. By these estimates that is likely product
120 000 → 120 500 and specification 209 000 → 210 500. The other way
item 3 allows is a reserve the operator grants on lakelands#1925,
sized from the operator's own estimate. The operator granted a reserve for the round on
lakelands#1926 (product 120 000 → 121 000, specification 209 000 → 211 500).

The decisive reason is item 1 of that rule: the code carries a
contract a host depends on to run on a lake, named in its issue. Here
that contract is a lake per domain whose records name another lake's
records without copying personal data. Its checks also pin a rule of
rights: a reference across lakes names nothing its reader is not shown.
Item 2 is the cuts above, and item 4 is the row each pull request adds.

### Three open questions are not needed this round

- **lakelands#1861, a `key_or_listing_only` holder refused `describe_type`
  whole: no.** The resolution reads by key, and that narrowing admits
  reads by key. It never asks the lender's `describe`.
- **lakelands#1917, `may_read` on a type declared but not yet live: no.**
  The borrowing lake never judges the lender's rights. The lender judges
  them at its own read. A lender that is not live is `lender_unreachable`.
- **lakelands#1894, a remote catalog's `may_read` and `judge` answer
  `unbound`: no.** The lender is a store the process holds or opens. A
  lender served elsewhere is not a lender this round names, so no remote
  judge is consulted.

### What it changes in 042, and how it stands to 075

**042.** Once this record is accepted and built, 042's "no reference
into another lake" becomes:

- a lake may hold the address of a record of another lake, and nothing
  of its state;
- no answer of a lake rests on another lake's state;
- a lake stays whole when it is exported, imported or moved. Its
  references across lakes are addresses that resolve where the lender
  is reachable, and say so where it is not.

"No query across lakes" stands, and the mirror stays the way to keep
what a lake's own writes, sets, triggers or kept views act on. 042's
text is changed by the pull request that builds this, not before.

**075.** `docs/decisions/075-a-read-may-cross-lakes-and-each-lake-answers-its-part.md`
stays paused, and its text does not change. This record reads one type
in exactly one other lake, never one type in many lakes as one list or
sum. Should 075 be taken up again, this record would already have laid
four of its parts:

- the caller resolved once per lake;
- a refusal that names the lake;
- a function beside the stores, at no seam cost;
- the read-only open of a lake the process does not hold.

It lays one position per lake only as two answers, each at its own
position. It lays no cursor that carries several lakes' positions, and
no merge.

### The pages that would say it once it is built

The pull request that builds it changes these pages. This record changes
none of them:

- **The README**: its paragraph on lakes ("There is no query across
  lakes, and water only…") gains the borrowed type. Its "Choose
  something else when" says a reference across lakes is an address the
  lender answers, with no join across lakes.
- **`docs/hosting.md`** ("No query across lakes"): the lender, its
  read-only open, the credential resolved in the lender, and the
  resolution per page.
- **`docs/seams.md`**, on mirrors: a borrowed type beside the mirror,
  and when each is the one to use.
- **`docs/glossary.md`**: borrowed type, lender, reference across lakes.
- **`docs/refusals.md`**: `lender_unreachable`, `borrowed_not_shown`
  and `borrowed_gone`, with their members and texts.
- **`docs/rest.md`**: the route of the resolution and of a read of a
  borrowed type.
- **`LakeId`'s doc** ("Nothing is ever read or written across two
  lakes"): nothing is written across two lakes, and a borrowed type is
  read in its lender.
- **`docs/log-format.md`**: the borrowed declaration as format 27.
- **042**, restated as above, and **032**, narrowed for a reference
  across lakes as above.

## Why

A lake is one world because every answer in it can be checked against
its own log. An address keeps that. The borrowing lake's answer is its
own records at its own position, addresses included. The lender's
answer is the lender's records at the lender's position. Anyone can
read each again at the position it names and get the same back. What
042 guards against is an answer of one lake that rests on another
lake's state, and a lake that is no longer whole once it is exported.
An address does neither: the borrowing lake exports whole, and its
addresses say where they point.

Against a mirror, it keeps personal data in one place, under one set of
grants, one retention and one erasure. An erasure in the lender is seen
through the address at the next resolution, instead of lagging in a
copy.

Against a text field, the store knows the address. It checks the key's
shape at the write, answers `eq` and `in` over it, and refuses a walk,
a set or a kept view that would step through it.

Checking the address's shape and not its target at the write is what
keeps the borrowing lake's write door its own. A write that waited on
another lake would make a write's acceptance rest on another log, and
a lender that cannot be reached would stop the borrowing lake's
writers.

## What it is not

- **Not a join.** No filter, sort or aggregate over the borrowing lake's
  records by a field of the borrowed type, no sum, kept view or roll-up
  over borrowed fields, no walk, and no fused search rank across lakes.
- **No referential integrity at the write.** A reference across lakes is
  a well-formed address. Whether it resolves is a read's answer.
- **No identity beyond the key.** An address does not tell a record
  made again at a retired key from the one retired there.
- **No erasure across lakes.** Forgetting in the lender erases nothing
  in the borrowing lake, and a key is never erased.
- **No transaction, and no cut across lakes.** The two calls stand at
  two positions.
- **No change feed across lakes.** A host that reacts in the borrowing
  lake to a change in the lender follows the lender's feed itself.
- **No write across lakes.** A write to a borrowed record is a write to
  the lender, through the lender's own doors and principal.
- **No grant across lakes.** A borrowed type grants nothing, and a
  principal still names one lake.
- **Not 075.** No one type read across many lakes as one list or sum.
- **Not a replacement for the mirror,** which stays the way to keep what
  a lake's own writes, sets, triggers or kept views act on.
- **No lender served elsewhere.** A lender is a lake the process holds
  or opens. No network the host did not configure.
