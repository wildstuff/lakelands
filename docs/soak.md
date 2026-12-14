# The soak

The conformance suite proves what one call answers, and the load run
(`crates/lakelands-cli/examples/load`) proves every door under
concurrent clients for minutes. Neither keeps one lake alive for a day,
kills its process at a bad moment, opens it again and asks whether
everything acknowledged is still there, once, and whether the
projection is still what the log folds to. The soak does
(lakelands#975): one lake under a small business's day for 24 hours on
an engine, its server killed at random, checked after every kill and
every hour.

## What it drives

`lakelands serve --mcp` serves the open book (`examples/open-book/`)
from a scratch root; the driver
(`crates/lakelands-cli/examples/soak/`) is another process and speaks to
it over REST, as `lakelands-client` does. A simulated day, deterministic
from the seed, runs every `--day-secs` of real time (60 by default, so
24 hours walk 1 440 days):

- **The accounting export** ingests partners and invoices in windows,
  from 20 partners growing over the run; paid invoices come back as an
  export repeats its rows.
- **The bank export** ingests the accounts and their movements.
- **The desk** sets credit limits, raises reminders, sends, escalates and
  resolves them, and proposes a write-off that a reviewer accepts.
- **The reader** reads the views `debtor` and `cash_position`, the late
  invoices, a pattern from a partner to its invoices, as of an earlier
  position and at an earlier valid time; a second reader holds `only`
  one partner and no `restricted`.
- **The feed** is followed across every kill.

**The kills.** At a random moment every `--kill-every` (60–600 s by
default) the server is killed with `SIGKILL`, whatever it is doing.
Once an hour it is stopped cleanly instead. On PostgreSQL, once an hour,
every connection to the lake's database is dropped under the running
server, which must refuse and then recover. Between a kill and the next
start the driver opens the lake itself, as a host's next process would:
it verifies the log, restricts what the day made restricted, and now and
then checkpoints.

## What is a red

The run stops at the first one, keeps its root (and its schemas) and
exits 1:

1. an acknowledged write that is not in the lake, or not as written;
2. a log that does not verify;
3. a projection that differs from the fold of its log: once an hour an
   export beside the running server, imported into a fresh lake on the
   same engine and read alike at the head and as of three earlier
   positions;
4. the model's sums: `debtor` and `cash_position` against the driver's
   own fold, `days_overdue` against its fold;
5. the feed: a gap or a repeat in its positions across the kills;
6. a refusal the driver did not ask for;
7. the reader with `only` answered a record outside it, or a restricted
   one.

What it measures it reports each hour and never asserts: each kind of
call's latency (p50 and p99), the server's memory, and the lake's size.
Growth that does not level off is brought to the maintainers, not
decided by a number.

## Running it

```text
cargo build --release -p lakelands-cli --bin lakelands --example soak
target/release/examples/soak --lakelands target/release/lakelands \
    --hours 24 --seed 975 --scratch <dir> --json <dir>/report.json
target/release/examples/soak --lakelands target/release/lakelands \
    --hours 24 --seed 979 --pg-url postgres://…/<database> [--pg-plain] \
    --scratch <dir> --json <dir>/report.json
```

Every knob is an argument, and nothing is read from the environment.
On PostgreSQL the soak works in schemas of its own
(`lakelands_soak_<pid>_*`) in the database the URL names, which needs no
`CREATEDB` and may be shared; once an hour it ends only the sessions its
lake holds and the readers of its server process. The hourly check's
copy is dropped once it is compared, as its directory is removed on
SQLite, and a run without a red drops its live schema at the end, as it
removes its root; a red keeps both. `--scratch` may be relative: it is
taken from the directory the run starts in. `--minutes`, `--day-secs`,
`--kill-every <min>-<max>` and `--deep-every <s>` shorten a run. CI
runs the short mode (`crates/lakelands-cli/tests/soak.rs`):
two minutes on SQLite, the server killed every ten to twenty seconds,
the deep check once a minute. The PostgreSQL conformance job runs the
same two minutes there, in a schema of its own on the job's
server, the connections dropped once a minute.

**The report** (`--json`) holds one line an hour (`check`), each
connection drop and its recovery on PostgreSQL (`dropped`,
`recovered`), the end (`end`) and, on a red, the red and the root kept.
An hour's line holds:

| member | |
|---|---|
| `day`, `elapsed_s` | the simulated day and the real seconds |
| `kills`, `stops`, `drops` | the kills, the clean stops and the connection drops so far |
| `records`, `resent`, `restricted` | the acknowledged records, the windows sent again after a kill, the records held |
| `deep` | the head, the positions the import was compared at, how far the log verified, and `secs`, how long the check took |
| `memory_before`, `memory` | the server's memory before the check and after it: `rss_kib`, and of it `anon_kib` (its heap and SQLite's page cache) and `file_kib` (the binary, and the projection read through `mmap`); `hwm_kib`, the most it was resident at; and `age_s`, the seconds since this `serve` was started |
| `load` | the machine's load average over 1, 5 and 15 minutes: what ran beside the soak |
| `size_bytes` | the lake: the files under its root on SQLite, its live schema on PostgreSQL |
| `schemas` | on PostgreSQL, the soak's schemas in the database after the check: 1, its live schema, when the check's copy was dropped |
| `timings` | per kind of call since the last line, `n`, `p10_ms`, `p50_ms`, `p90_ms` and `p99_ms` |

