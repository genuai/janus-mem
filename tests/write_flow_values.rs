//! A flow sequence of scalars as a write value (SPEC §7.3 step 5, first bullet).
//!
//! The writer stores three shapes: a scalar, `null`, and a flow sequence of
//! scalars. This file pins the third one. A flow list is spliced over the byte
//! range of one key's value and nothing else moves, so the four invariants are
//! asserted here against the same documents the M7 cases use: bytes outside the
//! patched span are identical (I1), the newline style and the BOM survive (I2),
//! a refusal returns no bytes (I3), and the output re-parses (I4).
//!
//! The refusals that stay are asserted too. A key that already holds a block
//! sequence or a mapping is refused whatever the request asks for, and a key the
//! config interprets refuses a list, because a reader reads one string there.

mod common;

use std::fs;
use std::path::Path;

use common::write_document;
use janus_mem::config::Config;
use janus_mem::vault::frontmatter;
use janus_mem::write::{self, Patch, PatchError, PatchValue, ValueShape};

/// A one-document corpus, so a `Config` can be loaded without a fixture vault.
fn corpus(text: &str) -> (tempfile::TempDir, Config) {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"flow\"\n\n[embedding]\nenabled = false\n",
    )
    .expect("write the config");
    write_document(dir.path(), "notes/test.md", text);
    let config = Config::load(dir.path()).expect("the corpus config");
    (dir, config)
}

/// One patch of `keys`, against `notes/test.md`.
fn patch(keys: &[(&str, PatchValue)]) -> Patch {
    Patch {
        path: std::path::PathBuf::from("notes/test.md"),
        keys: keys
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect(),
        expected_hash: None,
        create_frontmatter: false,
        dry_run: false,
    }
}

/// A flow value from plain strings.
fn flow(items: &[&str]) -> PatchValue {
    PatchValue::Flow(items.iter().map(|item| (*item).to_owned()).collect())
}

/// The value bytes the scanner reports for one key of one document.
fn value_bytes<'a>(text: &'a str, key: &str) -> &'a str {
    let scan = write::scan(text).expect("the document scans");
    let span = scan
        .keys
        .iter()
        .find(|found| found.key == key)
        .unwrap_or_else(|| panic!("no key {key} in:\n{text}"));
    &text[span.value.start..span.value.end]
}

/// Asserts a document re-reads as valid frontmatter plus a body (I4).
fn assert_rereads(text: &str) {
    let read = frontmatter::read(text, &corpus_text_config(text).1);
    assert!(read.raw.is_some(), "no frontmatter block in:\n{text}");
    let unparseable: Vec<_> = read
        .notes
        .iter()
        .filter(|note| matches!(note, janus_mem::document::DocNote::YamlUnparseable { .. }))
        .collect();
    assert!(
        unparseable.is_empty(),
        "output does not parse: {unparseable:?}"
    );
}

/// A config for the document under test, from a throwaway corpus.
fn corpus_text_config(text: &str) -> (tempfile::TempDir, Config) {
    corpus(text)
}

/// Asserts every key not named in `patched` kept its value bytes and its order.
fn assert_other_keys_untouched(input: &str, output: &str, patched: &[&str]) {
    let before = write::scan(input).expect("the input scans");
    let after = write::scan(output).expect("the output scans");
    let before_keys: Vec<&str> = before.keys.iter().map(|k| k.key.as_str()).collect();
    let after_keys: Vec<&str> = after.keys.iter().map(|k| k.key.as_str()).collect();
    let kept: Vec<&str> = after_keys
        .iter()
        .copied()
        .filter(|key| before_keys.contains(key))
        .collect();
    assert_eq!(kept, before_keys, "key order changed");
    for key in &before.keys {
        if patched.contains(&key.key.as_str()) {
            continue;
        }
        let found = after
            .keys
            .iter()
            .find(|other| other.key == key.key)
            .unwrap_or_else(|| panic!("key {} disappeared", key.key));
        assert_eq!(
            &input[key.value.start..key.value.end],
            &output[found.value.start..found.value.end],
            "key {} changed",
            key.key
        );
    }
}

const DOC: &str = "---\ntitle: A note\ntype: note\nstatus: active\n---\n\n# A note\n\nProse.\n";

// ───────────────────────────── the write ─────────────────────────────────────

#[test]
fn a_flow_list_is_appended_when_the_key_is_absent() {
    let (_dir, config) = corpus(DOC);
    let plan = write::plan(DOC, &config, &patch(&[("entities", flow(&["acme"]))])).expect("plan");

    assert_eq!(
        value_bytes(&plan.text, "entities"),
        "[acme]",
        "the appended line is:\n{}",
        plan.text
    );
    assert_eq!(plan.appended_keys, vec!["entities".to_owned()]);
    assert_eq!(plan.changed_keys, vec!["entities".to_owned()]);
    assert_other_keys_untouched(DOC, &plan.text, &["entities"]);
    assert_rereads(&plan.text);
}

