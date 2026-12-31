//! The whole-file write: one frontmatter block from the request, then the body
//! (SPEC §9.3, M7-5).
//!
//! [`plan`] is pure. It renders each value through [`super::value::render_value`],
//! so a key is one `key: value` line and a value that needs quoting gets it. The
//! body is appended byte for byte: no newline is added, removed or translated.
//!
//! # Create and overwrite
//!
//! A create writes a path that does not exist. [`create`] passes [`Mode::New`],
//! and the atomic layer creates the target with `create_new`, never a rename:
//! a rename would replace a file the caller did not name (M7-27). An overwrite
//! replaces bytes the caller proved it had seen, through the same checked commit
//! the patch uses.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::config::{self, Config};
use crate::id::Blake3Hash;

use super::PatchError;
use super::atomic::{self, Mode};
use super::commit::{self, CommitError, CommitOptions, Committed};
use super::guard;
use super::scan::{self, Scan, ValueShape, is_patch_key};
use super::shrink;
use super::validate;
use super::value::{PatchValue, render_patch_value};

/// The whole file a request asks for, and the facts a receipt reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// The bytes to write, as text.
    pub text: String,
    /// Keys whose bytes differ after the write, sorted.
    pub changed_keys: Vec<String>,
    /// Keys the old file did not have, sorted. Every key for a create.
    pub appended_keys: Vec<String>,
    /// blake3 of the old bytes; `None` for a create.
    pub old_hash: Option<String>,
    /// Length of the old file; zero for a create.
    pub bytes_before: usize,
    /// True when the old file had no block, so this write inserts one. A block
    /// that cannot be read is not one that was absent.
    pub created_block: bool,
}

impl Document {
    /// blake3 of the bytes this document would write.
    #[must_use]
    pub fn new_hash(&self) -> String {
        Blake3Hash::of_bytes(self.text.as_bytes()).to_hex()
    }
}

