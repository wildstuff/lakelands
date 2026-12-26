# 116 — A principal asks a type's vector coverage and a purge's report

Two answers of the lake were the host's alone, with no principal:
`LakeStore::vector_coverage(ty)` counted every live record of the type,
and `LakeStore::purge_preflight(source, ty)` named every record and
type a purge would take, whoever asked. A host that shows either answer
to a person had to keep its own read and write checks in front of
them, and the lake's grants were never asked. A closed type, an
owner-scoped type and a field the person may not read reached the
person through a count or a report. So this record adds the two
questions to the caller's contract, asked as a principal.

## What is decided

### Two generic doors on the caller's contract, and no tool

**`Catalog` gains `vector_coverage` and `purge_preflight`, each asked by
a principal, and each appends nothing.**

- `async fn vector_coverage(&self, who: &Principal, ty: &TypeName) ->
  Result<Reply<Vec<VectorCoverage>>>` is a read: it is answered at the
  head, as `find` is, under the position it was read at.
- `async fn purge_preflight(&self, who: &Principal, source: &SourceId,
  ty: Option<&TypeName>) -> Result<PurgeReport>` is a write's
  question: it is asked through the context the `Catalog` was opened
  with, which is checked as a write's is, and the principal is resolved
  as at any write door.
- Both have default bodies that answer
  `Error::unbound(Seam::Operation { .. })`, as `judge`'s does (113). An
  implementor that does not count or purge compiles and says so. The
  crate's trait gains them without breaking an implementor. The WIT
  `catalog` resource gains both functions and the
  `vector-coverage-reply` record (034). The package version moves at
  the next release, as 034 says.
- Neither has a tool. Coverage is an operator's gauge of the embedding
  backlog, and a purge is a source's take-back, which a host decides.
  Neither is a model's question. `vector_coverage` and `purge_preflight`
  join the doors of the `Catalog` with no tool (014, amended).
- The `LakeStore` forms stay, unchanged, as the host's own lane. Their
  docs point to the principal's door.

### Coverage counts what the principal is answered

- A type the principal is not shown is refused as a read of it is:
  `not_found`.
- Only the embedding fields the principal reads are counted. A type
  whose embedding fields are all closed to it is answered an empty
  list, not a refusal, as a `find` of it is answered.
- A principal answered every record of the type, with no row narrowing,
  is counted as the host is: the vector index's count and the walk of
  what is due.
- A principal whose rows are narrowed is counted over the records a read
  answers it, and those records only. Every live record is walked, the
  ones it is not answered are skipped, and a record it is answered is
  counted embedded where its field holds a vector and due where it
  holds text to embed but no vector. The counts then match what that
  principal's search reaches.
- A text the embedder refused for good is neither embedded nor due: it
  is counted in `refused`, over the same records the other two are. Due
  is what a later call can still make; a refusal of the text does not
  fall until the text changes, so a host that waits on `due == 0`
  would otherwise wait forever. A changed text is due again, or
  embedded, and leaves `refused`. A failure that may pass (weather)
  stays due. Which records are refused a read `with_meta` says: the
  field's meta carries `refused: true` beside `error` (decision 010),
  and the count follows that flag.

### Coverage over a filter

`Catalog::vector_coverage_where(who, ty, filter)` answers the same counts
over the records `filter` selects. A host that embeds one part of a type
at a time asks whether that part is done, and does not have to keep its
own rule for what is due and what is refused for good.

The filter is `find`'s, and is judged as `find` judges it: a field the
principal may not read is refused, not evaluated, and a grant that takes
no filter or no count refuses it. Only records a `find` answers that
principal are counted. So the counts tell nothing that a `find` with the
same filter and a total does not.

It is a method of its own, with a default body that answers `unbound`, so
no caller and no implementor changes. It has no tool and no `LakeStore`
form. Over REST it is the `where` of the coverage door. It walks the
records the filter selects, and the whole type where no index serves the
filter.

### A purge's report is refused where the purge would be

- A type named that the principal is not shown is refused `not_found`.
  The purge selects as the host's does.