#[test]
fn a_flow_list_replaces_a_scalar_value() {
    // `supersedes` is read as a list, and a hand-written file holds one path as
    // a scalar. Replacing that scalar with a list is a splice of one value.
    let text = "---\ntitle: A note\nsupersedes: notes/old.md\n---\n\nBody.\n";
    let (_dir, config) = corpus(text);
    let plan = write::plan(
        text,
        &config,
        &patch(&[("supersedes", flow(&["notes/old.md", "notes/older.md"]))]),
    )
    .expect("plan");

    assert_eq!(
        value_bytes(&plan.text, "supersedes"),
        "[notes/old.md, notes/older.md]"
    );
    assert_eq!(plan.changed_keys, vec!["supersedes".to_owned()]);
    assert!(plan.appended_keys.is_empty(), "the key was already there");
    assert_other_keys_untouched(text, &plan.text, &["supersedes"]);
    assert_rereads(&plan.text);
}

#[test]
fn a_flow_list_replaces_an_existing_flow_list() {
    let text = "---\ntitle: A note\nentities: [personal]\n---\n\nBody.\n";
    let (_dir, config) = corpus(text);
    let plan = write::plan(
        text,
        &config,
        &patch(&[("entities", flow(&["personal", "genuai"]))]),
    )
    .expect("plan");

    assert_eq!(value_bytes(&plan.text, "entities"), "[personal, genuai]");
    assert_other_keys_untouched(text, &plan.text, &["entities"]);
    assert_rereads(&plan.text);
}

#[test]
fn a_flow_list_of_no_items_writes_empty_brackets() {
    let (_dir, config) = corpus(DOC);
    let plan = write::plan(DOC, &config, &patch(&[("tags", flow(&[]))])).expect("plan");

    assert_eq!(value_bytes(&plan.text, "tags"), "[]");
    assert_rereads(&plan.text);
}

#[test]
fn a_flow_item_that_would_change_meaning_is_quoted() {
    let (_dir, config) = corpus(DOC);
    let plan = write::plan(
        DOC,
        &config,
        &patch(&[("tags", flow(&["yes", "a, b", "plain", "1.0"]))]),
    )
    .expect("plan");

    // `yes` is a YAML 1.1 boolean and `1.0` a number, so both are quoted. A
    // comma is ordinary text inside quotes. `plain` needs no quotes.
    assert_eq!(
        value_bytes(&plan.text, "tags"),
        "[\"yes\", \"a, b\", plain, \"1.0\"]"
    );
    assert_rereads(&plan.text);
}

#[test]
fn a_flow_list_and_a_scalar_can_go_in_one_patch() {
    let (_dir, config) = corpus(DOC);
    let plan = write::plan(
        DOC,
        &config,
        &patch(&[
            ("entities", flow(&["acme"])),
            ("title", "A new title".into()),
        ]),
    )
    .expect("plan");

    assert_eq!(value_bytes(&plan.text, "entities"), "[acme]");
    assert_eq!(value_bytes(&plan.text, "title"), "A new title");
    assert_other_keys_untouched(DOC, &plan.text, &["entities", "title"]);
    assert_rereads(&plan.text);
}

// ───────────────────────────── the invariants ────────────────────────────────

#[test]
fn i1_bytes_outside_the_patched_span_are_identical() {
    let (_dir, config) = corpus(DOC);
    let plan = write::plan(DOC, &config, &patch(&[("entities", flow(&["acme"]))])).expect("plan");

    let after = write::scan(&plan.text).expect("the output scans");
    assert!(
        after.keys.iter().any(|key| key.key == "entities"),
        "the key is missing:\n{}",
        plan.text
    );

    // Take the appended line out again. What is left must be the input, byte for
    // byte: every other key, the fences, the body.
    let line = "entities: [acme]\n".to_string();
    let start = plan.text.find(&line).expect("the appended line");
    let removed = format!(
        "{}{}",
        &plan.text[..start],
        &plan.text[start + line.len()..]
    );
    assert_eq!(removed, DOC, "the bytes outside the patched span changed");
}

#[test]
fn i2_the_newline_style_and_the_bom_survive() {
    let crlf = "---\r\ntitle: A note\r\n---\r\n\r\n# A note\r\n";
    let (_dir, config) = corpus(crlf);
    let plan = write::plan(crlf, &config, &patch(&[("entities", flow(&["acme"]))])).expect("plan");

    assert!(plan.text.contains("\r\n"), "CRLF was translated");
    assert!(!plan.text.contains("\n\n"), "a lone LF appeared");
    assert!(plan.text.ends_with("---\r\n\r\n# A note\r\n"));

    let bommed = "\u{feff}---\ntitle: A note\n---\n\nBody.\n";
    let (_dir2, config2) = corpus(bommed);
    let plan2 =
        write::plan(bommed, &config2, &patch(&[("entities", flow(&["acme"]))])).expect("plan");
    assert!(plan2.text.starts_with('\u{feff}'), "the BOM was dropped");
}

