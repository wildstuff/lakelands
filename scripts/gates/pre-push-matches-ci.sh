#!/usr/bin/env bash
# Gate 20 — pre-push-matches-ci.
#
# `scripts/pre-push.sh` is the local check before a push, and it must
# run clippy as CI does (`--all-targets` compiles tests/, which a bare
# clippy does not). Red when the `cargo clippy` commands of the
# `run:` lines of `.github/workflows/ci.yml` are not, in order and
# character for character, the strings of the script's `CLIPPY` array.
. "$(dirname "$0")/lib.sh"

CI=.github/workflows/ci.yml
SCRIPT=scripts/pre-push.sh
[ -f "$CI" ] && [ -f "$SCRIPT" ] || die "$CI or $SCRIPT is missing"

ci="$(sed -n -E 's/^ *- run: (cargo clippy .*)$/\1/p' "$CI")"
local_="$(sed -n -E 's/^    "(cargo clippy [^"]*)"$/\1/p' "$SCRIPT")"
[ -n "$ci" ] || die "$CI has no cargo clippy line"

if [ "$ci" != "$local_" ]; then
    fail "the clippy lines of $SCRIPT differ from $CI"
    diff <(printf '%s\n' "$ci") <(printf '%s\n' "$local_") | sed 's/^/    /' >&2 || true
fi
verdict "$(printf '%s\n' "$ci" | wc -l | tr -d ' ') clippy lines"
