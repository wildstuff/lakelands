# 049 — A view the fold keeps

## What is decided

### The fold keeps a view's records, and a read of the view answers them

098 keeps a kept view's head alone and its order entries in
`view_order`; 099 builds a view in parts, and a read computes until the
build is whole; 102 strands a group whose members were thinned.

A view asked for by the setting `view_kept.<type>` has its records kept
in the projection by the fold, one for each group, and a read of the
view answers them. **A kept record is exactly what the read would
compute, or the view says at that position that it is not and the read
computes, or the members it was computed from are gone and the view says
the group is stranded, answered at the head alone.** Nothing kept
imitates an order the computation takes; the computation at the read
stays whole and answers wherever the kept form would have to reproduce
one.

- **Asked for by a setting.** The `sys.setting` record
  `view_kept.<type>` with the value `true` asks for the view to be kept.
  A write of it for a view that cannot be kept is refused, naming the
  measure and why. The value `false`, and a setting never written or
  retired, ask for nothing; any other value is refused as invalid,
  naming `value`. While an object set holds the view, or a view over
  it, the value `false` and its retirement are refused
  `view_kept_for_set`, naming the set
  (`docs/decisions/066-a-set-holds-a-kept-view.md`).
- **What can be kept is read off the declaration.** A view with no
  parameter and no clock, that reads no field computed at the read
  (052; so a view over a field paired by `in_force` computes at every
  read, and `view_kept` for it is refused `kept_at_read`), each of whose aggregate calls is a function of
  its values as a multiset: any `count`; a `sum` or an `avg` of what is
  certainly a number; a `min` or a `max` of what is certainly a number
  or an instant, and a `first(f, by)` or a `last(f, by)` whose `by` is
  certainly one, whatever `f` is. An extreme, as these four are called
  here, is kept under any group fields the write fixes, or none: when
  its holder leaves, the next is sought in the order the fold keeps, by
  a digest of the group's key (below), which is the same whatever the
  group fields' kinds, and one digest for a view with no group field.
  A group field computed at the read is refused, as above. A view over
  a view is kept while that view is.
- **A group may be a bucket term.** A view's `group_by` lists source
  fields, and at most one term among them, written as an aggregate's
  named group key is: `{"name": "hour", "expr": "date_bucket(at, 1h,
  '2026-01-01T00:00:00Z')"}`, one `date_bucket` over one source field
  of instants or dates, its other arguments written out, under a name
  the view type declares as a field. Its records, key, reads, kept rows
  and the sets and triggers on it are those of the twin view grouped by
  an equal derived field of the source (066), and the source type does
  not change: `describe` of the source is the same before and after.
  `describe` of the view shows its `group_by` as declared, the term
  with its name and expression. Another expression and a second term
  are refused `group_term`; a merged source and a bundle's view group
  by fields alone, and a view grouped by a term that merges a source is
  refused `group_term_merged`, since no group of the merged source would
  meet the term.