/// Builds the whole file, or refuses a key that cannot be a line.
///
/// `path` is the name the caller gave, corpus-relative. It feeds the corpus
/// write policy: a key the `[write] allow` list does not hold refuses, and an
/// overwrite of a document under an `[write] append_only` directory refuses,
/// because such a directory admits a new document but never a change to one
/// that exists. A create under it passes.
///
/// `existing` is the old bytes, when the file exists. It decides
/// `changed_keys`, `appended_keys` and the old hash: a whole-file write
/// replaces everything else. The old keys are read with the scanner, so a key's
/// bytes are the bytes the file has, quoting included (M7b-11). Bytes that are
/// not UTF-8 have no readable keys, so every key counts as changed and
/// appended, and the hash still describes the bytes the caller saw.
///
/// `config` decides which keys the reader interprets, and therefore which values
/// the writer may store: a value the reader cannot interpret is refused before
/// any byte is built (M7b-7). No file is read.
///
/// `force` skips the truncation guard (the write-guard plan, 2026-12-21): an
/// overwrite whose body is a strict prefix of the body on disk is refused as a
/// truncated read written back, unless the caller forces it. The guard speaks
/// only of overwrites; a create has no body to truncate.
///
/// # Errors
///
/// [`PatchError::KeyShape`] when a key is outside
/// `[A-Za-z0-9][A-Za-z0-9._-]*`. A key is written as a line, so a newline or a
/// colon inside one would add or split a key. [`PatchError::InvalidValue`] when a
/// checked key holds a value the reader cannot interpret. [`PatchError::KeyNotAllowed`]
/// when a key is outside the `[write] allow` list,
/// [`PatchError::AppendOnly`] when the write overwrites a document under an
/// `[write] append_only` directory, and [`PatchError::WouldTruncate`] when an
/// overwrite would cut the body's tail and `force` is not set.
pub fn plan(
    config: &Config,
    path: &Path,
    frontmatter: &BTreeMap<String, PatchValue>,
    body: &str,
    existing: Option<&[u8]>,
    force: bool,
) -> Result<Document, PatchError> {
    for (key, value) in frontmatter {
        if !is_patch_key(key) {
            return Err(PatchError::KeyShape { key: key.clone() });
        }
        // A flow sequence is refused on a key a reader reads as one scalar, and
        // taken as it is written on a key the reader reads as a list.
        if value.is_flow()
            && config
                .field_of(key)
                .is_some_and(|field| !validate::reads_as_list(field))
        {
            return Err(PatchError::InvalidValue {
                key: key.clone(),
                value: render_patch_value(value),
                accepted: validate::accepted_for(config, key),
            });
        }
        validate::validate(config, key, value.as_scalar())?;
    }
    // The write policy: an overwrite of an existing document mutates it, and a
    // create under an append-only directory is the append the directory admits.
    let key_names: Vec<&str> = frontmatter.keys().map(String::as_str).collect();
    guard::guard(config, path, &key_names, existing.is_some())?;

    let old_text = existing.and_then(|bytes| std::str::from_utf8(bytes).ok());
    let old_scan = old_text.and_then(|text| scan::scan(text).ok());
    // The truncation guard (2026-12-21): a whole-file overwrite whose body is a
    // strict prefix of the body on disk is a truncated read written back. It
    // runs before any byte is built, so a refusal leaves the file untouched.
    // A file the scanner cannot read has no comparable body, as elsewhere in
    // this function.
    if !force && let (Some(old_text), Some(old_scan)) = (old_text, old_scan.as_ref()) {
        shrink::check(old_text, old_scan, body)?;
    }
    // A block that cannot be read is not a block that was absent (M7b-20).
    let created_block = match &old_scan {
        Some(scan) => scan.span.is_empty(),
        None => existing.is_none(),
    };

    let mut text = String::with_capacity(body.len() + 32);
    text.push_str(scan::FENCE);
    text.push('\n');
    // A `BTreeMap` iterates in key order, so both lists come out sorted.
    let mut changed_keys = Vec::with_capacity(frontmatter.len());
    let mut appended_keys = Vec::new();
    for (key, value) in frontmatter {
        let rendered = render_patch_value(value);
        text.push_str(key);
        text.push_str(": ");
        text.push_str(&rendered);
        text.push('\n');
        match old_value(old_scan.as_ref(), old_text, key) {
            // The key's bytes are already the bytes the write renders.
            OldValue::Bytes(old) if old == rendered => {}
            OldValue::Bytes(_) | OldValue::Unreadable => changed_keys.push(key.clone()),
            OldValue::Missing => {
                changed_keys.push(key.clone());
                appended_keys.push(key.clone());
            }
        }
    }
    text.push_str(scan::FENCE);
    text.push('\n');
    text.push_str(body);

    Ok(Document {
        text,
        changed_keys,
        appended_keys,
        old_hash: existing.map(|bytes| Blake3Hash::of_bytes(bytes).to_hex()),
        bytes_before: existing.map_or(0, <[u8]>::len),
        created_block,
    })
}

/// What the old block holds for one key.
enum OldValue<'a> {
    /// The value bytes the scanner found, for a byte comparison.
    Bytes(&'a str),
    /// The key is in the block, but its bytes cannot be called unchanged: the
    /// scanner refused the shape, or a trailing comment would be dropped.
    Unreadable,
    /// The block holds no such key, or holds no readable key at all.
    Missing,
}

/// Reads one key from the old block.
///
/// A block the scanner refuses holds no readable key, so every key answers
/// [`OldValue::Missing`]. A key the scanner refuses answers
/// [`OldValue::Unreadable`], as does a line whose trailing comment the
/// re-render would drop. Both report a change: a receipt that under-reports a
/// change is worse than one that over-reports (M7b-20).
fn old_value<'a>(scan: Option<&Scan>, text: Option<&'a str>, key: &str) -> OldValue<'a> {
    let (Some(scan), Some(text)) = (scan, text) else {
        return OldValue::Missing;
    };
    match scan.keys.iter().find(|span| span.key == key) {
        None => OldValue::Missing,
        Some(span)
            if matches!(span.shape, ValueShape::Unsupported(_)) || span.value.comment.is_some() =>
        {
            OldValue::Unreadable
        }
        Some(span) => OldValue::Bytes(&text[span.value.start..span.value.end]),
    }
}

