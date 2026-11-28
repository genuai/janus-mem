# janus-mem: local memory and time-aware search for AI agents

[![version](https://img.shields.io/github/v/tag/genuai/janus-mem?label=version)](https://github.com/genuai/janus-mem/releases)
[![license](https://img.shields.io/github/license/genuai/janus-mem)](LICENSE)
[![docs](https://img.shields.io/badge/docs-getting%20started-blue)](docs/getting-started.md)

One binary. No server to run. No network call at runtime.

## Why this exists

Your notes and decisions live in Markdown. Over time two files disagree, and nothing tells you
which one still holds. An agent reads the older one and quotes it back to you.

janus-mem is a local memory engine for that folder. One Rust binary indexes your Markdown and
answers with the document that is still true today, or the one that was true on a date you name.
Every answer names the document it came from, so an agent can cite it.
Your files stay in git, and nothing leaves your machine.

[![Tired of your agent remembering old decisions?](docs/assets/intro-poster.jpg)](https://drive.google.com/file/d/1RzTgqKBPhW68hCRf8zsvfEgBWuekG-t-/view)

## Who it is for

- You keep decisions, specs and ADRs in Markdown, and which one is current matters.
- You run coding agents against those notes and want answers that cite the document
  that still holds.
- You want point-in-time answers: what we believed in June, and what replaced it.
- You want it local: git is the storage, and your machine is the runtime.

> [janus-intro.mp4](https://drive.google.com/file/d/1RzTgqKBPhW68hCRf8zsvfEgBWuekG-t-/view) A 38-second intro: the problem, the answer, the local promise.

## The supersession, in two notes

The launch story from the video, run for real. A vault holds two notes: the old plan is
retired, the newer note supersedes it.

```markdown
old-launch.md
---
title: Launch plan
date: 2026-11-01
type: plan
status: superseded
superseded_by: new-launch.md
---
We launch the product on Tuesday. The marketing page, the pricing page and the onboarding tour
are all built for a Tuesday launch.
```

```markdown
new-launch.md
---
title: Launch moved to Friday
date: 2026-11-20
type: decision
status: active
supersedes: old-launch.md
---
We moved the product launch to Friday. The Tuesday plan is retired; everything downstream
(announce, onboarding, support hours) now follows the Friday date.
```

Ask for the current launch date:

```console
$ janus search "when do we launch"
corpus:  /notes/vault
query:   "when do we launch"  intent = current  limit = 10

score   authority  status  date        path
1.6509  1.50       active  2026-11-20  new-launch.md

1 result(s)
note: 1 document(s) hidden by the status gate; use --intent history or --include-superseded
```

One result: the current note, with its date. The retired note stays out of the answer;
`--intent history` brings it back on request. The corpus path is wherever you created the
vault.

The same loop, end to end:

```mermaid
%% One loop, left to right. Reading the source:
%%   vault:  Markdown files; frontmatter carries the date, the status
%%           and the supersedes edge
%%   index:  BM25 over stemmed tokens, optional local vectors, and the
%%           status gate that keeps a retired document out of the answer
%%   query:  the as-of gate picks the documents whose window holds the
%%           date; the hybrid score blends lexical and semantic halves
%%   answer: every hit names its path, and lineage renders the chain
flowchart LR
    A["vault: Markdown with<br/>dates and supersedes edges"]
    B["index: lexical,<br/>vectors, status gate"]
    C["query: as-of gate,<br/>hybrid score"]
    D["answer: citation,<br/>lineage on demand"]
    A --> B --> C --> D
    D -.->|a write, etag first| A
```

## Do you have this problem?

- You search for a decision and find three versions. You do not know which one won.
- An agent quotes a plan you dropped last year.
- You cannot answer "what did we believe in June?" without reading everything.
- Your notes are longer than your memory of them.

If two or more are true, the missing piece is time. Your vault records what you wrote, but
nothing records what replaced what.

## What it does

| You ask | It answers |
|---|---|
| What is true now? | the current document, with the replaced ones kept out |
| What was true on a date? | the document whose valid-time window holds that date |
| Which decision replaced this one? | the whole chain, oldest to newest, and its ending state |
| What is wrong with my vault? | broken links, cycles, and empty date windows, as one list |

It reads the Markdown you already wrote, and the whole install is one binary and one folder.
It ranks by authority as well as similarity. A decision outranks a journal musing on the same
topic. A document that was superseded is gated out of current answers, and its successor takes
its place.

## What is in the box

| piece | what it is |
|---|---|
| `janus` | one binary: 20 CLI commands, plus `mcp` and `rpc` servers on stdio |
| `.janus/` | the rebuildable index cache; the vault stays the source of truth |
| `doctor`, `scan` | health reports: broken links, cycles, empty date windows, skipped files |
| `scripts/` | the install, eval and judge harnesses behind the measured numbers |
| `docs/` | four reader pages: getting started, philosophy, architecture, runtime |

## Proof, measured

| test | result |
|---|---|
| 22-question blind judge, two independent readers | 16 of 22 top-3 on the lexical build, 20 of 22 with local embeddings and the strict query. The two misses are facts no single document states. |
| 5 canary questions, the regression set | 5 of 5 on every configuration tested |
| a superseded document served as current, 12-question controlled run | 0 of 12 |
| the document that holds the answer in the top 30, same run | 3 of 12. That is the gap being fixed next |
| p50 query latency on a 2,725-document vault | 190 ms lexical, 308 ms with embeddings, fully offline |

The controlled run is the 2026-11-24 R4 experiment. Twelve current-decision questions, written
by the vault's owner. Each question went to a fresh agent with no memory of the vault, and its
only channel was janus. The same model answered the same twelve with no tools as the control.
It never stated the key fact, so every question really needed the vault.

The supersession gate held on all twelve. No agent read a document that had been retired.
The reach did not hold. Ten of the twelve contexts never reached the document that holds the
answer.
In the sharpest miss, a document that contains the question's own sentence verbatim ranked
72 of 500, behind documents that only share its common words. That miss is the layer the next
release works on, and the misses are printed with the hits.

The judge harness ships in the repository (`scripts/judge.sh`), and every number records its
method beside it.

## Five-minute quickstart

```bash
git clone https://github.com/genuai/janus-mem && cd janus-mem
cargo build --release
export J=./target/release/janus
$J --vault ~/notes init
$J --vault ~/notes index
$J --vault ~/notes search "cache strategy"
$J --vault ~/notes doctor
```

The default build has no model and needs no network. To try it without touching your notes,
copy the folder first and point `--vault` at the copy. For the install paths, the release
tarballs and the product build with embeddings, see
[docs/getting-started.md](docs/getting-started.md).

## Use it from an agent

janus speaks the Model Context Protocol on stdio. The server offers five read tools:
`search`, `get_lineage`, `get_authoritative_facts`, `read_document` and `janus_status`, and
four write tools when you start it with `--allow-write`.

For retrieval-augmented generation, janus is the retrieval half: the model brings the
reasoning, and janus brings the document that is still true, named by path. Register it once
in your controller:

```json
{ "mcpServers": { "janus-mem": {
    "command": "/Users/me/.cargo/bin/janus",
    "args": ["mcp", "--vault", "/Users/me/vault"] } } }
```

[docs/mcp-clients.md](docs/mcp-clients.md) shows where the block goes in Claude Desktop and
in Hermes. A write is the one operation that changes a file, and it needs the etag of a read
you made: a stale etag is refused, and the file keeps its bytes.

## How it works

Three frontmatter keys do most of the work:

```yaml
---
title: Move the cache to Redis
date: 2025-03-01
type: decision
status: active
supersedes: decisions/2024-11-02-postgres-cache.md
---
```

- `date` turns on decay, valid-time windows and `--as-of`. It can also come from a file name
  or the deepest folder name. A file's modification time is never a date. A document with no
  date and no declared window holds at every date, so it answers both current and historical
  questions.
- `type` and `status` set authority. A decision outranks a journal.
- `supersedes` builds the chain that `lineage` renders, oldest to newest.

- One Rust binary, with nothing to run beside it.
- Identity follows the document, not the path. A rename keeps its id, so a link still points
  at the right document.
- Reads fail open, and they keep the index fresh: a read that finds the corpus changed
  refreshes itself and says so on stderr.
- A workspace groups several corpora. The primary corpus answers by default, and an archived
  corpus answers only when you ask for it with `--corpus all`.
- The vault is the source of truth. `.janus/` is a cache you can delete at any time.

## Local and private

It runs on the machine your notes live on, and the default build makes no network call.
The index sits in `.janus/` beside your vault and rebuilds from it, so your notes never
leave the machine. Embeddings are opt-in: build with `--features embeddings` to point at a
local `all-MiniLM-L6-v2` model, and the tool searches lexically without one.

## What it does not do yet

- No deletes, no version bumps. A write changes a value. Removing a key, and bumping a
  document's `doc_version`, are not in this release.
- macOS and Linux. Windows builds, but is not tested.
- Speed is not the selling point. Expect about a third of a second per query on a few
  thousand documents. A resident process that answers in single-digit milliseconds is the
  M8 target.

## Building and testing

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo doc --no-deps
scripts/eval.sh
```

## Documentation

- [docs/getting-started.md](docs/getting-started.md): install, first index, first query,
  and connecting an agent.
- [docs/philosophy.md](docs/philosophy.md): why janus-mem is built this way.
- [docs/architecture.md](docs/architecture.md): the walk, the index, and the score, end to end.
- [docs/runtime.md](docs/runtime.md): what happens on a query, the index lifecycle, and freshness.
- [SPEC.md](SPEC.md): the domain model, temporal rules, scoring, interfaces and milestones.
- [docs/mcp-clients.md](docs/mcp-clients.md): connect Claude Desktop, Hermes or any MCP
  client, and what an agent can then do.
- [docs/m5-breakdown.md](docs/m5-breakdown.md): the temporal graph: identity, links,
  windows, and every decision behind them.
- [docs/](docs/): the phase plans and the decisions taken while building each milestone.

## License

MIT