- **Under a name no type can bear.** A view's kept records are put under
  `sys:kept.<view>`, which holds a character no type name may. No write,
  link, walk, preflight or fold reaches them by a type's name: a
  reference to a view is refused, kept or not. Only the view's
  own read asks for that name. Its state is recorded under the seam
  `sys:kept`, and every seam beginning `sys:` is the store's own. A log
  that names either, or writes a record of a view, comes from no door
  and is not folded past that event (lakelands#621).
- **One record a group, with its folds.** A kept record holds the
  group's fields as the view's record holds them, and beside them, in a
  field no read answers, what the group keeps in place of its members
  for each source of the view: counts, sums by scale as integers, an
  extreme with its holder's key. The fold changes a group by the member
  that arrives, leaves or changes, and never reads the group's other
  members: an extreme whose holder leaves reads the next one from an
  order the fold keeps beside (below).
- **Two faces.** A restricted record is a member for a reader with the
  `restricted` grant and for no other. A group keeps its folds for both:
  the record's own fields are the open face's; where the whole face
  reads otherwise, the record holds its fields too, and the reader with
  the grant takes them. A group whose members are all restricted has a
  restricted record, which the engine leaves out for every other reader.
  A group can be on the open face alone as well: a view over a kept view
  takes each face of an inner group as that face's member, and its
  `where` can hold over the open one and fail over the whole one. Its
  record says so, the reader with the grant is answered none of it, and
  it counts among the groups that read otherwise on the whole face.
- **A state of counters.** For each kept view the fold records, at the
  position of the event that changes them: whether its records are
  whole, how many groups are not exact on each face, how many read
  otherwise on the whole face. A read
  answers the kept records where the state at its position says whole
  and counts no group that is not exact for the reader's face, for the
  view and for every view it reads through, and, at a valid time, where
  no valid time is declared in the view's tree, its own or a source's,
  merged and nested ones included, judged by the declarations alone
  (lakelands#910); it computes otherwise. So a refusal, its sentence and
  its order are always the computation's own.
- **What is not exact is counted, never returned.** A measure that
  fails over a group (a division by zero, a value its field would not
  take written, 023), a member whose argument does
  not fold, a sum outside what exact arithmetic holds, an extreme over
  a number and an instant: the group is flagged and counted, its other
  folds go on, and it is exact again when the cause leaves. Noting a
  member, putting a group
  and making a view return no error but the engine's, so no view can
  stop the lake.
- **A group whose members have gone is stranded.** Where an act thins a
  type's records past a horizon (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`),
  the fold notes no member leaving: the group keeps the folds its thinned
  members gave, and the record bears the mark `sys:stranded`, one mark for
  both faces. A read answers it as stranded, never as the computation. It is
  exact: it was exact when it became stranded (the act refuses one that is not,
  `KeptNotExact`), and every change it can take since — a member's
  arrival, or a present member's leaving or change — is the fold's; a
  correction to a thinned member is refused (`Thinned`), so no fold it
  holds is contradicted, and `not_exact` never counts it; the state's
  `stranded` (102) does. Its order entries stay, so an extreme whose holder
  was thinned keeps its holder. A group that held no thinned member at any
  position computes as before at every position; a stranded group answers at
  the head only, and a
  read at an earlier position says it cannot answer it. A group of a view
  over a view is stranded where it holds a stranded inner group, and its
  earlier-position read is refused naming the inner. A make of a view
  after the thinning carries each stranded group's record where the event
  leaves what it folds, and is refused `StrandedMake` otherwise; every
  event that would make a view whose source records are thinned kept — a
  `view_kept.` setting, a declaration, a migration's step — is refused
  `KeptOverThinned`.
- **Made by noting from nothing.** A view becomes kept in the fold of
  the event that makes it so: its setting, or a declaration under which
  it can be kept. Every record of its sources is noted as arriving, a
  page at a time, and every group is put once. The folds of every group
  of the view are held until the transaction that folds that event
  ends. A view stops being kept in the
  fold of the event that makes it so: its records end there, and those
  of every view that reads it.
- **An event that changes what a view reads under its records makes it
  again.** The view or a source declared again; a migration whose step
  reaches a source's records (the migrated type, the types whose keys or
  references move, the link types records move between); a write of a
  setting that an expression of the view names; at a writer's open, a
  copy of the time-zone database other than the one that cut a view a
  zone cuts (098). The view is ended and made in that event's fold.
  Nothing is noted from inside a migration's step.
- **An extreme is held by the first member of its order.** A `min` or
  a `max` orders its members by their value's sort key (a number before
  an instant), the greatest first for a `max`, and equal values by the
  least key; its holder is the first. A `first` and a `last` order by
  their `by` the same way, the greatest first for a `last`, and answer
  the holder's `f`, which the kept record and the order's entry carry
  beside the `by`; a member whose `by` is null is in no order. So the
  holder is a function of the members, whatever the order they came in,
  and `describe_type` says `kept` of such a view as of one with a `min`.
- **The fold keeps that order, and the next holder is its first entry.**
  Beside the kept records, under `sys:order.<view>`, the fold keeps an
  entry for each member of each extreme, put in the fold of the event
  that moves the member. Its key is the source and the call, a digest of
  the group's key, the face, the member's place in the order and its
  key; it holds the value as the fold read it. On the open face every
  member has one under `o`. On the whole face a member has one under `w`
  where its `o` entry would not serve: a restricted record of a source,
  and every member that is a view's record, whose faces may read
  otherwise. Where a holder leaves, the next is read in that event's
  fold: the first entry from where the holder stood, the transaction's
  own entries laid over the engine's. That reads one entry, and one
  batch more for each run of entries the transaction ended ahead of it;
  never a member, at any size. A whole face whose folds are the open
  one's has no restricted member and takes the open face's holder.
