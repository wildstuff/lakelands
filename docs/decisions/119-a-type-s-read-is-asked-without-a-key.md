# 119 — A type's read is asked without a key

A host deciding whether to offer a principal a type — a menu, a link, a
door of its own — had no way to ask the lake whether that principal may
read the type at all, short of naming a key it may not have. A set read
answers a different question: a filter, a count or a view is refused for
reasons a read by key is not, and an empty set says nothing about why.
This record decides one keyless read check on the read contract.

## What is decided

### `may_read` answers the gate of a read by key

- `Catalog::may_read(who, type, at)` answers `who`'s read of records of
  `type` by key as of `at`: admitted, or refused with the very error a
  `get` of any key of that type would be refused with at `at`.
- It is judged by the rule `get` is judged by, not beside it: the store
  runs the one type gate a `get` runs before it looks a key up — whether
  `who` sees the type at `at`, whether its grant's `only` or `only_any`
  can be applied to the type, whether a hiding can, and, for a view,
  whether the view needs every record of a type the grant admits only
  some of. A change to that gate changes both answers.
- A view's parameters are not judged: they are a property of the read,
  not of the principal, and a `get` that names them wrongly is refused
  for them alone.
- It is no tool. It answers a host's question, not a model's: a model
  asks by reading.
- A handle that does not judge reads answers it unbound. Over REST the
  door is not served; a forwarding handle forwards it to its reader.

### It says nothing of any one record

- Admitted is said of the type. It does not say any record of the type
  is there, nor that `who` is shown a given record: a record its grant's
  `only` or `only_any` does not admit is not found to `get` as a record
  that is not there is, and `may_read` admits the type all the same.
- Admitted is not said of a set read. A grant with `key_or_listing_only`
  admits a read by key and refuses a filtered `find`; a grant with
  `whole_sets_only` admits a read by key of the stored type and refuses
  a count. `may_read` admits both, because their `get` is admitted.

## Why

The question a host asks is "would this principal be refused a read of
this type", and the only honest answer is the one the read itself would
give. Answering it from a set read gets it wrong both ways — a filter or
an aggregate is refused where a key is admitted — and answering it from a
second rule lets the two drift. Sharing the gate keeps the answer exact
by construction, and the conformance suite asks both doors the same
questions on every engine.

Saying nothing of any record is what keeps it from leaking: a principal
who may read only some records learns, from `may_read`, no more than it
would from a `get` of a key that is not there.

## What it is not

- It is not an existence check. Whether a key is there is a `get`.
- It is not a check of a write, a verb or a set read. Each of those has
  its own refusals and is answered by its own door.
- It is not a list of what a principal may read; `describe` is.

## How it came to be

- Added at lakelands#1870: a host asked whether a principal may read a
  type without a key, and the only way to ask was a set read, whose
  refusals are not a read by key's.
- Extended at lakelands#1914: a feed poll is judged by this gate. A
  filter naming a type is refused with `may_read`'s refusal, and an
  event about a type is told only where `may_read` admits it (004).
