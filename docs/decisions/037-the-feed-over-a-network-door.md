# 037 — The feed over a network door

## What is decided

The change feed served over a network door (REST's `GET …/feed`) is
read as the principal the request resolves to, and judged as that
principal's poll of the store's feed is
(`docs/decisions/004-the-change-feed-is-the-log.md`, "A poll is judged
as its reader"). One that reads every field of every record, withheld
records included (`Grants::reads_everything` in `lakelands-api`), gets
the log as it is. Any other gets the events it may be told, each with
its content whole and without its link in the hash chain, and none it
may not.

The rule is the store's, not a transport's: a door hands its caller to
the feed and adds no judgement of its own.

No event's content is rewritten for its reader: it is told whole or not
at all. An event that carries one field its
reader is not shown is therefore not told, the readable fields beside it
included; the reader finds those through `get`. A field that a
`hide_where` of its grant can lower counts as not shown on every record:
the condition at the head says nothing of what it said when the value
was written.

A reader that does not read everything is told each event with `prev`
and `hash` zero, whether or not the event before it was withheld, and
cannot verify the chain. The feed does this where it judges the poll, so
every door answers alike.

## Why

Every other door applies a principal's grants to what it answers
(`docs/decisions/006-grants-not-roles.md`), and an event in the log
carries the values it wrote. A door that judged the feed by a rule of
its own could differ from the store it serves, and a client of a remote
lake would read another feed than the store's.

Removing values from an event would make it something other than the
log, and its reader could not tell a value left out from one never
written.

The two hashes are left out because they say something of withheld
events. `prev` is the hash of the event before, so a reader that guesses
a withheld value, and the little else of that event it does not know,
could check the guess against it. Leaving out `prev` alone, or only
after a gap, is not enough: an event's own `hash` covers its `prev`, and
the next event's `prev` is that hash, so either still checks the guess.
A consumer that verifies the hash chain therefore reads as a principal
that reads everything, as relays, workers and deliverers do.

## What it is not

- It is not a new grant. It asks nothing a principal does not already
  hold; the owner's grants pass, and so does any principal granted read
  on everything with `restricted`.
- It does not change the host's own feed. A host holding the store reads
  `LakeStore::feed()` in-process, as the CLI's `lakelands feed` does; the
  host is the lake's operator, not a caller at a door.
- It does not replace notifications: an MCP session calls
  `subscribe` and is told `notifications/lakelands/changed` for the
  changes it may read, with grants applied the way a read applies them
  (`docs/hosting.md`).

## How it came to be

- The first version named the per-principal view of the changes as an
  MCP notification still to come (lakelands#70).
- Corrected on 2026-09-25: it has shipped, as the notifications an MCP
  session subscribes to (lakelands#94).
- The door opened the feed only to a principal that reads everything,
  since the feed answered every caller as an owner. Once a poll was
  judged as its reader (lakelands#1914), the door handed its caller to
  it and the refusal went (lakelands#1957).
- "Told whole or not at all" was applied to the record and not to its
  fields, so an event was told whole to a reader whose grant holds back
  a field it carries. It is now withheld, and the events told beside it
  no longer carry the hashes a withheld value could be guessed by.
