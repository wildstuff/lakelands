#!/usr/bin/env bash
# Writes the release notes for a tag: the titles of the pull requests
# merged since the previous tag, one per line. Titles are sentences in
# this repository, so the list reads as the changelog; there is no
# separate CHANGELOG file.
# Usage: scripts/release/notes.sh <tag>          (needs `gh` and GH_TOKEN)
#        scripts/release/notes.sh --pulls <tag>  (their numbers only; needs
#                                                 neither, for a rehearsal)
#        scripts/release/notes.sh --milestones   (checks the tree's
#                                                 milestones; needs neither)
#
# The notes of a minor release `vX.Y.0` open with its milestones: the
# lines of scripts/release/milestones as the tag holds it, under
# `## Milestones`, above everything else. The file names its release
# (`release X.Y.0`) and holds three to six lines, four or five as a
# rule, each `- <emoji> **Title.** One sentence.` The notes are not
# written without them, nor from a file that names another release or
# holds a line of another shape. `--milestones` applies the same rule to
# the working tree and the workspace version, so the pull request that
# moves the version to a new minor is red until it rewrites the file. A
# patch release has no milestones: it carries fixes only, and its notes
# begin with what it fixes (below).
#
# The previous tag is the nearest earlier `v*` tag; a release skips
# earlier pre-releases, so its notes cover everything since the last
# release. With no previous tag, every merged pull request is listed.
#
# The pull requests of a release are the merges on the first-parent path
# from the previous tag to the new one: what was merged into the branch
# the release is cut from. A patch release is cut from `main`, which took
# the previous tag by a merge, so that tag is not on the path; its pull
# requests are then the merges no earlier release tag reaches. The plain
# range `previous..tag` would list an older patch line's pull requests
# with them, reached through that merge.
#
# A patch release's own pull requests are the steps of its release and
# say nothing of what it fixes. Its tag's message does, so the notes of a
# `vX.Y.Z` with Z above 0 begin with it: from the line `What ... :` to
# the paragraph `At the tag:`, that line as the heading.
#
# Below the list, "Changes a host must make" since the previous tag
# (scripts/release/host-changes.sh, which needs cargo-semver-checks). The
# notes are not written without it: a release that breaks a host must say
# how.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

MILESTONES=scripts/release/milestones

# milestones <X.Y.Z>: reads the milestones file on standard input and
# prints the block for that version, or refuses. Bytes pass through
# untouched: the emoji is judged by its bytes in hex, so the rule reads
# the same under bash 3.2 and in any locale.
milestones() {
    local version="$1" line rest emoji hex shaped release="" n=0 lines=()
    refuse() { echo "notes: $MILESTONES: $*" >&2; exit 1; }
    case "$version" in *.0) ;; *) return 0 ;; esac
    while IFS= read -r line || [ -n "$line" ]; do
        case "$line" in
        '' | '#'*) continue ;;
        'release '*) release="${line#release }"; continue ;;
        '- '*) ;;
        *) refuse "not a milestone, a comment or the release line: $line" ;;
        esac
        rest="${line#- }"
        emoji="${rest%% *}"
        hex="$(printf '%s' "$emoji" | od -An -v -tx1 | tr -d ' \n')"
        # A sign outside ASCII and the Latin letters: its first byte
        # opens a sequence of three or four, and no byte is ASCII.
        [[ "$hex" =~ ^(e[2-9a-f]|f[0-4])([89a-f][0-9a-f])+$ ]] ||
            refuse "a milestone begins with one emoji: $line"
        # An empty title, an empty sentence and a second blank are
        # named first: the last pattern alone would take them.
        case "${rest#* }" in
        '**.'* | *'.** .' | *'.**  '*) shaped=false ;;
        '**'*'.** '*'.') shaped=true ;;
        *) shaped=false ;;
        esac
        $shaped || refuse "a milestone is \`- <emoji> **Title.** One sentence.\`: $line"
        lines+=("$line")
        n=$((n + 1))
    done
    [ "$release" = "$version" ] ||
        refuse "it names release ${release:-none}, and this one is $version: write the milestones of $version"
    { [ "$n" -ge 3 ] && [ "$n" -le 6 ]; } ||
        refuse "$n milestones for $version: a minor release names three to six, four or five as a rule"
    echo "## Milestones"
    echo
    printf '%s\n' "${lines[@]}"
    echo
}

