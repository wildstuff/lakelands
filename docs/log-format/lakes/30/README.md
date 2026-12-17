# A lake a release wrote: format 30

`kept30` is a small lake that the code of the development branch at
`dc2597f9`, which writes log format 30 as 0.41.0 does, made through its
doors on the SQLite engine and kept as that engine wrote it (`log/`, with
`export.json` and the engine's `index/`). Its log is the writer's stored
form, not a copy's. Its scenario (positions 0 to 14):

- the store's `sys.setting` and `sys.aging_rule`, a `partner` type keyed
  by `id` and an `invoice` type keyed by `number` whose `partner` is a
  reference to a `partner`, every field of both a source's, and a `note`
  type keyed by `title` whose `vec` embeds `title` and `body`;
- `crm` ingests `p1` and `p2` in one delivery;
- `n1` is written, and its `vec` is recorded at position 12, a `vector`
  as format 30 writes it: an array of numbers;
- `n2` is written, the embedding backend refuses its text for good, and
  position 14 records the failure with format 30's `refused`.

What it is for is the promise of record 054: a lake of format 30 is read
as it was written, and a writer's open carries it up to 31 by appending
its `lease_taken`. Format 31 writes a recorded vector as base64, so this
lake is also the proof that the array form still reads.

`keys/kept30.keys.json` is the file keyring's file of the lake: nothing
in it is sealed, so it holds no source.

`answers.json` keeps what that code answered of it through its doors:
every live record of `partner`, `invoice` and `note` with its fields, the
head, and the position and kind of every event.

`kept_lake::LAKE_30_READ` imports the lake on every engine, verifies it,
and holds the answers `answers.json` keeps: the head and every event's
position and kind as imported, and every record as imported and again
after a writer opens the lake — which appends its `lease_taken`, a
position `answers.json` does not keep — and rebuilds it. The directory is
never edited: a later release that answers otherwise says so in its own
row, not here.
