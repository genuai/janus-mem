//! Version identity: the version one build reports about itself.
//!
//! A build carries two version facts that can drift: the crate version
//! (`Cargo.toml`, bumped at release) and the index format
//! ([`crate::index::FORMAT_VERSION`], bumped on any layout change). The 2026-11-21
//! incident happened because they drifted: `FORMAT_VERSION` moved 6 to 8
//! while the crate version stayed 0.2.1, so a format-7 build and a
//! format-8 build reported the same version, and a skewed pair was invisible
//! in the field (docs/notes/dogfood-2026-11-21.md).
//!
//! The reported version is the crate version with the index format as build
//! metadata: `0.2.1+format-8`. It is computed from `FORMAT_VERSION` at
//! start-up, so a format bump moves the reported version by construction.
//! `main` answers `janus --version` with it, and the MCP handshake reports
//! it. The tests here and in `tests/version_identity.rs` fail a bump that
//! ships under the same version.

use crate::index::FORMAT_VERSION;

/// The version one build reports: `janus --version` and the MCP handshake.
///
/// `<crate-version>+format-<format-version>`. Build metadata is ignored by
/// semver precedence, so the version still sorts as the crate version. It
/// exists to make two builds that disagree on the format visibly different.
pub fn reported_version() -> String {
    version_with(env!("CARGO_PKG_VERSION"), FORMAT_VERSION)
}

/// One reported version, from the two facts that must stay tied together.
fn version_with(crate_version: &str, format_version: u16) -> String {
    format!("{crate_version}+format-{format_version}")
}

#[cfg(test)]
mod tests {
    use super::{reported_version, version_with};
    use crate::index::FORMAT_VERSION;

    /// The reported version carries the format this build speaks. A future
    /// format bump that ships a stale reported version fails here.
    #[test]
    fn reported_version_carries_the_current_format() {
        let reported = reported_version();
        assert!(
            reported.contains(&format!("+format-{FORMAT_VERSION}")),
            "the reported version {reported} must carry the format this build speaks"
        );
    }

    /// The semver core is the crate version, unchanged by the metadata.
    #[test]
    fn reported_version_keeps_the_crate_version() {
        let reported = reported_version();
        assert!(
            reported.starts_with(env!("CARGO_PKG_VERSION")),
            "the reported version {reported} must sort as the crate version"
        );
    }

    /// The incident's invariant, stated once: one crate version, two
    /// formats, two reported versions.
    #[test]
    fn two_formats_report_two_versions() {
        assert_ne!(
            version_with("0.2.1", FORMAT_VERSION),
            version_with("0.2.1", FORMAT_VERSION + 1)
        );
    }
}
