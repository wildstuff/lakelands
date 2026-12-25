# 022 — Functions are declarations

## What is decided

### A function is a declaration in the lake's ontology

A function is a declaration in a lake's ontology like a type or a verb:
a name, the backing kind that computes it, typed inputs, and either an
expression (for the built-in `expr` backing) or the backing's own
configuration (for any other kind). It enters the log as a `declared`
event, and a bundle declares it in its `functions` lane.

The backing kind is an open token. `expr` is evaluated inside the store
from its expression, in the one grammar. Any other kind is called
through the `FunctionBacking` seam, and its output is recorded in the log
and read back on replay.

### A function whose backing is not `expr` is declared only where the host bound a backing of its kind

Declaring a function whose backing is not `expr` is accepted when the
host bound a backing of that kind in `Seams::backings`, and refused as
`Unbound` naming the kind otherwise. Replay and rebuild never ask: a
declaration already in the log folds whatever the host binds.

### A derived field may name the function that computes it, of any backing kind

A derived field may name the declared function that computes it (the
field's `function`) instead of carrying an expression; the function's
inputs are read from the record's fields of the same names. A field may
be computed by a function of any backing kind. A field naming a function
whose backing is not `expr` is accepted like one naming an `expr`
function, but a `reference`: its output lands in the fold, where nothing
judges the record it names for a writer, so it is refused as
`reference_unjudged` (032).

### An input states a kind or none, and a type binds it by that

An input states a `type` or does not. A typed input is bound by a field
of that name held in exactly that kind: a type that holds it in another
is refused `function_input_kind`, naming the function, the input, both
kinds and the type. An input with no `type` is bound by a field of that
name in any kind, and the function reads the value in the kind the
binding type holds it. It is a form of its own, not `json`, which keeps
its meaning, a JSON value: a declaration that says `json` means a JSON
value, and one that says nothing means anything. A host whose functions
carry input names but no kinds states none.

A function declared again is held to every type that binds it: an input
whose declared kind a type holds otherwise is refused `function_input_kind`
naming that type. To an author or a reviewer not shown a type that
binds it, or the field the type binds, it is not granted, naming
nothing (024), at `declare` and at the accept alike. Dropping an
input's `type` is always taken.

### A type's computed fields read one another without a cycle

A type's computed fields, derived expressions and fields computed by a
function alike, read one another without a cycle. A derived field reads
what its expression reads, and a function-computed field reads its
function's inputs. A declaration that closes a cycle is refused, naming
its fields, whether it is a type's or a function's declared again with
other inputs. A function's inputs are fields of the same record, so a
chain of fills within one record ends, and a fill needs no depth limit
of its own. The one loop that leaves a record (a fill fires a trigger,
the host writes, the write makes a call due) goes through the host's
write, which `max_reactive_depth` bounds (021).

### The fold computes a field of an `expr` function in process, and nothing is recorded

The fold computes a field of an `expr` function like any derived field,
recomputing it on replay. It computes it with the same evaluator in
process and never calls a backing, so a replay recomputes the field
exactly and nothing is recorded. `lakelands_store::ExprBacking` is the
`expr` backing as an implementation of the `FunctionBacking` seam, with
the expression in the call's `config`.

### A function declared again computes its fields again, in that event or at its set's last

When a function is declared again, the fold computes, in that `declared`
event, every live record's fields the function computes, and likewise
when a type's own derived expressions are revised. Where the declaration
is one of a set, the event is the set's last `declared`, and the fold
computes them once
(`docs/decisions/048-the-fold-keeps-the-event-not-the-records-it-changed.md`).
The values take the event's position and name the function's new version
as their procedure's; a function-computed value names its function's
version from its first computation on. The record's version stays, since
no write touched it.

### A field's call is its function, its inputs and its configuration, and its digest keys the recorded output

A field's call is `{ "function", "inputs", "config" }`: the function's
name; every declared input by name, with the record's value of the field
of that name, `null` where the record holds none; and the function's
declared configuration, `null` when it has none. The call's digest is
the SHA-256 of its canonical bytes, and with the seam
`function:<kind>:<function>` it keys the recorded output
(`docs/log-format.md` §2.5). The lake is not part of the call's digest:
the event already names it. The backing receives exactly this object,
with the lake beside it.

### The fold decides from the log alone when a field computed outside the lake is due

The fold decides when a field is due, from the log alone:

- a record is written through any door and its function's inputs differ
  from before, a record written for the first time included;
- the function is declared again: every live record whose type names it;
- a type is declared again with other functions on its fields: that
  type's live records;
- a type whose fields are computed outside the lake is declared again
  and what it computes changed: a computing input, an embed or backed
  declaration; that type's live records. A declaration that changes
  none of them (a description, a plain field) derives no record again.
  The one in force appended again by `recompute` derives them again, as
  it is the way to retry what failed.

The fold compares a `declared` type with the type in force in the
completed form, as the doors do when they decide that a declaration is
the one in force: a field that lists no input, which the lake completes,
is the same field. Without that, a declaration that only edits a
description would differ from the type in force by its completion, and
would derive every live record again (lakelands#2196).

"Declared again" is a `declared` event in the log: a declaration that
differs from the one in force, or the one in force appended again by
`recompute`. A declaration that is the one in force appends none
(`docs/decisions/027-shape-changes-are-declared-or-migrated.md`), so it
makes nothing due.

A due field whose call already has an output recorded in the lake is
filled from it in the same event, and nothing is called; a settle a
`declared` event forces does otherwise with a recorded failure ("A
settle forced by a `declared` event calls again for a recorded failure,
and one forced by a value type's rename does not"). Otherwise the field
is cleared, and the call is due. A computed field that holds neither a
value nor an error (its output never arrived) is due again on the next
event that touches its record, or at `recompute`.

**Why.** A field whose inputs moved on no longer holds the value those
inputs compute. Clearing it until the output arrives is the only state
the lake can vouch for.

### Computed fields settle in the order of what they read

Computed fields settle in the order of what they read ("A type's
computed fields read one another without a cycle"), derived and backed
alike. Settling repeats until nothing changes: recompute the derived
fields, settle the backed ones, then recompute again over what settling
changed. A field filled from a recorded output therefore recomputes what
reads it in the same event, however it was filled. A backed field that
reads, directly or through derived fields, one that is still waiting for
its output waits too. It is cleared and not called, and is settled by
the fill that completes its input. Its call would otherwise carry an
input that is not computed yet, and the output would stay recorded under
that input for good.

### The store records each answer as `output_recorded`, and the output carries the context of the event that made it due

The store records each answer as `output_recorded` naming the field,
with `cause` the event that made it due and `procedure` the function's
name and version. The output and everything its fill causes carry the
context of the event that made it due, with the depth unchanged. A
write's own `trigger_fired` and `object_set_changed` carry the write's
context in the same way, so a host that acts on one writes one level
deeper (021). A due issued again while its call was under way finds the
output recorded; it appends nothing when the output fills nothing new.

### An output fills its field when the record's call has the recorded digest, and a fill is a change like any other

`output_recorded` fills its field when the record is live, the field is
still computed by that function, and the record's call has the recorded
digest now. Otherwise the output stays recorded for its input and fills
nothing: a later write moved the inputs on while the backing was called.
A filled value takes the event's provenance, with `origin: derived` and
the function as the procedure: its name and its version. The record's version
stays, since no write touched it.

A fill is a change of that field, and it takes the fold's ordinary path,
as a write of that one field would (012). In the same event, the derived
fields that read it are recomputed and the fields that depend on it are
cleared, and a backed field whose inputs it changed is filled from a
recorded output or made due. In the same append, the triggers its record
now meets fire and the object sets it now joins or leaves change, each
with the output as its `cause`. A value computed outside the lake is a
value like any other to everything that reads it.

### A failure is recorded as an output, and the same call is not made again

A backing that fails or times out is recorded as `{"error": "<why>"}`.
An output of that form (an object whose one member is `error`, a
string), or an output that is not a value of the field's type, fills
nothing: the field is cleared, and its metadata carries the reason as
`error`, with the event's provenance. A failure is an output like any
other. The same call is not made again; the field is computed again when
an input changes, or when the function is declared with a different
configuration. A value type's rename changes the input of a call that
reads a renamed value, and of no other call. A settle forced by a
`declared` event is the one deliberate exception ("A settle forced by a
`declared` event calls again for a recorded failure, and one forced by a
value type's rename does not").

**Why.** Failing into a cleared field with its reason, never into the
old value, keeps a failure from looking like an answer. Recording the
failure, instead of retrying it on the next occasion, keeps the
one-input-one-call promise that makes a backing's cost and side effects
predictable, and makes a replay reproduce the failure too.

*Superseded for embeddings by 136: the lake asks a transient failure of an
embedding again; a refused one stays final.*

### A settle forced by a `declared` event calls again for a recorded failure, and one forced by a value type's rename does not

A settle forced by a `declared` event calls again for an input whose
recorded output is a failure, and a recorded value is still never asked
for twice: the forced settle reads it back, as any settle does.

A `value_type_migrated` event forces a settle too, of every type that
uses the value type, since what reads a renamed value is computed again
(`docs/decisions/027-shape-changes-are-declared-or-migrated.md`). That
settle retries nothing. It makes the call a renamed value moved, once,
or fills the field from the output the lake holds for that call; a
recorded failure whose call is as it was is read back as a recorded
value is, in the record the rename wrote and in the type's other
records, and keeps the provenance of its own output.

**Why.** Before, the rename called again for every recorded failure of
those types, whatever the call read: calls its author had not asked for,
by an act that says nothing of them.

### Of two outputs recorded for one call, the later holds

After a settle that calls again, the log may hold two outputs for one
`seam` + `input`, the failure and the later answer. The later one holds:
the fold, and an engine's `ProjectionView::output`, answer the latest
output recorded for a call, and an engine's `put_output` replaces the
one before it from its position on. This is a rule of the one rulebook
(031), the same on every engine, and a replay reads the outputs in log
order and ends where the lake did.

A settle forced by a declaration that calls again for a recorded failure
records the new answer with its `output`, and a later fill of the same
call names that second output, the call's latest, by `output_at`; a
failure is always carried
(`docs/decisions/053-a-recorded-output-is-recorded-once.md`).

### `recompute` appends the declaration in force again, and the fold does what it does at any `declared`

A declaration in force appends nothing
(`docs/decisions/027-shape-changes-are-declared-or-migrated.md`),
because a host states its declarations at every start and each of them
walked the type. So forcing a settle has a door of its own, `recompute`:

- **It names a function, whatever its backing, or a type with a field
  computed outside the lake** (an embedding, or a field of a function
  with a backing). Anything else is refused and nothing is appended: a
  name no function or type has, and a type its caller is not shown, as
  not found; a view, and a type whose fields are all computed inside the
  lake, as invalid, saying that a derived field is as of its record's
  last write.
- **It appends the declaration in force again,** as it was declared, at
  its next version, written by the caller. The fold does at that event
  what it does at any `declared`: a function's fields are computed with
  the settings and the time of that event, a call whose recorded output
  is a failure is made again, a field that waits for its backend is
  made. No event kind of its own, and the log's format does not move: a
  log written before holds such events and folds the same.
- **It is not proposed and takes no idempotency key.** Called twice it
  appends twice; the second changes no record.

**Why.** A failure is often weather: a timeout, a refused connection, a
limit reached during a backfill. When the digest carries nothing the
operator can change, as with an embedding, whose input is the text
alone, a failure recorded for good would stay for good. The door is a
deliberate, visible act in the log, so a retry made through it keeps the
promise the rule protects: nothing is called twice behind anyone's back,
and the log says why a second call was made.

### The store makes the calls after the append, outside the writer lock, a batch at a time

An append that made calls due leaves what owes them in the writer's
list: the record, or for a declaration that settles a type again, one
sweep over the type's records, whatever the type holds. The list holds
no call. After the append the store reads the calls from the records as
they are then, and makes them outside the writer lock, a batch at a time
per lake: the embeddings of one model, at most 64 texts, or one function
call. Before each call it reads the record again and looks for an output
recorded for the same call, so one input is never sent twice, not even
by two writes that race. An answer is held, one per call, until it is
recorded, so a recording that fails is made again by the next batch
without a second call; the hold is the handle's and ends with it. An
entry leaves the list only once its batch is recorded: a drain that
fails, or a door's call dropped in the middle of its drain, loses
nothing, and where no fold failed nothing says so but the fields that
wait. A sweep reads its type a page at a time in key order, the writer
released between pages, and moves past a record only once its calls are
recorded; a migration that moves the type's keys starts it again from
the first, and a record's entry follows its record.

When no backing of the kind is bound when a call is to be made (a lake
reopened without it), nothing is called or recorded, and the field stays
cleared until it is due again. A call of a function declared above `low`
risk is proposed instead of made, and made once accepted; such a call is
its record's, digested with the record, so its decision and its output
reach no other record
(`docs/decisions/064-an-outside-call-runs-by-its-declared-risk.md`).

### A write waits for what it owes, not for what others owe

A write waits for what it owes, not for what others owe. One that left
nothing due answers its own last event's position at once, whatever is
being made beside it. One that made calls due takes the lane of calls
for one batch at a time, its own entries first, then the rest in the
order they were handed out, until none of its own is left. It then makes
one batch of the entries no write waits for any more, and answers with
the lake's head as it stood before that batch: the position from which
its filled fields are visible, even when a neighbour's batch made its
calls. A
write waits for the batch in flight and its own; a declaration answers
once its sweep is done. The calls a fill makes due are owed to the write
behind the output.

*Superseded in part by 136: a declaration answers once it is in force, and
its sweep is made by the lake's own task.*

An entry whose write no longer waits (its drain failed, or its caller
went away) is an orphan: each later write that owes something makes one
batch of orphans after its own, so an abandoned sweep advances a batch a
write, and a `recompute` of its type owes a sweep of its own. A write
that caught up over an append whose fold failed owes what that append
left, as its own.

**Why.** The writer held one call per record and field, each with its
text or inputs, and a write that found that list not empty, or a drain
counted since it began, took the whole list and held the lane until it
was empty. A write made beside a declaration that embeds 2 000 records
waited 16 to 20 s for the backlog, and beside one over 100 000 records
about 20 minutes (lakelands#642). The list held 159 MB at 100 000
records of a 1 000-byte text, and 515 MB where 10 000 records shared 64
texts at 1 536 dimensions, since each call carried the answer for its
text (lakelands#609). The list holds one entry per written record and
one per declared type, a batch holds at most 64 calls and one answer per
call, and no write waits for more than one batch of a backlog it did not
make.

### A write may answer before its computed fields

A write made with `defer_computed_fields` answers once it is in the log
and folded, with its own last event's position, and waits for none of
the calls it made due. The lake makes them in a task of its own, the
same drain a write that waits runs (its own entries, a batch at a time,
on the lane of calls) and the one the open's sweep of waiting
embeddings runs; there is no second queue. Until a call is made, its
field reads as a waiting one does: no value and no `error`. A lexical or
structured read finds the record at its answer, a vector ranking leaves
it out without failing, and the record never shows the vector of a text
it no longer holds, since its write cleared the field. An output answered
for a call the record has moved on from fills nothing, so a record
written again while its earlier call is in flight ends with the output
of its latest inputs. If the task stops (the lake is closed, a batch
fails, the host's handle is dropped), what it left stays owed, made as
orphans by the writes after it, and the open's sweep makes any embedding
still waiting. A call that hands an external verb to its executor waits
as without the option. The option is off by default, and a write
without it behaves as before. The network doors do not carry it; it is
for a host that writes many records in process and reads them back
lexically before their embeddings exist.

**Why.** A host that loads a corpus through its own process pays the
backend's latency on every write it waits for, though what it reads
next is a keyword or structured lookup that needs no vector. Answering
at the fold, and filling the vector behind it, is honest because the
fold already distinguishes a field that waits from one that holds a
value or an error: a read never has to guess which. Reusing the drain
keeps one owner of the lane of calls and one recovery path for work a
caller stopped waiting for.

### A call is due to the append that wrote its event, never to a fold of the log

A call is due to the append that wrote its event, never to a fold of
the log. An import and `rebuild` never call a backing, and an open
calls one only for the embeddings that wait on the backend it brought,
after it is open (below). An open's catch-up, a `rebuild`, an import
and a writer that catches up fold events whose appends are over: they
read the recorded outputs, and
a field whose output is not recorded is cleared with no `error`,
waiting, as `describe` counts it. They hand out no call.

The one exception is an append whose own fold failed. Its events are in
the log, and its caller was told to send it again under its key. The
writer remembers where that append begins; the fold that catches up
hands out the calls of the events from there on, and of nothing before,
and forgets the position once it has folded them. So the write sent
again is answered with its fields made, as if its fold had not failed,
and a catch-up holds at most one append's calls.

**Why.** Every fold used to make the calls due that its events made on
their append, and an open and a rebuild dropped them at the end. Until
that end the writer held one call, with its text or its inputs, for
every embedded or backed write in the log: a rebuild of 100 000
embedded writes of a 1 000-byte text peaked at 162 to 164 MB, growing
with the log and with the text; it peaks at 4 MB. A rebuild that
stopped was continued by the next write, whose catch-up kept them, so
that write called the backend for the rest of the log; and the drop at
a rebuild's end took the calls of a write appended before it and not
made yet. No caller waited for any call a fold of the log made due.

### A vector field may declare that it is the embedding of text fields of its record, computed like a field of a backed function

A vector field may declare that it is the embedding of text fields of
its record: `embed: { from: [fields…], model }`. It is computed like a
field computed by a backed function, and follows every rule of one:
- It is declared whether or not an embedding backend of its model and
  dimensions is bound ("A declaration is taken whether or not its
  embedding backend is bound").
- It stands in the one reads-graph, reading its `from` fields.
- The fold makes it due when its text changes, when it is waiting, or
  when what computes it is declared again.
- The store calls the backend after the append and records each vector
  as `output_recorded` under the seam `embed:<model>`, keyed by the
  digest of `{"texts": [text]}`. So one text is embedded once per model
  in a lake, whichever record or field asks.
- A failure is recorded and clears the field with its reason;
  `recompute` retries it.

### `embed` is not shape: a change of `from` or `model` is a redeclaration, and only a change of `dimensions` is a migration

`embed` is not shape (007). Which fields feed a vector, and which model
makes it, say how the value is computed, not what the field is. So a
change to `from` or `model` is a redeclaration of the type, which makes
the field due on every live record. Only a change of `dimensions` is a
migration, and it already is one.

### A failure is recorded per text, and a request refused for what it carries is asked again in halves

The store sends at most a fixed number of texts in one request
(`docs/seams.md` §EmbedBackend), and a failure is recorded per text, so
it has to be one the text earned. The backend says which kind it is. A
request refused for what it carries (`Invalid`) is asked again in
halves, and a refusal is recorded only for a text refused alone: one
text an endpoint will not take never fails the others beside it, which
would otherwise hold that failure lake-wide and fail again at every
retry. Any other failure is weather: halving it would cost nearly two
requests per text, each waiting the same timeout, so it ends the asking
and is recorded for every text not answered yet. Telling the two apart
is the backend's, because an endpoint refuses a whole request without
naming the input.

### A host binds the embedding backend on an open lake, and the bind is not recorded and makes what waits on it

A host binds the embedding backend on an open lake with
`LakeStore::bind_embed`, in place of the one its open brought or an
earlier bind, whatever its model. From then on an embedding that waits
or falls due is made, and a hybrid search embeds its text. A batch reads
the bound backend when it asks and holds it until it is answered, so a
bind meanwhile reaches the next batch.

The bind is not recorded. The fold never reads the binding: what falls
due is decided from the log alone, and each vector names its model in
its seam. The binding is the host's configuration, as an executor's is
(`docs/decisions/013-verbs-run-by-declared-risk.md`).

The bind makes what waits on it (lakelands#1296). An embedding that
fell due while no backend of its model and dimensions was bound waits,
with no error. A bind of such a backend, and a writer's open with one,
sweeps each type with an embedding of its model over the records that
hold none, and makes the waiting calls, in a task of their own, a batch
at a time, as a write's drain makes them. The open and the bind answer
at once; `vector_coverage` counts a record due until its vector is
recorded, and none once the sweep is through.

It makes the waiting calls and no other. A call that waits was owed to
the append that made it due, and no backend made it: making it once is
the call its event gave a reason for, and nothing is called twice. A
recorded failure is not called again: the sweep fills its field from
the recorded output, as any settle does, since a bind cannot tell a
failure recorded while the backend was away from one that is final.
`recompute` of the type calls again for each, and it is the act the log
shows. (136 supersedes this for an embedding that failed transiently: the
bind asks it again.) A record written again or `recompute` makes a waiting field as
before.

Only a writer sweeps, and only where a record waits: a lake none of
whose records waits on the backend's model reads its embedding fields
once at the open or the bind, appends nothing and calls nothing. A
sweep owed already for the type is not owed twice. Outside an async
runtime the sweep stays owed on the handle, and the writes after make
it, a batch with each, as orphans. A handle the host drops gives its
lease up once the batch in flight is recorded.

A second bind replaces the first, whatever its model, so a host moves
from one model to another without a reopen. A field of the old model
then waits, and a hybrid search over it is refused as unbound, until
its type is declared with the new model, before or after the bind.

**Why.** A host's model can answer later than the host opens its lakes:
a sidecar that loads slowly, a model still downloading on a fresh
install. The host cannot hold its lakes closed until then, since it
would hold every tenant's data, and it cannot reopen a lake whose
handle its feeds and contexts hold and whose open holds the writer
lease. Without a bind, a lake opened in that window had no backend for
the life of its process: its records got no vector and its search
answered lexically until a restart.

### A declaration is taken whether or not its embedding backend is bound

A declaration says what a field is; a binding says what this process can
compute now. The first is in the log, the second is not. So an embedding
is declared, changed, migrated, proposed and accepted with no backend
bound, or with one of another model or other dimensions. What it makes
due waits.

What the declaration says of itself is still judged when it is made: a
field that is no vector or has no dimensions, one that is also computed,
a `from` that is missing, unknown, sensitive or not text.

The model and the dimensions are compared where a call is made: at the
bind, at a writer's open and at a write. A backend of another model or
other dimensions is never asked, so no vector of a wrong length is stored
and the field goes on waiting. A vector recorded for the same text and
model in other dimensions is not an output of the call: the field waits
for a new one, and takes no error from it. An answer that comes after a
migration changed its field's dimensions is not recorded: it would stand
as the latest output for its text, and a field that holds the vector of
the text's recorded dimensions would be asked for again.

A backend that answers a vector of another length than it declares has
failed the call. No vector of that request is stored; each field it was
to fill takes an error that names both lengths, and is asked for again
as after an outage.

The vectors of the declaration before are cleared when the new one is in
force, not when a backend is bound (136). Until the field is filled again
it is in no vector search, `vector_coverage` counts its records `due`,
and a hybrid search over it answers by its text, the vector part named
in `unranked`, where no backend is bound (025), and is refused as unbound
where the bound one is of another model or other dimensions.

`recompute` is the exception. It declares nothing and asks for the calls
now, so without a backend that makes them it is refused as unbound.

The cost: a model name spelled wrong is no longer refused at the
declaration. It shows as `due` that does not fall, and as a search
refused with both models named.

### A reader sees a waiting field cleared with no `error`, and a failed one cleared with its reason

Between the write's append and the output's, a reader sees the field
cleared with no `error` in its metadata. That is how a pending output
reads, as against a failure. A read with `with_meta` shows a failed
field's metadata though the field holds no value.

### `recompute` is a door under the `schema` grant, and its caller is told nothing by it

`recompute` is a door under the `schema` grant. Its caller is told
nothing by it: the answer is a position, and of a type it is shown
without every field it is described what it was described before.

## Why

A function a lake depends on has to be part of what the lake knows at a
position. If functions lived beside the log, in files or in a host's
configuration, a replay could meet a different function under the same
name, and the lake could not say which version produced a value.

Keeping the backing an open token lets a host add its own kind of
computation without a change to Lakelands, while the store keeps the
two guarantees that matter: the declaration is in the log, and every
output that is not deterministic is recorded.

## What it is not

- It is not a way to call arbitrary code from an expression. The
  expression grammar has a closed set of functions (017); a declared
  function is computed by the store where the ontology names it.
- An `expr` function is not recorded output: it is deterministic and is
  recomputed on replay.
- A backing is never called by the fold, by a read, by opening a lake or
  by `rebuild`; only by the store, after an append, for the calls an
  append made due.
- Calling a backing after an append is not a way to retry: a host that
  wants a failed call made again changes the function's configuration or
  the inputs, or forces a settle by a `declared` event ("A settle forced
  by a `declared` event calls again for a recorded failure, and one
  forced by a value type's rename does not"), and the log shows it did.

## How it came to be

- The first version: a function is a declaration with an open backing
  kind, loaded from a bundle; nothing in a declaration named one to be
  computed, and a declared function computed nothing.
- A derived field may name the function that computes it. Only the
  `expr` backing computed fields; a field whose function needed any
  other backing was refused when declared.
- A function declared again, and a type whose derived expressions are
  revised, compute their fields again in that event.
- In `0.1.0` the `expr` backing was the only implementation of the
  `FunctionBacking` seam, and the fold computed every function field in
  process.
- From `0.2.0` a field may be computed by a function of any backing
  kind the host bound: the call, when a field is due, the order of
  settling, the calls after the append (one call at a time per lake,
  until none was due), the fill, the refused cycle and the recorded
  failure.
- An embedding is declared as a computed field, and a function or a
  type computed outside the lake that was declared again, changed or
  not, forced a settle that called again for a recorded failure, the
  later output holding.
- A declaration in force appends nothing and makes nothing due, so the
  forced settle has a door of its own, `recompute`; until then an
  operator forced it by declaring the function or the type again,
  unchanged (lakelands#565).
- An answer is held until it is recorded, so a recording that fails is
  made again without a second call; a drain stopped at the due whose
  recording failed, and a door's call dropped in the middle of its
  drain lost every due it had taken (lakelands#603).
- A fold of the log makes no call due; until then every fold made the
  calls of its events due, and an open and a rebuild dropped them at
  the end (lakelands#604).
- A text the embedding backend refuses fails alone in its batch
  (lakelands#658).
- The writer's list holds what owes the calls and no call, a batch is
  the embeddings of one model or one function call, a write waits only
  for its own and a declaration owes one sweep; until then a write took
  the whole list and held the lane until it was empty, and a door's call
  dropped in the middle of its drain lost what it had taken
  (lakelands#642, lakelands#609).
- A backend is bound after open, and an embedding declared as it is in
  force needs none (lakelands#641).
- A bind, and a writer's open, with an embedding backend makes what
  waited on its model, failures aside; until then what fell due while
  none was bound waited until its record was written again or
  `recompute` named its type (lakelands#1296).
- A bind reaches the next batch, where the record said that a batch
  already asking finishes with the backend it took, and the record says
  what a declaration that changes the type and keeps its embedding does
  with none bound (lakelands#628).
- A settle's second output is carried, and a later fill names it
  (lakelands#663).
- A settle forced by a value type's rename retries nothing; until then
  the rename called again for every recorded failure of the types that
  use the value type (lakelands#857).
- A `reference` computed by a function whose backing is not `expr` is
  refused as `reference_unjudged` (lakelands#795).
- Corrected at the rewrite (lakelands#817): a function declared again in
  a set computes its fields at the set's last `declared`, which 048
  holds, the fold does and the suite's
  `a_set_computes_its_records_again_once_at_its_last_declaration`
  checks, and this record's "in that `declared` event" left out.
- Corrected at the rewrite (lakelands#817): the exception to "the same
  call is not made again" is every settle a `declared` event forces, as
  this record's later text and the fold say, where the sentence named
  `recompute` alone, and where "It is not a way to retry: a host that
  wants a failed call made again changes the function's configuration
  or the inputs" left that settle out.
- Corrected at the rewrite (lakelands#817): a backing is called for the
  calls an append made due, where the sentence said the calls of the
  append it follows; a write's batch takes other writes' entries after
  its own, and it makes one batch of orphans.
- Corrected at the rewrite (lakelands#817): a write "answers with the
  lake's head at that moment", said after the batch of entries no write
  waits for. The head it answers is read before that batch, whose
  failure is not the write's.
- A call of a function above `low` risk is proposed and made once
  accepted, and every call names the write that set it off
  (lakelands#997, record 064).
- Record 135 (lakelands#2201), 2026-12-16: an ingest may answer before the computed fields its writes set off, `defer_computed_fields`; the fields are computed after, in-process.
- lakelands#2267, 2026-12-25: a declaration no longer needs the
  embedding backend; the model and dimensions are compared where the call
  is made.
