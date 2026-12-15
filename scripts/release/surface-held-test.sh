#!/usr/bin/env bash
# Holds the judgement of scripts/release/surface-held.sh to a fixture
# (scripts/release/fixtures/surface-held/): the tool's report of two
# crates, the list and a release's tree, read as text and never built.
# It needs no tag and no cargo-semver-checks.
#
# The fixture's rows, let through: a variant added, a tuple variant's
# field added, a variant's number moved in the enum that gained it, its
# place in a derived order moved there (a warning, read as a failure), a door
# the release marked `#[deprecated]` over several lines and then removed,
# a door the list names, an enum the list names as hidden, a function's signature the list names (from
# host-changes.sh's own checks), and a constant the list names by its
# file. Refused: a variant's number moved in an enum that gained none, its
# place in a derived order moved there, a
# door removed with no deprecation, the listed door's parameters changed
# (the list names its removal, not this lint), an enum the list names as
# hidden turned non-exhaustive too (the list names the one lint), a constant of the same
# name in another file, a field's type changed in place, and a line of
# the list that no change answers. The judgement exits 1.
#
# Then the list's `baseline` line against the newest release (the fifth
# argument): a list for an older release is spent and ignored, whatever it
# names. Over an addition-only report the judgement passes (exit 0) and
# says so; over a report of a removal the spent list used to answer, it
# refuses (exit 1). A list for the newest release judges as above.
# Usage: scripts/release/surface-held-test.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

dir=scripts/release/fixtures/surface-held
status=0
got="$(scripts/release/surface-held.sh --judge "$dir/report.txt" "$dir/list.txt" "$dir/tree")" || status=$?
if [ "$status" -ne 1 ]; then
    printf '%s\n' "$got" >&2
    echo "surface-held-test: the judgement exited $status, not 1" >&2
    exit 1
fi
if diff <(printf '%s\n' "$got") "$dir/expected.txt"; then
    echo "surface-held-test: the judgement is the fixture's ($(wc -l < "$dir/expected.txt" | tr -d ' ') lines)"
else
    echo "surface-held-test: the judgement differs from $dir/expected.txt (<: judged, >: expected)" >&2
    exit 1
fi

# A stale list: the newest release is v0.2.0, the list is for v0.1.0.
judge() { scripts/release/surface-held.sh --judge "$dir/$1" "$dir/list.txt" "$dir/tree" "$2" 2>&1; }
status=0
got="$(judge report-additions.txt v0.2.0)" || status=$?
[ "$status" -eq 0 ] || { printf '%s\n' "$got" >&2; echo "surface-held-test: a spent list over an addition-only report exited $status, not 0" >&2; exit 1; }
grep -Fq 'lists entries for v0.1.0; the newest release is v0.2.0: spent, ignored' <<<"$got" ||
    { printf '%s\n' "$got" >&2; echo "surface-held-test: no spent notice" >&2; exit 1; }
grep -Fq 'The host surface against v0.2.0:' <<<"$got" ||
    { printf '%s\n' "$got" >&2; echo "surface-held-test: not judged against the newest release v0.2.0" >&2; exit 1; }
status=0
got="$(judge report-breaking.txt v0.2.0)" || status=$?
[ "$status" -eq 1 ] || { printf '%s\n' "$got" >&2; echo "surface-held-test: a spent list answered a removal (exit $status, not 1)" >&2; exit 1; }
grep -Fq 'function lakelands_api::named_fn (function_signature_changed): neither an addition' <<<"$got" ||
    { printf '%s\n' "$got" >&2; echo "surface-held-test: the removal is not refused for want of an entry" >&2; exit 1; }
# The same report under a current list is answered by its line.
status=0
got="$(judge report-breaking.txt v0.1.0)" || status=$?
[ "$status" -eq 1 ] && grep -Fq 'gone_long_ago (function_missing): a line of' <<<"$got" && ! grep -Fq 'named_fn (function_signature_changed): neither' <<<"$got" ||
    { printf '%s\n' "$got" >&2; echo "surface-held-test: a current list did not answer its line" >&2; exit 1; }
echo "surface-held-test: a spent list is ignored, a current one answers (3 cases)"
