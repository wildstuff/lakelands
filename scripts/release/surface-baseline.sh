#!/usr/bin/env bash
# Refuses a scripts/release/surface-accepted whose baseline is not the
# newest minor release on the branch: `vX.Y.0`, no suffix, merged into
# HEAD. A tag that points at HEAD is the release being cut and does not
# count, so the release's own commit answers to the release before it.
# After a minor tag stands the next pull request sets the baseline to it
# and empties the list (docs/development.md, Releasing;
# docs/decisions/056-the-host-surface-changes-by-one-release-of-deprecation.md).
# Usage: scripts/release/surface-baseline.sh   (needs the tags: fetch-depth 0)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

LIST=scripts/release/surface-accepted
baseline="$(awk '$1 == "baseline" { print $2; exit }' "$LIST")"
[ -n "$baseline" ] || { echo "surface-baseline: cannot run: $LIST names no baseline" >&2; exit 2; }

newest="$(git tag --merged HEAD --sort=-v:refname | grep -Fvx -f <(git tag --points-at HEAD) |
    grep -E '^v[0-9]+\.[0-9]+\.0$' | head -n1 || true)"
[ -n "$newest" ] || { echo "surface-baseline: cannot run: no minor tag is merged into HEAD (fetch the tags)" >&2; exit 2; }

if [ "$baseline" != "$newest" ]; then
    echo "surface-baseline: $LIST names baseline $baseline, but the newest minor release on this branch is $newest: set the baseline to $newest and empty the list" >&2
    exit 1
fi
echo "surface-baseline: the baseline $baseline is the newest minor release"
