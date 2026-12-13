#!/usr/bin/env bash
# The lean pre-push: what to run before a push, spelled as CI spells it,
# stopping at the first red. CI also runs the sqlite and pg engines and
# the whole nextest run; this is the part that is cheap and catches what
# CI turns red most often (clippy over tests/, the gates, the page).
# The clippy lines are the ones of .github/workflows/ci.yml; the gate
# `pre-push-matches-ci` keeps them equal.
# Usage: scripts/pre-push.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

CLIPPY=(
    "cargo clippy --workspace --all-targets --locked -- -D warnings"
    "cargo clippy -p lakelands-cli --no-default-features --all-targets --locked -- -D warnings"
)

step() { printf '\n== pre-push: %s\n' "$*"; }

step "cargo fmt --all --check"
cargo fmt --all --check
for line in "${CLIPPY[@]}"; do
    step "$line"
    bash -c "$line"
done
step "scripts/gates/all.sh"
LC_ALL=C scripts/gates/all.sh
step "scripts/conformance-page.py --check"
scripts/conformance-page.py --check
step "scripts/conformance.sh mem"
scripts/conformance.sh mem
printf '\npre-push: green\n'
