# How janus-mem works

janus-mem is one Rust binary that turns a folder of Markdown into
authority-weighted, time-aware answers. This page follows the data end to end:
what walks your files, what the index holds, and how a query becomes a ranked
list. What a command does at runtime lives in [runtime.md](runtime.md).

## One binary, two faces

The `janus` CLI and the `janus mcp` server (Model Context Protocol over stdio)
share one library, so both answer the same questions the same way. The MCP
server serves five read tools: `search`, `get_lineage`,
`get_authoritative_facts`, `read_document` and `janus_status`, and four write
tools when you start it with `--allow-write`. See
[mcp-clients.md](mcp-clients.md) for the client setup.

## The pipeline

```mermaid
%% One pass, left to right. Reading the source:
%%   walk:    gitignore-aware; it skips .git/ and .janus/
%%   parse:   frontmatter becomes metadata; the body splits at headings
%%            into chunks that keep their byte spans
%%   ladder:  the date comes from frontmatter, then the file name, then
%%            the deepest folder; a modification time is never a date
%%   index:   a bincode sidecar in .janus/, marked format_version 8
%%   lexical: BM25 over Snowball-stemmed tokens
%%   vectors: opt-in local embeddings, blended at alpha 0.5
%%   score:   relevance, then authority, decay and corpus on top
%%   answer:  grouped to documents, gated by the query's intent
flowchart LR
    W["walk<br/>gitignore-aware"]
    P["parse<br/>frontmatter and chunks"]
    L["date ladder<br/>frontmatter, name, folder"]
    X["index.bin<br/>format_version 8"]
    B["BM25<br/>stemmed tokens"]
    V["vectors<br/>opt-in, alpha 0.5"]
    S["score<br/>authority and decay"]
    A["answer<br/>grouped to documents"]
    W --> P
    P --> L
    P --> X
    X --> B
    X --> V
    B --> S
    V --> S
    S --> A
```

Every stage reads the vault and writes only `.janus/`. Your files change only
through an explicit write command.

## The walk and the parse

The walk respects your `.gitignore` and never enters `.git/` or `.janus/`,
so janus sees exactly what git sees. Frontmatter parses as YAML, and a block
it cannot read degrades to a documented default with a note: a malformed file
never fails a command.

Each body splits at headings into sections that keep their byte spans, so an
answer can point back into the file. A chunk id is `blake3(heading path ‖
normalized text)`, which is why editing frontmatter or renaming a file re-keys
nothing.

The date ladder fills in dates. The first source that answers wins:

1. a frontmatter date key,
2. a date prefix in the file name (`2025-03-01-plan.md`, `2025-03-plan.md`,
   `2026-q4-plan.md`),
3. a date in the deepest folder name.

A file's modification time is never a date. Every result reports `date_source`
with the rung that answered.

## The index

`.janus/index.bin` is a bincode sidecar next to a small manifest. The manifest
carries `format_version` (currently 8) and a digest of the corpus the index
was built from. A read that finds a mismatch rebuilds with a warning; an index
is never read across a version boundary. Delete `.janus/` at any time.

The lexical half is BM25 over stemmed tokens (Snowball English), so `caching`
matches `cache`. Title words get a boost measured over the query's content
terms.

## What a query scores

The query is tokenized with the same tokenizer the index used. Function words
are dropped from the scoring set before ranking, because a question asked in
ordinary words carries six or seven of them and they crowd the normalizer
that keeps scores comparable. Two fallbacks keep the rule honest: a query of
nothing but function words keeps them all, and a query whose content terms the
index has never seen falls back to the whole question.

`require_terms = "document"` (the default since 0.4.0) keeps only documents
whose own text holds every query term, which trims documents that share
common words. `require_terms = "off"` admits the ordinary ranking.

The semantic half is opt-in. Build with `--features embeddings` and point
`[embedding] model_dir` at a local `all-MiniLM-L6-v2` ONNX export; janus never
downloads a model. Without the files, it says so on stderr and searches
lexically. The two halves blend as `α · semantic + (1 − α) · lexical`, with
`α` from `[embedding] alpha`, default 0.5.

## The score chain

```
final = relevance · authority · decay · corpus · aggregate
```

- **relevance** is the blend above, computed per chunk.
- **authority** comes from the document's `type` and `status`, weighted as
  your `janus.toml` declares. A decision outranks a journal because you said
  so, not because a model guessed.
- **decay** is `exp(−ln2 · age_days / half_life_days)`, so truth fades on a
  half-life you set. An undated document ages by the median age of the dated
  documents (`undated = "median"` by default; `"none"` or a fixed
  `undated_age_days` are the other rules).
- **corpus** and **aggregate** handle workspaces and multi-chunk documents.
  Grouping is to documents: `--limit 10` returns ten documents, each at its
  best chunk.

## Identity and supersession

A document's id comes from a metadata match key and follows the document, so
a rename keeps the id and links keep pointing at the right file. The
`supersedes` key links a new document to the one it replaces, and those links
form the chains `lineage` renders, oldest to newest.

## Determinism

The same vault, index and query produce the same ranked list, byte for byte.
No wall-clock time enters scoring, and no hash-map order reaches output. This
is why a measured number can be compared against last month's.