/// The file a create would write, resolved inside the corpus.
///
/// A create names a path that does not exist, so the file cannot be
/// canonicalized. The parent directory may not exist yet either, so the
/// nearest existing ancestor is canonicalized and confined, and the missing
/// tail is appended unchecked for links: nothing exists there to resolve.
/// A parent outside the corpus, or inside `.git` or `.janus`, is refused
/// before any IO on the target. Creation of the missing tail is left to
/// [`atomic::replace`], under the corpus lock.
///
/// # Errors
///
/// [`CommitError::OutsideCorpus`] when the parent resolves outside the root
/// or into a forbidden directory, and [`CommitError::Io`] when no existing
/// ancestor of the parent resolves or the nearest existing ancestor is not
/// a directory.
pub fn new_target(root: &Path, path: &Path) -> Result<PathBuf, CommitError> {
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let name = candidate.file_name().ok_or_else(|| {
        io_failure(
            path,
            io::Error::new(io::ErrorKind::InvalidInput, "the path has no file name"),
        )
    })?;
    let parent = candidate
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .ok_or_else(|| {
            io_failure(
                path,
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the path has no parent directory",
                ),
            )
        })?;
    let root = dunce::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    // Walk up until a component resolves. The missing tail is collected
    // deepest-first and re-appended in order below. A nearest ancestor that
    // is not a directory is refused below, before any write to the target, so
    // a preview or a supersede cannot report an impossible write.
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = parent.to_path_buf();
    let ancestor = loop {
        match dunce::canonicalize(&probe) {
            Ok(resolved) => break resolved,
            Err(_) => {
                let Some(component) = probe.file_name() else {
                    return Err(io_failure(
                        path,
                        io::Error::new(
                            io::ErrorKind::NotFound,
                            "no existing ancestor of the parent resolves",
                        ),
                    ));
                };
                missing.push(component.to_os_string());
                let Some(up) = probe.parent().map(Path::to_path_buf) else {
                    return Err(io_failure(
                        path,
                        io::Error::new(
                            io::ErrorKind::NotFound,
                            "no existing ancestor of the parent resolves",
                        ),
                    ));
                };
                probe = up;
            }
        }
    };
    let Some(relative) = ancestor.strip_prefix(&root).ok() else {
        return Err(CommitError::OutsideCorpus {
            path: path.to_path_buf(),
        });
    };
    let enters_forbidden = relative.components().any(|component| {
        matches!(
            component,
            Component::Normal(name) if config::is_forbidden_dir(name)
        )
    }) || missing.iter().any(|name| config::is_forbidden_dir(name));
    if enters_forbidden {
        return Err(CommitError::OutsideCorpus {
            path: path.to_path_buf(),
        });
    }
    let mut target = ancestor;
    let ancestor_is_dir = target.is_dir();
    for component in missing.iter().rev() {
        target.push(component);
    }
    target.push(name);
    if !ancestor_is_dir {
        let source = fs::metadata(&target).err().unwrap_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotADirectory,
                "a parent of the path is not a directory",
            )
        });
        return Err(io_failure(path, source));
    }
    Ok(target)
}

/// Creates `target`, or answers that it exists.
///
/// The corpus lock is held from before the existence check to after the bytes
/// are synced, so two creates cannot both think the path is free (M7-9). The
/// check itself is `create_new`, which no race can turn into an overwrite.
///
/// # Errors
///
/// [`CommitError::Exists`] when the path is already there. Every other failure
/// is the one [`atomic::replace`] names.
pub fn create(
    target: &Path,
    document: &Document,
    options: &CommitOptions<'_>,
) -> Result<(), CommitError> {
    let _lock = commit::take_lock(&options.root, options.config, options.timeout)?;
    atomic::replace(target, document.text.as_bytes(), Mode::New)
}

/// Replaces the whole file under the corpus lock, or refuses a stale hash.
///
/// # Errors
///
/// The failures of a checked commit: a conflict, a busy corpus, and the IO
/// failures a replace can have.
pub fn overwrite(
    document: &Document,
    options: &CommitOptions<'_>,
) -> Result<Committed, CommitError> {
    let old = document.old_hash.as_deref().unwrap_or_default();
    commit::commit_bytes(
        old,
        document.text.as_bytes(),
        document.bytes_before,
        options,
    )
}

/// An IO failure that names the path it happened to.
fn io_failure(path: &Path, source: io::Error) -> CommitError {
    CommitError::Io {
        path: path.to_path_buf(),
        source,
    }
}
