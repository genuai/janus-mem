# The eval harness

`scripts/judge.sh` measures a corpus in one shared format. `dump` writes the top three documents for
each question. `count` adds up a reader's grades. Every number behind R3 came from this script, so a
reader can re-run it instead of trusting a number recorded in a thread.

The harness measures. **It never decides whether a document answers a question.** That judgment stays
with a reader, because no script can make it.

## What you need

- `bash`
- `jq` for JSON. Install it with `brew install jq`, or `apt-get install jq`.
- a `janus` binary. Pass `--janus PATH`, or let the script use `target/debug/janus`, then `janus` on
  `PATH`.

## `dump`

```
scripts/judge.sh dump --vault <corpus> --questions <file.jsonl> --out <dir>
                      [--janus <binary>] [--no-index]
```

The script indexes the corpus once with `janus index`, then runs one `janus search` per question and
keeps the top three. `--no-index` skips the index call when the corpus is already indexed.

It writes one bundle per question, `<out>/<qid>.json`:

```json
{
 "qid": "F1",
 "question": "cache invalidation notes",
 "docs": [
  {"rank": 1, "path": "notes/cache.md"},
  {"rank": 2, "path": "notes/lunch.md"},
  {"rank": 3, "path": "notes/retention.md"}
 ]
}
```

A bundle carries no system name, no score, no absolute path and no timing. `path` is relative to the
corpus root, and `rank` is the order the engine returned. The bundle matches the comparison store, so
a later run can be compared with an earlier one without translation.

### The question file

One JSON object per line:

```json
{"qid": "F1", "question": "cache invalidation notes", "intent": "current"}
```

- `qid` names the bundle file. It must match `[A-Za-z0-9._-]+`.
- `question` is the text sent to `janus search`.
- `intent` is optional and defaults to `current`.

A missing file, an empty file, a blank line, or a line without `qid` or `question` is an error with
its line number. The run never continues with an empty result.

### The guard

The question file and the `--out` directory must live **outside this repository**. The script resolves
both paths through symlinks and refuses one that lands in the tree, exits 2, and names both the
resolved path and the repository root.

Two reasons. A private question must never become committable by accident, and a bundle carries the
question text, so an output directory in the tree is the same leak. This is why the committed fixture
question file is copied to a temporary directory before a run.

## `count`

```
scripts/judge.sh count <grade.jsonl>... [--json]
```

A grade file is JSONL, one object per line:

```json
{"qid": "F1", "letter": "a", "answer_rank": 1, "path": "notes/cache.md", "note": ""}
```

- Grade **A** means `answer_rank` is 1.
- Grade **B** means 2 or 3.
- Anything else is **C**, including `0`, `null` and an absent key.

`letter` is the reader's name. It is informational and does not change a count.

The output names each set with its denominator. One file is one set, so the canaries stay separate
from the 22 questions:

```
grades.jsonl: top-1 1/3, top-3 2/3
```

When you pass more than one file, one combined line follows:

```
grades-a.jsonl: top-1 1/3, top-3 2/3
grades-b.jsonl: top-1 2/3, top-3 3/3
combined: top-1 3/6, top-3 5/6
```

`--json` prints one object with the same numbers:

```json
{
  "files": [
    {"file": "grades-a.jsonl", "top1": 1, "top3": 2, "total": 3}
  ]
}
```

The `combined` key appears only when more than one file is given. A malformed line, or a file with no
usable lines, exits 2 and names the line.

## A worked example

The fixture corpus has four notes and three questions. The fixture question file is inside the
repository, so copy it out first. The guard must refuse the committed copy.

```bash
demo=$(mktemp -d)
cp tests/fixtures/judge/questions.jsonl "$demo/"
scripts/judge.sh dump --vault tests/fixtures/judge/vault \
  --questions "$demo/questions.jsonl" --out "$demo/bundles"
```

That writes `$demo/bundles/F1.json`, `F2.json` and `F3.json`, each with three ranked paths. `F1.json`
holds the bundle shown above, with `notes/cache.md` at rank 1. `F2` puts `notes/postgres.md` at rank
1, and `F3` puts `notes/retention.md` at rank 1.

Now grade the three questions and count the grades:

```bash
cat > "$demo/grades.jsonl" <<'EOF'
{"qid": "F1", "letter": "a", "answer_rank": 1, "path": "notes/cache.md", "note": ""}
{"qid": "F2", "letter": "a", "answer_rank": 2, "path": "notes/postgres.md", "note": "rank 1 was the lunch note"}
{"qid": "F3", "letter": "a", "answer_rank": 0, "path": "notes/retention.md", "note": ""}
EOF
scripts/judge.sh count "$demo/grades.jsonl"
```

The last line prints:

```
<demo>/grades.jsonl: top-1 1/3, top-3 2/3
```

`<demo>` is the path printed by `mktemp -d`. Grade A gives one top-1, grade B gives a second top-3,
and grade C gives neither.

## Turn the repository packet into questions

`tests/eval/repo-ten.jsonl` uses the older packet shape, with `query`, `intent` and `expect`. One
`jq` line converts it to the canonical question format, with a stable id per line:

```bash
jq -c '{qid: ("R" + (input_line_number|tostring)), question: .query, intent: .intent}' \
  tests/eval/repo-ten.jsonl > "$demo/repo-ten.jsonl"
```

Write that file outside the tree and pass it to `dump`. The `expect` field is not part of a question
file: the expected document is what a reader grades, not what the harness reads.
