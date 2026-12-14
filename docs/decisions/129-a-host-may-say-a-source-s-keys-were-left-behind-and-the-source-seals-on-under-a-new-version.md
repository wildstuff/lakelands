# 129 — A host may say a source's keys were left behind, and the source seals on under a new version

## What is decided

**Accepted** on lakelands#1847 (2026-12-12, by the operator), in the
epic lakelands#2028, to be built in that round. Its open questions are
answered as recommended: the CLI carries the act, the per-lake form
stays, and a rebuild reads a left-behind value again once the store
gives its key. The operator raised the round's ceilings for its build
by about +500 product and +1 200 specification lines; the rows ride
with the pull request that builds this record.

A lake can move without its key store: it is copied to a new host, or
restored from an export, and the old keys stay where they were, by
choice. Today such a lake cannot go on. Its import is refused with
`KeyMissing`, because a sealed value needs a key the store does not
give. A writer's next seal of the source is refused too, because the
log's newest version is not in the store and no act took it
(`docs/decisions/058-a-source-may-be-forgotten.md`). A rebuild fails
closed on the first value it cannot open. Each refusal is right for a
key that was *lost*: the store cannot tell a lost key from one left
behind, and it must not guess. This record gives the host the words to
say which one it is.

### The act: `keys_left_behind`, per source in the log

The host says, for a source, that the keys the log names for it and the
store does not give were left behind on purpose. The act appends one
event per source, of a new kind, `keys_left_behind`, with:

| Member | Meaning |
|---|---|
| `source` | the source |
| `keys` | the source's versions the log names and the store does not give at the act, in the order of their first use, oldest first |
| `apart` | the source's keys apart (`docs/decisions/087-an-ingest-may-carry-a-delivery-per-record-each-sealed-apart-under-a-key-of-its-own.md`) the log names and the store does not give at the act, in id order |
| `by` | the principal the host names as making the act, in the form of `writer`, of kind `human` or `service` |

**Who made it is in the payload, not the envelope.** The store's free
functions and its import take a lake's `Location` and its seams, and no
principal. The host's other acts, the forgetting of a source among them,
are written as the store itself, `system:lakelands`, and name no person.
The event is written alike, `origin: system` under the store's writer,
and its `known_at` says when. Who continued the source is the new `by`
member. The free function takes it as an argument, `by: Principal`, and
the import's option carries it as a member, so that the host must name
someone to make the act. This is new public API, and it is part of this
decision. Putting it in the envelope instead would change the rule that
an event written as `system:lakelands` names no one it was written for,
for one kind. The payload member leaves that rule as it is. Rights are
not judged on `by`: no grant reaches the act (below), so `by` records who
answered for it, and the store checks only its form.

The members mirror an act of removal's `keys` and `apart`
(`docs/decisions/065-part-of-a-source-may-be-taken-back.md`), so a
reader finds the keys an event concerns in the same place.

The log never holds a wildcard. The act lists keys one by one, as the
store found them at the act, so a replay reads the same list whatever
the key store holds later.

A host may also say it for the whole lake. That form expands at the act
into one event per source whose sealed keys the store does not give, all
appended in one block. Nothing in the log says "the lake"; it is a
convenience of the call.

### Who may say it

The act is the host's alone. There is no door, no grant and no method of
the store facade for it. No principal reaches it through a server, and
no agent can make it. It is one of the store's free functions on a lake
named by its `Location`, like the discard of a build ahead, and it is an
option of the import of an export. The CLI may carry both.

It cannot be used to hide what can be read, nor to skip `KeyMissing` for
a key merely lost:

- A key the store gives is never listed. An act over a source whose keys
  the store all gives lists nothing and is refused, appending nothing.
- A key an earlier act destroyed is not listed. It is already accounted
  for.
- A key that goes missing after the act is not covered by it. That key
  is lost, and it is refused as `KeyMissing`, as today.
