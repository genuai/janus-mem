//! The write-truncation guard (2026-12-21): a truncated read written back as a
//! whole file must be refused, and a real edit must pass.
//!
//! The failure this suite reproduces: `read_document` cuts the body at
//! `[mcp] max_chars` (4000 by default) and returns the `content_hash` of the
//! WHOLE file, so a truncated body carries a valid etag. Writing it back
//! replaces the file and deletes the tail. Every corpus here is a temporary
//! directory with a synthetic body: no vault text, no index, no wall clock.
//!
//! Group A: the guard catches a truncated write. Group B: real edits pass.
//! Group C: `--force` / `force` is the deliberate escape, and never bypasses
//! the etag. Group D: the read marks truncation with `total_chars`.

mod common;

use std::fs;
use std::path::Path;

use common::{janus, mcp_call, mcp_envelope, mcp_opening, write_document};
use serde_json::{Value, json};

/// The default `[mcp] max_chars`: what a read cuts at when the corpus says
/// nothing. The guard is cap-independent, but the fixtures reproduce a real
/// truncated read, so they cut at the real default.
const CAP: usize = 4000;

/// A body of exactly `chars` characters, ending in a letter, so any dropped
/// tail is content and never whitespace. Synthetic by construction.
fn prose(chars: usize) -> String {
    const SENTENCE: &str = "The quick brown fox jumps over the lazy dog. ";
    let mut out = String::new();
    while out.len() < chars + SENTENCE.len() {
        out.push_str(SENTENCE);
    }
    let end = out
        .char_indices()
        .nth(chars)
        .map(|(i, _)| i)
        .unwrap_or(out.len());
    out.truncate(end);
    let last = out.chars().count();
    if out.chars().nth(last - 1).is_some_and(char::is_whitespace) {
        let b = out
            .char_indices()
            .nth(last - 1)
            .map(|(i, _)| i)
            .unwrap_or(0);
        out.replace_range(b..b + 1, "x");
    }
    assert_eq!(out.chars().count(), chars, "the fixture body must be exact");
    out
}

/// One document, written as the writer renders it: block, then body byte for
/// byte, so the reader's body is exactly `body`.
fn doc(frontmatter: &str, body: &str) -> String {
    format!("---\n{frontmatter}---\n{body}")
}

const FM: &str = "status: active\ntitle: Long\n";

/// A corpus with one document and no index, plus the document's bytes.
fn scratch(text: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"shrink\"\n\n[embedding]\nenabled = false\n",
    )
    .expect("write the config");
    write_document(dir.path(), "notes/long.md", text);
    (dir, text.to_owned())
}

/// The last `n` characters of `text`, the part a truncated write must keep.
fn tail(text: &str, n: usize) -> String {
    let count = text.chars().count();
    let from = count.saturating_sub(n);
    let start = text.char_indices().nth(from).map(|(i, _)| i).unwrap_or(0);
    text[start..].to_owned()
}

// ───────────────────────────── helpers ─────────────────────────────

/// `janus read <rel> --json`, parsed.
fn read_json(root: &Path, rel: &str) -> Value {
    let output = janus()
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("read")
        .arg(rel)
        .arg("--json")
        .output()
        .expect("run janus read");
    assert_eq!(
        output.status.code(),
        Some(0),
        "read failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("read --json is one JSON object")
}

/// `janus read <rel>` in text mode: the body and the truncation marker.
fn read_text(root: &Path, rel: &str) -> String {
    let output = janus()
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("read")
        .arg(rel)
        .output()
        .expect("run janus read");
    assert_eq!(output.status.code(), Some(0), "read failed");
    String::from_utf8(output.stdout).expect("stdout is UTF-8")
}

/// A frontmatter file for `janus write --frontmatter`.
fn frontmatter_file(dir: &tempfile::TempDir, yaml: &str) -> std::path::PathBuf {
    let path = dir.path().join("fm-input.yaml");
    fs::write(&path, yaml).expect("write the frontmatter file");
    path
}

/// One `janus write --overwrite --json` with the body on stdin. Returns the
/// exit code, the parsed stdout, and the file's bytes afterwards.
fn write_back(
    root: &Path,
    fm: &tempfile::TempDir,
    body: &str,
    hash: &str,
    extra: &[&str],
) -> (Option<i32>, Value, String) {
    let fm_path = frontmatter_file(fm, FM);
    let mut command = janus();
    command
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("write")
        .arg("notes/long.md")
        .arg("--overwrite")
        .arg("--expect-hash")
        .arg(hash)
        .arg("--frontmatter")
        .arg(&fm_path)
        .arg("--body")
        .arg("-")
        .arg("--json");
    command.args(extra);
    let output = command
        .write_stdin(body.as_bytes())
        .output()
        .expect("run janus write");
    let on_disk =
        fs::read_to_string(root.join("notes/long.md")).expect("the document still exists");
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let parsed: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("write --json stdout is not JSON ({error}):\n{stdout}"));
    (output.status.code(), parsed, on_disk)
}

