# A lake a release wrote: format 28

`kept28` is a small lake that the code of 0.38.0, which writes log format
28, made through its doors on the SQLite engine and kept as that engine
wrote it (`log/`, with `export.json` and the engine's `index/`). Its log
is the writer's stored form, not a copy's. Its scenario (positions 0 to 11)
is that of the lake of format 27:

- the store's `sys.setting` and `sys.aging_rule`, then a `partner` type
  keyed by `id` and an `invoice` type keyed by `number` whose `partner`
  is a reference to a `partner`, every field a source's;
- `crm` ingests `p1` and `p2` in one delivery, and `billing` ingests `i1`
  and `i2`, each `i` naming its partner by key, in another. Each
  delivery was made by a writer of its own open, so positions 6 and 9 are
  the `lease_taken` of the next two.

It holds no form format 29 adds: format 29 adds a set rule's `each`, which
reads the rule once per group of its set
(`docs/decisions/127-a-set-rule-may-be-read-once-per-group-of-its-set.md`),
and an event of format 28 may not carry it. What it is for is the promise
of record 054: a lake of format 28 is read as it was written, and a
writer's open carries it up to 29 by appending its `lease_taken`.

`keys/kept28.keys.json` is the file keyring's file of the lake: nothing
in it is sealed, so it holds no source.

`answers.json` keeps what 0.38.0 answered of it through its doors: every
live record of `partner` and `invoice` with its fields, the head, and the
position and kind of every event.

`kept_lake::LAKE_28_READ` imports the lake on every engine, verifies it,
and holds the answers `answers.json` keeps: the head and every event's
position and kind as imported, and every record as imported and again
after a writer opens the lake — which appends its `lease_taken`, a
position `answers.json` does not keep — and rebuilds it. The directory is
never edited: a later release that answers otherwise says so in its own
row, not here.
