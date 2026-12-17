# Log format test vectors

A worked example of `docs/log-format.md`: a lake named `vectors`, as a
file-based engine stores it, in the one format version a release writes.
Every line carries that version as `v`, from position 0, whose
`lake_created` says the same number as its `format`
(`docs/decisions/054-a-lake-is-written-in-one-format-a-release.md`).
`carried-up/` is a lake a release reads in two: the same log as `../23/`
holds it, then the `lease_taken` a writer's open appended in this
release's format, which is how a format-23 lake is carried up (§6).
The first eight events are two segments:

| Position | Kind | What it shows |
|---|---|---|
| 0 | `lake_created` | the first event: `prev` is 64 zeros, `fence` is 0 |
| 1 | `lease_taken` | the new writer's first event carries its own fence |
| 2 | `declared` | a type declaration with its defaults written out, and its schema hash |
| 3 | `declared` | a type with a two-field key |
| 4 | `record_ingested` | a content-derived ingest id (version before: `0`), `source` and `seen_at` |
| 5 | `record_upserted` | an authored id from an idempotency key; a number written `1e+21`; non-ASCII text |
| 6 | `record_upserted` | a key made from two key fields, with `:` percent-encoded inside them |
| 7 | `checkpoint` | the first event of the second segment, listing the sealed first one |

The files:

- `log/00000000000000000000.jsonl`, `log/00000000000000000007.jsonl`: the
  two segments, one canonical event per line.
- `expected.json`: every event's hash and id and how the id was made
  (`random`, `ingest` or `authored`), the declared types' schema hashes,
  and each segment's digest.
- `vector.json`: one `line` that follows the last of `further.json`, an
  embedding's `output_recorded`. From format 31 its `output` is the
  base64 of the vector's little-endian `f32`s (§2.5).