- Every record the purge would take is judged as the principal's
  retire of it at the authored door, by the same store predicate that
  door's retire runs: the type is shown and is not a view, its grant's
  `writes_only` can be applied to the type, it may retire the type, the
  authored door admits the type's retirement (a type only verbs retire
  is refused), it is told every setting the retire would name, the
  record is one it is answered, and it may write the record as it
  stands. One predicate keeps the report from drifting from the act it
  describes. A record that
  fails any of these refuses the whole report `not_granted`, naming no
  field and no record. A report that would reveal one record the
  principal may not touch is not given.
- A record of a type the principal is not shown is the exception: it
  is passed over, neither judged nor counted (nor refused as shared
  with another hand, which the act still refuses), and the report says only
  that the act may reach a type the principal is not shown
  (`beyond_sight`). The flag is set where the purge names no type and
  the source may bring a value into a type the principal is not shown,
  by the declaration, as the reach is judged below; it is decided by
  the grant and the declaration alone, never by the rows. Every count
  in the answer, what retiring the shown rows sets off among them, is
  taken as if the source had written no record of such a type; the act
  counts its own whole.
- An answered report names only what the principal is shown, and
  raises `beyond_sight` where the act may reach a type it is not shown.
  References
  are kept for relations it is shown on types it is shown, and only
  from records it is answered. Moved values are kept for the fields it
  reads. Unsearched types and quarantined rows are kept for the types it
  is shown.
- The right comes before the rows. A type the purge names is judged
  as the principal's retire of a record of it before any record is
  counted, so a type it may not retire is refused though the purge
  would take nothing of it; a type named that it is not shown is refused
  as above. Otherwise an empty report would tell one
  who may not touch the type the same as one who may, and whether a
  report is refused would depend on what the source holds at the
  moment, not on the principal's grant. A purge that names no type,
  and a value take-back, are judged before their rows over the types
  the source may bring a value into by the declaration: a type a field
  of which is a source's or shared, or an authored one that admits the
  source. Which types a source once brought in is not kept apart from
  its rows, and reading them would be the row read this rule comes
  before; what the source may bring is the ontology's, and says
  nothing of what it holds. Of those types, the ones the principal is
  shown are judged: one it may not read refuses the purge's report
  `not_found`, as its `find` does, and one whose grant narrows its
  records and holds `whole_sets_only` or `key_or_listing_only` refuses
  either report. A type it is not shown is passed over, so no refusal
  names one, and its records are passed over as above. A narrowing on a
  type the source cannot reach refuses
  nothing: the act cannot touch it, and the report is the one an
  unnarrowed principal is given. The write right of a purge naming no
  type is still judged by the records it would take.
- The read refusal is `find`'s, not a report silently narrowed to what
  the principal reads. A report that left out a type the purge takes
  would understate the act, as a narrowed report would (below).

### A value take-back's report is refused where the take-back would be

- `remove_values_preflight` is asked by a principal on the `Catalog`
  beside `purge_preflight`, on the same wire, and is judged the same
  way. Every type the selection reaches is judged first as the
  principal's write of it: it must be shown the type, the type must
  not be a view, its `writes_only` must apply, and it must be able to
  write every field the take-back would take. A take-back that keeps a
  record and only takes values from it asks no right to retire, so
  the type is not judged as a retire. Every record the take-back
  would retire is judged as the principal's retire of it. Every record it would keep but take values from is
  judged as the principal's write of the record without those values:
  the principal must be shown the type, told its settings, and able to
  write the record both as it stands and as it would stand after.
  Anything that fails refuses the whole report `not_granted`. A type
  reached that the principal is not shown, and every record of it, is
  passed over as a purge's is, and the report raises `beyond_sight`
  where the selection can reach such a type by the declaration: the
  source may bring a value into it and, for what was written before a
  time, it was declared before that time (under the name it bears now).
  A set of no delivery reaches no type, nor does what was seen before
  the first instant a `seen_at` may state (the start of year 0). Any
  other selection of deliveries, or of what was seen before a time,
  reaches every type the source may bring: no declaration bounds which
  types a delivery's windows wrote, and a `seen_at` is the source's
  word, not the lake's clock. A purge naming no type is judged the
  same way. The flag reads the declaration as it stood, never the
  rows, so it says nothing a principal could not learn from the
  ontology. Its events,
  deliveries, keys and fields are counted as if the source had written
  no record of such a type; `log_events` stays the log's length, which
  `position` already states.
