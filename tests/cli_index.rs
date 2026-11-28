//! `janus index` end to end: receipts, reuse, `--rebuild`, `--dry-run`, `PATHS`.
//!
//! These run the real binary, so every assertion is about what a caller sees:
//! stdout, stderr, exit code, and the files under `.janus/`.

mod common;

use std::fs;
use std::path::Path;

use common::{fixture_vault, index, janus, run, run_ok};

fn receipt(root: &Path, args: &[&str]) -> serde_json::Value {
    let mut all = vec!["index"];
    all.extend_from_slice(args);
    common::json_ok(root, &all)
}

#[test]
fn index_publishes_a_generation_and_reports_the_receipt() {
    let vault = fixture_vault();
    let report = receipt(vault.path(), &["--json"]);

    assert_eq!(report["api"], 1);
    assert!(report["docs"].as_u64().unwrap() > 0, "{report}");
    assert!(report["chunks"].as_u64().unwrap() > 0, "{report}");
    assert!(report["terms"].as_u64().unwrap() > 0, "{report}");
    assert!(report["rebuilt"].as_u64().unwrap() > 0, "{report}");
    assert_eq!(report["reused"], 0);
    assert!(report["retokenized"].as_u64().unwrap() > 0, "{report}");
    assert_eq!(report["dry_run"], false);
    assert!(report["index_sha"].is_string(), "{report}");
    assert_eq!(
        report["passes"], 1,
        "a quiet corpus takes one pass: {report}"
    );

    assert!(vault.path().join(".janus/index.bin").exists());
    assert!(vault.path().join(".janus/manifest.json").exists());
}

#[test]
fn a_second_index_reuses_every_document() {
    let vault = fixture_vault();
    index(vault.path());
    let report = receipt(vault.path(), &["--json"]);

    assert_eq!(report["rebuilt"], 0, "{report}");
    assert_eq!(report["retokenized"], 0, "{report}");
    assert_eq!(report["reused"], report["docs"], "{report}");
    assert_eq!(report["passes"], 1, "nothing changed: {report}");
}

#[test]
fn rebuild_retokenizes_everything() {
    let vault = fixture_vault();
    index(vault.path());
    let report = receipt(vault.path(), &["--rebuild", "--json"]);

    assert_eq!(report["reused"], 0, "{report}");
    assert_eq!(report["rebuilt"], report["docs"], "{report}");
    assert!(report["retokenized"].as_u64().unwrap() > 0, "{report}");
}

#[test]
fn dry_run_writes_nothing() {
    let vault = fixture_vault();
    let report = receipt(vault.path(), &["--dry-run", "--json"]);

    assert_eq!(report["dry_run"], true);
    assert!(report.get("index_sha").is_none(), "{report}");
    assert_eq!(report["passes"], 0, "a dry run writes nothing: {report}");
    assert!(report["retokenized"].as_u64().unwrap() > 0, "{report}");
    assert!(!vault.path().join(".janus").exists());
}

#[test]
fn a_named_path_forces_only_that_document_to_re_tokenize() {
    let vault = fixture_vault();
    let first = receipt(vault.path(), &["--json"]);
    let docs = first["docs"].as_u64().unwrap();

    let report = receipt(vault.path(), &["notes/yaml-comments.md", "--json"]);

    assert_eq!(report["rebuilt"], 1, "{report}");
    assert_eq!(report["reused"].as_u64().unwrap(), docs - 1, "{report}");
    assert!(report["retokenized"].as_u64().unwrap() >= 1, "{report}");
}

#[test]
fn a_path_outside_the_corpus_is_named_not_ignored() {
    let vault = fixture_vault();
    let output = run(vault.path(), &["index", "notes/does-not-exist.md"]);

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("no document at"), "{stderr}");
    assert!(!vault.path().join(".janus/index.bin").exists());
}

#[test]
fn the_human_summary_names_the_counts() {
    let vault = fixture_vault();
    let stdout = run_ok(vault.path(), &["index"]);

    assert!(stdout.contains("index:"), "{stdout}");
    assert!(stdout.contains("document(s)"), "{stdout}");
    assert!(stdout.contains("reused 0"), "{stdout}");
    assert!(stdout.contains("retokenized"), "{stdout}");
    assert!(stdout.contains("published"), "{stdout}");
}

#[test]
fn a_clean_build_writes_no_stderr() {
    let vault = fixture_vault();
    let output = run(vault.path(), &["index"]);
    assert!(output.status.success());
    // `RUST_LOG` is off in `common::run`; a clean build prints no diagnostics.
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");

    // A second run is a pure reuse and still writes nothing to stderr.
    let output = run(vault.path(), &["index"]);
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
}

