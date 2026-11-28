//! Cases 2.1 to 2.7 of the R3 plan §3.2: the document-wide strict query.
//!
//! The corpus is written here, from literal text, so a reviewer reads the
//! evidence without a private corpus. Every query runs `--intent history`, so
//! no score depends on the clock, and `--no-embeddings`, so no model is needed.

mod common;

use std::fs;

use common::{result_paths, search_json, write_document};
use janus_mem::config::{Config, ConfigWarning, RequireTerms};
use serde_json::{Value, json};

/// Filler that holds no query term in this file.
const FILLER: &str = "The runner keeps one record of the day and reads it again \
at the end of the shift. Nothing in the record moves unless the operator \
writes a new line. Each line names a task and the hour it started.";

fn document(title: &str, body: &str) -> String {
    format!(
        "---\ntitle: {title}\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n\
         ## {title}\n\n{body}\n"
    )
}

/// Writes the corpus for one mode and one fill threshold.
fn corpus(require_terms: &str, min_results: usize) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir for the strict corpus");
    fs::write(
        dir.path().join("janus.toml"),
        format!(
            "index_dir = \".janus\"\ncorpus_id = \"strict\"\n\n\
             [chunking]\nmax_chars = 120\noverlap = 0.0\n\n\
             [search]\nrequire_terms = \"{require_terms}\"\nmin_results = {min_results}\n"
        ),
    )
    .expect("write the corpus config");

    // Three chunks: alpha, then beta, then gamma. One document holds all three.
    let all = format!(
        "alpha in the first section. {FILLER}\n\n\
                       beta in the second section. {FILLER}\n\n\
                       gamma in the third section. {FILLER}"
    );
    write_document(dir.path(), "notes/holds-all.md", &document("All", &all));
    let both = format!("alpha and beta in one section. {FILLER}");
    write_document(
        dir.path(),
        "notes/holds-alpha-beta.md",
        &document("Both", &both),
    );
    // Many alpha repetitions: without the filter this outranks the survivors.
    let alpha = "alpha alpha alpha alpha alpha alpha alpha alpha alpha alpha. \
                 The rest of the line names no other query term at all.";
    write_document(
        dir.path(),
        "notes/holds-alpha.md",
        &document("Alpha", alpha),
    );
    write_document(
        dir.path(),
        "notes/holds-beta.md",
        &document("Beta", &format!("beta once. {FILLER}")),
    );
    write_document(
        dir.path(),
        "notes/holds-gamma.md",
        &document("Gamma", &format!("gamma once. {FILLER}")),
    );
    for (name, term) in [
        ("rare-zulu", "zulu"),
        ("rare-yankee", "yankee"),
        ("rare-xray", "xray"),
    ] {
        write_document(
            dir.path(),
            &format!("notes/{name}.md"),
            &document(name, &format!("{term} once. {FILLER}")),
        );
    }
    dir
}

/// One search, parsed, with the root and the clock measurement redacted.
fn search(root: &std::path::Path, query: &str, limit: usize, explain: bool) -> Value {
    let limit = limit.to_string();
    let mut args = vec![
        query,
        "--intent",
        "history",
        "--limit",
        limit.as_str(),
        "--no-embeddings",
    ];
    if explain {
        args.push("--explain");
    }
    let mut report = search_json(root, &args);
    report["taken_ms"] = json!(0);
    report["vault"] = json!("<vault>");
    for hit in report["results"].as_array_mut().expect("results") {
        hit["path"] = json!(format!("<vault>/{}", hit["rel_path"].as_str().unwrap()));
    }
    report
}

fn paths(report: &Value) -> Vec<String> {
    result_paths(report)
}

fn strict_of(hit: &Value) -> Option<&str> {
    hit["explain"]["strict"].as_str()
}

// ─────────────────────────────── case 2.1 ──────────────────────────────────

/// The payload `main` produced for this one-document vault. Redacted only for
/// the root, the clock and the absolute path prefix.
const OFF_PAYLOAD: &str = r#"{
  "api": 1,
  "ok": true,
  "vault": "<vault>",
  "corpus_id": "strict",
  "query": "alpha",
  "intent": "history",
  "limit": 3,
  "taken_ms": 0,
  "alpha": 0.0,
  "degraded": ["--no-embeddings: lexical only"],
  "notes": [],
  "index": {"stale": false},
  "results": [
    {
      "rank": 1,
      "id": "672466cda8754fd0f9ee2579f490eaba",
      "content_hash": "6141a9517f3fbec19b47927481a4cf57de2b9d026a3266159a967f11dfa81990",
      "path": "<vault>/notes/one.md",
      "rel_path": "notes/one.md",
      "title": "Only note",
      "type": "note",
      "status": "active",
      "date": "2024-01-01",
      "date_source": "frontmatter",
      "effective_from": null,
      "valid_from": "2024-01-01",
      "valid_to": null,
      "effective_status": "active",
      "scope": "global",
      "shared_with": [],
      "tags": [],
      "scores": {"semantic": 0.0, "lexical": 0.5, "relevance": 0.5, "title_boost": 1.0, "type_authority": 0.95, "status_factor": 1.0, "authority": 0.95, "decay": 1.0, "final": 0.475},
      "chunk_id": "c0a338ca3cd155680b9eee70f38eb8c28dd622f194afa76af5ee1d8eced782e1",
      "ordinal": 0,
      "span": [1, 96],
      "breadcrumb": ["Only note"],
      "tokens": 19
    }
  ]
}"#;

