//! Ownership of the default binary path.
//!
//! `scripts/install.sh` installs the product build (embeddings on) and writes
//! an owner record beside the binary. A bare `cargo install --path .` builds
//! the default feature set and lands on the same path, and a graded number
//! from that binary is not a number about the product (2026-11-22, and again
//! on 2026-11-24). When the record claims the path and the running binary does
//! not match it, `search` refuses instead of silently degrading.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::Digest;

/// The name of the owner record, a sibling of the installed binary.
pub const RECORD_FILE: &str = ".janus-binary-owner";

/// The record `scripts/install.sh` writes after a successful install.
#[derive(Debug, Deserialize)]
pub struct OwnerRecord {
    /// The script that claimed the path.
    pub installer: String,
    /// The sha256 of the binary the script installed, lower-case hex.
    pub sha256: String,
}

/// The verdict for the binary this process runs from.
#[derive(Debug)]
pub enum Verdict {
    /// No readable record beside the binary: the path was never claimed, or
    /// its record is gone. A claim that cannot be checked is not a refusal.
    Unclaimed,
    /// The record's digest matches the running binary.
    Held,
    /// A record exists and the running binary does not match it.
    Replaced {
        /// The path whose record did not match.
        path: PathBuf,
        /// The installer named in the record.
        installer: String,
    },
}

/// Compares the running binary against the record `scripts/install.sh` left
/// beside it, and answers whether this path is still the one it installed.
///
/// A record that cannot be read or parsed, and a binary that cannot be hashed,
/// all answer [`Verdict::Unclaimed`]: the check must never brick an install it
/// does not understand.
#[must_use]
pub fn self_verdict() -> Verdict {
    let Ok(binary) = std::env::current_exe() else {
        return Verdict::Unclaimed;
    };
    verdict(&binary, &binary.with_file_name(RECORD_FILE))
}

/// The verdict for `binary` checked against the record at `record_path`.
///
/// Public so the CLI adapter can pass the paths it resolved, and so a test can
/// inject both sides.
#[must_use]
pub fn verdict(binary: &Path, record_path: &Path) -> Verdict {
    let record = fs::read(record_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<OwnerRecord>(&bytes).ok());
    let Some(record) = record else {
        return Verdict::Unclaimed;
    };
    match digest(binary) {
        Some(actual) if actual == record.sha256 => Verdict::Held,
        Some(_) => Verdict::Replaced {
            path: binary.to_path_buf(),
            installer: record.installer,
        },
        None => Verdict::Unclaimed,
    }
}

/// The sha256 of a file, lower-case hex, or `None` when it cannot be read.
///
/// `scripts/install.sh` records the same digest with `sha256sum` or `shasum`,
/// so both sides must stay on this algorithm.
fn digest(path: &Path) -> Option<String> {
    let mut hasher = sha2::Sha256::new();
    let mut file = fs::File::open(path).ok()?;
    io::copy(&mut file, &mut hasher).ok()?;
    Some(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::TempDir::new().expect("temp dir");
        let binary = dir.path().join("janus");
        let record = dir.path().join(RECORD_FILE);
        (dir, binary, record)
    }

    fn record_file(path: &Path, installer: &str, sha256: &str) {
        let body = format!(
            "{{\"installer\":\"{installer}\",\"sha256\":\"{sha256}\",\"version\":\"test\"}}\n"
        );
        fs::write(path, body).expect("record");
    }

    #[test]
    fn held_when_the_digest_matches() {
        let (_dir, binary, record) = temp_vault();
        fs::write(&binary, b"product binary").expect("binary");
        record_file(
            &record,
            "scripts/install.sh",
            &digest(&binary).expect("digest"),
        );
        assert!(matches!(verdict(&binary, &record), Verdict::Held));
    }

    #[test]
    fn replaced_when_a_foreign_binary_took_the_path() {
        let (_dir, binary, record) = temp_vault();
        fs::write(&binary, b"product binary").expect("binary");
        record_file(
            &record,
            "scripts/install.sh",
            &digest(&binary).expect("digest"),
        );
        fs::write(&binary, b"lexical-only build").expect("replacement");
        match verdict(&binary, &record) {
            Verdict::Replaced { path, installer } => {
                assert_eq!(path, binary);
                assert_eq!(installer, "scripts/install.sh");
            }
            other => panic!("expected Replaced, got {other:?}"),
        }
    }

    #[test]
    fn unclaimed_when_no_record_exists() {
        let (_dir, binary, record) = temp_vault();
        fs::write(&binary, b"any build").expect("binary");
        assert!(matches!(verdict(&binary, &record), Verdict::Unclaimed));
    }

    #[test]
    fn unclaimed_when_the_record_is_not_json() {
        let (_dir, binary, record) = temp_vault();
        fs::write(&binary, b"any build").expect("binary");
        fs::write(&record, b"leftover text").expect("record");
        assert!(matches!(verdict(&binary, &record), Verdict::Unclaimed));
    }

    #[test]
    fn unclaimed_when_the_record_has_no_digest() {
        let (_dir, binary, record) = temp_vault();
        fs::write(&binary, b"any build").expect("binary");
        fs::write(&record, b"{\"installer\":\"x\"}").expect("record");
        assert!(matches!(verdict(&binary, &record), Verdict::Unclaimed));
    }

    #[test]
    fn unclaimed_when_the_binary_cannot_be_hashed() {
        let (_dir, binary, record) = temp_vault();
        record_file(&record, "scripts/install.sh", "0".repeat(64).as_str());
        assert!(matches!(verdict(&binary, &record), Verdict::Unclaimed));
    }
}
