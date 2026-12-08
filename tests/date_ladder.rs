//! The date ladder must not read the disk (§3.1, §3.3, §7).
//!
//! The ranking is a property of the vault, not of the machine that copied it.
//! The two-copy test proves that: two identical vaults, one with every mtime
//! moved, must return the same order and the same scores.

mod common;

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use common::{copy_tree, fixture_vault, index, result_paths, scan_json, search_json};
use serde_json::Value;

/// Moves every file's mtime under `root` to `when`, recursively.
fn shift_mtimes(root: &Path, when: SystemTime) {
    for entry in fs::read_dir(root).expect("read directory") {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if entry.file_type().expect("file type").is_dir() {
            shift_mtimes(&path, when);
        } else {
            fs::File::options()
                .write(true)
                .open(&path)
                .expect("open file to change its mtime")
                .set_modified(when)
                .expect("set the mtime");
        }
    }
}

/// The rank order and each hit's final score, in one comparable value.
fn outcome(report: &Value) -> Vec<(String, f64)> {
    let paths = result_paths(report);
    let results = report["results"].as_array().expect("results array");
    assert_eq!(paths.len(), results.len());

    results
        .iter()
        .map(|hit| {
            (
                hit["rel_path"].as_str().expect("rel_path").to_owned(),
                hit["scores"]["final"].as_f64().expect("final score"),
            )
        })
        .collect()
}

#[test]
fn shifting_every_mtime_changes_no_order_and_no_score() {
    let first = fixture_vault();
    let second = fixture_vault();

    // 2001-01-01. Far enough from the fixture's authored dates that a
    // disk-derived date changes both the decay and the order.
    let moved = SystemTime::UNIX_EPOCH + Duration::from_secs(978_307_200);
    shift_mtimes(second.path(), moved);

    index(first.path());
    index(second.path());

    let args = ["frontmatter", "--limit", "50"];
    let first_report = search_json(first.path(), &args);
    let second_report = search_json(second.path(), &args);

    let first_outcome = outcome(&first_report);
    assert!(
        !first_outcome.is_empty(),
        "the query must match the undated fixture: {first_report}"
    );
    assert_eq!(
        first_outcome,
        outcome(&second_report),
        "a shifted mtime changed the result order or a score"
    );
}

/// The fixture copy must never carry a built index (§5 Phase 1, P1-6).
#[test]
fn the_fixture_copy_skips_a_built_index() {
    let source = tempfile::tempdir().expect("source tempdir");
    fs::write(source.path().join("note.md"), "x").expect("write a vault file");
    fs::create_dir(source.path().join(".janus")).expect("create a built index");
    fs::write(source.path().join(".janus/index.bin"), "stale").expect("write a stale index");

    let target = tempfile::tempdir().expect("target tempdir");
    copy_tree(source.path(), target.path()).expect("copy the vault");
    assert!(target.path().join("note.md").exists());
    assert!(!target.path().join(".janus").exists());

    // The real fixture copy behaves the same way.
    let fixture = fixture_vault();
    assert!(!fixture.path().join(".janus").exists());
}

