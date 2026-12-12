#!/usr/bin/env bash
# Refuses a scripts/release/surface-accepted whose baseline is not the
# newest minor release on the branch: `vX.Y.0`, no suffix, merged into
# HEAD. A tag that points at HEAD is the release being cut and does not
# count, so the release's own commit answers to the release before it.
# So does a tag whose tree is HEAD's: a patch release's step 1 merges
# `main` into the tag by `-s ours`, which carries the release without
# changing it (docs/development.md, A patch release).
# After a minor tag stands the next pull request sets the baseline to it
# and empties the list (docs/development.md, Releasing;
# docs/decisions/056-the-host-surface-changes-by-one-release-of-deprecation.md).
# Usage: scripts/release/surface-baseline.sh   (needs the tags: fetch-depth 0)
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

LIST=scripts/release/surface-accepted
baseline="$(awk '$1 == "baseline" { print $2; exit }' "$LIST")"
[ -n "$baseline" ] || { echo "surface-baseline: cannot run: $LIST names no baseline" >&2; exit 2; }

head_tree="$(git rev-parse 'HEAD^{tree}')"
newest=""
while IFS= read -r tag; do
    [ "$(git rev-parse "$tag^{tree}")" = "$head_tree" ] && continue
    newest="$tag"; break
done < <(git tag --merged HEAD --sort=-v:refname | grep -E '^v[0-9]+\.[0-9]+\.0$' || true)
[ -n "$newest" ] || { echo "surface-baseline: cannot run: no minor tag is merged into HEAD (fetch the tags)" >&2; exit 2; }

if [ "$baseline" != "$newest" ]; then
    echo "surface-baseline: $LIST names baseline $baseline, but the newest minor release on this branch is $newest: set the baseline to $newest and empty the list" >&2
    exit 1
fi
echo "surface-baseline: the baseline $baseline is the newest minor release"
