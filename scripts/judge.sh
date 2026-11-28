#!/usr/bin/env bash
#
# Measure one corpus with one format: dump a top three per question, count grades.
#
# Every number behind R3 was produced by hand, in a format invented for that run.
# This script writes the shared bundle and reads the shared grade file, so a
# number can be re-run and compared. It never decides whether a document answers
# a question: that is the reader's grade, and `count` only adds up the reader's
# numbers.
#
# Two rules are enforced here:
#
#   1. The question file, and the bundle directory, live outside this
#      repository. A private question must never become committable by accident,
#      and a bundle carries the question text. Both paths are resolved through
#      symlinks, so a link into the tree is refused too.
#   2. A question id names the bundle file. It must match [A-Za-z0-9._-]+, so it
#      can never write outside --out.
#
# Requires: bash, jq (for JSON; install it with your package manager, for
# example `brew install jq` or `apt-get install jq`).
#
# Usage:
#   scripts/judge.sh dump --vault <corpus> --questions <file.jsonl> --out <dir>
#                         [--janus <binary>] [--no-index]
#   scripts/judge.sh count <grade.jsonl>... [--json]
#
#   dump    Run one `janus search` per question (top three) and write
#           <out>/<qid>.json. Index the corpus first unless --no-index is given.
#   count   Print `top-1 x/n` and `top-3 y/n` per grade file, and one combined
#           line when more than one file is given. `--json` prints one object.
#   --janus PATH   binary to run (default: target/debug/janus, then `janus`)
#
# Exit: 0 the run finished, 2 a usage error, a guard refusal, a bad input line or
# a missing tool.
set -euo pipefail

SELF=$(realpath "$0")
ROOT=$(cd -P "$(dirname "$SELF")/.." && pwd -P)
JANUS=""

usage() {
  sed -n '20,35p' "$0" | sed 's/^# \{0,1\}//'
}

die() { echo "error: $*" >&2; exit 2; }

# One temporary path per run, removed on every exit.
WORK=""
cleanup() { [[ -z $WORK ]] || rm -rf "$WORK"; }
trap cleanup EXIT

# jq parses every format here. Absence is a usage error, not a silent zero.
command -v jq >/dev/null 2>&1 || die "jq is required; install it (brew install jq, or apt-get install jq)"

