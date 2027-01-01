#!/usr/bin/env bash
#
# Manual release fallback when Actions cannot run (for example when GitHub
# Actions credits are exhausted). It matches .github/workflows/release.yml's
# tag check, four targets, staging and packaging, checksums, and release
# contents (the tarballs, SHA256SUMS, and generated notes), and adds what
# the workflow has no room for: the preflight gates, the stale-dist
# refusal, the gh auth check, and the release title.
#
# Usage:
#   scripts/release-local.sh vX.Y.Z
#
# Exit: 0 the release is published; non-zero when a gate, build, or
# publish step failed (the failing tool's own status, such as cargo's,
# propagates); 2 a usage error. A failed build publishes nothing: the
# script builds every target first, and any missing target refuses the
# release.
#
# The `embeddings` feature is checked and linted in preflight but never
# built into a release artifact, exactly as release.yml does: `ort`
# fetches a prebuilt ONNX Runtime at build time, which a release host
# may not do, and the lexical build is the one the Windows cross-check
# covers. See AGENTS.md's Gates section.
#
# dist/ policy: refuse, do not clean. If dist/ already exists with any
# content, this script exits before building and names the stale
# directory. Remove dist/ by hand and re-run; a script that deletes
# content it did not create hides a mistake instead of naming it.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "$#" -ne 1 ]; then
  echo "release-local: usage: $0 vX.Y.Z" >&2
  exit 2
fi
tag="$1"

# Same check as release.yml's "Check the tag names this crate's version".
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
if [ "v$version" != "$tag" ]; then
  echo "tag $tag does not name crate version $version" >&2
  exit 1
fi

# Preflight gates first, fail fast before any build. Default features,
# then the embeddings pair: check and clippy only, never a test run.
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo doc --no-deps
cargo check --all-targets --features embeddings
cargo clippy --all-targets --features embeddings -- -D warnings

if [ -e dist ] && [ ! -d dist ]; then
  echo "release-local: dist exists and is not a directory; remove it and re-run" >&2
  exit 1
fi
if [ -d dist ] && [ -n "$(ls -A dist 2>/dev/null)" ]; then
  echo "release-local: dist/ already exists with stale content; remove dist/ and re-run" >&2
  exit 1
fi
mkdir -p dist

# Targets, in release.yml's grouping. The macOS host cross-builds the
# Intel target, so both macOS SDKs must exist on it; the linux and
# windows targets need their own cross linkers or native hosts.
targets="aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-gnu x86_64-pc-windows-msvc"

built=""
failed=""
for target in $targets; do
  echo "release-local: building $target"
  if cargo build --release --locked --target "$target"; then
    built="$built $target"
  else
    echo "release-local: build failed for target $target" >&2
    failed="$failed $target"
  fi
done

if [ -n "$failed" ]; then
  for target in $failed; do
    echo "release-local: missing target: $target" >&2
  done
  echo "release-local: release NOT published: build failed for:$failed" >&2
  echo "release-local: built targets:$built" >&2
  exit 1
fi

# Stage and package each target exactly like release.yml: the built
# binary (janus.exe when present), README.md and LICENSE, one tarball
# per target, stage removed after packaging.
for target in $targets; do
  name="janus-${tag}-${target}"
  stage="$(mktemp -d)"
  if [ -f "target/${target}/release/janus.exe" ]; then
    cp "target/${target}/release/janus.exe" "${stage}/janus.exe"
  else
    cp "target/${target}/release/janus" "${stage}/janus"
  fi
  cp README.md LICENSE "${stage}/"
  tar -czf "dist/${name}.tar.gz" -C "$stage" .
  rm -rf "$stage"
done

# Checksums, same sha256sum / shasum fallback as release.yml.
(
  cd dist
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum ./*.tar.gz > SHA256SUMS
  else
    shasum -a 256 ./*.tar.gz > SHA256SUMS
  fi
)

if ! command -v gh >/dev/null 2>&1; then
  echo "release-local: gh is not installed; install GitHub CLI and run gh auth login" >&2
  exit 1
fi
if ! gh auth status >/dev/null 2>&1; then
  echo "release-local: gh is not authenticated; run gh auth login first. The release was NOT published." >&2
  exit 1
fi

gh release create "$tag" dist/*.tar.gz dist/SHA256SUMS --generate-notes --title "$tag"

echo "release-local: published $tag"
echo "release-local: built targets:$built"
