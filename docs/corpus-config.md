# Configuring a real corpus

A retrieval score is a product: relevance, then authority from the document's
type, then status, then decay from its date. A corpus that declares no type and
no date multiplies every document by the same constants, and no ranking setting
can recover the difference. In the gate of 2026-11-08, 13.8% of a
2,320-document corpus declared a type, 7.3% declared a frontmatter date, and 34%
had neither. Authority times status times decay was near-constant across that
corpus, and the tool said nothing about it.

This document is the four configuration decisions that fixed it on two corpora.
Each rule names the finding it prevents.

## Check the corpus first

Two read-only commands answer "can this corpus support authority and decay?":

```bash
janus scan            # every document with its type, status and date source,
                      # then one line: metadata: 28 typed, 39 dated, 16 undated (29%)
janus status --json   # metadata.dated, metadata.undated, metadata.share_undated
```

**Typed means one thing here, in `scan`, and in `status`:** the document's
resolved type is not the configured default type. A document that falls back to
`[defaults] type` is not typed for this measure, although it has a type. So a
corpus at "0 typed" has no authority signal at all, however many documents it
holds. `scan --json` also reports `by_source`, one count per date source, so you
can see whether the dates come from frontmatter or from file names. A full date
anywhere in a file name counts, so `audit-2026-11-11.md` is dated
`2026-11-11` with source `filename_inner`.

If more than half the documents are undated, or nobody is typed, fix the corpus
before you touch a weight. A weight you tune against a wrong denominator is a
tuned mistake.

## 1. Exclude synthetic trees; retire a real tree into an archived corpus

Two kinds of document carry strong metadata and no claim on the present, and they
need two different instruments. A **synthetic** fixture is not part of the corpus,
so exclude it. A **retired** tree is part of the corpus's history, so declare it as
an archived corpus: a default query still cannot answer from it, and a query that
names it can.

**The finding it prevents.** In this repository a fixture `decision` at authority
1.50 and a 2020 date outranked every real design document: **9 of the 10 graded
questions were answered wrong**. One exclude line fixed it, and it stays fixed
that way, because a fixture is not history. A retired `archive/` tree behaved
the same way in the larger corpus: **226 documents** of type `spec`, timeless by
default, served as current doctrine and appeared in the top three for **3**
questions.

A fixture is excluded, and that line stays in the corpus config:

```toml
[index]
exclude = ["tests/fixtures/**"]   # synthetic, so not part of the corpus
```

A retired tree is declared in a workspace file instead, with the role `archived`:

```toml
# workspace.toml, beside the corpus
[[corpora]]
id = "main"
root = "vault"
role = "primary"

[[corpora]]
id = "context"
root = "vault/archive"
role = "archived"

[search]
archived_weight = 0.8
```

A relative `root` resolves against the workspace file's own directory, so a
workspace can sit beside its corpora and needs no machine path. A workspace in the
platform config directory (`~/.config/janus/workspace.toml`) needs absolute roots.
An archived corpus is read-only unless its entry sets `read_only = false`.

An archived corpus is **hard-excluded** from a default query, not down-weighted:
the weight applies only when a query names the corpus. Three commands show the
difference:

```bash
janus --workspace workspace.toml corpora                  # both corpora, roles, freshness
janus --workspace workspace.toml search "cache"           # the primary only, with one note
janus --workspace workspace.toml search "cache" --corpus context --intent history
```

A default query prints one note naming the archived corpora it excluded. The
third command is the reason to keep the tree: it answers "what did I used to
believe" over the archive, weighted at `archived_weight` so an old fact cannot
outrank a current one. Naming the corpus does not promote it; the weight still
applies, because a name says where to look and not that the facts are current.

`--workspace` is a global flag, so you write it before or after the subcommand.
Ten commands read a workspace. Seven read its corpora: `search`, `facts`, `read`,
`status`, `corpora`, `rpc` and `mcp`. Three read its prune for the one corpus
they name: `scan`, `index` and `status`. The other commands work on one corpus and
refuse the flag with a usage error — `init`, `chunks`, `doctor`, `ids`, `moves`,
`lineage` and `suggest-links` — because a command that ignored the flag would
report success for a corpus you did not name.

