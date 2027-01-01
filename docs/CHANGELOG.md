# Changelog

Every shipped batch gets a git tag and an entry here. A regression rolls back to
the prior tag.

## Unreleased

### Added

- `scripts/release-local.sh` as the manual release fallback when Actions cannot run, and CI scans that report paths, line numbers, and counts only, never matched content or addresses.

## 0.5.1 - 2026-12-31

### Changed

- `janus write` and `write_document` in create mode now create any missing
  parent directories of the target path, and a failed write prints its IO
  cause.

## 0.5.0 - 2026-12-21

### Added

- The write-truncation guard. A whole-file overwrite whose body is a strict
  prefix of the body on disk, with content in the dropped tail, is refused with
  `would_truncate` at exit 4: the signature of a truncated read written back.
  `janus write --force`, or `write_document` with `force: true`, overwrites on
  purpose; the etag check still applies. Appends, middle edits, full rewrites,
  and identical write-backs pass, and a dropped tail of pure whitespace holds no
  content and passes.
- `total_chars` on every read: the full body length in characters, so a
  truncated answer says how much of the file came back. The CLI marker now
  reads `[4000 of 7812 characters; the max_chars cap]`.

### Changed

- `read_document` and the protocol instructions describe the truncation
  marking: a truncated body is a preview, not a write base.

## 0.4.4 - 2026-12-09

### Added

- `janus facts` lists active `goal` documents beside decisions, specs and
  principles. A goal is authoritative while its effective status is `active`;
  `draft`, `superseded` and `deprecated` goals stay out of the current list and
  appear under `--intent exhaustive`, exactly as the other fact types do. The
  default authority is `1.15`, set in `[authority]`: below `decision` at `1.30`
  and above `spec` at `1.12`. A corpus that wants another weight sets
  `goal` in its own `janus.toml`.
- `janus search --type` and `--status` narrow a query by canonical type and by
  declared status. Repeated values are an OR. An unknown type returns zero
  results at exit 0, and `--status` reads the declared status, not the
  graph-derived effective one. Both combine with `--intent`, `--scope`,
  `--tags`, `--limit` and `--json`, and a filtered answer carries a `filter`
  object with the canonical values it applied. `--types` stays as an alias.

## 0.4.3 - 2026-12-06

### Added

- A flow sequence of scalars as a frontmatter write value. `update_frontmatter`
  and `write_document` store `tags: [db, rust]`, splicing that one key's value
  and leaving every other byte alone. `janus set` takes `--key-flow k=a,b`, and
  `janus write --frontmatter` reads a list out of the YAML file. A key a reader
  reads as one scalar, `status` for one, still refuses a list.

## 0.4.2 - 2026-11-23

`doctor` reports a document that retires itself and names no successor.

## 0.4.2 - 2026-11-23

`doctor` reports a document that retires itself and names no successor.

### Added

- `successor_missing` (warning): a document with `status: superseded`, no
  `superseded_by`, and no other document that supersedes it. The graph has no
  edge to gate it with, and a reader who opens it finds no way forward. A
  forward-only pair stays silent, because M5-42 makes a `supersedes` line
  complete on its own; only the dead end is reported. On the owner's workspace
  the check finds **zero** today, which is the finding: nothing is marked
  retired-and-unlinked because almost nothing is linked at all (2 supersession
  edges in a large corpus of documents).

## 0.4.1 - 2026-11-23

`status` names the binary's capability instead of borrowing the index's.

### Fixed

- `janus status` reports `embeddings.compiled` (does this build carry the
  feature) and `embeddings.resolved_model` (what this process resolved) beside
  the index's `model`. The human line names the binary first, then the index.
  Before this, a lexical-only binary over an index that held vectors printed
  `available: AllMiniLML6V2`: the index's model, presented as the process's
  capability. That is the state that graded the first R3 embeddings run against
  the wrong artifact.

## 0.4.0 - 2026-11-23

The strict query becomes the default, because R3 §2.3 fixed the rule before the
numbers and the numbers met it.

### Changed

- `[search] require_terms` defaults to `document`. The filter keeps only a
  document whose own text holds every **content** word of the query, then fills
  from the ordinary ranking when fewer than `min_results` survive. Function words
  are ranked but not required, from a fixed English list applied to the filter
  alone: no stored term and no score changes, and `format_version` stays 8. An
  unknown value still warns and falls back to `off`, because a typo must not
  switch a filter on.

### Measured

| configuration | repository packet, rank 1 / top 3 | blind judge, top 3 | canaries |
|---|---|---|---|
| lexical, R3 close | 2/10, 7/10 | 16/22, 16/22 | 5/5 |
| embeddings, filter off | 2/10, 8/10 | 17/22, 17/22 | 5/5 |
| **embeddings, filter on** | **4/10, 10/10** | **20/22, 20/22** | **5/5** |

Two blind readers per judge row. G1's bar is 90% of a hand-labelled set, which is
20 of 22, and this reads 20. The two misses (H3, P10) are the two the R3 record
already named as facts no single document states.

### Known gap: latency

`janus search` takes **308 ms** p50 with embeddings on a 2,725-document corpus,
and 190 ms lexical. The filter accounts for none of it (308.1 ms with the filter
off against 307.8 ms on); the cost is that every CLI invocation loads the ONNX
model. The 300 ms R3 bar is therefore missed by the embedded build, and that bar
was written for the lexical one. The real target is G4's in-process p50 under
10 ms, which a one-shot CLI cannot show. Closing it means a resident process or
an mmap load path, which is M8 work and not a filter decision.

## 0.3.0 - 2026-11-22

The first batch graded against the binary a user installs. Tag `v0.3.0`.

### Fixed

- An explicit `[embedding] model_dir` or `JANUS_MODEL_DIR` is authoritative. The
  engine no longer falls through to the platform model cache when the named
  directory is empty, so a pin that came up empty degrades with that directory in
  the message instead of silently loading whatever model the machine had cached.
  `janus status` on an indexed corpus had hidden the same gap: it reported the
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
  for the lexical build. The five misses were all retrieved between rank 4 and
  rank 33, so the remaining gap was ordering, not recall.
- `scripts/install.sh --check` passes on the tagged build and reports
  `embeddings available`.