- A source that sealed nothing is refused.
- An act on one source is refused while another source's keys are
  missing too. The act clears the projection, and the rebuild it asks
  for reads every source's values: the other source's would fail it,
  and the emptied view would list nothing left to say. The act on the
  whole lake, or the other source's keys given back, is the way on.
- With no key store bound, the act is refused as unbound. The store
  cannot tell what is missing without one.

A preflight names what the act would list, source by source, and
appends nothing.

### When: at the import, or as an act of its own afterwards

Both, with one event kind.

- **At the import.** The import of an export takes the option. Its key
  check, which today refuses every missing key of a source not
  forgotten, lists those keys instead. Today an import appends nothing.
  It holds the engine's lease while it carries the events, writes no
  `lease_taken`, and leaves the host's next open to take a fence above
  every fence in the log. An append, though, carries the current lease's
  fence (`docs/log-format.md` §4.1). So with the option, once the
  export's events are carried, the import appends **one block**: first
  its own `lease_taken`, with a fence greater than every fence in the
  export, written by the store with the import as its `holder`, and then
  the act's events under that fence. Either the whole block is written
  or none of it is. The lease is the import's, held for the import only.
  The projection is folded after the block, and the lease is given up as
  today. The host's next open takes a greater fence still, as it does
  after any import. The lake's head is then the export's head plus one
  `lease_taken` plus one event per listed source. A restore through a
  position puts the block after that position. An import without the
  option appends nothing, as today, and still refuses `KeyMissing`.