/// Every fixture document keeps the identity it had before the date ladder moved
/// (§3.4). These ids were taken from the scan before this change.
#[test]
fn no_doc_id_changes_over_the_fixture_vault() {
    let vault = fixture_vault();
    let report = scan_json(vault.path(), &[]);
    let mut actual: Vec<(String, String)> = report["docs"]
        .as_array()
        .expect("docs array")
        .iter()
        .map(|document| {
            (
                document["rel_path"].as_str().expect("rel_path").to_owned(),
                document["id"].as_str().expect("id").to_owned(),
            )
        })
        .collect();
    actual.sort();

    let mut expected = vec![
        (
            "2025-01-05-corpus-notes.md",
            "2a4fe14a1122d5d726c6d12e5656e935",
        ),
        (
            "big/2025-03-06-large.md",
            "09d01188d4ad18caca871caaeb0618d2",
        ),
        (
            "decisions/2024-11-02-postgres-cache.md",
            "2e85ad7f373d6a46959b68701c2fba40",
        ),
        (
            "decisions/2024-12-01-redis-cache.md",
            "d97e653f4a2dd60ea5d426b27d260e63",
        ),
        (
            "decisions/2025-02-01-cache-revisited.md",
            "c64418894b25cfc133c800f916942b66",
        ),
        (
            "decisions/2025-03-01-broken-link.md",
            "820044991ccc5b759670c9a4ac7b0e34",
        ),
        (
            "notes/2025-03-05-unknown-type.md",
            "58348ba891d48e66b6266adb712e8e2b",
        ),
        (
            "notes/2025-03-07-no-frontmatter.md",
            "8280bfc9a69199ba7f2274ab53ad6085",
        ),
        ("notes/anchor-alias.md", "50c490e90f2f022c79837fbe24dcefc8"),
        (
            "notes/block-sequence.md",
            "58d5215272ba7e4c0896e918205167e3",
        ),
        ("notes/bom-note.md", "8ba81b1ad4f14148351aa6c5f08941e9"),
        ("notes/flow-mapping.md", "016a6dfc23b4ee2be1ff8b0f0b3a8921"),
        (
            "notes/multiline-scalar.md",
            "c9be92b7587d9a23fcbcb86efae8c3bd",
        ),
        (
            "notes/quoted-scalars.md",
            "5d134c0ff5ec1f4e5053ceaced41adea",
        ),
        ("notes/undated.md", "46a3c52228dd60c4e334e1f8ac92480b"),
        ("notes/yaml-comments.md", "7a24b1ff1a4963776b0f300fde68d4a8"),
        (
            "notes/überlegungen zu cache.md",
            "c880c35f324b0c0dd5f242f086ac77d3",
        ),
        (
            "specs/body-starts-with-rule.md",
            "52329f303e3430055fabcd6613dfa40e",
        ),
        ("specs/crlf-spec.md", "fe4582ebaf16653b9d6c5f91c214cadc"),
    ]
    .into_iter()
    .map(|(path, id)| (path.to_owned(), id.to_owned()))
    .collect::<Vec<_>>();
    expected.sort();

    assert_eq!(actual, expected);
}

// ───────────────────── M5 P8: quarter dates and undated decay ─────────────────

use chrono::NaiveDate;
use janus_mem::clock::FixedClock;
use janus_mem::config::{Config, ConfigWarning, UndatedDecay};
use janus_mem::search::{self, Options};

/// A vault written from literal files, so a P8 case owns its whole corpus.
fn written(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"p8\"\n[decay]\ntimeless_types = []\n",
    )
    .expect("write config");
    for (rel, text) in files {
        let path = dir.path().join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create folder");
        }
        fs::write(path, text).expect("write document");
    }
    dir
}

/// The P8 clock: all P8 ages are measured from this date.
fn p8_clock() -> FixedClock {
    FixedClock(NaiveDate::from_ymd_opt(2025, 4, 1).expect("valid date"))
}

/// A `current` query over the whole corpus, with no embeddings.
fn p8_options(query: &str) -> Options {
    Options {
        query: query.to_owned(),
        intent: Some("current".to_owned()),
        scopes: Vec::new(),
        scope_only: false,
        limit: 20,
        types: Vec::new(),
        statuses: Vec::new(),
        tags: Vec::new(),
        decay_half_life: None,
        include_superseded: false,
        as_of: None,
        no_rebuild: false,
        no_embeddings: true,
        embedding_reason: None,
        progress: false,
        json: false,
        explain: false,
    }
}

/// Runs one query and returns `(rel_path, decay)` for every hit.
fn decays(root: &Path, options: &Options) -> Vec<(String, f64)> {
    let config = Config::load(root).expect("load config");
    let outcome = search::query(root, &config, &p8_clock(), None, options)
        .expect("the P8 corpus indexes and queries");
    outcome
        .hits
        .iter()
        .map(|hit| {
            (
                outcome.rows[outcome.selected[hit.doc_index]]
                    .rel_path
                    .clone(),
                hit.breakdown.decay,
            )
        })
        .collect()
}

/// The decay the undated document received.
fn undated_decay(root: &Path, options: &Options) -> f64 {
    decays(root, options)
        .into_iter()
        .find(|(path, _)| path == "undated-decision.md")
        .map(|(_, decay)| decay)
        .expect("the undated document matches the query")
}

/// Three dated documents plus one undated: ages 10, 20 and 30 days.
fn median_corpus() -> tempfile::TempDir {
    written(&[
        (
            "ten-decision.md",
            "---\ntype: decision\nstatus: active\ndate: 2025-03-22\n---\ncache\n",
        ),
        (
            "twenty-note.md",
            "---\ntype: note\nstatus: active\ndate: 2025-03-12\nscope: org:acme\n---\ncache\n",
        ),
        (
            "thirty-decision.md",
            "---\ntype: decision\nstatus: active\ndate: 2025-03-02\n---\ncache\n",
        ),
        (
            "undated-decision.md",
            "---\ntype: decision\nstatus: active\n---\ncache\n",
        ),
    ])
}