- An answered report names only what the principal is shown, narrowed
  as a purge's is.
- A principal's report id, a purge's and a take-back's alike, is the
  digest of the rows it is shown, each named by its type, key and the
  position that made it, at the position the report read. Two lakes at
  one head that differ only in rows the principal is not shown answer
  it one id, so the id tells nothing of those rows. The act is the
  host's and checks the id against the digest of its whole selection:
  where the principal is shown every row, its id is the host's; where a
  row is hidden from it, the act refuses the id as stale, as it refuses
  an id of a lake that has moved. An id never takes a row its principal
  was not shown (lakelands#1903). One core in the store makes the id,
  reads its window and refuses it stale for the purge, the take-back
  and the forgetting alike.

## Why

A count and a report are reads of records, so they are judged as reads
and writes are. A host that shows them to a person relays the lake's
answer and holds no rules of its own. The rule is the one the record
doors already apply. Coverage answers the records a read answers. A
purge's report answers only one who may retire each record it names.
The purge is a source's act, but whoever asks to see it acts through a
person.

The refusal is whole rather than narrowed. A report that left out the
records the principal may not retire would describe a purge other than
the one that runs. A host would then act on a report that understates
its effect.

A type the principal is not shown gives way on that rule. Refusing
over a record of it would make the answer depend on whether the source
brought one: the same principal, asking of two sources that may reach
the type, would be refused for the one that brought a record and
answered for the one that brought none, and so learn of records it is
not shown (lakelands#1859). Refusing every such type before the rows
would refuse a principal whatever the source holds, wherever a type
hidden from it lies in the source's reach, so a preflight could not be
asked at all by one narrowed to part of the ontology. The answer must
be the same whatever the data, so the report is answered, narrowed to
what the principal is shown, and `beyond_sight` tells the host that
the act may take more than the report names. It understates the act,
as the refusal above was meant to prevent, but it says so, by a flag
the grant and the declaration decide alone. The host words the flag
for the person; the lake carries no text.

## What it is not

- It is not a principal's purge or take-back. `purge_source` and
  `remove_values` stay the host's alone.
  Who may take a source's records back is the host's decision.
- It does not narrow `set_off`, `max_set_changes` or the count of
  quarantined rows a purge clears. Those come from the act's own
  bookkeeping, which knows no principal. The refusal above keeps a
  principal from receiving them for records it may not retire. A
  principal who may retire every taken record is shown the act's
  effect on them.
- It adds no tool and does not change the four per-type doors (014).

## How it came to be

- Added at lakelands#1594 and lakelands#1595: the principal's
  `vector_coverage` and `purge_preflight` on the `Catalog`, and the
  narrowing and the refusal they apply.
- Extended at lakelands#1844 and lakelands#1846: the principal's
  `remove_values_preflight`, and the right judged before the rows in
  both preflights.
- Amended at lakelands#1890 and lakelands#1859: the reach of a purge
  naming no type and of a take-back judged before the rows by what the
  source may bring, and a purge's read right judged there too.
- Amended at lakelands#1892, by the operator's decision recorded on
  that issue (2026-12-04): a type the principal is not shown is passed
  over in both preflights' rows rather than refusing them, and the
  report raises `beyond_sight` where the act may reach one; every
  count in the answer is of the shown rows, and a record of such a
  type that another hand shares does not refuse the preflight.
- Amended at lakelands#1903 and lakelands#1905: a principal's report
  id is the digest of the rows it is shown, never the host's over rows
  it is not, and the act refuses it stale where a row is hidden; a
  take-back's `beyond_sight` is narrowed by the types its time reaches
  in the declaration; one of no delivery, or of what was seen before
  year 0, raises none, and a delivery, a later `seen_at` and a purge
  are judged by what the source may bring.