/// One `write_document` call over MCP.
fn mcp_write(root: &Path, arguments: Value) -> Value {
    let script = format!(
        "{}{}",
        mcp_opening(),
        mcp_call(2, "write_document", arguments)
    );
    let session = common::mcp(root, true, &script);
    assert_eq!(session.answers.len(), 2, "{:?}", session.answers);
    assert_eq!(session.code, Some(0), "stderr:\n{}", session.stderr);
    mcp_envelope(&session.answers[1]).clone()
}

/// One `read_document` call over MCP.
fn mcp_read(root: &Path, arguments: Value) -> Value {
    let script = format!(
        "{}{}",
        mcp_opening(),
        mcp_call(2, "read_document", arguments)
    );
    let session = common::mcp(root, true, &script);
    assert_eq!(session.answers.len(), 2, "{:?}", session.answers);
    mcp_envelope(&session.answers[1]).clone()
}

/// The guard's refusal, asserted with the evidence a red run needs: the exit
/// code, the code, and whether the tail survived on disk.
fn assert_refused(code: Option<i32>, answer: &Value, on_disk: &str, original: &str, keep: usize) {
    let kept = tail(on_disk, keep);
    assert_ne!(
        code,
        Some(0),
        "the truncated write was ACCEPTED (exit {code:?}); the file on disk is now {} characters and the tail is destroyed. refusal was required",
        on_disk.chars().count()
    );
    assert_eq!(code, Some(4), "a refusal is exit 4, got {code:?}: {answer}");
    assert_eq!(answer["code"], json!("would_truncate"), "{answer}");
    assert!(
        on_disk.ends_with(&kept) && kept == tail(original, keep),
        "the refusal must leave the bytes untouched: disk is {} characters, expected {}",
        on_disk.chars().count(),
        original.chars().count()
    );
}

// ──────────────────── group A: the guard catches truncation ────────────────────

