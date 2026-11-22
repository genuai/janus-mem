# Changelog

Every shipped batch gets a git tag and an entry here. A regression rolls back to
the prior tag.

## Unreleased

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