Name the workspace on `scan`, `index` and `status` too, so their counts match
what a query reads. `janus index --workspace workspace.toml` publishes the
pruned corpus, and `janus scan --workspace workspace.toml` then reports the same
number of documents. Without the flag, those three commands read the variable and
the platform file, and with none of the three they walk the whole tree.

**A retired tree inside the primary's root needs no exclude line.** The workspace
prunes every corpus root that lies inside another corpus root from that parent's
walk. So the primary indexes `archive/` once, as the corpus that owns it, and
no `janus.toml` says so. The prune is derived from the workspace and kept in
memory, never written to a corpus file: one corpus can be primary in one
workspace and archived in another.

A workspace with a nested corpus prints one line on load, naming the parent, the
nested corpus and the document count it pruned:

```text
warning: /home/me/vault/workspace.toml: corpus "context" is inside corpus
"main": 226 documents pruned from the parent's walk; --corpus "context"
reads them
```

`janus corpora` marks the parent with the child it skips (`prunes: context`). A
read of the pruned path asked of the parent is a usage error that names the
corpus which owns it, so the parent never answers with its old copy.

## 2. Type frontmatter-less documents by path

A spec, a decision listing and a journal entry usually differ by where they live,
not by what their frontmatter says. `[paths]` types them without editing one
file.

**The finding it prevents.** Every plan document and every `docs/*.md` in this
repository carries no frontmatter, so each resolved to the default type `note` at
authority 0.90, below every file that declared `spec`. Adding `[paths]` alone
moved this repository from **1 of 10 to 5 of 10 top-1 answers**. On the
2,320-document corpus, typing by path after the tree split moved **1 of 10 to 6
of 10**.

```toml
[paths]
"SPEC.md" = "spec"
"docs/" = "spec"
"decisions/" = "decision"
"journals/" = "journal"
```

The hint is consulted only when frontmatter declares no type, and the longest
matching pattern wins, so a nested folder can refine a broad one. A bare
`folder/` form matches that directory anywhere in the tree.

### The four names every agent vault needs

Some files are conventions, not notes, and they almost never carry frontmatter.
Type them by name, in addition to the folders:

```toml
[paths]
"AGENTS.md" = "spec"
"CLAUDE.md" = "spec"
"SPEC.md" = "spec"
"README.md" = "spec"
```

**The finding it prevents.** On the measured vault, `AGENTS.md` answers three
questions and carried no frontmatter, so it resolved to `note` at 0.90 while a
digest that restated it resolved to `spec` at 1.35. One line per name fixes it.
`janus doctor` reports `untyped_doc_convention` and names the line to add.

**One file, one identity.** `CLAUDE.md` is often a symlink to `AGENTS.md`. The
walk admits a file symlink whose target is inside the corpus, and it admits it
once: a second path to the same file is skipped as `symlinked_duplicate` and
counted in the scan summary. Without that rule one file holds two result slots
and two identities, and every count that follows overstates what the corpus
holds. Two independent copies with identical bytes are still two documents; only
a link is one file.

## 3. Check that the authority order matches what you want to be true

`[authority]` is a claim about which document wins when two documents disagree.
The default order suits a code base: a decision beats a spec, a spec beats a
journal. A personal knowledge base usually wants the opposite, because the
journal is the primary record and the doctrine is a summary of it.

**The finding it prevents.** The larger corpus scored research notes at 1.10 and
journals at 1.00, so a summary note outranked the record it summarised:
**doctrine beat the personal record in 2 of the 10 graded questions**.

```toml
[authority]
decision = 1.30
journal = 1.10
finding = 1.00
```

The default table is narrow: 0.90 to 1.30, one step of at least 0.05 between
neighbours. A wide spread lets a type out-vote content. On the 2026-11-28 run a
journal entry that stated a rule scored 15% higher on raw matched text than the
digest that restated it, and still ranked below it, because `spec` 1.35 against
`journal` 1.00 is a 35% multiplier. At 1.12 the entry wins by 2.6%.

That margin is a prior correction, not a rule. Two documents can sit within 3% of
each other, and one edit to either moves the answer. Keep the table monotone so
any order that reads it directly is preserved, and change a weight only when the
order is wrong for the whole corpus.

Read the list as a sentence: "when these two disagree, I want the first one to
win". Then check the two or three questions where that claim is not obviously
true. Do not move a weight to fix one answer; move it when the order is wrong
for the whole corpus.

