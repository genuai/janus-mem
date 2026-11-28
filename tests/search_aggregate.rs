//! Cases 2.1 to 2.7 of the R2 plan §3.2: how a document's chunks combine.
//!
//! The corpus is written here, from literal text, so a reviewer can read the
//! ranking without a private corpus. Every query runs `--intent history`, so no
//! score depends on the clock, and `--no-embeddings`, so no model is needed.
//!
//! `notes/long.md` and `notes/short.md` are case 1.6's pair, repeated from
//! `tests/search_explain.rs`: the long document holds both query terms in
//! separate chunks, the short one holds a single term densely. Under `max` the
//! short document ranks first, which is the failure `max_plus_top` must move.
//!
//! Every corpus here writes its own `[scoring]` table, because the mode is the
//! variable under test.

mod common;

use common::{run_ok, write_document};
use janus_mem::score::AGGREGATE_CEILING;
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

/// Case 1.6's pair, with `[scoring] aggregate` set to `mode`.
fn pair(mode: &str) -> tempfile::TempDir {
    pair_with(mode, "")
}

/// Case 1.6's pair, with `mode` and extra `[scoring]` keys.
fn pair_with(mode: &str, extra: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir for the aggregate corpus");
    fs::write(
        dir.path().join("janus.toml"),
        format!(
            // The filter is off here: this file measures the aggregate factor
            // over every retrieved document, and the shipped default would hide
            // the row the case is about (2026-11-23).
            "index_dir = \".janus\"\ncorpus_id = \"aggregate\"\n\
             [search]\nrequire_terms = \"off\"\n\
             [scoring]\naggregate = \"{mode}\"\n{extra}"
        ),
    )
    .expect("write the corpus config");
    write_document(dir.path(), "notes/long.md", &long_document());
    write_document(dir.path(), "notes/short.md", SHORT);
    dir
}

/// Two documents whose best chunks score almost the same.
///
/// `breadth.md` carries `alpha` and `beta` in three chunks; `dense.md` says
/// `beta` twice in one. Under `max` the denser chunk wins; the gap is small
/// enough for a breadth factor to close it.
fn reachable(mode: &str, extra: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir for the reachable corpus");
    fs::write(
        dir.path().join("janus.toml"),
        format!(
            // The filter is off here for the same reason: the case needs both
            // documents returned so the aggregate can reorder them.
            "index_dir = \".janus\"\ncorpus_id = \"reachable\"\n\
             [search]\nrequire_terms = \"off\"\n\
             [scoring]\naggregate = \"{mode}\"\n{extra}"
        ),
    )
    .expect("write the corpus config");

    let mut breadth =
        String::from("---\ntitle: Breadth\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n");
    for (section, term) in [(1, "alpha"), (2, "beta"), (3, "alpha")] {
        breadth.push_str(&format!(
            "## Shift {section}\n\n{FILLER} {term}.\n\n{FILLER}\n\n"
        ));
    }
    let dense = format!(
        "---\ntitle: Dense\ntype: note\nstatus: active\ndate: 2024-01-01\n---\n\n\
         ## Shift 1\n\n{FILLER} beta beta.\n\n{FILLER}\n"
    );
    write_document(dir.path(), "notes/breadth.md", &breadth);
    write_document(dir.path(), "notes/dense.md", &dense);
    dir
}