- **Afterwards.** A lake that was copied whole, log and projection, is
  opened, and its keys are not there. The free function opens the closed
  lake's log as a writer does, taking the lease, but folds nothing: a
  projection that must be rebuilt would fail its fold on the very keys
  the act is to list (lakelands#2107). It lists the keys from the log
  alone, appends the writer's `lease_taken` and the act's events in one
  block under that fence, and clears the
  projection (`LakeEngine::clear`), so the next open is a rebuild. A kept projection holds
  the plaintext folded while the keys were there; clearing it is what
  makes the act true at once, not at some later rebuild. The append
  and the clear are two steps, not one: a clear that fails after the
  block is appended answers the act with its error, the act stands in
  the log, and the kept projection reads the plaintext until the host
  rebuilds; the act made again lists nothing. A build ahead kept beside
  the projection (record 071) was folded while the keys were there too,
  and holds the same plaintext; the writer's open would swap it in, and
  a build ahead resumed would go on from where it stopped, past an act
  its fold never read (lakelands#2121). So the act opens the scratch
  under its lease before it appends, and empties it after the clear, as
  the discard of a build ahead does: the next build ahead folds the
  whole log, the act with it. Holding it from before the append is what
  keeps a builder out meanwhile. One a builder already holds refuses the
  act as rebuilding (the answer any second opener of the scratch has),
  and nothing is appended; the host makes it again once the build ahead
  is done, and the act then retires what that build folded. Refusing was
  chosen over a builder that notices the act and folds again: the act is
  made once, by a host, on a closed lake, where waiting for one build is
  cheap, while a check in every resume would be paid on every build
  ahead for an act almost no lake meets. An engine that keeps no scratch
  has nothing to retire.

Either way the act is in the log, and a replay of the log with the same
key store reaches the same state.

### How the fold reads a left-behind value

A value sealed under a version the act lists, or under a key apart it
lists, whose key the store does not give, folds as **left behind**:

- the field holds no value, and its provenance carries
  `left_behind: true`, beside `erased`, absent when false;
- derived values, sets and searches read it as no value, as they read an
  erased one;
- an `output_recorded` sealed under such a key records nothing.

Left behind is not erased and not forgotten:

- no act of erasure counts it, the owner is not told of an erasure, and
  nothing is owed to destroy;
- an export carries the sealed bytes as they are;
- should the key store come to give the key again, a rebuild reads the
  value again. The act said where the keys are, not that they are gone.

A value sealed under a key the act does not list, and that the store
does not give, is lost and fails closed as before.

### Versions still only rise

After the act, `Keys::sealing` treats a newest version that the act
lists as taken, not lost, and creates a new one. The new version's
first use is after the act in the log. Its id is one the log never named
for the source; a store that gives back a listed id as new is refused as
damage, because the log would name one version for two keys. The order
of first use in the `sys:sealed` row stays the order of the versions.
The listed versions keep their places in it. They are neither removed
nor reused.

### How it meets record 126

`docs/decisions/126-a-delivery-sealed-apart-keeps-one-key-across-its-calls-and-a-key-is-destroyed-once-it-seals-nothing-that-stands.md`
reuses a delivery's key apart while it is live, and destroys a key once
it seals nothing that stands.

- A `sys:apart` row whose key the act lists is not live. A later window
  under that delivery takes a new key apart, one key per delivery from
  then on, and never asks for the missing one.
- A left-behind key is never destroyed here and is never named by an
  act's `keys` or `apart`. The store does not hold it, so there is
  nothing to destroy, and naming it would claim a destruction that did
  not happen.
- An act of removal, of forgetting or of erasure whose selection holds
  values under left-behind keys erases them by its selection, as it
  erases what it selects whatever sealed it, and names only the keys it
  destroys.

### It moves the log format and not the seam

The new kind takes **the next format**, the one format step this epic
makes, shared with records 127 and 128 if they are accepted and need
one. Both are open proposals as this is written, so the order is not
known. If neither moves the format, this record makes the step alone. A reader of format 28 or older
refuses a `keys_left_behind`, naming the kind. A lake of format 28 is
read and carried up by a writer's open, as each step is. Whichever of
the records is built first pays for the step: the version constants, the
Versioning section of `docs/log-format.md`, a kept lake and the
vectors.

No method is added to the store facade or to an engine trait: the seam
stays at 116 of 116. The act is a free function beside `import`, and the
import option is a member of the import's options. Neither is counted in
the seam width.

### The conformance rows and pages that change once it is built

On every engine:

- after the act, a source seals under a new version whose first use is
  after the act;
- a left-behind value reads no value with `left_behind` provenance, and
  no act of erasure counts it;
- a lost key without the act still fails closed with `KeyMissing`;
- an import with the option succeeds, and one without is refused
  `KeyMissing`;
- an import with the option appends one block, a `lease_taken` whose
  fence is above every fence in the export followed by the act's events,
  and one without appends nothing;
- the act's event names the `by` the host gave, and a `by` of kind `agent` or `system`
  is refused;
- a rebuild after the act reaches the same state;
- the act is refused when the store gives every key, when the source
  sealed nothing, and on one source while another's keys are missing
  too; without a key store it is refused as unbound;
- a rebuild with the keys given back reads the left-behind values again;
- the preflight appends nothing;
- a later window of a delivery whose key apart was left behind takes a
  new key.

Pages: `docs/log-format.md` (the kind, the provenance member, the next
format), `docs/refusals.md` (the act's refusals), `docs/cli.md` should
the CLI carry it.

### The files the build owns

Checked on `origin/develop` at `6cd4d3a2`:

- `crates/lakelands-api/src/event.rs`, `record.rs`, `error/case.rs`;
- `crates/lakelands-core/src/log.rs`,
  `crates/lakelands-core/tests/log_vectors.rs`, a check under
  `crates/lakelands-core/src/conformance/checks/` beside
  `key_versions.rs`;
- `crates/lakelands-store/src/sealing.rs`, `lake/fold.rs`,
  `lake/open.rs`, `import.rs`, `doors.rs`;
- `docs/log-format.md` and `docs/log-format/`, `docs/refusals.md`;
- optionally `crates/lakelands-cli/src/commands.rs` and `docs/cli.md`,
  outside the core budget.

### What it costs to build

Each part is sized against shipped work of like kind, measured as the
net Rust lines of their merges over the first parent, under the
pathspecs of `scripts/gates/core-size.sh`.

The kind, its public types, the provenance member, the refusal cases,
the log format and the vectors:

| Like | Product | Specification |
|---|---:|---:|
| the thinning kind, its public types and refusals (lakelands#1697) | +180 | +351 |
| this part | +120 | +250 |

The act: the free function and its `by`, its preflight, the per-lake
form, the import option and the import's block of `lease_taken` and the
act:

| Like | Product | Specification |
|---|---:|---:|
| restore through a position, an import option and a free function (lakelands#1799) | +89 | +304 |
| this part | +130 | +330 |

The fold, the sealing rule, the import's check and the live clause of
record 126:

| Like | Product | Specification |
|---|---:|---:|
| keys apart held no longer than their window (lakelands#1967) | +43 | +149 |
| this part | +90 | +250 |

**The sum.**

| | Product | Specification |
|---|---:|---:|
| the parts | +340 | +830 |
| count at `6cd4d3a2` | 121 943 | 211 678 |
| base | 122 000 | 212 000 |
| ceiling | 122 100 | 213 730 |
| room under the base | 57 | 322 |
| room under the ceiling | 157 | 2 052 |

These parts are estimates. At the ×1.35 the operator's reserves are
reckoned at (`docs/budgets.md`), the parts would be about +460 and
+1 120. The factor is shown only as a range, and nothing below rests on
it.

**Cutting comes first.** One cut pays, and one is open:

| Cut | Product | Specification |
|---|---:|---:|
| the per-lake form left to the caller, who lists the sources (see the open questions) | −20 | −40 |
| the format step paid by record 127 or 128, should either land first | −30 | −60 |

**What is left after them:**

- product: 121 943 + 340 − 50 = 122 233, over its ceiling by 133 lines;
- specification: 211 678 + 830 − 100 = 212 408, under its ceiling and
  over its base by 408 lines.

This record raises nothing. The budget for building it is the
operator's, by the rule in `docs/budgets.md`; should the room not
suffice, the operator names the part that waits.

## Open questions

Answered at the acceptance, each as recommended:

1. **The CLI.** Should `lakelands` carry the act, as a command of its
   own and as an option of import? Recommendation: yes. A host that
   moves a lake reaches it from a shell, and the CLI is outside the core
   budget.
2. **The per-lake form.** Is it wanted, or does the caller list the
   sources? Recommendation: keep it. A moved lake leaves every key
   behind, and asking the host to list sources it may not know invites
   a partial act. Cutting it saves little.
3. **A key that comes back.** Should a rebuild read a left-behind value
   again once the store gives its key? Recommendation: yes. The act says
   where the keys are, and nothing was destroyed. The other answer would
   make the act an erasure by another name.
4. **The budget.** Raise the product base for the build, or name the
   part that waits. Recommendation: build the kind and the act first,
   and the per-lake form last.

## Why

A sealed value's key can be missing for two reasons that the store
cannot tell apart: it was lost, or the operator left it behind. A lost
key is damage, and the store fails closed on it rather than fold a
state it cannot read. A key left behind is a choice. The lake should go
on, sealing new values under new keys, while the old values stay
unreadable where they are.

Only the host knows which it is, so only the host says it, and it says
it in the log, where every reader and every replay sees the same thing.
Listing the keys at the act, not "everything missing from now on", keeps
the act from covering a key lost later. Refusing the act when nothing is
missing keeps it from hiding values that can be read.

Left behind is not erased because nothing was destroyed. Erasure is a
promise to the values' owner that they are gone. A left-behind value
could return with its key, and telling the owner otherwise would be
false.

## What it is not

- It is not an erasure, a forgetting or a removal. It destroys no key
  and tells no owner.
- It is not a way to rotate keys. A host that wants a new version while
  the old one is still there has no use for it, and the act is refused.
- It is not a door. No principal or agent can reach it.
- It does not let a lost key be ignored. A key the act does not list
  fails closed as before.
- It does not move keys between key stores. Bringing the old keys along
  remains the host's way to keep the values readable.