# The absolute real path, even when the file does not exist yet. Missing
# components are appended to the nearest existing ancestor, so `--out` is
# checked before it is created.
resolve_path() {
  local p=$1 tail=""
  [[ $p == /* ]] || p=$PWD/$p
  while [[ ! -e $p ]]; do
    tail="/${p##*/}$tail"
    p=${p%/*}
    [[ -n $p ]] || p=/
  done
  printf '%s%s\n' "$(realpath "$p")" "$tail"
}

# A path is in the tree when it is the root or sits below it.
in_repo() { [[ $1 == "$ROOT" || $1 == "$ROOT"/* ]]; }

# Both inputs are checked, and the message names what was compared.
guard_outside_repo() {
  local label=$1 resolved=$2
  if in_repo "$resolved"; then
    echo "error: $label resolves to $resolved" >&2
    echo "       that is inside this repository ($ROOT)" >&2
    echo "       a question or a bundle kept in the tree can be committed by accident; keep both outside" >&2
    exit 2
  fi
}

# ── dump ──────────────────────────────────────────────────────────────────────

dump() {
  local vault="" questions="" out="" index=1
  while [[ $# -gt 0 ]]; do
    case $1 in
      --vault) vault=${2:?--vault needs a path}; shift 2 ;;
      --questions) questions=${2:?--questions needs a path}; shift 2 ;;
      --out) out=${2:?--out needs a path}; shift 2 ;;
      --janus) JANUS=$2; shift 2 ;;
      --no-index) index=0; shift ;;
      -h | --help) usage; exit 0 ;;
      *) die "dump: unknown argument: $1" ;;
    esac
  done
  [[ -n $vault && -n $questions && -n $out ]] || die "dump: --vault, --questions and --out are required"
  [[ -d $vault ]] || die "dump: no corpus directory at $vault"

  local q_path out_path
  q_path=$(resolve_path "$questions")
  out_path=$(resolve_path "$out")
  guard_outside_repo "questions file" "$q_path"
  guard_outside_repo "--out" "$out_path"

  [[ -e $q_path ]] || die "dump: questions file not found: $q_path"
  [[ -s $q_path ]] || die "dump: questions file is empty: $q_path (line 1)"
  [[ -r $q_path ]] || die "dump: questions file is not readable: $q_path"

  if [[ -z $JANUS ]]; then
    JANUS=janus
    [[ -x target/debug/janus ]] && JANUS=target/debug/janus
  fi
  "$JANUS" --version >/dev/null 2>&1 || die "dump: no janus binary at $JANUS (build it, or pass --janus)"
  WORK=$(mktemp -d "${TMPDIR:-/tmp}/janus-judge.XXXXXX")

  # Validate every question before indexing or writing a bundle, so a bad line
  # late in the file cannot leave a partial result behind.
  local nr=0 line record qid question intent
  : > "$WORK/questions.jsonl"
  while IFS= read -r line || [[ -n $line ]]; do
    nr=$((nr + 1))
    [[ -n ${line//[[:space:]]/} ]] || die "dump: $q_path line $nr: blank line, expected one question object"
    if ! record=$(printf '%s\n' "$line" | jq -c '
      if type == "object"
         and (.qid | type == "string") and (.qid | length > 0)
         and (.question | type == "string") and (.question | length > 0)
         and ((.intent // "current") | type == "string")
      then {qid, question, intent: (.intent // "current")} else empty end' 2>/dev/null); then
      die "dump: $q_path line $nr: not valid JSON"
    fi
    [[ -n $record ]] || die "dump: $q_path line $nr: a question needs a non-empty qid and question"
    qid=$(printf '%s\n' "$record" | jq -r '.qid')
    [[ $qid =~ ^[A-Za-z0-9._-]+$ ]] \
      || die "dump: $q_path line $nr: qid '$qid' is not allowed; use letters, digits, dot, underscore or dash"
    printf '%s\n' "$record" >> "$WORK/questions.jsonl"
  done < "$q_path"
  [[ $nr -gt 0 ]] || die "dump: questions file is empty: $q_path (line 1)"

  if [[ $index -eq 1 ]]; then
    "$JANUS" index --vault "$vault" >/dev/null || die "dump: indexing failed for $vault"
  fi

  mkdir -p "$out_path"
  while IFS= read -r record; do
    qid=$(printf '%s\n' "$record" | jq -r '.qid')
    question=$(printf '%s\n' "$record" | jq -r '.question')
    intent=$(printf '%s\n' "$record" | jq -r '.intent')
    if ! "$JANUS" search --vault "$vault" --limit 3 --intent "$intent" --json -- "$question" \
      > "$WORK/results.json"; then
      die "dump: search failed for qid $qid"
    fi
    # The shared bundle: one space of indent, no trailing newline, no system
    # name, no score, no absolute path.
    jq -j --indent 1 --arg qid "$qid" --arg question "$question" \
      '{qid: $qid, question: $question,
        docs: [(.results // [])[:3][] | {rank: .rank, path: .rel_path}]}' \
      "$WORK/results.json" > "$out_path/$qid.json"
  done < "$WORK/questions.jsonl"
}

# ── count ─────────────────────────────────────────────────────────────────────

# One grade line is A at rank 1, B at rank 2 or 3, C for anything else. A rank
# that is absent, null, 0 or a non-number is C, never an error: the grade file
# is a reader's record, and a C is a number.
count_file() {
  local file=$1 nr=0 top1=0 top3=0 total=0 line rank
  while IFS= read -r line || [[ -n $line ]]; do
    nr=$((nr + 1))
    [[ -n ${line//[[:space:]]/} ]] || die "count: $file line $nr: blank line, expected one grade object"
    if ! rank=$(printf '%s\n' "$line" | jq -r '
      if type == "object" and (.qid | type == "string") and (.qid | length > 0)
      then (.answer_rank | if type == "number" then tostring else "c" end)
      else error("not a grade object") end' 2>/dev/null); then
      die "count: $file line $nr: not a grade object with a qid"
    fi
    total=$((total + 1))
    case $rank in
      1) top1=$((top1 + 1)); top3=$((top3 + 1)) ;;
      2 | 3) top3=$((top3 + 1)) ;;
      *) ;;
    esac
  done < "$file"
  [[ $total -gt 0 ]] || die "count: $file line 1: no usable grade lines"
  printf '%s %s %s\n' "$top1" "$top3" "$total"
}

count() {
  local as_json=0
  local -a files=()
  while [[ $# -gt 0 ]]; do
    case $1 in
      --json) as_json=1; shift ;;
      -h | --help) usage; exit 0 ;;
      -*) die "count: unknown argument: $1" ;;
      *) files+=("$1"); shift ;;
    esac
  done
  [[ ${#files[@]} -gt 0 ]] || die "count: at least one grade file is required"

  local f result top1 top3 total name
  local all1=0 all3=0 alln=0 rows=""
  for f in "${files[@]}"; do
    [[ -f $f ]] || die "count: no grade file at $f"
    result=$(count_file "$f") || exit $?
    read -r top1 top3 total <<< "$result"
    all1=$((all1 + top1))
    all3=$((all3 + top3))
    alln=$((alln + total))
    rows+="$f|$top1|$top3|$total"$'\n'
  done

  if [[ $as_json -eq 0 ]]; then
    while IFS='|' read -r name top1 top3 total; do
      [[ -n $name ]] || continue
      printf '%s: top-1 %d/%d, top-3 %d/%d\n' "$name" "$top1" "$total" "$top3" "$total"
    done <<< "$rows"
    if [[ ${#files[@]} -gt 1 ]]; then
      printf 'combined: top-1 %d/%d, top-3 %d/%d\n' "$all1" "$alln" "$all3" "$alln"
    fi
    return
  fi

  WORK=$(mktemp "${TMPDIR:-/tmp}/janus-count.XXXXXX")
  while IFS='|' read -r name top1 top3 total; do
    [[ -n $name ]] || continue
    jq -n --arg file "$name" --argjson top1 "$top1" --argjson top3 "$top3" \
      --argjson total "$total" '{file: $file, top1: $top1, top3: $top3, total: $total}' >> "$WORK"
  done <<< "$rows"
  if [[ ${#files[@]} -gt 1 ]]; then
    jq -s --argjson top1 "$all1" --argjson top3 "$all3" --argjson total "$alln" \
      '{files: ., combined: {top1: $top1, top3: $top3, total: $total}}' "$WORK"
  else
    jq -s '{files: .}' "$WORK"
  fi
}

VERB=${1:-}
[[ -n $VERB ]] || { usage; exit 2; }
shift
case $VERB in
  dump) dump "$@" ;;
  count) count "$@" ;;
  -h | --help) usage ;;
  *) die "unknown verb '$VERB' (use dump or count)" ;;
esac
