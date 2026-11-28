//! Cases 1.1 to 1.6 of the R2 plan §3.1: what a document carries.
//!
//! The corpus is written here, from literal text, so a reviewer reads the
//! evidence without a private corpus. Every query runs `--intent history`, so
//! no score depends on the clock, and `--no-embeddings`, so no model is needed.
//!
//! `notes/long.md` holds `alpha` and `beta` in separate chunks and never in the
//! same one. `notes/short.md` holds `beta` six times in one chunk. That pair is
//! case 1.6: under `max` the short document ranks first, which is the failure
//! the milestone exists for.

mod common;

use common::{run_ok, write_document};
use serde_json::Value;
use std::fs;
use std::path::Path;

/// Filler words that no query in this file names.
const FILLER: &str = "The runner keeps one record of the day and reads it again \
at the end of the shift. Nothing in the record moves unless the operator \
writes a new line. Each line names a task, the hour it started and the hour \
it ended, and the record is kept for one season.";

/// A document with 12 sections: `alpha` in the odd ones, `beta` in the even ones.
fn long_document() -> String {
    let mut text = String::from(
        "---\ntitle: Rolling shift notes\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n",
    );
    for section in 1..=12 {
        let term = if section % 2 == 0 { "beta" } else { "alpha" };
        text.push_str(&format!("## Shift {section}\n\n"));
        text.push_str(FILLER);
        text.push(' ');
        text.push_str(term);
        text.push_str(".\n\n");
        text.push_str(FILLER);
        text.push_str("\n\n");
    }
    text
}

/// A document whose one section holds `beta` six times.
const SHORT: &str = "---\ntitle: Short note\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n\
## One line\n\n\
beta beta beta beta beta beta. The short note says one thing, and the short \
note says it in one place, so a reader who wants that one thing finds it here \
at once and does not have to look at the rest of the record.\n";

/// A document with one chunk holding both `gamma` and `delta`.
const SINGLE: &str = "---\ntitle: One chunk\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n\
## Both terms\n\ngamma delta in one place, with enough words around them to \
make a section of their own. The pair sits together in this section and in no \
other, so the best chunk of this document holds both of them.\n";

/// A document with three sections, one query term each.
const SPREAD: &str = "---\ntitle: Three sections\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n\
## First\n\nThe first section names epsilon and nothing else from the query.\n\n\
## Second\n\nThe second section names zeta and nothing else from the query.\n\n\
## Third\n\nThe third section names eta and nothing else from the query.\n";

/// A document with one matching section and one section that matches nothing.
fn half_document() -> String {
    let mut text = String::from(
        "---\ntitle: Two sections\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n\
## Bearing\n\ntheta appears here, once, in a section of its own.\n\n## Other\n\n",
    );
    text.push_str(FILLER);
    text.push_str("\n\n");
    text.push_str(FILLER);
    text.push('\n');
    text
}

/// Writes the corpus and returns its temporary root.
fn corpus() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir for the explain corpus");
    fs::write(
        dir.path().join("janus.toml"),
        // The filter is off: this file explains the scorer over every
        // retrieved document, not which documents the filter keeps.
        "index_dir = \".janus\"\ncorpus_id = \"explain\"\n\n\
         [search]\nrequire_terms = \"off\"\n",
    )
    .expect("write the corpus config");
    write_document(dir.path(), "notes/long.md", &long_document());
    write_document(dir.path(), "notes/short.md", SHORT);
    write_document(dir.path(), "notes/single.md", SINGLE);
    write_document(dir.path(), "notes/spread.md", SPREAD);
    write_document(dir.path(), "notes/half.md", &half_document());
    dir
}

/// One `search --explain` run, parsed.
fn explain(root: &Path, query: &str) -> Value {
    let text = run_ok(
        root,
        &[
            "search",
            query,
            "--intent",
            "history",
            "--limit",
            "10",
            "--no-embeddings",
            "--explain",
            "--json",
        ],
    );
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("stdout is not JSON ({err}):\n{text}"))
}

/// The one row whose `rel_path` is `rel_path`.
fn row<'a>(report: &'a Value, rel_path: &str) -> &'a Value {
    report["results"]
        .as_array()
        .expect("results array")
        .iter()
        .find(|hit| hit["rel_path"] == rel_path)
        .unwrap_or_else(|| panic!("no row for {rel_path}: {report}"))
}

/// The `explain` object of one row.
fn explain_of<'a>(report: &'a Value, rel_path: &str) -> &'a Value {
    let row = row(report, rel_path);
    row.get("explain")
        .unwrap_or_else(|| panic!("no explain object on {rel_path}: {row}"))
}

// ─────────────────────────────── case 1.1 ──────────────────────────────────

#[test]
fn case_1_1_one_chunk_reports_one_top_score() {
    let dir = corpus();
    let report = explain(dir.path(), "gamma delta");
    let explain = explain_of(&report, "notes/single.md");

    assert_eq!(
        explain["top"].as_array().map(Vec::len),
        Some(1),
        "one chunk, one top score: {explain}"
    );
    assert_eq!(
        explain["coordination"],
        serde_json::json!(2),
        "the chunk holds both terms: {explain}"
    );
    assert_eq!(explain["total"], serde_json::json!(2), "{explain}");
    assert_eq!(
        explain["chunks_matching"],
        serde_json::json!(1),
        "{explain}"
    );
    // The best chunk of a one-chunk document is the returned chunk itself.
    let relevance = row(&report, "notes/single.md")["scores"]["relevance"].clone();
    assert_eq!(explain["top"][0], relevance, "{explain}");
}