if [ "${1:-}" = "--milestones" ]; then
    workspace="$(sed -n '/^\[workspace\.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p;}' Cargo.toml)"
    [ -f "$MILESTONES" ] || { echo "notes: $MILESTONES: there is no such file" >&2; exit 1; }
    milestones "$workspace" < "$MILESTONES" > /dev/null
    case "$workspace" in
    *.0) echo "notes: the milestones of $workspace stand" ;;
    *) echo "notes: $workspace is a patch release and has no milestones" ;;
    esac
    exit 0
fi

only_pulls=false
[ "${1:-}" != "--pulls" ] || { only_pulls=true; shift; }
tag="${1:?usage: notes.sh [--pulls | --milestones] <tag>}"

match='v*'
exclude=()
[[ "$tag" == *-* ]] || exclude=(--exclude 'v*-*')
previous="$(git describe --tags --abbrev=0 --match "$match" ${exclude[@]+"${exclude[@]}"} "$tag^" 2>/dev/null || true)"

# The numbers of the release's pull requests, oldest first. A merge
# subject reads `#N` (GitHub's own) or `<repo>#N` (gate 9 keeps a bare
# `#N` out of this repository's subjects).
pulls() {
    local revs=("$tag") earlier
    if [ -n "$previous" ] && git rev-list --first-parent "$tag" |
        grep -qx "$(git rev-parse "$previous^{commit}")"; then
        revs=(--first-parent "$previous..$tag")
    elif [ -n "$previous" ]; then
        revs+=(--not)
        while IFS= read -r earlier; do
            [ "$earlier" = "$tag" ] || { [ ${#exclude[@]} -gt 0 ] && [[ "$earlier" == *-* ]]; } ||
                revs+=("$earlier")
        done < <(git tag -l "$match" --merged "$tag")
    fi
    git log --merges --reverse --format=%s "${revs[@]}" |
        sed -n 's/^Merge pull request [^ #]*#\([0-9]*\) from .*/\1/p'
}
if $only_pulls; then
    pulls
    exit 0
fi
repo="${GITHUB_REPOSITORY:-$(gh repo view --json nameWithOwner -q .nameWithOwner)}"

# A pre-release rehearses its release, milestones too.
version="${tag#v}"
version="${version%%-*}"
held="$(git show "$tag:$MILESTONES" 2>/dev/null || true)"
block="$(printf '%s\n' "$held" | milestones "$version")"
[ -z "$block" ] || printf '%s\n\n' "$block"

if [[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[1-9] ]]; then
    git tag -l --format='%(contents)' "$tag" | awk '
        /^At the tag:/ || /^Signed-off-by:/ { exit }
        !on && /^What .*:$/ { on = 1; sub(/:$/, ""); print "## " $0; print ""; next }
        on { print }'
fi

if [ -n "$previous" ]; then since="since $previous"; else since="to date"; fi
echo "Pull requests merged $since:"
echo
n=0
while read -r number; do
    title="$(gh api "repos/$repo/pulls/$number" --jq .title)"
    printf -- '- %s (%s#%s)\n' "$title" "${repo#*/}" "$number"
    n=$((n + 1))
done < <(pulls)
[ "$n" -gt 0 ] || echo "- No pull requests were merged."

echo
if [ -n "$previous" ]; then
    scripts/release/host-changes.sh "$previous" | sed '1s/^/## /; 1s/:$//'
else
    echo "## Changes a host must make"
    echo
    echo "- None to name: this is the first release."
fi
