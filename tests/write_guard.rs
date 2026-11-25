//! The corpus write policy of `[write]` (the 2026-11-21 write decision): the
//! frontmatter allowlist, and the append-only directories.
//!
//! Every case drives the binary and reads the bytes on disk afterwards, so a
//! refusal is an unchanged file and a pass is a changed one. The policy is
//! per-corpus, so each case writes its own `janus.toml`; no case reads the
//! wall clock or opens a port.

mod common;

use std::fs;
use std::path::Path;
use std::process::Output;

use common::{janus, write_document};

/// The one document a key-patch names, with a body long enough to prove.
const ONE: &str = "---\ntitle: One\nstatus: active\nowner: ada\n---\n\n# One\n\nfirst prose\n";

/// [`ONE`] after `status: draft`, byte for byte: the body and the keys the
/// patch did not name keep their bytes.
const ONE_AFTER: &str = "---\ntitle: One\nstatus: draft\nowner: ada\n---\n\n# One\n\nfirst prose\n";

// ──────────────────────────────── helpers ──────────────────────────────────

/// One corpus with the `[write]` section the case names, and its documents.
fn scratch(write_section: &str, documents: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        format!(
            "index_dir = \".janus\"\ncorpus_id = \"guard\"\n\n\
             [embedding]\nenabled = false\n\n\
             {write_section}"
        ),
    )
    .expect("write the config");
    for (rel, text) in documents {
        write_document(dir.path(), rel, text);
    }
    dir
}

/// The corpus every case configures: the allowlist the decision names.
const ALLOW: &str = "[write]\nallow = [\"type\", \"title\", \"status\", \"date\"]\n";

/// The same corpus with one append-only directory.
const APPEND_ONLY: &str =
    "[write]\nallow = [\"type\", \"title\", \"status\", \"date\"]\nappend_only = [\"journals/\"]\n";

/// The blake3 of one file, which is the etag a read reports.
fn hash(root: &Path, rel: &str) -> String {
    blake3::hash(&fs::read(root.join(rel)).expect("read the document"))
        .to_hex()
        .to_string()
}

/// Runs `janus` with the arguments a case names.
fn run(args: &[&str]) -> Output {
    janus()
        .env("RUST_LOG", "off")
        .args(args)
        .output()
        .expect("run janus")
}

/// Runs `janus set` against one corpus root.
fn set(root: &Path, args: &[&str]) -> Output {
    let mut all = vec!["--vault", root.to_str().expect("a UTF-8 path"), "set"];
    all.extend_from_slice(args);
    run(&all)
}

/// One command's stderr and its exit code, which must be the one a case names.
fn failed(output: Output, expected: i32) -> String {
    let code = output.status.code().expect("the command exited");
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    assert_eq!(code, expected, "stdout:\n{stdout}");
    assert_eq!(stdout, "", "a failure writes no receipt");
    String::from_utf8(output.stderr).expect("stderr is UTF-8")
}

// ───────────────────────────── the allowlist ───────────────────────────────

