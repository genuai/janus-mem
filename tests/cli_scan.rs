//! `janus scan` end-to-end: discovery, resolved metadata, JSON output, exit codes.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use std::fs;
use std::path::Path;

fn janus() -> Command {
    Command::cargo_bin("janus").unwrap()
}

/// Creates a vault with a config and a small, deliberately mixed tree.
fn sample_vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::write(
        root.join("janus.toml"),
        "index_dir = \".janus\"\n\n[index]\nexclude = [\"archive/private/**\"]\n",
    )
    .unwrap();
    fs::create_dir_all(root.join(".janus")).unwrap();
    fs::create_dir_all(root.join("decisions")).unwrap();
    fs::create_dir_all(root.join("archive/private")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();

    fs::write(root.join("notes.md"), "---\ntitle: Notes\n---\n\n# Notes\n").unwrap();
    fs::write(root.join("decisions/adr-1.md"), "# ADR 1\n").unwrap();
    fs::write(root.join("decisions/draft.txt"), "not markdown").unwrap();
    fs::write(root.join("archive/private/secret.md"), "# secret\n").unwrap();
    fs::write(root.join(".hidden.md"), "# hidden\n").unwrap();
    fs::write(root.join("target/build.md"), "# build\n").unwrap();

    dir
}

#[test]
fn scan_lists_markdown_and_attributes_skips() {
    let vault = sample_vault();

    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains("decisions/adr-1.md"))
        .stdout(predicate::str::contains("notes.md"))
        .stdout(predicate::str::contains("2 document(s)"))
        .stdout(predicate::str::contains("archive/private/secret.md").not())
        .stdout(predicate::str::contains(".hidden.md").not())
        .stdout(predicate::str::contains("config_exclude"))
        .stdout(predicate::str::contains("not_markdown"));
}

#[test]
fn scan_finds_the_corpus_from_a_subdirectory() {
    let vault = sample_vault();
    let nested = vault.path().join("decisions");

    janus()
        .current_dir(&nested)
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains("notes.md"));
}

#[test]
fn scan_reports_a_corpus_without_a_config() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".janus")).unwrap();

    // `.janus/` makes the directory discoverable, and the missing config is then
    // reported by name rather than as a mystery.
    janus()
        .arg("--vault")
        .arg(dir.path())
        .arg("scan")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("janus.toml"));
}

#[test]
fn scan_fails_clearly_when_no_corpus_can_be_found() {
    let dir = tempfile::tempdir().unwrap();

    janus()
        .current_dir(dir.path())
        .arg("scan")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("no corpus found"))
        .stderr(predicate::str::contains("janus init"));
}

#[test]
fn scan_refuses_a_vault_path_that_is_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.md");
    fs::write(&file, "# notes\n").unwrap();

    janus()
        .arg("--vault")
        .arg(&file)
        .arg("scan")
        .assert()
        .code(4);
}

#[test]
fn scan_works_on_an_empty_corpus() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("janus.toml"), "index_dir = \".janus\"\n").unwrap();

    janus()
        .arg("--vault")
        .arg(dir.path())
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains("0 document(s)"));
}

#[test]
fn scan_surfaces_config_warnings_without_failing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\n\n[authority]\nweird = 0.0\n",
    )
    .unwrap();

    janus()
        .arg("--vault")
        .arg(dir.path())
        .arg("scan")
        .assert()
        .success()
        // Diagnostics go to stderr so `--json` stdout always parses (§8.2).
        .stderr(predicate::str::contains("warning:"))
        .stderr(predicate::str::contains("weird"));
}

#[test]
fn scan_never_writes_to_the_vault() {
    let vault = sample_vault();
    let before = snapshot(vault.path());

    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .assert()
        .success();

    assert_eq!(
        before,
        snapshot(vault.path()),
        "scan must not mutate the vault"
    );
}

/// A cheap recursive listing: every path plus its length.
fn snapshot(root: &Path) -> Vec<(String, u64)> {
    fn visit(root: &Path, dir: &Path, out: &mut Vec<(String, u64)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .to_string();
            if path.is_dir() {
                visit(root, &path, out);
            } else {
                out.push((rel, entry.metadata().map(|m| m.len()).unwrap_or(0)));
            }
        }
    }

    let mut out = Vec::new();
    visit(root, root, &mut out);
    out.sort();
    out
}