#[test]
fn case_2_1_off_is_byte_identical_to_the_recorded_payload() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"strict\"\n\n\
         [chunking]\nmax_chars = 120\noverlap = 0.0\n\n\
         [search]\nrequire_terms = \"off\"\n",
    )
    .expect("write the config");
    write_document(
        dir.path(),
        "notes/one.md",
        "---\ntitle: Only note\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n\
         # Only note\n\nalpha appears once in this document. The rest of the sentence holds no \
         query term.\n",
    );

    let got = search(dir.path(), "alpha", 3, false);
    let expected: Value = serde_json::from_str(OFF_PAYLOAD).expect("the recorded payload");
    assert_eq!(
        serde_json::to_string(&got).unwrap(),
        serde_json::to_string(&expected).unwrap(),
        "the off path moved"
    );
}

// ─────────────────────────────── case 2.2 ──────────────────────────────────

#[test]
fn case_2_2_a_missing_term_is_excluded_until_the_fill_answers() {
    let dir = corpus("document", 2);
    let strict = search(dir.path(), "alpha beta", 10, true);
    let got = paths(&strict);
    assert_eq!(got.len(), 2, "{strict}");
    assert!(
        got.iter()
            .all(|path| path == "notes/holds-all.md" || path == "notes/holds-alpha-beta.md"),
        "a document missing a term survived: {got:?}"
    );
    assert!(
        strict["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| strict_of(hit) == Some("kept")),
        "two survivors need no fill: {strict}"
    );

    let dir = corpus("document", 3);
    let strict = search(dir.path(), "alpha beta", 10, true);
    let got = paths(&strict);
    assert_eq!(got.len(), 3, "{strict}");
    assert!(
        got.iter()
            .any(|path| path != "notes/holds-all.md" && path != "notes/holds-alpha-beta.md"),
        "the fill did not append a document missing a term: {got:?}"
    );
    assert!(
        strict["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| strict_of(hit) == Some("fill")),
        "the filled row is not marked: {strict}"
    );
}

// ─────────────────────────────── case 2.3 ──────────────────────────────────

#[test]
fn case_2_3_survivors_keep_the_unfiltered_order() {
    let off = search(corpus("off", 3).path(), "alpha beta", 10, false);
    let strict = search(corpus("document", 1).path(), "alpha beta", 10, false);
    let survivors = paths(&strict);
    let expected: Vec<String> = paths(&off)
        .into_iter()
        .filter(|path| survivors.contains(path))
        .collect();

    assert_eq!(survivors, expected, "the filter reordered the survivors");
    assert!(!expected.is_empty(), "the case needs a survivor: {off}");
}

// ─────────────────────────────── case 2.4 ──────────────────────────────────

#[test]
fn case_2_4_a_one_term_query_is_the_same_in_both_modes() {
    let off = search(corpus("off", 3).path(), "alpha", 3, false);
    let strict = search(corpus("document", 3).path(), "alpha", 3, false);
    assert_eq!(paths(&strict), paths(&off), "{strict}\n{off}");
}

// ─────────────────────────────── case 2.5 ──────────────────────────────────

#[test]
fn case_2_5_no_survivor_returns_the_fill_and_marks_it() {
    let dir = corpus("document", 3);
    let strict = search(dir.path(), "zulu yankee xray", 3, true);
    let hits = strict["results"].as_array().expect("results");
    assert_eq!(hits.len(), 3, "{strict}");
    assert!(
        hits.iter().all(|hit| strict_of(hit) == Some("fill")),
        "a row without every term must be marked as fill: {strict}"
    );
}

// ─────────────────────────── cases 2.6 and 2.7 ─────────────────────────────

fn parse(text: &str) -> Config {
    Config::from_toml(text, std::path::Path::new("<test>")).expect("config parses")
}

#[test]
fn case_2_6_the_default_is_document_and_an_unknown_value_falls_back_to_off() {
    // R3 §2.3's rule fired: the repository packet held 4/10 and 10/10 with the
    // filter on, so the filter is the shipped default (2026-11-23).
    let defaults = parse("");
    assert_eq!(defaults.search.require_terms, RequireTerms::Document);
    assert_eq!(defaults.search.min_results, 3);
    assert!(defaults.warnings.is_empty(), "{:?}", defaults.warnings);

    // A typo must never switch the filter on, so the fallback is `off` even
    // though the default is now `document`.
    let config = parse("[search]\nrequire_terms = \"chunk\"\n");
    assert_eq!(config.search.require_terms, RequireTerms::Off);
    assert_eq!(
        config.warnings,
        [ConfigWarning::UnknownRequireTerms {
            value: "chunk".to_owned()
        }]
    );
    assert_eq!(
        config.warnings[0].to_string(),
        "`search.require_terms` is `chunk`; expected `off` or `document`, so `off` is used"
    );
}

#[test]
fn case_2_7_a_min_results_below_one_warns_and_falls_back_to_three() {
    for text in [
        "[search]\nmin_results = 0\n",
        "[search]\nmin_results = -1\n",
    ] {
        let config = parse(text);
        assert_eq!(config.search.min_results, 3, "{text}");
        assert_eq!(config.warnings.len(), 1, "{text}");
        assert!(
            matches!(config.warnings[0], ConfigWarning::InvalidMinResults { .. }),
            "{text}: {:?}",
            config.warnings
        );
        assert_eq!(
            config.warnings[0].to_string(),
            format!(
                "`search.min_results` is {}; expected a whole number greater than zero, so 3 is used",
                text.trim().rsplit('=').next().unwrap().trim()
            ),
            "{text}"
        );
    }

    let config = parse("[search]\nmin_results = \"three\"\n");
    assert_eq!(config.search.min_results, 3);
    assert_eq!(
        config.warnings,
        [ConfigWarning::InvalidMinResults {
            value: "\"three\"".to_owned()
        }]
    );
}

// ───────────────────── v1 item 1: function words ───────────────────────────

/// A corpus where the answering document lacks a question's function word.
///
/// This is canary `C1` in miniature: the question says `when`, the document that
/// answers holds every content word and no `when`. `other.md` holds `when` and
/// `quorum` and none of the bans, so it is the competitor that used to win.
fn function_word_corpus() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"stopwords\"\n\n\
         [search]\nrequire_terms = \"document\"\nmin_results = 3\n",
    )
    .expect("write config");
    write_document(
        dir.path(),
        "notes/bans.md",
        &document(
            "Writing bans",
            "The hard bans are em dashes and a list of words, and writing that names \
             them without the function words a question happens to use.",
        ),
    );
    write_document(
        dir.path(),
        "notes/other.md",
        &document(
            "Other",
            "A note that mentions when and what and the and holds the word quorum, \
             but none of the hard bans at all.",
        ),
    );
    dir
}

