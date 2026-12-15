#!/usr/bin/env bash
# Holds scripts/release/surface-fresh.sh to a throwaway repository and a stub
# `gh`: a CI run made before the newest minor release tag of develop was cut
# is stale (exit 1), since the tag moved the baseline without a commit; a run
# made after it is fresh (exit 0). It needs neither `gh` nor a network.
# Usage: scripts/release/surface-fresh-test.sh
set -euo pipefail
repo="$(git rev-parse --show-toplevel)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail() { echo "surface-fresh-test: $*" >&2; exit 1; }
git init -q --bare "$work/origin.git"
git clone -q "$work/origin.git" "$work/w" 2>/dev/null
cd "$work/w"
git config user.email t@example.invalid
git config user.name t
git switch -q -c develop
mkdir -p scripts/release crates/lakelands-api/src "$work/bin"
cp "$repo/scripts/release/surface-fresh.sh" "$repo/scripts/release/surface-lib.sh" scripts/release/
# The stub answers the three `gh` calls with a green run created at $RUN_AT.
cat > "$work/bin/gh" <<'S'
#!/usr/bin/env bash
case "$1 $2" in
    "pr view") echo branch ;;
    "run list") echo "7 $RUN_AT completed" ;;
    "run view") echo success ;;
esac
S
chmod +x "$work/bin/gh"
export PATH="$work/bin:$PATH"
at() { GIT_AUTHOR_DATE="$1" GIT_COMMITTER_DATE="$1" "${@:2}"; }
echo a > crates/lakelands-api/src/lib.rs
git add -A
at 2020-01-01T00:00:00Z git commit -q -m surface
at 2020-02-01T00:00:00Z git tag -a v0.1.0 -m r
echo b >> crates/lakelands-api/src/lib.rs; git add -A
at 2020-03-01T00:00:00Z git commit -q -m surface2
git push -q origin develop --tags 2>/dev/null
status() { local s=0; "$@" >/dev/null 2>&1 || s=$?; echo "$s"; }
run() { RUN_AT="$1" scripts/release/surface-fresh.sh 1; }

[ "$(status run 2020-04-01T00:00:00Z)" = 0 ] || fail "a run after the tag and the last surface change is not fresh"
# A release v0.2.0 is cut on develop at 2020-05-01; no surface file changes.
git commit -q --allow-empty -m next --date=2020-04-15T00:00:00Z
at 2020-05-01T00:00:00Z git tag -a v0.2.0 -m r
echo c > churn; git add -A; git commit -q -m after
git push -q origin develop --tags 2>/dev/null
[ "$(status run 2020-04-20T00:00:00Z)" = 1 ] || fail "a run made before the new tag v0.2.0 is not stale"
out="$(run 2020-04-20T00:00:00Z 2>&1 || true)"
grep -Fq "predates the release v0.2.0" <<<"$out" || fail "no notice naming the tag"
[ "$(status run 2020-06-01T00:00:00Z)" = 0 ] || fail "a run made after the tag is not fresh"
echo "surface-fresh-test: a run older than the newest release tag is stale"