// ─────────────────────────────── JSON output ───────────────────────────────

/// A vault whose single document declares every metadata key the report emits.
fn metadata_vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::write(
        root.join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"main\"\n",
    )
    .unwrap();
    fs::write(
        root.join("2024-11-02-postgres.md"),
        "---\n\
         type: adr\n\
         status: draft\n\
         title: Postgres cache\n\
         author: claude-opus\n\
         doc_version: \"2.0\"\n\
         schema_version: 1\n\
         scope: ORG:Acme\n\
         shared_with: [shared:legal, shared:legal, shared:finance]\n\
         tags: [db, rust]\n\
         supersedes: decisions/old.md\n\
         effective_from: 2026-11-01\n\
         ---\n\
         CONFIDENTIAL BODY TEXT\n",
    )
    .unwrap();

    dir
}

/// Runs `scan --json` and returns the parsed object.
fn scan_json(root: &Path, extra: &[&str]) -> Value {
    let mut command = janus();
    command.arg("--vault").arg(root).arg("scan").arg("--json");
    command.args(extra);

    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "scan failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "stdout is not JSON ({err}):\n{}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

#[test]
fn scan_json_is_a_versioned_report_with_one_entry_per_document() {
    let vault = sample_vault();
    let report = scan_json(vault.path(), &[]);

    assert_eq!(report["api"], 1);
    assert_eq!(report["corpus_id"], "main");
    assert!(
        report["vault"].as_str().unwrap().starts_with('/'),
        "vault must be absolute: {}",
        report["vault"]
    );
    assert!(report["config"].as_str().unwrap().ends_with("janus.toml"));

    let docs = report["docs"].as_array().unwrap();
    assert_eq!(docs.len(), 2, "{report}");
    let paths: Vec<&str> = docs
        .iter()
        .map(|doc| doc["rel_path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        ["decisions/adr-1.md", "notes.md"],
        "sorted by rel_path"
    );

    for doc in docs {
        assert!(doc["date_source"].is_string(), "{doc}");
        assert!(doc["date"].is_string() || doc["date"].is_null(), "{doc}");
        assert!(doc["type"].is_string(), "{doc}");
        assert!(doc["status"].is_string(), "{doc}");
        assert!(doc["content_hash"].as_str().unwrap().len() == 64, "{doc}");
    }

    // The compatibility map keeps the type and the keys v0.1.0 published.
    let skipped = report["skipped"].as_object().expect("skipped map");
    assert_eq!(skipped.len(), 8);
    assert_eq!(skipped["config_exclude"], 1, "archive/private/secret.md");
    assert_eq!(skipped["hidden"], 1, ".hidden.md");
    // janus.toml and decisions/draft.txt are the two non-Markdown files.
    assert_eq!(skipped["not_markdown"], 2);
    assert_eq!(skipped["always_excluded"], 2);

    // The new rows repeat those counts and add the pruned directories.
    assert_eq!(skip_row(&report, "config_exclude")["entries"], 1);
    assert_eq!(skip_row(&report, "hidden")["entries"], 1);
    assert_eq!(skip_row(&report, "not_markdown")["entries"], 2);

    // `.janus/` and `target/` are pruned, not enumerated: one entry each, no
    // files. A pruned directory is one entry however much it holds.
    let excluded = skip_row(&report, "always_excluded");
    assert_eq!(excluded["entries"], 2, "{excluded}");
    assert_eq!(excluded["pruned_directories"], 2, "{excluded}");
    assert_eq!(report["walk"]["entries"], 6, "{report}");
    assert_eq!(report["walk"]["directories_pruned"], 2, "{report}");
    // Two documents were read; `decisions/draft.txt` was refused as a file.
    assert_eq!(report["walk"]["files"], 2, "{report}");
}

/// One rule's row in `walk.per_reason`.
fn skip_row<'a>(report: &'a Value, reason: &str) -> &'a Value {
    report["walk"]["per_reason"]
        .as_array()
        .expect("per_reason list")
        .iter()
        .find(|row| row["reason"] == reason)
        .unwrap_or_else(|| panic!("no {reason} row:\n{report}"))
}