/// One `search --json` run, parsed.
fn search(root: &Path, query: &str) -> Value {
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

/// The 1-based rank of `rel_path` in the report.
fn rank(report: &Value, rel_path: &str) -> usize {
    report["results"]
        .as_array()
        .expect("results array")
        .iter()
        .position(|hit| hit["rel_path"] == rel_path)
        .map(|index| index + 1)
        .unwrap_or_else(|| panic!("no row for {rel_path}: {report}"))
}

/// The aggregate factor a row reports. Neutral means the key is absent.
fn factor(report: &Value, rel_path: &str) -> f64 {
    row(report, rel_path)["scores"]
        .get("aggregate")
        .and_then(Value::as_f64)
        .unwrap_or(1.0)
}

/// A row's `scores.final`.
fn final_of(report: &Value, rel_path: &str) -> f64 {
    row(report, rel_path)["scores"]["final"]
        .as_f64()
        .expect("a final score")
}

// ─────────────────────────────── case 2.1 ──────────────────────────────────

#[test]
fn case_2_1_max_reports_no_factor_and_the_same_order() {
    let dir = pair("max");
    let report = search(dir.path(), "alpha beta");
    for hit in report["results"].as_array().expect("results") {
        assert!(
            hit["scores"].get("aggregate").is_none(),
            "a neutral factor is omitted: {hit}"
        );
    }
    assert_eq!(rank(&report, "notes/short.md"), 1, "{report}");
}

// ─────────────────────────────── case 2.4 ──────────────────────────────────

#[test]
fn case_2_4_the_breakdown_still_multiplies_to_the_final_score() {
    let dir = pair("coverage");
    let report = search(dir.path(), "alpha");
    let scores = &row(&report, "notes/long.md")["scores"];
    let term = |name: &str| scores[name].as_f64().expect("a factor");

    let final_score = term("final");
    let factor = term("aggregate");
    assert!(factor > 1.0, "the row carries a factor: {scores}");
    assert!(
        row(&report, "notes/long.md").get("explain").is_none(),
        "only --explain reports the evidence: {report}"
    );

    // M6b-32's identity, with one more factor.
    let product = term("relevance")
        * term("authority")
        * term("decay")
        * scores.get("corpus").and_then(Value::as_f64).unwrap_or(1.0)
        * factor;
    let delta = (product - final_score).abs() / final_score.abs().max(1e-12);
    assert!(
        delta < 1e-12,
        "relevance * authority * decay * corpus * aggregate should be {product}, \
         not {final_score}: {scores}"
    );
}

// ─────────────────────────────── case 2.6 ──────────────────────────────────

#[test]
fn case_2_6_an_unknown_mode_warns_and_falls_back_to_max() {
    let dir = pair("median");
    let output = common::run(
        dir.path(),
        &["search", "alpha beta", "--intent", "history", "--json"],
    );
    assert!(output.status.success(), "the search still answers");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("scoring.aggregate"),
        "the warning names the key: {stderr}"
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    assert_eq!(
        rank(&report, "notes/short.md"),
        1,
        "the fallback is max: {report}"
    );
    for hit in report["results"].as_array().expect("results") {
        assert!(
            hit["scores"].get("aggregate").is_none(),
            "max reports no factor: {hit}"
        );
    }
}

// ─────────────────────────────── case 2.7 ──────────────────────────────────

/// The plan's prediction, measured on case 1.6's pair.
///
/// The plan says `max_plus_top` puts the long document first. It does not: the
/// short document's best chunk carries a third more relevance, and the ceiling
/// of 1.25 cannot close that gap at any weight. The test pins the measurement
/// and the arithmetic that makes it out of reach.
#[test]
fn case_2_7_the_plan_s_pair_is_out_of_the_factor_s_reach() {
    let max = search(pair("max").path(), "alpha beta");
    let top = search(pair("max_plus_top").path(), "alpha beta");

    assert_eq!(
        rank(&max, "notes/short.md"),
        1,
        "under max the short document wins: {max}"
    );
    assert_eq!(
        rank(&top, "notes/short.md"),
        1,
        "and it still wins under max_plus_top: {top}"
    );
    // Three equal best chunks earn exactly `1 + top_weight`.
    assert!(
        (factor(&top, "notes/long.md") - 1.10).abs() < 1e-12,
        "a third of a relative point per 0.10: {top}"
    );
    assert_eq!(
        factor(&top, "notes/short.md"),
        1.0,
        "one chunk has nothing to add: {top}"
    );
    // Even at the ceiling the long document cannot pass the short one: its
    // factorless score times 1.25 stays below the short document's.
    let short_final = final_of(&top, "notes/short.md");
    let long_final = final_of(&top, "notes/long.md");
    let long_base = long_final / factor(&top, "notes/long.md");
    assert!(
        long_base * AGGREGATE_CEILING < short_final,
        "no weight can lift {long_base} past {short_final}: {top}"
    );
}

/// Case 2.7's other half: `coverage` measured on the same pair.
///
/// It separates 2 of 2 terms from 1 of 2, a 7.5% lift at the default weight,
/// and the gap is wider than that. The test asserts both factors and the order
/// they leave.
#[test]
fn case_2_7_coverage_does_not_flip_the_plan_s_pair_either() {
    let report = search(pair("coverage").path(), "alpha beta");

    assert!(
        (factor(&report, "notes/long.md") - 1.15).abs() < 1e-12,
        "2 of 2 terms is a 15% lift: {report}"
    );
    assert!(
        (factor(&report, "notes/short.md") - 1.075).abs() < 1e-12,
        "1 of 2 terms is a 7.5% lift: {report}"
    );
    assert_eq!(rank(&report, "notes/short.md"), 1, "{report}");
}

/// The factor moves a pair whose gap it can close.
///
/// `dense.md` leads under `max` and still leads under `max_plus_top` at the
/// default weight, so the pair runs at 0.25, the largest weight the calibration
/// grid allows. There the breadth document passes it.
#[test]
fn case_2_7_max_plus_top_lifts_a_breadth_document_over_a_close_one() {
    let max_dir = reachable("max", "");
    let top_dir = reachable("max_plus_top", "top_weight = 0.25\n");
    let max = search(max_dir.path(), "alpha beta");
    let top = search(top_dir.path(), "alpha beta");

    assert_eq!(rank(&max, "notes/dense.md"), 1, "{max}");
    assert_eq!(
        rank(&top, "notes/breadth.md"),
        1,
        "breadth passes a close leader: {top}"
    );
    assert!(
        factor(&top, "notes/breadth.md") > factor(&top, "notes/dense.md"),
        "three matching chunks against one: {top}"
    );
}
