# 121 — A field may be a stamp, and a stamp makes no owner

A record carries, beside its values, a line that says who wrote it: a
`composed_by` that names the plane or the hand a write came through. A
source brings an invoice, a verb marks it paid, and the app that sent the
command stamps the record with its own name. The stamp rides on the write.
When the source is taken back — `purge_source`, `forget_source`,
`remove_values` — the lake finds a field an author wrote, counts it a
foreign hand, and refuses the record: the record is kept for a value no
person chose.

Decision 114 (`docs/decisions/114-a-field-may-belong-to-a-state-move.md`)
answered this for a value a verb's move wrote. A stamp is not that: it is
written by whoever writes the record, a verb or an author's `upsert`, and
it is no value of the record at all.

## What is decided

### What a stamp is

A field's declaration takes `stamp: bool`, `false` when absent, written only
when true (`#[serde(default, skip_serializing_if = "std::ops::Not::not")]`,
as `state_move` is). A stamp says which hand or plane wrote a record. It
is not a value of the record, so no write of it makes an owner, whoever
wrote it: a verb, an author's `upsert`, an accepted proposal.

The mark is generic. The lake names no column; the declarer says which of
its columns are stamps. No field name is special.

It stands on the same fields `state_move` stands on, less the authority
rule: on a type's own field, not a view's, not a key's, and not one a step
derives (`stamp_not_of_type`, `stamp_in_view`, `stamp_key`,
`stamp_derived`). A key is the record's identity, and a derived field is
computed, so no hand wrote either.

Like `state_move`, it is outside the schema hash and unread by a reader who
may not read the field: it says how a take-back reads a value, not what the
value is. Adding or dropping it steps the declaration's version and leaves
the hash.

### Where the rule lives

The question whether a value is a foreign hand's is asked in one place,
`no_owner` in `crates/lakelands-store/src/purge.rs`, and the purge, the
forget and the remove all ask it there. The stamp rule is one more clause
of it, so the three follow with no copy. A stamp is also not reported in a
purge's `moved`: it is no value an author wrote, so it is no value taken.

### What it widens

This widens what purge, forget and remove may take. A record whose only
foreign writes are stamps, state moves and fields that declare `initial`
(which already made no owner) now goes with its source; one whose only
foreign write was a stamp was kept and named before. A value field an
author wrote beside the stamp co-owns as before, and a value field typed by
another hand is not made no owner by sitting next to a stamp: the stamp
excuses itself and nothing else.

### Why not the two near fields

`state_move` mislabels it. A stamp is not part of a move: a verb that does
no state change stamps, and an author who stamps makes no move. It also
lists the field in `moved`, where the stamp is not a value to be named,
and it only counts a value a verb wrote, so an author's stamp would co-own.

`initial` changes what a create is. A field with an `initial` value is
filled at the record's birth, and declaring one on a stamp would put a
value into every record that has not been stamped, which the stamp's
declarer did not ask for.

## Wire and source

The wire change is additive: a declaration without `stamp` reads as before.
The Rust change breaks a struct literal of `FieldDecl` and nothing else,
as `state_move` did when it came.
