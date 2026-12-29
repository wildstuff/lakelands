# A lake a release wrote: format 32

`kept32` is a small lake that 0.44.1, a release that writes log format
32, made through its doors on the SQLite engine and kept as that engine
wrote it (`log/`, with `export.json` and the engine's `index/`). Its log
is the writer's stored form, not a copy's. Its scenario (positions 0 to
12):

- the store's `sys.setting` and `sys.aging_rule`, a shared field `money`
  (`decimal`, scale 2), a shared field `colour` no type field reads, a
  `partner` type keyed by `id`, and an `insert_only` type `invoice` keyed
  by `number` whose `total` reads `money`;
- the owner writes `p1`, `p2`, `r1` and `r2`, and retires `p2`.

What it is for is the promise of record 054: a lake of format 32 is read
as it was written, and a writer's open carries it up to 33 by appending
its `lease_taken`.

`keys/kept32.keys.json` is the file keyring's file of the lake: nothing
in it is sealed, so it holds no source.

`answers.json` keeps what 0.44.1 answered of it through its doors: every
live record of `partner` and `invoice` with its fields, the head, and the
position and kind of every event.

`kept_lake::LAKE_32_READ` imports the lake on every engine, verifies it,
and holds the answers `answers.json` keeps: the head and every event's
position and kind as imported, and every record as imported and again
after a writer opens the lake — which appends its `lease_taken`, a
position `answers.json` does not keep — and rebuilds it. The directory is
never edited: a later release that answers otherwise says so in its own
row, not here.
