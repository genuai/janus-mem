# Ideas list

Parked ideas. **Not decisions, not plans, not commitments.** An entry here means
"someone had this thought and it is worth reviewing later", not "this will be built".

Rules of the list:

- **Settled decisions never live here.** They go in the phase log of the relevant
  `docs/<milestone>-breakdown.md` (with an ID and a one-line *why*), or in `SPEC.md`
  §15 for project-level ones (AGENTS.md).
- **An entry is deleted** when it is promoted (into a milestone plan or a SPEC
  decision) or when it is rejected. A permanent list is a list nobody reads.
- Each entry states the idea, why it is parked, the open questions that would have
  to be answered, and where it would land if adopted.

---

## I-1 — Per-client profiles: limit what each agent can see

**Status:** parked (2026-11-02). Review before M6 (MCP server).

### Idea

Let a janus instance be started with a named profile that pins what that client may
reach, so different agents can share one vault with different visibility:

```
janus mcp --profile hermes        # or: JANUS_PROFILE=hermes janus mcp
```

```toml
[profiles.hermes]
allowed_scopes   = ["org:acme", "shared:finance"]
allowed_corpora  = ["primary"]
read_only        = true            # no write tools, regardless of --allow-write
max_chars        = 4000
default_intent   = "current"
```

Profiles turn a *default* into a *limit*: `--scope` narrows a query that the caller
nevertheless can re-issue unscoped, while a profile **refuses** an out-of-profile
scope in the response. That difference is the whole point, so a profile must be
enforced server-side on every request, not applied once at startup as a default.

### Why parked

It is not needed to make `janus search` good, and it is not in `SPEC.md` — adding it
to the spec before reviewing the shape would create an API to maintain. M6 is the
first milestone with a long-running server and therefore the first place a profile
can actually be enforced.

### Open questions

1. **Enforcement point.** Refuse at the adapter (MCP/RPC returns an error) or in the
   core (a `ScopeSet` carried by every request)? Core, probably: §9.5 says adapters
   must not hold decisions, and `janus rpc` needs the same guarantee.
2. **Is `read_only` a profile field or a separate flag?** `--allow-write` already
   exists (D4). Two switches that can contradict each other is a bug generator;
   probably `read_only = true` wins and `--allow-write` is ignored with a warning.