#[test]
fn a_truncated_read_written_back_is_refused_cli() {
    let body = prose(7812);
    let (dir, original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");

    let read = read_json(root, "notes/long.md");
    assert_eq!(
        read["truncated"],
        json!(true),
        "the fixture read must be truncated"
    );
    let cut_body = read["body"].as_str().expect("a body").to_owned();
    assert_eq!(cut_body.chars().count(), CAP, "the read cuts at the cap");

    let (code, answer, on_disk) = write_back(
        root,
        &fm,
        &cut_body,
        read["content_hash"].as_str().expect("hash"),
        &[],
    );
    assert_refused(code, &answer, &on_disk, &original, 200);
}

#[test]
fn a_truncated_read_written_back_is_refused_mcp() {
    let body = prose(7812);
    let (dir, original) = scratch(&doc(FM, &body));
    let root = dir.path();

    let read = mcp_read(root, json!({ "path": "notes/long.md" }));
    assert_eq!(
        read["truncated"],
        json!(true),
        "the fixture read must be truncated"
    );

    let envelope = mcp_write(
        root,
        json!({
            "path": "notes/long.md",
            "frontmatter": { "title": "Long", "status": "active" },
            "body": read["body"],
            "mode": "overwrite",
            "expected_hash": read["content_hash"],
        }),
    );
    let on_disk = fs::read_to_string(root.join("notes/long.md")).expect("the document");
    assert_eq!(
        envelope["ok"],
        json!(false),
        "the MCP write must be refused: {envelope}"
    );
    assert_eq!(envelope["code"], json!("would_truncate"), "{envelope}");
    assert!(
        on_disk.ends_with(&tail(&original, 200)),
        "the refusal must leave the bytes untouched"
    );
}

#[test]
fn one_character_over_the_cap_is_caught() {
    // The smallest possible truncation: one character is all a capped read
    // drops. A guard with a size floor would miss it.
    let body = prose(CAP + 1);
    let (dir, original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");

    let read = read_json(root, "notes/long.md");
    assert_eq!(read["truncated"], json!(true));
    let (code, answer, on_disk) = write_back(
        root,
        &fm,
        read["body"].as_str().expect("body"),
        read["content_hash"].as_str().expect("hash"),
        &[],
    );
    assert_refused(code, &answer, &on_disk, &original, 1);
}

#[test]
fn wiping_the_body_to_empty_is_refused() {
    // Empty is a strict prefix of every body: the guard catches an accidental
    // wipe the same way it catches a truncation. `--force` is the way through.
    let body = prose(500);
    let (dir, original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let hash = read_json(root, "notes/long.md")["content_hash"]
        .as_str()
        .expect("hash")
        .to_owned();

    let (code, answer, on_disk) = write_back(root, &fm, "", &hash, &[]);
    assert_refused(code, &answer, &on_disk, &original, 50);
}

#[test]
fn a_multibyte_body_is_caught_without_panicking() {
    // The read cuts on character boundaries; the guard compares characters.
    // A body of multi-byte characters must be caught like any other.
    let body: String = "héllo wörld ünïcode ".repeat(400);
    let body = body.chars().take(8200).collect::<String>();
    let text = doc(FM, &body);
    let (dir, original) = scratch(&text);
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");

    let read = read_json(root, "notes/long.md");
    assert_eq!(read["truncated"], json!(true));
    let (code, answer, on_disk) = write_back(
        root,
        &fm,
        read["body"].as_str().expect("body"),
        read["content_hash"].as_str().expect("hash"),
        &[],
    );
    assert_refused(code, &answer, &on_disk, &original, 100);
}

#[test]
fn a_file_without_frontmatter_is_caught() {
    // No block: the reader's body is the whole file, and the same rule applies.
    let body = prose(7812);
    let (dir, original) = scratch(&body);
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");

    let read = read_json(root, "notes/long.md");
    assert_eq!(read["truncated"], json!(true));
    let fm_path = frontmatter_file(&fm, "{}\n");
    let mut command = janus();
    command
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("write")
        .arg("notes/long.md")
        .arg("--overwrite")
        .arg("--expect-hash")
        .arg(read["content_hash"].as_str().expect("hash"))
        .arg("--frontmatter")
        .arg(&fm_path)
        .arg("--body")
        .arg("-")
        .arg("--json");
    let output = command
        .write_stdin(read["body"].as_str().expect("body").as_bytes())
        .output()
        .expect("run janus write");
    let on_disk = fs::read_to_string(root.join("notes/long.md")).expect("the document");
    let answer: Value = serde_json::from_slice(&output.stdout).expect("write --json is JSON");
    assert_refused(output.status.code(), &answer, &on_disk, &original, 200);
}

#[test]
fn a_dry_run_reports_the_refusal_and_writes_nothing() {
    // A rehearsal must surface the refusal before anything commits.
    let body = prose(7812);
    let (dir, original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");

    let read = read_json(root, "notes/long.md");
    let (code, answer, on_disk) = write_back(
        root,
        &fm,
        read["body"].as_str().expect("body"),
        read["content_hash"].as_str().expect("hash"),
        &["--dry-run"],
    );
    assert_refused(code, &answer, &on_disk, &original, 200);
}

// ──────────────────── group B: real edits pass ────────────────────

#[test]
fn an_append_passes() {
    // The old body is the prefix, never the reverse: appends are the common
    // journal shape and must never be refused.
    let body = prose(500);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    let hash = read["content_hash"].as_str().expect("hash").to_owned();

    let new_body = format!("{body}\n\nA new section, appended.\n");
    let (code, answer, on_disk) = write_back(root, &fm, &new_body, &hash, &[]);
    assert_eq!(code, Some(0), "an append must pass: {answer}");
    assert!(on_disk.ends_with("A new section, appended.\n"), "{on_disk}");
}

#[test]
fn a_middle_edit_passes() {
    // Editing the middle breaks the prefix: divergence is intent, not truncation.
    let body = prose(500);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    let hash = read["content_hash"].as_str().expect("hash").to_owned();

    let mut edited = body.clone();
    let at = edited.char_indices().nth(120).map(|(i, _)| i).unwrap_or(0);
    edited.replace_range(at..at + 1, "Z");
    let (code, answer, on_disk) = write_back(root, &fm, &edited, &hash, &[]);
    assert_eq!(code, Some(0), "a middle edit must pass: {answer}");
    assert!(on_disk.contains('Z'), "the edit must land");
}

#[test]
fn a_full_rewrite_passes() {
    // A rewrite that is not a prefix is a different document, not a truncated one.
    let body = prose(500);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    let hash = read["content_hash"].as_str().expect("hash").to_owned();

    let (code, answer, on_disk) =
        write_back(root, &fm, "A completely different document.\n", &hash, &[]);
    assert_eq!(code, Some(0), "a full rewrite must pass: {answer}");
    assert_eq!(on_disk, doc(FM, "A completely different document.\n"));
}

#[test]
fn an_identical_writeback_passes() {
    // Writing back what a full read returned, unchanged, is not a strict
    // prefix. An idempotent write is never refused.
    let body = prose(100);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    assert_eq!(read["truncated"], json!(false));

    let (code, answer, on_disk) = write_back(
        root,
        &fm,
        read["body"].as_str().expect("body"),
        read["content_hash"].as_str().expect("hash"),
        &[],
    );
    assert_eq!(code, Some(0), "an identical write-back must pass: {answer}");
    assert_eq!(on_disk, doc(FM, &body));
}

#[test]
fn a_frontmatter_only_change_passes() {
    // The body is untouched; only the block changes. The guard speaks of the
    // body, so this passes.
    let body = prose(500);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    let hash = read["content_hash"].as_str().expect("hash").to_owned();

    let fm_path = frontmatter_file(&fm, "title: Long\nstatus: draft\n");
    let mut command = janus();
    command
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("write")
        .arg("notes/long.md")
        .arg("--overwrite")
        .arg("--expect-hash")
        .arg(&hash)
        .arg("--frontmatter")
        .arg(&fm_path)
        .arg("--body")
        .arg("-")
        .arg("--json");
    let output = command
        .write_stdin(body.as_bytes())
        .output()
        .expect("run janus write");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let on_disk = fs::read_to_string(root.join("notes/long.md")).expect("the document");
    assert!(on_disk.contains("status: draft"));
    assert!(on_disk.ends_with(&tail(&body, 40)));
}

#[test]
fn a_whitespace_only_dropped_tail_passes() {
    // The exception: a prefix whose dropped tail is pure whitespace loses no
    // content, so it is not a truncation. A harness that trims the final
    // newline must not be refused.
    let body = format!("{}   \n", prose(500));
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    let hash = read["content_hash"].as_str().expect("hash").to_owned();

    let trimmed = body.trim_end().to_owned();
    let (code, answer, on_disk) = write_back(root, &fm, &trimmed, &hash, &[]);
    assert_eq!(
        code,
        Some(0),
        "a whitespace-only tail is not content: {answer}"
    );
    assert_eq!(on_disk, doc(FM, &trimmed));
}

#[test]
fn an_empty_old_file_takes_content() {
    // Nothing to shrink into: writing content into an empty body is growth.
    let (dir, _original) = scratch(&doc(FM, ""));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    let hash = read["content_hash"].as_str().expect("hash").to_owned();

    let (code, answer, on_disk) = write_back(root, &fm, "Fresh content.\n", &hash, &[]);
    assert_eq!(
        code,
        Some(0),
        "growth into an empty body must pass: {answer}"
    );
    assert!(on_disk.ends_with("Fresh content.\n"));
}

#[test]
fn janus_set_leaves_the_body_alone() {
    // `set` patches frontmatter keys and never writes a body byte, so the
    // guard does not speak of it. The tail survives untouched.
    let body = prose(7812);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let read = read_json(root, "notes/long.md");
    let hash = read["content_hash"].as_str().expect("hash").to_owned();

    let output = janus()
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("set")
        .arg("notes/long.md")
        .arg("--expect-hash")
        .arg(&hash)
        .arg("--key")
        .arg("status=draft")
        .output()
        .expect("run janus set");
    assert_eq!(
        output.status.code(),
        Some(0),
        "set must pass: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let on_disk = fs::read_to_string(root.join("notes/long.md")).expect("the document");
    assert!(on_disk.contains("status: draft"));
    assert!(
        on_disk.ends_with(&tail(&body, 200)),
        "the body tail must survive"
    );
}

// ──────────────────── group C: the escape hatch ────────────────────

#[test]
fn force_allows_a_deliberate_trim_cli() {
    // `--force` is the deliberate path: the same truncated write, refused
    // without the flag, lands with it.
    let body = prose(7812);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");
    let cut_body = read["body"].as_str().expect("body").to_owned();

    let (code, answer, on_disk) = write_back(
        root,
        &fm,
        &cut_body,
        read["content_hash"].as_str().expect("hash"),
        &["--force"],
    );
    assert_eq!(
        code,
        Some(0),
        "force must let a deliberate rewrite land: {answer}"
    );
    assert_eq!(
        on_disk,
        doc(FM, &cut_body),
        "the file is now exactly what the write carried"
    );
}

#[test]
fn force_allows_a_deliberate_trim_mcp() {
    let body = prose(7812);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let read = mcp_read(root, json!({ "path": "notes/long.md" }));

    let envelope = mcp_write(
        root,
        json!({
            "path": "notes/long.md",
            "frontmatter": { "title": "Long", "status": "active" },
            "body": read["body"],
            "mode": "overwrite",
            "expected_hash": read["content_hash"],
            "force": true,
        }),
    );
    assert_eq!(
        envelope["ok"],
        json!(true),
        "force:true must land: {envelope}"
    );
    let on_disk = fs::read_to_string(root.join("notes/long.md")).expect("the document");
    assert_eq!(
        on_disk.chars().count(),
        doc(FM, read["body"].as_str().expect("body"))
            .chars()
            .count()
    );
}

#[test]
fn force_never_bypasses_the_etag() {
    // Force skips the truncation guard only. A stale hash is still a conflict:
    // the caller must re-read before overwriting anything.
    let body = prose(7812);
    let (dir, original) = scratch(&doc(FM, &body));
    let root = dir.path();
    let fm = tempfile::tempdir().expect("frontmatter tempdir");
    let read = read_json(root, "notes/long.md");

    let (code, answer, on_disk) = write_back(
        root,
        &fm,
        read["body"].as_str().expect("body"),
        "0000000000000000000000000000000000000000000000000000000000000000",
        &["--force"],
    );
    assert_eq!(
        code,
        Some(3),
        "a stale hash is a conflict even with force: {answer}"
    );
    assert_eq!(answer["code"], json!("conflict"), "{answer}");
    assert_eq!(on_disk, original, "a conflict writes nothing");
}

#[test]
fn force_without_overwrite_is_a_usage_error() {
    // `--force` has one meaning: an overwrite on purpose. Alone it is usage.
    let body = prose(100);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();

    let output = janus()
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("write")
        .arg("notes/long.md")
        .arg("--create")
        .arg("--force")
        .output()
        .expect("run janus write");
    assert_eq!(
        output.status.code(),
        Some(2),
        "clap refuses the combination"
    );
}

// ──────────────────── group D: the read marks truncation ────────────────────

#[test]
fn a_truncated_read_reports_total_chars() {
    // The marking: a truncated read says how much of the file came back, so a
    // partial read cannot pass as whole.
    let body = prose(7812);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();

    let read = read_json(root, "notes/long.md");
    assert_eq!(read["truncated"], json!(true));
    assert_eq!(
        read["total_chars"],
        json!(7812),
        "total_chars is the full body"
    );
    assert_eq!(read["body"].as_str().expect("body").chars().count(), CAP);
}

#[test]
fn a_full_read_reports_not_truncated() {
    let body = prose(100);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();

    let read = read_json(root, "notes/long.md");
    assert_eq!(read["truncated"], json!(false));
    assert_eq!(read["total_chars"], json!(100));
}

#[test]
fn the_cli_marker_shows_both_numbers() {
    // The text form says what is missing, not just what came back.
    let body = prose(7812);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();

    let text = read_text(root, "notes/long.md");
    assert!(
        text.contains(&format!("[{CAP} of 7812 characters")),
        "the marker must name both numbers, got:\n{}",
        text.lines().last().unwrap_or("")
    );
}

#[test]
fn mcp_read_carries_the_marking() {
    let body = prose(7812);
    let (dir, _original) = scratch(&doc(FM, &body));
    let root = dir.path();

    let read = mcp_read(root, json!({ "path": "notes/long.md" }));
    assert_eq!(read["ok"], json!(true), "{read}");
    assert_eq!(read["truncated"], json!(true));
    assert_eq!(read["total_chars"], json!(7812));
    assert!(read["content_hash"].as_str().is_some_and(|h| h.len() == 64));
}
