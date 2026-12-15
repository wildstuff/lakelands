#!/usr/bin/env bash
# Sourced by surface-baseline.sh and surface-held.sh.
# newest_minor_tag [<rev>]: (HEAD when omitted) prints the newest minor release on the branch,
# `vX.Y.0` with no suffix, merged into HEAD, skipping a tag whose tree is
# HEAD's: a patch release's step 1 merges `main` into the tag by `-s ours`,
# which carries the release without changing it (docs/development.md, A
# patch release). A tag that points at HEAD is the release being cut, so
# its own commit answers to the release before it. Prints nothing and
# returns 1 when there is none (fetch the tags).
newest_minor_tag() {
    local head_tree tag
    local rev="${1:-HEAD}"
    head_tree="$(git rev-parse "$rev^{tree}")"
    while IFS= read -r tag; do
        [ "$(git rev-parse "$tag^{tree}")" = "$head_tree" ] && continue
        printf '%s\n' "$tag"; return 0
    done < <(git tag --merged "$rev" --sort=-v:refname | grep -E '^v[0-9]+\.[0-9]+\.0$' || true)
    return 1
}