## The runs of 0.14.0

Release builds, 24 hours, the defaults above, on two cores each,
2026-10-12 to 13; pull request 1002's driver on both. SQLite on
develop `56ea6cd3`, PostgreSQL on develop `8d2002f7` (lakelands#979's
reconnect in). Neither went red.

| | SQLite, seed 975 | PostgreSQL, seed 979 |
|---|---|---|
| days walked | 1 440 | 1 440 |
| kills of `serve` | 246 | 260 |
| connection drops, recovered | none injected | 23 of 23, the slowest after 513 ms |
| records at the end | 15 002 | 14 888 |
| head, verified through | 37 802 | 37 525 |
| deep checks | 23, each compared at three earlier positions | 23 |
| call p50 first → last / worst p99 (ms) | 7.3 → 8.5 / 29.5 | 13.7 → 15.8 / 117.2 |
| ingest p50 / worst p99 | 40.7 → 40.6 / 344.7 | 41.4 → 43.9 / 564.8 |
| upsert p50 / worst p99 | 8.8 → 8.3 / 34.2 | 21.9 → 14.9 / 78.5 |
| `serve`'s memory, first → last | 24.6 → 104.3 MB | 21.0 → 31.1 MB |

The p50s stay level through the day. A p99 above twice its median
comes in single hours spread over the day (on SQLite ingest's in hours
1, 3, 5, 14, 19 and 21; on PostgreSQL call's in 15 and 20), not as a
trend.

**`serve`'s memory on SQLite follows the lake, within bounds the
location sets.** It grew in every hour, where on PostgreSQL it levelled
off at about 31 MB, because on SQLite the projection's pages live in
`serve`'s own process: SQLite's page cache and the projection file read
through `mmap`. A `serve` four minutes after its start, on a soak lake whose
`projection.db` was 17.8 MB, held of its 42.7 MB 16.9 MB of the binary, 11.5 MB of
`projection.db` mapped, 10 MB of anonymous memory (the page cache) and
2.3 MB of heap. Each part has its ceiling in the location's
`SqliteTuning`: `writer_cache_kb` (64 MiB), `reader_cache_kb` (16 MiB a
reader) and `mmap_mb` (256 MiB), and the journal is checkpointed back
every `wal_autocheckpoint_pages` (20 000 pages, about 80 MiB);
`docs/hosting.md` says the same of `mmap_mb`. On PostgreSQL the same
pages are the database server's, and `serve` keeps only its own state.

A probe soak told the cache from a leak (lakelands#975): `serve`, started
again after each kill, grew from 22.9 to 50.8 MB in its first five starts
under the default tuning; with the root's tuning set to a 1 MiB writer
cache, a 256 KiB reader cache and `mmap_mb: 0`, its next five starts
held 29.3 to 34.4 MB, flat, of which 18.3 MB was the binary, while the
projection grew to 50 MB. A host that wants a smaller process sets those
lower; the reads then go to the disk instead.

`anon_kib`, `file_kib` and `size_bytes` were added to the hourly line
after these runs, so their reports carry `rss_kib` alone.

## The runs of 0.39.0

Release builds on log format 29, 24 hours, the defaults above, on two
cores each of a shared Linux machine, 2026-12-13 to 14 (lakelands#2080).
SQLite on develop `d127181b`; PostgreSQL on develop `010e22f1` with the
driver of pull request 2097, after a first run there ended in its first
hour on the driver's own fault (a connection drop's first write was not
sent again). Neither went red.

| | SQLite, seed 975 | PostgreSQL, seed 979 |
|---|---|---|
| days walked | 1 440 | 1 440 |
| kills of `serve` | 246 | 258 |
| connection drops, recovered | none injected | 23 of 23, the slowest after 521 ms |
| records at the end | 15 002 | 14 888 |
| head at the last check, verified through | 26 756 | 26 558 |
| deep checks | 23, each compared at three earlier positions | 23 |
| call p50 first → last / worst p99 (ms) | 4.3 → 4.0 / 74.8 | 11.7 → 10.3 / 36.2 |
| ingest p50 / worst p99 | 19.3 → 27.9 / 114.9 | 40.4 → 40.6 / 91.4 |
| upsert p50 / worst p99 | 5.8 → 3.6 / 8.3 | 18.3 → 13.4 / 32.6 |
| `serve`'s memory, first → last (MiB) | 36.7 → 72.6 | 38.1 → 46.3 |
| of it anonymous | 6.7 → 23.9 | 8.3 → 18.7 |
| of it file-backed | 30.0 → 48.7 | 29.7 → 27.6 |
| the lake's size, first check → end (MB) | 1.3 → 25.1 | 47.4 at the end |

The p50s show no trend. On PostgreSQL ingest's stays at 40.4 to 41.1 ms
in every hour; on SQLite it moves between 15.9 and 40.4 ms from hour to
hour, with a p99 of 41 to 47 ms in 21 of the 23 hours. The worst p99s
are single hours (on SQLite ingest's in hours 17 and 20 and call's in
20; on PostgreSQL ingest's in 10 and 14), and the machine ran other work
beside both.

**Memory.** The anonymous part levels off from hour 4 on both engines:
17.5 to 18.9 MiB on SQLite and 15.2 to 19 MiB on PostgreSQL, with single
hours above it (on SQLite 28.6 to 29.4 MiB in hours 10, 13 and 21 and
23.9 in the last; on PostgreSQL 23.4 to 24.3 MiB in hours 8, 13, 14 and
18). The file-backed part stays at 26 to 30 MiB on PostgreSQL and
follows the lake on SQLite, as in the runs of 0.14.0: it is the
projection read through `mmap`, and the hour that held 64.1 MiB of it
(21) came back to 49.1 MiB in the next.

**The size on PostgreSQL is the live schema's, read once at the end.**
The driver of these runs asked for the whole database, and the hourly
check's import copies stay in it beside the lake (SQLite removes its
copy), so its hourly `size_bytes` grew with the square of the hours, to
643 MB at hour 23, and says nothing of the lake. The live schema's
tables, with their indexes, held 47.4 MB after the run. The driver has
measured the lake's own schema since (lakelands#2118).