#[test]
fn an_empty_corpus_indexes_to_an_empty_generation() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"empty\"\n",
    )
    .unwrap();

    let report = receipt(dir.path(), &["--json"]);
    assert_eq!(report["docs"], 0, "{report}");
    assert_eq!(report["chunks"], 0, "{report}");
    assert_eq!(report["terms"], 0, "{report}");
    assert!(dir.path().join(".janus/index.bin").exists());

    // The empty index is still a generation: a read adopts it, not rebuilds.
    let report = receipt(dir.path(), &["--json"]);
    assert_eq!(report["reused"], 0, "{report}");
    assert_eq!(report["docs"], 0, "{report}");
}

// M4D §5 P2: an edit that changes only frontmatter metadata costs no
// embedding work. The body hash is unchanged, so every row is reused.
#[test]
fn a_status_only_edit_embeds_nothing() {
    let vault = fixture_vault();
    let first = receipt(vault.path(), &["--json"]);
    let vectors = fs::read(vault.path().join(".janus/vectors.f32")).expect("read vectors");

    let path = vault.path().join("notes/yaml-comments.md");
    let text = fs::read_to_string(&path).expect("read a fixture note");
    let changed = text.replace("status: active", "status: draft");
    assert_ne!(
        text, changed,
        "the fixture note must declare an active status"
    );
    fs::write(&path, changed).expect("change only the status");

    let second = receipt(vault.path(), &["--json"]);
    assert_eq!(second["embedded"], 0, "{second}");
    assert_eq!(second["retokenized"], 0, "{second}");
    assert_eq!(second["reused_vectors"], first["chunks"], "{second}");
    assert_eq!(
        fs::read(vault.path().join(".janus/vectors.f32")).expect("read vectors"),
        vectors,
        "the payload is untouched because no body changed"
    );
}

// ─────────────────── the two-file generation through the CLI ───────────────

/// Every file in `.janus/`, so "wrote nothing" can be asserted byte-for-byte.
fn dir_snapshot(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).expect("the index directory exists") {
        let entry = entry.expect("index directory entry");
        files.insert(
            entry.file_name().to_string_lossy().into_owned(),
            fs::read(entry.path()).expect("read an index directory file"),
        );
    }
    files
}

fn manifest(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(root.join(".janus/manifest.json")).expect("read manifest"))
        .expect("the manifest is JSON")
}

