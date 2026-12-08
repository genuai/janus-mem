# How janus-mem behaves

This page is the runtime contract: what happens on a query, how the index
lives and stays fresh, and what a write is allowed to change. The data path
behind these steps is in [architecture.md](architecture.md).

## One query, step by step

1. Resolve the corpus: `--vault`, or the nearest ancestor holding
   `janus.toml` or `.janus/`.
2. Compare the index digest against a fresh walk of the corpus.
3. Refresh if they differ, and print one `refresh:` line to stderr. Reads
   rebuild a stale index by themselves; they never edit your Markdown.
4. Tokenize the query with the same tokenizer the index used.
5. Drop function words from the scoring set. A query of only function words
   keeps them all, and unseen content terms fall back to the whole question.
6. Score every chunk, group to documents, and apply the intent gate.
7. Return the top N documents, each at its best chunk.

Every report command takes `--json` and carries `"api": 1`. `--limit`
defaults to ten documents.

## The four intents

`--intent` selects how time and status gate the answer:

| intent | decay | statuses served | superseded |
|---|---|---|---|
| `current` (default) | on | `active`, `draft`, `unknown` | out |
| `history` | off | every declared status | in |
| `evolution` | off | every declared status, `draft` out | in |
| `exhaustive` | off | every status, including `unknown` | in |

A retired document never answers a current question. Its successor takes its
place, and `--include-superseded` is the one door back in.

## Asking for a date

`--as-of 2025-06-30` asks what was true then. The answer comes from
valid-time windows: a document with a declared window answers only inside it,
and an out-of-window document is filtered as part of the question. A document
with no date and no declared window holds at every date, so doctrine answers
historical questions too. The status gate decides visibility first; the
window decides the date.

An undated document's decay age follows `undated` in `janus.toml`: the median
age of the dated documents by default, or `"none"`, or a fixed
`undated_age_days`.

## The index lifecycle

`janus index` builds. Reads refresh a stale index by themselves. A
`format_version` mismatch triggers a full rebuild with a warning, never an
error, and an index is never read across a version boundary.

`index --rebuild` exists for the one change a digest cannot see, described
below.

## Freshness, exactly

The manifest stores a blake3 digest over every corpus file's path, size and
modification time. Every read recomputes it from one walk, so the index
follows an added, removed, renamed or edited file on the next query.

The digest reads the file's metadata, so a rewrite that changes content while
keeping path, size and modification time stays invisible until the next
`janus index --rebuild`. That is the gap, and `--rebuild` is the cure.

## Writes

Four commands, and the same four as MCP write tools on a server started with
`--allow-write`: `set` (patch one frontmatter key), `write` (replace a whole
file), `supersede` (retire one document and record its successor), and
`promote` (link an archived document into a primary corpus's lineage).

Every write to an existing file needs the etag of a read you made: `read`
returns a `content_hash`, you pass it as `--expect-hash`, and a mismatch
answers `conflict` with exit 3 and writes nothing. A value the writer cannot
splice is refused with the key and the reason, and the file keeps its bytes.
A success prints a receipt: the keys changed, the keys added, the hash before
and after, and the byte count.

One refusal is about the binary itself. When `scripts/install.sh` has claimed
the install path and a different build occupies it, `search` refuses with
`binary_replaced` (exit 4) and names the cure, so a lexical-only build never
answers as the product. See [releasing.md](releasing.md) for the version
numbers behind this: the crate version, `format_version` and the API version
stay separate.

## The health surface

- `doctor` aggregates the visible problems into one report: broken links,
  cycles, and empty date windows.
- `scan` reports what the corpus holds and what was skipped, rule by rule.
- `ids` shows each document's id and the match key behind it.
- `moves` reports confirmed path changes a rename left behind.
- `suggest-links` finds pairs of similar documents that declare no link.

## Every command

| command | answers |
|---|---|
| `init` | writes `janus.toml` and `.janus/` for a vault |
| `scan` | what the corpus holds, and what was skipped |
| `doctor` | every visible corpus problem, as one report |
| `ids` | each document's id, its rung, and its match keys |
| `moves` | confirmed path changes, with their last-seen date |
| `suggest-links` | similar document pairs with no declared link |
| `lineage` | the supersession chain around one document |
| `read` | one document's text and metadata, plus its etag |
| `status` | freshness, embeddings, and the cache counters |
| `set` | one frontmatter key, patched etag-first |
| `write` | one whole file, created or replaced |
| `supersede` | one document retired, successor recorded |
| `promote` | an archived document linked into a primary lineage |
| `corpora` | the corpora a workspace names |
| `rpc` | the JSON-RPC surface over stdio |
| `mcp` | the Model Context Protocol surface over stdio |
| `chunks` | the chunks one document was split into |
| `index` | build the index, or rebuild it |
| `search` | ranked documents for one query |
| `facts` | active decisions, specs, principles and goals for one query |

Read commands accept `--corpus` in a workspace: the primary answers by
default, and an archived corpus answers when you ask for it.
