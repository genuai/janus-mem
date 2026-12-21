//! The writer: a patch becomes new bytes, and the bytes reach the disk under the
//! corpus lock, or nothing changes (SPEC §7.3).
//!
//! The pure half, in three jobs:
//!
//! 1. [`scan`] finds the byte range of every top-level key's value, and refuses
//!    the shapes it does not read.
//! 2. [`render_value`] decides how one value is written: bare, or double-quoted
//!    with a small escape set.
//! 3. [`plan`] replaces the smallest byte range that holds each value and copies
//!    everything else.
//!
//! The IO half, in two:
//!
//! 4. [`commit`] resolves the path it may write, compares the hash the caller saw
//!    with the bytes on disk, takes the corpus lock, compares again under it, and
//!    replaces the file.
//! 5. [`replace`] makes that replacement durable: temp file, `fsync`, `rename`,
//!    parent `fsync`. An existing document keeps its mode and owner; a new one
//!    takes the umask's mode ([`Mode`]).
//!
//! # What this module refuses to do
//!
//! [`plan`] reads no file and takes no lock. [`commit`] does not decide whether
//! writes are enabled, builds no receipt, and maps no error to a code or an exit
//! code: the surface does that (M7-4). It never refreshes the index (M7-17). A
//! refusal returns an error and no bytes, so a caller cannot write a half-patched
//! file. The one answer that is not a refusal is [`CommitError::Unsynced`]: the
//! bytes are written and only their survival across a crash is in doubt.
//!
//! # Creating a block
//!
//! `create_frontmatter` puts one block after any BOM and before the body. A file
//! that opens with `---` and never closes is body-only to the reader, so the new
//! block goes before it and the stray fence becomes the body's first line. The
//! alternative — refusing — would forbid a real document whose body opens with a
//! horizontal rule.
//!
//! # Invariants this module keeps (SPEC §7.3)
//!
//! * I1 — every byte outside the patched spans is identical.
//! * I2 — the newline style and the BOM are preserved.
//! * I3 — a refused patch produces no output at all.
//! * I4 — every accepted patch re-reads as valid frontmatter plus a body.
//! * I5 — other keys, key order, comments and quoting are untouched.

mod atomic;
mod chain;
mod commit;
mod document;
mod guard;
mod patch;
mod promote;
mod scan;
mod shrink;
mod supersede;
mod validate;
mod value;

pub use atomic::{Mode, replace, sync_parent_dir};
pub use chain::{Chain, LIMIT as CHAIN_LIMIT};
pub use commit::{CommitError, CommitOptions, Committed, Hooks, NoHooks, commit};
pub use document::{
    Document, create as create_document, new_target as document_target,
    overwrite as overwrite_document, plan as plan_document,
};
pub use guard::guard;
pub use patch::{Patch, Plan, plan};
pub use promote::{PromoteError, Source, adopted, check_link};
pub use scan::reason;
pub use scan::{KeySpan, Scan, ValueShape, ValueSpan, is_patch_key, scan};
pub use supersede::commit_pair;
pub use validate::{ACCEPTED_DATE, ACCEPTED_STATUS, validate};
pub use value::{PatchValue, render_patch_value, render_value};

use thiserror::Error;

/// Why a patch was refused.
///
/// One variant per refusal, and no path: the caller that owns the path adds it
/// (M7-4). Every variant is a refusal, never a partial write.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum PatchError {
    /// The request names no key, which is a usage error.
    #[error("the patch names no key")]
    EmptyRequest,
    /// The request names one key twice, which is a usage error.
    #[error("the patch names `{key}` twice")]
    DuplicateRequestKey {
        /// The key that appears twice.
        key: String,
    },
    /// A patch key is outside `[A-Za-z0-9][A-Za-z0-9._-]*`.
    ///
    /// A key is written as a line, so a newline, `: `, `#` or a quote inside a
    /// key would add or split a key (case 1.12c).
    #[error("`{key}` is not a key: use letters, digits, dot, underscore or dash")]
    KeyShape {
        /// The offending key, as the request wrote it.
        key: String,
    },
    /// The key's value has a shape the scanner does not read.
    ///
    /// The reason comes from [`reason`] and stays stable for consumers.
    #[error("`{key}` holds a value the writer cannot splice: {reason}")]
    UnsupportedShape {
        /// The key whose value is refused.
        key: String,
        /// Why it is refused, from [`reason`].
        reason: &'static str,
    },
    /// The document has no frontmatter block and the request did not ask for one.
    #[error("the document has no frontmatter; create it first or ask for one")]
    NoFrontmatter,
    /// The request writes a value the reader cannot interpret for a key the
    /// config interprets (§2.4, M7b-10).
    ///
    /// A retry with the same request cannot succeed, so this is a refusal. The
    /// message names the key, the value and the accepted set, because the
    /// caller must choose a different value.
    #[error("`{key}` = {value:?} is not a value a read accepts: use {accepted}")]
    InvalidValue {
        /// The key the request names.
        key: String,
        /// The value the request asks for, or `null`.
        value: String,
        /// The values the key accepts, in a reader's words.
        accepted: &'static str,
    },
    /// The key the write would store is not in the corpus's `[write] allow`
    /// (the 2026-11-21 write decision). A retry with the same key cannot
    /// succeed, so this is a refusal; the key is named as the request wrote it.
    #[error("`{key}` is not a key this corpus allows to write: [write] allow = [{allowed}]")]
    KeyNotAllowed {
        /// The key as the request wrote it.
        key: String,
        /// The allowlist as the corpus spells it, for the message.
        allowed: String,
    },
    /// The document is under an `[write] append_only` directory and exists, so
    /// it may not change (the 2026-11-21 write decision). The directory admits
    /// a new document, which is the append; this one is not new.
    #[error("append-only directory: an existing document may not change")]
    AppendOnly,
    /// A whole-file overwrite whose body is a strict prefix of the body on
    /// disk, with content in the dropped tail: the signature of a truncated
    /// read written back (the write-guard plan, 2026-12-21). The numbers are
    /// characters. A retry with the same body cannot succeed: the caller
    /// re-reads the full file, or forces the overwrite.
    #[error(
        "the write would truncate the body: {returned} of {total} characters, the last {dropped} are not in the write"
    )]
    WouldTruncate {
        /// Characters the write carries.
        returned: usize,
        /// Characters the file on disk holds.
        total: usize,
        /// Characters that would be lost.
        dropped: usize,
    },
}
