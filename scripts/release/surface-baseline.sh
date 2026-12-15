#!/usr/bin/env bash
# Checks the `baseline` line of scripts/release/surface-accepted against the
# newest minor release on the branch (surface-lib.sh, newest_minor_tag). The
# release is the baseline the host surface is judged against; the line says
# which release the entries below it were accepted against. A line naming an
# older release means the entries are spent: exit 0 with a notice, and
# surface-held.sh ignores them. A line naming a tag that does not exist, or
# one newer than the newest, exits 1.
# (docs/development.md, Releasing;
# docs/decisions/056-the-host-surface-changes-by-one-release-of-deprecation.md).
# Usage: scripts/release/surface-baseline.sh   (needs the tags: fetch-depth 0)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

LIST=scripts/release/surface-accepted
baseline="$(awk '$1 == "baseline" { print $2; exit }' "$LIST")"
[ -n "$baseline" ] || { echo "surface-baseline: cannot run: $LIST names no baseline" >&2; exit 2; }

. scripts/release/surface-lib.sh
newest="$(newest_minor_tag)" ||
    { echo "surface-baseline: cannot run: no minor tag is merged into HEAD (fetch the tags)" >&2; exit 2; }

if ! [[ "$baseline" =~ ^v[0-9]+\.[0-9]+\.0$ ]]; then
    echo "surface-baseline: $LIST names baseline $baseline, which is not a minor release vX.Y.0" >&2
    exit 1
fi
if [ "$baseline" != "$newest" ]; then
    if git rev-parse -q --verify "refs/tags/$baseline" >/dev/null &&
        [ "$(printf '%s\n%s\n' "$baseline" "$newest" | sort -V | tail -n 1)" = "$newest" ]; then
        echo "surface-baseline: $LIST lists entries for $baseline; the newest release is $newest: spent, ignored"
        exit 0
    fi
    echo "surface-baseline: $LIST names baseline $baseline, which is no release older than the newest minor release $newest on this branch" >&2
    exit 1
fi
echo "surface-baseline: the baseline $baseline is the newest minor release"
