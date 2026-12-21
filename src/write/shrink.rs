//! The truncation guard (2026-12-21): a whole-file overwrite that would cut
//! the body's tail is refused before any byte is built.
//!
//! A capped read returns a preview of the body and the `content_hash` of the
//! whole file, so a preview carries a valid etag. Written back, it replaces
//! the file and deletes the tail. The exact signature is a strict prefix: the
//! new body is the old body cut at the cap, with real content missing.
//!
//! The rule in one line: refuse when the new body is a strict prefix of the
//! body on disk and the dropped tail holds non-whitespace. Everything else
//! passes: appends, middle edits, full rewrites, identical write-backs, and
//! prefixes whose dropped tail is pure whitespace, which lose no content.
//!
//! Two known holes stay open, both mitigated by the read marking
//! (`total_chars`): an append built on a truncated body, and a body edited
//! after a truncated read. Neither is a strict prefix, and no content
//! comparison can tell them from a real edit. `force` is the deliberate path
//! through a refusal.

use super::PatchError;
use super::scan::Scan;

/// Refuses a whole-file overwrite that would truncate the body on disk.
///
/// `old_text` is the file's bytes as text and `old_scan` its frontmatter scan,
/// as [`super::document::plan`] already has them. The body compared is the
/// text after the frontmatter block, the same span a read returns, so the
/// comparison is between what a read showed and what the write carries. A
/// file with no block has its whole text as body; an empty span starts after
/// any BOM.
///
/// # Errors
///
/// [`PatchError::WouldTruncate`] when the write would cut a tail with content.
/// A refusal returns no bytes, so the file keeps its bytes.
pub fn check(old_text: &str, old_scan: &Scan, new_body: &str) -> Result<(), PatchError> {
    let old_body = &old_text[old_scan.span.end..];
    // Equal or longer is identity or growth, never a prefix.
    if new_body.len() >= old_body.len() || !old_body.starts_with(new_body) {
        return Ok(());
    }
    let dropped = &old_body[new_body.len()..];
    // A dropped tail of pure whitespace loses no content: a harness that
    // trims a final newline is not a truncation.
    if dropped.trim().is_empty() {
        return Ok(());
    }
    Err(PatchError::WouldTruncate {
        returned: new_body.chars().count(),
        total: old_body.chars().count(),
        dropped: dropped.chars().count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::scan;

    /// The scan of a document text, as `plan` builds it.
    fn scan_of(text: &str) -> Scan {
        scan::scan(text).expect("a scannable document")
    }

    const BLOCK: &str = "---\nstatus: active\n---\n";

    #[test]
    fn a_strict_prefix_with_a_content_tail_refuses() {
        // The signature of a capped read written back: the body is the file's
        // body cut short, and real content is missing.
        let old = format!("{BLOCK}full body prose\n");
        let error =
            check(&old, &scan_of(&old), "full body ").expect_err("a prefix is a truncation");
        assert_eq!(
            error,
            PatchError::WouldTruncate {
                returned: 10,
                total: 16,
                dropped: 6
            },
            "the numbers are characters: what the write carries, what the file holds, what is lost"
        );
    }

    #[test]
    fn an_empty_body_is_a_strict_prefix_and_refuses() {
        // A wipe is caught the same way: empty prefixes everything.
        let old = format!("{BLOCK}content\n");
        let error = check(&old, &scan_of(&old), "").expect_err("empty is a prefix");
        assert!(matches!(
            error,
            PatchError::WouldTruncate { returned: 0, .. }
        ));
    }

    #[test]
    fn a_whitespace_only_dropped_tail_passes() {
        // No content lost: a harness that trims trailing whitespace is not a
        // truncation, and the guard does not cry wolf on it.
        let old = format!("{BLOCK}content   \n");
        check(&old, &scan_of(&old), "content").expect("a whitespace tail is not content");
    }

    #[test]
    fn an_identical_body_passes() {
        // Not a strict prefix: an idempotent write is never refused.
        let old = format!("{BLOCK}content\n");
        check(&old, &scan_of(&old), "content\n").expect("identity passes");
    }

    #[test]
    fn an_append_passes() {
        // The old body is the prefix, never the reverse.
        let old = format!("{BLOCK}content\n");
        check(&old, &scan_of(&old), "content\nmore text\n").expect("growth passes");
    }

    #[test]
    fn a_middle_edit_passes() {
        // Divergence is intent, not truncation.
        let old = format!("{BLOCK}full body prose\n");
        check(&old, &scan_of(&old), "full bIXly prose\n").expect("an edit passes");
    }

    #[test]
    fn an_empty_old_body_takes_content() {
        // Nothing to shrink into.
        let old = BLOCK.to_string();
        check(&old, &scan_of(&old), "fresh content\n").expect("growth into empty passes");
    }

    #[test]
    fn a_file_without_a_block_is_caught() {
        // No block: the whole text is the body, and the same rule applies.
        let old = "whole file body text\n";
        let error = check(old, &scan_of(old), "whole file ").expect_err("a prefix is a truncation");
        assert!(matches!(
            error,
            PatchError::WouldTruncate {
                returned: 11,
                total: 21,
                dropped: 10
            }
        ));
    }

    #[test]
    fn a_multi_byte_body_counts_characters_not_bytes() {
        // The read cuts on character boundaries; the guard counts characters.
        let old = format!("{BLOCK}héllo wörld héllo wörld\n");
        let error =
            check(&old, &scan_of(&old), "héllo wörld ").expect_err("a prefix is a truncation");
        assert_eq!(
            error,
            PatchError::WouldTruncate {
                returned: 12,
                total: 24,
                dropped: 12
            },
            "12 + 12 characters, though each side is more bytes"
        );
    }
}
