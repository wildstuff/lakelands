# A lake a release wrote: format 25

`kept25` is a small lake that the code of 0.32.0, which writes log format
25, made through its doors on the SQLite engine and kept as that engine
wrote it (`log/`, with `export.json`, the engine's `index/`, and the file
keyring's `keys/`). Its log is the writer's stored form, not a copy's.
Its scenario (positions 0 to 24) is the scenario of the lake of format 24,
carried forward, with the one form format 25 brought added at its end:

- the store's `sys.setting` and `sys.aging_rule`, then a `person` type
  keyed by `id` whose `name` and `email` are erasable and `city` is a
  source's, an `invoice` type whose `amount` and `customer` are a
  source's and whose `status` (initially `open`) and `paid_date` are
  state-move fields, and a verb `pay` on `invoice` setting both
  (positions 2 to 6);
- `crm` ingests `p1` and `p2` in one delivery under its first key
  version, and `billing` ingests `i1` and `i2` in another (7 to 10);
- `erp` delivers `i3` and `i4`, each with an undeclared field, and both
  are quarantined (`(erp, q1, 0)` and `(erp, q1, 1)`, 11 and 12);
- `pay` is called on `i1` (13 and 14);
- three erasures: `p1` whole, `p2`'s `email`, and the quarantined row
  `(erp, q1, 0)`, whose quarantine is closed as removed (15 to 18);
- the setting `erase_on_close` is set, and the dismissal of `(erp, q1, 1)`
  closes it and erases its values, written by the store (19 to 21);
- a `line` type keyed by `invoice` and `n` is declared (22), and a writer
  upserts it twice with the same key, `INV:7`, once plain (23) and once
  with the explicit key `INV:7:#2` (24).

**The forms this lake holds that format 24 does not**, and where:

| Form | Held |
|---|---|
| a record key ending in the `#<n>` component, n at least 2 (`docs/log-format.md` § 2.3) | `line`'s `INV:7:#2`, upserted at position 24 beside `INV:7` at position 23 |

**What this lake does not hold, and cannot.** A restore that stops at a
position (`restore --through`) makes a lake from an export and writes no
line of its own: what it leaves is a log that ends earlier, a form every
lake has. No erasure here is shredded and no key version is destroyed:
`crm`'s one key seals values outside each selection, and a quarantined
row's cells are not sealed, so each erasure is asked for without
shredding; a shredded erasure and a destroyed key are held by the erasure
checks on every engine against lakes they make, not against this stored
log. Nor does it hold `context.asked_through`, which is format 26's.

`keys/kept25.keys.json` is the file keyring's file that sealed the values:
`crm` holds its one version.

`answers.json` keeps what 0.32.0 answered of it through its doors: every
live record of `person`, `invoice` and `line` with its fields, `p1`, `p2`
and `i1` with their provenance (`p1`'s erased values and `p2`'s `email`
read as erased, `i1`'s moved fields authored by `pay`), the head, and the
position and kind of every event.

`kept_lake::LAKE_25_READ` imports the lake on every engine with that key
file, verifies it, and holds the answers `answers.json` keeps: the head and
every event's position and kind as imported, and every record as imported
and again after a writer opens the lake — which appends its `lease_taken`,
a position `answers.json` does not keep — and rebuilds it. The directory is
never edited: a later release that answers otherwise says so in its own
row, not here.
