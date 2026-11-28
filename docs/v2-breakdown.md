# v2 — Rank on what the text says, not on how it is packaged

> Branch: `v2-plan` (this document only). No code.
> Spec: §3.2, §6.6, §7.2, §8.3, §9.1, §11, §15.
> Evidence: the 2026-11-28 reach run on the reference vault (2,815 documents, lexical build),
> recorded in `eval/privacy/reach-2026-11-28.md` (private) and
> `scripts/measurements/reach-2026-11-28.md` (public-safe), and `docs/r4-breakdown.md` §7.
>
> **Done when:** the 18-row bank reads **18 of 18** in corpus-vocabulary phrasing on the reference
> vault, `L12` ranks 1, the R4 **B** layer stays **12 of 12**, the six private rows stay **6 of 6**,
> and no row of the bank ranks worse than it did on 2026-11-28.

**Words used here.** **Reach**: the answering document is in the top 3 (R4's **A**). **Primary
target**: the first document a question files. **Owner-words**: the question as the owner wrote it.
**Corpus-vocabulary**: the same information need, phrased with words that occur in the answering
document. **Packaging multiplier**: a factor that reads metadata (type, title, date) rather than the
matched text. **Restatement**: a document that repeats a rule another document states.

## 0. What v2 is, in one line

**v2 makes the rank depend on what a document says and where it says it, instead of on its title
string and its frontmatter type.**

The 2026-11-28 run measured one cause for every miss it could explain: at the ceiling phrasing the
answering chunk is found, and then a multiplier that describes packaging moves it down. v2 removes or
bounds each of those.

```text
lexical   = BM25 over matched chunks, K1 = 1.2, B = 0.75        ── V2-4 makes both a knob
title     = 1 + w · rare-term coverage of the title            ── V2-1 ships w = 0.0
position  = 1 + w · proximity, then 1 + w · opening            ── V2-5 reads new format-9 positions
relevance = (alpha · semantic + (1 - alpha) · lexical) · title · position
authority = type_authority · status_factor                     ── V2-3 narrows the type table
decay     = f(date, type)                                      ── unchanged
final     = relevance · authority · decay · aggregate · corpus
```

Two more fixes sit outside the score: a symlinked file that is indexed twice (V2-2), and a
frontmatter-less `AGENTS.md` that the corpus config types as `note` (V2-2).

## 0.1 The measured basis, and one correction to it

| Bank (18 rows) | owner-words | corpus-vocabulary |
|---|---|---|
| `title_boost = 1.0` | **12 / 18** | 17 / 18 |
| `title_boost = 0.0` | **not measured** | **18 / 18** |

**Correction.** The brief for this plan read the two right-hand numbers as one bar of 18 / 18 in
owner-words. They are not. The run's third column was produced with the corpus-vocabulary phrasings
(`run-reach.py … corpus`, output `results-corpus-notitleboost.jsonl`); no run exists with owner-words
at `title_boost = 0.0`. Owner-words is 12 / 18 at the shipped default, and its value at 0.0 is
unknown. The owner's vault now runs 0.0, so closing that gap is one harness run, not a campaign
(**G1**). Do it first: every number below is read against that column.

**Where the six owner-words misses come from.** Ranks are from the same run.

| qid | owner-words | corpus-vocabulary | dominant cause |
|---|---|---|---|
| L2 | 41 | 3 | word choice |
| L5 | 42 | 3 | word choice |
| L10 | 43 | 1 | word choice |
| L11 | 39 | 2 | word choice |
| L9 | 6 | 2 | rank (6.7% score gap) |
| L12 | absent from top 50 | 4 | rank and word choice |

Four rows fail because the question and the document do not share words. No ranking lever fixes a
synonym. That is the single most important fact for the ruling in §9 **R0**: **the five items below
cannot reach 18 / 18 in owner-words on their own**, and a plan that promises it would be dishonest.
The vocabulary class needs the fuzzy and query-rewrite work parked as ideas I-8 items 2 and 3.

## 0.2 In scope, not in scope

| In scope | Phase | Size |
|---|---|---|
| `title_boost` product default, and a doctor note when a date-titled corpus is penalised | V2-1 | 1 day |
| A symlinked file indexed once; `AGENTS.md` typed by the documented `[paths]` rule | V2-2 | 1.5 days |
| The authority table narrowed, so a content win beats a packaging win (L12) | V2-3 | 1 day |
| BM25 `b` and `k1` exposed and swept on the vault (L9) | V2-4 | 1.5 days |
| Term positions in the index, `format_version` 8 to 9, and the scorer that reads them | V2-5 | 4.5 days |
| The close measurement on all five banks | V2-6 | 1 day |

| Not in scope | Owner | Why |
|---|---|---|
| Fuzzy term tolerance, query rewriting (I-8 items 2 and 3) | v3 | The four word-choice rows need them; neither is a ranking fix and both are additive layers |
| Role-aware authority by restatement detection | v2 queue, after V2-6 | It is the structural rule for L12, and it fires the wrong way on P1–P6 (reach run §5). It needs its own measurement, not a guess |
| Embeddings | unchanged | The parked trigger (I-7) is still unmet, and the run's misses are lexical |
| Graph expansion, decay changes, new intents | later | No measurement in the run points at them |
| A new write surface, a new CLI command | later | v2 is reach only |

## 1. V2-1 — The title boost becomes a measured default (1 day)

**Mechanism.** `relevance` is multiplied by `1 + w · title_coverage`, where coverage is the idf share
of the query's rare terms that occur in the document title, clamped at 2.0
(`src/search/mod.rs:938`). `w` is `[scoring] title_boost`, default 1.0, clamped to `[0, 1]`
(`src/config.rs:141`). A title stripped of a leading date cannot earn any coverage, so a date-titled
journal entry is capped at 1.0 while a document whose title restates the query reaches 1.39.

**Measured impact.** Turning the boost off: 17 / 18 to 18 / 18 in corpus-vocabulary. Three rows
improve (`L5` 3 to 1, `L9` 2 to 1, `L12` 4 to 2) and none worsens. The private six stay 6 / 6. Against
that: the boost's only other evidence is a fixture eval (`docs/m4c-breakdown.md` §7 item 5), on
documents with descriptive titles. No real-vault measurement ever showed it helping.

**Work.**

1. `DEFAULT_TITLE_BOOST` becomes 0.0, and the shipped `janus.toml` follows, with the measurement
   date in the comment (the reference vault already carries that edit).
2. `janus doctor` gains one scan-half check, `title_boost_penalty`: report the count of documents
   whose effective title holds no token after `strip_leading_date`. When the boost is on and that
   share exceeds 20% of the corpus, emit one warning that names the count and the setting.
3. Docs: `docs/corpus-config.md` §3, one paragraph: a vault of date-titled journals should keep the
   boost off.

**Why 0.0 and not a smaller weight.** The run measured two points, 0.0 and 1.0, and the gradient is
monotone in between: every row the boost touches moves the same way as the weight falls. A middle
value such as 0.3 would keep a packaging prior that no measurement supports, and would leave `L12`
at the mercy of the next authority change. Ship the measured end, keep the knob for a corpus that
needs it.

**A doctor check cannot see a query.** The `L12` pattern is per-result: the boost demoted a primary
source for one question. Doctor reads the corpus, not a result set, so the check above is a
corpus-level signal, and the per-result evidence stays where it already is: the `title_boost` field
in every `--json` row. Do not build a query-shaped doctor check.

**Acceptance.**

- The 18 rows read 18 / 18 in corpus-vocabulary on the reference vault, and owner-words is recorded
  (**G1**).
- The R4 B layer stays 12 / 12, and the private six stay 6 / 6.
- `janus doctor` on a fixture vault with date-titled documents emits one warning that names the
  count; the same vault at `title_boost = 0.0` emits none.
- No `format_version` change and no rebuild.

**Falsifier.** Any row worse than its 2026-11-28 rank at the phrasing where it passed. Then the
default stays 1.0 and the finding is recorded as vault-specific.

## 2. V2-2 — One file, one identity (1.5 days)

**Mechanism.** Two defects, both in the path layer, both visible in the run's boundary cases.

*The symlink.* `CLAUDE.md` is a symlink to `AGENTS.md`. The walk admits a file symlink whose target
is inside the corpus (`src/vault/mod.rs:520`), and identity then derives once per path, because
neither file declares an id and neither title matches the other. So one file becomes two documents
with two ids and identical content, and it holds ranks 2 and 3 of the `L1` ceiling run.

*The type.* The reference vault's `[paths]` table types its personal journal tree as `journal`, and
says nothing about `AGENTS.md`, so a frontmatter-less `AGENTS.md` lands on the `note` default at 0.90
instead of `spec` at 1.35. The repository's own `janus.toml` carries the rule;
`docs/corpus-config.md` §2 does not state it as the pattern it is.

**Measured impact.** No new pass. `L1`, `L2` and `L6` already answer in `AGENTS.md` and already pass.
The gain is quality: one freed result slot, and one authority step at rank 1. The dedupe also makes
the next measurement honest, because a duplicate identity distorts every count that follows.

**Work.**

1. One `fs::canonicalize` per admitted file symlink (they are rare), compared against a seen set of
   resolved targets. Keep the lexicographically first `rel_path`, skip the later one as
   `SkipReason::SymlinkDuplicate`, and add it to `SkipReason::ORDER` and the scan summary. Determinism
   holds because the walk sorts paths.
2. Reject the content-hash merge. A content hash is the move key of the identity ladder (§6.4), and
   two independent copies with identical bytes are deliberately two documents. A symlink is one file
   by definition, so skipping it decides nothing about a real copy.
3. `docs/corpus-config.md` §2 gains the rule as a named pattern: `AGENTS.md`, `CLAUDE.md`, `SPEC.md`
   and `README.md` at 1.35. The shipped `janus.toml` already has it.
4. `janus doctor` gains `untyped_doc_convention`: a frontmatter-less document whose name is one of
   those four, with no matching `[paths]` hint, is reported once with the line to add.

**Acceptance.** On a fixture vault, one symlinked pair yields one document and one
`symlinked_duplicate` skip; the scan summary counts it; the report is byte-identical across two runs.
On the reference vault the `L1` ceiling top 3 holds three distinct files. Doctor names the missing
`[paths]` line on the reference vault and stays silent once the line is added.

**Falsifier.** A document disappears from the index that is not a duplicate of an earlier path. The
walk change is then wrong and is reverted.

## 3. V2-3 — Authority stops out-voting content (1 day)

**Mechanism.** `final = relevance × authority × decay`, and `authority = type_authority ×
status_factor` (`src/score.rs:614`). The type table runs 0.85 to 1.50 (`SPEC.md` §6.6). On `L12`,
`spec` at 1.35 against `journal` at 1.00 is a 35% multiplier, while the answering journal entry has
the **highest raw lexical score of every candidate**: 0.5601 against 0.4870 for the digest that
restates the rule.

**The numbers as the test case** (ceiling phrasing, `--as-of 2026-12-01`, `title_boost = 0.0`):

| document | type (authority) | lexical | final | rank |
|---|---|---|---|---|
| the answering journal entry | journal (1.00) | **0.5601** | 0.5601 | 1 after the change |
| the digest that restates the rule | spec (1.35) | 0.4870 | 0.6574 | 1 today |
| the project plan draft | journal (1.00) | 0.4738 | 0.4738 | 3 |

The flip point is arithmetic: `0.5601 / 0.4870 = 1.1501`. **`spec` must fall below 1.1501 for
content to win here.** At `spec = 1.12` the digest reads 0.5454 and the journal entry is rank 1 by
2.6%.

**Options tabled, and the recommendation.**

| option | size | verdict |
|---|---|---|
| **Narrow the default table monotonically** (recommended): `decision 1.30, spec 1.12, principle 1.10, finding 1.05, journal 1.00, note 0.95, idea 0.90` | 1 day, code is data | Fixes L12 today. The map is monotone, so every order `facts` produces is preserved. No format change, no rebuild, reversible in one line |
| Role-aware authority: a chunk that restates another document's rule earns that document's authority | 2 to 3 days | The right long-term rule. Needs a cross-document near-duplicate pass, a per-chunk field, and a format slot. It also fires on the private tier: the distillation that answers five of six private rows is itself a restatement, so the same rule points the other way. Measure it; do not ship it blind |
| Demote restatements | same detector | Same objection, and it is one rule with two names. Rejected for v2 |
| Supersession-proximity tiebreak: prefer the document a digest cites | 1 day, if an edge exists | The run records no supersession edge between the digest and the entry, so the tiebreak cannot fire on the L12 case as measured. Needs authoring first, then a rule |

**Recommendation.** Take the narrow table now: it is one monotone remap, it is measurable in the same
run, and it buys the wall. Keep role-aware authority queued with `V2-6` as its decision point, and
say plainly in the record that a 2.6% margin is a prior correction, not a rule.

**Why the narrow table is safe.** A monotone map changes no ordering that reads `type_authority`
directly, and `facts` does exactly that. Status gating is a separate factor, so the R4 B layer cannot
move by construction. Decay is untouched, because half-life follows the type name, not the weight.

**Acceptance.** `L12` ranks 1 at corpus-vocabulary phrasing and `--as-of 2026-12-01`. `get_authoritative_facts`
on a fixture corpus returns the same document order before and after. All 18 rows keep A; the private
six stay 6 / 6; B stays 12 / 12. The score table above is reproduced within `1e-4` and the margin is
recorded.

**Falsifier.** A row worsens, or the margin falls under 1% (the corpus moves under the rule), or the
private tier loses a row. Then the table reverts and role-aware authority becomes the first lever.

## 4. V2-4 — Length normalization becomes a knob, then a measurement (1.5 days)

**Mechanism.** BM25 is `idf · tf · (K1 + 1) / (tf + K1 · (1 − B + B · dl / avgdl))` with `K1 = 1.2`
and `B = 0.75` as compile-time constants (`src/index/lexical.rs:30`, `:33`). `dl` is the chunk's
token count. Both constants are unchangeable without a build, so no vault can tune them and no sweep
can run.

**Measured impact, L9.** The answering daily journal entry scores 0.4132 lexical against 0.4409 for a
plan draft that restates the same limit in 20 of its 20 chunks: a 6.7% gap with the same content. The
primary target ranks 15 at the ceiling phrasing and 12 with the boost off. A passes today only because
a standing-facts digest restates the limit at rank 2. The rule sits in one chunk of a 21-chunk
document; the plan repeats it everywhere.

**Work.**

1. Add `[scoring] bm25_b = 0.75` and `[scoring] bm25_k1 = 1.2`. Validate each: finite, `b` in
   `[0, 1]`, `k1` in `(0, 3]`; warn and fall back to today's value otherwise. Pass them into
   `score_query`. Query-time only: no format change, no rebuild.
2. Run one pre-declared sweep on the reference vault: `b ∈ {0.75, 0.5, 0.25}` × `aggregate ∈ {max,
   max_plus_top, coverage}`, nine cells, the same 18 rows.
3. Pick by a rule fixed before the run: the smallest change from today that puts the `L9` primary
   target in the top 3 at corpus-vocabulary phrasing with no row worse. Prefer an `aggregate` change
   (configuration only) over a `b` change (a new knob) when both qualify.
4. Ship the winning cell. If no cell qualifies, ship nothing and record the wall as a positions
   problem (V2-5).

**Acceptance.** The chosen cell is named in the record with its nine-cell table. All 18 rows keep A,
primary-in-top-3 at corpus-vocabulary phrasing does not fall below 16 / 18, the private six stay
6 / 6, and the index is untouched.

**Falsifier.** No cell reaches `L9` without dropping another row. Then v2 ships the two knobs and no
new default, and the length wall is closed by V2-5's density signal or not at all.

## 5. V2-5 — Term positions in the index, format 8 to 9 (4.5 days, two PRs)

**Mechanism.** A posting is `{ chunk, tf }` (`src/index/mod.rs:442`). The index knows that a term
occurs in a chunk and how often, and nothing about **where**. So the scorer can only reward presence,
and presence is what lets a plan draft that repeats a rule across 20 chunks beat the journal entry
that states it once.

**What format 9 stores.**

| field | shape | why |
|---|---|---|
| `Term.positions: (u32, u32)` | a half-open range into the new byte stream | Postings are already contiguous and chunk-ascending per term, so one range per term covers every posting's run |
| `positions: Vec<u8>` | LEB128, per token: `position − previous_position + 1`; `0` closes a posting's run | A token position is 1-based, so `0` is a free separator, and a run's first token carries its absolute position + 1. About one byte per token |
| `ChunkMeta.tokens` | unchanged | Already `dl`; validates the run's last delta |

Validation on load: every term range is in bounds and ascending; no trailing bytes; each run's deltas
sum below that chunk's token count.

**Size and rebuild cost.**

| cost | measure | ceiling |
|---|---|---|
| index size | 36,928 chunks on the reference vault; about one byte per token, plus 8 bytes per distinct term | ≤ 1.6× the format-8 `index.bin`; report the measured value |
| one rebuild per vault | automatic on the first read after upgrade, with the existing warning, no data lost (§8.3) | wall time recorded on the reference corpus |
| query time | one extra decode pass over the matched postings only | reported, not gated |

**Scoring, in a second PR, one signal at a time.**

1. **Proximity**: the query's content terms inside a window of `W` tokens multiply the chunk score by
   `1 + w · share`, capped at 1.25, reported beside the other factors. This is the signal I-8 item 1
   names as impossible on format 8.
2. **Opening**: a matched content term in the first `N` tokens of a chunk earns the same shape of
   bonus. This is the honest replacement for the title boost: it reads the text instead of the title
   string, so a journal entry that opens with its decision stops being penalised for its filename.

Each signal ships only with a measured gain and its weight recorded. Do not ship both in one PR.

**Why v1 shipped without this.** Three reasons, all still true.

1. R4's bar was unmet at the reach ceiling (10 of 12), and the project rule is that a lever with no
   measured need does not start.
2. A format bump forces a rebuild in every vault. That cost needs a measured justification, and a
   week ago the run that supplies it did not exist.
3. Positions only help where the words already match. They fix rank, not vocabulary, so they were the
   wrong first lever while the claim was unproven. The 2026-11-28 run now proves the matching half:
   at the ceiling phrasing the answering chunk is found on every row, and the two failures hold the
   highest raw lexical scores in their own result sets.

**Acceptance.** Format 9 is refused by a format-8 binary with the documented code, and a format-9
binary rebuilds a format-8 vault in place. Index growth and rebuild time are recorded within their
ceilings. Corpus-vocabulary stays 18 / 18, primary-in-top-3 rises to at least 17 / 18 at that
phrasing, `L12` stays rank 1, the private six stay 6 / 6, B stays 12 / 12. Owner-words total is
reported against its **G1** baseline with no row worse.

**Falsifier.** Index growth over 1.6×, or a rebuild time that a daily user would notice, or a row
worse. Then the format change is reverted, and the record says so.

## 6. V2-6 — The close measurement (1 day)

One run, one record, five banks, on a binary whose commit is recorded and on the vault as it stands.

| bank | bar |
|---|---|
| 18 rows, corpus-vocabulary | **18 / 18** (gate) |
| 18 rows, owner-words | reported against the **G1** baseline; no row worse (gate) |
| private six, both phrasings | **6 / 6** (gate) |
| private six without the distillation | ≥ 1 / 6 owner-words and ≥ 2 / 6 corpus-vocabulary (gate) |
| R4 **B**, 12 rows | **12 / 12** (gate) |
| R3 22 rows, `require_terms = "document"` | **20 / 22** (gate) |
| canaries | **5 / 5** (gate) |
| primary-in-top-3, corpus-vocabulary | ≥ 16 / 18 today, ≥ 17 / 18 after V2-5 (report) |

The without-distillation row is the one that keeps this honest. The run showed the private tier reads
6 / 6 through one distillation written from the same session and 1 / 6 without it. A v2 that raises
that number by making summaries rank better has not fixed recall, so the number must be watched beside
the headline.

## 7. PR plan and size budget

| Phase | What | Logic lines | Days |
|---|---|---|---|
| V2-0 | This plan, reviewed, merged | 0 | 0 |
| V2-1 | Boost default 0.0, doctor corpus check, docs | ~80 | 1 |
| V2-2 | Symlink dedupe, `[paths]` pattern, doctor note, docs | ~120 | 1.5 |
| V2-3 | Authority table narrowed, docs, score table re-measured | ~10 | 1 |
| V2-4 | `bm25_b` / `bm25_k1` knobs, nine-cell sweep, one pick | ~90 | 1.5 |
| V2-5a | Format 9 storage: encode, decode, validate, goldens | ~350 | 2.5 |
| V2-5b | Proximity, then opening: scorer, weights, reporting | ~250 | 2 |
| V2-6 | Close measurement and record | 0 | 1 |
| — | **Total** | ~900 | **10.5** |

Every phase is one branch, one PR, from `main` after the previous merge, and inside the 600-logic-line
ceiling. Phases 1 to 4 are independent and may merge in any order. V2-5 needs 5a before 5b.

## 8. Risks

| risk | effect | guard |
|---|---|---|
| The 2.6% L12 margin is thin | A digest edit reverses the row | The score table is a golden; V2-6 reports the margin |
| Positions cost more than 1.6× | Every vault pays it | The ceiling stops the phase before merge |
| The sweep overfits nine cells to one vault | A default that does not generalise | Pick the smallest change; record every cell, not just the winner |
| Owner-words stays near 12 / 18 | The bar reads unmet at close | Ruling R0 fixes the bar to what the mechanism can move, and names the v3 work |
| A restatement rule demotes the private distillation | 6 / 6 falls | Not in v2; its trigger and falsifier are written in §3 |

## 9. Owner rulings

| # | ruling | accept means | reject means |
|---|---|---|---|
| **R0** | **The bar.** Gate on 18 / 18 corpus-vocabulary, no row worse than 2026-11-28, and the gates in §6. Owner-words is reported, not gated. | v2 can close as complete on evidence it can produce | Owner-words 18 / 18 stays the gate, and v2 cannot close without fuzzy matching or query rewrite; add one of them to scope, about 3 more days |
| **R1** | Ship `title_boost = 0.0` as the product default, keep the knob, add the doctor corpus check. | The measured best setting becomes the shipped one | The default stays 1.0 and the reference vault keeps a local override; the run's finding does not reach other users |
| **R2** | Dedupe a symlinked file in the walk, and document the four untyped path rules that every agent vault needs. | One file holds one slot, and the pattern reaches other vaults | Duplicates stay, and every count on a symlink-heavy vault overstates reach |
| **R3** | Narrow the default authority table to the monotone set in §3, `spec = 1.12`. | `L12` ranks 1 today, in one line of data | `spec` stays 1.35 and role-aware authority becomes the first lever, 2 to 3 more days with no guarantee |
| **R4** | Expose `bm25_b` and `bm25_k1`, run the nine-cell sweep, ship the smallest winner or nothing. | One pre-declared measurement decides the length wall | The constants stay fixed, and the L9 length wall waits for V2-5 or never closes |
| **R5** | Bump the format to 9 for term positions, in two PRs, with the size and rebuild ceilings as gates. | Ranking can read where a term occurs, and the vocabulary floor has a structural fix | v2 closes with four small fixes and no format change; the owner-words floor stays where it is |
| **R6** | Confirm what stays out: fuzzy terms, query rewriting, restatement detection, embeddings. | v2 stays at 10.5 days | Any one enters scope, and the total moves by 2 to 3 days each |

**One recommendation.** Accept R0 to R6 as written. R0 is the one that needs a decision, not a
rubber stamp: it trades a headline number for a bar the mechanism can actually reach, and it names
the work that would earn the headline instead of implying v2 does.

## 10. Not measured, and not claimed

- A reader. Every number here is a rank. R4's **C** and **D** are still open.
- Semantic ranking. The run used a lexical build, so `alpha = 0` throughout.
- The vault after V2-1. Owner-words at `title_boost = 0.0` has never been run (**G1**).
- Any claim that these five items reach 18 / 18 in owner-words. Four of six misses are word-choice
  failures, and no item in §1 to §5 addresses them.

## 11. Implementation logs

Empty. A phase writes its log here when it merges: what changed, the numbers, the size, and what was
deliberately left out.
