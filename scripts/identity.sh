#!/usr/bin/env bash
#
# Fail when a commit in a range carries an address other than the pinned one.
#
# The content leak gate reads what a commit says. Nothing read who made it, and
# three merges in one hour carried the account's real email, each fix a
# force-push. This is the check that makes the step mechanical.
#
# The allowlist is exact on username and domain, not "any noreply": a public
# history carries one identity, plus the GitHub merge-bot address. GitHub
# writes a merge commit's author with a numeric user-id prefix
# (333126627+mraeon93-agent@users.noreply.github.com), so the prefix is
# optional; the username after it must still be a pinned one.
#
# Usage:
#   scripts/identity.sh                 # origin/main..HEAD
#   scripts/identity.sh BASE..HEAD      # an explicit range
#
# Exit: 0 every author and committer is the pinned identity or the GitHub
# merge bot, 1 another address is present, 2 a usage error.
set -euo pipefail
cd "$(dirname "$0")/.."

range=${1:-origin/main..HEAD}
[[ $range == *..* ]] || { echo "identity: expected BASE..HEAD, got $range" >&2; exit 2; }

# A new branch's remote side is a run of zeros; there is no range to compare.
base=${range%%..*}
if [[ $base =~ ^0+$ ]]; then
  echo "identity: new branch, nothing to compare"
  exit 0
fi

offenders=$(git log --format='%ae%n%ce' "$range" 2>/dev/null | sort -u \
  | grep -Ev '^([0-9]+\+)?(mraeon93-agent|genuai)@users\.noreply\.github\.com$|^noreply@github\.com$' || true)

if [[ -n $offenders ]]; then
  echo "identity: a commit in $range carries an address other than the pinned identity:" >&2
  printf '  %s\n' $offenders >&2
  echo "  fix: amend with the identity pinned in AGENTS.md, then force-push." >&2
  echo "  a merge commit: rebuild it as AGENTS.md's merge protocol describes." >&2
  exit 1
fi
echo "identity: clean, every author and committer in $range is a pinned identity (bare or GitHub numeric-id form) or the GitHub merge bot"
