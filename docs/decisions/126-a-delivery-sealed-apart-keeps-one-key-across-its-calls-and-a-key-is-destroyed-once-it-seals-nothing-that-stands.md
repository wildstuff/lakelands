# 126 — A delivery sealed apart keeps one key across its calls, and a key is destroyed once it seals nothing that stands

## What is decided

**Accepted** on lakelands#1938, with lakelands#1941 and lakelands#1935
(2026-12-10, by the operator). It amends
`docs/decisions/065-part-of-a-source-may-be-taken-back.md` (each call
makes a key of its own for a delivery; a key that sealed nothing is
destroyed with the source; a redelivery is its own) and
`docs/decisions/087-an-ingest-may-carry-a-delivery-per-record-each-sealed-apart-under-a-key-of-its-own.md`
(a later call under the same delivery id gets a key of its own; a key
made for a record then refused or counted a duplicate is destroyed with
the source). Both carry a note that names this record. It also extends
`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`:
an erase of a record destroys apart keys, which 115 allowed only for a
quarantined row.

It is built in three parts: the row per pair, a later call sealing
under its key, a new key after an act takes it, and the race between
two calls of one pair (lakelands#1938); a key that seals nothing
destroyed after its window, a key an append in doubt names kept
(lakelands#1941); and the erase of a record destroying the apart keys
whose every value it takes, each with its source, the one walk deciding
which as the act runs and as its owed finish reads them again
(lakelands#1935). The last sections say what it cost to build.

The operator accepted it without a raise of any ceiling: the budget for
its build is decided in the round after this one (lakelands#1977).

The rules are stated over records, fields, references, versions and
commit windows. A held write, a piece of bookkeeping or a delivered fact
is only an example of what a record may be.

On `develop`, for the release now being cut, the store holds an apart
key no longer than the window that uses it (lakelands#1937,
lakelands#1967), and the keyring is one SQLite file per lake with one
row per key (lakelands#1940). What is
left is how many keys there are. Every ingest call made a new key for
each (source, delivery) it sealed, so a delivery sent again, in whole
or in part, made a key again. A duplicate made one too, though it seals
nothing. A host's first lakes reached about 18 000 apart keys
(lakelands#1937). A drill of 60 calls of 1 000 deliveries grew the
keyring file to about 10.2 MB, about 170 bytes a key, and the same 60
calls all sending duplicates grew it the same (lakelands#1967). In
the other direction, an erase of one record (115) destroyed no apart
key, even where every value the key sealed was that record's, so the
erase redacted where it could have shredded (lakelands#1935).

### What names a delivery across calls is its (source, delivery) pair, and the log keeps its key

A delivery is named across calls by its source and its delivery id:
the record's own delivery where it names one (087), else the call's,
else the one the store makes from the call's first position. Since
format 17 every `record_ingested` carries its `delivery`. Since
format 18 it carries `sealed.apart`, the apart key its values were
sealed under. So the log already says, at each write, which key a
(source, delivery) pair sealed under. A later call finds the key there
and does not make one.

- **The fold keeps one row per pair sealed apart.** When the fold meets
  a `record_ingested` or a `record_quarantined` whose `sealed.apart`
  names a key, it keeps, for that event's source and delivery, the key
  and the position. A later event of the same pair under another key
  overwrites the row, so the row names the key of the newest write of
  the pair; one under the same key leaves it, so the row grows by one
  entry per key, not per write, and its position is that of the first
  write under its key. The row is
  kept the way the store already keeps its own rows beside recorded
  outputs (`sys:kept`, `sys:timed`, `sys:forgotten`, `sys:removed`, and
  `sys:unjudged` for a whole fold in place not yet judged):
  under a reserved name, `sys:apart`, with the digest of the source and
  the delivery id as its input. The projection holds no delivery id in
  the clear for this, and a rebuild folds the same rows from the same
  log.
- **The keyring learns nothing new.** `KeyStore` keeps the shape it
  has on `develop`. It still makes a key for a source with `create_apart_many`,
  gives it by its id and destroys it by its id. A keyring row still
  holds no delivery id and no position. A delivery id is often a
  person's, and a second record of what an act takes, kept beside the
  keys, could disagree with the log (lakelands#1940). A
  `create_apart_named(lake, source, delivery)` is therefore not added.
- **A window seals under the key the row names, where the key is
  live.** Before a window asks for keys, under the writer and caught up
  with the log, it reads the row of each pair it would seal. Where the
  row names a key that the keyring gives, and that no act of removal or
  erase has destroyed or doomed, the window seals under that key and
  asks for none. Where there is no row, or its key is gone, the pair
  goes into the window's one request (087), as today. The call's map of
  keys stays as a cache of what it read or made, and the row wins over
  it. A key the call made in an earlier window and the row now names is
  the same key.
- **Reuse is the rule under `sealed_apart`, and there is no option for
  it.** The operator decided this on lakelands#1938 (2026-12-08). A
  lake written before keeps the per-call keys it has, and its rows name
  the newest of them. Only new calls reuse.
- **After an act took the key, the next write takes a new one.** An act
  of removal (065) or an erase (115) that destroys a key also makes the
  row stale. The window sees that the key is destroyed or doomed, as
  `kept` sees it today, and asks for a new key. What it writes after
  the act is not the act's. For an erase this holds only through the
  next section's rule on the act's source.

### Two calls racing for the first key of one delivery cannot both keep one

Every window decides under the lake's writer, caught up with the log,
and only the holder of the lease appends. So two calls that write the
same (source, delivery) take turns window by window. The first window
to seal for the pair makes the key, and its commit folds the row. The
next window, of either call, reads the row and seals under it. The
reading happens under the writer, after catching up, and so after the
commit. Within one window, two records of one pair already share one
key (087).

There is one case the lock does not cover. A window can make a key and
then append nothing under it: its records were all refused or
duplicates, its append failed, or it lost the lease. That key is
destroyed after the window, by the next section, so it never reaches a
row. The fold names in a row only a key that a committed event names.
Racing calls therefore leave at most one live key per pair at any
committed position. An earlier lake is the one exception: its per-call
keys stay as they are.

### A key that seals nothing is destroyed after its window, never before its commit

lakelands#1941 asked what becomes of a key that seals nothing held. Of
its three options, this record takes "not made" where it can, and
"destroyed at the window's end" for everything else.

- **Not made.** Because of reuse, a duplicate of a delivery that has a
  live key asks for no key: the row answers before the request. This
  covers what the drill of lakelands#1967 measured, a whole call of
  duplicates. The window's one request still comes before judging (087
  measured why), so a pair with no row whose records then all turn out
  duplicates or refused does make a key.
- **Destroyed after the window.** After the window's commit, the store
  destroys every key the window made and its append does not name in
  any `sealed.apart`, with `destroy_apart`, and drops it from the
  call's map. This covers the refused records, the duplicates with no
  row, the records an act doomed within the same window and moved to a
  new key, and a window whose append was rolled back or refused. The
  same holds where the window's append was refused before any commit:
  the key is destroyed when the window gives its answer.
- **Never before the commit.** A key the append names is destroyed
  only by an act (065, 115), never by this rule. A key is destroyed
  only once the window knows its append either committed without
  naming it or did not commit.
- **A crash between making and committing leaves a key that names
  nothing.** It opens no value, because no event names it. The cost is
  one keyring row, about 170 bytes. Nothing sweeps it in this round
  (the first open question).
- **An act in the same window.** Where an act of removal names a key
  while a call still writes under it, the call's next window takes a
  new key, as 065 says. The key the act named is destroyed by the act's
  finish, not by this rule.
- **`refused` and duplicates are answered the same.** A refused record
  and a duplicate both leave no value under the key. Neither changes
  the call's answer or its order of refusals (016, 087).

The keyring grows by one row per (source, delivery) that sealed at
least one value, plus one per act that cut through a pair still being
written. It no longer grows by one per call or per duplicate.

### A redelivery is still found by the unchanged test, not by its id

lakelands#1938 asked whether, under the same key, a redelivered
unchanged record seals to the same box and so is a duplicate by its id.
It does not. The nonce of a box is made from the source, the type, the
record key and `version - 1` (`docs/log-format.md`, the nonce). The
ingest id covers that same version before and the box (§3). A
redelivery meets the record at the version the first write made, not
at the one before it. So even under the kept key, its box and its id
differ from the first write's. It counts as a duplicate because the
unchanged test finds its values equal to what stands, and a met id
plays no part. That is how 065 and 087 count it today, and 126 does not
change it.

065's "a redelivery is its own" stays true of everything but the key.
A redelivery has an id of its own and is judged by the unchanged test.
A redelivery that changes nothing writes nothing, as before. Under 126
it also makes no key where its delivery has a live one, because the row
answers before the request. A redelivery that changes a value writes
under the delivery's kept key, not a new one. The id is the same only
for a retry of the same call against the same state, which was already
so before 126.

So the cut this record first counted is withdrawn: −40 specification
lines from rewriting the rows of 065 and 087. The rows that pin a
redelivery are kept as they stand, because their answer does not
change. The rows that pin a key per call are rewritten in place, but
their saving is not counted (see the sizing).

An output is sealed under the oldest version composed with every apart
key that sealed a value it reads (065). It reads which keys those are
from the `sealed.apart` of the value's own event (083). Nothing about
that changes: a rebuild composes the same keys for events before and
after 126, because the event names them either way.

### An erase destroys every apart key whose sealed values it all takes

115's rule was that a key is destroyed only where it seals no value
outside the selection. That rule now covers every selection, not only
a quarantined row:

- **A record selection.** The erase destroys every apart key that a
  selected write names in `sealed.apart`, where no write outside the
  selection names it. This means every `record_ingested` and
  `record_quarantined` before the act, of any record, under any of the
  key's source's deliveries. Under a delivery per record (087), that
  is the record's own key. Under reuse, it is one key across every call
  that delivered that record.
- **A field selection.** A box seals all of an event's sealed members
  under one key (083). The key goes only where every value it seals in
  every event naming it is taken: the box holds no member the erase
  leaves standing. Where a record's box also holds another erasable
  field, the erased field is redacted and the key stays.
- **Values written together.** Where a delivery carried several
  records, the key seals every record's values. Erasing one of them
  destroys no key: the others are outside. Their values are redacted,
  as today, and the report names no apart key.
- **Outputs do not hold a key back.** An output over a value under the
  key dies with the key, as 065 says ("An output dies with either
  key"). An output is derived from values, and is not counted as a
  value outside the selection.
- **The event and its finish.** `values_erased` already names, in
  `apart`, the apart keys it destroys. A record selection fills that
  member too. Each key named there is named in the `sealed.apart` of
  one of the selected writes, and that write's `source` is the key's
  source. So the event needs no new member.
- **The act's source is known per key, on every path that guards a
  write.** Today the writer learns that a key is taken through three
  paths: the act it meets (`Removal::destroyed`), the doom it lays at a
  reopen for an owed act (`tell_owed`), and the `kept` check of a
  window. All three key on the act's one source, which `owner` gives
  only for a quarantined row. For a record or field selection that
  source is none, so all three would pass a key the erase names.
  Without reuse this was harmless, because no later call wrote under an
  erased key. With reuse it is not. Suppose a writer crashes between
  the `values_erased` append and the key's destruction. The next window
  reads the `sys:apart` row, finds the key still in the keyring, and
  seals new values under it. Then the owed finish destroys the key, and
  those values are lost. So each apart key an erase names carries its
  source, read from the selected writes that name it. The act's own
  writer reads that source from the walk it already makes. A reopen
  reads it once per owed act, from the `source` and `sealed.apart` of
  the selected writes. The doom, `destroyed` and `tell_owed` paths all
  take it from there. `owner` keeps its meaning for versions: a record's
  versions are many sources', and none is destroyed. The writer dooms
  the act's keys before its append, as for 065's act. A window that
  meets a doomed or destroyed key takes a new one, whichever act named
  it. The crash row below pins this.
- **`require_shredded`.** It answers per value, as 115 states. A value
  counts as shredded where a version that sealed it is destroyed or an
  apart key that sealed it is destroyed. A record whose values are
  shredded in part, and redacted in part, is refused under
  `require_shredded` with `erase_not_shredded`, and `unshredded` names
  the fields that are only redacted.
- **Every copy, as for an act's key.** The log's bytes, hashes,
  positions, segment digests, checkpoints and the feed stay as they
  are, and a verification passes as before (065: no byte leaves the
  log). A mirror stops at the act, as 065 and 115 say. An export carries
  the act. An import, or a restore with an older keyring, destroys the
  named keys at its finish, as 065 says of a restored key store. A
  backup of the keyring taken before the act still holds the key. That
  is true of every key an act destroys today, and the guide on backups
  says so already.

### It changes neither the log format nor the seam

No kind, member or encoding is added. The row is folded from members
that exist since formats 17 and 18. `values_erased.apart` keeps its
meaning, "the apart keys it destroys", for a record selection as for a
quarantined one. A destroyed key that is not named reads as it reads
today. `docs/log-format.md` gains one sentence at `values_erased`: the
source of each named key is the source of a selected write that names
it. That sentence specifies the reading, and does not change it. The
page also says, where it lists the store's own rows, that `sys:apart`
is folded from `record_ingested` and from `record_quarantined`.

### The conformance rows and pages that change once it is built

Rows kept as they stand:

- `ingest_skips_redeliveries_and_unchanged_records_but_writes_a_revert`
- the redelivery row of `removed.rs`
- `a_call_writing_past_an_act_takes_a_new_key_apart`
- `require_shredded_refuses_a_plaintext_value`

Rows rewritten in place:

- `a_window_asks_for_its_keys_apart_in_one_request`: a pair whose row
  names a live key is not asked for.
- `a_delivery_a_record_names_is_sealed_under_a_key_of_its_own`: one key
  per pair within a call, as before, and the same key at a later call.
- `an_apart_key_is_destroyed` (erase): a record selection too.
- `an_output_over_an_ingest_sealed_apart_does_not_read_a_leftover_row`
  (`crates/lakelands-store/src/sealing/tests.rs`): the name `sys:apart` is
  also an output name there, over a leftover 0.19 row keyed by source and
  position. The new row is keyed by source and delivery id, so the two
  do not collide, but the test is rewritten to say so.

New rows, each on every engine:

- a later call under one delivery seals under the key the first wrote,
  and so does a reopen between the calls;
- a call of duplicates only asks the key store for no key;
- a key a window made and its append does not name (refused, a
  duplicate with no row, a rolled-back append) is gone from the keyring
  after the window, and a named one is not;
- an act of removal and an erase each make the next call take a new
  key;
- an erase of a record sealed under a delivery of its own (087) shreds
  it and passes `require_shredded`; one written together with another
  record destroys no key and redacts;
- **the crash row**: erase a record sealed apart under delivery `d`,
  with the key store failing to destroy (the act owed); reopen; write
  again under `d`; run the owed finish; the new values still open, and
  the erased ones read as erased.

Pages:

- 065 and 087, already marked as amended;
- 115, for the record selection's apart keys;
- `docs/log-format.md` at `values_erased` and at the store's own rows;
- the ingest guide's paragraph on `sealed_apart` and delivery ids,
  which states the per-call key.

`KeyStore` stays as it is. The row takes no method on `ProjectionView`
or `ProjectionStore`, because it uses the reserved-name rows that exist.
The seam width stays at 116 of 116.

### What it costs to build

Each part is sized against shipped work of like kind. Those were
measured as the net Rust lines of their merges over the first parent,
under the pathspecs of `scripts/gates/core-size.sh`.

The row and the reuse: the fold row, its read under the writer, the
call's map as cache, and the act making the row stale:

| Like | Product | Specification |
|---|---:|---:|
| a delivery per record, one key per pair, one request per window (lakelands#1532) | +124 | +346 |
| keys apart held no longer than their window (lakelands#1967) | +43 | +149 |
| this part | +80 | +220 |

The key that seals nothing, destroyed after its window:

| Like | Product | Specification |
|---|---:|---:|
| keys apart held no longer than their window (lakelands#1967) | +43 | +149 |
| this part | +30 | +100 |

The erase of a record destroying apart keys. This changes the walk's
tally to keys by source for every selection and adds the box rule for a
field. It also carries each key's source into the doom, `destroyed` and
`tell_owed` paths, and adds the crash row:

| Like | Product | Specification |
|---|---:|---:|
| the erase act, whole (lakelands#1801), the upper bound | +826 | +879 |
| this part | +75 | +200 |

**The sum.**

| | Product | Specification |
|---|---:|---:|
| the parts | +185 | +520 |
| count at `31652f33` | 120 836 | 211 499 |
| ceiling | 121 000 | 211 500 |
| room | 164 | 1 |

These parts are estimates. lakelands#1967 itself ran to +43 against an
estimate of +10 to +20, and +149 against +80 to +110. At the ×1.35 the
operator's reserves were reckoned at (`docs/budgets.md`), the parts
would be about +250 and +702. The factor is shown only as a range, and
nothing below rests on it.

**Cutting comes first.** One cut pays:

| Cut | Product | Specification |
|---|---:|---:|
| `kept` and the call's map fold into the row's read: one lookup, not two | −15 | 0 |

The cut of −40 specification lines this record first counted is
withdrawn, because the redelivery rows stand (see above). No item in the
core crates is deprecated, and no diet inventory of either budget is
open, so this is the cut found.

**What is left after it:**

- product: 120 836 + 185 − 15 = 121 006, over its ceiling by 6 lines;
- specification: 211 499 + 520 = 212 019, over its ceiling, and over
  212 000.

The round raises no ceiling (the operator's answer on lakelands#1977,
2026-12-10, over records 124, 125 and 126). The build lands after
lakelands#1958 and lakelands#1961 have made the room, and its pull
requests measure their lines against it. Should the room not suffice,
the operator names the part that waits. The budget for building this
record is decided in the round after this one (lakelands#1977); this
round raises no ceiling.

## Open questions

These are the operator's. Each has a recommendation.

1. **Keys of earlier releases that seal nothing.** **Answered (2026-12-10): as recommended.** Duplicates and
   refused records made keys in the release being cut (0.37.0,
   lakelands#1972) and before. Telling them
   apart means a walk of the whole log against the keyring. Recommended:
   leave them. The keyring's capacity figure (lakelands#1941, item 6) is
   measured: about 170 bytes a key in the SQLite file, from 10.2 MB at
   60 000 keys (lakelands#1967). So 18 000 keys are about 3 MB, and
   each new call stops adding to them. A sweep, if one is ever wanted,
   is a command of its own in a later release.
2. **An operator command for `erase_values`.** **Answered (2026-12-10): as recommended.** 115 gave erase no door
   and no CLI command. Its siblings `lakelands forget`,
   `lakelands values remove` and `lakelands thin` have one.
   Recommended: not in this round. It is a door, not a key rule, and the
   budgets have no room for it. It goes to an issue of its own.
3. **Where the row lives.** **Answered (2026-12-10): as recommended.** Recommended: under the reserved name
   `sys:apart` beside the store's other rows, for no seam method. The
   alternative is a table of its own, with a read on `ProjectionView`
   and a write on `ProjectionStore`. That costs two seam methods at 116
   of 116, and so a raise of the seam width as well.
4. **The raise.** Answered on lakelands#1977 (2026-12-10): none; the
   cuts pay the round. The budget for building record 126 is decided
   in the round after this one (lakelands#1977); this round raises no
   ceiling.

## Why

**The log already holds what a reuse needs.** Each write names its
delivery and the apart key it sealed under. Reading the key back from
there keeps one account of what a key sealed: the log's. The keyring
stays a store of bytes by id, as lakelands#1940 made it. A delivery id
in the keyring would be a second account, and would keep a person's
identifier next to the key that shreds it.

**A key per call answered no question anyone asked.** An act selects by
delivery, and takes every ingest of that delivery before it (065). It
never needed to tell two calls of one delivery apart. What a key per
call bought was a fresh key for a redelivery, and that is what made
redeliveries and duplicates grow the keyring.

**What reuse costs is coarser cuts by time.** An act selecting by a
time of the log's clock or a time seen destroys a key only where it
takes all its values. A delivery kept open across that time now spans
the cut, so its values are redacted where earlier they might have been
shredded. A selection by delivery shreds as before, and that is the
selection 065 made keys apart for.

**Destroying after the commit is the only safe order.** A key
destroyed before its window's commit could be one the commit named,
which would turn written values into lost ones. A key left after a
crash names nothing and opens nothing. Leaving such a key costs bytes.
Destroying a key too early costs data.

**An erase that can shred should.** 115 already destroys a quarantined
row's key where it seals nothing else. A record written as its own
delivery is the same case, and keeping its key made `require_shredded`
fail for no reason the caller could see.

## What it is not

- **Not a change to `KeyStore` or the keyring file.** No method, no
  column, no delivery id.
- **Not a change to the log format.** No kind, no member, no encoding;
  one sentence of reading at `values_erased`.
- **Not a sweep.** Keys made before 126 that seal nothing stay, and a
  crash orphan stays (open question 1).
- **Not fewer keys for one call.** A call of many deliveries still
  makes one key per pair (087). The saving is across calls.
- **Not an erase door.** `erase_values` stays a facade call, as 115 has
  it (open question 2).
- **Not built whole in this release.** The row, the later call and the
  race are built (lakelands#1938); the rest is sized for the release
  after (lakelands#1941, lakelands#1935).
