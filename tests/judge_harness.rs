//! The harness as an assertion: run `scripts/judge.sh` over a fixture corpus and
//! pin what it writes, what it counts, and what it refuses (R3-0).
//!
//! The harness measures; it never judges. These tests cover what a script can
//! own: a bundle per question, the arithmetic from a hand-written grade file,
//! and the guard that keeps a question file and a bundle directory out of this
//! repository. The fixture question file is copied out of the tree on purpose:
//! the guard must refuse the committed copy.
#![cfg(unix)]
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
/// The script, relative to the crate root, which is where `cargo test` runs.
const SCRIPT: &str = "scripts/judge.sh";
const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/judge");
const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// One harness run: its exit code, its report and its diagnostics.
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run(args: &[&OsStr]) -> Run {
    let output = Command::new("bash")
        .arg(SCRIPT)
        .args(args)
        .env("RUST_LOG", "off")
        .output()
        .expect("run the judge script");
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).expect("stdout is UTF-8"),
        stderr: String::from_utf8(output.stderr).expect("stderr is UTF-8"),
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(FIXTURE).join(name)
}

fn dump_run(vault: &Path, questions: &Path, out: &Path) -> Run {
    run(&[
        OsStr::new("dump"),
        OsStr::new("--vault"),
        vault.as_os_str(),
        OsStr::new("--questions"),
        questions.as_os_str(),
        OsStr::new("--out"),
        out.as_os_str(),
        OsStr::new("--janus"),
        OsStr::new(env!("CARGO_BIN_EXE_janus")),
    ])
}

fn count_run(files: &[&Path], as_json: bool) -> Run {
    let mut args: Vec<&OsStr> = vec![OsStr::new("count")];
    args.extend(files.iter().map(|path| path.as_os_str()));
    if as_json {
        args.push(OsStr::new("--json"));
    }
    run(&args)
}

fn assert_refused(run: Run, needed: &[&str]) {
    assert_eq!(
        run.code,
        Some(2),
        "expected exit 2, stderr:\n{}",
        run.stderr
    );
    for needle in needed {
        assert!(
            run.stderr.contains(needle),
            "stderr has no `{needle}`:\n{}",
            run.stderr
        );
    }
}

