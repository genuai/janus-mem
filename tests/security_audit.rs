//! The four findings of the 2026-11-02 audit, kept closed (2026-11-22).
//!
//! Each test is the audit's own demonstration, turned into an assertion: a
//! symlink that reaches an excluded file, a temp sweep that deletes a file this
//! tool did not write, and a filename that writes to the terminal.
#![cfg(unix)]

mod common;

use std::fs;

use common::{index, run_ok, search_json, write_document};
use std::os::unix::fs::symlink;

/// A note that answers "secret", inside a directory the config excludes.
const SECRET: &str = "---\ntitle: Secret\ntype: note\ndate: 2024-01-01\n---\n\n\
                      the secret word is orchiddelta.\n";

fn vault_with_excluded_target() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"audit\"\n\n\
         [index]\nexclude = [\"private/**\"]\n",
    )
    .expect("write config");
    fs::create_dir_all(dir.path().join("private")).expect("create private");
    write_document(dir.path(), "private/secret.md", SECRET);
    write_document(
        dir.path(),
        "notes/open.md",
        "---\ntitle: Open\ntype: note\ndate: 2024-01-01\n---\n\nnothing secret here.\n",
    );
    dir
}

#[test]
fn a_symlink_whose_target_is_excluded_returns_nothing() {
    // Audit finding 2: the rules saw `alias.md`, never `private/secret.md`, so
    // an excluded file was indexed and returned under a second name.
    let dir = vault_with_excluded_target();
    symlink(
        dir.path().join("private/secret.md"),
        dir.path().join("alias.md"),
    )
    .expect("create the link");

    let report = search_json(dir.path(), &["orchiddelta", "--no-embeddings"]);
    let paths: Vec<&str> = report["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter_map(|hit| hit["rel_path"].as_str())
        .collect();
    assert!(
        paths.is_empty(),
        "an excluded target surfaced as {paths:?}: {report}"
    );
}

#[test]
fn a_symlink_inside_the_corpus_still_indexes_its_target() {
    // The rule above must not break the documented case: a link to a file the
    // corpus admits keeps that file searchable. One file, one identity (v2 §2):
    // the real name holds the slot and the link is a counted duplicate, so the
    // content is still reachable and only once.
    let dir = vault_with_excluded_target();
    symlink(
        dir.path().join("notes/open.md"),
        dir.path().join("alias.md"),
    )
    .expect("create the link");

    let report = search_json(dir.path(), &["nothing", "--no-embeddings"]);
    let paths: Vec<&str> = report["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter_map(|hit| hit["rel_path"].as_str())
        .collect();
    assert!(
        paths.contains(&"notes/open.md"),
        "the admitted target is missing: {paths:?}"
    );
    assert!(
        !paths.contains(&"alias.md"),
        "the link must not hold a second slot: {paths:?}"
    );
}

#[test]
fn a_rebuild_leaves_a_foreign_temp_file_alone() {
    // Audit finding 3: the sweep deleted every `.tmp*` file in `index_dir`, which
    // can point outside the vault, so an unrelated file went with a rebuild.
    let dir = vault_with_excluded_target();
    let index_dir = dir.path().join("cache");
    fs::create_dir_all(&index_dir).expect("create the cache");
    let foreign = index_dir.join(".tmp-important");
    fs::write(&foreign, b"not janus's file").expect("write the foreign file");
    // A name this tool does write is still swept.
    let ours = index_dir.join(".janus-tmpab12cd");
    fs::write(&ours, b"leftover").expect("write a leftover");
    fs::write(
        dir.path().join("janus.toml"),
        format!(
            "index_dir = \"{}\"\ncorpus_id = \"audit\"\n\n[index]\nexclude = [\"private/**\"]\n",
            index_dir.display()
        ),
    )
    .expect("rewrite config");

    index(dir.path());

    assert!(
        foreign.is_file(),
        "the sweep deleted a file it did not write"
    );
    assert!(!ours.exists(), "the tool's own leftover survived the sweep");
}

#[test]
fn a_filename_cannot_repaint_the_terminal() {
    // Audit finding 4: a control character in a path reached the table as itself.
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("janus.toml"),
        "index_dir = \".janus\"\ncorpus_id = \"audit\"\n",
    )
    .expect("write config");
    write_document(
        dir.path(),
        "notes/hidden\u{1b}[31mred.md",
        "---\ntitle: T\ntype: note\ndate: 2024-01-01\n---\n\norchiddelta only here.\n",
    );

    let out = run_ok(dir.path(), &["search", "orchiddelta", "--no-embeddings"]);
    assert!(
        !out.contains('\u{1b}'),
        "an escape sequence reached the terminal: {out:?}"
    );
    assert!(
        out.contains("\\u{1b}"),
        "the escape is not shown in a visible form: {out:?}"
    );
}
