//! The stemmer at the tokenizer boundary (R3 §3.1, cases 1.1 to 1.7).
//!
//! Every expected value here is hand-derived from the Snowball English rules,
//! and every query runs the engine's own path, not a second implementation.

mod common;

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use janus_mem::clock::FixedClock;
use janus_mem::config::Config;
use janus_mem::search::{self, Options};
use janus_mem::tokenize::Tokenizer;

/// The tokens one input produces, as owned strings.
fn terms(text: &str) -> Vec<String> {
    Tokenizer::new()
        .tokenize(text)
        .iter()
        .map(ToOwned::to_owned)
        .collect()
}

/// A pinned build date: nothing in a test may depend on the clock.
fn clock() -> FixedClock {
    FixedClock(NaiveDate::from_ymd_opt(2025, 4, 1).expect("valid date"))
}

fn options(query: &str) -> Options {
    Options {
        query: query.to_owned(),
        intent: Some("history".to_owned()),
        scopes: Vec::new(),
        scope_only: false,
        limit: 10,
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

/// A note that carries `body` as its only prose.
fn note(title: &str, body: &str) -> String {
    format!("---\ntitle: {title}\ndate: 2025-01-01\nstatus: active\ntype: note\n---\n\n{body}\n")
}

/// Writes a corpus under a temporary directory and returns it.
fn vault(documents: &[(&str, String)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::write(
        root.join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"stemmer\"\n",
    )
    .expect("write config");
    for (rel_path, body) in documents {
        let path = root.join(rel_path);
        fs::create_dir_all(path.parent().unwrap_or(root)).expect("create the document folder");
        fs::write(path, body).expect("write the document");
    }
    dir
}

/// The `rel_path` of every hit, in rank order.
fn ranked(root: &Path, query: &str) -> Vec<String> {
    let config = Config::load(root).expect("load config");
    let outcome = search::query(root, &config, &clock(), None, &options(query))
        .expect("the corpus indexes and queries");
    outcome
        .hits
        .iter()
        .map(|hit| {
            outcome.rows[outcome.selected[hit.doc_index]]
                .rel_path
                .clone()
        })
        .collect()
}

// Case 1.1. Snowball English maps a plural to its singular stem, and folding
// runs first, so the uppercase form is the same term.
#[test]
fn case_1_1_okrs_okr_and_uppercase_okrs_produce_one_term() {
    assert_eq!(terms("okrs okr OKRs"), ["okr", "okr", "okr"]);
}

// Case 1.1, the query side: the document writes `okr` and the query writes
// `okrs`, and the two must meet in the same term.
#[test]
fn case_1_1_a_query_for_okrs_finds_a_document_that_writes_okr() {
    let dir = vault(&[
        (
            "notes/quarter.md",
            note("Quarter goals", "the okr review is due"),
        ),
        ("notes/other.md", note("Other", "nothing to see here")),
    ]);
    assert_eq!(
        ranked(dir.path(), "okrs").first().map(String::as_str),
        Some("notes/quarter.md")
    );
}

// The reverse direction holds for the same reason, so the test names it.
#[test]
fn case_1_1_a_query_for_okr_finds_a_document_that_writes_okrs() {
    let dir = vault(&[
        (
            "notes/quarter.md",
            note("Quarter goals", "the okrs review is due"),
        ),
        ("notes/other.md", note("Other", "nothing to see here")),
    ]);
    assert_eq!(
        ranked(dir.path(), "okr").first().map(String::as_str),
        Some("notes/quarter.md")
    );
}

// Case 1.2. `recommended` and `recommend` share the stem `recommend`.
#[test]
fn case_1_2_a_query_for_recommend_finds_a_document_that_writes_recommended() {
    let dir = vault(&[
        (
            "notes/advice.md",
            note("Advice", "the panel recommended a shorter window"),
        ),
        ("notes/other.md", note("Other", "nothing to see here")),
    ]);
    assert_eq!(
        ranked(dir.path(), "recommend").first().map(String::as_str),
        Some("notes/advice.md")
    );
}

// Case 1.3. Two words that mean different things may share a stem. The plan
// reports how often that happens on a real corpus (R3-11); it does not try to
// remove English ambiguity.
#[test]
fn case_1_3_two_surface_forms_that_stem_alike_share_one_term() {
    assert_eq!(terms("universe university"), ["univers", "univers"]);
}

// Case 1.7. The index term count is the number of distinct stems, so two
// surface forms of one stem collapse. No document, chunk or date moves.
#[test]
fn case_1_7_the_term_count_changes_and_the_other_counts_do_not() {
    let dir = vault(&[
        (
            "notes/alpha.md",
            note("Plan alpha", "the okrs review is due"),
        ),
        ("notes/beta.md", note("Plan beta", "the okr review is due")),
    ]);

    let report = common::json_ok(dir.path(), &["index", "--json"]);
    // Case 1.5: the receipt's version field is untouched.
    assert_eq!(report["api"], 1, "{report}");
    assert_eq!(report["docs"], 2, "{report}");
    assert_eq!(report["chunks"], 2, "{report}");
    // plan, alpha, beta, the, okr, review, is, due. `okrs` and `okr` are one
    // term; unstemmed the same corpus holds nine.
    assert_eq!(report["terms"], 8, "one term per stem: {report}");

    let scan = common::json_ok(dir.path(), &["scan", "--json"]);
    assert_eq!(scan["api"], 1, "{scan}");
    assert_eq!(scan["docs"].as_array().map(Vec::len), Some(2), "{scan}");
    assert_eq!(scan["metadata"]["dated"], 2, "no date moved: {scan}");
}