/// Copies the fixture vault into a temporary directory, so a run writes its
/// index and its bundles outside the tree.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create the copy");
    for entry in fs::read_dir(from).expect("read the fixture") {
        let entry = entry.expect("a fixture entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("fixture entry type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy a fixture file");
        }
    }
}
#[test]
fn dump_writes_three_bundles_of_three_ranked_paths() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let vault = tmp.path().join("vault");
    copy_tree(&fixture("vault"), &vault);
    let questions = tmp.path().join("questions.jsonl");
    fs::copy(fixture("questions.jsonl"), &questions).expect("copy questions");
    let out = tmp.path().join("bundles");
    // The questions file and --out are outside the tree, so the guard accepts.
    let dump = dump_run(&vault, &questions, &out);
    assert_eq!(dump.code, Some(0), "dump failed:\n{}", dump.stderr);
    assert!(vault.join(".janus").is_dir(), "the corpus was not indexed");
    // Each answer document holds both of its query's specific terms, so its
    // rank 1 is not a tie. Every expected path is written down here.
    let expected = [
        ("F1", "cache invalidation notes", "notes/cache.md"),
        ("F2", "postgres migration notes", "notes/postgres.md"),
        ("F3", "retention policy notes", "notes/retention.md"),
    ];
    for (qid, question, answer) in expected {
        let bytes = fs::read(out.join(format!("{qid}.json"))).expect("a bundle per question");
        assert!(!bytes.ends_with(b"\n"), "{qid}: no trailing newline");
        assert!(
            bytes.starts_with(b"{\n \"qid\":"),
            "{qid}: one-space indent"
        );
        let value: Value = serde_json::from_slice(&bytes).expect("a bundle is JSON");
        assert_eq!(value["qid"], qid);
        assert_eq!(value["question"], question);
        let docs = value["docs"].as_array().expect("a docs array");
        assert_eq!(docs.len(), 3, "{qid}: the top three");
        for (index, doc) in docs.iter().enumerate() {
            assert_eq!(doc["rank"], json!(index + 1), "{qid}: ranked in order");
            let path = doc["path"].as_str().expect("a path");
            assert!(!path.starts_with('/'), "{qid}: path is vault-relative");
            assert!(doc.get("score").is_none(), "{qid}: no score");
        }
        assert_eq!(docs[0]["path"], answer, "{qid}: the answer is rank 1");
    }
}
#[test]
fn count_adds_up_a_hand_written_grade_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let a = tmp.path().join("a.jsonl");
    let b = tmp.path().join("b.jsonl");
    // Rank 1, 2, 3, 0, null and absent: A, B, B, C, C, C, so 1/6 and 3/6.
    fs::write(
        &a,
        r#"{"qid": "A1", "letter": "n", "answer_rank": 1, "path": "x", "note": ""}
{"qid": "A2", "letter": "n", "answer_rank": 2, "path": "x", "note": ""}
{"qid": "A3", "letter": "n", "answer_rank": 3, "path": "x", "note": ""}
{"qid": "A4", "letter": "n", "answer_rank": 0, "path": "x", "note": ""}
{"qid": "A5", "letter": "n", "answer_rank": null, "path": "x", "note": ""}
{"qid": "A6", "letter": "n", "path": "x", "note": ""}
"#,
    )
    .expect("write grade file a");
    // Rank 1, 1, 4: A, A, C, so 2/3 and 2/3.
    fs::write(
        &b,
        r#"{"qid": "B1", "letter": "m", "answer_rank": 1, "path": "y", "note": ""}
{"qid": "B2", "letter": "m", "answer_rank": 1, "path": "y", "note": ""}
{"qid": "B3", "letter": "m", "answer_rank": 4, "path": "y", "note": ""}
"#,
    )
    .expect("write grade file b");
    let single = count_run(&[&a], false);
    assert_eq!(single.code, Some(0), "stderr:\n{}", single.stderr);
    assert_eq!(
        single.stdout,
        format!("{}: top-1 1/6, top-3 3/6\n", a.display()),
        "one file is one set"
    );
    let both = count_run(&[&a, &b], false);
    assert_eq!(both.code, Some(0), "stderr:\n{}", both.stderr);
    assert_eq!(
        both.stdout,
        format!(
            "{}: top-1 1/6, top-3 3/6\n{}: top-1 2/3, top-3 2/3\n\
             combined: top-1 3/9, top-3 5/9\n",
            a.display(),
            b.display()
        )
    );
    let json = count_run(&[&a, &b], true);
    assert_eq!(json.code, Some(0), "stderr:\n{}", json.stderr);
    let value: Value = serde_json::from_str(&json.stdout).expect("one JSON object");
    assert_eq!(value["files"][0]["top1"], json!(1));
    assert_eq!(value["files"][0]["top3"], json!(3));
    assert_eq!(value["files"][0]["total"], json!(6));
    assert_eq!(value["files"][1]["top1"], json!(2));
    assert_eq!(value["combined"]["top1"], json!(3));
    assert_eq!(value["combined"]["top3"], json!(5));
    assert_eq!(value["combined"]["total"], json!(9));
    let one: Value = serde_json::from_str(&count_run(&[&a], true).stdout).expect("one object");
    assert!(
        one.get("combined").is_none(),
        "one file has no combined line"
    );
}
#[test]
fn guard_refuses_a_questions_file_under_docs() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let inside = Path::new(ROOT).join("docs/r3-breakdown.md");
    let out = tmp.path().join("bundles");
    let refused = dump_run(&fixture("vault"), &inside, &out);
    assert_refused(
        refused,
        &[&inside.display().to_string(), "inside this repository"],
    );
    assert!(!out.exists(), "a refused run writes nothing");
}
#[test]
fn guard_refuses_a_symlink_into_the_tree() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let target = fixture("questions.jsonl");
    let link = tmp.path().join("questions.jsonl");
    symlink(&target, &link).expect("make the symlink");
    let refused = dump_run(&fixture("vault"), &link, &tmp.path().join("bundles"));
    assert_refused(
        refused,
        &[&target.display().to_string(), "inside this repository"],
    );
}
#[test]
fn guard_refuses_an_out_directory_inside_the_tree() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let questions = tmp.path().join("questions.jsonl");
    fs::copy(fixture("questions.jsonl"), &questions).expect("copy questions");
    let inside = Path::new(ROOT).join("target/judge-guard-out");
    let refused = dump_run(&fixture("vault"), &questions, &inside);
    assert_refused(
        refused,
        &["--out resolves to", &inside.display().to_string()],
    );
    assert!(!inside.exists(), "a refused run creates no directory");
}
#[test]
fn dump_refuses_a_qid_that_could_write_outside_the_out_directory() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let questions = tmp.path().join("questions.jsonl");
    fs::write(
        &questions,
        "{\"qid\": \"../x\", \"question\": \"anything\"}\n",
    )
    .expect("write questions");
    let out = tmp.path().join("bundles");
    let refused = dump_run(&fixture("vault"), &questions, &out);
    assert_refused(refused, &["qid '../x' is not allowed"]);
    assert!(!out.exists(), "a refused run writes nothing");
}
#[test]
fn dump_reports_a_missing_empty_or_incomplete_question_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out = tmp.path().join("bundles");
    let vault = fixture("vault");
    let missing = tmp.path().join("missing.jsonl");
    assert_refused(
        dump_run(&vault, &missing, &out),
        &["questions file not found"],
    );
    let empty = tmp.path().join("empty.jsonl");
    fs::write(&empty, "").expect("write an empty file");
    assert_refused(dump_run(&vault, &empty, &out), &["line 1", "empty"]);
    let incomplete = tmp.path().join("incomplete.jsonl");
    fs::write(&incomplete, "{\"qid\": \"Q1\"}\n").expect("write an incomplete line");
    assert_refused(
        dump_run(&vault, &incomplete, &out),
        &["line 1", "non-empty qid and question"],
    );
    assert!(!out.exists(), "a refused run writes nothing");
}
#[test]
fn count_reports_a_malformed_line_and_an_empty_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let malformed = tmp.path().join("malformed.jsonl");
    fs::write(&malformed, "not json\n").expect("write a malformed line");
    assert_refused(
        count_run(&[&malformed], false),
        &["line 1", "not a grade object"],
    );

    let empty = tmp.path().join("empty.jsonl");
    fs::write(&empty, "").expect("write an empty file");
    assert_refused(
        count_run(&[&empty], false),
        &["line 1", "no usable grade lines"],
    );
}