#[test]
fn i3_a_refused_patch_returns_no_bytes() {
    // A key that already holds a block sequence is refused, whatever the request
    // asks for. A refusal is an error with no plan, so there are no bytes to
    // write and the file cannot change (I3).
    let text = "---\ntitle: A note\ntags:\n  - db\n  - rust\n---\n\nBody.\n";
    let (_dir, config) = corpus(text);
    let error = write::plan(text, &config, &patch(&[("tags", flow(&["db", "rust"]))]))
        .expect_err("a block sequence key is refused");

    assert!(
        matches!(&error, PatchError::UnsupportedShape { key, .. } if key == "tags"),
        "unexpected refusal: {error:?}"
    );
    assert_eq!(
        fs::read_to_string(_dir.path().join("notes/test.md")).expect("read"),
        text
    );
}

#[test]
fn i4_the_output_rereads_as_frontmatter_and_body() {
    let (_dir, config) = corpus(DOC);
    let plan = write::plan(
        DOC,
        &config,
        &patch(&[("entities", flow(&["acme", "genuai"]))]),
    )
    .expect("plan");

    assert_rereads(&plan.text);
    let scan = write::scan(&plan.text).expect("the output scans");
    let key = scan
        .keys
        .iter()
        .find(|found| found.key == "entities")
        .expect("the key");
    assert_eq!(
        key.shape,
        ValueShape::FlowSequence,
        "the written line does not scan as a flow sequence"
    );
}

// ───────────────────────────── the refusals that stay ────────────────────────

#[test]
fn a_scalar_read_key_refuses_a_flow_list() {
    let (_dir, config) = corpus(DOC);
    for key_name in [
        "status",
        "date",
        "effective_from",
        "effective_to",
        "title",
        "type",
        "id",
        "author",
        "scope",
        "doc_version",
    ] {
        let error = write::plan(DOC, &config, &patch(&[(key_name, flow(&["a", "b"]))]))
            .expect_err("a list is not a value a reader reads");
        assert!(
            matches!(&error, PatchError::InvalidValue { key, .. } if key == key_name),
            "{key_name}: unexpected refusal {error:?}"
        );
    }
}

#[test]
fn a_list_read_key_takes_a_flow_list() {
    // The reader reads these as a list of scalars, so a list is the value it
    // wants and a write must not refuse it.
    let (_dir, config) = corpus(DOC);
    for key_name in ["tags", "shared_with", "supersedes", "superseded_by"] {
        let plan = write::plan(DOC, &config, &patch(&[(key_name, flow(&["a", "b"]))]))
            .unwrap_or_else(|error| panic!("{key_name}: {error:?}"));
        assert_eq!(value_bytes(&plan.text, key_name), "[a, b]", "{key_name}");
    }
}

#[test]
fn a_mapping_key_stays_refused() {
    let text = "---\ntitle: A note\nmeta:\n  a: 1\n---\n\nBody.\n";
    let (_dir, config) = corpus(text);
    let error = write::plan(text, &config, &patch(&[("meta", flow(&["a"]))]))
        .expect_err("a mapping key is refused");

    assert!(
        matches!(&error, PatchError::UnsupportedShape { key, .. } if key == "meta"),
        "unexpected refusal: {error:?}"
    );
}

#[test]
fn a_scalar_request_still_writes_a_scalar_on_a_flow_key() {
    // The change widens what a request may hold. It does not retire the scalar
    // path: replacing a list with a scalar is still a splice of one value.
    let text = "---\ntitle: A note\nentities: [personal]\n---\n\nBody.\n";
    let (_dir, config) = corpus(text);
    let plan =
        write::plan(text, &config, &patch(&[("entities", "personal".into())])).expect("plan");

    assert_eq!(value_bytes(&plan.text, "entities"), "personal");
    assert_rereads(&plan.text);
}

// ───────────────────────────── the whole-file write ──────────────────────────

#[test]
fn a_whole_file_write_renders_a_flow_list_on_one_line() {
    let (_dir, config) = corpus(DOC);
    let mut frontmatter = std::collections::BTreeMap::new();
    frontmatter.insert("title".to_owned(), PatchValue::from("A note"));
    frontmatter.insert("entities".to_owned(), flow(&["acme", "personal"]));

    let document = write::plan_document(
        &config,
        Path::new("notes/new.md"),
        &frontmatter,
        "Body.\n",
        None,
        false,
    )
    .expect("plan");

    assert!(
        document.text.contains("entities: [acme, personal]\n"),
        "the block is:\n{}",
        document.text
    );
    assert_rereads(&document.text);
}

#[test]
fn a_whole_file_write_refuses_a_flow_list_on_a_checked_key() {
    let (_dir, config) = corpus(DOC);
    let mut frontmatter = std::collections::BTreeMap::new();
    frontmatter.insert("status".to_owned(), flow(&["active"]));

    let error = write::plan_document(
        &config,
        Path::new("notes/new.md"),
        &frontmatter,
        "Body.\n",
        None,
        false,
    )
    .expect_err("a list is not a status");

    assert!(
        matches!(&error, PatchError::InvalidValue { key, .. } if key == "status"),
        "unexpected refusal: {error:?}"
    );
}
