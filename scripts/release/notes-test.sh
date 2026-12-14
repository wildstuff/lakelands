#!/usr/bin/env bash
# Holds `scripts/release/notes.sh --pulls` to a throwaway repository: a
# tag, then two pull requests merged after it, one with GitHub's own
# subject (`Merge pull request #N from …`) and one with this repository's
# (`Merge pull request <repo>#N from …`). Both numbers are listed, oldest
# first.
#
# Then the milestones of a minor release (scripts/release/milestones):
# the notes open with them, byte for byte as the tag holds them, an
# emoji of two code points among them; a patch release has none; a
# pre-release rehearses its release's. Refused, and nothing written: a
# file that names another release, no file, fewer than three milestones,
# more than six, and a line of another shape (no emoji, a Latin letter
# for one, no bold title, a title without its full stop, no sentence).
# `gh` and host-changes.sh are stand-ins here, so the whole of the notes
# is read. It needs neither `gh` nor a network.
# Usage: scripts/release/notes-test.sh
set -euo pipefail
script="$(git rev-parse --show-toplevel)/scripts/release/notes.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q -b develop .
git config user.name test
git config user.email test@example.com
git config commit.gpgsign false
git config tag.gpgsign false
git commit -q --allow-empty -m base
git tag v0.1.0
merge() { # <branch> <subject>
    git switch -q -c "$1"
    git commit -q --allow-empty -m "work $1"
    git switch -q develop
    git merge -q --no-ff "$1" -m "$2"
}
merge one 'Merge pull request #7 from owner/one'
merge two 'Merge pull request lakelands#12 from owner/two'
git tag v0.2.0
got="$("$script" --pulls v0.2.0)"
if [ "$got" = "$(printf '7\n12')" ]; then
    echo "notes-test: both subject forms are read (7, 12)"
else
    echo "notes-test: expected 7 and 12, got:" >&2
    printf '%s\n' "$got" >&2
    exit 1
fi

fail() { echo "notes-test: $*" >&2; exit 1; }
mkdir -p bin scripts/release
cat > bin/gh <<'GH'
#!/bin/sh
echo "The title of ${2##*/}"
GH
cat > scripts/release/host-changes.sh <<'HOST'
#!/bin/sh
printf 'Changes a host must make, since %s:\n\n- None.\n' "$1"
HOST
chmod +x bin/gh scripts/release/host-changes.sh
export PATH="$work/bin:$PATH" GITHUB_REPOSITORY=owner/lakelands
file=scripts/release/milestones
version() { printf '[workspace.package]\nversion = "%s"\n' "$1" > Cargo.toml; }
# The emoji are written by their bytes, so no editor and no locale stands
# between this file and what is compared: a key (four bytes), a warning
# sign with its variation selector (six), a magnifying glass (four).
key="$(printf '\360\237\224\221')"
warning="$(printf '\342\232\240\357\270\217')"
glass="$(printf '\360\237\224\216')"
good() { # <version>
    printf '# a comment\nrelease %s\n\n' "$1" > "$file"
    printf -- '- %s **A key lives with its delivery.** An erase destroys the key it empties.\n' "$key" >> "$file"
    printf -- '- %s **Log format 2.** A lake of format 1 is not read; `head()` says which.\n' "$warning" >> "$file"
    printf -- '- %s **A read is judged first.** It answers by the gate'"'"'s rule.\n' "$glass" >> "$file"
}
commit() { git add -A; git commit -q -m "$1"; }
# refused <what> [tag]: the notes (of the tag, or the tree's check) are
# refused, with nothing on standard output.
refused() {
    local out status=0
    if [ -n "${2:-}" ]; then out="$("$script" "$2" 2>/dev/null)" || status=$?
    else out="$("$script" --milestones 2>/dev/null)" || status=$?; fi
    [ "$status" -eq 1 ] || fail "$1: exit $status, not 1"
    [ -z "$out" ] || fail "$1: refused, yet it wrote: $out"
}

# A minor release: the block is first, and its lines are the file's.
version 0.3.0; good 0.3.0; commit "release 0.3.0"; git tag v0.3.0
"$script" v0.3.0 > notes.md
[ "$(sed -n 1p notes.md)" = "## Milestones" ] || fail "the notes of v0.3.0 do not open with the milestones: $(sed -n 1p notes.md)"
grep '^- ' "$file" > want
sed -n 3,5p notes.md | cmp -s - want || fail "the milestones of v0.3.0 are not the file's lines, byte for byte"
[ "$(sed -n 4p notes.md | od -An -v -tx1 | tr -d ' \n' | cut -c1-16)" = 2d20e29aa0efb88f ] ||
    fail "the warning sign lost a byte on its way into the notes"
[ "$(sed -n 7p notes.md)" = "Pull requests merged since v0.2.0:" ] || fail "the list does not follow the milestones: $(sed -n 7p notes.md)"
grep -qx -- '- The title of 12 (lakelands#12)' notes.md && fail "v0.3.0 lists a pull request of v0.2.0"
grep -q '^## Changes a host must make, since v0.2.0$' notes.md || fail "the notes of v0.3.0 lost the host's changes"
"$script" --milestones > /dev/null || fail "the tree's milestones of 0.3.0 are refused"

# A pre-release rehearses them; a patch release has none, and the file
# it inherits, which names the minor, does not stop it.
git tag v0.3.0-rc.1
[ "$("$script" v0.3.0-rc.1 | sed -n 1p)" = "## Milestones" ] || fail "a pre-release does not rehearse the milestones"
version 0.3.1; commit "release 0.3.1"; git tag v0.3.1
[ "$("$script" v0.3.1 | sed -n 1p)" = "Pull requests merged since v0.3.0:" ] || fail "a patch release's notes do not begin with its list"
"$script" --milestones > /dev/null || fail "a patch version is held to milestones"

# The refusals. Each starts from the good file, so one thing is wrong.
version 0.4.0
refused "the file still names 0.3.0"
commit "0.4.0 with the milestones of 0.3.0"; git tag v0.4.0
refused "the tag's file names 0.3.0" v0.4.0
git rm -q "$file"; commit "no milestones"; git tag v0.4.0-rc.1
refused "the tag holds no file" v0.4.0-rc.1
refused "the tree holds no file"
good 0.4.0; "$script" --milestones > /dev/null || fail "the good file of 0.4.0 is refused"
good 0.4.0; sed -i.bak '$d' "$file"
refused "two milestones"
good 0.4.0; grep '^- ' "$file" > more; cat more more >> "$file"
refused "nine milestones"
good 0.4.0; cat more >> "$file"; "$script" --milestones > /dev/null || fail "six milestones are refused"
sed -n 1p more >> "$file"
refused "seven milestones"
shape() { good 0.4.0; printf '%s\n' "$2" >> "$file"; refused "$1"; }
shape "no emoji" '- **A title.** A sentence.'
shape "a word for the emoji" '- Key **A title.** A sentence.'
shape "a Latin letter for the emoji" "- $(printf '\303\251') **A title.** A sentence."
shape "an emoji with a letter" "- ${key}x **A title.** A sentence."
shape "no bold title" "- $key A title. A sentence."
shape "a title without its full stop" "- $key **A title** A sentence."
shape "an empty title" "- $key **.** A sentence."
shape "no sentence" "- $key **A title.**"
shape "a sentence without its full stop" "- $key **A title.** A sentence"
shape "a line that is no milestone" 'A key lives with its delivery.'
echo "notes-test: the milestones open a minor release's notes byte for byte, and 17 refusals hold"
