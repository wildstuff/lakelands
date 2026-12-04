# 120 — A closed type is refused by name unless it is secret

A type kept whole from a principal answered every door as a type that is
not declared (109). That keeps its existence secret, which is right for
some types and costly for most: a reader who is told a type is not there
does not know to ask for the grant that would show it. This record
amends 109: a type answers as not declared only where its author marks
it secret, and is otherwise named and refused as not granted.

## What is decided

### A closed type is refused by name unless it is secret

- A type declaration carries `secret`, `false` unless set. It is not
  part of the schema hash; a re-declaration that changes it moves the
  version and needs no migration. `describe_type` does not show it: a
  reader who may see the type learns nothing from it.
- A type is secret where it is marked, where it is a relation's link
  type (`sys.link.*`), or where anything it is made of is secret: a link
  type's owner or target, a view's source or merges, each in turn. A
  type the rule cannot find is secret. Each of these fails closed.
- A principal shown nothing of a type that is not secret is refused as
  not granted, and the refusal names the type in a `type` member beside
  `field`, which is empty. The reason and the code are those of every
  `not_granted`; a reader that does not know the member reads a plain
  `not_granted`. Over REST it is a 403.
- A principal shown nothing of a secret type is answered as 109 says: as
  a type that is not declared, at every door.

What a type `T` the principal is shown nothing of answers, where `N` is
not secret and `X` is:

| door | `N` | `X` |
|---|---|---|
| `may_read`, `get` at any position, key present or absent | refused, `type: T`; the key is not judged | not found, the type |
| a set read, a count, a group, an aggregate, a search, a pattern that starts at `T` or names it | refused, `type: T` | not found, the type |
| `describe_type(T)` | refused, `type: T` | not found, the type |
| a write of a `T` record: `upsert`, `retire`, a link owned by `T`, an ingest, a proposal | refused, `type: T`; nothing is appended, and nothing of the write is judged | not found, the type |
| a migration's preflight, a field's addition, an apply or its proposal | refused, `type: T` | not found, the type |
| a walk step over a relation into `T`, a verb on `T` | the relation or the verb is not declared | the same |
| `describe()` and the tools | `T`, its link types and the relations into it are left out, with no count | the same |
| declaring `T` anew, or proposing it | not granted, naming nothing | the same |

A reading sight holds a write-only type as shown nothing (092), so a
read door names it.

### What is never named

The refusal names the type as the caller sent it, never another name it
bears after a rename. It names nothing else: no field, key, relation,
verb, version or schema hash; no record, count or whether a key is
there; no link type or relation into the type; and not which grant is
missing. A link type is never named, since naming it would tell a
relation exists, and a relation is told only where both its ends are
shown (104, 109).

### What an upgrade changes

A closed type that is not marked is named where it answered as not
declared before. An author whose type's existence must stay hidden from
those kept from it marks it `secret: true`. A server that does not know
`secret` refuses a declaration that carries it.

### How a host maps a flag of its own

A host whose own declarations carry a flag for a type whose existence is
sensitive sets `secret` from it in the one place it builds the
declaration, `secret: def.existence_sensitive`, and keeps no rule of its
own beside the store's.

## Why

A reader refused by name knows what to ask for; a reader told a type is
not there asks for nothing, or works around a gap it cannot see. For
most types the records are what is kept, not the fact that the type is
there, and the name is already in the author's documentation, the
host's menus and the model's prompt. Hiding existence everywhere paid
for the rare case with every other. The mark keeps the rare case exact:
an author who needs a type's existence kept says so, and the made-of
rule keeps it kept through every view and link built over it, so a type
cannot be named through what is made of it.

## What it is not

- It is not a second gate. Whether a principal is shown a type is
  decided as before (104); `secret` decides only how a type it is not
  shown answers.
- It does not change a masked or hidden field, a record held at the
  head, or a record `only` does not admit: those answer as 109 says.
- It does not name a type to a door that names a relation or a verb: a
  walk or a call is answered for what the caller named.

## How it came to be

- Added at lakelands#1902: a closed type had answered as not declared,
  and a host's readers could not tell a missing grant from a missing
  type.
