#!/usr/bin/env bash
#
# Install the binary this repository tests: release profile, locked, embeddings on.
#
# Why a script and not a line in a document: the R3 trial was graded against a
# binary that was silently lexical only, because `cargo install --path .` does
# not build the non-default `embeddings` feature. The numbers were real, the
# binary was not the product. A recipe that a step can be forgotten in is a hope;
# a non-zero exit is a fact.
#
# Usage:
#   scripts/install.sh              # build and install into ~/.cargo/bin
#   scripts/install.sh --check      # verify the installed binary, change nothing
#   scripts/install.sh --bin DIR    # install into DIR instead of ~/.cargo/bin
#
# Environment:
#   JANUS_MODEL_DIR   model directory to verify against (optional)
#
# Exit: 0 the installed binary reports embeddings available, 1 it does not,
# 2 a usage error.
#
# The check is the contract: `janus status --json` must report
# `embeddings.available: true`. A build without the feature reports `false` with
# a reason, and that is exactly the state this script exists to catch.
set -euo pipefail
cd "$(dirname "$0")/.."

mode=install
bin="$HOME/.cargo/bin"
while [[ $# -gt 0 ]]; do
  case $1 in
    --check) mode=check; shift ;;
    --bin) bin=${2:?--bin needs a directory}; shift 2 ;;
    -h | --help) sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "install: unknown argument: $1" >&2; exit 2 ;;
  esac
done

janus="$bin/janus"
record="$bin/.janus-binary-owner"

# The digest of a file, or failure when no sha256 tool exists.
digest_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    return 1
  fi
}

if [[ $mode == install ]]; then
  echo "install: cargo install --path . --locked --features embeddings"
  cargo install --path . --locked --features embeddings
fi

[[ -x $janus ]] || { echo "install: no binary at $janus" >&2; exit 1; }
echo "install: $("$janus" --version 2>/dev/null || echo 'version failed')"

if [[ $mode == install ]]; then
  # Claim the path. The record lets a later binary at $janus prove it is the
  # one this script installed (src/binary_owner.rs). A bare `cargo install
  # --path .` overwrites the binary but leaves the record, and `janus search`
  # then refuses instead of silently degrading.
  if digest=$(digest_of "$janus"); then
    printf '{"installer":"scripts/install.sh","sha256":"%s","version":"%s"}\n' \
      "$digest" "$("$janus" --version 2>/dev/null || echo unknown)" > "$record"
  else
    echo "install: no sha256 tool found; the install path stays unowned" >&2
  fi
fi

if [[ $mode == check && -f $record ]]; then
  disk=$(digest_of "$janus" || true)
  recorded=$(sed -n 's/.*"sha256":"\([0-9a-f]*\)".*/\1/p' "$record" | head -1)
  if [[ -n $recorded && $recorded != "$disk" ]]; then
    echo "install: the binary at $janus does not match its owner record" >&2
    echo "       run scripts/install.sh to restore the product build" >&2
    exit 1
  fi
  echo "install: owner record matches the binary on disk"
fi

# A corpus is needed to resolve the embedder. The fixture vault carries
# `model = "hash-64"`, so read the status of a throwaway corpus whose config
# names a real model only when a model directory is available.
probe=$(mktemp -d "${TMPDIR:-/tmp}/janus-install.XXXXXX")
trap 'rm -rf "$probe"' EXIT
mkdir -p "$probe/notes"
printf -- '---\ntitle: Probe\ntype: note\ndate: 2026-01-01\n---\n\nprobe body\n' > "$probe/notes/probe.md"
if [[ -n ${JANUS_MODEL_DIR:-} ]]; then
  printf '[embedding]\nmodel = "AllMiniLML6V2"\nmodel_dir = "%s"\n' "$JANUS_MODEL_DIR" > "$probe/janus.toml"
else
  printf '[embedding]\nmodel = "AllMiniLML6V2"\n' > "$probe/janus.toml"
fi

status=$("$janus" --vault "$probe" status --json 2>/dev/null || true)
# POSIX tools only: BSD sed has no `\|` alternation, so the read is a fixed
# string on a space-stripped copy of the JSON. A parse that silently returned
# empty would fail every macOS host, which is the one thing this check cannot do.
flat=$(printf '%s' "$status" | tr -d ' \n')
available=false
case $flat in
  *'"embeddings":{"available":true'*) available=true ;;
esac
reason=$(printf '%s' "$status" | sed -n 's/.*"degraded": *"\([^"]*\)".*/\1/p' | head -1)

if [[ $available == true ]]; then
  echo "install: embeddings available"
  exit 0
fi
echo "install: embeddings NOT available${reason:+ ($reason)}" >&2
echo "       the binary at $janus was probably built without --features embeddings" >&2
echo "       pass JANUS_MODEL_DIR to this script to check a model directory too" >&2
exit 1
