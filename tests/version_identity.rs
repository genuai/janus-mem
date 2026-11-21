//! Version identity (2026-11-21): the version a build reports must move
//! when `FORMAT_VERSION` moves.
//!
//! The 2026-11-21 incident: a `format_version` 7 build met a format-8
//! manifest and refused every read for the life of the process, while both
//! builds reported the same version, so nothing in the field could tell the
//! two apart. A format bump that ships under the same reported version must
//! not ship. `src/version.rs` pins the derivation; this file pins the
//! binary, end to end.

use assert_cmd::Command;
use predicates::str::contains;

fn janus_cmd() -> Command {
    Command::cargo_bin("janus").unwrap()
}

/// The version the binary reports carries the format the binary speaks. A
/// future format bump that forgets the version fails the gate here.
#[test]
fn reported_version_carries_the_format_the_build_speaks() {
    janus_cmd()
        .arg("--version")
        .assert()
        .success()
        .stdout(contains(format!(
            "format-{}",
            janus_mem::index::FORMAT_VERSION
        )));
}
