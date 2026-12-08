# The command line

`lakelands` opens a lake at its location and calls the library in
process. This page names the options a command takes where they are not
obvious from `lakelands <command> --help`.

## `lakelands ingest FILE --source ID [--map FILE] [--delivery ID] [--sealed-apart]`

Feeds the lake from a file: one JSON source record per line, or CSV with
`--map`. The options are `IngestOpts`, as the REST door's
`POST …/ingest/<source>` takes them (`docs/rest.md`).

- `--delivery ID` is the delivery the call's records came in, for a line
  that names no `delivery` of its own; without it the store's own,
  `d<first position>`. A CSV row cannot name one, so `--delivery` is how
  a CSV file becomes a delivery.
- `--sealed-apart` seals the call's values of erasable fields under a
  key of their own, one per source and delivery, so that
  `lakelands values remove --source ID --delivery ID --require-shredded`
  shreds that delivery alone and leaves the others readable. Where the
  lake's key store makes no such key the call is refused as `unbound`
  and nothing is written. Without the flag the command does what it did
  before.

One delivery per person, sealed apart, then one person's back:

```sh
lakelands ingest people.ndjson --source tracker --sealed-apart   # a line's own "delivery"
lakelands values remove --source tracker --delivery ana --require-shredded --preflight
lakelands values remove --source tracker --delivery ana --require-shredded --report ID
```
