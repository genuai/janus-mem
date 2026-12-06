//! `janus graph` and the `edges:` block (SPEC §8.9, the 2026-11-28 rulings).
//!
//! Every case writes its own corpus. No test reads the wall clock, and every
//! expected value is derived by hand from the documents the test writes.

mod common;

use std::fs;

use common::write_document;
use serde_json::{Value, json};

/// A corpus with one config line.
fn scratch(id: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        format!("index_dir = \".janus\"\ncorpus_id = \"{id}\"\n"),
    )
    .expect("write the config");
    dir
}

fn rows(report: &Value) -> Vec<(String, String, Option<String>)> {
    report["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .map(|row| {
            (
                row["rel"].as_str().expect("rel").to_owned(),
                row["direction"].as_str().expect("direction").to_owned(),
                row["path"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

#[test]
fn an_edges_block_is_read_in_both_directions() {
    let dir = scratch("graph-both");
    let root = dir.path();
    write_document(
        root,
        "decisions/one.md",
        "---\ntitle: One\ndate: 2026-11-01\n---\n\nfirst\n",
    );
    write_document(
        root,
        "journals/two.md",
        "---\ntitle: Two\ndate: 2026-11-05\nedges:\n  - rel: cites\n    to: decisions/one.md\n    since: 2026-11-02\n---\n\nsecond\n",
    );

    let out = common::json_ok(root, &["graph", "decisions/one.md", "--json"]);
    assert_eq!(
        rows(&out),
        vec![(
            "cites".to_owned(),
            "in".to_owned(),
            Some("journals/two.md".to_owned())
        )]
    );
    assert_eq!(out["edges"][0]["since"], json!("2026-11-02"));
    assert_eq!(out["edges"][0]["temporal"], json!(false));

    let back = common::json_ok(root, &["graph", "journals/two.md", "--json"]);
    assert_eq!(
        rows(&back),
        vec![(
            "cites".to_owned(),
            "out".to_owned(),
            Some("decisions/one.md".to_owned())
        )]
    );
}

#[test]
fn since_defaults_to_the_declaring_documents_date() {
    let dir = scratch("graph-since");
    let root = dir.path();
    write_document(
        root,
        "concepts/topic.md",
        "---\ntitle: Topic\nstatus: active\n---\n\nbody\n",
    );
    write_document(
        root,
        "journals/day.md",
        "---\ntitle: Day\ndate: 2026-10-18\nedges:\n  - rel: about\n    to: concepts/topic.md\n---\n\nbody\n",
    );

    let out = common::json_ok(root, &["graph", "concepts/topic.md", "--json"]);
    assert_eq!(out["edges"][0]["since"], json!("2026-10-18"));
}

#[test]
fn as_of_hides_an_edge_that_did_not_exist_yet() {
    let dir = scratch("graph-asof");
    let root = dir.path();
    write_document(
        root,
        "concepts/topic.md",
        "---\ntitle: Topic\nstatus: active\n---\n\nbody\n",
    );
    write_document(
        root,
        "journals/day.md",
        "---\ntitle: Day\ndate: 2026-11-01\nedges:\n  - rel: about\n    to: concepts/topic.md\n    since: 2026-11-01\n---\n\nbody\n",
    );

    let before = common::json_ok(
        root,
        &[
            "graph",
            "concepts/topic.md",
            "--as-of",
            "2026-10-31",
            "--json",
        ],
    );
    assert!(rows(&before).is_empty(), "{before}");
    let on = common::json_ok(
        root,
        &[
            "graph",
            "concepts/topic.md",
            "--as-of",
            "2026-11-01",
            "--json",
        ],
    );
    assert_eq!(rows(&on).len(), 1);
}

#[test]
fn the_rel_filter_keeps_one_verb() {
    let dir = scratch("graph-rel");
    let root = dir.path();
    write_document(root, "a/one.md", "---\ntitle: One\n---\n\nbody\n");
    write_document(root, "a/two.md", "---\ntitle: Two\n---\n\nbody\n");
    write_document(
        root,
        "journals/day.md",
        "---\ntitle: Day\ndate: 2026-11-01\nedges:\n  - rel: about\n    to: a/one.md\n  - rel: cites\n    to: a/two.md\n---\n\nbody\n",
    );

    let out = common::json_ok(
        root,
        &["graph", "journals/day.md", "--rel", "about", "--json"],
    );
    assert_eq!(
        rows(&out),
        vec![(
            "about".to_owned(),
            "out".to_owned(),
            Some("a/one.md".to_owned())
        )]
    );
}

#[test]
fn a_typo_verb_is_reported_by_doctor_and_keeps_its_name() {
    let dir = scratch("graph-typo");
    let root = dir.path();
    write_document(root, "a/one.md", "---\ntitle: One\n---\n\nbody\n");
    write_document(
        root,
        "journals/day.md",
        "---\ntitle: Day\ndate: 2026-11-01\nedges:\n  - rel: refnes\n    to: a/one.md\n---\n\nbody\n",
    );

    let report = common::json_ok(root, &["doctor", "--json"]);
    let found = report["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .find(|check| check["code"] == json!("unknown_relation"))
        .expect("unknown_relation");
    assert_eq!(found["path"], json!("journals/day.md"));
    assert_eq!(found["severity"], json!("warning"));

    // A refused row never fails a read: the command answers with zero edges.
    let out = common::json_ok(root, &["graph", "a/one.md", "--json"]);
    assert!(rows(&out).is_empty());
}

#[test]
fn supersession_is_reported_from_its_own_keys() {
    let dir = scratch("graph-supersede");
    let root = dir.path();
    write_document(
        root,
        "decisions/old.md",
        "---\ntitle: Old\ndate: 2026-10-01\ntype: decision\n---\n\nold\n",
    );
    write_document(
        root,
        "decisions/new.md",
        "---\ntitle: New\ndate: 2026-11-01\ntype: decision\nsupersedes: decisions/old.md\n---\n\nnew\n",
    );

    let out = common::json_ok(root, &["graph", "decisions/new.md", "--json"]);
    assert_eq!(
        rows(&out),
        vec![(
            "supersedes".to_owned(),
            "out".to_owned(),
            Some("decisions/old.md".to_owned())
        )]
    );
    assert_eq!(out["edges"][0]["since"], json!("2026-11-01"));
    assert_eq!(out["edges"][0]["temporal"], json!(true));
}
