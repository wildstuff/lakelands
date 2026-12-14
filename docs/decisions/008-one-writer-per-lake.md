# 008 — One writer per lake, enforced by a lease with a fencing token

## What is decided

A lake has exactly one writing process at a time. The writer holds a
lease in the lake's location, and the lease carries a fencing token
that increases each time a new writer takes it over. Every append is
checked against the current token; an append made under an older token
is refused.

The store takes the lease as it opens a lake for writing, so a second
process that opens the lake for writing fails at once, with an error
that says the lake is held by another writer. At the engine seam,
opening never takes the lease: `open` succeeds, and it is `take_lease`
that fails at once, naming the holder (`docs/seams.md` §Engine, `open`
and `take_lease`). Any number of processes may open the lake read-only.

The writer may renew its own lease in place: a take by the handle that
holds the lease, for the same holder, answers a fence greater than
every fence before, imported ones included, and the lease is never free
in between, so no other process can take the lake while it is renewed.
The lease it renewed is stale from then on. A handle whose lease was
lost is not handed a new one by its holder's take: that take is refused
as stale, so the writer learns it lost the lake rather than renewing over
another's appends. A renewal is what an import
needs once it has carried another lake's fences into the log: its own
events must be written under a fence above them, by the same writer,
without letting the lake go.

## Why

A hash-chained log has a single order, and two writers appending to it
would fork it. A lock with a bounded wait does not prevent that: a
writer that stalls past its lock, then wakes up, can still append after
someone else took over. The fencing token closes that gap, because the
late writer's token is stale by the time it tries.

Failing fast and legibly is the other half. A process that waits
silently for a lock looks like a hang; one that says "this lake has a
writer already" tells the operator what to do.

## What it is not

- It is not one writer per process. One process may hold the leases of
  many lakes and write to all of them.
- It is not a limit on concurrent callers. Many principals write to one
  lake through its one writer; the writer orders their appends.
- It is not replication. A standby that takes the lease once the writer
  is gone is
  `docs/decisions/076-a-lake-keeps-one-writer-and-a-dataset-that-outgrows-it-becomes-several-lakes.md`;
  the lease is what makes it safe: the standby's fence is greater than
  every earlier one, so the old writer's next append is refused.

## How it came to be

- The first version said that a second writer fails when it opens the
  lake.
- Corrected on 2026-09-25: the refusal is at the lease. Through the
  store that is the open; at the engine seam `open` succeeds and
  `take_lease` refuses.
- Extended on 2026-12-14 (lakelands#2117): the holder renews its lease
  in place. An import that gave the lease up and took it again to rise
  above the fences it carried left a moment in which another opener
  could take the lake, and the import then failed with its log carried
  but its block not written.