#[test]
fn scan_json_reports_resolved_metadata_not_raw_frontmatter() {
    let vault = metadata_vault();
    let report = scan_json(vault.path(), &[]);
    let doc = &report["docs"][0];

    assert_eq!(doc["type"], "decision", "alias resolved");
    assert_eq!(doc["status"], "draft");
    assert_eq!(doc["date"], "2024-11-02");
    assert_eq!(doc["date_source"], "filename");
    assert_eq!(doc["title"], "Postgres cache");
    assert_eq!(doc["scope"], "org:acme", "normalised");
    assert_eq!(
        doc["shared_with"],
        serde_json::json!(["shared:legal", "shared:finance"])
    );
    assert_eq!(doc["tags"], serde_json::json!(["db", "rust"]));
    assert_eq!(doc["author"], "claude-opus");
    assert_eq!(doc["doc_version"], "2.0");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["effective_from"], "2026-11-01");
    assert_eq!(doc["effective_to"], Value::Null);
    assert_eq!(doc["supersedes"], serde_json::json!(["decisions/old.md"]));
    assert_eq!(doc["timeless"], true, "decision is timeless by default");
    assert_eq!(doc["has_frontmatter"], true);
    assert!(doc["mtime"].as_str().unwrap().ends_with('Z'), "{doc}");
}

#[test]
fn scan_json_never_contains_document_content() {
    let vault = metadata_vault();
    let report = scan_json(vault.path(), &[]);
    let doc = &report["docs"][0];

    assert!(doc.get("body").is_none(), "{doc}");
    assert!(doc.get("raw_frontmatter").is_none(), "{doc}");

    let raw = serde_json::to_string(&report).unwrap();
    assert!(!raw.contains("CONFIDENTIAL BODY TEXT"), "{raw}");
}

#[test]
fn scan_json_verbose_adds_the_per_entry_skip_list() {
    let vault = sample_vault();

    let terse = scan_json(vault.path(), &[]);
    assert!(terse.get("skipped_entries").is_none(), "{terse}");

    let verbose = scan_json(vault.path(), &["--verbose"]);
    let entries = verbose["skipped_entries"].as_array().unwrap();
    let reasons: Vec<&str> = entries
        .iter()
        .map(|entry| entry["reason"].as_str().unwrap())
        .collect();

    assert!(reasons.contains(&"config_exclude"), "{verbose}");
    assert!(reasons.contains(&"not_markdown"), "{verbose}");
    assert!(
        entries
            .iter()
            .any(|entry| entry["rel_path"] == "archive/private/secret.md"),
        "{verbose}"
    );
}

#[test]
fn scan_json_is_deterministic_between_runs() {
    let vault = sample_vault();

    let mut first = scan_json(vault.path(), &[]);
    let mut second = scan_json(vault.path(), &[]);

    // The only field that may differ is the wall clock.
    first.as_object_mut().unwrap().remove("taken_ms");
    second.as_object_mut().unwrap().remove("taken_ms");

    assert_eq!(first, second);
}

#[test]
fn scan_json_reports_a_non_utf8_file_as_a_read_skip() {
    let vault = sample_vault();
    fs::write(vault.path().join("bad.md"), [0xff, 0xfe, 0x00]).unwrap();

    let report = scan_json(vault.path(), &[]);

    let skips = report["read_skips"].as_array().unwrap();
    assert_eq!(skips.len(), 1, "{report}");
    assert_eq!(skips[0]["rel_path"], "bad.md");
    assert_eq!(skips[0]["reason"], "non_utf8_content");
    assert!(skips[0]["message"].is_string());

    // It is not silently counted as a document either.
    assert_eq!(report["docs"].as_array().unwrap().len(), 2);

    // And the human report says so in one line.
    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains("unreadable: 1 non_utf8_content"));
}

#[test]
fn scan_json_stdout_stays_parseable_when_config_warns() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\n\n[authority]\nweird = 0.0\n",
    )
    .unwrap();

    // Parsing happens inside `scan_json`, so a stray warning line would panic.
    let report = scan_json(dir.path(), &[]);
    assert_eq!(report["docs"].as_array().unwrap().len(), 0);

    janus()
        .arg("--vault")
        .arg(dir.path())
        .arg("scan")
        .arg("--json")
        .assert()
        .success()
        .stderr(predicate::str::contains("warning:"));
}

