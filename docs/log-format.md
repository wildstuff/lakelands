# The log format

**Format version 33.** Reviewed so that a verifier can be written from
this document alone (lakelands#14). A release writes one format version,
this one, and reads the formats from 23 to it: a new lake carries this
one from position 0, a lake of an older of them is carried up by a
writer's open, and a lake of any other format is refused by name and
never read in part (§6).

A lake's event log is its truth (`docs/decisions/001-the-log-is-the-truth.md`).
This document specifies the log so that a lake can be read, verified and
replayed without Lakelands: the envelope every event carries, the
canonical bytes, the hash chain, every kind of event, and how the log is
cut into segments and checkpointed. The Rust form of these types is
`lakelands_api::event`; where the two disagree, this document is right.

A change to the format is a change to this document first, with the
release's one step of the version (§6), and to the code second.

`docs/log-format/vectors/<N>/` holds a worked example in format N: a
small lake's log in its stored form, with every hash, both kinds of
content-derived id, the segment digests and a view's schema hash.
`lakelands-core` recomputes them in a test, and `verify.py` beside them
recomputes them with no Lakelands code; an implementation that agrees
with both reads this document the way it is meant. From format 23 on,
the directory of every format a release shipped is kept as that release
left it, and every later release runs it
(`docs/log-format/vectors/README.md`).

## 1. Events

An event is one JSON object. Its members are the **envelope**, shared by
every kind, and `body`, which holds the kind and its payload.

### 1.1 The envelope

| Member | Type | Presence | Meaning |
|---|---|---|---|
| `v` | integer | always | The format version the event is written in: the release's one version, the same on every event of a lake from position 0 (§6). |
| `lake` | string | always | The lake the event belongs to. |
| `position` | integer | always | The event's coordinate: `0` for the lake's first event, then consecutive, with no gaps. |
| `id` | string | always | The event's identifier: 32 lower-case hex digits (§3). |
| `prev` | string | always | The `hash` of the event at `position - 1`; 64 `0` digits at position 0. |
| `known_at` | string | always | The lake's wall time when the event was appended (§1.3). |
| `writer` | string | always | The principal the event was written as, `<kind>:<id>`, where `<kind>` is `human`, `agent`, `service` or `system`: `human:alice@example.com`, `service:importer`, `system:lakelands`. The id holds no `0x00` (§3). |
| `on_behalf_of` | string | when the write was made for someone | The principal the writer made the write for, in the form of `writer`, of kind `human`, `agent` or `service`, and never the writer itself: the host's context names it, and every event written as the writer carries it, a `write_accepted` naming whom its accepter wrote for and the accepted write keeping its proposer's; an event written as `system:lakelands` names none (`docs/decisions/088-an-event-records-the-principal-a-write-was-made-for.md`). Rights are judged on `writer` alone. A reader refuses it in `context`, naming it. It is not part of the ingest id (§3). |
| `origin` | string | always | Which authority wrote it: `source`, `authored`, `derived` or `system`. |
| `source` | string | source events | The source a `source` event came from. |
| `seen_at` | string | when known | When the source observed the values (§1.3). |
| `upstream` | object | when read from another lake | `{ "lake", "position" }`: the lake whose log the values were read from (its lake id) and the position of the event there whose state they are (an integer). Only on `record_ingested`; a reader refuses it on any other kind, naming the kind. The ingesting principal states it, as it states `seen_at`. |
| `procedure` | object | when one did | `{ "name", "version" }`, both strings, of the procedure that produced the values: for a verb, its name and its declaration's `version` in decimal digits; for a function backing, the function's name and its declaration's `version`; for an embedding, the model as the backend names it and the version it reports. |
| `context` | object | always | The host's context for the write: `{ "origin": "direct" \| "reactive" \| "scheduled", "depth": n }`, `depth` an integer ≥ 0, and `"occasion"` where the host named one: a string of 1 to 128 bytes holding no control character, the host's word for why the write was made, such as `live`, `caught-up` or `again`; and `"asked_through"` where the host named one: a string of the same form, the host's word for the door the write was asked through, such as `mcp_stdio` or `rest`. Every event a write appends as its writer carries the occasion that write's host gave, the writes an accepted proposal makes carrying the proposer's, from its `write_proposed`, and the `write_accepted` the accepter's; an event written as `system:lakelands` carries none, and with none named the member is absent, so the event's bytes and hash are what they were before the member. The store gives neither meaning (`docs/decisions/088-an-event-records-the-principal-a-write-was-made-for.md`, `docs/decisions/122-a-write-may-name-the-door-it-was-asked-through.md`); neither is part of a record id or of the duplicate judgement; a reader refuses `asked_through` on an event of a format before 26, naming it; a reader checks its form no more than it checks `on_behalf_of`'s. It never carries `cause` or `on_behalf_of`: a reader refuses a `context` that does, naming the member. |
| `cause` | integer | consequences | The position of the event this one follows from: a verb's write names its `verb_called`, an accepted proposal's write names its `write_accepted`, a fired trigger names the write that fired it. An event of a host's write that the store sets no cause for names the position the host gave, at or below the head when it was appended (`docs/decisions/021-the-write-context-belongs-to-the-host.md`); any kind may carry it. |
| `fence` | integer | always | The fencing token of the writer lease the event was appended under (§4); `0` for the event at position 0, which is written before any lease exists in the lake. |
| `idempotency_key` | string | when given | The caller's idempotency key of an authored write. |
| `delivery` | string | on every `record_ingested` | The delivery the record came in: the id the record or its call named, else the store's own, `d` and the position of the first event the call appended. A caller's id is not empty, holds no `0x00` and is not of the store's form. Only on `record_ingested` and `record_quarantined`, where it names its record's delivery in that version's call; a reader refuses it elsewhere, naming the kind. It is not part of the ingest id (§3). |
| `sealed` | object | when a source's key seals a value | `{ "key", "fields" }`, or `{ "key", "source" }`: the version of the source's key, and the members of the patch it seals, or, with `source`, the recorded output it seals (§1.4). It may hold `apart`, the source's keys outside its versions that seal the members too, in id order (§1.4). On a `record_ingested` it holds `box`, the members `fields` names sealed together, which the patch leaves out (§1.4); a reader refuses `box` on any other kind, naming the kind, a `record_ingested` whose `sealed` holds none, and a `box` whose `fields` is empty, whose patch holds a member `fields` names, or that is not padded base64 of at least 16 bytes. Only on `record_ingested` and `output_recorded`; a reader refuses it on any other kind, naming the kind. A `record_quarantined` holds its `sealed`, `seen_at` and `upstream` in its payload, in the same forms (§2.3). On a `record_ingested` it names no source but the envelope's own `source`, the source whose key seals it; a reader refuses one naming another, naming that source. |
| `body` | object | always | The kind and its payload (§2). |
| `hash` | string | always | SHA-256 of the event's canonical bytes without `hash`, as 64 lower-case hex digits (§1.2). |

A member marked "when …" is absent when it does not apply, never `null`.

### 1.2 Canonical bytes and the hash chain

An event's **canonical bytes** are its JSON serialisation under the JSON
Canonicalization Scheme, RFC 8785, encoded as UTF-8 without a byte order
mark: members sorted by their UTF-16 code units, no insignificant
whitespace, strings in their minimal escaped form (only `\"`, `\\`, the
short forms `\b \t \n \f \r`, and `\u00xx` in lower-case hex for the
other characters below `0x20`; everything else, `0x7F` and above
included, is written as itself), numbers in the ECMAScript shortest
round-trip form (`1e+21`, `1e-7`, `0.000001`; `-0` is written `0`).
Decimals never reach that number form: a `decimal` value is a string of
digits (§5), so it survives canonicalisation exactly. An object never
holds the same member name twice, and a string never holds a lone
surrogate; a reader refuses either.

An event's `hash` is SHA-256 over the canonical bytes of the event object
with its **top-level** `hash` member removed. (A `checkpoint` body has a
`hash` member of its own; it stays, and is hashed like any other
payload.) Each event names its predecessor's hash
in `prev`; the event at position 0 names 64 zeros. The chain makes an
edit, a removal or a reordering anywhere in the log detectable: the first
event after the change no longer matches.

**The stored form.** The log stores lines, each the canonical bytes of
one JSON object followed by one line feed (`0x0A`). The lines are a
**stored form** of the events, from which each event is
restored exactly
(`docs/decisions/083-a-log-stores-what-an-append-shares-once-and-seals-a-records-values-in-one-box.md`):

- **A frame** is a line `{"events": n, "frame": F, "v": 25}`, `n` at
  least 1, followed by the lines of the n events it covers, all in its
  segment. `F` holds members that all n events hold with equal values:
  top-level ones other than `v`, `id`, `hash`, `position`, `prev`,
  `body` and `sealed`, and, as an object under `body` and under
  `sealed`, members one level into each; it holds no empty `body` or
  `sealed`. A line whose members are `events`, `frame` and `v` is a
  frame line; an event has neither of the first two. `v` is framed
  nowhere: every line holds it, a frame the `v` of its events, so a
  reader of any release reads a line's format before anything else in
  it (§6). An event no frame covers stands alone.
- **An event's line** is the canonical bytes of the event, `hash`
  included, less what stands elsewhere: a top-level member its frame
  holds is left out; its `body` and its `sealed` lose the members their
  namesakes in the frame hold, and are left out where none remain.
  `position` and `prev` may be left out but on the segment's first event
  line, which holds both.
- **Restoring.** A reader restores an event by adding its frame's
  members to its line, those under `body` and `sealed` merged into the
  line's one level deep. Where the line holds no `position`, it is the
  position of the event before it plus one; where it holds no `prev`, it
  is that event's `hash`. The restored event's canonical bytes are the
  bytes its `hash` is over, and the bytes a segment's digest is over
  (§4.2).
- **A break.** Each of these is a break at the first event it touches:
  a frame or a line that is not canonical; a frame whose `v` is not its
  events', whose n lines do not all follow it in its segment, or among
  whose n lines stands a frame line; a line that holds a member its
  frame holds; a `position` or a `prev` that is not the one the event
  before gives; a segment's first event line that does not hold both.
- **The writer's form** (083, 098). The store writes each append
  (§4.1) of two or more events as blocks (§1.5), each block's lines
  framed with exactly the members all its events share; an append of
  one event is one line, holding `position` and `prev` only where it is
  a segment's first event. An append that holds a `lake_created`, the
  one that begins the lake's format, is stored whole: no frame and no
  block, each line its event's canonical bytes (lakelands#1477). An
  older release reads the number on the first line and names the format
  (§6) instead of taking the append for a crash's tail. A
  copy of the log writes a form of its own (§4.2). A reader judges no form against
  the appends: it cannot see where an append ended, and two forms of the
  same events restore the same bytes, hash and digest alike, so either
  is the log.

A reader verifying the log restores every event, recomputes every hash
and every `prev` link, and checks that every line is canonical: a line
that is valid JSON but not canonical (another member order, whitespace,
a number written `1.0` or `1E21`) is a break like a wrong hash, because
two implementations would hash it differently.

**Who canonicalises.** The store produces every event's canonical bytes,
its hash and its stored form, its line and the frame it shares, and
hands them to the engine with the event's position, id, `prev`, `hash`
and `fence` beside them. The engine stores the stored form unchanged and
returns it unchanged; the store restores, parses and verifies what it
reads back. Byte identity of the stored form is therefore a property the
conformance suite checks through the engine seam, on every engine, and
so is a digest's being over the restored bytes.

**Numbers.** Every number anywhere in an event is a finite IEEE 754
double, and every number written as an integer, in the envelope or in a
payload, lies within ±(2^53 − 1). That covers `position`, `version`,
`fence`, `depth`, `format`, `through`, the members of a segment, and
every `number`, `json`, `vector` or `geo` value a patch carries. Within
that range every JSON implementation reads an integer exactly and RFC
8785 writes it as its plain digits, so no two implementations disagree
on its bytes. A write carrying a larger integer is refused at the door,
never rounded; a value that needs more digits is a `decimal`.

A number is judged in the form it is written in, not the form it arrived
in. A double of 2^53 or more is integer-valued, and below 10^21 its
canonical form is its plain digits: `1e16` is written
`10000000000000000`, an integer beyond the range, and is refused like
one. From 10^21 on the canonical form has an exponent (`1e+21`), which
every implementation reads as the same double, and the number is
written. So a value a door has checked is one it checks to itself
again: one check is enough, and what is in the log passes it.

A JSON number of 10^21 or more is the double it reads as. An integer
literal that long (`1000000000000000000001`) was read as a double by
every JSON reader on its way, before the store saw it, and is written
`1e+21`: its digits are not kept. A value that needs its digits is a
`decimal`.

Where a computed number ends: an expression reads a stored number as a
decimal, which holds about 7.9e28 (2^96) at most, so a derived number
(`n * 2`) over a stored `1e21` holds `2e+21`. A stored number beyond
that, or a result beyond it, is no operand: the derived field holds no
value.

**The seal.** The rule holds for every event, whatever wrote it. Before
an append reaches the engine, the store judges each event it sealed: a
number anywhere in it written as an integer beyond the range, or a
`known_at` or `seen_at` out of the years of §1.3, refuses the whole
append, and nothing of it is appended. Every place a value enters
refuses it first and says where it stands:

- a field's value and a payload's member, at the field or the member;
- what a source states of a record beside its fields, at `seen_at` and
  at `upstream.position`;
- a declaration, which is written as it was declared, at the
  declaration and the member that holds the number, by its path: a
  function's `config.limits[0]`, the duration literal of an expression
  in typed form at `where.rhs.value.value`. An expression in text form
  is judged by the typed form it parses to, which is the form a schema
  hash is taken over, and said at the member that holds the text
  (`where`): a duration literal is a whole number of microseconds, so
  `104250d` is refused where `104249d` is declared. A number literal is
  kept as it is written, in both forms. The bound on a literal in text
  form is the declaring door's: a reader judges what stands in an event,
  and there text stands, so a log from another writer that holds such a
  text verifies, and its schema hash is not one every reader computes
  alike;
- a seam's output, which no caller can correct: a backing's output or
  an embedding's vector that holds such an integer is recorded as that
  call's failure (§2.5), and an executor's answer that holds one is not
  recorded, its call answered as one whose answer was lost, with the
  answer and the number.

A refusal from the seal itself names no place. It means a value passed
the place it entered at, which is a defect of that place.

**A reader judges the same.** The seal is the store's own writer's. A
log may come from elsewhere: an import, or a writer that did not seal.
A verification refuses an event that holds a number written as an
integer beyond the range as damaged at its position, naming the number
(§4.3), and an import verifies before it writes. Nobody can correct
another chain's bytes, so this is damage, not a refusal of a caller. A
`known_at` or `seen_at` out of the years is no event at all to the
parser. The fold does not judge a number that stands in an event: a
lake that holds such an event opens and answers, and its `verify` says
what is wrong. What the fold computes from events follows §2.3.

### 1.3 Time

`known_at`, `seen_at`, and every `date_time` value in a payload are UTC
instants written in exactly one form, `YYYY-MM-DDTHH:MM:SS.ffffffZ`
(microseconds, always six digits, always `Z`).

The one form is the only form in the log. The doors accept friendlier
input from callers (a date alone, fewer fractional digits, an offset such
as `+02:00`, a lower-case `t` or `z`, a space for `T`) and normalise it
to the one form before an event is written. A reader refuses an event
whose date-time is in any other form, even if it names a valid instant.

The one form has four digits for the year, so an instant lies in the
years 0000 to 9999 in UTC. An offset that would carry it out of them
(`9999-12-31T23:30:00-01:00`, half an hour into the year 10000) is
refused as no date-time, like any other text the one form cannot write.

The bound is on what is written as a date-time: a field's value, a
payload, an `initial`, `seen_at`, a cursor's value, a view's parameter.
A setting's value is JSON, and a text in it is typed as nothing: it is
written as it is and bound by nothing here; a period's
`from` in a setting's `periods` is a `date` in the one form below, while
the period's value stays JSON
(`docs/decisions/090-a-setting-value-may-hold-from-a-date.md`). A
text that an expression only compares or computes with (a literal in a
`where`, a measure, a constraint, a function) is read as the instant it
denotes, in whatever year its offset leaves it: that literal is after
every instant a field holds, and an expression that compares with it
means what it says.

A `date` value is a calendar date written `YYYY-MM-DD`: the instant at
its UTC midnight, kept in the form a person writes it. The doors take a
date, or any instant they read above that is a UTC midnight, and write
its date; an instant at any other time of day is refused, naming the
field, since a date it was cut to would not be the value given. A date
compares and orders as its midnight, so a `date` and a `date_time` at
the same midnight are equal.

`known_at` never decreases along the log. A writer whose clock reads
earlier than the previous event's `known_at` writes the previous value
again. Only `position` orders events; `known_at` is when the lake learned
something, and it is what the fold materialises per field. A verifier
refuses a `known_at` below the one before it, naming the event's
position. The rule is what lets a reader find the position the
log had at an instant by a binary search (`LakeStore::position_at`).

`seen_at` is the source's capture time for values from a source, as the
source reported it. The lake checks that it lies in the years above and
compares it with nothing, `known_at` included.

### 1.4 Sealed values

A source's value of a field declared `erasable` enters
the log sealed under that source's key
(`docs/decisions/058-a-source-may-be-forgotten.md`). The key is the
host's, in its key store, never in the lake; `sealed.key` names its
version, which the key store answers by.

- **The values, in one box**
  (`docs/decisions/083-a-log-stores-what-an-append-shares-once-and-seals-a-records-values-in-one-box.md`).
  The members a source's key seals in a
  `record_ingested` are sealed together. The patch
  leaves them out; `sealed.box` holds a string, the standard base64, with
  padding, of AES-256-GCM-SIV's output over the canonical bytes (§1.2)
  of the object of those members; and `sealed.fields` names them, as it
  names every sealed member. Every other member stays plaintext, and so
  does the rest of the envelope and the body. A reader without the key
  reads each member `sealed.fields` names as sealed, and checks that
  `sealed.fields` names at least one, that the patch holds none of them
  and that the box stands and is padded base64 of at least the 16 bytes
  of the tag; it refuses an ingest that is not so.
- **The nonce** of a box is the first 12 bytes of SHA-256 over the
  source, the type, the record key and `version - 1` in decimal digits,
  joined by `0x00`. There is one box a source, record and version,
  so the same values against the same state of a record seal to the
  same bytes, and two records or two versions never share a nonce. A
  reader makes the nonce again from where the values stand, so a sealed
  value moved elsewhere does not open.
- **A quarantined record's box**
  (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`):
  the cells of a `record_quarantined` whose fields the type declares
  `erasable` are sealed in one box as an ingest's members are, under
  the version `sealed.key` names composed with the apart key of the
  version's own call where it is sealed apart; `cells` leaves them out.
  Its nonce is of its own domain: the first 12 bytes of SHA-256 over
  the source, the word `quarantined`, the id's `delivery`, its `index`
  and `version - 1`, both in decimal digits, joined by `0x00`. No
  record's box shares one, and the same cells quarantined again at the
  same version seal to the same bytes.
- **The key** of a box is the version `sealed.key` names, composed with
  any key the delivery was sealed apart with (below). Erasing destroys
  keys, so the members `sealed.fields` names are erased together.
- **The ingest id** is made from the patch as stored, ciphertext
  included, and from its box (§3): no digest of a
  plaintext value enters the log; so is a quarantined record's, from
  its cells as stored and its box.
- **A recorded output** computed from one source's erasable values is
  sealed under the same key: `sealed` names the key and the `source`,
  the `output` is a sealed value whose nonce is made from the source, the
  seam and the `input`, and the `input` is HMAC-SHA-256 under a key
  derived from the source's (HKDF-SHA-256 with an empty salt, info
  `lakelands:output:v1`), under the version that seals the output: the
  oldest of the versions that sealed the values the call reads. A
  value's version is the one its event names in `sealed`. A source seals
  with the newest version its key store holds when it is first needed,
  and with a new one the key store makes at its first value past the
  start of each of its key periods (`key_period`), and a store without
  the newest the log used is refused, so the versions a source seals
  with only rise. The fold therefore keeps each
  version with the position of its first use, and a value's version is
  the last first used at or before its position. So a rebuild finds the
  output again whatever the key store holds now, and the output lives
  as long as the oldest key period it read. A call whose inputs hold
  erasable values of two sources is not made; the field holds no value
  and says why.
- **A delivery sealed apart**
  (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`): an ingest
  that asks for it is given a key per source and delivery, outside the
  source's versions, which `sealed.apart` names beside the version in
  `sealed.key`. The key outlives the call: the fold keeps, under the
  store's own name `sys:apart` with the digest of the source and the
  delivery id as its input, the key the newest `record_ingested` or
  `record_quarantined` of the pair names and the position of the first
  write under it, one entry per key, and a later
  call of the pair seals under that key while the key store gives it and
  no act has taken it, and asks for a new one after
  (`docs/decisions/126-a-delivery-sealed-apart-keeps-one-key-across-its-calls-and-a-key-is-destroyed-once-it-seals-nothing-that-stands.md`). Its members are sealed under one key composed of the two:
  HKDF-SHA-256 with an empty salt over the version's 32 bytes followed by
  each apart key's, in the order `apart` lists them, info
  `lakelands:apart:v1`, 32 bytes out; a box is sealed under it as a
  whole. The nonce is made as for any value. A recorded output over
  values one source sealed is sealed and digested under the oldest
  version they read composed the same way with every apart key that
  sealed one of them, which its `sealed.apart` lists in id order. The
  apart keys that sealed a value are read from the `sealed.apart` of the
  event that wrote it, at the value's position, so a rebuild composes
  the same keys. With no
  `apart` the composed key is the version itself. Destroying any one key of a
  composition, an apart key alone or a version with those before it,
  leaves the members beyond reading.
- **What equality tells.** A value's own ciphertext tells no equality
  across records or versions: its nonce is its place's. A recorded output
  is recorded once for one call (`docs/decisions/053-a-recorded-output-is-recorded-once.md`),
  so its `input` is the same for two records of one source whose call
  reads the same values: it tells that they are equal, never what they
  are, and never across two sources, whose keys differ.

The fold opens what it seals, so the projection holds plaintext. A key
the key store does not give fails the fold closed, naming the source and
the key: a lost key is never read as an erasure. A writer never asks for
a new key of a source whose sealed values the log holds when the key
store has lost the version it last sealed with: the write is refused the
same way, and a key the key store stops giving between two ingest
windows refuses the next window before it appends. A key the key store
gives with other bytes than the ones that sealed is refused as
`key_other`, naming the source, the version and a position: every
version the log names is proven at the writer's open (a projection laid
out before the list of the sources that sealed is rebuilt by that open
first), and a key asked again at an ingest window is proven before it
seals, by opening the first value the version sealed (or, where that
value was sealed apart under a key since destroyed, the next one whose
key apart stands). A version none of whose values can be opened any more
is taken as given. So a wrong key store fails at the open or the write,
not at a later rebuild. A key apart is not proven yet: other bytes under
one fail only the value it opens (lakelands#1883). A verifier without the
keys checks every hash and id over the bytes as stored, and the form of
each sealed member, or of its box. `docs/log-format/vectors/33/` holds
ingests whose members are sealed in a box (`boxed.json`), a quarantined
record whose cell is sealed in one, and a sealed output, under a key
its README names.

### 1.5 Blocks

An append of two or more events is stored as **blocks**
(`docs/decisions/098-a-lake-stores-what-it-cannot-derive.md`): the
writer cuts its events, in order, into runs of at most 1 000 events
whose lines (below) take at most 1 MiB, a run closing before the event
that would pass either, and stores each run as one block. A block is two
parts, one after the other in its segment:

```text
{"block":{"end":E,"events":n,"first":F,"hash":H,"prev":P,"raw":r,"stored":z},"v":25}\n
<z bytes: the zlib stream (RFC 1950) of the block's r bytes of lines>\n
```

- **The first line** is canonical JSON with exactly the members `block`
  and `v`, and `block` exactly the seven shown, so a reader of any
  release reads the format on it first (§6). `first` is the position of
  the block's first event and `n`, at least 1, how many it holds; `prev`
  is the `hash` before its first event and `hash` its last event's;
  `end` is the last position of the append the block belongs to, at
  least `first + n − 1`, the same in every block of the append; `raw` is
  how many bytes its lines take and `stored` how many its zlib stream
  takes. The stream follows the first line's line feed, and one line
  feed follows the stream.
- **The lines** the stream inflates to are, each followed by a line
  feed: a frame line (§1.2) where the block's events share members, then
  one line an event, in order. A line is the event's line of §1.2 less
  `hash`, `position`, `prev` and `v`, which the block decides, and less
  `id` where the event decides it (below). The writer compresses at
  zlib level 6; a reader inflates any valid stream, and the level is no
  part of the format.
- **Restoring.** A reader restores the block's events in order: an
  event's `position` is `first` and then one more each event, its
  `prev` the block's `prev` and then the `hash` of the event before it,
  its `v` the block's; its frame's members are added as §1.2 says; its
  `id`, where its line holds none, is the one its members decide; and
  its `hash` is computed over the event so restored (§1.2). Each
  restores to the same canonical bytes, `hash` and `id` as the event
  appended, and those bytes are what a segment's digest is over (§4.2).
- **The id a line leaves out.** The writer leaves out `id` where it is
  the id §3 computes from the event's own members: a
  `record_ingested`'s, from its `source`, `type`, `key`, version before,
  patch and, where it holds `sealed`, its box; a
  `record_quarantined`'s, from its `id` members, version before, cells,
  box and refusal. Every other `id` stays on its line, and so does one
  that is not the computed one.
- **An append's blocks** follow each other with nothing between them,
  and the last of them ends at `end`. An append of one event, and the
  append that holds a `lake_created`, has no block.
- **A break.** Each of these is a break at the block's first event: a
  first line that is not canonical or holds another member; `first` or
  `prev` that is not the one the event before gives; a stream that does
  not inflate to exactly `raw` bytes ending in a line feed, that is not
  `stored` bytes long, or that is not followed by a line feed; lines
  more or fewer than `n`, or a frame line that says another `n`; and a
  last restored `hash` that is not the block's. A line in a block that is
  not canonical, holds `hash`, `position`, `prev` or `v`, holds a member
  its frame holds, or is a frame or block line, is a break at the event
  it stands for. A file that ends inside an append's blocks, before one
  reaching its `end` (a crash's tail, or a copy cut short), is a break
  at the first missing position, `append_short` naming the `end`; a
  plain line where the next block of an open append is due is the same
  break.

The feed tells each event of a block the append it belongs to by `end`.
An engine that recovers from a crash drops the blocks of an append whose
`end` never arrived, and so drops the whole append.

## 2. Kinds

The set of kinds is closed. A reader that meets a
kind, or a member, it does not know refuses the event and says so; it
never skips it. `body.kind` names the kind.

Where a payload holds a declaration or a proposed write, its members and
their values are the ones Appendix A lists. A declaration member it does
not list, at any depth, is refused like any other, naming the member and
where in the declaration it sits. A member that has a default
may be written out or left absent; a reader treats the two alike, and
nothing a reader computes (a schema hash, a fold) depends on which one
the writer chose.

### 2.1 Lake and lease

| Kind | Payload | Fold |
|---|---|---|
| `lake_created` | `format` (integer) | Always at position 0, with `origin: system`, `fence: 0`, and `format` equal to the event's `v`: the format version the lake was made in (§6). |
| `lease_taken` | `fence` (integer), `holder` (string) | A writer took the lease with a fencing token greater than every earlier one. The event is the first the new writer appends: its envelope `fence` already equals its payload `fence`, and every later event carries that fence until the next `lease_taken`. `holder` is free text for the operator. |

### 2.2 Ontology

| Kind | Payload | Fold |
|---|---|---|
| `declared` | `declaration`, `version` (integer), `schema_hash` (string, types only), `with_the_set` (`true`, or absent) | A declaration enters the ontology, or replaces its earlier version, from this position on. `declaration.declare` is `type`, `value_type`, `verb`, `trigger`, `object_set`, `function`, `setting`, `borrow` or `withdraw`, with the declaration's members beside it. A `borrow` (format 27) names a type of another lake, `name` as the lender names it, the `lender` lake and the `key`'s shape, a list of `{ "name", "kind" }` in key order; it has no fields, records or schema hash, and a `reference` may target it: the log holds the key and nothing of the lender's record, and a write is checked against the shape, never against the record's existence. A `withdraw` names the `kind` (`type`, `value_type`, `verb`, `trigger`, `object_set`, `function` or `borrow`; `value_type` from format 33) and `name` of a declaration in force, which no declaration in force reads, and takes it out of force from this position on; a fold at a position before it still holds it. A `value_type` is read by each field of it: of a type or a relation, a verb's payload, a function's input or a setting; declared again after its withdrawal it may have another kind or scale. The members of an object set withdrawn are members no more from this position on, with no `object_set_changed` for each; a later declaration of the set decides its membership as a new set's. `version` is 1 for the first declaration of that `declare` and `name`, one more for each later one; a withdrawal counts as a declaration of the kind and name it withdraws, so its version is one more than the one it withdraws, and a later declaration of that name one more again. A new version here never reshapes stored records. `with_the_set: true` says that another `declared` of the same set follows in this append: a set that holds a function, or a type the lake held before it, carries it on every `declared` but its last, the link types the system declares among them. The records the set's declarations compute again are computed once, at the set's last `declared`, with the ontology as the whole set leaves it; at a position inside the set they read as before it. A log never ends inside a set, where its last `declared` carries it (the memberships an object set of the set changed come after their `declared` and carry no mark), and a fold refuses one that does. |
| `value_type_migrated` | `declaration`, `version`, `renames`, `report_id`, `types` | A value type's new declaration enters the ontology at `version`, as a `declared` of it would, and every stored record of the `types` that holds an old value of `renames` (a list of `[old, new]` text pairs) in a field of the value type holds the new one, retired and restricted records included, by the fold: a field computed by a function with a backing keeps what its backing answered. A record it changes stands at this position, with its version, its flags and each field's provenance as they were; one it does not change is as it was. The pairs map each value as it stood before the event, so a chain (`a → b`, `b → c`) and a swap read the same in any order. `types` names, in name order, every type, not a view, with a field of the value type; a fold refuses an event whose `types` differs. After it, the derived fields and the fields computed by a function of those types are computed again, as of this event, as a `declared` that revises them computes them (§2.3), and their calls are owed with this event as their cause. The system's `declared` of each type whose field's `initial` named an old value follows in the same append, one set; then the set memberships the renamed records change, each caused by this event (§2.5). |
| `migrated` | `migration` (`to`, `renames`; `relation_renames` and `fill`, each left out when empty), `schema_hash`, `version`, `report_id`, `rekeyed` (`[]`) | A type's shape changes and every stored record of it is converted by the fold, by the lossless conversions the preflight report `report_id` checked. Each live record that then holds no value for a field `fill` names takes that field's `initial` from `to`, with the provenance of origin `initial` at this position (050); a retired record is left as it was. Each live record takes, in each field `to` makes one of `authority: writer` (added so, or changed to it), the `writer` of the provenance of a field it held written at the position that made it, else `system:lakelands`, with, where `to` keeps per-field provenance, the provenance of origin `system` at this position naming that writer; what the field held before is dropped (084). When `rekeyed` lists keys, the fold also moves those records to their new keys (§2.3). When `relation_renames` lists pairs of an old and a new name, each renamed relation keeps its edges, and the fold moves the link records of one carried by them to the link type of its new name (§2.3, "Link records"). Where `to` computes otherwise than the type did (its derived expressions, the functions its fields name, what its embeddings are made from, or which are computed at the read), or where `fill` is not empty and the type computes, the derived fields and the fields computed by a function of the type are computed again, as of this event, as a `declared` that revises them computes them (§2.3), and the set memberships that moves follow in the same append, each caused by this event (§2.5); a field computed by a function with a backing keeps what its backing answered until its call answers. |

The schema hash covers shape only (`docs/decisions/007-schema-hash-covers-shape.md`).
It is the SHA-256, as 64 lower-case hex digits, of the canonical bytes of
this object:

```
{
  "key":       [field names, in declared order; of a view, its `group_by`'s names],
  "fields":    [{ "name", "type", "required" }, ...],
  "relations": [{ "name", "target", "cardinality", "fields": [...] }, ...],
  "view":      { "source", "where", "group_by", "measures": [{ "name", "expr" }] }
}
```

- A field is exactly `{ "name", "type", "required" }`, and `authority`
  on a field of `authority: writer` alone (below). `type` is the
  field's whole `FieldType` object: `kind`, and `value_type`, `target`
  and `dimensions` only where the declaration sets them (absent, never
  `null`). `required` is always written, `false` when the declaration
  leaves it out. A field's `initial` is not hashed: it acts once, when a
  record is made, and changes neither how a stored record is stored nor
  how it is validated, so declaring or changing one leaves the hash as it
  was (`docs/decisions/050-a-field-declares-its-initial-value.md`).
  A field of `authority: writer` has a fourth member,
  `"authority": "writer"`: what it holds is the store's, so a type that
  comes to have one is migrated. No other field writes its authority, so
  every other type's hash is the one it had
  (`docs/decisions/084-a-field-holds-the-writer-that-made-its-record.md`).
  Nor is `erasable`: it says how a source's values are
  kept in the log (§1.4), not what a record holds. It is refused on a key
  field, on a field that names a record, on a field only authors or the
  fold write and on a relation's field, and a field that was erasable is
  never declared without it (`docs/decisions/058-a-source-may-be-forgotten.md`).
  Nor is `state_move`: it says whose a value a verb wrote is when a
  source's records are taken back, not what a record holds. It is
  refused on a key field, on a field of a view, on a field a source
  writes or that is derived, and on a field that is not a type's own
  (`docs/decisions/114-a-field-may-belong-to-a-state-move.md`).
  Nor is `stamp`: it says a field names which hand or plane wrote a
  record, so no write of it makes an owner when a source's records are
  taken back. It is refused on a key field, on a field of a view, on a
  derived field, and on a field that is not a type's own
  (`docs/decisions/121-a-stamp-makes-no-owner.md`).
- A relation is exactly `{ "name", "target", "cardinality", "fields" }`.
  `cardinality` is always written, `many_to_one` when the declaration
  leaves it out; `fields` is `[]` when the relation has none.
- `fields` and `relations` are sorted by name; a relation's own
  `fields` likewise. Every declared name is an ASCII identifier (a type
  name: identifiers joined by `.`), and on ASCII the order by code point
  and the order by UTF-16 code unit that §1.2 uses for members are the
  same order, so there is one sort in the whole format.
  `key` keeps its declared order, a view's that of its `group_by`,
  because the order of key fields is part of the key.
- `view` is `{ "source", "where", "group_by", "measures" }` with every
  member present: `where` is `null` when absent, `group_by` is `[]` when
  empty. `group_by` and `measures` keep their declared order: a measure
  may read the measures before it, so their order is meaning. A view's
  group is a field name or one term, `{ "name", "expr" }`, a
  `date_bucket` over a source field whose `name` is a field of the view
  (lakelands#1636). The term is written as that object with `expr` in
  its typed form (Appendix B), and the view's `key` holds its `name`. A
  view grouped by field names alone writes `group_by` as the list of
  those names, so its hash is the one it had before a group could hold a
  term. A view
  that declares parameters has a fifth member, `params`, the list of
  `{ "name", "kind" }` in declared order; a view without them has no
  `params` member, so its hash is the one it had before views could take
  parameters. A view that merges sources has a member `merge` likewise,
  the list of `{ "source", "where", "group_by", "measures" }` in declared
  order, each in the form of the view's own members; a view without one
  has no `merge` member.
- All four members are always present: an empty `key`, `fields` or
  `relations` is written `[]`, and a type that is not a view has
  `"view": null`.
- Every `Condition` inside `view` is hashed in its **typed** form
  (Appendix B): text is parsed first, so the same view written as text
  or as a typed expression hashes the same. The typed form keeps what the
  text says, not what it means: `1.50` and `1.5` are different literals,
  and `a and (b and c)` is not `a and b and c`.
- Excluded, because they do not change how a record is stored or
  validated: descriptions, labels, `sensitive`, `searchable`, field
  `authority` but `writer` (above) and `admits`, `derived`, `computed_at`, `depends_on`, `on_input_change`, a relation's
  `authority`, `via`, `member`, `inverse` and description, `valid_from` /
  `valid_to`, `language`, and `field_meta`. A relation's own `fields`
  are shape, above; so is its link type's, which has a schema hash of
  its own.

### 2.3 Records

| Kind | Payload | Fold |
|---|---|---|
| `record_upserted` | `type`, `key`, `version`, `patch`, `made` | An authored write. Its `patch` may carry a field of `authority: verb` too, written by a verb's call or by an aging rule (lakelands#1130). `patch` is sparse: each member sets a field, `null` clears it, an absent field is unchanged (`docs/decisions/012-writes-touch-only-their-fields.md`). `made` is described below the table. |
| `record_ingested` | `type`, `key`, `version`, `patch`, `made` | A write from a source; `source` is set in the envelope. Only `source` and `shared` fields may appear in the patch, and an `authored` field whose `admits` names the event's `source` (`docs/decisions/069-an-authored-field-may-admit-a-named-source.md`). `made` as on `record_upserted`. |
| `record_retired` | `type`, `key`, `version` | The record is retired: invisible to reads at or after this position, its history kept. A verb whose `effect` is `retire` writes it, caused by its `verb_called` and carrying the verb as its `procedure` (lakelands#1148). The same append closes its pending `compute`s (see `write_proposed`). |
| `values_removed` | `source`, `selection` (`{"written_before": <time>}`, `{"delivery": <id>}`, `{"seen_before": <time>}` or `{"deliveries": [<id>, …]}`, its ids in order, each once; these four and no other: a `record` or a `quarantined` selection is refused as damage where it is read, by a reader and by a rebuild alike, and is never folded as selecting nothing), `before` (for a `written_before`, the first position it does not reach), `keys` (the versions of the source's key it destroys, oldest first; absent where none), `apart` (the source's keys of deliveries sealed apart it destroys, in id order; absent where none) | The host took back part of the source (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`): each non-null member of the patch of a `record_ingested` of the source before this position that the selection names (below `before`, of that `delivery` or of any of the `deliveries`, or stating a `seen_at` before that time), a key field and a reference field excepted, folds as erased, as at `source_forgotten`. A value sealed under a version `keys` names, or a key `apart` names, which the key store no longer gives, folds as erased, not as a lost key, and an output sealed under one records nothing. The `record_retired` of each record the source made left holding nothing of another hand follows in the same append. |
| `values_erased` | `selection` (`{"record": {"type": <type>, "key": <key>}}`, with `"field": <field>` beside them for one field of it, or `{"quarantined": <id>}`, and no other), `keys` (the versions of the record's key it destroys, oldest first; absent where none), `apart` (the apart keys it destroys, in id order; absent where none; the source of each is the source of a selected write that names it in its `sealed.apart`, or the quarantined row's) | The host erased values of one record, one field or one quarantined row (`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`). A `record` selection selects every `record_upserted` and `record_ingested` of the record before this position, of every hand, following its key back through every `migrated` that re-keyed it, and ending where another record had taken a key it held. Each non-null member of the patch of every selected write, and every cell of every version of a quarantined id, folds as erased at its own position, `as_of` included; a key field, a reference field and an `initial` excepted. A value sealed under a version `keys` names, or under a key `apart` names, which the key store no longer gives, folds as erased, not as a lost key. A record left holding no value stays live, its provenance kept with `erased: true`. Derived values, sets and triggers over an erased value are recomputed or waited as for `values_removed`. Written by the host through the store facade, or by `system:lakelands` after a `quarantine_closed` in the same append where the lake's `erase_on_close` is set; where the id is open, its `quarantine_closed` with `why: removed` follows it in the same append. |
| `values_thinned` | `type`, `by`, `before`, `keys` (the records this part takes, in order, each once) | One part of a thinning act (`docs/decisions/102-a-thinned-series-keeps-its-roll-ups.md`): the records of the type whose `by` field, of instants or of dates, is certainly before `before`, and whose key the act had not already taken, are taken. The first part begins the act and carries the horizon; a later part carries the same horizon and the keys it takes. The log keeps every event, and a rebuild folds the parts again. The kind landed at S1 of 102 and the engines' two stored tables at S2: `thinned_types (ty, by, before, at, through, gone)`, one row for each act on a type, and `thinned (ty, key, before, at)`, one row for each record an act took, both read at the head in every read. The act's fold, which deletes the records' states and marks their groups stranded, lands at S3 and S5, so a fold of this version records the part and changes nothing else. |
| `keys_left_behind` | `source`, `keys` (the source's key versions the log names and the key store did not give at the act, oldest first), `apart` (its apart keys the log names and the store did not give, in id order; absent where none), `by` (the principal the host named, a `writer` string of kind `human` or `service`) | The host said the source's keys were left behind on purpose (`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`): the source seals on under a new version, and a value under a listed key reads as left behind, not erased. Format 29. Written by the host's act `keys_left_behind`, one event per listed source, `origin: system` under `system:lakelands`; `by` is in the payload, not the envelope. A fold keeps the listed keys as left behind: the source's next seal takes a new version, and a value one of them sealed that the key store does not give folds as no value whose provenance says `left_behind`. The projection's list of the versions the source sealed under (`sys:sealed`) marks each listed version with a fifth member, `true`. |
| `source_forgotten` | `source`, `keys` (the versions of its key, a list), `act` (the position of the act's first event) | The host forgot the source (`docs/decisions/058-a-source-may-be-forgotten.md`): its keys are destroyed, and every value it sealed, before this position and after, folds as erased: the field holds no value, and its provenance is kept with `erased: true`; an `output_recorded` it sealed records nothing, and one that names it by `output_at` fills nothing. Every `source_forgotten` names its act by its first position, and the act's `act_whole` names the same, so an act a crash left between its turns reads as itself even when another act begins and ends before it is taken up again. A sealed value whose key the key store does not give, where no `source_forgotten` of its source is in the log, is not erased: the fold fails closed. The `record_retired` of each record the source made and alone brought follows in the same append. |
| `record_restricted` | `type`, `key`, `version`, `reason` | The record is withheld from principals without the `restricted` grant (a retention hold); `reason` is the host's. Written by the host through the store facade, never by a caller's door. |
| `record_unrestricted` | `type`, `key`, `version` | The hold is lifted. |
| `record_quarantined` | `type`, `key` (as sent, in plaintext: no type is declared with a key that is, or is computed from, an `erasable` field, and an older log may hold one that is; 058, extended), `id` (`{ "source", "delivery", "index" }`), `version` (from 1), `cells`, `sealed`, `seen_at`, `upstream`, `refusal` | A record of an ingest that asked `quarantine_refused` was refused by a rule of the record and kept, and the stream went on (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`). The envelope names the `source` and its record's `delivery` in that call, which is the id's only for its first version, and the caller as `writer`; `cells` are the members as sent, each in its canonical form and never coerced to its field, those `sealed` names left out (§1.4); `refusal` is the error its writer would have been answered, in its wire form, and of a type with an `erasable` field that error without the values it may name: a case that says more than declared names, or than a key known not to come from an erasable field, then keeps its `code`, the declared places in its `at` and a `message` that repeats none (085, extended; an older log may hold it whole). Each is one version of its id, which opens again where it was closed. No record is written: no read, set or trigger sees it. It may be a record the host refused before any ingest, kept through its own door: its `refusal` is then a `declined` of case `refused_by_host`, naming the host's cause and sentence. Where the type has an `erasable` field the sentence is not kept, and the cause only if the type names it in `refusal_causes` (lakelands#2384). Its `id` may name the host's run in place of the delivery and the record's line in place of its place (lakelands#1596). Neither changes the event's form, so a reader reads it as any other. The fold keeps the last version of each id; `source_forgotten` erases every sealed cell, and a `values_removed` erases those of the versions it selects as it selects a `record_ingested`. |
| `quarantine_closed` | `id`, `type`, `key` (as its `record_quarantined` has it), `why` (`resubmitted`, `landed`, `dismissed`, `forgotten`, `removed` or `purged`) | A quarantined record closed, in the same append as what closed it (085): its resubmission written or a duplicate, under the resubmission's envelope; a `record_upserted` or `record_ingested` of a caller's write door at its type and key, `system:lakelands`'s; a dismiss, under the dismisser as `writer`, origin `authored`, its `source` set; a `source_forgotten`, a `values_removed` that selects its last version, a `values_erased` of its id, or a purge of its source or of its type of that source, `system:lakelands`'s. The fold keeps its id, last version, close and why, and drops its cells. |
| `source_purged` | `source`, `type` (optional) | A purge of `source`, or of `source` from `type`, began (`docs/decisions/039-a-source-is-retracted-as-one.md`, 099): the act's first event, written by `system:lakelands`, its retirements following and its `act_whole` closing it. The fold keeps it, keyed by its position, in the list `sys:purged` with whether the act is whole, so a writer's open tells an act a crash stopped from a purge that took less. |
| `act_whole` | `act` (a position) | The act that began at `act` is whole: appended last of its appends, so a reader of the log alone tells one whole from one a writer stopped between its parts. The fold marks the act's entry in `sys:purged` whole. |

**`made`** is `true` where the write found no live record
under the key, and is left out otherwise; `false` is never written. A
record's `version` counts through a retirement (made 1, changed 2,
retired 3, made again 4), so the two members together tell what
happened without a read:

| `made` | `version` | The write |
|---|---|---|
| `true` | 1 | made the record for the first time |
| `true` | above 1 | made it again after its retirement |
| left out | any | changed a live record |

The writer says it once, where the event is made, of what it then holds,
its own earlier events of the same append included: of two records of
one ingest that name one key, the first carries it. An accepted
proposal's write is judged when it is accepted. A key that a re-key
moved away is no record (§2.3), so a write at it carries `made` with
`version` 1. Nothing reads the member back: the fold, a rebuild, an
import and a mirror carry the event as it is.

No record event, and no `object_set_changed`, names a view, whose
records are computed, or a name that begins `sys:kept.`, under which the
store keeps a view's records
(`docs/decisions/049-a-view-the-fold-keeps.md`); no `declared` declares a
type of that form. No door writes one, and a log that holds one is not
folded past it.

`version` is the record's version after the event: 1 for the first event
that writes a key, one more for every later event that changes it. A
retired key that is written again continues its count.

**The key.** `key` is a string, the same for every event of one record
until a migration re-keys it.
For a type that declares key fields, it is made from their values in
declared order: each value in its §5 JSON form as a string (`text` and
`reference` as they are, `decimal` as its digits, `number` in the number
form of §1.2, `boolean` as `true` or `false`, `date_time` in the one
form of §1.3, `date` as `YYYY-MM-DD`), with `%` written `%25` and `:` written `%3A` inside it,
and the components joined by `:`. A key field is of one of those kinds.
The key of a `ledger_entry` keyed by `account` `DE:01` and `booked`
`2026-09-24T00:00:00.000000Z` is
`DE%3A01:2026-09-24T00%3A00%3A00.000000Z`. A writer may give the key,
the key fields, or both; when both are given they must agree, or the
write is refused. A type with no key fields takes the writer's key as it
is. No key holds `0x00` (§3).

For a type that declares key fields, the key may end in one more
component, `#<n>`: the n-th record with those key field values. `n` is a
decimal integer of at least 2 with no leading zero. Since a `:` inside a
component is written `%3A`, a key of one component more than the type has
key fields reads one way. `K-102:2026-10-02:1200` and
`K-102:2026-10-02:1200:#2` are two records with the same key fields. A key
agrees with its key fields where its first components are the fields' and
either nothing follows or one such component does; `#1`, `#0`, `#02`,
`#x`, two such components, and any other further component are refused. A
writer that gives the key fields alone gets the key without one, and a
record created by a key with one takes its key fields from the components
before it. A link type's key takes none. A type with no key fields takes a
key that ends so as it takes any other.

**Re-keying.** A `migrated` event whose `rekeyed` lists
`{ "type", "from", "to" }` moves each listed record: from that event's
position on, the record is at `to`, with its fields, its `version` and
its per-field provenance unchanged, and `from` is **ended**: a read at or
after the position does not find it, a read before it does, and a later
record whose key is the same string is a new record whose first event is
version 1. Every `reference` value, in any record, that names a listed
`from` of its target type names the `to` from that position on. The list
covers every type the migration re-keys: the migrated type, and every
type whose key fields reference a re-keyed type, link types among them;
it is explicit, so a reader applies it without making keys again. A
record's `#<n>` is carried to its new key.

**Link records.** A relation declared with neither `via` nor `derived`
is carried by **link records**: ordinary records of a **link type** the store derives from
the relation, written and read by the record kinds above. No event kind
is added for links (`docs/decisions/035-a-link-is-a-record.md`).

- The link type of relation `r` on type `t` is named `sys.link.t.r`.
  It is declared by the store, as a system declaration in the same
  append as the declaration of `t` that holds the relation, and again
  whenever that declaration changes the relation.
- **A relation renamed by a migration** (`relation_renames`)
  moves its link records, with no event for a link: at the `migrated`
  event the fold takes every record of `sys.link.t.<old>`, retired and
  restricted ones too, to `sys.link.t.<new>` under the same key, with its
  version, its fields, their provenance and its flags; each key of the
  old link type ends at that position, as a re-keyed record's old key
  does, and an object set's membership moves with the record. A read as
  of an earlier position answers the links under the old name. The
  `declared` of the new link type follows the `migrated` in the same
  append, and after it the system's declaration, under the new name, of
  every trigger and verb on the old link type, every object set of it and
  every view that reads it. The old link type stays declared and holds no
  record. A migration that renames a relation carried by link records
  re-keys nothing and changes none of the relation's fields.
- Its key fields are `from` (a `reference` to `t`) and `to` (a
  `reference` to the relation's `target`), both required, so a link's
  key is `<from key>:<to key>` by the key rule above; one relation holds
  one link per pair. Its other fields are the relation's own `fields`,
  with their declared authority; a relation may not name a field of its
  own `from` or `to`.
- Writing a link is a `record_upserted` (or a `record_ingested`, for a
  relation whose `authority` is `source`) of the link type; removing it
  is a `record_retired`. A link written again after its removal
  continues its version, and every field of a link has its provenance
  like any record's.
- The relation's `cardinality` holds over live links: `many_to_one` and
  `one_to_one` allow one live link per `from`, `one_to_many` and
  `one_to_one` one per `to`. A write that would break it is refused as a
  constraint, and nothing is appended.
- A relation keeps its carrier: a declaration that would give a relation
  `via` it did not have, or take its `via` away, is refused, because the
  links would have to move between a field and link records.
- The `sys.` guard refuses a caller's declaration of a link type, and
  the ordinary doors (`upsert`, `retire`) refuse its records as the
  wrong door; links are written through the relation's link doors, by
  a verb declared on the link type, which sets a link's own fields, and
  by ingest for a source relation.

For every field a `record_upserted` or `record_ingested` event sets or
clears, the fold records the field's provenance from the envelope
(`docs/decisions/010-provenance-per-field.md`):

| Per-field meta | From |
|---|---|
| `origin` | `origin` |
| `known_at` | `known_at` |
| `seen_at` | `seen_at` |
| `position` | `position` |
| `writer` | `writer` |
| `on_behalf_of` | `on_behalf_of` |
| `source` | `source` |
| `procedure` | `procedure.name` |
| `procedure_version` | `procedure.version` |
| `upstream` | `upstream` |

In the same event, the fold recomputes derived fields and applies
`on_input_change: clear` to every field one of whose `depends_on` inputs
the event changed; a field the fold writes carries `origin: derived` and
the event's other provenance, but for a field a function computes, whose
`procedure` and `procedure_version` are that function's name and version. Nothing about this is written to the log:
the rules are deterministic, so a replay reproduces them. A derived
field that calls `seen_at(f)` or `known_at(f)` reads the provenance the
event leaves on `f`: the event's own where the event writes `f` or the
fold computes, clears or settles it in this event, which it does before
it computes the field that reads it; and else what `f` had. A type with
`field_meta: false` reads none. A field that
declares `computed_at: read` is not computed by the fold
and holds no value: every read computes it from the record as stored,
with its own clock (`docs/decisions/052-a-field-may-be-computed-at-the-read.md`).

What an expression computes is judged as what is written is. A derived
field whose number would be written as an integer beyond ±(2^53 − 1)
(§1.2) holds no value, as one whose date-time would leave the years of
§1.3 does, and a verb that sets such a value is refused on the field it
sets. A migration's conversion follows: text digits beyond that range
become no number, and its preflight reports them as not convertible.
This is the rule of this log format: a derived and a converted number is
computed by it, and the fold replays a migration by it, so a reader
that folds a log computes what its writer did. Where a migration the
fold replays holds a stored value this rule does not convert, the event
is damaged at its position: the lake neither opens for writing nor
rebuilds, while `verify`, which reads the chain and not the fold, finds
the log whole.

Before it computes them, on an event that makes a record (no live record
stood under the key before it: never written, or retired), the fold
fills each field whose declaration in force declares `initial` and that
holds no value after the patch with that value. It does not count the
filled field as one the event changed: at a make every derived field is
computed anyway, and no field holds a value an input change could clear,
so nothing would read that count. The filled field's provenance is `origin: initial` with
the event's `known_at`, `position` and `writer`, and no `seen_at`,
`source`, `procedure`, `procedure_version` or `upstream`. A re-key does not fill. The
patch stays as written, so a reader that folds the raw feed fills the
same fields itself
(`docs/decisions/050-a-field-declares-its-initial-value.md`).

At the same make, the fold fills each field of
`authority: writer` with the event's `writer`, whatever the patch holds
(no door lets a patch carry one). Its provenance is `origin: system`
with the event's `known_at` and `position`, the writer it holds as
`writer`, and no `seen_at`, `source`, `procedure`, `procedure_version`
or `upstream`. A later write keeps it, and a re-key moves it with its
record (`docs/decisions/084-a-field-holds-the-writer-that-made-its-record.md`).

### 2.4 Verbs and proposals

| Kind | Payload | Fold |
|---|---|---|
| `verb_called` | `verb`, `key`, `payload` | A verb ran. Its writes follow as `record_upserted` events with `cause` set to this position and `procedure` naming the verb. A verb declared on its type (`scope: type`) is called with no record, and `key` is left out. |
| `write_proposed` | `proposal`, `write`, `why`, `pinned` | A write was recorded as a proposal instead of being applied (`docs/decisions/013-verbs-run-by-declared-risk.md`). `write.write` is `upsert`, `retire` or `call`, with that write's arguments; or `declare`, a set of declarations and the `plan` they were proposed with (`docs/decisions/062-a-change-plans-before-it-acts.md`), or `migrate`, a migration with its preflight's report, or `migrate_value_type`, a value type's new declaration with its preflight's report (Appendix A) and the values it renames; or `compute`, one record's call of a function above `low` risk (its record, field, function and the call's digest on its record; the inputs are the record's, and a listing shows them to a reader who is answered them, since the log holds none a forgotten source could leave readable), or `compute_sweep`, the calls a declaration or `recompute` made due over a type, which the store proposes as the writer of the event that made them due, caused by it, and no caller proposes; or `records`, a change to the records a condition selects with the plan its proposer was shown (`docs/decisions/081-a-change-to-the-records-a-condition-selects-is-planned-before-it-acts.md`); a pending `compute` is closed by a `write_rejected` of the system, caused by the `output_recorded` of its call's digest, by its record's `record_retired`, or by the `migrated` that moved its record to another key, with nothing owed (`docs/decisions/064-an-outside-call-runs-by-its-declared-risk.md`). `pinned: true` where the proposer's grant admits only some records of the type the write reaches: its accept is refused once the record at the key has an event after this position or the type was declared or migrated since (`docs/decisions/051-a-grant-may-admit-only-some-records.md`); absent when false. |
| `write_accepted` | `proposal` | The proposal was accepted. Its write follows in the same append, with `cause` set to this position and the proposer as `writer`: for `declare` the `declared` events, for `migrate` the `migrated` event, for `migrate_value_type` the `declared` of the value type, or, when it renames values, the `value_type_migrated` event and what follows it (the link types the store derives, and the types it declares again for their `initial`, keep `system:lakelands` as writer). |
| `write_rejected` | `proposal`, `reason` | The proposal was rejected; nothing else is written, but for a `compute` whose call its record no longer makes, which the same append records as rejected under its digest, and for a `compute` the system closes (§2.5). |

### 2.5 Reactions and recorded outputs

| Kind | Payload | Fold |
|---|---|---|
| `trigger_fired` | `trigger`, `type`, `key`, `change` (`upserted`, `ingested`, `retired`, `forgotten`, `purged` or `recomputed`) and `created` (boolean) | A write made a trigger's condition hold. Appended in the same append as that write, with `cause` naming it. `change` is the kind of that write: an authored write, an ingest, a retirement, the retirement of a record a forgotten or a purged source brought in, or a field filled from a recorded output; `created` whether it found no live record under the fired record's key, false for a record across an edge (lakelands#1217). The durable fact that something is due; acting on it is the host's (`docs/decisions/004-the-change-feed-is-the-log.md`). |
| `trigger_dropped` | `trigger`, `type`, `key`, `depth`, `max_depth`, `bound` (`trigger` or `lake`) | A write made a trigger's condition hold at a `depth` at or above the trigger's `max_depth` or the lake's `max_reactive_depth`, so a reaction to it could write nothing: appended in place of `trigger_fired`, in the same append and with the same `cause`. `max_depth` is the bound that applied, the lower of the two, and `bound` says whose it is (`docs/decisions/021-the-write-context-belongs-to-the-host.md`). Format 17 adds it. |
| `object_set_changed` | `set`, `type`, `key`, `joined` (boolean) | A write moved a record into (`true`) or out of (`false`) an object set, in the write's append and caused by it; or a set's declaration did, in the declaration's append and caused by its `declared` (lakelands#453); or a migration did, in its append and caused by its `migrated` (lakelands#457), for a record of the migrated type, as converted and computed again (lakelands#1070), of one of its link types, or of another type whose reference to a moved key it rewrites (lakelands#465, lakelands#466); or a value type's migration did, in its append and caused by its `value_type_migrated`, for a record whose renamed values, and what is computed from them, move it (lakelands#553). |
| `output_recorded` | `seam`, `input` (digest), `output` or `output_at` (a position), `field` (optional `[type, key, field]`) | The output of a seam the store called: a function backing, an embedding backend, a verb executor. A replay reads this output instead of calling the seam (`docs/decisions/002-determinism-is-the-boundary.md`). With `output_at` it names an output the log already holds and fills `field` from it (below). |

`seam` names the seam and what was called in it: `function:<backing
kind>:<function>`, `embed:<model>` or `verb:<executor>:<verb>`. `input`
is the SHA-256 of the canonical bytes of everything the seam received
except the lake (which the event already names): for a function,
`{ "function", "inputs", "config" }`; for an embedding, `{ "texts" }`;
for a verb, `{ "verb", "record", "payload", "position" }`, `record`
null for a verb called on its type. A call that reads a source's
erasable values, directly or through the fields they are derived into,
is digested by HMAC under that source's key instead, and its output is
sealed (§1.4). A call of a function above `low` risk is its record's:
its `input` is the SHA-256 of the canonical bytes of `{ "call",
"record": [type, key], "made" }`, where `call` is the digest above and
`made` the position of the `record_upserted` or `record_ingested` that
made the record, the last at its key with `made: true`, which a record
a migration moves to another key, or a link to another link type, keeps
(`docs/decisions/064-an-outside-call-runs-by-its-declared-risk.md`); a
replay of such a call reads its record's output, and, for a record whose
value stands on it, one recorded under `call` alone. Two calls with
the same `seam` and `input` are the same call, and a replay reads the
recorded output for it.

A seam that begins `sys:` is the store's own: the store keeps a kept
view's state, the lake's renames and the key apart of each source and
delivery sealed apart (`sys:apart`, folded from `record_ingested` and
`record_quarantined`, 126; a key `values_removed` or `values_erased`
destroys leaves its row, and the next call takes a new key) under such
names in its projection, never in the log. No `output_recorded` names one, and a log that holds
one is not folded past it.

A function's `inputs` hold every input the function declares, by name,
with the record's value of the field of that name, `null` where the
record holds none; `config` is the function's declared configuration,
`null` when it has none. For example, the call

```json
{"function":"geocode","inputs":{"address":"Hauptstraße 1","country":null},"config":{"url":"https://geo.example/lookup"}}
```

has the canonical bytes

```text
{"config":{"url":"https://geo.example/lookup"},"function":"geocode","inputs":{"address":"Hauptstraße 1","country":null}}
```

and `input` is
`a4702edebf8e4f34b65be7b55b963f930ac4e6f13d0b9a8773ca942814bc77aa`.

An embedding's `texts` hold one text: the `from` fields' values in
declared order, joined with one blank line, empty ones left out. The
store may send several texts in one request, but each vector is recorded
on its own, with the digest of its own one-text call; how calls were
batched never reaches the log. For example, `title` "Harbour crane", an
empty `subtitle` and `summary` "A crane on the quay." make the call with
the canonical bytes

```text
{"texts":["Harbour crane\n\nA crane on the quay."]}
```

and `input` is
`6ff3bba9eed9f7899ca52fb42794fb32c315850b3bc9470dab44481773826ed0`.

A seam that failed is recorded with the output `{"error": "<why>"}`,
an object whose one member is `error`, a string, or, from format 30, where
the backend refused the input for good (an invalid input, which asking
again would not change), `{"error": "<why>", "refused": true}`, an
object of exactly those two members. Any other object of two or more
members is an output, not a failure. A reader of an event of format 29 or
earlier refuses an output of the second form as damage (`member_since`,
naming `refused`). A forced re-declare does not ask the backend again
for an input whose recorded output is the second form under the same input
digest; a failure of the first form is asked again; a verb's executor that
failed is recorded as its error's wire form, `error`, `reason` where it
is a refusal, and `message` (lakelands#812). It is recorded in the
one-member form, its sentence, where that wire form holds an integer
beyond ±(2^53 − 1) (§1.2) or cannot be written, so an error is always
recorded; a kept lake also holds the one-member form for the failures
recorded before. A replay reads it like
any other output: the call is not made again. A request that carried
several texts and failed records a failure for each of them. An output
that holds an integer beyond ±(2^53 − 1) is recorded as such a failure,
naming the number: the log writes no such integer (§1.2).

The log may hold two outputs for one `seam` + `input`: a settle forced
by a declaration calls again for an input whose recorded output is a
failure (`docs/decisions/022-functions-are-declarations.md`, extended).
The later output holds. The fold, and a projection's recorded outputs,
answer the latest output recorded for a call from its position on, and
the earlier one before it.

A call's output is in the log once per answer. Where an output the lake
holds fills a field again (two records whose texts are the same, a
record whose fields return to a text embedded before), the event names
it by `output_at`, the position of the `output_recorded` that carries
it, and carries no `output`:

```json
{"kind":"output_recorded","seam":"embed:m","input":"6ff3…","output_at":1234,"field":["doc","d000042","near"]}
```

`output_at` names the call's latest output at this event's position:
the same `seam` and `input`, an event that carries `output`. The fold
fills `field` from that output and records no output of its own, so the
projection's recorded outputs are those of the events that carry one.
An event that carries both `output` and `output_at`, or neither, is
refused; so is an `output_at` that names any other position, as a
damaged log, never folded past. A failure, a new answer and a settle's
second output for a call carry `output`. A verb's output fills no
field, and is carried.

The event at `output_at` is the fill of another record's field, or of
the same record before. A reader that resolves it reads the log, and
every reader of the log reads it whole: the feed is the log as it is,
and opens over a network door only to a principal that reads every
record (`docs/decisions/037-the-feed-over-a-network-door.md`), and an
export holds every event (`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`).
So a consumer that may read the fill may read the event it names. The
log is append-only, purge removes no event and a sealed segment never
changes, so the event at `output_at` is there as long as the reference
is (`docs/decisions/053-a-recorded-output-is-recorded-once.md`).

`output` is written in the JSON form of §5. When `field` names the field
the output fills, it is that field's kind's form: an embedding is a
`vector`. From format 31 the `output` of an embedding is a string, the
base64 (§5) of the vector's elements as little-endian 32-bit floats in
their order; in a format before 31 it is an array of numbers, like a
vector a caller writes in a patch, and a reader refuses the string on
such an event as damage (`member_since`, naming `output`). A record's
`vector` field is an array of numbers in every format. Otherwise
`output` is the JSON value the seam returned, under the number rule of
§1.2.

### 2.6 Checkpoints

| Kind | Payload | Fold |
|---|---|---|
| `checkpoint` | `through` (integer), `hash`, `segments` | Written as the first event of a new segment (§4.2). `through` is the last position of the segment just sealed, so the checkpoint's own position is `through + 1`; `hash` is the hash of the event at `through`, so it equals the checkpoint's `prev`. `segments` lists every sealed segment so far, the one just sealed included, oldest first, each `{ "first", "last", "digest" }`. |

## 3. Event identifiers

An event's `id` is 32 lower-case hex digits: the first 16 bytes of a
SHA-256 digest (the first 32 digits of its lower-case hex form), or,
for an event of neither kind below, any 16 bytes the writer has not
used in the lake before.

Every string in a preimage below is its UTF-8 bytes, and `‖` joins
bytes with nothing between them but the `0x00` shown. Declared names are
ASCII identifiers and hold no `0x00`; a source id, a record key, a
writer or an idempotency key containing `0x00` is refused when written.
So the separators are unambiguous.

- **Ingest** is content-addressed: `SHA-256("lakelands:ingest:v1" ‖ 0x00
  ‖ source ‖ 0x00 ‖ type ‖ 0x00 ‖ key ‖ 0x00 ‖ version_before ‖ 0x00 ‖
  canonical(patch))`. `version_before` is the record's `version` before
  the event, in decimal digits: `0` for a key not yet written, otherwise
  the event's own `version` minus one. The envelope's `delivery` is not
  part of it: the same record delivered again under another delivery is
  a duplicate, and stays with the delivery that first wrote it.
  `patch` is the patch exactly as the event stores it: the store has
  already checked that every field in it is a `source` or `shared` field,
  or an `authored` one that admits the source (a record
  carrying any other field is refused whole, never trimmed, per
  `docs/decisions/012-writes-touch-only-their-fields.md`) and has
  normalised every `date_time` value to the one form of §1.3. The
  envelope's `seen_at`, `upstream`, `writer` and `on_behalf_of` are not in the preimage: a record
  delivered twice by the same source with the same values against the
  same state of the record has the same id whoever relayed it and
  whenever the source captured it, and the second delivery appends
  nothing. At-least-once delivery is safe without any caller keeping
  exactly-once state. Because `version_before` is in the preimage, a
  genuine return to earlier values (A, then B, then A again) meets a
  different state and is a new event, never mistaken for a redelivery.
  An ingest whose values are sealed in
  one box (§1.4) is `SHA-256("lakelands:ingest:v2" ‖ 0x00 ‖ source ‖
  0x00 ‖ type ‖ 0x00 ‖ key ‖ 0x00 ‖ version_before ‖ 0x00 ‖
  canonical(patch) ‖ 0x00 ‖ box)`, `box` the string `sealed.box` holds;
  canonical JSON writes a `0x00` in a string as `\u0000`, so the
  separator is unambiguous here too. Every other ingest keeps `v1`. The
  same values against the same state seal to the same box, so a
  redelivery is still a duplicate.
- **A quarantined record** is content-addressed too:
  `SHA-256("lakelands:quarantined:v1" ‖ 0x00 ‖ source ‖ 0x00 ‖ delivery
  ‖ 0x00 ‖ index ‖ 0x00 ‖ version_before ‖ 0x00 ‖ canonical(cells) ‖
  0x00 ‖ box ‖ 0x00 ‖ canonical(refusal))`, where `source`, `delivery`
  and `index` are its id's, `index` and `version_before` in decimal
  digits, `cells` as the event stores them, `box` the string
  `sealed.box` holds or empty, and `refusal` its wire form,
  as the event stores it. The
  envelope's `delivery` is not part of it: a record refused again with
  the same cells and the same refusal against the same version is a
  duplicate, appends nothing, and is counted so, whether its id is open
  or closed.
- **An authored write with an idempotency key**: `SHA-256("lakelands:authored:v1"
  ‖ 0x00 ‖ writer ‖ 0x00 ‖ idempotency_key)`, where `writer` is the
  envelope's `<kind>:<id>` string. Type and key are left out on purpose:
  one idempotency key from one principal is one write in the whole lake,
  whatever it wrote. A retry answers the first write's outcome and
  appends nothing. This covers every door that takes a key: `upsert` and
  `retire` (the `record_*` event takes the id), `call` (the
  `verb_called` event takes it) and `propose` (the `write_proposed`
  event takes it).
- **An aging transition** (`docs/decisions/036-aging-runs-by-date-once.md`):
  `SHA-256("lakelands:aging:v1" ‖ 0x00 ‖ rule ‖ 0x00 ‖ type ‖ 0x00 ‖ key
  ‖ 0x00 ‖ date)`, where `rule` is the aging rule's name, `type` and
  `key` the record it moves, and `date` the day aged, in the one form of
  §1.3 at midnight. Such an event is a `record_upserted` whose
  `procedure.name` is `aging:<rule>`, so a reader recognises it. The
  store appends nothing for a transition whose id is already in the
  lake: aging a date twice writes it once.
- **A verb's recorded answer**: `SHA-256("lakelands:output:v1" ‖ 0x00 ‖
  lake ‖ 0x00 ‖ position)`, where `position` is that of the event that
  made the verb due (its `verb_called`, or the `write_accepted` of its
  acceptance), in decimal digits. Such an event is the `output_recorded`
  of a verb's executor; a position has one. A retry under the call's key
  finds the answer by this id, however far the log has grown.
- **An acceptance**: `SHA-256("lakelands:accepted:v1" ‖ 0x00 ‖ lake ‖
  0x00 ‖ proposal)`, the `write_accepted` of that proposal; a proposal is
  accepted once, and an accept sent again finds it by this id.
- **Every other event**: any id not used before in the lake. Lakelands'
  store derives it as `SHA-256("lakelands:event:v1" ‖ 0x00 ‖ lake ‖ 0x00
  ‖ position)`, the position in decimal digits: a position is used once
  in a lake, so the id is unique without a source of randomness. A
  reader never recomputes these ids; it only requires them unique.

The aging, answer and acceptance ids add no kind, member or encoding. A
reader that does not recompute them still reads the event. In a lake written before them, a verb's answers and the
acceptances stand under positional ids: a retry there finds no answer and
is refused as `unanswered`, and an accept sent again is `decided`;
nothing runs twice.

The events a store appends as consequences of one write (a verb's
writes, a fired trigger, an accepted proposal's write) take positional
ids; they are never delivered twice, because their cause is not.

**An ingest that changes nothing appends nothing.** Before its id
matters, the store compares an ingest patch with the record as the fold
holds it: a patch whose every field already holds the value it carries
is counted as a duplicate and appends no event, so re-importing an
unchanged file leaves the log as it was. The rule is ingest's alone; an
authored `upsert` that changes nothing is still written as an event.

## 4. Writers, segments and checkpoints

### 4.1 One writer

A lake has one writer at a time (`docs/decisions/008-one-writer-per-lake.md`).
A process becomes the writer by taking the lease: it appends
`lease_taken` with a fencing token greater than every earlier token, and
every event it appends afterwards carries that token in `fence`. An
engine refuses an append that holds an event whose fence is not the
current lease's — except the event at position 0, whose fence is 0 —
whose first position is not the log's next, or whose `prev` is not the
log's last hash. Creating a lake is one append: `lake_created` at
position 0 under fence 0, then the creator's `lease_taken`.

A process that opens a lake read-only never takes the lease and never
appends; any number of them may read while one process writes.

An append is a group of consecutive events written together, all or
none, durably before the writer answers: one write and its consequences,
or one group-commit window of an ingest.

### 4.2 Segments

The log is cut into **segments**, each a run of consecutive events. A
file-based engine keeps each segment as one file of lines (§1.2) and
blocks (§1.5) named
by its first position in 20 decimal digits:
`log/00000000000000000000.jsonl`, `log/00000000000000183211.jsonl`, and
so on. The last segment is **active** and takes appends; the others are
**sealed** and never change. An engine may keep files of its own beside
`log/`, such as an index or its lease; a verifier reads only `log/`. An engine that keeps events elsewhere (a
table, an object store) keeps each line and block of the stored form
(§1.2, §1.5) unchanged, frames included, and can export its segments as
exactly these files. An export
(`docs/decisions/030-a-lake-directory-verifies-without-its-engine.md`)
may write an `export.json` manifest beside `log/`; it is optional, not
part of the format, and never trusted.

**A group's commit line.** A file-based engine may close each append in
the segment with one line of its own after the append's events:
`["c",[…]]`, a JSON array whose first element is the string `"c"`. It
holds no event: a digest, a segment's size and a seal skip every line
that begins `["c",` (§1.2 lines begin `{`), a verifier restores no event
from one and checks it (below), and a copy of the log writes none. What its second element holds is the engine's
(the sqlite engine: the append's index lines), so that one flush of the
segment makes the append durable and the engine can rebuild what it
keeps beside `log/` from the segment alone
(`docs/decisions/132-an-append-flushes-the-disk-once-and-a-clean-open-flushes-nothing.md`).
A segment of format 29 or older has none, and a segment may hold groups
with and without one.

**A verifier checks each commit line.** No hash covers a commit line,
so a verifier checks it against the group it closes. A group is the
lines and blocks after the commit line before it (or the segment's
start), up to this one, and none of them is a frame line on a line of
its own. The commit line is `["c",` followed by its group's index lines
as one compact JSON array (no space, members in the order given) and
`]`. There is one index line per event, `["e", position, fence, offset,
length, id, prev, hash]`:
- `offset` and `length` are its line's (without the line feed), or its
  block's: the block line's offset, and the block line's length + 1 +
  its stored bytes;
- `id` is `""`;
- `prev` is the event's `prev` on the segment's first position and `""`
  elsewhere;
- `hash` is the event's hash on a line's event and on a block's last
  event, and `""` on a block's other events.
An event of a block may instead name its `id` and its `hash`, the form
an engine writes for a block that does not restore as it was handed. A
commit line that does not parse, that names an offset where no line or
block of its group begins, or that holds anything else is refused at
its group's first position. Bytes hidden in a commit line are therefore
refused, not skipped. An export and a backup write none. `committed/`
in the format-33 vectors is the blocks lake with a commit line closing
each append, and `negative/commit-line-tampered/` is the same with one
commit line naming the hash of the event before its own. The
independent verifier (`verify.py`) checks both. Core's `export::verify`
does not check commit lines yet: the check as built holds a whole
group's lines in memory where it must stream (lakelands#2199).

A segment's **digest** is SHA-256 over the canonical bytes of its events
as restored (§1.2, §1.5), in order, each followed by one line feed,
and nothing else; never over a block's stored bytes. A segment that
holds a frame, a block or a derived member has no file of those bytes, and its digest is the same whatever stored form
holds its events. The first segment's
first event is `lake_created`; every later one's is a `checkpoint`.

**A copy of the log writes a form of its own** (083). An export and a backup read the log through the
feed, which answers events, not lines, and names where each append ends.
They write each append of two or more events as its blocks, as the
writer does (§1.5), and every event on a line of its own holds its
`position`; `prev` stands only on a segment's first line. An import
carries the blocks unchanged: it restores the events and appends each
append's blocks as one append, and each event on a line as one of its
own, as any writer does, so its lake holds the writer's form (§1.2) and
its feed names the appends the copy held. A backup that finds its last
file ending inside an append writes that append again from its first
position. A copy holds one append at a time, so what it holds
follows the lake's largest append. Each copy's digests are its log's, and every
checkpoint it holds stays true.

Sealing the active segment ends it at its last event and starts a new one
whose first event is a `checkpoint` (§2.6). The checkpoint repeats the
sealed segment's last hash and lists every sealed segment's range and
digest. A segment is sealed by a `checkpoint` the host asks for, or by
the writer once the active segment passes the size its host set
(`docs/decisions/074-a-segment-is-sealed-by-size.md`); the two are one
seal, and a reader cannot tell them apart. The size is counted as the
segment's events restore, each line's bytes and its line feed and each
block's `raw`, never a block's stored bytes, so a bound sizes the
digest a seal computes (`limits.seal_after_bytes`, 64 MiB unless set).

### 4.3 Verifying

A reader verifies a log by restoring each event from the stored form
(§1.2, §1.5), recomputing its hash and checking its `prev` against the
event before it. A frame that was changed is a break at the first event
it covers, since each of its members is in the bytes of every event it
restores. A block holds no hash of its own events but its last, so a
changed byte inside it is a break at the block, where the hashes it
restores no longer reach its `hash`. A segment's first event line holds its own `position` and
`prev`, so a reader starts a segment from that line. From a
checkpoint, a reader can verify every later segment without the earlier
ones: the checkpoint's `hash` stands in for the chain before it. The
checkpoint's segment list says which earlier segments must exist and
what their events hash to (§4.2); a reader that holds them checks each
digest, and that the listed ranges start at 0 and follow each other with
no gap or overlap.

A missing or altered sealed segment is therefore always detected, at the
first checkpoint that lists it, and reported as a break at that
checkpoint. It is never skipped silently.

A reader also refuses an event that holds a number written as an integer
beyond ±(2^53 − 1), at that event's position (§1.2): its bytes may be
canonical and its hash right for one implementation, and another, which
reads the number as a double, would write other bytes and compute
another hash. `LakeStore::verify`, the verification of an export and an
import refuse it alike.

## 5. Values in payloads

Every storage kind has one JSON form in a patch
(`docs/decisions/011-storage-kind-and-value-type.md`):

| Kind | JSON form |
|---|---|
| `text` | string |
| `number` | number, under the rule of §1.2 |
| `decimal` | string of digits, `-?[0-9]+(\.[0-9]+)?`, as written |
| `boolean` | `true` / `false` |
| `date_time` | string, the one form of §1.3 |
| `date` | string, `YYYY-MM-DD` (§1.3) |
| `bytes` | string, standard base64 (RFC 4648 §4) with padding |
| `json` | any JSON value, under the rule of §1.2 |
| `reference` | string, the target record's key |
| `vector` | array of numbers, exactly as many as the field's `dimensions`, each finite as a 32-bit float |
| `geo` | a GeoJSON geometry object (RFC 7946) |

`null` in a patch clears the field.

A `geo` value may be empty, the same way for every geometry type: empty
`coordinates` are the empty geometry of that type, and a
`GeometryCollection` may hold no `geometries`. Emptiness stops at the
top. A part that is present keeps its type's shape: a position has two
or three numbers, a line string at least two positions, and a ring is
closed, with four positions or more.

Base64 is canonical: the pad bits of the last character before padding
are zero, so one byte string has one spelling. `aGk=` is the only form
of the bytes `hi`; `aGl=` decodes to the same bytes in lenient decoders
and is refused.

A `vector` element is the double its JSON number denotes, written in the
number form of §1.2. A backend that computes in 32-bit floats widens each
element to the double of the same value, never rounding it through a
shorter decimal: `0.1` as a 32-bit float is written
`0.10000000149011612`. So one embedding has one byte form whoever
records it. A vector in a patch or a record is that array of numbers.
The one denser form is the `output` of an embedding from format 31
(§2.5), which reads back as the same doubles.

Every `vector` element is finite as a 32-bit float, the form a search
ranks by; otherwise every search of the field would score the record
`NaN`. A write holding `1e300` is refused, naming the field; a
migration counts a stored value holding it as one that does not
convert; a function's output holding it fills nothing and names the
field in its `error` (§2.5); and a derived value holding it, or any
value its field's type would not take, lands no value. `1e-200` is a value, 0 as a 32-bit
float, and so is a vector of zeros.

## 6. Versioning

**A release writes one format version, and reads that one and the
formats from `OLDEST_LOG_FORMAT` up to it.** Format 23 begins a new
record: 0.23.0 starts with no past behind it, and no format before 23 is
read, kept or converted
(`docs/decisions/098-a-lake-stores-what-it-cannot-derive.md`). Every
event carries the version it was written in as `v`, and
`lake_created.format` says the version the lake was made in, the same as
its own line's. Within a version the format is fixed and described
whole: this document describes the version the release writes.

**This document keeps every format from 23 on.** A release that raises
the number changes it here and says here what becomes of a lake of the
format before; `docs/log-format/vectors/` keeps the vectors of every
format from 23 on, and `docs/log-format/lakes/` the lake a release of
such a format made.

**The version rises by one in a release that changes the format, and
only there.** A new kind, a new member or a changed encoding is a change
of the format, specified here first; a release that makes several takes
one step for all of them, and a release that makes none keeps the number.
Between two releases the format is open: the first change raises the
number, and later ones change the format under it, so a lake written by
a build between two releases may not open in the next.

**A lake in a format the release does not read is refused, older or
newer, and never read in part.** A reader reads a line's `v` before
any other member of it, a frame line's as an event's (§1.2); a line with
no `v` is in format 0. (A verification of an export checks first that
each line is canonical, and `v` next.) Nothing is translated: a lake of
a format the release does not read is not upgraded, and its data comes
in again by a new lake. A lake of a format the release reads but does not write is read as
it stands, each event keeping its `v`, its bytes and its hash, and a
writer's open carries it up: the `lease_taken` it appends is written in
the release's format, as every event after it is
(`LakeStore::upgraded_at_open` names the format it was carried up from,
for that open alone). A reader's open, an export and an import append
nothing and carry nothing up.

- An open of a lake whose three numbers do not contradict each other —
  its first event and its `lake_created` name one format, and its newest
  event is not older than its first — is refused as `log_format` before
  the lake is opened where any of the three names a format the release
  does not read, naming the lake, that format, the formats read and the
  one written. Nothing of the lake is judged, made, folded or appended
  to. The lake is not damaged, and restoring it would not help: it is
  another release's.
- Two ends that contradict each other in a way no release writes are
  damage, refused before the lake is opened, at the event that carries
  the contradiction: a `lake_created` whose format is not its own line's
  `v` (`created_in_another`), and a newest event in a format below its
  first's (`format_falls`), since a release appends only onto a lake
  whose first event it reads, in a format not below it. Nothing of the
  lake is judged, made, folded or appended to; a backup is the remedy.
- Wherever else a stored line is read (a verification of the lake or of
  an export, the feed, a rebuild, an import), one in a format the release
  does not read is refused at its position, naming both numbers
  (`format_other`): the reader of a line judges its `v` first.
- An event in a format below an event's before it, which no writer
  appends, is refused at its position (`format_falls`) where the whole
  log is walked in order: a verification of the lake, and a verification
  of an export, which an import runs before it takes anything. The feed
  and a rebuild read a log the open has judged by its ends and do not
  judge the fall again; a fall between the ends is found by verifying the
  lake. A lake's formats never fall.
- A `lake_created` that says another format than its own line, or one
  the release does not read, is refused where it is read by a flaw of
  its own (`created_in_another`), at whatever position it stands; a
  store writes it at position 0 alone.
- A fence below the one before it is refused by both engines at append
  and at import, and found by `verify` and by the verification of an
  export where it was written below them (`fence_below`, §4).

**Format 24** adds the kind `values_erased` (§2.3) and closes
`values_removed`'s selection to its four forms
(`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`).
Nothing else changes, so an event of format 23 reads as format 24 reads
it: format 23 wrote no `values_erased` and no `values_removed` of a
`record` or a `quarantined` selection. A lake of format 23 is read, and
carried up by a writer's open (lakelands#1824); a lake of a format
before 23 is refused as `log_format`.

**Format 25** adds the `#<n>` component of a key (§2.3, "The key",
lakelands#1872). Nothing else changes, and every key of format 23 or 24
means what it meant, so an event of either reads as format 25 reads it.
Lakes of formats 23 and 24 are read, and carried up to 25 by a writer's
open.

**Format 26** adds `context.asked_through` (§1.1, lakelands#1906). Nothing
else changes, so an event of format 23, 24 or 25 reads as format 26 reads
it, and none may carry the member: a reader refuses it on an event of an
earlier format as damage (`member_since`). Lakes of formats 23 to 25 are
read, and carried up to 26 by a writer's open.

**Format 27** adds the declaration `borrow` (§2.3, `declared`). Nothing
else changes, so an event of format 23 to 26 reads as format 27 reads it,
and none may carry a `borrow`: a reader refuses it on an event of an
earlier format as damage (`kind_since`). Lakes of formats 23 to 26 are
read, and carried up to 27 by a writer's open.

**Format 28** adds a constraint's `over` (§2.2, `declared` and
`migrated`), a set rule
(`docs/decisions/124-a-type-may-declare-a-rule-over-the-records-that-share-a-reference.md`),
and the aggregates in its `holds` (Appendix B). Nothing else changes, so
an event of format 23 to 27 reads as format 28 reads it, and none may
carry an `over`: a reader refuses it on an event of an earlier format as
damage (`member_since`). Lakes of formats 23 to 27 are read, and carried
up to 28 by a writer's open.

**Format 29** adds a constraint's `each` (§2.2, `declared` and `migrated`),
beside `over`: the field whose distinct values divide a set rule's set into
groups, each judged by `holds` on its own
(`docs/decisions/127-a-set-rule-may-be-read-once-per-group-of-its-set.md`).
It also lets a constraint's `holds` step once through a reference onto a
stored field of the `insert_only` type it names
(`docs/decisions/128-a-constraint-may-read-a-stored-field-of-the-insert-only-record-its-reference-names.md`,
Appendix B). Nothing else changes, so an event of format 23 to 28 reads
as format 29 reads it, and none may carry an `each` or a `holds` that
steps: a reader refuses either on an event of an earlier format as
damage (`member_since`, naming `each` or `holds`). Lakes of formats 23
to 28 are read, and carried up to 29 by a writer's open.

Format 29 also adds the kind `keys_left_behind` (§2.3,
`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`);
the host's act writes it, and a fold reads it as the table in §2.3 says. It joins the format with no step of its own. A reader of
format 28 or older refuses it on an event of that format as damage
(`kind_since`, naming `keys_left_behind`).

**Format 30** adds a recorded failure's `refused` (§2.5): the second
member of a failure that a backend reported as permanent, and a group's
commit line in a segment (§4.2), which holds no event. Nothing else
changes, so an event of format 23 to 29 reads as format 30 reads it, and
none may carry a failure with `refused`: a reader refuses it on an event
of an earlier format as damage (`member_since`, naming `refused`). Lakes of
formats 23 to 29 are read, and carried up to 30 by a writer's open.

**Format 31** adds a declared type's `unique` (§2.3), the base64 form of
an embedding's `output` (§2.5), and the `member` of a relation
declaration and of a match pair
(`docs/decisions/134-a-relation-may-be-carried-by-a-member-of-the-objects-in-a-json-array.md`).
Nothing else changes, so an event of format 23 to 30 reads as format 31
reads it, and none may carry any of them: a reader refuses them on an
event of an earlier format as damage (`member_since`, naming `unique`,
`output` or `member`). Lakes of formats 23 to 30 are read, and carried up
to 31 by a writer's open.

**Format 32** adds the functions `add_months` and `end_of` (Appendix B,
`docs/decisions/017-one-expression-grammar.md`). Nothing else changes, so
an event of format 23 to 31 reads as format 32 reads it, and none may
declare an expression that calls either: a reader refuses it on an event
of an earlier format as damage (`member_since`, naming `add_months` or
`end_of`). Lakes of formats 23 to 31 are read, and carried up to 32 by a
writer's open.

**Format 33** adds the withdrawal of a `value_type`, a shared field
(§2.2), and the `type` member `refusal_causes` (Appendix A). Nothing else
changes, so an event of format 23 to 32 reads as format 33 reads it, and
none may carry either, declared or proposed in a `write_proposed`: a
reader refuses it on an event of an earlier format as damage
(`kind_since`, naming `withdrawn value_type`; `member_since`, naming
`refusal_causes`). Lakes of formats 23 to 32 are read, and carried up to
33 by a writer's open.

**There is no downgrade.** A lake a release wrote is not opened by a
release before it: an older release refuses it by the format on its
first line, or, for a lake carried up, on its newest. A backup is the way back.

## Appendix A. Encodings

Every enumerated value in the log is one of the lower-case strings
below; no other spelling is read.

| Where | Values |
|---|---|
| a field type's `kind` (§5) | `text`, `number`, `decimal`, `boolean`, `date_time`, `bytes`, `json`, `reference`, `vector`, `geo`, `date` |
| an event's `origin` | `source`, `authored`, `derived`, `system` |
| a field's provenance `origin` (§2.3) | an event's, and `initial`, which an event's own `origin` never is: a log whose event carries it is refused at that event |
| `context.origin` | `direct`, `reactive`, `scheduled` |
| the kind in `writer` | `human`, `agent`, `service`, `system` |
| a field's `authority` | `authored`, `source`, `shared`, `derived`, `verb`, `writer` |
| a field's `on_input_change` | `keep`, `clear` |
| a field's `computed_at` | `write`, `read` |
| a relation's `cardinality` | `one_to_one`, `one_to_many`, `many_to_one`, `many_to_many` |
| a verb's `risk`, a function's `risk` | `low`, `medium`, `high` |
| a constraint's `at_ingest` (default `refuse`, which is never written) | `refuse`, `admit` |
| a verb's `effect` | `write` (with `set`), `external` (with `executor`), `retire` (with neither) |
| a type's `retired_by` (default `authors`, which is never written) | `authors`, `verbs` |
| a verb's `scope` (default `record`, which is never written) | `record`, `type` |
| `declaration.declare` | `type`, `value_type`, `verb`, `trigger`, `object_set`, `function`, `setting`, `withdraw` |
| a proposal's `write.write` | `upsert`, `retire`, `call`, `compute`, `compute_sweep`, `records` |

A **declaration** is an object whose `declare` names what it declares,
with that declaration's members beside it. Every member not marked
"required" may be absent, and an absent member means its default:

| Declaration | Members (default when absent) |
|---|---|
| `type` | `name` (required), `key` (`[]`), `fields` (`[]`), `relations` (`[]`), `view` (none), `valid_from`, `valid_to`, `language` (none), `field_meta` (`true`), `insert_only` (`false`), `refusal_causes` (`[]`, left out where empty; format 33: the host's cause codes a quarantined record keeps where the type has an erasable field, each of 1 to 64 bytes of `a`–`z`, `0`–`9` and `_` and named once, kept out of the schema hash), `retired_by` (`authors`), `description`, `label` (none), `annotations` (`{}`), `constraints` (`[]`: each `{ "name", "holds" }` required, `description` (none), `at_ingest` (`refuse`), `over` (none; format 28: a reference field of the type, which makes the constraint a set rule, its `holds` read once per record that field names over the live records naming it, and kept out of the schema hash), `each` (none; format 29: a stored field of the type, of a kind with a string form, beside `over`, which divides the set into the groups the `holds` is read over, and kept out of the schema hash)), `unique` (`[]`; format 31: each `{ "name", "fields" }` required, a name of the constraints' name space and the fields whose values together no two live records of the type may hold) |
| a field (in `fields`, a relation's `fields`, a verb's `payload`, a function's `inputs`; an input may leave `type` out, and is bound by a field of any kind) | `name` and `type` (required, but for such an input), `required` (`false`), `authority` (`authored`), `admits` (`[]`: the source ids an `ingest` may write the field under, on a type's own `authored` field alone), `derived` (none), `computed_at` (none), `depends_on` (`[]`), `on_input_change` (`keep`), `initial` (none; on a type's own field alone), `erasable` (`false`; on a type's own field alone), `state_move` (`false`; on a type's own field alone), `stamp` (`false`; on a type's own field alone), `sensitive` (`false`), `searchable` (`false`), `description`, `label` (none), `annotations` (`{}`) |
| a field's `type` | `kind` (required), `value_type`, `target`, `dimensions` (none) |
| a relation | `name` and `target` (required), `cardinality` (`many_to_one`), `authority` (`authored`; who writes its links, when link records carry it), `inverse`, `via` (none), `fields` (`[]`), `description` (none), `annotations` (`{}`), `derived` (none: `{ "match": [ { "from", "to" } ], "where" }`, a field of the owner and one of the target per pair, and `where` (none) a condition over `from.<field>` and `to.<field>`) |
| a `view` | `source` and `measures` (required; each measure `{ "name", "expr" }`), `where` (none), `group_by` (`[]`), `params` (`[]`: each `{ "name", "kind" }`, a kind of `text`, `number`, `decimal`, `boolean`, `date_time` or `date`), `merge` (`[]`: each `{ "source", "where", "group_by", "measures" }`; `source` and `measures` required, `where` none, `group_by` `[]`) |
| `value_type` | `name` and `kind` (required), `constraint` (none), `one_of` (`[]`), `format`, `scale`, `description` (none), `annotations` (`{}`) |
| `verb` | `name`, `on`, `risk` and `effect` (required), `payload` (`[]`), `requires` (none; a `payload.<name>` in it reads the call's payload), `preconditions` (`[]`, which is never written: each `{ "name", "holds" }`, both required, judged after `requires` in order), `description` (none); `effect: write` carries `set`, a list of `{ "field", "value" }`; `effect: external` carries `executor`; `effect: retire` carries neither; `granted` (`false`, which is never written: only a caller whose grants on `on` name the verb calls it) |
| `trigger` | `name` and `on` (required), `when`, `description` (none), `max_depth` (none: an integer at most the lake's `max_reactive_depth`), `when_strict` (`false`: a field or `previous(f)` its `when` reads absent or null fails the guard as a whole), `on_changes` (none: every kind; a list of the kinds of change that fire it, as `trigger_fired`'s `change`) |
| `object_set` | `name`, `of` and `where` (required), `description` (none), `decided_at` (`write`, which is never written; `read`: the set keeps no membership, so no `object_set_changed` names it, and a read's `in_set` evaluates its `where` at the read's clock; a set declared again as `read` ends its members in its `declared`'s append, and one declared again as `write` decides the records there) |
| `function` | `name` and `backing` (required), `inputs` (`[]`), `expr` (none), `config` (`null`), `description` (none), `risk` (`low`) |
| `setting` | `key` and `type` (required; a field's `type`), `unit`, `description`, `group` (none). A host's own key of `sys.setting`; its records of `sys.setting` carry `group` as the store stamps it from this declaration (lakelands#996), and `periods`, absent where it holds none: the values the key holds from dates after its first, `value`, which holds from the start, a list of `{ "from", "value" }` strictly ascending by `from` (lakelands#1549) |
| `withdraw` | `kind` (`type`, `value_type`, `verb`, `trigger`, `object_set`, `function` or `borrow`; `value_type` from format 33) and `name` (required). The declaration in force of that kind and name, taken out of force (lakelands#1219) |

An **annotation map** (`annotations`) is an object from a key
to any JSON value but `null`. A key is two or more ASCII identifiers
joined by `.`, at most 128 bytes, and does not begin with `sys.` or
`lakelands.`; every integer in a value lies within ±(2^53 − 1) (§1.2).
The maps of one declaration hold at most 16 384 canonical bytes
together. An empty map is written as no member at all. A reader never
interprets an annotation: it is carried, hashed into the event like any
member, and left out of the schema hash.

A **condition** (`where`, `derived`, `constraint`, `holds`, `requires`, `when`, a
measure's `expr`, an assignment's `value`, a function's `expr`) is
either a string in the text form or an object in the typed form of
Appendix B.

`migrated.migration` is `{ "to", "renames" }`: `to` is the type's new
declaration, the members of a `type` declaration without `declare`;
`renames` (default `[]`) is a list of `[from, to]` field-name pairs.
`migrated.rekeyed` (default `[]`) is a list of
`{ "type", "from", "to" }` record-key moves (§2.3).

`write_proposed.write` is the proposed write with its arguments:
`upsert` carries `type`, `key`, `patch`; `retire` carries `type`, `key`;
`call` carries `verb`, `key`, `payload`, and leaves
`key` out for a verb called on its type. Each also carries `opts`
(default `{}`), with `expected_version` and `idempotency_key` when given,
and on an `upsert` `by`, the unique constraint that addressed it. A reader
also takes `defer_computed_fields` (a boolean) there: it says how the
caller waits, not what is written, and a proposal no longer records it,
but a log may hold it.
`declare` carries `declarations`, a list of
declarations as `declared` carries one each; `migrate` carries
`migration`, as `migrated` carries it, and `report`, the preflight's
report when it was proposed (`type`, `from_schema_hash`,
`to_schema_hash`, `records_scanned`, `fields`, `dropped`,
`relations`, `carried`, `rekeyed`, `references`, `sample_collisions`,
`lossless`, `report_id`, `restated`, left out when empty: a list of
`{ "field", "member", "was", "to" }`, `field` left out for a member of
the type itself, `added`, left out when empty (format 31): the names of the relations `to` has and the type did not, a renamed one not among them, `filled`, left out when empty: a list of
`{ "field", "records", "sample_keys" }`, the live records that take a
field's `initial`, `breaches`, left out when empty: a list of
`{ "type", "constraint", "records", "sample_keys" }`, and `recomputed`, the number of live records the migration computes
again, 0 where it computes none, and `unlive`, left out when empty: a
list of `{ "field", "records", "sample_keys" }`, per reference field
the live records it would leave naming no live record
(`docs/decisions/062-a-change-plans-before-it-acts.md`), as the
`migrate` door answers it). A report without `recomputed` is read as
`recomputed: 0`, its `report_id` made again over the report so completed
and the last event before the proposal that is neither a `lease_taken`
nor a `checkpoint`.
`migrate_value_type` carries `to`, the value type's new declaration
as `declared` carries one, and `report`, its preflight's report when it was proposed
(`value_type`, `from_version`, `records_scanned`, `fields`, `misfits`,
`first`, left out when empty, `fits`, `report_id`, `breaches`, left
out when empty, as a migration's report holds it, as the
`migrate_value_type` door answers it). A logged report fits, so its
`first` is empty. `migrate_value_type` also carries
`renames`, left out when empty, a list of `[old, new]` text pairs, and
its report the members `conditions` (a list of strings) and
`conditions_unshown` (`true`, or absent), and, in each of `fields`,
`renamed`, a list of `{ "from", "to", "records" }`; each is left out
when empty, so a migration that renames nothing reads as before.
`records` carries `type`, `where`, the condition in
the expression grammar, `to`, `{"set": <patch>}` or `"retire"`, `only`,
left out when empty, the pairs the proposer's `only` holds on the type,
which its accept selects within, `skip_restricted`, `true` where the
proposer held no `restricted` grant, so its accept leaves out the
records the restricted mark holds, absent when false, and `plan`, the
plan its proposer was
shown (`report_id`, `at`, `lossless`, and `records`: `type`,
`selected`, `sample_keys`, and `fields`, a list of
`{ "field", "records" }`, and `refused`, a list of
`{ "refusal", "records", "sample_keys" }`, each left out when empty).
`compute` carries `type`, `key`, `field`, the field its output fills,
`function` and `input`, the call's digest on its record (§2.5). It carries no inputs:
a value sealed under a source's key would stay readable there once the
source is forgotten (058); the record holds them, and a listing shows
them to a reviewer who is answered the record.
`compute_sweep` carries `type`, `function`, `count`, how many calls it
owed when proposed, and `first`, the first of their records' keys in
key order, ten at most. The `write_accepted` of either is followed,
after its append, by the calls it lets be made, each `output_recorded`
caused by the accept; its `write_rejected`, by an `output_recorded` of
`{"error": "rejected: <reason>"}` under each call's digest, caused by
the rejection. A rejection of a `compute` whose call its record no
longer makes appends that `output_recorded` in the same append, its
`field` the proposal's, which it does not fill.
An `output_recorded` for a call also closes every pending `compute` of
its digest: the system appends a `write_rejected` for each, with the
reason "its call's output is recorded", caused by the output, in the
same append; nothing is owed for it. An output recorded under the call
alone, its function `low` again, closes the record's `compute` of the
call on the record's digest the same way. A `record_retired` closes
every pending `compute` of its record, with the reason "its record is
retired", caused by the retirement, in the same append; a `migrated`
that re-keys a record closes every pending `compute` of it the same way,
with the reason "its record moved to another key", caused by the
`migrated`, in the same append.

## Appendix B. Expressions in typed form

Conditions are hashed in the typed form (§2.2), so an implementation
that computes a schema hash from a view written as text parses the text
exactly as below.

**The text form.**

```
expr    := or
or      := and ('or' and)*
and     := not ('and' not)*
not     := 'not' not | cmp
cmp     := sum (cmpop sum | 'in' '(' list ')' | 'is' 'not'? 'null')?
cmpop   := '=' | '!=' | '<' | '<=' | '>' | '>='
sum     := product (('+' | '-') product)*
product := unary (('*' | '/') unary)*
unary   := '-' unary | atom
atom    := literal | path | call | '(' expr ')'
call    := ident '(' list? ')'
list    := expr (',' expr)*
path    := ident ('.' ident)*
literal := number | 'string' | 'true' | 'false' | 'null' | duration
number  := [0-9]+ ('.' [0-9]+)?
duration:= number ('d' | 'h' | 'm' | 's')
```

Keywords (`and`, `or`, `not`, `in`, `is`, `null`, `true`, `false`) are
lower case and are whole identifiers: `android` is a path. An identifier
is ASCII: a letter or `_`, then letters, digits or `_`. White space
(Unicode `White_Space`) may stand between tokens but not inside a path,
a number or a duration. A string is single-quoted, and a quote inside it
is written twice (`'it''s'`); there are no other escapes. A number
directly followed by a letter or `_` is an error, unless that letter is
a duration unit and ends the token (`30d` is a duration, `30days` an
error).

A path's first identifier names a field of the record the expression is
evaluated on, or `payload` in a verb's values; in a derived relation's
`where` it is `from` or `to`, the owner's record or the target's, and
the second a field there. Each later one reads the
member of that name of the value the path has come to; in a verb's
`requires` and set values, a set's `where` and a trigger's `when`, where
that value is a reference, it reads the field of that name on the
record the reference names; and there a
first identifier that names no field but a relation carried by link
records reads the one link the record holds under it, the next
identifier a field of that link, and a first identifier that names a
derived relation onto its target's key reads the one record it matches
(`docs/decisions/055-a-path-steps-through-a-reference.md`). `exists`,
with one argument, a relation's name: whether the path that begins
there reaches a record, in a verb's `requires` and set values, a set's
`where` and a trigger's `when` only.

**The typed form.** Every node is an object with `op`:

| Node | Members |
|---|---|
| `lit` | `value`: a literal, below |
| `path` | `path`: the identifiers, in order |
| `cmp` | `cmp` (`eq`, `ne`, `lt`, `le`, `gt`, `ge` for `=`, `!=`, `<`, `<=`, `>`, `>=`), `lhs`, `rhs` |
| `arith` | `arith` (`add`, `sub`, `mul`, `div`), `lhs`, `rhs` |
| `neg` | `arg` |
| `and`, `or` | `args`: the operands (text always yields two or more) |
| `not` | `arg` |
| `in` | `arg`, `list`: one or more nodes |
| `is_null` | `arg` |
| `call` | `func`, `args` |

A literal is `{ "type": "null" }`, `{ "type": "bool", "value": true }`,
`{ "type": "number", "value": "<digits as written>" }`,
`{ "type": "text", "value": "<the string>" }` or
`{ "type": "duration", "value": <integer microseconds> }`.

`func` is one of `now`, `today`, `known_at`, `seen_at`, `previous`,
`setting`, `changed`, `exists`, `coalesce`, `if`, `lower`, `upper`, `trim`, `len`,
`concat`, `substr`, `contains`, `replace`, `starts_with`, `matches`,
`extract`, `abs`, `round`, `count`, `sum`, `min`, `max`, `avg`, spelled in the text
form exactly as here; from format 32, `add_months`, whose arguments are a
value and a whole number of calendar months and, optionally, a zone as
below, answering the instant that many months from the value, a day the
target month lacks being its last, and `end_of`, whose arguments are a
value, a unit as `date_bucket` takes it and, optionally, a zone,
answering the instant at which the last day of the unit holding the value
starts; and `date_bucket`, whose two
arguments are the value and its unit as a string literal (`day`, `week`,
`month`, `quarter` or `year`), answering the instant at which the UTC
bucket holding the value starts (the week from Monday, as ISO counts
weeks). A third argument after a unit is a zone, a string literal the
IANA time-zone database names (`Europe/Berlin`): the bucket is then cut in
that zone's local calendar, at the start of the local day (its local
midnight, or the first instant after it where the clocks skip it), the
local Monday or the local first, as the database built into Lakelands
gives the zone's offsets. A `date` value is that same date in the zone
(lakelands#1667). `retired`, with no arguments: true
when the write retires the record, in a trigger's guard only. `created`,
with no arguments: true when the write found no live
record under its key, a create or a revival, in a trigger's guard only. `param`, with one argument, a parameter's name as a string
literal: the value the read binds to that parameter of the view, in a
view's `where` and measures only. `setting`
takes one argument, a key as a string literal, or two:
the key and `at`, a date or an instant, whose UTC day picks the period
that holds it (lakelands#1549). `floor`, with
one argument: the greatest whole number not above it; and `date_bucket`
with three arguments, the value, a width as a duration literal above
zero, and the origin: the start of the window of that width holding the
value, the windows counted from the origin in both directions,
`origin + floor((value - origin) / width) * width`. A calendar unit
takes a zone as its third argument, or none, and a width takes an origin. And `in_set`, with one
argument, an object set's name as a string literal: true for a record
where that set's filter holds for it, the filter read in the call's
place when the condition is read, never stored membership, but in a
read's `where` a set whose own reads across an edge, which is answered
by its kept membership
(`docs/decisions/055-a-path-steps-through-a-reference.md`); in an object
set's `where`, a trigger's `when` and a read's `where` only, a set of
the record's type, and no set through itself. And
`first` and `last`, aggregates of two arguments, a value and the value
its members are ordered by: the first argument on the member whose
second is the least (`first`) or the greatest (`last`), equal ones
taken in key order; null where that member's first argument is null
and where no member's second argument holds a value (lakelands#1603).
The aggregates `count`, `sum`, `min`, `max`, `avg`, `first` and `last`
stand in a view's measures and, from format 28, in the `holds` of a
constraint that names `over`: each argument of one reads a field of
each member of the set, and a path outside any reads the parent through
`over`, one step (and, with `each` from format 29, over the members of one group of the set); a `count` or `sum` of no member is 0, and the others
are null (`docs/decisions/124-a-type-may-declare-a-rule-over-the-records-that-share-a-reference.md`).
From format 29 a constraint's `holds` that names no `over` may hold a
path of two identifiers `r.f`: `r` a reference field of the type, `f` a
key field, or a stored field of `authority` `source`, `authored` or
`shared`, of the `insert_only` type `r` names in this lake, not borrowed;
no longer path, and none inside `previous`, `changed`, `preceding`,
`highest` or `lowest`. It is read on the record `r` holds at the write,
null where `r` is null or names no record
(`docs/decisions/128-a-constraint-may-read-a-stored-field-of-the-insert-only-record-its-reference-names.md`).
`preceding`, with two or more arguments, each a path
of one identifier naming a field of the record's type, `preceding(f, by, match…)`: in a
constraint and in the `when` of a trigger on a type that is no view
(lakelands#1604), `f` on the live record of the type, other than this
one, that holds this record's value in each `match` field and whose
`by` is the greatest below this record's, the first by key among ties;
with no `match` field the type is one series (lakelands#1954);
null where none is (lakelands#1552,
`docs/decisions/059-a-type-declares-its-constraints.md`).
`in_force`, with three or more arguments,
`in_force(T.f, T.by <= by, T.m = m…)`: the first a path of two
identifiers, another stored type and its field; the second exactly the
comparison `<=` of a path to that type's field and a field of the
record's type; each further one exactly an `=` of the same shape. As
the expression of a field computed at the read and in the `when` of a
trigger on a type that is no view, so a declaration holds the call and
no event holds its value: `f` on the record of `T` that holds this
record's value in each matched field and whose `by` is the greatest at
or below this record's, the first by key among ties, of those the read
would answer on `T` or, in a `when`, those the write's sights are
answered; null where none is (lakelands#1606,
`docs/decisions/052-a-field-may-be-computed-at-the-read.md`;
lakelands#1676,
`docs/decisions/100-a-guard-may-read-the-record-in-force.md`).

**From text to typed form.**

- `+ -` and `* /` associate to the left: `a - b - c` is
  `sub(sub(a, b), c)`.
- A chain of `and` (or of `or`) at one level becomes one node with all
  its operands; one operand alone is that operand, with no node around
  it. Parentheses only group: `a and (b and c)` is an `and` of `a` and an
  `and` of `b` and `c`.
- `x is null` is `is_null(x)`; `x is not null` is `not(is_null(x))`.
- A leading `-` is always `neg`, also before a number: `-1.5` is
  `neg(lit 1.5)`, never a negative literal.
- A number literal keeps its digits exactly as written, trailing zeros
  included.
- A duration is its number times the unit (`d` 86 400 s, `h` 3 600 s,
  `m` 60 s, `s` 1 s) in microseconds, which must come out whole: `1.5h`
  is `5400000000`, and `30d` is `2592000000000`.

`docs/log-format/vectors/33/schema-hash.json` shows a view whose conditions
are written as text, its shape object with those conditions in typed
form, and the resulting hash. A shape's `key` is the key the type's
records carry, so a grouped view hashes alike whether its declaration
writes its `key` or leaves it out; the vector holds that hash too.
