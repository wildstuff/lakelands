#!/usr/bin/env python3
"""The sync primitives an append, a lease and a settle could use, timed.

Measures what `docs/decisions/132-an-append-flushes-the-disk-once-and-a-clean-open-flushes-nothing.md`
weighs, on the machine and filesystem it runs on: one file, a segment and
its index as a pair, and the lease file. It writes what the SQLite engine
writes at each step (a 4 KiB group to the segment, a 128-byte index run,
an 80-byte lease record) and times the write and the sync together.

    python3 scripts/sync-bench.py <scratch dir on the disk to measure> [iterations]

Each case runs `iterations` times (default 200) after 10 unmeasured ones,
on files of its own, and prints the median, the 10th and the 90th
percentile in microseconds. Run it five times or more and note `uptime`
beside each run. It asserts nothing and removes its files.

"full" is what Rust's `File::sync_data` issues, which is what the engine
calls: `fcntl(F_FULLFSYNC)` on macOS, `fdatasync` on Linux. The cases
named for `F_FULLFSYNC` or `F_BARRIERFSYNC` run on macOS only; the case
named for `fdatasync` runs on Linux only.
"""

import fcntl
import os
import statistics
import sys
import time
from concurrent.futures import ThreadPoolExecutor

DARWIN = sys.platform == "darwin"
F_BARRIERFSYNC = 85  # <sys/fcntl.h> on macOS; Python's fcntl does not name it
SEGMENT, INDEX = b"s" * 4095 + b"\n", b"i" * 127 + b"\n"
LEASE = b'{"fence":12,"holder":"writer","imported":0,"import_fence":0}'.ljust(80)


def full(fd):
    if DARWIN:
        fcntl.fcntl(fd, fcntl.F_FULLFSYNC)
    else:
        os.fdatasync(fd)


def barrier(fd):
    fcntl.fcntl(fd, F_BARRIERFSYNC)


def timed(dir, name, iterations, files, step):
    paths = [os.path.join(dir, f"{name}.{i}") for i in range(files)]
    fds = [os.open(p, os.O_RDWR | os.O_CREAT | os.O_TRUNC, 0o644) for p in paths]
    for fd in fds:
        full(fd)
    took = []
    for i in range(iterations + 10):
        start = time.perf_counter_ns()
        step(*fds)
        if i >= 10:
            took.append((time.perf_counter_ns() - start) / 1000)
    for fd, p in zip(fds, paths):
        os.close(fd)
        os.remove(p)
    q = statistics.quantiles(took, n=10)
    print(f"{name:44} median {statistics.median(took):8.0f}  p10 {q[0]:8.0f}  p90 {q[-1]:8.0f}")


def main():
    dir = sys.argv[1]
    iterations = int(sys.argv[2]) if len(sys.argv) > 2 else 200
    os.makedirs(dir, exist_ok=True)
    pool = ThreadPoolExecutor(1)

    def beside(seg_sync, idx_sync):
        # The engine's put: the segment's sync on a second thread, the
        # index's on the caller, both waited for.
        def step(seg, idx):
            os.write(seg, SEGMENT)
            os.write(idx, INDEX)
            other = pool.submit(seg_sync, seg)
            idx_sync(idx)
            other.result()

        return step

    def after(seg_sync, idx_sync):
        def step(seg, idx):
            os.write(seg, SEGMENT)
            os.write(idx, INDEX)
            seg_sync(seg)
            idx_sync(idx)

        return step

    def lease(sync, truncate=True):
        def step(fd):
            if truncate:
                os.ftruncate(fd, 0)
                os.pwrite(fd, LEASE, 0)
            else:
                os.pwrite(fd, LEASE, 0)
            if sync:
                sync(fd)

        return step

    cases = [
        ("one file: write, no sync", 1, lambda f: os.write(f, SEGMENT)),
        ("one file: fsync", 1, lambda f: (os.write(f, SEGMENT), os.fsync(f))),
        ("one file: full", 1, lambda f: (os.write(f, SEGMENT), full(f))),
    ]
    if DARWIN:
        cases.append(("one file: F_BARRIERFSYNC", 1, lambda f: (os.write(f, SEGMENT), barrier(f))))
    else:
        cases.append(("one file: fdatasync", 1, lambda f: (os.write(f, SEGMENT), os.fdatasync(f))))
    cases += [
        ("pair: full beside full (today)", 2, beside(full, full)),
        ("pair: full after full", 2, after(full, full)),
        ("pair: fsync then full of the index", 2, after(os.fsync, full)),
        ("pair: fsync beside fsync, then full of index", 2,
         lambda s, i: (beside(os.fsync, os.fsync)(s, i), full(i))),
        ("one file carrying both: full", 1, lambda f: (os.write(f, SEGMENT + INDEX), full(f))),
    ]
    if DARWIN:
        cases += [
            ("pair: F_BARRIERFSYNC then full of the index", 2, after(barrier, full)),
            ("pair: F_BARRIERFSYNC after F_BARRIERFSYNC", 2, after(barrier, barrier)),
        ]
    cases += [
        ("lease: truncate, write, full (today)", 1, lease(full)),
        ("lease: truncate, write, no sync", 1, lease(None)),
        ("lease: write in place, full", 1, lease(full, truncate=False)),
        ("lease: write in place, fsync", 1, lease(os.fsync, truncate=False)),
    ]
    if DARWIN:
        cases.append(("lease: write in place, F_BARRIERFSYNC", 1, lease(barrier, truncate=False)))
    print(f"{sys.platform}, {iterations} iterations a case, microseconds of write and sync")
    for name, files, step in cases:
        timed(dir, name, iterations, files, step)
    pool.shutdown()


if __name__ == "__main__":
    main()
