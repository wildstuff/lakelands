# A lake a release wrote: format 28, a set rule that reads its parent

`kept28-set-rule` is a small lake that the code of 0.38.1, which writes
log format 28, made through its doors on the SQLite engine and kept as
that engine wrote it (`log/`, with `export.json` and the engine's
`index/`). Its log is the writer's stored form, not a copy's. Its
scenario (positions 0 to 8):

- the store's `sys.setting` and `sys.aging_rule`, then an `entry` type
  keyed by `id` with a number `legs`, and a `posting` type keyed by `id`
  whose `entry` is a reference to an `entry`, every field a source's.
  `posting` declares the set rule `legs_count` over `entry`
  (`docs/decisions/124-a-type-may-declare-a-rule-over-the-records-that-share-a-reference.md`):
  `count() = entry.legs and count() >= 2`. Its `holds` reads the parent
  through the rule's own `over` (`entry.legs`), outside any aggregate;
- `books` ingests `e1` (two legs) and its postings `p1` and `p2` in one
  delivery, over REST with `?all_or_nothing`, so the call is whole and
  the rule is judged over the set at its end.

It holds no form format 29 adds. What it is for is lakelands#2159: a
reader of format 29 called a rule's step to its parent a step of format
29 and refused this lake as damaged ("carries `holds`, which only log
format 29 has"), though 0.38.1 wrote it so. A lake of format 28 is read
as it was written, and a writer's open carries it up to 29 by appending
its `lease_taken` (record 054).

`keys/kept28-set-rule.keys.json` is the file keyring's file of the lake:
nothing in it is sealed, so it holds no source.

`answers.json` keeps what 0.38.1 answered of it through its doors: every
live record of `entry` and `posting` with its fields, the head, and the
position and kind of every event.

`kept_lake::LAKE_28_SET_RULE_READ` imports the lake on every engine,
verifies it, and holds the answers `answers.json` keeps, as
`kept_lake::LAKE_28_READ` does for `lakes/28/`. The directory is never
edited: a later release that answers otherwise says so in its own row,
not here.