// ─────────────────────────────── case 1.2 ──────────────────────────────────

#[test]
fn case_1_2_terms_in_three_chunks_give_full_coordination() {
    let dir = corpus();
    let report = explain(dir.path(), "epsilon zeta eta");
    let explain = explain_of(&report, "notes/spread.md");

    assert_eq!(
        explain["coordination"],
        serde_json::json!(3),
        "three sections, one term each: {explain}"
    );
    assert_eq!(explain["total"], serde_json::json!(3), "{explain}");
    assert_eq!(
        explain["chunks_matching"],
        serde_json::json!(3),
        "{explain}"
    );
    // `top[0]` is the argmax chunk's score, the value the row reports.
    let relevance = row(&report, "notes/spread.md")["scores"]["relevance"].clone();
    assert_eq!(explain["top"][0], relevance, "{explain}");
    let top = explain["top"].as_array().expect("top array");
    assert_eq!(top.len(), 3, "three chunks scored: {explain}");
    assert!(
        top.windows(2)
            .all(|pair| pair[0].as_f64() >= pair[1].as_f64()),
        "top is highest first: {explain}"
    );
}

// ─────────────────────────────── case 1.4 ──────────────────────────────────

#[test]
fn case_1_4_only_chunks_above_zero_relevance_match() {
    let dir = corpus();
    let report = explain(dir.path(), "theta");
    let explain = explain_of(&report, "notes/half.md");

    let chunks = explain["chunks"].as_u64().expect("chunks");
    assert_eq!(chunks, 2, "two sections: {explain}");
    assert_eq!(
        explain["chunks_matching"],
        serde_json::json!(1),
        "the second section holds no query term: {explain}"
    );
    assert_eq!(explain["coordination"], serde_json::json!(1), "{explain}");
}

// ─────────────────────────────── case 1.6 ──────────────────────────────────

#[test]
fn case_1_6_the_short_dense_document_ranks_first_under_max() {
    let dir = corpus();
    let report = explain(dir.path(), "alpha beta");

    let paths: Vec<&str> = report["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter_map(|hit| hit["rel_path"].as_str())
        .collect();
    assert_eq!(
        paths.first(),
        Some(&"notes/short.md"),
        "the short dense document wins the argmax: {paths:?}"
    );

    // The failure under test: the long document carries both terms and loses.
    let long = explain_of(&report, "notes/long.md");
    assert_eq!(long["coordination"], serde_json::json!(2), "{long}");
    assert_eq!(long["total"], serde_json::json!(2), "{long}");
    assert!(
        long["chunks_matching"].as_u64().unwrap_or_default() > 1,
        "the long document matches in many chunks: {long}"
    );

    // The short document carries one of the two terms, and says so.
    let short = explain_of(&report, "notes/short.md");
    assert_eq!(short["coordination"], serde_json::json!(1), "{short}");
    assert_eq!(short["total"], serde_json::json!(2), "{short}");
    assert_eq!(
        short["chunks_matching"],
        serde_json::json!(1),
        "one dense chunk: {short}"
    );

    // Both best chunks hold one term; the short one wins on term frequency.
    let long_top = long["top"][0].as_f64().expect("long top");
    let short_top = short["top"][0].as_f64().expect("short top");
    assert!(
        short_top > long_top,
        "short {short_top} should beat long {long_top}"
    );
}

// ─────────────────────────────── case 1.3 ──────────────────────────────────

#[test]
fn case_1_3_no_flag_means_no_explain_object() {
    let dir = corpus();
    let text = run_ok(
        dir.path(),
        &[
            "search",
            "alpha beta",
            "--intent",
            "history",
            "--no-embeddings",
            "--json",
        ],
    );
    let report: Value = serde_json::from_str(&text).expect("stdout is JSON");
    for hit in report["results"].as_array().expect("results") {
        assert!(
            hit.get("explain").is_none(),
            "no flag, no explain object: {hit}"
        );
    }
}

// ─────────────────────────────── the MCP tool ──────────────────────────────

#[test]
fn the_mcp_search_tool_reports_the_same_object() {
    let dir = corpus();
    let script = format!(
        "{}{}\n",
        common::mcp_opening(),
        common::mcp_call(
            2,
            "search",
            serde_json::json!({
                "query": "gamma delta",
                "intent": "history",
                "explain": true,
            }),
        )
    );
    let answers = common::mcp(dir.path(), false, &script).answers;
    let envelope = common::mcp_envelope(&answers[1]);
    assert_eq!(envelope["ok"], serde_json::json!(true), "{envelope}");
    let explain = &envelope["results"][0]["explain"];
    assert_eq!(explain["coordination"], serde_json::json!(2), "{envelope}");
    assert_eq!(
        explain["chunks_matching"],
        serde_json::json!(1),
        "{envelope}"
    );
}
