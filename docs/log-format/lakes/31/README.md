# A lake a release wrote: format 31

`kept31` is a small lake that 0.43.0, the release that writes log format
31, made through its doors on the SQLite engine and kept as that engine
wrote it (`log/`, with `export.json` and the engine's `index/`). Its log
is the writer's stored form, not a copy's. Its scenario (positions 0 to
13):

- the store's `sys.setting` and `sys.aging_rule`, a `partner` type keyed
  by `id` and unique by `name`, an `invoice` type keyed by `number` whose
  relation `billed` is carried by the member `partner` of the objects in
  its `json` field `lines`, with a `date` `due` and a derived
  `due_month`, `date_bucket(due, 'month')`, and a `note` type whose `vec`
  embeds `title` and `body`;
- `crm` ingests `p1` and `p2` in one delivery, and the invoice `r1`, due
  2028-01-31, which names both;
- `n1` is written, and its `vec` is recorded, its `output` in format
  31's base64 form;
- `n2` is written, the embedding backend refuses its text for good, and
  position 13 records the failure with `refused`.

What it is for is the promise of record 054: a lake of format 31 is read
as it was written, and a writer's open carries it up to 32 by appending
its `lease_taken`.

`keys/kept31.keys.json` is the file keyring's file of the lake: nothing
in it is sealed, so it holds no source.

`answers.json` keeps what 0.43.0 answered of it through its doors: every
live record of `partner`, `invoice` and `note` with its fields, the
head, and the position and kind of every event.

`kept_lake::LAKE_31_READ` imports the lake on every engine, verifies it,
and holds the answers `answers.json` keeps: the head and every event's
position and kind as imported, and every record as imported and again
after a writer opens the lake — which appends its `lease_taken`, a
position `answers.json` does not keep — and rebuilds it. The directory is
never edited: a later release that answers otherwise says so in its own
row, not here.
