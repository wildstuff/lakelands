# The command line

`lakelands` opens a lake at its location and calls the library in
process. This page names the options a command takes where they are not
obvious from `lakelands <command> --help`.

## Beside a running `serve`

One process holds a lake's lease (`docs/decisions/008-one-writer-per-lake.md`);
a command that needs it is refused as unavailable while a `serve` holds
it. These run beside it:

- `feed`, `export`, `backup`, `verify` and `settings` (without a
  subcommand) open read-only and take no lease.
- `query` and `search` open as the writer where the lease is free, as
  before, and read-only where it is held elsewhere: they read what the
  writer folded, and say so in one line on stderr. A `query` that writes
  is the writer's, and prints its plan only (no `--plan`) or is refused.
- Every preflight (`purge`, `forget`, `values remove`, …) needs the
  writer's handle. Beside `serve`, ask its door: `GET …/purge/<source>`
  and `POST …/purge/<source>/values` (`docs/rest.md`).

Every other command takes the lease and is refused while it is held.

A lake an older release wrote, and no writer has opened since, is refused
to a command that only reads, which appends nothing and rebuilds nothing.
Run a read with `lakelands query --cypher <STATEMENT>` once while the
lease is free: it carries the lake up as it opens.

## `lakelands feed [--from POSITION] [--kind KIND]… [--as NAME]`

Without `--as` it prints the whole log. With `--as` it polls as that
principal, resolved as `query` resolves it: only the events it may read
are printed, and for a principal that is not shown everything, `hash` and
`prev` are zeros (`docs/decisions/037-the-feed-over-a-network-door.md`).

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

## `lakelands keys-left-behind [--source ID] [--preflight]` and `import|restore DIR --keys-left-behind`

Says that keys the key store does not give were left behind
(`docs/decisions/129-a-host-may-say-a-source-s-keys-were-left-behind-and-the-source-seals-on-under-a-new-version.md`),
by the principal the command acts as (the owner, or `--as NAME`; a
human or a service). The values those keys sealed read as left behind,
and each source seals on under a new version of its key. Each source
said is one line: its key versions, then its keys apart where any.

- `keys-left-behind` acts on the root's lake, every source whose keys
  are missing or `--source ID` alone; one source is refused while
  another's keys are missing too. `--preflight` says what the act
  would say and appends nothing. It takes the writer's lease, and is
  refused as unavailable while a running `serve` holds it.
- `import DIR --keys-left-behind` (and `restore`) lists the missing keys
  the kept values need instead of refusing the import, and appends one
  block after the export's events: a `lease_taken`, then one
  `keys_left_behind` per source. Without it, nothing is appended and
  the import is refused as before.

A lake moved without its keyring:

```sh
lakelands import /exports/finance --keys-left-behind
lakelands ingest crm.ndjson --source crm   # seals on under a new version
```