- **An order is read at the head only.** An engine keeps one entry for
  each key of an order name in a place of its own, apart from the
  records: a put replaces the key's entry and an end deletes it
  (`put_order`, `docs/seams.md`; lakelands#1690). Only the fold reads
  it, at the head, by the key-ordered page every engine has. A log that
  names a type beginning `sys:` comes from no door and is not folded
  past that event, so no event writes into an order.
- **An order ends as a whole.** Where a view ends, its order ends in
  one call to the engine (`end_order`), whatever its size, and the
  transaction marks the name ended: a seek after that in the same
  transaction reads only the entries put since, never the engine's. So a
  view ended and made again in one event holds nothing for each entry it
  ended, and its next holder comes from the entries the make put.
- **An order that has lost its entries is not trusted.** Where a seek
  finds no entry while the extreme still counts members (an entry deleted
  under the view), the group is not exact and is computed: never an
  exact `null`.
- **Every decision is one event's, but one.** What the fold does to a
  kept view it does in the fold of one event, on what the lake holds at
  that event: nothing waits past its event, and nothing depends on where
  a transaction ends. So a rebuild, a catch-up and an import leave the
  records and the state the live appends left. The one exception is the
  make after a declaration that computes a source's records again: it
  stands where those records are put, before the first later event
  that reads a record or at the transaction's end, so a rebuild whose
  page holds the declaration and later events makes the view at a later
  position than the live appends did, with the same records; as of an
  earlier position a kept view is computed in either (lakelands#631, and
  098, where the fold keeps a group's latest record alone).
- **The state is each event's, the put is the transaction's.** Every
  reader inside a transaction reads the fold's own copy of a group, so
  the engine's record of it is put once, at the transaction's end, as its
  last event left it, its `since` the position of that event. The order
  entries stay put per event. A declaration or a `sys.` setting between
  the writes needs no put of its own: what an engine indexes from its rows
  at that event, the group's later put replaces (lakelands#2417).
- **An append pays for the views that read what it wrote.** The state
  of a kept view is read in when a record it reads is written, and all
  of them at a setting's write or a declaration; a lake with no
  `view_kept.` setting reads none, in an append or in a read.

### The whole face is paged by the engine too

A kept record's own fields are its open face. Where the whole face
reads otherwise, the record holds that face inside its folds and bears
the mark `sys:differs`; the state counts those groups. So the reader with
the `restricted` grant reads the whole face as two streams. The engine
pages the kept records without the mark, restricted ones included,
under the reader's filter and order: their whole face is their own
fields. The few with the mark are found by it, each taken whole (a group
on the open face alone is dropped), filtered and placed by the store,
and merged into the page by the engines' one ordering. A cursor and an
`offset` walk the merge. A count is the engine's count of the kept
records less those with the mark whose own fields pass the filter, plus
their whole faces that pass. A single record takes its face from its
own folds.

A page in key order holds its rows and the differing groups; a count is
the engine's and those groups. The groups that differ are those with a
restricted member whose faces then read otherwise, which is the rare
case the counter is kept for; where most groups differ, the merge holds
most of the view, which is no more than the read held before.

**Why.** Before, once one group's faces differed, the reader with the
grant was answered from every kept record at each call: at 100 000
groups a page of 10 took 408 ms and 321 MB on SQLite, and `get` of one
group 324 ms and 321 MB, against under a millisecond for every other
reader. That reader is most often the lake's owner. A second stored type
holding the differing groups' whole faces, paged by the engine as well,
was weighed and left out: it adds a kept name whose records the fold,
a rebuild, an import and a purge must put and remove whenever a group
starts or stops differing, for a set the counter says is small.

## Why

A view's read walks its source: at a hundred thousand records a view
answers in seconds where a stored type answers in milliseconds, and a
host that shows a report cannot wait for it. The alternatives were a
table the host maintains (two sources of truth for one number) and a
cache of computed answers (stale by construction, or invalidated by
every write). Keeping the records in the fold makes the view's answer
part of the projection, at every position, with the log still the one
source.

The principle is what three rounds of review left standing. Each
attempt to make the kept fold reproduce the computation's order (of
keys, of sources, of probes, of scales) had a state it got wrong. So
the kept form answers only what is a function of the group's values,
decided by the declaration, and counts everything else; where the count
is above zero the computation answers, with its own refusal.

A setting and not a declaration, because whether a view is kept changes
no answer: it is the lake's configuration, as an order index is (041).

The next holder is read in its event's own fold, and not at the end of
the transaction, because a transaction is what the fold commits: an
append when live, a page of events in a rebuild, which a lake and its
rebuild do not share. Before the order, a group was read again over a
bound of 8 192 records and given up past it: at 100 000 members a page
of 10 then took 291 ms against 0.5 ms, for every reader, until the view
was made again. The engine's lookup with an order, ordered by the
argument, reads the whole group as well (256 ms at 100 000), and an
index of the engine on a type's group fields and argument would serve
only a stored source and an argument that is a field: a source that is
a view, an expression and the whole face are the fold's own values. So
the fold keeps the order, and asks of the engine only the first record
after a key, which every engine answers by a seek. An entry costs one
put of a small record for each member of each extreme, and an end and
a put when its value or group moves: about 6 % more on a write the view
reads, on SQLite at 100 000 members.

A migration makes the view again because a step moves keys, types and
values under every group at once; noting it record by record from
inside the step would be a second walk with the transaction's own
writes laid over, and the make is that walk, exact, in a transaction
that already walks the type.

## What it is not

- **Not the engine's page alone for every reader.** For a reader
  without the `restricted` grant, and for one with it while no group
  reads otherwise on the whole face, the page, the count and the single
  record of a kept view are the engine's, as a stored type's are; the
  filter, the order and the masking are the read's own. Once groups'
  faces differ, the reader with the grant is answered the engine's page
  of the others merged with those groups (above).
- **Not sub-linear in every read.** A page in another order than the
  key's reads the whole view for every reader, unless `sort_index.<view>`
  asks for an order index on its field (lakelands#668, 041). An
  aggregate other than a count and a pattern's start read every group,
  a page of the kept records at a time, and the records a pattern
  reaches are read by their keys: their time goes with the view, their
  memory with a page (lakelands#731). A later page of a cursor walk, read as
  of its first page's position, finds the differing groups by scanning
  the kept type in key order: its memory is bounded by them, its time
  goes with the view; the text index that finds them serves the head.
- **Not free to make.** Making a view with a `min` or `max` holds
  about 270 bytes for each member of each extreme until the make
  commits, and writes one row for each; making the view again writes as
  many, and ending it deletes its order in one statement. On SQLite, a
  `max` over 10⁶ members in 1 000 groups was made in 28 s at a peak of
  549 MB more (5.5 s and 281 MB without its entries) and ended in 7 s,
  holding nothing more; a source declared again ends and makes the view
  in one event, about 35 s under the writer.
- **Not for every view.** An extreme over a text (a `first` whose
  `by` is one), a sum over what may be a text, an extreme under any
  other group field or a second bucket, a view with a parameter or the
  clock compute, as before.

## How it came to be

- The first version: a view asked for by a setting is kept by the fold
  and its read answers the kept records; an extreme whose holder left
  was read again over a bound of 8 192 records, and its group given up
  past it; a reference to a view, refused before a view could be kept,
  stayed refused (lakelands#575).
- A log that names the seam `sys:kept` or a kept name, or writes a
  record of a view, is not folded past that event (lakelands#621).
- The whole face is paged by the engine too: before, once one group's
  faces differed, the reader with the `restricted` grant was answered
  from every kept record at each call (lakelands#628).
- An extreme reads its next holder from an order the fold keeps, which
  replaced the bound and the group given up past it (lakelands#629).
- An aggregate other than a count and a pattern's start read the kept
  records a page at a time, where they read the whole view, and a page
  in another order names the order index that serves it (lakelands#668,
  lakelands#731).
- Corrected at the rewrite (lakelands#817): what can be kept names the
  field computed at the read, which 052 added and this record's list
  left out.
- Corrected at the rewrite (lakelands#817): any value of the setting
  but `true` was said to ask for nothing. The door refuses a value that
  is neither `true`, `false` nor absent as invalid, naming `value`.
- "No value" was said to ask for nothing: a setting's `value` is
  required, so none can be written without one. What asks for nothing
  is a setting never written or retired (lakelands#889).
- A group whose measure does not land in its field is flagged as one
  whose measure fails; before, the fold kept what the read answered
  (lakelands#839).
- `first(f, by)` and `last(f, by)` are kept as `min` and `max` are, and
  an extreme's group may add one bucket of time to its text and
  reference fields, so that a view of readings by meter and hour keeps
  its opening, closing, least and greatest value (lakelands#1603,
  lakelands#1605). Its holder is found again by the order the fold
  already keeps, sought from the group's digest, not by a range read
  over the source.
- An extreme is kept under any group field the write fixes, or under
  none, where it was kept only under text and reference fields and one
  bucket of time beside them (lakelands#1614): the seek by the group's
  digest needs nothing of the group fields' kinds.
- Amended by 098 and 099 (lakelands#1652), proposed for 0.23.0.
- A view's group may hold one `date_bucket` term over a source field,
  answered as its twin grouped by a derived field, a trigger on it too;
  until then the source needed the derived field (lakelands#1636,
  lakelands#1666).
- A kept view is read at the head alone and computed as of an earlier
  position, its key keeping its latest state; a kept view a zone cuts
  is made again at a writer's open under another copy of the time-zone
  database (098, lakelands#1677).
- Amended by 102 (lakelands#1639), proposed for 0.23.0: a group whose
  members were thinned is stranded, exact, answered at the head only, and
  carried by a make of the view.