The authority order is also a ladder. A low rung counts little and fades, so a
note that turns out to matter is worth restating as a principle, a spec or a
decision, with its own date. Those three rungs never fade. An agent reads the
same rule in the MCP `instructions` string, which the server sends when a client
connects.

### The title boost, and when to switch it off

`[scoring] title_boost` multiplies a document's relevance when the document's
title carries the query's rare terms. The shipped weight is `0.0`. It was `1.0`
until 2026-11-28, and that run on a 2,815-document vault is why it moved.

**The finding it prevents.** A title stripped of a leading date cannot earn the
boost. So a vault of date-titled journal entries is ranked as if every entry had
no title, while a digest whose title restates the question earns up to 2.0. On
the measured vault, turning the boost off moved 17 of 18 questions to 18 of 18:
three rows improved and none got worse.

Keep the boost at `1.0` for a corpus of descriptively titled notes, where the
title holds vocabulary the body does not repeat. Check first: a title that is a
bare date earns nothing, and `janus doctor` reports `title_boost_penalty` when
more than a fifth of the corpus is in that state.

## 4. Decide the undated rule, and know which one you shipped

A document with no date must still be scored. `[decay] undated` takes three
values:

| value | what an undated document gets | when it is right |
|---|---|---|
| `median` | decay `exp(-ln2 · median_age / half_life)`, the corpus's own median age | a missing date is an omission, and the corpus average is the best guess |
| `none` | decay 1.0, so no loss from the missing date | a missing date is missing metadata, not age |
| `age` | decay `exp(-ln2 · undated_age_days / half_life)`, a fixed age you choose | the notes are old and their dates were never written down |

```toml
[decay]
undated = "median"
# Used by `undated = "age"` only. A value at or below zero warns, and the mode
# falls back to `median`.
undated_age_days = 365
```

`age` is opt-in. It is not the default, because no measurement has picked it
yet. One corpus that wants it sets one line.

**The finding it prevents.** An undated document lost 37% of its score before
relevance was counted (decay 0.632 against 0.99 for a dated one), and that
multiplier alone decided one of the ten gate answers. The two rules were measured
on two corpora: `median` kept **6** top-1 answers on the 2,320-document corpus,
`none` kept **5** and dropped two ranks where a dated record is the answer.
`median` is the default, because the measurement selected it.

Decide deliberately. `none` is one line away, and it is a legitimate answer for a
corpus of timeless notes; it is a wrong answer if the corpus has a real aging
story and the dates were simply not written down.

## 5. Require every term, and decide what happens when nothing survives

`[search] require_terms = "document"` keeps only a document whose own text holds
every query term, after stemming. The filter removes documents; it never moves
one that survives, and it never changes a score. When fewer than `min_results`
documents survive, the fill appends the ordinary ranking until the count reaches
the threshold.

```toml
[search]
require_terms = "off"   # off | document; an unknown value warns and uses off
min_results = 3         # a value below one, or not a number, warns and uses 3
```

`--explain` marks each row with `explain.strict`: `kept` for a document that
held every term, `fill` for one the fill appended. The mark is absent when the
mode is `off`, so that payload stays byte-identical to the one before the key
existed.

**The finding it prevents.** A strict query that only looks at one chunk drops
the answering document, because a long document can hold its terms in separate
chunks. The filter is document-wide for that reason. The mode is the shipped
default since 0.4.0: the repository packet held 4 of 10 at rank 1 and 10 of 10 in
the top three, and the blind judge read 20 of 22 against 17 with it off. Function
words are not required, so a question that says "when" does not demand "when"
from the document that answers it. A corpus can still set `off` and measure its
own packet.

The name `[search]` also appears in a **workspace** file, where it holds
`archived_weight` and `allow_cross_corpus_links`. The two are different files
and never share a table: a workspace describes which corpora answer together, a
corpus file describes how one corpus is read.

## A worked example

This configuration is read by the parser in a test, so it cannot drift from the
code. It suits a mixed vault: a code-adjacent `docs/` tree, a journal, and a
retired archive.

```toml
index_dir = ".janus"
corpus_id = "main"

[defaults]
type = "note"
status = "active"

[types]
adr = "decision"
rfc = "spec"
log = "journal"
research = "finding"

[authority]
decision = 1.50
spec = 1.35
journal = 1.10
finding = 1.00
note = 0.90

[decay]
half_life_days = 180
undated = "median"
timeless_types = ["decision", "spec"]

[paths]
"SPEC.md" = "spec"
"docs/" = "spec"
"decisions/" = "decision"
"journals/" = "journal"

[index]
exclude = ["tests/fixtures/**"]

[search]
require_terms = "document"
min_results = 3
```

