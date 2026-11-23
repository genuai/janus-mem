# Changelog

Every shipped batch gets a git tag and an entry here. A regression rolls back to
the prior tag.

## Unreleased

Nothing yet.

## 0.3.0 - 2026-11-22

The first batch graded against the binary a user installs. Tag `v0.3.0`.

### Fixed

- An explicit `[embedding] model_dir` or `JANUS_MODEL_DIR` is authoritative. The
  engine no longer falls through to the platform model cache when the named
  directory is empty, so a pin that came up empty degrades with that directory in
  the message instead of silently loading whatever model the machine had cached.
  `janus status` on an indexed corpus had hidden the same gap: it reports the
  embedder the index was built with, which a lexical-only binary cannot load.

### Added

- `scripts/install.sh` installs the tested binary: release, locked, with
  `--features embeddings`, and then fails unless `janus status` reports
  `embeddings.available: true`. `cargo install --path . --locked` alone builds a
  lexical-only binary, which is how the R3 trial was graded against the wrong
  artifact.

### Measured

- R3 re-measured with the embedded build on a stated corpus (2,704 documents,
  35,766 chunks, `index_sha 2faca186…`, alpha 0.5, filter off): 22 questions,
  two independent readers, top-1 13 of 22 and top-3 17 of 22, against 12 and 16
  for the lexical build. The five misses are all retrieved between rank 4 and
  rank 33, so the remaining gap is ordering, not recall.
- `scripts/install.sh --check` passes on the tagged build, and reports
  `embeddings available`.
