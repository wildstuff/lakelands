# 037 — The feed over a network door

## What is decided

The change feed served over a network door (REST's `GET …/feed`) is
read as the principal the request resolves to, and judged as that
principal's poll of the store's feed is
(`docs/decisions/004-the-change-feed-is-the-log.md`, "A poll is judged
as its reader"). One that reads every field of every record, withheld
records included (`Grants::reads_everything` in `lakelands-api`), gets
the log as it is. Any other gets the events it may be told, each as the
log holds it, and none it may not.

The rule is the store's, not a transport's: a door hands its caller to
the feed and adds no judgement of its own.

No event is rewritten for its reader: one is told whole or not at all,
so its bytes are the log's bytes. An event that carries one field its
reader is not shown is therefore not told, the readable fields beside it
included; the reader finds those through `get`. A field that a
`hide_where` of its grant can lower counts as not shown on every record:
the condition at the head says nothing of what it said when the value
was written.

## Why

Every other door applies a principal's grants to what it answers
(`docs/decisions/006-grants-not-roles.md`), and an event in the log
carries the values it wrote. A door that judged the feed by a rule of
its own could differ from the store it serves, and a client of a remote
lake would read another feed than the store's.

Removing values from an event would make it something other than the
log: it would no longer match its hash, and a relay could not tell a
masked event from a corrupted one. A consumer that verifies the hash
chain therefore reads as a principal that reads everything, as relays,
workers and deliverers do.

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
  a field it carries. It is now withheld.
