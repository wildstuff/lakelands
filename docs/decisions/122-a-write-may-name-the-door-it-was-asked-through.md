# 122 — A write may name the door it was asked through

## What is decided

Decided on lakelands#1906, for the release after 0.35.0. It adds one
member to the host's write context and steps the log format from 25 to
26 (`docs/decisions/054-a-lake-is-written-in-one-format-a-release.md` names the rule:
one step per release). It extends
`docs/decisions/088-an-event-records-the-principal-a-write-was-made-for.md`,
whose `occasion` it is modelled on.

## Why

A host serves one lake through several doors: a local stdio server, a
REST endpoint, a scheduled job. Afterwards it wants to know, from the
log alone, through which of them a write was asked. The event has no
member that can say so.

- `occasion` names why the write was made (`live`, `caught-up`,
  `again`). A host that put the door there would give one word two
  meanings, and a reader could no longer tell a reason from a route.
- `origin` names the kind of writer (`direct`, `reactive`, `scheduled`);
  all doors write directly.
- The principal names who, not how.

## What it is

`WriteContext.asked_through: Option<String>`, serde default and skipped
when `None`. WIT's `write-context` gains `asked-through: option<string>`
after `occasion`. It is a token of the host's own, such as `mcp_stdio`,
and not a store enum: the doors are the host's, and a store that listed
them would need a release for every new one.

- **It stays in `context`**, as `occasion` does. It is not about a
  principal, so it is not an envelope member. An event written as
  `system:lakelands` carries none. A write that names none appends
  events byte for byte what they were before.
- **It is outside the record id and the duplicate judgement.** The same
  values asked through another door are a duplicate and append nothing.
- **An accepted proposal's writes carry the proposer's token**; the
  `write_accepted` carries the accepter's, as `occasion` does.
- **Its form is checked, nothing else.** A token that is empty, longer
  than 128 bytes or holds a control character is refused `invalid`
  (`asked_through_form`) at `asked_through`, before anything is appended.
- **The store records it and judges nothing by it.** No right, fold or
  trigger reads it.
- **It is held in clear and is never personal.** Forgetting a source or
  erasing a field does not reach it; a host puts a door's name in it,
  not a person or a value.
- **Format 26.** A reader refuses `context.asked_through` on an event of
  a format before 26 as damage (flaw `member_since`, naming the member,
  the event's format and the format that introduced it), so a lake
  written by the release after 0.35.0 is not mistaken for an older one.
  Lakes of 23 to 25 are read and carried up on a writer's open. No
  engine migrates anything: each stores the canonical line.

## What it is not

- **Not a door parameter.** No caller sets it; a host carries it where
  it carries `on_behalf_of`.
- **Not a filter.** No door finds events or records by it.

The checks: `context::ASKED_THROUGH_RECORDED`, `context::ASKED_THROUGH_FORM`,
`export::ASKED_THROUGH_IN_FORMAT_25` and
`proposals::ACCEPTED_FOR_THE_PROPOSER` (the proposer's token on the
writes of an accept).