#[test]
fn case_13_1_a_quarter_in_a_file_name_is_a_filename_quarter() {
    let vault = written(&[("notes/2026-q4-plan.md", "x")]);
    let report = scan_json(vault.path(), &[]);
    let document = &report["docs"].as_array().expect("docs")[0];

    assert_eq!(document["date"].as_str(), Some("2026-10-01"), "{report}");
    assert_eq!(
        document["date_source"].as_str(),
        Some("filename_quarter"),
        "{report}"
    );
}

#[test]
fn case_13_2_every_quarter_separator_parses_to_the_first_day() {
    let vault = written(&[
        ("q2-2026.md", "x"),
        ("2026.q3.md", "x"),
        ("2026_q1.md", "x"),
        ("q4_2026.md", "x"),
        ("2026q2.md", "x"),
        ("q3.2026.md", "x"),
        ("2026-q4.md", "x"),
        ("q1-2026.md", "x"),
    ]);
    let report = scan_json(vault.path(), &[]);
    let mut actual: Vec<(String, String, String)> = report["docs"]
        .as_array()
        .expect("docs")
        .iter()
        .map(|document| {
            (
                document["rel_path"].as_str().expect("path").to_owned(),
                document["date"].as_str().expect("date").to_owned(),
                document["date_source"].as_str().expect("source").to_owned(),
            )
        })
        .collect();
    actual.sort();

    let expected: Vec<(String, String, String)> = [
        ("q2-2026.md", "2026-04-01", "filename_quarter"),
        ("2026.q3.md", "2026-07-01", "filename_quarter"),
        ("2026_q1.md", "2026-01-01", "filename_quarter"),
        ("q4_2026.md", "2026-10-01", "filename_quarter"),
        ("2026q2.md", "2026-04-01", "filename_quarter"),
        ("q3.2026.md", "2026-07-01", "filename_quarter"),
        ("2026-q4.md", "2026-10-01", "filename_quarter"),
        ("q1-2026.md", "2026-01-01", "filename_quarter"),
    ]
    .into_iter()
    .map(|(path, date, source)| (path.to_owned(), date.to_owned(), source.to_owned()))
    .collect();
    let mut expected = expected;
    expected.sort();
    assert_eq!(actual, expected, "{report}");
}

#[test]
fn case_13_3_an_impossible_quarter_stays_a_near_miss() {
    let vault = written(&[
        ("2026-q5.md", "x"),
        ("2026-q0.md", "x"),
        ("2026-q04.md", "x"),
        ("q4.md", "x"),
    ]);
    let report = scan_json(vault.path(), &[]);
    assert_eq!(
        report["date_near_misses"],
        serde_json::json!(["2026-q0.md", "2026-q04.md", "2026-q5.md", "q4.md"]),
        "{report}"
    );
    for document in report["docs"].as_array().expect("docs") {
        assert_eq!(document["date"], Value::Null, "{document}");
        assert_eq!(document["date_source"], "absent", "{document}");
    }
}

#[test]
fn case_13_4_an_undated_document_decays_by_the_median_age() {
    // Dated ages 10, 20, 30 days. Sorted, the middle is 20.
    // 2025-04-01 is `today`; 2025-03-22 is 10 days ago, 2025-03-12 is 20,
    // 2025-03-02 is 30. A decision half-life is 180 days:
    // exp(-ln2 · 20 / 180) = exp(-0.077016) = 0.9258747 → 0.9259 at 4 dp.
    let vault = median_corpus();
    index(vault.path());
    let expected = (-std::f64::consts::LN_2 * 20.0 / 180.0).exp();
    assert!(
        (expected - 0.9258747).abs() < 1e-7,
        "the constant is 0.9259"
    );

    let actual = undated_decay(vault.path(), &p8_options("cache"));
    assert!(
        (actual - expected).abs() < 1e-12,
        "undated decay {actual} != exp(-ln2·20/180) = {expected}"
    );
}