3. **Path-level limits?** `allowed_paths`/`excluded_paths` globs would let one client
   see `decisions/` but not `journals/`. Cheap to add, easy to get wrong (a rename
   moves a document out of the profile's view).
4. **Where do profiles live?** `janus.toml` (per corpus) vs. a workspace file
   (§6.11 — "one setting, one home", D47). A profile names corpora, so the workspace
   file is the likelier home.
5. **Audit.** Should every request log which profile served it? Cheap, and it turns
   "why couldn't the agent see it" into a one-line answer.
6. **What this is *not*.** It is not an ACL. An agent with shell access to the vault
   reads the files directly; profiles only constrain the janus path. Real isolation is
   separate OS users, separate vault copies, or a restricted service account. This
   must be said in whatever documentation ships, or someone will trust it.

### Where it would land

`SPEC.md` §9 (a per-client section next to §9.3's write gate), one §15 decision row,
and M6's breakdown. Estimated cost is small (~150 logic lines plus tests) if the
enforcement lives in the core `ScopeSet` that M3's scope filter already needs.

---

## I-2 — `doctor` as a machine-readable report, not prose

**Status:** parked (2026-11-01). Review at M5 (when there is something to diagnose)
and M8 (when it runs in CI).

### Idea

`janus doctor` exists as one line in §9.1 (“index health, broken links, duplicates”)
and M5 names two checks (`cross_scope_supersession`, `invalid_validity`), but nothing
defines its *output*: no code list, no severity, no statement of what makes it exit
non-zero. That is the part that matters, because M8 wants `doctor` in CI and an agent
needs to act on a result without parsing English.

The vocabulary should not be invented — `DocNote` already emits stable machine codes
(`DocNote::code()`, `src/document.rs`): `unknown_type`, `unknown_status`,
`invalid_scope`, `yaml_unparseable`, `no_closing_fence`, `duplicate_identity`,
`oversized_block`, `symlink_escape`, … Doctor should **aggregate** those plus the
checks only it can do (link existence and symmetry, cycles, cross-scope supersession,
invalid validity windows, unindexed files, index entries whose document is gone) into
one report:

```json
{ "ok": true,
  "checks": [
    { "code": "one_sided_supersession", "severity": "warning", "path": "…", "message": "…" },
    { "code": "supersession_cycle", "severity": "error", "paths": ["…", "…"] }
  ],
  "summary": { "errors": 0, "warnings": 3 } }
```

Two constraints worth writing down before the checks are built:

- **Codes are the contract.** Adding one is additive; renaming or removing one breaks
  `--json` consumers and CI gates (§6.8, §9.5).
- **Warnings must not make `doctor` exit non-zero**, or the M8 CI gate is unusable on
  a vault with one unknown type. Errors (a cycle, a broken declared link) may. §9.1's
  existing exit codes cover it; no new code is needed.

And it must **not** grow a second `.gitignore` check. `init` already reports that
(`config.rs::warn_if_not_ignored`, §8.6 rule 3); if doctor wants it, it calls the same
predicate instead of owning a copy.

### Low priority: `--fix`, cache-only

Doctor diagnoses; a `--fix` would repair. The only repairs that may ever be automatic
are cache repairs, because the index is rebuildable by definition (§5 rule 1): rebuild
`index.bin`, drop index entries whose document is gone, remove a truncated temp file.
**Never a `.md` file.** A frontmatter “fixer” is a bulk edit of the user's notes and
belongs in M7's explicit, etagged, per-document writes — or nowhere.

If built: `--fix --dry-run` prints the report plus what it would do; `--fix` applies
cache operations only and re-runs the checks; the exit code reflects the post-fix
state. Priority is **low**: `search` already auto-rebuilds on config, format, root and
fingerprint staleness and says why on stderr (M3 S-8), so the remaining failure modes
are checksum corruption and orphaned sidecar files — rare, and `janus index --rebuild`
already covers the first. Review at M8, and only if one is actually observed.

Its own questions:

1. **What does `--fix` do that `janus index --rebuild` does not?** If the answer is
   “nothing”, drop it rather than build it.
2. **Delete orphan files or quarantine them** under `.janus/quarantine/`? Deleting
   derived data is safe in principle; quarantine makes a bug in the check visible
   instead of destructive.
3. **Does a failed repair leave the old index intact?** It must (§8.3 atomic replace).

### Why parked

M5 is the first milestone with an index and links to diagnose, so half the checks have
nothing to run against yet, and M8 is where the CI gate lands. Recording the constraint
now is cheap; specifying the check list now would be guessing.

### Open questions

1. **Severity mapping.** Unknown type is weighted low but tolerated (§6.6.1); an
   unparseable frontmatter block is fail-open on read. Are both warnings? Which
   checks, if any, are ever `error`?
2. **Does doctor require a built index**, or degrade to scan-only checks when
   `.janus/` is missing? Degrading makes "run doctor first" always valid advice.
3. **Overlap with `janus_status`** (§9.2). Status is freshness and counts; doctor is
   problems. Keep them separate rather than making status a one-line doctor.
4. **`--json` shape.** Reuse the §9.4 envelope, or a flat `checks` array? A doctor
   result is not a ranked list, so `intent`/`results` fits badly.
5. **Duplicate identity.** Is the per-document note enough, or does the vault-level
   view need its own section (it is the one note that can make an answer wrong rather
   than merely sorted oddly)?

### Where it would land

`SPEC.md` §9.1 (output shape and the code contract), §10 (a test row: every check
fires on a seeded fixture and stays silent on a clean one), M5 (link/scope checks),
M8 (CI). Design cost only — the aggregation is a grouping pass over data scan and
index already produce.

---

## I-3 — Superseded facts must be absent from `current`, not merely outranked

**Status:** parked (2026-11-01). Review at M5 (supersession exists) and M8 (eval
harness).

### Idea

G1 measures “the top-3 results are the active authoritative docs ≥ 90% of the time”. A
superseded document can occupy one of those three slots and the metric will not notice:
90% is an explicit tolerance. The design already hides superseded docs from the
default path (D8, §6.6's status gate, D41 for `as_of`), but nothing *asserts* it end to
end. M5's done-when checks that `--as-of` returns the old value; it does not check
that `current` refuses it.

Proposal: one extra assertion over paired fixtures, separate from the nDCG and
active-top-1 report.

- **Paired fixture.** A superseded document that is *closer* to the query than its
  successor — lexically and semantically — so ranking alone would keep it, plus the
  successor that supersedes it.
- **The assertion.** For an `intent=current` query, no returned result may carry
  `status ∈ {superseded, deprecated}` or a `valid_to` before `now`. A hard zero, not a
  rate.
- **The counterpart.** The same pair queried with `--as-of` before the supersession
  must return the predecessor and not the successor (M5).
- **Exempt by definition.** `intent=history`, `intent=evolution`, `--include-superseded`.

Report a “stale leak” count next to nDCG for diagnosis; gate on the zero.

### Why parked

M5 is the first milestone where links and validity windows exist at all — M3 gates on
declared status only and says so — so the fixtures cannot be written yet. Recording the
shape now stops the eval from becoming “nDCG plus a wish”.

### Open questions

1. **Zero is only correct per scope set.** D45 allows intersecting cross-scope
   supersession and D46 resolves windows per query scope, so a document can be
   superseded for one org and current for another. Assert on single-scope queries
   only (scope the fixture explicitly), or compute the expected set per scope?
2. **Hard gate or report?** A hard gate on a fixture easier than a real vault gives
   false confidence. How adversarial should the pair be — a rephrased title, a
   near-identical body, both?
3. **Where does the fixture live?** `tests/eval/` (quality) or M5's integration
   fixtures (correctness)? The mechanism is correctness; the query is quality.
   Probably one fixture, asserted twice.
4. **`get_authoritative_facts` too?** It filters on status already, so a leak there is
   a bug rather than a metric — but the same fixture asserts it cheaply.

### Where it would land

`SPEC.md` §10 (a test row), M5 (integration fixtures), M8 (eval report). Cost is
fixtures and query lines; no logic.

---

## I-4 — Client integration recipes, including a first-turn snippet

**Status:** parked (2026-11-01). Review at M6 (server exists) and M8 (docs).

### Idea

M8 already plans MCP config snippets for Claude Desktop and Hermes, and M6's done-when
registers the server in both. Extend that to a small per-client set — Claude Code,
Codex, Cursor, OpenCode, Hermes — each a copy-pasteable config plus one short
**first-turn recipe**: call `get_authoritative_facts`, `search` the task's topic, cite
paths, then answer.

This is the legitimate home for the “auto-inject active principles” instinct. The
instruction belongs in the client's project rules or system prompt, not in the engine:
janus returns ranked, sourced evidence and stops there (§3.1), and it does not own the
agent's context window.

**Constraint:** verify each client's MCP-over-stdio support before shipping a snippet
(§3's verification policy). A config file for a harness that cannot speak the protocol
is worse than no file.

### Why parked

Docs-only, and it cannot be written before M6 has a server to point at. Also small
enough not to need its own milestone.

### Open questions

1. **Supported template or example?** A template implies a support burden and a
   compatibility promise; an `examples/` directory promises nothing.
2. **Where do the files live** — `docs/clients/` (documentation) or `examples/mcp/`
   (copyable artifacts)?
3. **Token budget guidance.** Per-client `max_chars`/`limit` advice, or one default?
4. **Over-retrieval.** A recipe that fires on *every* turn pays latency and context
   for questions that do not need the vault. Scope it to “before answering a question
   about the project's current state”, not “always”.

### Where it would land

`SPEC.md` §16.3 (example MCP configuration) and M8's docs. No code, no test.

---

## I-5 — `handoff` is a document convention, not a command

**Status:** parked (2026-11-01). Review at M8 (docs), and probably close as rejected.

### Idea

An agent-to-agent handoff — Claude Code hands a task to Codex, and the second agent
should know what the first was doing — is the need behind “snapshot the session”.
janus-mem should not build it. Session state is ephemeral, and §3.1 exists to separate
persistence from capture: a command that writes state is janus *generating* memory.

The cheap answer is already a feature: a handoff is an ordinary document. The client
writes it with `write_document` (type `note`, `date` today, `status: active`), tags it
`handoff`, and janus indexes it like every other note. A genre alias makes it read
naturally with no release (§6.6.1):

```toml
[types]
handoff = "note"   # a genre: note authority and decay, plus a `handoff` tag
```

The document earns durability by existing and being committed; the next agent finds it
with `search`/`facts`. Nothing in the engine knows the word “handoff”, which is D6
(generic write primitives, no domain verbs) working as intended.

### Why parked

There is no code to write. It needs one sentence in M8's “how to write docs the engine
understands” guide, and that guide is already planned. If the guide ships without it,
delete this entry.

### Open questions

1. **Alias, or a first-class type?** §6.6.1's rule: a type earns a row only when it
   needs a different authority, decay or lifecycle. A handoff is short-lived; if it
   should decay faster than a note, that is behavioral and justifies
   `[decay.by_type] handoff = 30`. Otherwise alias.
2. **Does the next handoff supersede the previous one?** Probably yes — that is the
   `idea → decision` shape applied to state, and it keeps `intent=current` returning
   only the live handoff. A convention the client applies, not the engine.
3. **Is the tag enough to find it?** A handoff that only says “continue the migration”
   is useless without the paths it refers to. Should the convention require a pointer
   to the work item, or is free text the point?

### Where it would land

M8's docs, possibly a two-line example. No `SPEC.md` change, no code.

---

## I-6 — Decision-provenance store for agent actions

**Status:** parked (2026-11-02). Review when a per-decision audit need appears.

### Idea

A per-decision record for agent actions: an append-only chain of decision revisions, where each revision is pinned to the evidence snapshot and the tool versions that produced it, plus a `latest` pointer for navigation. When an agent changes a decision, it appends a new revision that supersedes the prior one instead of overwriting it, so a retracted decision stays auditable and replayable.

### Why parked

The engine tracks document-level provenance (status, validity windows, supersession). A decision-level store is the per-action analog and needs a home (a new document type or a `decisions/` corpus) before it can be specified. Parked until that home is decided.

### Where it would land

A `decision` document type (or a `decisions/` corpus) with a revision chain in the frontmatter, plus a `get_decision_history` retrieval path. Design cost only for now.

---

## I-7 — A local embedding channel, parked behind a measured trigger

**Status:** parked (2026-11-19). Review when the wording count below fires. Not before.

### Idea

Add a second retrieval channel beside the lexical one: embed each chunk with a small local model and
blend the two orders, so a question reaches a document that says the same thing in different words.
One model, shipped with the binary or fetched once, never a network call at query time. The blended
order would be a rank fusion, not a score rewrite, so the lexical path stays intact and testable
from a golden.

### Why parked

Not because of cost. Because no measured failure needs it.

- The seven trials of 2026-11-19 fixed the questions that failed by changing word forms, not by
  changing meaning: a stemmer plus a strict query took the blind judge from 16 of 22 to 19 and 20.
- The one question that looked semantic was fixed without an embedding: the answering note and the
  question share no word, but a journal entry that names the practice does, and the strict query now
  returns it first.
- The two questions still failing after that (`P3`, `P10`) ask for facts no single document states.
  An embedding cannot return what the corpus does not hold.

A comparator with local embeddings, measured on the same 22 questions and the same blind reader the
same day, scored 7 of 22. That is evidence against the channel as a replacement, and no evidence
either way for it as a second channel.

### The trigger, written before the measurement

Evaluate this idea for implementation only when **both** hold:

1. **The wording count fires.** On a packet run, at least 3 questions in 10 (or 3 in 22 on the
   larger set) where **all** of these are true: the answering document exists in the vault; it sits
   outside the top 20; and it shares no stem with the question after Snowball English stemming. A
   question that fails on morphology does not count, because stemming already answers it.
2. **A trial wins.** A blind-judged trial of the blended channel beats the lexical engine by at least
   2 questions on the same 22, keeps all five canaries in the top three, and holds p50 under 300 ms
   with the model loaded.

If the count fires and the trial loses, the idea is rejected and deleted from this list, not parked
again. If the count never fires, the list entry is deleted when the next milestone plan is written.

### Open questions

1. **Which model, and how big?** A 384-dimension sentence model is about 60 to 100 MB and adds a
   build feature. A smaller model is cheaper and worse; the trade needs one measurement, not a
   guess.
2. **Fused or gated?** Rank fusion has no weight to tune, which suits the evidence. A weighted blend
   needs a number, and this repository has measured enough weights.
3. **Stored vectors or computed at query time?** Stored vectors grow the index and force another
   `format_version` bump. Query-time embedding costs latency on every query.
4. **What does `--no-embeddings` mean after it ships?** It exists today for the parked feature. If a
   channel ships, the flag becomes the deterministic test path and must stay byte-stable.

### Where it would land

A new phase in a milestone that follows R3, a `[embedding]` config section that already exists in
`janus.toml`, a `format_version` bump if vectors are stored, and a SPEC section beside §3.3 and §7.2.

---

## I-8: v2 format bump: positions in the index, fuzzy terms, phrase reach

**Status:** parked (2026-11-25). v1 ships on format 8. This item is v2 work: it
must not gate the v1 release, and it must not change the v1 claim.

### Idea

R4 measured the engine on 12 current-decision questions, phrased the way a
human asks them, against a frozen 2,725-document vault (36,087 vector rows,
format 8). Two bars: **reach**, whether the engine finds the right note, and
**freshness**, whether the answer reflects its point in time. The tuning
ladder so far:

| Configuration | Reach | Freshness |
|---|---|---|
| Default settings | 2/12 | 12/12 |
| + the undated gate rule (PR #169) | 7/12 | 12/12 |
| + content-terms-only scoring (PR #172) | 7/12 | 12/12 |
| + `require_terms = off` | 10/12 | 12/12 |

Freshness holds 12/12 at every rung. Reach is the open gap, and two question
classes are unreachable in **any** format-8 configuration:

- **Vocabulary gap.** The answer note uses different words than the question,
  and one term is a trailing reference to an earlier decision. Term match and
  the gate both miss.
- **Fuzzy gap.** The question misspells a real name by one adjacent
  character. The engine has no fuzzy tolerance, so term match fails entirely.

### What was tried and failed. Do not retry

1. **Phrase bonus on format 8.** The chunk index stores no token positions;
   about 0.52% of content chunks carry any positional metadata. A proximity
   or adjacency signal needs positions in the index, which is a format
   change, not a scoring tweak.
2. **A coverage rule** (require every content term to appear): measured 7/12
   to 5/12 and dropped judge top-1 on three rows. The family is exhausted;
   the shipped gate rule (PR #169) is the ceiling of that approach.
3. **Query-rewrite skills on format 8.** Rewriting the question helps
   phrasing variance but cannot fix a misspelled term and cannot add
   positions. It is an additive layer for v2, not a substitute.

### What v2 must do

**1. Token positions in the index (format 9).** Store per-token positions for
content chunks. That unlocks phrase and proximity scoring, and highlight
spans that mark the matched phrase in a returned excerpt. Compatibility:

- The on-disk format number bumps 8 to 9.
- A format-9 index must be refused cleanly by a format-8 binary. The binary
  guard (PR #171) already refuses an embedding-bearing index from a bare
  build with exit 4; verify the format check extends to 9.
- A format-9 binary still reads format-8 vaults, so an existing vault
  upgrades by rebuilding in place (`janus index`), never by losing history.
  Document the rebuild path in the config docs page.

**2. Fuzzy term tolerance.** A scoring signal, never a filter. Starting
proposal to trial, not to assume: Damerau-Levenshtein distance at most 2,
applied only to content terms of five or more characters, with a fuzzy match
scoring strictly below an exact match. The guard is the freshness bar: 12/12
must hold after the change. A fuzzy match must never promote a wrong-term
document above an exact-match document.

**3. Trailing anaphora, in the query layer, not the index.** Questions like
"the last one" need resolution before search. Keep the index vocabulary-free
and resolve anaphora at query time: a cheap pre-search rewrite pass,
pattern-based first, one small LLM call only if patterns prove insufficient.
The v2 trial must attribute which fix recovers the vocabulary-gap question:
the position/proximity work, or the rewrite pass.

### Trial protocol (reuse the R4 harness)

- Freeze a new snapshot of the reference vault on stable storage, for example
  a home-directory path. A snapshot in a temp directory gets swept by the
  operating system; the 2026-11-24 snapshot was lost that way. One frozen
  corpus per trial. Pass config through the `JANUS_CONFIG` environment
  variable; never edit the snapshot's config file.
- Keep the question file outside every repository; the runner refuses one
  inside a repo. Add 3 to 4 questions targeting the fuzzy and anaphora
  classes before the trial, so the bar is fixed in advance. The
  pre-registration rule applies: the hypothesis is fixed before the run, and
  no read may be chosen after the numbers.
- Bars: reach at least 10/12 on the same 12, the new questions at least half,
  freshness exactly 12/12, judge top-1 not below the format-8 baseline, and
  the control run (engine removed) reported.
- Falsifier: reach below 8/12, freshness below 12/12, or a judge top-1 drop
  fails the approach. Record it, revert it, and do not iterate more than one
  fix per variable per trial.
- Reproducibility: one run, one record. A re-run must return identical
  numbers or the record is void.

### Release constraints

v1 ships on format 8 with the current claim, worded honestly: point-in-time
answers from your notes, phrased in the engine's vocabulary. New users whose
notes use different vocabulary will see the 10/12 reach until this lands.
The format bump changes the on-disk index, which is a breaking surface:
version it, document the rebuild, and test the old-binary refusal in CI.
The install story stays release-tarball-first.

### Why parked

Format 9 is a breaking on-disk change, and the v1 claim is settled. It waits
for a v2 milestone decision. The R4 records live in the owner's workspace,
outside this repository.

### Where it would land

A v2 milestone plan, a `format_version` bump with its rebuild path in the
config docs, a scoring change behind the trial bars above, and SPEC sections
beside §3.3, §7.2 and §8.3.

---

## I-9 — `--reformat-key`: reflow one key's value in place

**Status:** parked (2026-12-06). SPEC §7.3 names the flag; the writer does not
have it.

### Idea

`update_frontmatter` splices a value's byte range and refuses every shape it
cannot splice: a block sequence, a nested mapping, a multi-line scalar. SPEC
§7.3 step 5 offers `--reformat-key` as the escape. It is not built.

The flag would reflow one named key: rewrite that key's value into the shape the
request asks for, and leave every other byte alone.

```
janus set <PATH> --expect-hash H --key tags=db,rust --reformat-key tags
```

### Shape it would have to keep

- Opt-in, and a dry run by default. A reflow is a rewrite of bytes the caller
  did not write, so it needs a name and a preview.
- It reflows the target key's value byte range only. The four invariants of
  SPEC §7.3 hold: bytes outside the patched spans are identical, the newline
  style and BOM survive, a refused patch leaves the file byte-identical, and
  the output re-parses.
- The refusal message keeps pointing at it once it exists, so the error and the
  escape are the same words.

### Why parked

The vault this ships against writes flow sequences, and the writer now stores
them. Block sequences and nested mappings are the shapes left, and no caller in
this corpus asks for one. Building the flag now would be a second writer for a
shape nobody has.

### Where it would land

A writer milestone plan, one flag on `janus set`, the same flag on the
`update_frontmatter` tool, and the SPEC §7.3 refusal text updated to name it.

---

## I-10 — `check_answerable`: grade corpus coverage before searching

**Status:** parked (2026-12-12). Source: an external design, reviewed below.

### Idea

Answer "can this corpus answer this at all?" without running retrieval. Today an
uncovered question returns a weak top-3 and reads like an answer. A coverage grade
turns that into a refusal or a clarification request.

```
question
   |
   v
extract the entities it names
   |
   v
match each against frontmatter keys, types, tags, and the edge verbs
   |
   v
coverage = share of entities with a match
   |
   +-- high  -> run the search normally
   +-- low   -> report the gap, return no ranked results
```

The deterministic pass needs no model and sends nothing off the machine: the
matching set is the declared vocabulary the corpus already carries. A model pass
over entities is optional and stays local, behind the same trigger as I-7.

### Why this is worth reviewing

It is the one capability the corpus does not have. Retrieval always returns
something. Nothing currently distinguishes "found it" from "found the nearest
thing". A coverage number also gives the graph trial a second measure: not only
did expansion lift reach, it lifted answerability.

### Open questions

- What is the threshold at which a low score becomes a refusal rather than a note?
- Do declared edges count as a match, or only declared vocabulary?
- Does the grade belong in `janus search` output, in a separate command, or as an
  MCP tool the caller invokes first?

### Where it would land

A read-path change: one new command, one new MCP tool, and the SPEC search
section. No format change, so no `format_version` bump.

---

## I-11 — Certification as a state separate from status

**Status:** parked (2026-12-12). Source: an external design, reviewed below.

### Idea

Separate "this document is current" from "someone tested this document against
real questions". Today `status` carries currency and supersession. It does not
carry evidence.

A certified flag would mean: real questions were put at this document, the answers
held, and the date is recorded. It is a property of the evidence, not of the
revision.

### Why this is worth reviewing

A corpus grows faster than it is verified. Currency and evidence decay on
different clocks, and one field cannot carry both. A document can be current,
unsuperseded, and never once tested.

### Open questions

- Does certification expire, on what clock, and what renews it?
- Is it one flag, or a date plus the questions that were asked?
- Does an uncertified document rank lower, or only report as uncertified?

### Where it would land

One frontmatter key, one `janus doctor` rule, and the SPEC frontmatter section.
The writer already accepts string and null scalars, so a date and a name fit.

---

## I-12 — Label every pipeline step deterministic or model

**Status:** parked (2026-12-12). Source: an external design, reviewed below.

### Idea

Annotate each stage of an index or query path as deterministic or model-backed,
and print that annotation with the result. The value is that cost and
reproducibility become visible at the point of use instead of being inferred from
a config file.

### Why this is worth reviewing

Two runs of the same command can differ only if a model step ran. Today that has
to be read out of `janus.toml`. An eval report that names its own model steps is
also auditable without the config.

### Open questions

- Is the annotation per command or per stage, and where does it print?
- Does an offline run refuse, or run with the model steps skipped and say so?

### Where it would land

Reporting only. `janus status`, `janus scan`, `janus chunks` and the eval output.
No behaviour change, so it can land with any release.

---

### Note on all three

The source is a Python framework for building ontologies over relational
databases, published under Apache 2.0. Its stack is not a candidate: it needs a
database server, and this project stores its index as a derived local copy of
markdown files. Only the three ideas above were considered transferable. The
method it claims as its own, measuring the lift an ontology gives over no
ontology, is already pre-registered here in `docs/graph-trial.md`.
