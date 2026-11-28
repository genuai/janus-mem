# Version identity, 2026-11-21

The fix for the version skew behind the 2026-11-21 incident, recorded in
`docs/notes/dogfood-2026-11-21.md`. One decision: the version a build reports
moves when the index format moves. No behaviour change: M4D D-3 stands.

## The incident

The on-disk manifest was rebuilt to `format_version` 8 at 10:13. The
already-running `janus mcp` process was an older build that speaks
`format_version` 7. Every read refused with `index_needs_full_build
(format_version 7 != 8)` for the life of the process. Nothing on the machine
could tell the two builds apart: both reported version `0.2.1`.

The version number is the one fact a reader compares two builds with. It
never moved when `FORMAT_VERSION` moved 6 to 8, so the skew was invisible,
and the error loop gave no clue about which side to fix.

## The decision

**Version identity.** The version one build reports is the crate version
with the index format as build metadata: `0.2.1+format-8`.

- `janus --version` and the MCP `initialize` handshake
  (`serverInfo.version`) both report it.
- Alternative: bump the crate version in `Cargo.toml` on every format change.
  Rejected: a format bump is not a release, and the coupling would rest on a
  step a human can forget. This is how the skew happened.
- Why this one: the reported version is computed from `FORMAT_VERSION`
  at start-up (`src/version.rs`), so a format bump moves it by
  construction. There is no step to forget.
- What would prove it wrong: two builds that disagree on the format report
  the same version.
- Pinned in two places: the unit tests in `src/version.rs`, and
  `tests/version_identity.rs`, which runs the built binary and reads its
  `--version`. A future format bump that ships under the same version fails
  the gate, not the next incident.

The `Cargo.toml` crate version still moves only at release. The semver core
of the reported version is the crate version; the format is build metadata,
which semver precedence ignores. Consumers that sort versions see no change.

## What this does not change

- M4D D-3: a read on a cold mismatch refuses and names `janus index`. It
  never cold-builds. The fix makes the skew visible; it does not change what
  a cold mismatch does.
- The dogfood note's two patch-sketch items (a directional error message;
  `janus_status` reporting the binary's format beside the manifest's) stay
  open for review.
- The D-3 decision in the dogfood note carries a review date of **2026-12-21**:
  an MCP-only client that cannot run `janus index` meets the refusal and is
  stuck for the life of the session. Version identity does not resolve that
  review.
