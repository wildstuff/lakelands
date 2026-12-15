#!/usr/bin/env bash
# Holds scripts/release/surface-baseline.sh to a throwaway repository: a
# baseline older than the newest minor tag is spent (exit 0, with a notice);
# one that is no tag, or newer than the newest, is refused (exit 1); a current
# one passes; a pre-release tag at HEAD (a rehearsal of the next minor)
# and a patch tag are not the newest minor; a release tag at HEAD does
# not count, so its own commit answers to the release before it; a
# repository with no minor tag cannot run (exit 2). It needs neither `gh`
# nor a network.
# Usage: scripts/release/surface-baseline-test.sh
set -euo pipefail
repo="$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q .
git config user.email t@example.invalid
git config user.name t
mkdir -p scripts/release
cp "$repo/scripts/release/surface-baseline.sh" "$repo/scripts/release/surface-lib.sh" scripts/release/
baseline() { printf 'baseline %s\n' "$1" > scripts/release/surface-accepted; }
commit() { git add -A; git commit -q -m "$1"; }
change() { date +%s%N >> churn; commit "$1"; }
fail() { # A pre-release or patch tag is no baseline, whatever it sorts as.
baseline v0.4.0-rc.1; commit pre
expect 1 "a pre-release baseline is refused"
# The lookup takes a revision: surface-fresh.sh asks it of origin/develop.
. scripts/release/surface-lib.sh
[ "$(newest_minor_tag v0.4.0)" = v0.3.0 ] || fail "newest_minor_tag v0.4.0 is not v0.3.0 (the tag's own commit answers to the release before)"
[ "$(newest_minor_tag HEAD)" = v0.4.0 ] || fail "newest_minor_tag HEAD is not v0.4.0"

echo "surface-baseline-test: $*" >&2; exit 1; }
# expect <status> <what>: the script's exit status
expect() {
    local want="$1" status=0
    scripts/release/surface-baseline.sh >/dev/null 2>&1 || status=$?
    [ "$status" -eq "$want" ] || fail "$2: exit $status, not $want"
}

baseline v0.1.0; commit start
expect 2 "no minor tag"

git tag -a v0.1.0 -m r
expect 2 "the only minor tag is at HEAD, the release being cut"
change patch; git tag -a v0.1.1 -m r
expect 0 "baseline is the newest minor tag (a patch tag is not a minor)"

change next; git tag -a v0.2.0 -m r
expect 0 "the minor tag v0.2.0 at HEAD is the release being cut"
change after-v0.2.0
expect 0 "the baseline v0.1.0 is older than the minor tag v0.2.0: spent"
scripts/release/surface-baseline.sh 2>&1 | grep -Fq "spent, ignored" || fail "no spent notice"

baseline v0.2.0; commit bump
expect 0 "baseline v0.2.0 is current"

# A rehearsal of the next minor, with the baseline still the last release.
git tag -a v0.3.0-rc.1 -m r
expect 0 "an rc tag at HEAD is ignored"
baseline v0.1.0; commit stale
git tag -d v0.3.0-rc.1 >/dev/null; git tag -a v0.3.0-rc.1 -m r
expect 0 "an rc tag at HEAD does not change which release is newest: stale is spent"
baseline v0.9.0; commit future
expect 1 "a baseline newer than the newest minor tag"
baseline v0.1.5; commit notag
expect 1 "a baseline that is no tag"
baseline v0.1.0; commit stale-again

# The release's own commit: the tag at HEAD is the release being cut.
baseline v0.2.0; commit bump2
git tag -a v0.3.0 -m r
expect 0 "a minor tag at HEAD is the release being cut"
change after
expect 0 "after the tag stands, the baseline v0.2.0 is spent, not refused"

# A patch release's step 1: a branch starts at the tag and merges the
# other line by `-s ours`; the head is one commit above the tag with the
# tag's tree, and answers as the tag does.
baseline v0.3.0; commit bump3
git tag -a v0.4.0 -m r
git switch -q -c main-line v0.3.0
change "an earlier patch"; git tag -a v0.3.1 -m r
git switch -q -c takes-v0.4.0 v0.4.0
git merge -q -s ours --no-edit main-line
git diff --quiet v0.4.0 HEAD || fail "the ours-merge changed the tree"
expect 0 "an ours-merge with the tree of v0.4.0 answers to the tag's own baseline"
change "one change more"
expect 0 "a head that differs from the tag's tree answers to the tag: v0.3.0 baseline is spent"
baseline v0.5.0; commit future2
expect 1 "a baseline newer than the tag"

echo "surface-baseline-test: a stale baseline is spent, a baseline that is no release is refused"
