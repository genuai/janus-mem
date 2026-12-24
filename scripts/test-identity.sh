#!/usr/bin/env bash
# Red-first test for the identity gate (scripts/identity.sh).
#
# A GitHub merge commit is authored by the merging user with a numeric
# GitHub user-id prefix: 333126627+mraeon93-agent@users.noreply.github.com,
# and committed by GitHub <noreply@github.com>. The gate must accept that
# form, the bare pinned form, and reject every other address.
#
# Usage: scripts/test-identity.sh
# Exit: 0 all cases pass, 1 a case failed.
set -uo pipefail

repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
mkdir -p "$repo/scripts"
cp "$(dirname "$0")/identity.sh" "$repo/scripts/identity.sh"
cd "$repo"
git init -q -b main
git config user.name "test"
git config user.email "genuai@users.noreply.github.com"

fail=0
commit() { # name email
  git config user.name "$1"; git config user.email "$2"
  printf '%s %s\n' "$1" "$2" >> file.txt
  git add file.txt
  git commit -q -m "$1"
}
expect() { # want(0|1) range label
  if scripts/identity.sh "$2" >/dev/null 2>&1; then got=0; else got=$?; fi
  if [ "$got" -ne "$1" ]; then echo "FAIL $3: want exit $1, got $got"; fail=1; fi
}

# bare pinned author (local git config form)
commit "genuai" "genuai@users.noreply.github.com"
# bare owner pin
commit "Martin's Agent" "mraeon93-agent@users.noreply.github.com"
# GitHub merge-commit author form (numeric id prefix on the pinned user)
commit "Martin's Agent" "333126627+mraeon93-agent@users.noreply.github.com"
# GitHub merge-bot committer form
commit "GitHub" "noreply@github.com"
expect 0 "HEAD~3..HEAD" "pinned forms, merge author and merge bot"

# offenders
commit "Eve" "eve@users.noreply.github.com"
expect 1 "HEAD~1..HEAD" "other noreply user rejected"
commit "Eve" "333126627+eve@users.noreply.github.com"
expect 1 "HEAD~1..HEAD" "numeric prefix on wrong user rejected"
commit "Real" "real.person@example.org"
expect 1 "HEAD~1..HEAD" "real address rejected"

[ "$fail" -eq 0 ] && echo "identity gate: all cases pass"
exit "$fail"