#[test]
fn case_13_5_an_even_count_takes_the_lower_middle() {
    // Dated ages 10 and 30 days. The lower middle of [10, 30] is 10:
    // exp(-ln2 · 10 / 180) = exp(-0.0385082) = 0.9622238 → 0.9622 at 4 dp.
    let vault = written(&[
        (
            "ten-decision.md",
            "---\ntype: decision\nstatus: active\ndate: 2025-03-22\n---\ncache\n",
        ),
        (
            "thirty-decision.md",
            "---\ntype: decision\nstatus: active\ndate: 2025-03-02\n---\ncache\n",
        ),
        (
            "undated-decision.md",
            "---\ntype: decision\nstatus: active\n---\ncache\n",
        ),
    ]);
    index(vault.path());
    let expected = (-std::f64::consts::LN_2 * 10.0 / 180.0).exp();
    assert!(
        (expected - 0.9622238).abs() < 1e-7,
        "the constant is 0.9622"
    );

    let actual = undated_decay(vault.path(), &p8_options("cache"));
    assert!(
        (actual - expected).abs() < 1e-12,
        "lower-middle decay {actual} != exp(-ln2·10/180) = {expected}"
    );
}

#[test]
fn case_13_6_a_corpus_with_no_dated_document_decays_by_one_and_says_so() {
    let vault = written(&[(
        "undated-decision.md",
        "---\ntype: decision\nstatus: active\n---\ncache\n",
    )]);
    index(vault.path());
    let report = search_json(
        vault.path(),
        &["cache", "--intent", "current", "--no-embeddings"],
    );

    assert_eq!(
        report["results"][0]["scores"]["decay"], 1.0,
        "no dated document means no age"
    );
    let notes: Vec<&str> = report["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("note"))
        .collect();
    assert_eq!(
        notes.len(),
        1,
        "one note explains the missing median: {notes:?}"
    );
    assert!(notes[0].contains("no dated document"), "{notes:?}");
    assert!(!notes[0].contains("corpus median"), "{notes:?}");
}

#[test]
fn case_13_7_a_type_filter_does_not_move_the_median() {
    // The corpus is case 13.4. `--types decision` drops the 20-day note, so a
    // median built after the filter would be the lower middle of [10, 30] = 10
    // and decay 0.9622. The generation median stays 20 and decay stays 0.9259.
    let vault = median_corpus();
    index(vault.path());
    let mut options = p8_options("cache");
    options.types = vec!["decision".to_owned()];
    let filtered = undated_decay(vault.path(), &options);

    let expected = (-std::f64::consts::LN_2 * 20.0 / 180.0).exp();
    assert!(
        (filtered - expected).abs() < 1e-12,
        "--types decision moved the undated decay to {filtered}, expected {expected}"
    );
}

#[test]
fn case_13_7b_a_scope_filter_does_not_move_the_median() {
    // The 20-day note is `org:acme`; `--scope org:beta` drops it from the rows.
    // A median built after the filter would be 10. The generation median is 20.
    let vault = median_corpus();
    index(vault.path());
    let mut options = p8_options("cache");
    options.scopes = vec!["org:beta".to_owned()];
    let filtered = undated_decay(vault.path(), &options);

    let expected = (-std::f64::consts::LN_2 * 20.0 / 180.0).exp();
    assert!(
        (filtered - expected).abs() < 1e-12,
        "--scope moved the undated decay to {filtered}, expected {expected}"
    );
}

#[test]
fn case_13_8_a_history_query_has_no_median_note() {
    // `history` turns decay off, so the median is not used and must not be
    // named. The undated document is in the result set beside that rule.
    let vault = median_corpus();
    index(vault.path());
    let report = search_json(
        vault.path(),
        &["cache", "--intent", "history", "--no-embeddings"],
    );

    assert!(
        result_paths(&report)
            .iter()
            .any(|path| path == "undated-decision.md"),
        "the undated document must be in the results: {report}"
    );
    let notes: Vec<&str> = report["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("note"))
        .collect();
    assert!(
        !notes.iter().any(|note| note.contains("corpus median")),
        "history does not decay, so it must not name the median: {notes:?}"
    );
}

// ─────────────────────── R1 P2: the `undated` rule ───────────────────────

/// Replaces the `[decay]` table with `body`, so a case owns its decay rules.
///
/// `written` ends its file inside the `[decay]` table, so this drops the
/// `timeless_types = []` line and every key a case does not restate.
fn set_decay(dir: &tempfile::TempDir, body: &str) {
    let path = dir.path().join("janus.toml");
    let text = fs::read_to_string(&path).expect("read config");
    let head = text
        .split("[decay]")
        .next()
        .expect("the written config has a [decay] table");
    fs::write(path, format!("{head}[decay]\n{body}\n")).expect("write config");
}

/// Rewrites the corpus config to one undated rule, with no timeless types.
fn set_undated_rule(dir: &tempfile::TempDir, rule: &str) {
    set_decay(dir, &format!("timeless_types = []\nundated = \"{rule}\""));
}

/// The `notes` of a rendered search.
fn notes_of(report: &serde_json::Value) -> Vec<String> {
    report["notes"]
        .as_array()
        .expect("notes")
        .iter()
        .map(|note| note.as_str().expect("note").to_owned())
        .collect()
}

#[test]
fn case_2_1_the_none_rule_gives_an_undated_document_decay_one() {
    // The same corpus as case 13.4: ages 10, 20 and 30 days, median 20. Under
    // `median` the undated decision decays 0.9259; under `none` it does not
    // decay at all.
    let vault = median_corpus();
    set_undated_rule(&vault, "none");
    index(vault.path());
    let report = search_json(
        vault.path(),
        &["cache", "--intent", "current", "--no-embeddings"],
    );
    let decay = undated_decay(vault.path(), &p8_options("cache"));

    assert_eq!(decay, 1.0, "the none rule invents no age");
    // The note names the value the breakdown carries, so the two cannot differ.
    assert!(
        notes_of(&report).contains(&"1 result(s) have no date; decay is 1.0".to_owned()),
        "{report}"
    );
}

#[test]
fn case_2_2_a_dated_only_answer_names_no_undated_rule() {
    let vault = median_corpus();
    set_undated_rule(&vault, "none");
    index(vault.path());
    let report = search_json(
        vault.path(),
        &[
            "cache",
            "--intent",
            "current",
            "--types",
            "note",
            "--no-embeddings",
        ],
    );

    assert!(
        !notes_of(&report)
            .iter()
            .any(|note| note.contains("no date")),
        "no returned result is undated, so there is nothing to report: {report}"
    );
}

#[test]
fn case_2_3_an_as_of_or_history_query_names_no_undated_rule() {
    // `none` is the rule that could leak: its note does not depend on a median.
    // Both queries run with decay off, so neither may name a decay rule even
    // though an undated document is present.
    let vault = median_corpus();
    set_undated_rule(&vault, "none");
    index(vault.path());

    let history = search_json(
        vault.path(),
        &["cache", "--intent", "history", "--no-embeddings"],
    );
    assert!(
        result_paths(&history)
            .iter()
            .any(|path| path == "undated-decision.md"),
        "the undated document must be returned for the check to mean anything: {history}"
    );
    assert!(
        !notes_of(&history)
            .iter()
            .any(|note| note.contains("no date")),
        "history does not decay: {history}"
    );

    let as_of = search_json(
        vault.path(),
        &["cache", "--as-of", "2025-04-01", "--no-embeddings"],
    );
    assert!(
        !notes_of(&as_of).iter().any(|note| note.contains("no date")),
        "as-of does not decay: {as_of}"
    );
}

#[test]
fn case_2_4_the_shipped_default_is_median_and_none_is_one_line_away() {
    // Two corpora that differ by one config line. The default must name the
    // median and score it; `none` must name 1.0 and score it. A silent change
    // of default fails here.
    let default = median_corpus();
    index(default.path());
    let report = search_json(
        default.path(),
        &["cache", "--intent", "current", "--no-embeddings"],
    );
    assert!(
        notes_of(&report)
            .contains(&"1 result(s) have no date; decay uses the corpus median".to_owned()),
        "{report}"
    );
    let median = (-std::f64::consts::LN_2 * 20.0 / 180.0).exp();
    let decay = undated_decay(default.path(), &p8_options("cache"));
    assert!(
        (decay - median).abs() < 1e-12,
        "the default decay {decay} != the median {median}"
    );

    let opt_in = median_corpus();
    set_undated_rule(&opt_in, "none");
    index(opt_in.path());
    let report = search_json(
        opt_in.path(),
        &["cache", "--intent", "current", "--no-embeddings"],
    );
    assert!(
        notes_of(&report).contains(&"1 result(s) have no date; decay is 1.0".to_owned()),
        "{report}"
    );
    assert_eq!(undated_decay(opt_in.path(), &p8_options("cache")), 1.0);
}

// ─────────────── R2b-1: a full date inside a file stem (§3.1) ───────────────

/// Every document's `(rel_path, date, date_source)`, sorted, as the report
/// prints it. Written by hand in each test, so a rule change must be intended.
fn date_rows(root: &Path) -> Vec<(String, Option<String>, String)> {
    let report = scan_json(root, &[]);
    let mut rows: Vec<(String, Option<String>, String)> = report["docs"]
        .as_array()
        .expect("docs")
        .iter()
        .map(|document| {
            (
                document["rel_path"].as_str().expect("rel_path").to_owned(),
                document["date"].as_str().map(str::to_owned),
                document["date_source"]
                    .as_str()
                    .expect("date_source")
                    .to_owned(),
            )
        })
        .collect();
    rows.sort();
    rows
}

/// The rows a test expects, from `(path, date, source)` triples it wrote.
fn rows_of(triples: &[(&str, Option<&str>, &str)]) -> Vec<(String, Option<String>, String)> {
    let mut rows: Vec<(String, Option<String>, String)> = triples
        .iter()
        .map(|(path, date, source)| {
            (
                (*path).to_owned(),
                date.map(str::to_owned),
                (*source).to_owned(),
            )
        })
        .collect();
    rows.sort();
    rows
}

#[test]
fn case_1_1_a_prefix_date_keeps_its_value_and_its_source() {
    // The prefix ladder is not touched. Each shape keeps the source it had
    // before the stem rule existed.
    let vault = written(&[
        ("2026-11-11-audit.md", "x"),
        ("2026-11-audit.md", "x"),
        ("2026-audit.md", "x"),
        ("2026-q4-audit.md", "x"),
    ]);

    assert_eq!(
        date_rows(vault.path()),
        rows_of(&[
            ("2026-11-11-audit.md", Some("2026-11-11"), "filename"),
            ("2026-11-audit.md", Some("2026-11-01"), "filename_month"),
            ("2026-audit.md", Some("2026-01-01"), "filename_year"),
            ("2026-q4-audit.md", Some("2026-10-01"), "filename_quarter"),
        ])
    );
}

#[test]
fn case_1_2_a_full_date_inside_a_stem_is_read_as_filename_inner() {
    let vault = written(&[
        ("audit-2026-11-11.md", "x"),
        ("notes/quarterly-audit-2026-11-11.md", "x"),
        // A multibyte stem must still be scanned at a character boundary.
        ("überlegungen-2026-11-11.md", "x"),
        // A stem date reads the same three separators the prefix rule reads.
        ("audit_2026_11_11.md", "x"),
        ("audit.2026.11.11.md", "x"),
    ]);

    assert_eq!(
        date_rows(vault.path()),
        rows_of(&[
            ("audit-2026-11-11.md", Some("2026-11-11"), "filename_inner"),
            (
                "notes/quarterly-audit-2026-11-11.md",
                Some("2026-11-11"),
                "filename_inner"
            ),
            (
                "überlegungen-2026-11-11.md",
                Some("2026-11-11"),
                "filename_inner"
            ),
            ("audit_2026_11_11.md", Some("2026-11-11"), "filename_inner"),
            ("audit.2026.11.11.md", Some("2026-11-11"), "filename_inner"),
        ])
    );
}

#[test]
fn case_1_3_the_last_full_date_in_a_stem_wins() {
    // The two rows differ only in order, so "last" is read as position and not
    // as the newest date. A later-but-older date still wins.
    let vault = written(&[
        ("audit-2026-11-11-final-2026-12-01.md", "x"),
        ("audit-2026-12-01-final-2026-11-11.md", "x"),
    ]);

    assert_eq!(
        date_rows(vault.path()),
        rows_of(&[
            (
                "audit-2026-11-11-final-2026-12-01.md",
                Some("2026-12-01"),
                "filename_inner"
            ),
            (
                "audit-2026-12-01-final-2026-11-11.md",
                Some("2026-11-11"),
                "filename_inner"
            ),
        ])
    );
}

#[test]
fn case_1_4_a_month_or_a_year_inside_a_stem_is_not_a_date() {
    // Only a full date counts. A near miss stays a near miss: no fallback to
    // the month, no partial day, no impossible day, no year outside 1970-2099.
    let vault = written(&[
        ("audit-2026-11.md", "x"),
        ("audit-2026.md", "x"),
        ("audit-2026-11-1.md", "x"),
        ("audit-2026-11-11x.md", "x"),
        // A token starts at a separator or at the start of the stem.
        ("audit-x2026-11-11.md", "x"),
        ("audit-2026-02-30.md", "x"),
        ("audit-1969-11-11.md", "x"),
    ]);

    assert_eq!(
        date_rows(vault.path()),
        rows_of(&[
            ("audit-2026-11.md", None, "absent"),
            ("audit-2026.md", None, "absent"),
            ("audit-2026-11-1.md", None, "absent"),
            ("audit-2026-11-11x.md", None, "absent"),
            ("audit-x2026-11-11.md", None, "absent"),
            ("audit-2026-02-30.md", None, "absent"),
            ("audit-1969-11-11.md", None, "absent"),
        ])
    );
}

#[test]
fn case_1_5_the_folder_rules_are_unchanged_and_stay_below_the_stem() {
    // A date inside a folder name is still not read, a prefix folder date is
    // still read, and a stem date outranks a folder date because the stem rule
    // sits above the folder rule in the ladder.
    let vault = written(&[
        ("archive-2026-11-11/plain.md", "x"),
        ("2026-11-11/day.md", "x"),
        ("2025-01-01/a-audit-2026-11-11.md", "x"),
    ]);

    assert_eq!(
        date_rows(vault.path()),
        rows_of(&[
            ("archive-2026-11-11/plain.md", None, "absent"),
            ("2026-11-11/day.md", Some("2026-11-11"), "folder"),
            (
                "2025-01-01/a-audit-2026-11-11.md",
                Some("2026-11-11"),
                "filename_inner"
            ),
        ])
    );
}

#[test]
fn case_1_6_a_declared_date_wins_over_a_date_in_the_stem() {
    let vault = written(&[
        ("audit-2026-11-11.md", "---\ndate: 2020-01-02\n---\nx\n"),
        ("rejected-2026-11-11.md", "---\ndate: not-a-date\n---\nx\n"),
    ]);

    assert_eq!(
        date_rows(vault.path()),
        rows_of(&[
            ("audit-2026-11-11.md", Some("2020-01-02"), "frontmatter"),
            // The unreadable declared date falls through, as it did before.
            (
                "rejected-2026-11-11.md",
                Some("2026-11-11"),
                "filename_inner"
            ),
        ])
    );
}

#[test]
fn case_1_7_the_report_counts_the_new_source_and_reconciles() {
    let vault = written(&[
        ("audit-2026-11-11.md", "x"),
        ("audit-2026-12-01.md", "x"),
        ("audit-2026-11.md", "x"),
        ("undated.md", "x"),
    ]);
    let report = scan_json(vault.path(), &[]);
    let metadata = &report["metadata"];

    // Two stem dates, and two documents with no date: a stem date and a bare
    // month. `2026-11` inside a stem is not a date.
    assert_eq!(metadata["dated"], 2, "{metadata}");
    assert_eq!(metadata["undated"], 2, "{metadata}");
    assert_eq!(metadata["by_source"]["filename_inner"], 2, "{metadata}");
    assert_eq!(metadata["by_source"]["absent"], 2, "{metadata}");

    // `dated + undated` is the document count, and the map sums to the same.
    assert_eq!(
        metadata["dated"].as_u64().expect("dated") + metadata["undated"].as_u64().expect("undated"),
        4
    );
    let by_source = metadata["by_source"].as_object().expect("by_source");
    assert_eq!(
        by_source
            .values()
            .map(|count| count.as_u64().expect("count"))
            .sum::<u64>(),
        4
    );

    // The new key is present at zero when it never fires, so a reader never
    // has to tell "no stem dates" from "this build does not count them".
    let quiet = written(&[("audit-2026-11.md", "x")]);
    let quiet_report = scan_json(quiet.path(), &[]);
    let quiet_metadata = &quiet_report["metadata"];
    assert_eq!(quiet_metadata["undated"], 1, "{quiet_metadata}");
    assert_eq!(
        quiet_metadata["by_source"]["filename_inner"], 0,
        "{quiet_metadata}"
    );
}

// ─────────────── R2b-2: the `age` mode for an undated document ───────────────

/// The corpus of case 13.4, with one `[decay]` table.
fn age_corpus(decay: &str) -> tempfile::TempDir {
    let vault = median_corpus();
    set_decay(&vault, decay);
    vault
}

#[test]
fn r2b_case_2_1_the_age_mode_ages_an_undated_document_by_its_fixed_age() {
    // Half-life 180 (the default) and a fixed age of 365 days:
    // exp(-ln2 · 365 / 180) = exp(-1.4054775) = 0.2452325 → 0.2452 at 4 dp.
    // The corpus median is 20 days, so the median rule would give 0.9259.
    let expected = (-std::f64::consts::LN_2 * 365.0 / 180.0).exp();
    assert!(
        (expected - 0.245_232_5).abs() < 1e-6,
        "the constant is 0.2452325"
    );

    let vault = age_corpus("timeless_types = []\nundated = \"age\"\nundated_age_days = 365");
    index(vault.path());
    let actual = undated_decay(vault.path(), &p8_options("cache"));
    assert!(
        (actual - expected).abs() < 1e-12,
        "undated decay {actual} != exp(-ln2·365/180) = {expected}"
    );

    // The note names the rule that scored, so it cannot describe another one.
    let report = search_json(
        vault.path(),
        &["cache", "--intent", "current", "--no-embeddings"],
    );
    assert!(
        notes_of(&report).contains(&"1 result(s) have no date; decay uses a fixed age".to_owned()),
        "{report}"
    );
}

#[test]
fn r2b_case_2_2_the_median_rule_is_unchanged_by_the_new_key() {
    // One corpus omits the keys, the other spells out the shipped rule and its
    // unused age. Every decay must match. The golden snapshots and the binary
    // diff carry the byte-level proof; this test keeps the regression local.
    let omitted = median_corpus();
    let explicit = age_corpus("timeless_types = []\nundated = \"median\"\nundated_age_days = 365");
    index(omitted.path());
    index(explicit.path());

    let options = p8_options("cache");
    assert_eq!(
        decays(omitted.path(), &options),
        decays(explicit.path(), &options)
    );
}

#[test]
fn r2b_case_2_3_a_bad_age_warns_and_falls_back_to_the_median_rule() {
    // The same corpus as case 13.4: the median is 20 days, decay 0.9259.
    let expected = (-std::f64::consts::LN_2 * 20.0 / 180.0).exp();
    for bad in ["0", "-30"] {
        let vault = age_corpus(&format!(
            "timeless_types = []\nundated = \"age\"\nundated_age_days = {bad}"
        ));
        let config = Config::load(vault.path()).expect("load config");
        assert_eq!(config.decay.undated, UndatedDecay::Median, "{bad}");
        assert!(
            config
                .warnings
                .iter()
                .any(|warning| matches!(warning, ConfigWarning::NonPositiveUndatedAge { .. })),
            "{bad}: {:?}",
            config.warnings
        );

        index(vault.path());
        let actual = undated_decay(vault.path(), &p8_options("cache"));
        assert!(
            (actual - expected).abs() < 1e-12,
            "{bad}: undated decay {actual} != the median {expected}"
        );
    }
}

#[test]
fn r2b_case_2_4_a_dated_document_is_unaffected_by_the_mode() {
    let median = median_corpus();
    index(median.path());
    let age = age_corpus("timeless_types = []\nundated = \"age\"\nundated_age_days = 365");
    index(age.path());

    let options = p8_options("cache");
    let dated = |vault: &Path| -> Vec<(String, f64)> {
        decays(vault, &options)
            .into_iter()
            .filter(|(path, _)| path != "undated-decision.md")
            .collect()
    };
    let before = dated(median.path());
    assert_eq!(before.len(), 3, "the corpus has three dated documents");
    assert_eq!(
        before,
        dated(age.path()),
        "the age mode moved a dated document's decay"
    );
}

#[test]
fn r2b_case_2_5_a_half_life_override_and_a_timeless_type_win_over_the_age() {
    let rule = "undated = \"age\"\nundated_age_days = 40\n";

    // A half-life override replaces the type's 180 days. The fixed age stays 40,
    // so the decay is exp(-ln2 · 40 / 10) = 0.0625, not exp(-ln2 · 40 / 180).
    let overridden = age_corpus(&format!("timeless_types = []\n{rule}"));
    index(overridden.path());
    let mut options = p8_options("cache");
    options.decay_half_life = Some(10.0);
    let decay = undated_decay(overridden.path(), &options);
    assert!(
        (decay - 0.0625).abs() < 1e-12,
        "the override lost to the age mode: {decay}"
    );

    // A timeless type never decays, so it never reads the age either.
    let timeless = age_corpus(&format!("timeless_types = [\"decision\"]\n{rule}"));
    index(timeless.path());
    assert_eq!(undated_decay(timeless.path(), &p8_options("cache")), 1.0);
}