#[test]
fn a_key_on_the_allowlist_passes() {
    let dir = scratch(ALLOW, &[("notes/one.md", ONE)]);
    let root = dir.path();

    let output = set(
        root,
        &[
            "notes/one.md",
            "--expect-hash",
            &hash(root, "notes/one.md"),
            "--key",
            "status=draft",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(root.join("notes/one.md")).expect("the written document"),
        ONE_AFTER
    );
}

#[test]
fn a_key_outside_the_allowlist_refuses_and_names_it() {
    let dir = scratch(ALLOW, &[("notes/one.md", ONE)]);
    let root = dir.path();

    let stderr = failed(
        set(
            root,
            &[
                "notes/one.md",
                "--expect-hash",
                &hash(root, "notes/one.md"),
                "--key",
                "owner=eve",
            ],
        ),
        4,
    );
    assert!(
        stderr.contains("owner"),
        "the error names the key: {stderr}"
    );
    assert!(
        stderr.contains("allow"),
        "the error names the list: {stderr}"
    );
    // The refusal writes nothing.
    assert_eq!(
        fs::read_to_string(root.join("notes/one.md")).expect("the document"),
        ONE
    );
}

#[test]
fn a_key_passes_through_the_field_its_alias_names() {
    // The vault's own alias convention keeps working under a list that names
    // the canonical field.
    let dir = scratch(ALLOW, &[("notes/one.md", ONE)]);
    let root = dir.path();

    let output = set(
        root,
        &[
            "notes/one.md",
            "--expect-hash",
            &hash(root, "notes/one.md"),
            "--key",
            "state=draft",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let written = fs::read_to_string(root.join("notes/one.md")).expect("the written document");
    assert!(written.contains("state: draft"), "{written}");
}

#[test]
fn a_patch_mixed_with_one_unlisted_key_refuses_as_a_whole() {
    let dir = scratch(ALLOW, &[("notes/one.md", ONE)]);
    let root = dir.path();

    let stderr = failed(
        set(
            root,
            &[
                "notes/one.md",
                "--expect-hash",
                &hash(root, "notes/one.md"),
                "--key",
                "status=draft",
                "--key",
                "owner=eve",
            ],
        ),
        4,
    );
    assert!(stderr.contains("owner"), "{stderr}");
    // The listed key did not half-apply.
    assert_eq!(
        fs::read_to_string(root.join("notes/one.md")).expect("the document"),
        ONE
    );
}

#[test]
fn a_whole_file_write_checks_its_frontmatter_keys_too() {
    let dir = scratch(ALLOW, &[("notes/one.md", ONE)]);
    let root = dir.path();

    let frontmatter = dir.path().join("fm.yaml");
    fs::write(&frontmatter, "title: One\nowner: eve\n").expect("write the frontmatter");
    let body = dir.path().join("body.txt");
    fs::write(&body, "new body\n").expect("write the body");

    let stderr = failed(
        run(&[
            "--vault",
            root.to_str().expect("a UTF-8 path"),
            "write",
            "notes/two.md",
            "--create",
            "--frontmatter",
            frontmatter.to_str().expect("a UTF-8 path"),
            "--body",
            body.to_str().expect("a UTF-8 path"),
        ]),
        4,
    );
    assert!(
        stderr.contains("owner"),
        "the error names the key: {stderr}"
    );
    assert!(!root.join("notes/two.md").exists(), "nothing was created");
}

#[test]
fn a_whole_file_write_with_listed_keys_keeps_the_body_it_was_given() {
    let dir = scratch(ALLOW, &[("notes/one.md", ONE)]);
    let root = dir.path();

    let frontmatter = dir.path().join("fm.yaml");
    fs::write(&frontmatter, "title: Two\ntype: note\n").expect("write the frontmatter");
    let body = dir.path().join("body.txt");
    fs::write(&body, "the body as given\n").expect("write the body");

    let output = run(&[
        "--vault",
        root.to_str().expect("a UTF-8 path"),
        "write",
        "notes/two.md",
        "--create",
        "--frontmatter",
        frontmatter.to_str().expect("a UTF-8 path"),
        "--body",
        body.to_str().expect("a UTF-8 path"),
    ]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let written = fs::read_to_string(root.join("notes/two.md")).expect("the written document");
    // The body is byte for byte what the caller gave, and the keys are the
    // ones the file held, in order.
    assert_eq!(
        written,
        "---\ntitle: Two\ntype: note\n---\nthe body as given\n"
    );
}

#[test]
fn a_corpus_without_a_write_section_writes_any_key_as_before() {
    let dir = scratch("", &[("notes/one.md", ONE)]);
    let root = dir.path();

    let output = set(
        root,
        &[
            "notes/one.md",
            "--expect-hash",
            &hash(root, "notes/one.md"),
            "--key",
            "owner=eve",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let written = fs::read_to_string(root.join("notes/one.md")).expect("the written document");
    assert!(written.contains("owner: eve"), "{written}");
}

// ─────────────────────────────── the body ──────────────────────────────────

#[test]
fn a_key_patch_leaves_the_body_bytes_untouched() {
    let dir = scratch(ALLOW, &[("notes/one.md", ONE)]);
    let root = dir.path();

    let output = set(
        root,
        &[
            "notes/one.md",
            "--expect-hash",
            &hash(root, "notes/one.md"),
            "--key",
            "status=draft",
        ],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let written = fs::read_to_string(root.join("notes/one.md")).expect("the written document");

    // The body is everything after the closing fence, and it is the old bytes.
    let body = written
        .split("---\n\n")
        .last()
        .expect("a document has a body");
    let original_body = ONE.split("---\n\n").last().expect("the fixture has a body");
    assert_eq!(body, original_body, "a key patch never writes a body byte");
    assert_eq!(body, "# One\n\nfirst prose\n");
}

// ───────────────────────────── append-only ─────────────────────────────────

#[test]
fn a_change_to_an_existing_document_in_an_append_only_dir_refuses() {
    let dir = scratch(APPEND_ONLY, &[("journals/2026-11-21.md", ONE)]);
    let root = dir.path();

    let stderr = failed(
        set(
            root,
            &[
                "journals/2026-11-21.md",
                "--expect-hash",
                &hash(root, "journals/2026-11-21.md"),
                "--key",
                "status=draft",
            ],
        ),
        4,
    );
    assert!(
        stderr.contains("append-only"),
        "the error names the rule: {stderr}"
    );
    assert!(
        stderr.contains("journals"),
        "the error names the path: {stderr}"
    );
    // The refusal writes nothing, even though the key is listed.
    assert_eq!(
        fs::read_to_string(root.join("journals/2026-11-21.md")).expect("the document"),
        ONE
    );
}

#[test]
fn an_append_only_dir_admits_a_new_document_with_listed_keys() {
    let dir = scratch(APPEND_ONLY, &[("journals/2026-11-21.md", ONE)]);
    let root = dir.path();

    let frontmatter = dir.path().join("fm.yaml");
    fs::write(&frontmatter, "title: Tomorrow\ntype: journal\n").expect("write the frontmatter");
    let body = dir.path().join("body.txt");
    fs::write(&body, "a new entry\n").expect("write the body");

    let output = run(&[
        "--vault",
        root.to_str().expect("a UTF-8 path"),
        "write",
        "journals/2026-11-22.md",
        "--create",
        "--frontmatter",
        frontmatter.to_str().expect("a UTF-8 path"),
        "--body",
        body.to_str().expect("a UTF-8 path"),
    ]);
    assert!(
        output.status.success(),
        "the append is the new document: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(root.join("journals/2026-11-22.md").exists());
    // The entry the directory already holds is untouched.
    assert_eq!(
        fs::read_to_string(root.join("journals/2026-11-21.md")).expect("the old document"),
        ONE
    );
}

#[test]
fn an_overwrite_of_a_document_in_an_append_only_dir_refuses() {
    let dir = scratch(APPEND_ONLY, &[("journals/2026-11-21.md", ONE)]);
    let root = dir.path();

    let frontmatter = dir.path().join("fm.yaml");
    fs::write(&frontmatter, "title: One\nstatus: draft\n").expect("write the frontmatter");
    let body = dir.path().join("body.txt");
    fs::write(&body, "rewritten body\n").expect("write the body");

    let stderr = failed(
        run(&[
            "--vault",
            root.to_str().expect("a UTF-8 path"),
            "write",
            "journals/2026-11-21.md",
            "--overwrite",
            "--expect-hash",
            &hash(root, "journals/2026-11-21.md"),
            "--frontmatter",
            frontmatter.to_str().expect("a UTF-8 path"),
            "--body",
            body.to_str().expect("a UTF-8 path"),
        ]),
        4,
    );
    assert!(stderr.contains("append-only"), "{stderr}");
    assert_eq!(
        fs::read_to_string(root.join("journals/2026-11-21.md")).expect("the document"),
        ONE
    );
}

#[test]
fn the_append_only_match_needs_a_whole_segment() {
    // `journals` guards the journal, not every directory that starts with it.
    let dir = scratch(APPEND_ONLY, &[("journals-notes/one.md", ONE)]);
    let root = dir.path();

    let output = set(
        root,
        &[
            "journals-notes/one.md",
            "--expect-hash",
            &hash(root, "journals-notes/one.md"),
            "--key",
            "status=draft",
        ],
    );
    assert!(
        output.status.success(),
        "a sibling name is another tree: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_create_under_an_append_only_dir_still_obeys_the_allowlist() {
    let dir = scratch(APPEND_ONLY, &[("journals/2026-11-21.md", ONE)]);
    let root = dir.path();

    let frontmatter = dir.path().join("fm.yaml");
    fs::write(&frontmatter, "title: Tomorrow\nowner: eve\n").expect("write the frontmatter");
    let body = dir.path().join("body.txt");
    fs::write(&body, "a new entry\n").expect("write the body");

    let stderr = failed(
        run(&[
            "--vault",
            root.to_str().expect("a UTF-8 path"),
            "write",
            "journals/2026-11-22.md",
            "--create",
            "--frontmatter",
            frontmatter.to_str().expect("a UTF-8 path"),
            "--body",
            body.to_str().expect("a UTF-8 path"),
        ]),
        4,
    );
    assert!(
        stderr.contains("owner"),
        "the allowlist names the key: {stderr}"
    );
    assert!(
        !root.join("journals/2026-11-22.md").exists(),
        "nothing was created"
    );
}
