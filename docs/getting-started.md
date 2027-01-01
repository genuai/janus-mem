# Get started

janus-mem indexes a folder of Markdown and answers questions about it. This
page takes you from zero to a working index and a connected agent. The design
reasoning lives in [philosophy.md](philosophy.md), and what a command does at
runtime lives in [runtime.md](runtime.md).

## Install

**One: download a release tarball.** Every version tag ships a binary for four
targets, with a `SHA256SUMS` file beside them:

| target | runs on |
|---|---|
| `aarch64-apple-darwin` | Mac with Apple silicon |
| `x86_64-apple-darwin` | Mac with Intel |
| `x86_64-unknown-linux-gnu` | Linux on x86-64 |
| `x86_64-pc-windows-msvc` | Windows on x86-64 |

Unpack, put `janus` on your `PATH`, and you are done. The release build is
lexical: it searches without a model, which is enough for a first run.

**Two: build from source, the product build.** From a clone of this
repository:

```bash
scripts/install.sh                 # release, locked, embeddings on, then verified
```

The script builds with the `embeddings` feature and fails unless the installed
binary reports `embeddings.available: true`. Point `JANUS_MODEL_DIR` at a
local `all-MiniLM-L6-v2` ONNX export; janus never downloads a model. One
caveat to know once: `cargo install --path .` alone builds the lexical
feature set, and on a path `scripts/install.sh` owns, `search` refuses with
`binary_replaced` and names the cure. That refusal is deliberate: a graded
number from a lexical build is not a number about the product.

**Three: install a published version.**

```bash
cargo install janus-mem --version X.Y.Z --features embeddings
```

## Try it on a copy

```bash
janus --vault ~/notes-copy init
janus --vault ~/notes-copy index
janus --vault ~/notes-copy search "cache strategy"
```

`init` writes `janus.toml` and `.janus/` into the folder, and both are safe to
delete. Point `--vault` at a copy first if you would rather not touch your
notes at all.

## See what your vault can answer

```bash
janus --vault ~/notes scan --json | jq '[.docs[] | select(.date)] | length'
janus --vault ~/notes doctor
```

`scan` reports what the corpus holds, and the `jq` counts the documents that
carry a date. `doctor` aggregates every visible problem into one report:
broken links, cycles, and empty date windows. A vault with no dates still
searches well, and undated documents hold at every date; it just cannot say
much when you ask for a specific day.

## The four keys worth writing

```yaml
---
title: Move the cache to Redis
date: 2025-03-01
type: decision
status: active
supersedes: decisions/2024-11-02-postgres-cache.md
---
```

- `date` turns on decay, valid-time windows and `--as-of`.
- `type` and `status` set authority: a decision outranks a journal.
- `supersedes` builds the chain `lineage` renders, oldest to newest.

These are conventions janus understands, and your `janus.toml` can weigh them
for your own folder names and types.

## Hand off work to the next agent

A handoff is an ordinary document. It is not a command, and the engine has
no special verb for it. The next agent finds it with `search` and reads it
with `read_document`.

Write one when you stop mid-task. Set `date` to today and `status: active`.
Use `type: handoff` and add the `handoff` tag, so it is findable even in a
corpus that has no handoff config.

```yaml
---
title: Handoff: continue the Redis migration
date: 2026-12-24
type: handoff
status: active
tags: [handoff]
work_item: specs/redis-migration.md
supersedes: handoffs/2026-12-23-redis.md
---
```

Omit `supersedes` on the first handoff for a task. Name the previous
handoff path on every later one. The next handoff supersedes the previous
one, so a `current` search returns only the live handoff. The engine derives
the old document's effective status from the link; it does not rewrite the
old file unless you use `supersede_document`.

`work_item` is required. Point it at the document, path, or declared `id`
the handoff is about. A handoff that only says "continue the migration"
is useless. The body must name the state you left and the next step.

### Handoff decay

A handoff is short-lived, so it decays faster than a note. Register it as
a first-class type in your `janus.toml`:

```toml
[authority]
handoff = 0.95

[decay.by_type]
handoff = 30
```

The half-life is 30 days. The authority matches `note`, so a handoff never
outranks a decision or a finding. Do not make it an alias for `note`:
aliases resolve to the canonical type before authority and decay are read,
so `[decay.by_type] handoff = 30` under an alias is ignored and the
handoff would decay at the note rate.

Without this config a handoff still works. It keeps the unknown-type
fallback: authority 1.00 and the global half-life. Add the two lines to get
the 30-day decay.

Find a live handoff with `search --tags handoff` or `search --type handoff`.
Walk the chain of handoffs for one task with `lineage`.

## Connect an agent

janus speaks the Model Context Protocol on stdio. The server offers five read
tools: `search`, `get_lineage`, `get_authoritative_facts`, `read_document`
and `janus_status`, and the four write tools when you start it with
`--allow-write`:

```json
{ "mcpServers": { "janus-mem": {
    "command": "/path/to/janus",
    "args": ["mcp", "--vault", "/path/to/vault"] } } }
```

[mcp-clients.md](mcp-clients.md) shows where the block goes in Claude Desktop,
Claude Code, Codex, Cursor, Hermes and OpenCode, and gives a first-turn recipe
for using the tools.