/// The `explain.strict` mark of one path, when it is in the report.
fn mark_of(report: &Value, path: &str) -> Option<String> {
    report["results"]
        .as_array()
        .expect("results")
        .iter()
        .find(|hit| hit["rel_path"] == path)
        .and_then(|hit| strict_of(hit).map(str::to_owned))
}

#[test]
fn case_v1_1_a_missing_function_word_does_not_drop_the_answering_document() {
    let dir = function_word_corpus();
    // Content terms: hard, ban, write. `bans.md` holds all three and no `when`.
    let report = search(dir.path(), "what are the hard bans when writing", 10, true);
    assert_eq!(
        mark_of(&report, "notes/bans.md").as_deref(),
        Some("kept"),
        "the answering document was filtered out for a missing function word: {report}"
    );
}

#[test]
fn case_v1_2_a_missing_content_word_still_drops_the_document() {
    let dir = function_word_corpus();
    // `quorum` is in the index, in `other.md`, and not in `bans.md`.
    let report = search(dir.path(), "the hard bans quorum writing", 10, true);
    assert_ne!(
        mark_of(&report, "notes/bans.md").as_deref(),
        Some("kept"),
        "a document missing a content word survived the filter: {report}"
    );
}

#[test]
fn case_v1_3_a_query_of_function_words_keeps_the_ordinary_order() {
    let off = search(corpus("off", 3).path(), "what is the", 10, false);
    let strict = search(corpus("document", 3).path(), "what is the", 10, false);
    assert_eq!(
        paths(&strict),
        paths(&off),
        "a function-word-only query must not filter anything"
    );
}

#[test]
fn case_v1_4_a_content_term_the_index_never_saw_leaves_the_fill() {
    let dir = function_word_corpus();
    let report = search(dir.path(), "orchiddelta the", 10, true);
    let hits = report["results"].as_array().expect("results");
    assert!(
        !hits.is_empty() && hits.iter().all(|hit| strict_of(hit) == Some("fill")),
        "an unseen content term must empty the strict set: {report}"
    );
}