Run `janus scan` again after editing. The `metadata:` line should move: `typed`
rises when the `[paths]` hints cover the frontmatter-less tree, and `undated`
falls only when the documents themselves gain dates. `janus scan` never writes
to the vault and never repairs a document.

A retired tree does not belong in this file. It is one entry in a
`workspace.toml`, as rule 1 states, and `janus corpora` reports it beside the
corpus this file configures.

## Write only values a reader can interpret

A write checks four keys: `status`, `date`, `effective_from` and `effective_to`. It
refuses a value the reader cannot interpret, answers `invalid_value`, exits 4, and
leaves the file as it was.

| key | a write takes |
|---|---|
| `status` | `active`, `draft`, `superseded`, `deprecated`, `unknown`, in any case, or `null` |
| `date`, `effective_from`, `effective_to` | any date the reader parses: `YYYY-MM-DD`, or the date part of an ISO-8601 timestamp; or `null` |

A month such as `2026-11` is not a date here, because the reader would drop it and
fall through to the file name. Every other key is yours. `type` is never checked:
an unknown type keeps its name, ranks at the fallback weight, and `doctor` reports
it, so a corpus of `runbook` or `retro` documents needs no config change to be
writable.

## Guard what a write may touch

A key patch changes frontmatter. It never writes a body byte: the bytes outside
the keys you name keep their bytes. If an agent writes this corpus, the
`[write]` section decides what it may touch.

```toml
[write]
# Frontmatter keys a write may write. A key outside this list is refused and
# named, exit 4. Absent: every scalar key is writable, as before.
allow = ["type", "status", "date", "effective_from", "effective_to"]

# Directories whose existing documents may not change. A write there may create
# a new document only, and its frontmatter still obeys the allowlist above.
append_only = ["journals/"]
```

- The allowlist covers every tool. `supersede` writes `status` and
  `superseded_by`, and `promote` writes `supersedes`, so a corpus that retires
  documents lists those keys too.
- A key an alias resolves to counts: with `status` listed, a vault that spells
  the field `state` keeps writing it.
- A whole-file write checks its frontmatter keys the same way. Its body is
  exactly what you gave, byte for byte.
- A key patch to an existing document under `append_only` refuses, and so does a
  whole-file overwrite. Creating a new document under it passes: that is the
  append. Use this for a personal journal that must keep its entries as written.

Both keys stay off in the example this repository ships. A corpus gains the
guard one line at a time, and a corpus without the section writes as it always
has.

## Require dates and fields on a document type

A `[[shapes]]` entry states what a document of one type must carry. `doctor`
reports each miss as a warning. It never edits a file.

```toml
[[shapes]]
name = "decision-shape"
type = "decision"
must_have_date = true
must_have = ["author"]
```

A date counts only when frontmatter carries one. A filename date does not count.
A field counts when its key is present with a non-null value.

`janus doctor --json` keeps the top-level report shape (`api`, `ok`, `summary`,
`checks`). Shape findings add a `detail` object to their check row. Other
checks omit `detail`.

```json
{
  "code": "shape_missing_field",
  "severity": "warning",
  "path": "decisions/no-author.md",
  "message": "shape `decision-shape` requires frontmatter field `author` for type `decision`",
  "detail": {
    "shape": "decision-shape",
    "type": "decision",
    "missing_kind": "field",
    "missing": "author"
  }
}
```

For `shape_missing_date`, `missing_kind` and `missing` are both `date`.
Act on `detail`, not on the `message` text. Prose output (`janus doctor`
without `--json`) is unchanged.

## What this document does not decide

- **No default moves.** The guide names the levers; the built-in defaults stay as
  shipped. Change a weight only for a reason your corpus states.
- **No date from a modification time.** A copied file is not a new decision.
  A document with no authored date stays undated.
- **No repair.** janus-mem reports metadata quality and never edits a file
  outside an explicit write command.
- **No server write switch.** A server serves writes only when it starts with
  `--allow-write`. An `[mcp] allow_write` key in this file decides nothing;
  a `true` value earns one warning that says so (M7-36).