#[test]
fn scan_json_errors_stay_on_stderr_with_empty_stdout() {
    // The CLI's error contract is `error: …` on stderr and nothing on stdout,
    // so a consumer can tell "no output" from a report with zero documents.
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".janus")).unwrap();

    janus()
        .arg("--vault")
        .arg(dir.path())
        .arg("scan")
        .arg("--json")
        .assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("janus.toml"));
}

#[test]
fn scan_human_output_shows_the_resolved_metadata_table() {
    let vault = metadata_vault();

    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains("date (source)"))
        .stdout(predicate::str::contains("decision"))
        .stdout(predicate::str::contains("draft"))
        .stdout(predicate::str::contains("2024-11-02 (filename)"));
}

#[test]
fn scan_rejects_an_unknown_flag_with_the_usage_exit_code() {
    let vault = sample_vault();

    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .arg("--nope")
        .assert()
        .code(2);
}

#[test]
fn scan_json_reports_a_derived_identity_per_document() {
    let vault = metadata_vault();
    let report = scan_json(vault.path(), &[]);
    let doc = &report["docs"][0];

    // Unique title + filename date, no declared id: the third rung.
    assert_eq!(doc["id_source"], "title_date");
    assert_eq!(doc["id"].as_str().unwrap().len(), 32, "{doc}");

    let sample = sample_vault();
    let report = scan_json(sample.path(), &[]);
    let docs = report["docs"].as_array().unwrap();
    let ids: Vec<&str> = docs.iter().map(|doc| doc["id"].as_str().unwrap()).collect();

    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1], "distinct documents, distinct ids");
    for doc in docs {
        let source = doc["id_source"].as_str().unwrap();
        assert!(
            [
                "declared_id",
                "content_hash",
                "title_date",
                "title_version",
                "title",
                "rel_path"
            ]
            .contains(&source),
            "unexpected id_source: {source}"
        );
        assert_eq!(doc["id"].as_str().unwrap().len(), 32);
    }
}

/// A vault whose names sit on both sides of the date parser's boundary.
fn near_miss_vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"names\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("2026-13")).unwrap();

    // Refused names: an impossible month, an impossible day, an incomplete day,
    // and a month field written in day-first order.
    for name in [
        "2026-13-01-bad-month.md",
        "2024-11-0-post.md",
        "2026-08-1_notes.md",
        "2026-22-08-swapped.md",
    ] {
        fs::write(root.join(name), "# refused\n").unwrap();
    }
    fs::write(root.join("2026-13/inside.md"), "# folder refused\n").unwrap();

    // Accepted names, and names that only look wrong: none of these count.
    for name in [
        "2026-08-22-ok.md",
        "2026-08-22x.md",
        "2026-08.md",
        "2026.md",
        "22-08-2026-day-first.md",
        "1.0.md",
    ] {
        fs::write(root.join(name), "# accepted\n").unwrap();
    }
    dir
}

#[test]
fn scan_counts_names_that_look_like_a_date_but_are_not_iso_order() {
    let vault = near_miss_vault();
    let report = scan_json(vault.path(), &[]);

    // Derived by hand from the tree: the four refused files and the refused
    // folder, sorted, with each name counted once.
    let expected = serde_json::json!([
        "2024-11-0-post.md",
        "2026-08-1_notes.md",
        "2026-13",
        "2026-13-01-bad-month.md",
        "2026-22-08-swapped.md",
    ]);
    assert_eq!(report["date_near_misses"], expected, "{report}");

    // `2026-08-22x.md` is refused too, but its day parses: only the boundary
    // fails, so it is not counted as a date-order mistake.
    let names = report["date_near_misses"].as_array().unwrap();
    assert!(
        !names.iter().any(|name| name == "2026-08-22x.md"),
        "{report}"
    );

    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "note: 5 name(s) look like a date but are not ISO order; \
             if you write dates day-first, rename them",
        ));
}

#[test]
fn scan_reports_no_near_miss_when_every_name_is_iso_ordered() {
    let vault = sample_vault();
    let report = scan_json(vault.path(), &[]);
    assert_eq!(
        report["date_near_misses"],
        serde_json::json!([]),
        "{report}"
    );

    // No count, no line: an absent line is the healthy case.
    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains("ISO order").not());
}