- `further.json`: the lake's next events, positions 8 to 100, each
  following the one before it without a gap. Every entry of its `events`
  holds a `line`, which is canonical, the line's `hash`, `about`, a
  sentence on what the line is there to show, and `shows`, a name for
  it. Each verifier holds one check for each name and refuses a name it
  has none for, so a line cannot be added without saying what it shows
  in both. What they show, in the order of the positions:
  - a `migrated` event whose `rekeyed` moves key `7` of `account` to
    `DE%3A01` (8);
  - a `record_ingested` carrying `upstream`, whose id leaves the member
    out, and a `declared` whose derived field calls `date_bucket` (9,
    10);
  - a `write_proposed` whose write is `declare`, and one whose write is
    `migrate` with its preflight's report (11, 12);
  - a `declared` type carrying `annotations`, whose schema hash is the
    same type's without them (13);
  - a `declared` type whose relation is derived from matching values,
    whose schema hash is the same type's with the relation carried by
    links, and a `declared` trigger with `max_depth` (14, 15);
  - a `declared` trigger whose guard is `retired()` (16);
  - a `declared` view whose `where` reads a parameter, a `declared`
    verb on its type, and its `verb_called`, with no `key` (17 to 19);
  - a `declared` view that merges a source on the same key (20);
  - a `declared` value type, and a proposed `migrate_value_type` over
    fewer states (21, 22);
  - a derived field that calls `floor`, one that calls `date_bucket` by
    a width, an object set whose `where` calls `in_set`, a `migrated`
    that renames a relation, a `view_kept.` setting at its first
    version, a record made again, a proposed migration whose report
    holds `restated`, and a field that declares `initial` (23 to 30);
  - a `declared` function that carries `with_the_set`, a
    `value_type_migrated` that renames a value, and a proposed
    `migrate_value_type` that carries `renames` (31 to 33);
  - a `write_proposed` upsert that carries `pinned`; a type with a field
    of the kind `date`, a value type over it, and a record holding a
    date (34 to 37);
  - an `output_recorded` that carries its output, and a fill of the same
    call that names it by `output_at` (38, 39);
  - a `record_retired` of `due`'s `d1`, one version on (40);
  - a type whose `email` is declared `erasable`, an ingest of `crm` whose
    `sealed` names `email`, sealed under `crm`'s key `1`, and an output
    computed from it, sealed under the same key with an HMAC `input`
    (41 to 43). The key is SHA-256 of `lakelands:vectors:key`, so a
    reader that holds it opens them; `verify.py` holds the members'
    form, and the ingest's id over the patch as stored;
  - a `declared` object set whose `where` reads across an edge, through
    a derived relation, and a `declared` trigger whose `when` reads so
    and asks `exists` (44, 45)
    (`docs/decisions/055-a-path-steps-through-a-reference.md`);
  - a type declared with two constraints, one that admits at ingest and
    one that reads `previous` (46);
  - a `source_forgotten` of `crm`, naming its key's version `1` and the act it belongs to (47):
    a reader that folds the lake reads every value `crm` sealed as erased;
  - a type `parcel` whose `state` only its verbs write, `authority:
    verb`, with an `initial` (48) (lakelands#1130);
  - a host's setting `vat_rate` declared, a `decimal` of group
    `operator` with its unit and meaning (49), and its record of
    `sys.setting` carrying the `group` the store stamps from that
    declaration (50) (lakelands#996);
  - a `write_proposed` whose `declare` carries its plan, the records it
    would compute again and those it would leave naming no live record
    (51) (`docs/decisions/062-a-change-plans-before-it-acts.md`);
  - an ingest of `erp` in the delivery `batch-7` its caller named (52),
    its id made without it
    (lakelands#1153);
  - a `declared` function of the backing `http` at `risk: high`, a type
    `alert` that it computes a field of, a write of an `alert`, and the
    `write_proposed` of the call that write made due, as its writer and
    caused by it: the record, the field and the call's digest on that
    record as that write made it, with no inputs, which are the
    record's and may be erased (53 to 56;
    `docs/decisions/064-an-outside-call-runs-by-its-declared-risk.md`);
  - the trigger `shelved` withdrawn, a `declared` of `declare: withdraw`
    at version 2 (57)
    (lakelands#1219);
  - a type `voucher` whose records only its verbs retire, `retired_by:
    verbs` (58), and its verb `redeem` whose effect is `retire` (59) (lakelands#1148);
  - a `declared` trigger, `slip_made`, whose strict guard reads
    `created()`, that names the kinds of change that fire it and binds
    its reactions to depth 1 (60), a write that makes a slip (61),
    made by `agent:agent` for `human:reader`, which its envelope's
    `on_behalf_of` names beside `writer` (088,
    lakelands#1489), on the occasion `live`, which its `context` names
    as `occasion` (088, lakelands#1584), and through the door
    `mcp_stdio`, which it names as `asked_through` (122, lakelands#1906), the
    `trigger_fired` it sets off, which names none, naming the kind of change and that it
    made the record (62), a reaction one deeper naming that firing,
    which makes another slip (63), and the `trigger_dropped` of
    `slip_made` it sets off at the trigger's own bound (64) (lakelands#1215,
    lakelands#1216, lakelands#1217);
  - the function `tally` declared with an input that states no `type`,
    which a type binds as a field of any kind (65) (lakelands#933);
  - a `values_removed` taking the delivery `batch-7` back (66), and the
    `record_retired` of `INV-2`, which only it wrote, in the same append
    (67)
    (`docs/decisions/065-part-of-a-source-may-be-taken-back.md`);
  - an ingest of `erp` whose caller named no delivery, in the store's
    own, `d68` (68); a `values_removed` taking back what `erp` wrote
    before a time, naming `before`, the first position it does not
    reach, and no `keys`, since `erp` seals nothing (69); and the
    `record_retired` of `INV-3`, which only it wrote, in the same append
    (70) (065);
  - a `write_proposed` of a migration that computes `loan`'s `days`
    again, its report holding `recomputed`, which a writer writes on every
    migration's report, and `unlive` where the migration
    moves a reference (71) (062). The migrations proposed at 12 and 29
    hold no `recomputed`, which a writer never leaves out: a reader completes such a report as `recomputed: 0` and makes its
    `report_id` again;
  - an ingest of `hr` in the delivery `late`, sealed apart (72): its
    `sealed` names `hr`'s version `1` and, in `apart`, the delivery's own
    key `a1`, and its `email` is sealed under the key HKDF-SHA-256
    derives from the two (`docs/log-format.md` §1.4); the output `shout`
    recorded over it, sealed and digested under that composed key (73);
    a `values_removed` taking `late` back, naming `a1` in `apart` and no
    version (74); and the `record_retired` of `c5`, which only `late`
    wrote, in the same append (75) (065, lakelands#1214). `hr`'s version `1` is the same key as
    `crm`'s, and `a1` is SHA-256 of `lakelands:vectors:apart`;
  - a type `item` whose authored `title` admits the source `samples`
    (76)
    (`docs/decisions/069-an-authored-field-may-admit-a-named-source.md`);
  - a `values_removed` taking back what `erp` says it observed before
    08:00 on 2026-09-24, the ingest at 4 among it (77): a selection by
    the source's own time names no `before` (065, lakelands#1166). An earlier act took those values,
    so it destroys no key and retires nothing;
  - a verb `void` on `voucher` declared `granted` (78)
    (`docs/decisions/070-a-verb-may-be-kept-to-the-callers-granted-it.md`);
  - a `values_removed` taking back `erp`'s deliveries `batch-7` and
    `d68` in one act (79), the set's ids in order, each once, and no
    `before` (065,
    lakelands#1290). The acts at 66 and 69 took both deliveries' values,
    so it destroys no key and retires nothing;
  - a verb `settle` on `payment` whose `requires` reads the call's
    payload and that names a precondition, `not_overpaid` (80)
    (`docs/decisions/028-authoring-is-strict-and-whole.md`);
  - a `write_proposed` whose write is `records` (81): every `ticket`
    whose `title` is `open` set to `closed`, with the plan its proposer
    was shown, two records selected and both changed
    (`docs/decisions/081-a-change-to-the-records-a-condition-selects-is-planned-before-it-acts.md`);
  - quarantined records
    (`docs/decisions/085-a-refused-record-may-be-quarantined-until-it-is-run-again-dismissed-or-its-key-lands.md`):
    `erp`'s `INV-9` refused `invalid` for `zz` in the delivery `q-1`, a
    `record_quarantined` whose id is `erp`, `q-1`, 0 (82); its version 2,
    resubmitted in `q-2` with another `amount` and refused again, its
    envelope naming `q-2` and its id `q-1` (83); `hr`'s `contact` `c7`,
    its erasable cell `email` sealed in one box under `body.sealed`, the
    nonce of `hr`, `quarantined`, `q-3`, 0 and version 0 (84); the
    resubmission of `INV-9` in `q-4` that lands (85) and closes the id
    `resubmitted` in its append (86); `c7` `dismissed` (87); `INV-10`
    refused `constraint` (88), landed by an ingest that names no
    resubmission (89) and closed `landed` by the store in that append
    (90); and `INV-11` in `q-7` (91), taken back with its delivery (92)
    and closed `removed` (93). A duplicate, the record of 82 sent again
    in `q-1` and refused the same way, has 82's id, made under
    `lakelands:quarantined:v1` over the id, the version before, the
    cells, the box and the refusal, and is appended nowhere; a
    `forgotten` and a `purged` close end what the source wrote here, and
    the conformance suite holds them;
  - settings from dates
    (`docs/decisions/090-a-setting-value-may-hold-from-a-date.md`): the
    `sys.setting` `vat_rate` of 50 given a period from `2027-01-01`,
    the store's `periods` whole, never the `from` the write named (94);
    that period corrected, `periods` whole again (95); and a type `sale`
    whose derived `vat` reads `setting('vat_rate', sold_on)`, the
    setting on the record's day (96);
  - erasure (`docs/decisions/115-a-record-s-or-a-field-s-values-can-be-erased.md`):
    a `values_erased` of the record `invoice` `INV-10` (97), every
    write of it erased but its key field, the record kept live and no
    key named; one of the field `amount` of `INV-9` (98); one of the
    quarantined id `erp`, `q-1`, 0 (99), both its versions, the id
    already closed; and one of `contact` `c5` naming `hr`'s version `1`
    in `keys` and `a1` in `apart` (100), the form of an erase that
    destroys a version and a key apart.

  Its `misplaced` holds eight lines that are not of the lake. Each
  stands at its position after the event before it, in the release's
  format and with its hash made right, and carries one member where it
  never sits, so a reader refuses it for that alone: `upstream` on a
  `record_retired`, `cause` inside `context`, an `output_recorded`
  with both `output` and `output_at`, `sealed` on a `record_retired`,
  `delivery` on a `record_retired`, `sealed` on a `record_ingested`
  naming another source than its own, `on_behalf_of` inside `context`,
  and a `record_ingested` whose `sealed` holds no box.
- `framed.json`: the lake's next append, three `record_ingested` of
  `erp` at positions 101 to 103, in the line form of a frame
  (`docs/log-format.md` §1.2), which a reader of format 23 reads and a
  writer puts inside a block (§1.5): `stored`, a frame line holding every
  member the three share, top-level and one level into `body`, and each
  event's line holding the rest, none with `position` or `prev`, which
  the event before it gives; and `events`, the canonical events those
  lines restore to, with their hashes and ingest ids. Each verifier makes
  the frame's lines from the events and holds them to `stored`, and
  restores `stored` byte for byte; `log_vectors.rs` holds the writer's
  block of the three to `stored`, each line leaving out its `hash` and its
  ingest id. Its `breaks` are the lines of one
  segment a reader refuses, each for one flaw, named by its code, at the
  line `at` (null: at the segment's end), after the event `after` (null:
  at a segment's start): a frame line among a frame's lines, a line
  holding `body.type` its frame holds, a segment ending inside a frame, a
  frame holding `position`, a line of format 22 under a frame of 23,
  refused for its format before its frame is read, a
  `position` and a `prev` that are not the ones the event before gives,
  and a segment's first event line holding neither.
- `boxed.json`: the event after the framed append, a `record_ingested`
  of `hr` at position 104 whose sealed member `email` is sealed in one
  box (`docs/log-format.md` §1.4): its patch holds `id` alone, and
  `sealed` holds `box`, the base64 of the cipher over the object of the
  members `fields` names, under the vectors' key `1` and the nonce of
  `hr`, `contact`, `c6` and version 0. Each verifier holds its `after`
  to the framed append's last event, its line canonical and in the
  release's format, its hash, its patch holding none of the members
  `fields` names, the box padded base64 past the tag, and its ingest id
  under `lakelands:ingest:v2` with the box.
- `apart.json`: the append after the boxed ingest, two `record_ingested`
  of `hr` at positions 105 and 106 (`docs/log-format.md` §1.2, §1.4), each
  in a delivery of its own, `pair-a` and `pair-b`, and each sealed apart:
  `sealed` names `hr`'s version `1` and, in `apart`, the delivery's own
  key, `a2` and `a3`, and `email` is in one box under the key HKDF-SHA-256
  derives from the two. `a2` is SHA-256 of `lakelands:vectors:apart2` and
  `a3` of `lakelands:vectors:apart3`, as `a1` is of
  `lakelands:vectors:apart`. `stored` is the frame's form, as in
  `framed.json`: a frame line
  holding what the two share, which leaves out `delivery` and `sealed.apart`
  and `sealed.box`, and each event's line holding its own of the three;
  `events` are the canonical events those lines restore to, with their
  hashes and ingest ids, made under `lakelands:ingest:v2` with the box.
  Each verifier recomputes the events, makes the frame's lines from them
  and holds them to `stored`, restores `stored` byte for byte, and holds
  each box to its form; `lakelands-store`'s `sealing` tests open each box
  under the version composed with its own key apart.
- `blocks/log/00000000000000000000.jsonl`: a lake of its own, written by
  the SQLite engine (`docs/log-format.md` §1.5): the append that makes
  the lake (`lake_created`, `lease_taken` and the declarations of
  `sys.setting` and `sys.aging_rule`, positions 0 to 3), the declarations
  of `reading` and `note`, `meter`'s delivery of 1 003 `record_ingested`
  in one append, positions 6 to 1 008, and an upsert at 1 009. The append
  that makes the lake is whole lines, the only ones holding `position`
  and `prev`; each later append of one is a line holding its `hash`; the
  delivery is two blocks of 1 000 and 3 events, both naming its last
  position as `end`. Each block's first line names its first position, the `prev`
  before it, its last hash, its events and its sizes; its zlib stream
  inflates to a frame line and a line an event leaving out `hash`, `v`,
  `position`, `prev` and the ingest id. `verify.py` restores the events
  and holds each block's lines to the writer's form of them;
  `log_vectors.rs` holds the stored bytes to the store's writer, and both
  verify the lake to its head.
- `schema-hash.json`: a view type whose conditions are written as text,
  the shape object it hashes (conditions in typed form, Appendix B), the
  shape's canonical bytes, and the schema hash; and the hash of the same
  view declared with its `key` left out, which is the same hash, since a
  shape's key is the key its records carry.

Two implementations check them, sharing no code:

- `crates/lakelands-core/tests/log_vectors.rs` recomputes everything with
  Lakelands' canonical module and schema hash, and reads every event
  into `lakelands_api::event::Event`. It runs in CI with the rest of the
  tests, and holds the lines of `further.json` to its own list of what
  they show, in their order, and to the lake's last position.
- `verify.py` recomputes the same values with its own RFC 8785
  serialiser and Python's standard library: `python3 verify.py`, one
  line a check. `log_vectors.rs` runs it so in CI and holds it to its
  exit and to the number of checks it makes; it fails when `python3` is
  missing.

`verify.py <dir>` checks a lake's log instead: an export
(`lakelands export --to <dir>`) or a SQLite lake directory. It reads
only `<dir>/log/`, restores each event from the stored form (§1.2) or
its block (§1.5), refusing every break of them and an append whose
blocks stop before its `end`, and checks every line is canonical, each
segment's digest is taken over its events as restored, the positions run
from 0 and name their files in 20 digits, the hash chain, every
checkpoint against the position, the hash and the files before it, and
that every line's `v` is a format from `OLDEST` to `FORMAT` in
`verify.py`, none below an earlier line's (§6, a lake's formats never
fall); it prints the last position and hash, or the position where the
files stop being the log, and exits non-zero there:

- a directory with no `log/`, or with no segment file in it, is
  `FAIL <dir>/log holds segment files`;
- a segment file of no bytes is `FAIL position N: <file> holds an
  event`, N the position the file should begin at;
- a line that holds an integer beyond ±(2^53 − 1) (§1.2), or a number
  that is not finite, is `FAIL position N: the line has no canonical
  form`, with the number; `log_vectors.rs` holds that one.

`crates/lakelands-store/tests/export.rs` runs it in CI over an
export with a checkpoint and a re-key, and over the same export
damaged, and `crates/lakelands-engine-sqlite/tests/lake_directory.rs`
over a SQLite lake directory; both fail when `python3` is missing.
`python3 verify.py .` checks this directory's own two segments the same
way, and `python3 verify.py carried-up` the lake a writer carried up, in
its two formats, to position 8.

**A release's format step.** The step copies this directory to
`../<N>/` and runs `python3 verify.py --stamp N` in the copy; this
directory then stays as its release ships it (`../README.md`). The stamp
rewrites the copy as the same lake's log in format N, with `verify.py`'s own
serialiser: every line's `v`, `lake_created`'s `format`, each `prev` and
`hash` along the chain, the checkpoint's hash and digest, the hashes
`expected.json` and `further.json` repeat, the `misplaced` lines, the
framed append, whose stored lines it writes again from its restamped
events and whose breaks it moves to format N, the boxed ingest, the append
of `apart.json` with its stored lines written again, the blocks lake on
its own chain, its blocks formed and compressed again with Python's zlib,
every negative vector including `negative/newer-format`, which it writes
in format N + 1, `carried-up`, whose events in the oldest format stay and
whose carried-up event becomes N, and `FORMAT` in `verify.py`.
It then checks what it wrote. No id changes: none is made from `v`. The
repository's tests hold the result to `LOG_FORMAT_VERSION` and to the
version `docs/log-format.md` opens with. Called without a number, or
with something that is none, `--stamp` says how it is called and changes
nothing.

**Negative vectors.** The first two each hold the first segment above
with the event at position 6 changed and its hash made right, so only one rule
is broken, and every verifier refuses it at position 6.
`negative/known-at-goes-back/log/` gives it a `known_at` before the one
of position 5 (§1.3):
- `python3 verify.py negative/known-at-goes-back`;
- `lakelands_core::export::verify`, in `log_vectors.rs`;
- `Lake::verify`, over the same events handed to an engine, in
  `crates/lakelands-store/tests/lake.rs`.

`negative/another-format/log/` writes it in the format before the
release's, which `--stamp N` makes N - 1. That is a format the release
reads, so it is refused not as out of range but as a fall below the
event before it, a lake's formats never falling (§6):
- `python3 verify.py negative/another-format`;
- `lakelands_core::export::verify`, in `log_vectors.rs`.

`negative/newer-format/log/` writes the whole first segment in the
format after the release's, which `--stamp N` makes N + 1, one no
release reads:
- `python3 verify.py negative/newer-format`, refused at position 0,
  naming both formats;
- `lakelands_core::export::verify`, in `log_vectors.rs`.

`negative/torn-between-blocks/log/` is the blocks lake cut at its second
block's first byte: the delivery's append stops after its first block,
and every verifier refuses it at the second block's first position,
1 006, for an append whose blocks end before its last position, 1 008:
- `python3 verify.py negative/torn-between-blocks`;
- `lakelands_core::export::verify`, in `log_vectors.rs`.

`committed/log/` is the blocks lake as a file-based engine writes it,
each of its five appends closed by its commit line (§4.2): the four
lines that make the lake, two appends of a line, the delivery's two
blocks, and an append of a line. It restores the blocks lake's events
and verifies to the same head. `negative/commit-line-tampered/log/` is
the same file with the commit line of the append at position 4 naming,
as its event's hash, the hash of the event before it. It is refused at
position 4:
- `python3 verify.py negative/commit-line-tampered`.

Core's `export::verify` skips commit lines; its check is not in the
tree yet (lakelands#2199).

The random ids at positions 0, 1, 2, 3, 6 and 7 are fixed values, so the
hashes are reproducible. A change to the format that changes these bytes
changes this directory in the same pull request.
