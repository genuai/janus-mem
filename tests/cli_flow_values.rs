//! A flow sequence of scalars through the command line and the MCP server.
//!
//! The planner half is pinned in `write_flow_values.rs`. This file pins the two
//! surfaces a caller actually reaches: `janus set --key-flow`, and
//! `janus write --frontmatter` reading a YAML file that holds a list. The second
//! is the case that motivated the change: a vault writes `entities: [acme]`,
//! and the writer refused it.
//!
//! Every case builds its own corpus in a temporary directory and reads the bytes
//! on disk afterwards. No case sleeps or builds an index; a write needs none.

mod common;

use std::fs;
use std::path::Path;

use common::{janus, mcp, mcp_call, mcp_envelope, mcp_opening, write_document};
use serde_json::json;

/// A corpus with one document.
fn scratch() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"flow\"\n\n[embedding]\nenabled = false\n",
    )
    .expect("write the config");
    write_document(
        dir.path(),
        "notes/old.md",
        "---\ntitle: Old\nstatus: active\n---\n\n# Old\n\nProse.\n",
    );
    dir
}

/// The blake3 of one file, which is the etag a write needs.
fn hash(root: &Path, rel: &str) -> String {
    let bytes = fs::read(root.join(rel)).expect("read the document");
    blake3::hash(&bytes).to_hex().to_string()
}

/// The bytes of one document.
fn text(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).expect("read the document")
}

/// Runs one `janus set`, returning its exit code, stdout and stderr.
fn set(root: &Path, args: &[&str]) -> (i32, String, String) {
    let output = janus()
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("set")
        .args(args)
        .output()
        .expect("run janus set");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn set_key_flow_writes_a_flow_sequence() {
    let dir = scratch();
    let root = dir.path();
    let (code, stdout, stderr) = set(
        root,
        &[
            "notes/old.md",
            "--expect-hash",
            &hash(root, "notes/old.md"),
            "--key-flow",
            "entities=acme,personal",
        ],
    );
    assert_eq!(code, 0, "stdout:\n{stdout}\nstderr:\n{stderr}");

    let written = text(root, "notes/old.md");
    assert!(
        written.contains("entities: [acme, personal]\n"),
        "the file is:\n{written}"
    );
    // The keys that were there keep their bytes.
    assert!(written.contains("title: Old\n"), "the file is:\n{written}");
    assert!(
        written.contains("status: active\n"),
        "the file is:\n{written}"
    );
    assert!(written.ends_with("# Old\n\nProse.\n"), "the body moved");
}

#[test]
fn set_key_flow_refuses_a_key_a_reader_reads_as_one_scalar() {
    let dir = scratch();
    let root = dir.path();
    let (code, stdout, stderr) = set(
        root,
        &[
            "notes/old.md",
            "--expect-hash",
            &hash(root, "notes/old.md"),
            "--key-flow",
            "status=active,draft",
        ],
    );
    assert_ne!(code, 0, "stdout:\n{stdout}");
    let reported = format!("{stdout}{stderr}");
    assert!(
        reported.contains("status"),
        "the refusal names the key:\n{reported}"
    );
    assert_eq!(
        text(root, "notes/old.md"),
        "---\ntitle: Old\nstatus: active\n---\n\n# Old\n\nProse.\n",
        "a refused write changed the file"
    );
}

#[test]
fn write_frontmatter_accepts_a_list_in_the_yaml_file() {
    let dir = scratch();
    let root = dir.path();
    let frontmatter = dir.path().join("fm.yaml");
    fs::write(
        &frontmatter,
        "title: A new note\ntype: note\nentities: [acme, personal]\ntags:\n  - db\n",
    )
    .expect("write the frontmatter file");
    let body = dir.path().join("body.md");
    fs::write(&body, "# A new note\n\nProse.\n").expect("write the body");

    let output = janus()
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("write")
        .arg("notes/new.md")
        .arg("--frontmatter")
        .arg(&frontmatter)
        .arg("--body")
        .arg(&body)
        .arg("--create")
        .output()
        .expect("run janus write");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let written = text(root, "notes/new.md");
    assert!(
        written.contains("entities: [acme, personal]\n"),
        "the file is:\n{written}"
    );
    // A block sequence in the source file has no line to be written on, so it is
    // a usage failure naming the key.
    assert!(
        written.contains("tags: [db]\n"),
        "a one-item list is written as a flow sequence:\n{written}"
    );
}

#[test]
fn write_frontmatter_refuses_a_value_with_no_line() {
    let dir = scratch();
    let root = dir.path();
    let frontmatter = dir.path().join("fm.yaml");
    fs::write(&frontmatter, "title: A note\nmeta:\n  a: 1\n").expect("write the frontmatter file");
    let body = dir.path().join("body.md");
    fs::write(&body, "# A note\n").expect("write the body");

    let output = janus()
        .env("RUST_LOG", "off")
        .arg("--vault")
        .arg(root)
        .arg("write")
        .arg("notes/new.md")
        .arg("--frontmatter")
        .arg(&frontmatter)
        .arg("--body")
        .arg(&body)
        .arg("--create")
        .output()
        .expect("run janus write");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert_ne!(output.status.code(), Some(0), "a mapping was written");
    assert!(
        stderr.contains("meta") || stderr.contains("list of strings"),
        "the refusal names the key:\n{stderr}"
    );
    assert!(!root.join("notes/new.md").exists(), "the file was created");
}

#[test]
fn mcp_update_frontmatter_takes_a_list() {
    let dir = scratch();
    let root = dir.path();
    let script = format!(
        "{}{}{}",
        mcp_opening(),
        mcp_call(
            1,
            "update_frontmatter",
            json!({
                "path": "notes/old.md",
                "patch": { "entities": ["acme", "personal"] },
                "expected_hash": hash(root, "notes/old.md"),
            })
        ),
        ""
    );
    let session = mcp(root, true, &script);
    let answer = session
        .answers
        .iter()
        .find(|answer| answer["id"] == json!(1))
        .unwrap_or_else(|| panic!("no answer to the call:\n{}", session.stdout))
        .clone();

    let envelope = mcp_envelope(&answer);
    assert!(
        envelope.get("error").is_none(),
        "the call was refused: {answer}"
    );
    let written = text(root, "notes/old.md");
    assert!(
        written.contains("entities: [acme, personal]\n"),
        "the file is:\n{written}"
    );
}