// ───────────────────────────── metadata quality ─────────────────────────────

/// A vault with one frontmatter date, one name date, one undated document, and
/// one declared type that is not the default.
fn quality_vault() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::write(
        root.join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"main\"\n\n[defaults]\ntype = \"note\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("decisions")).unwrap();
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::write(
        root.join("decisions/adr-1.md"),
        "---\ntype: decision\ndate: 2024-01-01\n---\n\nprose\n",
    )
    .unwrap();
    fs::write(root.join("2024-02-02-post.md"), "no frontmatter\n").unwrap();
    fs::write(
        root.join("notes/undated.md"),
        "---\ntitle: U\n---\n\nprose\n",
    )
    .unwrap();

    dir
}

#[test]
fn case_3_1_the_metadata_numbers_reconcile_on_a_small_vault() {
    let vault = quality_vault();
    let report = scan_json(vault.path(), &[]);

    let documents = report["docs"].as_array().unwrap().len();
    assert_eq!(documents, 3);
    let metadata = &report["metadata"];
    assert_eq!(metadata["typed"], 1, "one decision, two default notes");
    assert_eq!(
        metadata["typed_non_default"], metadata["typed"],
        "one count under two names: {metadata}"
    );
    assert_eq!(metadata["dated"], 2);
    assert_eq!(metadata["undated"], 1);

    // Dated plus undated is the corpus, and every document has exactly one date
    // source, so the map sums to the same number.
    let corpus = u64::try_from(documents).unwrap();
    assert_eq!(
        metadata["dated"].as_u64().unwrap() + metadata["undated"].as_u64().unwrap(),
        corpus
    );
    let by_source = metadata["by_source"].as_object().unwrap();
    let summed: u64 = by_source
        .values()
        .map(|count| count.as_u64().unwrap())
        .sum();
    assert_eq!(summed, corpus, "{by_source:?}");
    assert_eq!(metadata["by_source"]["frontmatter"], 1);
    assert_eq!(metadata["by_source"]["filename"], 1);
    assert_eq!(metadata["by_source"]["absent"], 1);
    assert_eq!(by_source.len(), 11, "every source, at zero if unused");
    assert_eq!(report["api"], 1, "the metadata block is additive");

    // Case 3.3: one human line, from the same count. 1 of 3 undated is 33%.
    janus()
        .arg("--vault")
        .arg(vault.path())
        .arg("scan")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "metadata: 1 typed, 2 dated, 1 undated (33%)",
        ));
}

#[cfg(unix)]
#[test]
fn a_symlinked_pair_is_one_document_and_one_counted_skip() {
    // `CLAUDE.md` is a symlink to `AGENTS.md` on the measured vault, and it used
    // to become a second document with its own identity (v2 §2). One file holds
    // one slot, the scan summary counts the skip, and two runs are identical.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"link\"\n",
    )
    .unwrap();
    fs::write(root.join("AGENTS.md"), "# Agents\n\nwrite plainly.\n").unwrap();
    std::os::unix::fs::symlink(root.join("AGENTS.md"), root.join("CLAUDE.md")).unwrap();

    let report = scan_json_here(root);
    let docs = report["docs"].as_array().expect("docs");
    assert_eq!(docs.len(), 1, "{report}");
    assert_eq!(docs[0]["rel_path"], "AGENTS.md", "{report}");
    assert_eq!(report["skipped"]["symlinked_duplicate"], 1, "{report}");
    assert_eq!(
        skip_row(&report, "symlinked_duplicate")["entries"],
        1,
        "{report}"
    );

    let mut one = scan_json_here(root);
    let mut two = scan_json_here(root);
    // `taken_ms` is the one field that may differ; everything else must not.
    one["taken_ms"] = serde_json::json!(0);
    two["taken_ms"] = serde_json::json!(0);
    assert_eq!(one, two, "two scans of one vault must agree");
}

/// Runs `scan --json` against a vault path.
fn scan_json_here(root: &Path) -> Value {
    let output = janus()
        .arg("--vault")
        .arg(root)
        .arg("scan")
        .arg("--json")
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap_or_else(|err| {
        panic!(
            "stdout is not JSON ({err}):\n{}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}