/// Rewrites `manifest.json`, so a stale or corrupt generation is built directly.
fn patch_manifest(root: &Path, patch: impl FnOnce(&mut serde_json::Value)) {
    let path = root.join(".janus/manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("read manifest")).expect("manifest JSON");
    patch(&mut manifest);
    fs::write(
        path,
        serde_json::to_vec_pretty(&manifest).expect("encode manifest"),
    )
    .expect("patch manifest");
}

#[test]
fn index_writes_vectors_f32_that_match_the_manifest() {
    let vault = fixture_vault();
    let report = receipt(vault.path(), &["--json"]);
    let manifest = manifest(vault.path());

    let bytes = fs::read(vault.path().join(".janus/vectors.f32")).expect("the payload exists");
    let chunks = report["chunks"].as_u64().expect("chunks");
    assert_eq!(manifest["format_version"], 8);
    assert_eq!(manifest["embedder"]["name"], "hash-64");
    assert_eq!(manifest["embedder"]["dim"], 64);
    assert_eq!(manifest["vectors_len"], bytes.len() as u64);
    assert_eq!(
        manifest["vectors_sha"],
        blake3::hash(&bytes).to_hex().to_string()
    );
    // 64 f32 values per row, one row per chunk occurrence.
    assert_eq!(bytes.len() as u64, chunks * 64 * 4);
    assert_eq!(manifest["chunks"], chunks);
}

#[test]
fn a_second_index_produces_byte_identical_payloads() {
    let vault = fixture_vault();
    index(vault.path());
    let first_index = fs::read(vault.path().join(".janus/index.bin")).unwrap();
    let first_vectors = fs::read(vault.path().join(".janus/vectors.f32")).unwrap();
    let first_sha = manifest(vault.path())["vectors_sha"].clone();

    index(vault.path());

    assert_eq!(
        fs::read(vault.path().join(".janus/index.bin")).unwrap(),
        first_index,
        "the second build reuses tokens and reproduces the snapshot"
    );
    assert_eq!(
        fs::read(vault.path().join(".janus/vectors.f32")).unwrap(),
        first_vectors,
        "the embedder is deterministic, so re-embedding everything is byte-identical"
    );
    assert_eq!(manifest(vault.path())["vectors_sha"], first_sha);
}

#[test]
fn no_embeddings_carries_an_unchanged_payload_and_a_read_keeps_it() {
    let vault = fixture_vault();
    index(vault.path());
    let payload = vault.path().join(".janus/vectors.f32");
    let before = fs::read(&payload).expect("read the payload");
    let before_sha = manifest(vault.path())["vectors_sha"].clone();

    // Default tracing on purpose: a carry is silent, and the next test asserts
    // the one line a genuine drop writes.
    let output = janus()
        .arg("--vault")
        .arg(vault.path())
        .args(["index", "--no-embeddings"])
        .output()
        .expect("run janus index --no-embeddings");
    assert!(
        output.status.success(),
        "index failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        !stderr.lines().any(|line| line.contains("vectors dropped")),
        "a carry writes no drop line: {stderr:?}"
    );
    assert!(
        payload.exists(),
        "nothing changed, so row 3 carries the payload instead of dropping it"
    );
    assert_eq!(fs::read(&payload).expect("read the payload"), before);
    let manifest = manifest(vault.path());
    assert_eq!(manifest["embedder"]["name"], "hash-64", "{manifest}");
    assert_eq!(manifest["vectors_sha"], before_sha, "{manifest}");

    // A read that can embed treats the vectors-bearing generation as current.
    let output = run(vault.path(), &["search", "cache", "--json"]);
    assert!(
        output.status.success(),
        "the read failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    assert!(payload.exists());

    // A process that cannot embed is not stale either: row 6 loads and writes
    // nothing, `--no-rebuild` included.
    let config_path = vault.path().join("janus.toml");
    let config = fs::read_to_string(&config_path).unwrap();
    fs::write(
        &config_path,
        config.replace(
            "model = \"hash-64\"",
            "model = \"hash-64\"\nenabled = false",
        ),
    )
    .unwrap();
    let before = dir_snapshot(&vault.path().join(".janus"));
    let output = run(vault.path(), &["search", "cache", "--no-rebuild", "--json"]);
    assert!(
        output.status.success(),
        "a vectors-bearing generation must load for a non-embedding reader: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    assert_eq!(dir_snapshot(&vault.path().join(".janus")), before);
}

#[test]
fn a_read_triggered_rebuild_keeps_the_vectors() {
    let vault = fixture_vault();
    index(vault.path());
    let payload = vault.path().join(".janus/vectors.f32");
    assert!(payload.exists());

    // The state `janus index`, then a change the generation no longer matches,
    // leaves behind. The read must rebuild — and that rebuild must not throw
    // away the embeddings it inherited.
    fs::remove_file(vault.path().join(".janus/index.bin")).unwrap();
    let output = run(vault.path(), &["search", "cache", "--json"]);
    assert!(
        output.status.success(),
        "search failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        payload.exists(),
        "a read-triggered rebuild must still write the payload"
    );
    assert_eq!(manifest(vault.path())["embedder"]["name"], "hash-64");
}

#[test]
fn indexing_again_after_no_embeddings_reuses_the_carried_payload() {
    let vault = fixture_vault();
    index(vault.path());
    let payload = vault.path().join(".janus/vectors.f32");
    let before = fs::read(&payload).expect("read the payload");
    run_ok(vault.path(), &["index", "--no-embeddings"]);
    assert_eq!(
        fs::read(&payload).expect("read the carried payload"),
        before,
        "row 3 carries the rows, and the next featured build reuses them"
    );

    let report = receipt(vault.path(), &["--json"]);
    assert_eq!(report["embedded"], 0, "{report}");
    assert_eq!(report["reused_vectors"], report["chunks"], "{report}");
    assert_eq!(manifest(vault.path())["embedder"]["name"], "hash-64");
}

#[test]
fn a_vectors_bearing_generation_is_read_by_search_without_a_rebuild() {
    let vault = fixture_vault();
    index(vault.path());
    let before = dir_snapshot(&vault.path().join(".janus"));

    // `search` resolves no embedder in P1b, so this is row 6: the generation has
    // vectors and the reader cannot embed, and that is not a reason to rebuild.
    let output = run(vault.path(), &["search", "cache", "--json"]);
    assert!(
        output.status.success(),
        "search failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "",
        "no stale line and no drop line: nothing was rebuilt"
    );
    assert_eq!(
        dir_snapshot(&vault.path().join(".janus")),
        before,
        "a read leaves .janus/ byte-identical"
    );
}

// M4D P2 row 2: a read may not rebuild a format change. It refuses, and the
// directory stays byte-identical. The rebuild that does cure it is `janus
// index`, which the next test covers.
#[test]
fn a_format_version_2_manifest_is_refused_with_one_line_and_not_rebuilt() {
    let vault = fixture_vault();
    index(vault.path());
    patch_manifest(vault.path(), |manifest| {
        manifest["format_version"] = serde_json::json!(2)
    });
    let before = dir_snapshot(&vault.path().join(".janus"));

    let output = run(vault.path(), &["search", "cache"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "expected exactly one line, got {stderr:?}");
    assert!(
        lines[0].contains("index needs a full build: run janus index"),
        "{stderr:?}"
    );
    assert!(lines[0].contains("format_version 2 != 8"), "{stderr:?}");
    assert_eq!(
        dir_snapshot(&vault.path().join(".janus")),
        before,
        "a refused read writes nothing"
    );

    // `--no-rebuild` refuses the same state without writing, and keeps M3's
    // message naming the file it could not use (R-18).
    let output = run(vault.path(), &["search", "cache", "--no-rebuild"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("index is unstable"), "{stderr}");
    assert!(stderr.contains(".janus/index.bin"), "{stderr}");
    assert_eq!(dir_snapshot(&vault.path().join(".janus")), before);
}

// Moved out of `tests/publish.rs`: a read no longer rebuilds a cold mismatch,
// so the command is the only place the new version can be observed.
#[test]
fn janus_index_rebuilds_a_format_version_2_manifest_to_the_current_version() {
    let vault = fixture_vault();
    index(vault.path());
    patch_manifest(vault.path(), |manifest| {
        manifest["format_version"] = serde_json::json!(2)
    });

    let report = receipt(vault.path(), &["--json"]);
    assert_eq!(
        report["docs"],
        common::FIXTURE_DOCUMENTS,
        "the rebuild covers the corpus: {report}"
    );
    assert_eq!(
        manifest(vault.path())["format_version"],
        serde_json::json!(janus_mem::index::FORMAT_VERSION)
    );
    // …and the next read adopts it without a line.
    let output = run(vault.path(), &["search", "cache"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
}

// Case 1.4 (R3 §3.1): a stored index one layout behind is refused on a read
// with one line and no write, and `janus index` cures it in one rebuild.
#[test]
fn case_1_4_an_index_at_version_7_is_refused_once_and_rebuilt_once() {
    let vault = fixture_vault();
    index(vault.path());
    assert_eq!(
        manifest(vault.path())["format_version"],
        serde_json::json!(8)
    );
    patch_manifest(vault.path(), |manifest| {
        manifest["format_version"] = serde_json::json!(7)
    });
    let before = dir_snapshot(&vault.path().join(".janus"));

    let output = run(vault.path(), &["search", "cache"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "exactly one line, never a trace: {stderr:?}"
    );
    assert!(
        lines[0].contains("format_version 7 != 8"),
        "the line names both versions: {stderr:?}"
    );
    assert_eq!(
        dir_snapshot(&vault.path().join(".janus")),
        before,
        "a refused read writes nothing"
    );

    let report = receipt(vault.path(), &["--json"]);
    assert_eq!(
        report["docs"],
        common::FIXTURE_DOCUMENTS,
        "the one rebuild covers the corpus: {report}"
    );
    assert_eq!(
        manifest(vault.path())["format_version"],
        serde_json::json!(janus_mem::index::FORMAT_VERSION)
    );
    let output = run(vault.path(), &["search", "cache"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "",
        "the next read adopts the generation without a line"
    );
}

#[test]
fn index_says_why_it_could_not_embed() {
    let dir = tempfile::tempdir().unwrap();
    // `model_dir` pins the search, so a machine that happens to have a model in
    // the cache cannot turn this into an embedding run. Which §3.2 column it
    // degrades on depends on the build: without `embeddings` no model can be
    // loaded at all; with it, the files are simply not there.
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"no-model\"\n\n\
         [embedding]\nmodel = \"AllMiniLML6V2\"\nmodel_dir = \"/definitely/not/a/model\"\n",
    )
    .unwrap();

    // Default tracing: a degraded resolution is a diagnostic, not silence.
    let output = janus()
        .arg("--vault")
        .arg(dir.path())
        .arg("index")
        .output()
        .expect("run janus index");
    assert!(
        output.status.success(),
        "index failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("embeddings unavailable"))
        .collect();
    assert_eq!(lines.len(), 1, "expected one reason line: {stderr:?}");
    let reason = if cfg!(feature = "embeddings") {
        "model not found"
    } else {
        "not compiled"
    };
    assert!(lines[0].contains(reason), "{stderr:?}");
    assert!(lines[0].contains("AllMiniLML6V2"), "{stderr:?}");
    assert!(!dir.path().join(".janus/vectors.f32").exists());

    // `--no-embeddings` is an explicit choice, so it explains nothing.
    let output = janus()
        .arg("--vault")
        .arg(dir.path())
        .args(["index", "--no-embeddings"])
        .output()
        .expect("run janus index --no-embeddings");
    assert!(output.status.success());
    assert!(
        !String::from_utf8(output.stderr)
            .unwrap()
            .contains("embeddings unavailable"),
        "the flag is not a degradation"
    );
}
