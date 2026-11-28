# R3 — A query that requires the answer

> Branch: `r3-plan` (this document), then one branch per phase from `main`.
> Spec: §3.3, §6.3, §6.6, §7.2, §8.3, §11, §16.1.
> Evidence: the seven trials of 2026-11-19 on the owner's 2,607-document vault, a 22-question blind
> judge, and a keyword-mode comparator measured the same day.
>
> **Done when:** the questions that fail today reach the top three, without losing a question that
> passes today and without moving a canary. One lever, chosen by measurement, with the numbers in
> §12.

**Words used here.** **Stem**: the root form of a word, so `okrs`, `okr` and `okrs'` all become
`okr`. **Strict query**: a query that keeps only the documents that contain every term. **Relax
fill**: when the strict query leaves fewer than the minimum number of results, the remaining results
are taken from the ordinary ranking. **Blind judge**: a reader who grades whether a top three holds
an answer without knowing which system produced it.

## 0. Scope

**Decision: R3 changes how a query is matched. It adds no score, no weight and no new signal.**

The trials of 2026-11-19 measured seven levers on the same 22 questions. Six are dead. One passes
every bar, twice, under two independent readers.

| lever | result |
|---|---|
| date decay | no rank movement on the case |
| authority weights, ten rows | no row admissible; flattening lifts first place and loses the canaries |
| coverage blended into the score | 18 of 22, with a canary cost |
| graph expansion | 0 of 7 answers reachable in one hop; 96.5% of documents have no inbound link |
| journals archived or down-weighted | no gain; hiding them removes answers |
| strict query without stemming | 16 of 22: the filter drops the answering document on a suffix |
| **strict query on stemmed terms, document-wide** | **20 and 19 of 22, canaries intact, no regression** |

Baseline for every row: 16 of 22 in the top three, 10 at rank 1, five canaries at rank 1.

Two facts make the winner credible rather than lucky:

1. **The failures were word-form failures.** `okrs` against `okr`, `exposes` against `expose`,
   `committed` against `commit`. Each one alone dropped the answering document out of the strict
   filter. Stemming restored the document in seven of the 22 questions.
2. **A comparator that stems its index and requires all terms** scored 19 of 22 the same day with
   the same reader. Our engine now reaches the same number with the same mechanism, so the result is
   explained, not fitted.

### 0.1 In scope

1. **A stemmer in the tokenizer.** Snowball English, applied when a document is indexed and when a
   query is matched. This changes the on-disk term table, so `format_version` moves to 8 (§8.3).
2. **A strict query with a relax fallback.** A document-level filter: keep the documents that hold
   every query term; order them in the engine's ordinary order; fill from the ordinary list when
   fewer than a configured minimum survive.
3. **The measurement.** Both packets, the canaries, p50, and the 22-question blind judge, before and
   after each phase.
4. **The harness that measures all of it.** One command that dumps a top three per question, and one
   that turns graded files into counts, so a reader can reproduce every number in this plan.
5. **The record.** Which setting shipped, which was refused, and the numbers that decided.

### 0.2 Not in scope

| Item | Owner | Why |
|---|---|---|
| Embeddings | later | a comparator with local embeddings scored below the lexical one on the same questions |
| Chunk-level strict matching | never | measured: it loses canaries and the answering document (S1, S3) |
| Graph expansion | later | the vault has no link structure to expand over: 96.5% of documents have no inbound link |
| A re-rank of the same list | never | two attempts scored at or below the baseline |
| A rule that names one document or one folder | never | it does not generalise (R2b-7) |
| Q2 of the three real questions | owner | the question text and its expected document were never recorded |
| The five held-out questions as a blind set | owner | they are known now; they are a fourth recorded instrument, not a check |

### 0.3 Tooling this milestone depends on

**Decision: the measurement becomes a command in this repository, and it ships as its own PR
(R3-0).** Every number behind this plan was produced by hand, four times, in four formats, by
different readers. A number recorded in a thread is not evidence, and a format invented per run
cannot be compared.

Two design rules, both of which are easy to get wrong:

1. **The questions live outside the repository.** The harness reads a question file from a path the
   caller passes; a private question must never be committable by accident. The harness refuses a
   question file that sits inside this repository's tree.
2. **The harness measures; it does not judge.** It writes the bundles, keeps them anonymous, and
   turns grade files into counts. Deciding whether three documents answer a question is a judgment,
   and it stays with a reader, because that is the part no script can do.

The bundle directory follows the same rule (R3-16): a bundle carries the question text, so an `--out`
inside this repository's tree is refused too.

## 1. Dependencies

**One dependency: a Snowball English stemmer.** The choice is `rust-stemmers` (MIT, pure Rust, no C,
no `unsafe` in our use, deterministic tables).

| alternative | why not |
|---|---|
| write Porter2 ourselves | about 300 lines of table-driven code and its own bug surface; the crate is the same algorithm, reviewed and fuzzed elsewhere |
| a stemming model through embeddings | non-deterministic, and the measured failures are morphological, not semantic |
| a hand-written plural rule | `exposes`, `committed` and `recommended` are not plurals; the trial that used only a plural fold still failed |

The crate adds one line to `Cargo.toml` with the justification comment AGENTS.md §8.2 requires, and
the phase records its exact version.

## 2. Data model

### 2.1 Stemming (P1)

```text
index time:  body -> tokens -> stopwords dropped -> Snowball English stem -> term table
query time:  query -> tokens -> stopwords dropped -> Snowball English stem -> lookup
```

The stopword step is a named no-op: this engine has no stoplist, because the idf weighting in SPEC
§3.1 already discounts a common word (R3-19). Its position is recorded so a stoplist added later sits
before the length check and before the stem.

The stemmer is applied at the tokenizer boundary, so every reader that tokenises a document and
every reader that tokenises a query share one function. Nothing else in the pipeline changes: no
score, no weight, no clamp.

A stored index from `format_version` 7 holds unstemmed terms. It is rebuilt once, with a warning,
exactly as a `format_version` bump has always behaved (§8.3).

### 2.2 The strict query (P2)

```text
[search]
require_terms = "off" | "document"      default "off"      (see 2.3)
min_results = 3                        the fill threshold
```

With `require_terms = "document"`:

1. Rank every document as today.
2. Keep the documents whose own text contains every query term, after stemming. Stopwords are
   included: this engine has no stoplist (R3-19), so a question that says `when` requires `when` in
   the document.
3. Return them in the ordinary order.
4. If fewer than `min_results` survive, append documents from the unfiltered ordinary order until the
   count reaches `min_results`.

With `require_terms = "off"`, every result is byte-identical to today.

**The filter is not a score.** It removes documents from the answer; it never reorders the ones that
remain. That property is what distinguishes it from the two re-rank trials that failed.

### 2.3 Which default ships

Pre-declared, decided by the phase's own measurement (R3-8):

- If the repository packet holds top-1 ≥ 4/10 and top-3 ≥ 9/10 **with `require_terms = "document"`**,
  the shipped default is `"document"`.
- Otherwise the default stays `"off"`, and this repository's `janus.toml` sets `"document"` so the
  dogfood corpus keeps the measured behaviour. The private corpus sets it as an owner action.

## 3. Contracts

### 3.1 Stemming (P1)

**Case 1.1.** `okrs`, `okr` and `OKRs` produce the same stem. A query for `okrs` matches a document
that writes `okr`.

**Case 1.2.** A document and a query that share only a stem still match: `recommended` in a document,
`recommend` in a query.

**Case 1.3.** Two whole words that stem alike but mean different things stay one term, and the plan
records the collision rate: the phase reports how many distinct surface forms share each stem in this
corpus, and names the ten largest groups by count only. No content.

**Case 1.4.** `format_version` is 8. A read of an index at 7 refuses with one line naming both
versions and writes nothing; `janus index` rebuilds it once; the next read says nothing (§8.3). The
instrument is `tests/cli_index.rs::case_1_4_an_index_at_version_7_is_refused_once_and_rebuilt_once`.
A read never rebuilds itself: that is R2b's rule, and the existing test for version 2 pins it.

**Case 1.5.** `api` stays 1. No field changes type or name.

**Case 1.6.** A query with no stemmable term (punctuation, digits, a single stopword) behaves exactly
as it does today.

**Case 1.7.** `janus index --json`'s term count changes; the document, chunk and dated counts do not.
The instrument is the index receipt: `scan --json` reports no term count (R3-21).

### 3.2 The strict query (P2)

**Case 2.1.** With `require_terms = "off"`, every result and every `final` score is byte-identical to
the same query before the phase.

**Case 2.2.** With `"document"`, a document missing one stemmed query term never appears while
`min_results` documents are available, and appears once the fill is used.

**Case 2.3.** The order of the surviving documents equals their order in the unfiltered result list.

**Case 2.4.** A query of one term behaves the same in both modes, apart from the fill.

**Case 2.5.** A query whose every term appears in fewer than `min_results` documents returns
`min_results` results, and the fill is visible in `--explain` as a per-result flag: `explain.strict`
is `kept` for a survivor and `fill` for a filled row, and the field is absent when the mode is `off`
(R3-23).

**Case 2.6.** An unknown value for `require_terms` is a config warning and falls back to `"off"`, in
the same shape as R2b-2's decay mode.

**Case 2.7.** `min_results = 0` or a negative value warns and falls back to 3.

**Case 2.8.** Latency: p50 with `"document"` is no more than 1.20× the p50 with `"off"` on the
2,607-document corpus. The filter reads a term set per candidate, so this is a real risk, and the
phase measures it rather than assuming.

### 3.3 What must not change

1. `api` 1, and no exit code and no error code added.
2. The score of a document under `require_terms = "off"`, byte for byte.
3. The status gate, the tie-break order, and the supersession graph.
4. `format_version` stays 8 once it lands. A later change to the stemmer bumps it again.

## 4. Decisions

| ID | Decision | Why |
|---|---|---|
| R3-1 | Stem at the tokenizer boundary, not inside the scorer | one function, used by every reader of a document and of a query, so the two can never disagree |
| R3-2 | Snowball English, one crate, version pinned | `exposes`/`expose` and `committed`/`commit` are not plurals, and a hand-written rule failed in the trial |
| R3-3 | The filter never reorders | the two re-rank trials scored at or below the baseline; the filter's whole value is what it removes |
| R3-4 | Document-wide, never chunk-wide | a 1,800-character chunk splits a long document's terms; the chunk variant lost canaries and the answering document |
| R3-5 | The fill threshold is a number, not a rule | a query with no survivor must still answer; one number is visible and testable |
| R3-6 | `require_terms` ships `"off"` unless the repository packet holds with it on | a setting that helps one corpus and starves a small one must earn its default |
| R3-7 | The strict mode is visible in `--explain` | a filter that silently drops documents is indistinguishable from a recall bug |
| R3-8 | The default is decided by the packet's numbers in the phase, not before it | the rule is fixed here; the value is not |
| R3-9 | `format_version` moves to 8 | stored terms change meaning; an old index must rebuild once |
| R3-10 | The five known questions stay a recorded instrument, never a gate | knowing the answers makes them unfit to test a rule nobody tuned against |
| R3-11 | A stem collision is reported, not fixed | a trial cannot remove English ambiguity; the count is the evidence a reader needs |
| R3-12 | Nothing here names a document or a folder | the mechanism must work on a corpus we have never seen |
| R3-13 | The measurement ships as a command, in its own PR before the first code change | four hand-built formats produced numbers that cannot be compared, and a result in a thread cannot be re-run |
| R3-14 | The harness refuses a question file inside this repository | a private question must never become committable by accident |
| R3-15 | The harness never grades | a script can count a grade, not decide whether a document answers a question |
| R3-16 | The harness refuses an `--out` directory inside this repository | a bundle carries the question text, so an output directory in the tree is the same leak R3-14 names |
| R3-17 | C2's baseline is re-measured on the corpus of the day, and the bar does not move | a corpus that grows between milestones moves the number without a code change: the same instrument reads 4/10 and 9/10 at the R2b close and 5/10 and 8/10 on 2026-11-21, because documents joined and two old misses now sit at rank 4 |
| R3-18 | `Tokens` keeps the folded term in one buffer and the stemmed terms in a second, with ranges into the second | a stem changes a term's length, so a range into the folded text would not survive; two buffers keep `iter() -> &str` borrowed from `&Tokens` with no `unsafe` and no self-referential value |
| R3-19 | The stopword step in §2.1 is a named no-op | this engine has no stoplist (SPEC §3.1's idf weighting makes one unnecessary), and adding one would change every score — that is a different phase with its own measurement |
| R3-20 | The stemming rule is stated in SPEC §7.2, not §3.3 | §3 of SPEC has no §3.3; §7.2 is where the lexical layer and the tokenizer live, beside D20 |
| R3-21 | Case 1.7's instrument is `janus index --json`, not `janus scan --json` | `scan` reports no term count; the index receipt does, beside the document and chunk counts |
| R3-22 | The phase ships as two PRs and is over the phase ceilings: logic 330 / 250, tests 500 / 400 | one tokenizer serves both sides, so the rule, the format and every golden move together; the split at the seam keeps the first PR behaviour-free (223 / 83) and the second carries the evidence (107 / 417). The counter charges a deletion to logic and counts a golden move on both sides, which is 96 of the 500 |
| R3-23 | The strict marker is `explain.strict`, with the value `kept` or `fill` | one field names both outcomes; it is absent when the mode is `off`, so that payload stays byte-identical |
| R3-24 | The corpus file's `[search]` holds `require_terms` and `min_results`; a workspace file's `[search]` holds `archived_weight` and `allow_cross_corpus_links` | a corpus and a workspace are different files and never share a table, so the reused name cannot collide |
| R3-25 | R3-2 ships as two PRs, split at the declared seam: the keys first, the filter and fill second | the combined work is logic 298 / 200 and tests 338 / 300, over the phase ceiling; each PR is under it at logic 121 / 66 and 174 / 272, so the reviewer reads one reviewable unit at a time |
| R3-26 | The close records the blind judge per build, not per setting name, with two readers per build and the baseline re-measured on the corpus of the day | a one-question gap is the recorded noise, so a single reader's number cannot separate two settings; the baseline is dated because this milestone's own phase logs are corpus documents and they move the packet |
| R3-27 | `SPEC.md` §11 gains one paragraph naming the retrieval milestones and where they are recorded, not an `R3` entry between `R2b` and `M8` | §11 lists M0 to M8 and has never listed `R1`, `R2` or `R2b`; the plan's correction 5 named a placement that does not exist |

## 5. Phases

### Phase 0 — the eval harness (R3-0)

**Files.** `scripts/judge.sh` (the entry point and its guard), `scripts/judge/` (the counting),
`docs/eval-judge.md` (the protocol, one page), `tests/judge_harness.rs` (the fixture run),
`tests/fixtures/judge/` (a synthetic three-document corpus and a question file).

**Build.** Two verbs. `dump` runs the queries against a corpus and writes one bundle per question, in
the shared format: `qid`, the question, and three ranked vault-relative paths, with no system name
and no score. `count` reads one or more grade files and prints top-1, top-3 and the per-set numbers,
with the denominators. The guard refuses a question file, or an output directory, inside this
repository's tree.

**Tests.** A fixture corpus with three questions and known answers: `dump` writes three bundles of
three paths; `count` prints the expected counts for a hand-written grade file; the guard refuses a
question file under `docs/`, a symlink into the tree, and an `--out` inside the tree, and accepts a
question file in a temporary directory; a missing or empty question file is an error, not an empty
result.

**Accept.** One command reproduces tonight's baseline on a fixture, the counts match a hand-written
grade file, and the guard's refusal is covered by a test. No ranking change.

**Split seam.** `dump` first, `count` second. The guard belongs with `dump`.

### Phase 1 — the stemmer

**Files.** `src/tokenize.rs` (the stem step and the two buffers), `src/index/mod.rs` and
`src/index/build.rs` (the format constant and the reuse key), `src/index/store.rs` (the manifest
fingerprint and its reader), `src/search/mod.rs` (the query path), `src/engine.rs` (the cache-key
test's manifest), `Cargo.toml` (one dependency), `tests/tokenize.rs`, `tests/golden_scan.rs`,
`tests/snapshots/golden_search__*.snap`, `tests/cli_index.rs` (case 1.4), `tests/cli_search.rs`,
`tests/api_envelope.rs`, `tests/publish.rs` and `tests/config_freshness.rs` (the stored version
they name), `SPEC.md` §7.2 and §8.3. The original list named neither `src/index/store.rs` nor
`src/engine.rs`, and it did not name the five test files that state a format version; the first two
need a line each and the rest change one literal each.

**Build.** One stem function, used at build time and at query time. The format constant moves to 8.

**Tests.** Cases 1.1 to 1.7. Case 1.1 and 1.2 are the failing-first pair; both must fail on `main`
before the change.

**Accept.** A query for a surface form matches the other surface forms of the same stem; the packets
are re-measured and recorded; `format_version` reads 8.

**Split seam.** The stem function and its tests first; the index wiring and the golden compare
second. Split before the ceiling, not after.

### Phase 2 — the strict query

**Files.** `src/config.rs` (two keys and their warnings), `src/search/mod.rs` (the filter and the
fill), `src/search/facts.rs` and the `--explain` payload, `janus.toml` (commented keys),
`docs/corpus-config.md` (one section), `tests/search_strict.rs`, `tests/cli_search.rs`, `SPEC.md`
§7.2 and §16.1.

**Build.** The mode, the threshold, the warning, the explain flag.

**Tests.** Cases 2.1 to 2.8, with the latency case measured and recorded rather than asserted by a
stopwatch in a test.

**Accept.** `"off"` is byte-identical; `"document"` never reorders; the fill is visible; the
repository packet's numbers decide the default.

**Split seam.** Config and warnings first; the filter and the fill second.

### Phase 3 — the blind judge, and the record

**Files.** `docs/r3-breakdown.md` (§7, §8, §12), `SPEC.md` §11.

**Build.** Re-run the 22 questions through the merged build, write bundles, have two independent
blind readers grade them, and apply the rule in §7.

**Tests.** None added. The gates still run.

**Accept.** Every row of §8 carries a number and the instrument that produced it.

**Split seam.** None. One record.

## 6. Cross-cutting requirements

- The gates of `AGENTS.md`, including the Windows cross-check; the stemmer crate must compile there
  with no C toolchain.
- Deterministic tests: a fixed clock, fixture corpora, no sleep, no locale dependence.
- After each phase merges, rebuild the install and re-run the 22-question judge **through R3-0's
  command**, so every number in §12 names one tool and one format.
- The stemmer's output is part of the on-disk format. Any later change to it needs a
  `format_version` bump, and the plan says so in §10.

## 7. The instruments, and the rule

Four instruments, the same four as R2b, plus one that is recorded and never gates:

1. **The 22-question blind judge.** 22 questions, three documents each, two independent readers,
   grade A at rank 1, B at rank 2 or 3, C otherwise. Baseline **16 of 22** in the top three.
2. **The repository packet** `tests/eval/repo-ten.jsonl`: top-1 ≥ 4/10 and top-3 ≥ 9/10. It gates. The
   baseline is dated 2026-11-21 at 5/10 and 8/10 on the corpus as it stands (R3-17).
3. **The private packet**: ten questions, recorded beside C2 and never a gate.
4. **Five canaries**: every one must stay in the top three. This vetoes.
5. **The five recorded questions** of 2026-11-19: numbers recorded, never used to select.

**The rule, fixed before the numbers.** A setting is admissible only if all hold:

- **C1** the blind judge's top-3 is at least **18 of 22**;
- **C2** the repository packet holds 4/10 and 9/10;
- **C3** all five canaries stay in the top three;
- **C4** no more than one question that passes at baseline leaves the top three, and p50 stays under
  300 ms and under 1.20× the baseline.

Among admissible settings, the order is: judge top-3, then judge top-1, then the private packet,
then the smaller change. On a dead tie, `off` wins, because it is today's behaviour.

## 8. Definition of done

| # | condition | the number the close fills |
|---|---|---|
| 1 | The stemmer ships, `format_version` is 8, and an index at 7 is refused by a read and rebuilt once by `janus index` | 8 |
| 2 | The strict query ships, and its default follows §2.3's rule | **`off`**, because the repository packet read 2/10 and 7/10 with it on, below 4/10 and 9/10; this corpus opts in through `janus.toml` |
| 3 | The blind judge's top-3 reaches 18 of 22, from 16, confirmed by two readers | **16/22 and 17/22** — missed by one and by two |
| 4 | The repository packet holds 4/10 and 9/10, against a baseline dated 2026-11-21 at 5/10 and 8/10 (R3-17) | **2/10 and 7/10** with the shipped `off`; 2/10 and 8/10 with `document` — missed |
| 5 | The private packet is no worse than 3/10 and 6/10 | **3/10 and 5/10** — one below the record, recorded |
| 6 | All five canaries stay at rank 1 | **5 at rank 1** with `off`; 4 with `document` |
| 7 | No more than one passing question leaves the top three | **1 lost** with `off`; 2 and 3 with `document` |
| 8 | p50 stays under 300 ms, and under 1.20× baseline | **147.3 ms**, 0.98× baseline; `document` 147.7 ms, 0.985× |
| 9 | The stem-collision report exists, with the ten largest groups by count only | 56,719 stems, 6,212 shared (10.9%); ten groups 16, 14, 14, 14, 14, 14, 13, 13, 12, 12 |
| 10 | `api` 1, no code added, `cargo doc --no-deps` 0 warnings | 1 / 0 / 0 |

**The verdict, in one line.** The stemmer and the strict query both ship, the shipped default stays
`off`, and the milestone misses its two judge bars: C1 by one to two questions, C2 by two at rank 1
and two in the top three. `off` is admissible under C3 and C4 and `document` is not, so `off` ships.
The cause of the shortfall is recorded in §12 and named as the next lever.

Rows 3, 4 and 7 are the ones this milestone's own lever can move. Row 9 is a report, not a target.

## 9. PR plan and size budget

| phase | logic ceiling | estimate | test ceiling | estimate |
|---|---|---|---|---|
| R3-0 the eval harness | 250 | ~150 | 300 | ~180 |
| R3-1 the stemmer | 250 | ~150 | 400 | ~250 |
| R3-2 the strict query | 200 | ~120 | 300 | ~200 |
| R3-3 the record | 0 | 0 | 0 | 0 |

Each phase names its split seam and splits before its ceiling. Estimates run 2 to 3 times low on this
repository; the seams exist for that.

## 10. SPEC corrections

1. **§3.3.** State that terms are stemmed with Snowball English at index time and at query time, and
   that a stemmer change is a `format_version` event.
2. **§7.2.** State the strict query: what it keeps, what the fill is, and that it never reorders.
3. **§16.1.** Add `require_terms` and `min_results` with their defaults and their warnings.
4. **§8.3.** `format_version` is **8**, and an index at 7 rebuilds once.
5. **§11.** Add R3 between R2b and M8.
6. **§6.3.** No change: date detection is untouched.

## 11. Handoff

- **Embeddings stay parked.** The measured failures this milestone fixes are morphological. A
  comparator with local embeddings scored below the lexical one on the same 22 questions, and the
  question that needs semantics (`H5`) still fails after stemming.
- **The two questions without a single owner** (`P3`, `P10`) are a corpus task: one document should
  state each fact. That is writing, and it belongs to the vault owner.
- **M8** still inherits `watch`, mmap and cross-corpus supersession.
- **The local compare store**, kept outside this repository, holds four other systems, their data
  and every graded bundle. A later comparison should reuse it rather than rebuild it.

## 12. Implementation logs

### R3-0 — the eval harness

**Built.** `scripts/judge.sh dump` writes one shared bundle per question: `qid`, the question, and
three ranked vault-relative paths, with no system name, no score and no absolute path. `count` reads
one or more grade files and prints top-1 and top-3 with denominators, plus one combined line for
multiple sets; `--json` prints the same numbers. The guard resolves the question file and `--out`
through symlinks and refuses either inside this repository, and a `qid` must match
`[A-Za-z0-9._-]+`. `docs/eval-judge.md` documents both verbs, the three formats, the guard and one
worked example. Eight tests pin the fixture bundles, the count arithmetic and each refusal.

**Size.** logic 249 / 250, tests 300 / 300.

**Not done here.** Any ranking change and any grade. The harness never decides whether a document
answers a question (R3-15). The stemmer is R3-1, the strict query is R3-2, and the record is R3-3.

### R3-1 — the stemmer

**Built.** Every term is folded, length-checked and stemmed with Snowball English (`rust-stemmers`
1.2.0, MIT, pure Rust) at the tokenizer boundary, so the document path and the query path cannot
disagree (R3-1). `Tokens` keeps the folded term in one buffer and the kept terms in a second, with
ranges into the second, so `iter() -> &str` still borrows from `&Tokens` and `tokenize_into` keeps
both allocations across calls (R3-18). A term the stemmer shortens costs one allocation inside the
crate; a term it returns unchanged is borrowed, and no allocation happens anywhere else per term.
`Stemmer` gains `Snowball`: `Stemmer::code` is the reuse-key byte (0 none, 1 snowball) and
`Stemmer::name` is the manifest name, each defined once. `format_version` is 8 and an index at 7 is
refused by a read with one line and rebuilt once by `janus index`; the manifest still reads
`v1/none` without an error. `SPEC.md` records the rule in §7.2 and the format consequence in §8.3
(R3-20).

**Size.** Two PRs. The tokenizer rule alone: logic 223 / 250, tests 83 / 400. Selecting it, the
format bump, the cases and the goldens: logic 107 / 250, tests 417 / 400. Phase total **logic 330 /
250, tests 500 / 400**. The test overage is a 48-line golden move, counted on both sides; the logic
overage includes every deleted line in a test module, because the counter charges a deletion to
logic. See R3-22.

**Measured.** All three packets with `scripts/judge.sh`, both columns on the same corpus copy, old
binary and new. Grades are the mechanical one: the gold path at rank 1, 2–3, or neither.

| instrument | before | after |
|---|---|---|
| repository packet `tests/eval/repo-ten.jsonl` | top-1 5/10, top-3 8/10 | top-1 2/10, top-3 8/10 |
| private packet, 10 questions | top-1 3/10, top-3 6/10 | top-1 3/10, top-3 5/10 |
| five canaries | 5/5 at rank 1 | 5/5 at rank 1 |

Corpora: the repository copy 24 documents, 1170 chunks, 0 dated, terms 6769 → 4624. The private copy
2612 documents, 34622 chunks, terms 69519 → 56343. Both ran lexical only; the build has no embeddings
feature, so `alpha` is 0.0 and nothing here is a vector effect.

Cold index: repository 0.10 s → 0.23 s; private 3.71 s → 4.44 s. p50: repository 6 ms → 5 ms (50
runs); private 159 ms → 161.5 ms (30 runs), a ratio of 1.016, under the 300 ms and 1.20× bars.

**The bar is missed, and by this much.** C2 wants top-1 ≥ 4/10 and top-3 ≥ 9/10 and holds neither
column. The cause is in the same table: the term table shrinks by 32% on the repository corpus, so a
merged term's document frequency rises and its idf falls, and every BM25 score is reweighted through
`s_ref`. Three questions whose gold sat at rank 1 lost it — two moved to rank 2 and one left the top
three — and one question entered the top three, so top-3 stands still. Neither the winners nor the
losers are uniformly longer documents: one winner is a quarter the size of the document it passed.
On the private packet one question left the top three and none entered. The canaries, which veto,
hold at 5/5.

**Collision report (case 1.3).** Counts only; no stem and no word leaves this file.
2650 documents, 4,943,244 terms, 56,719 distinct stems. 6,212 stems (10.9%) carry more than one
surface form. The ten largest groups, by distinct surface forms: 16, 14, 14, 14, 14, 14, 13, 13, 12,
12. Ambiguity is reported, not removed (R3-11).

**Not done here.** The strict query and its two config keys (R3-2), any score, weight, authority,
decay, chunker or status change, `--explain`, and the 22-question blind judge (R3-3). The default
that follows from these numbers is R3-2's to decide against §2.3, not this phase's.

### R3-3 — the blind judge, and the record

**Measured.** Three builds on one copy of the private corpus, **2,614 documents** and 34,631 chunks:
the commit before R3, `off`, and `document`. Each build wrote 22 bundles with `scripts/judge.sh dump`,
`--intent current`, top three.
The 66 bundles were relabelled anonymously, mixed, and graded by four independent readers, two per
wave, who saw only the question and the three documents. No reader saw a setting name, a build name,
or another reader's grades. Grade A is rank 1, B is rank 2 or 3, C is neither.

| build | reader | top-1 | top-3 |
|---|---|---|---|
| before R3 | c | 10/22 | 15/22 |
| before R3 | d | 11/22 | 16/22 |
| `off` | a | 12/22 | **16/22** |
| `off` | b | 12/22 | **16/22** |
| `document` | a | 14/22 | **17/22** |
| `document` | b | 13/22 | **16/22** |

The two baseline readers disagree on one question's grade and one question's top-3 membership, which
is the judge noise this project already records: a one-question gap is never a win.

**C1 is missed.** The bar is 18 of 22. The best setting reads 17 under one reader and 16 under the
other. Against the baseline of the same two readers, the gain is one to two questions.

**C3 decides the setting, and C4 holds for `off` only.** `off` keeps all five canaries at rank 1 and
loses exactly one question per reader: C3 and C4 pass. `document` loses canary `C1` under both
readers and swaps two and three questions out of the top three: C3 and C4 fail. `off` is the only
admissible setting, which is also what §2.3 chose, so the two rules agree on the shipped value.

**C2, at the close commit.** The repository packet reads 2/10 at rank 1 and 7/10 in the top three
under `off`, and 2/10 and 8/10 under `document`, against 4/10 and 9/10. The number is dated
2026-11-21 against a 24-document corpus. It moves for a reason worth writing down: **this milestone's
own phase logs are corpus documents.** Every phase adds a section to this file, and this file competes
for the packet's questions. A packet number is only comparable at a stated document count.

**p50.** One corpus, warm, 30 runs, release build: before R3 150.0 ms, `off` 147.3 ms (0.98×),
`document` 147.7 ms (0.985×). Both settings sit under 300 ms and under 1.20×.

**Why the lever underdelivered.** The strict query requires **every** query term, and this engine has
no stoplist (R3-19). A question that says `when` requires `when`. Canary `C1` asks for the hard bans
on drafting writing; its gold document holds every content word and no `when`, so the filter drops
the document that ranks first without it. The same question with the function words removed returns
the gold document at rank 1 on the same corpus and the same build. The offline trial that scored 19
and 20 of 22 is not recorded in this repository, so this record does not claim which rule it used;
what it does claim is the local cause, measured on the shipped build. That cause is a matching rule,
not a score, a weight or a corpus.

**The next lever, one line.** Exclude function words from the strict set — a list, not a knob, and
measured on its own — and re-run this table before anything else changes.

**Not done here.** No code. This phase is the record: the numbers, the instruments, the cause, and the
open rows with an owner.

### R3-2 — the strict query

**Built.** `[search] require_terms` (`off` | `document`, default `off`) and `[search] min_results`
(default 3) are read from the corpus file. `require_terms = "document"` ranks every document as
before, keeps a document only when its own text holds every stemmed query term in any of its chunks,
and returns the survivors in the ordinary order. Fewer than `min(min_results, --limit)` survivors
means the fill appends from the unfiltered ordinary order, skipping rows already returned.
`--explain` marks each row `kept` or `fill` in `explain.strict` (R3-23); the field is absent with
`off`. An unknown `require_terms` value warns and falls back to `off`; `min_results` below one, or
not a whole number, warns and falls back to 3. The raw value is read as a signed TOML value first, so
`-1` is a warning and not a parse failure. The term evidence is collected only under `"document"`,
so the `"off"` payload stays byte-identical to the recorded one. The corpus `[search]` table and the
workspace `[search]` table are different files and never share a key list (R3-24).

**Size.** Two PRs (R3-25). The keys and their warnings: logic 121 / 200, tests 66 / 300. The filter,
the fill and the explain marker: logic 174 / 200, tests 272 / 300. Phase total **logic 295 / 200,
tests 338 / 300**.

**Measured.** Both columns on the same copies, one binary, grades mechanical: the gold path at rank
1, at 2–3, or neither.

| instrument | `off` | `document` |
|---|---|---|
| repository packet `tests/eval/repo-ten.jsonl` | top-1 2/10, top-3 8/10 | top-1 2/10, top-3 8/10 |
| private packet, 10 questions | top-1 3/10, top-3 5/10 | top-1 3/10, top-3 5/10 |
| five canaries | 5/5 at rank 1 and in the top three | 4/5 at rank 1 and in the top three |

Corpora: the repository copy 24 documents; the private copy 2,614 documents and 34,631 chunks. Both
ran lexical only. p50 on the private copy, 30 warm runs each, release build: `off` 145.4 ms,
`document` 148.0 ms, a ratio of **1.018×**, under the 1.20× bar and under 300 ms.

**The default.** The repository packet reached 2/10 and 8/10 with `"document"` on, below the 4/10
and 9/10 bar, so §2.3's second branch fired: the shipped default stays `"off"`, and this repository's
`janus.toml` sets `"document"` so the dogfood corpus keeps the measured behaviour. §7 C3 rejects a
setting that loses a canary, and `"document"` loses one; the two coexist because §2.3 chooses the
shipped default for users, while `janus.toml` is this corpus's opt-in and never ships to another
corpus. The private packet did not move. The canaries veto `"document"` as a shipped default: one of
the five left the top three with the mode on, while `"off"` kept all five at rank 1.

**The canary's cause, and why the mode is not inert.** The lost canary's question contains the
function word `when`, and its gold document does not. Because every query term is required, stopwords
included, the filter drops the document that ranked first without the mode; three notes that happen
to contain every function word take the top three. With the function words removed from the same
query, the gold document returns at rank 1 on the same corpus and the same build. A future stoplist
is a different phase with its own measurement (R3-19); R3-2 does not add one.

**Not done here.** Any score, weight, authority, decay, status-gate, supersession, tie-break,
chunker or tokenizer change. No new CLI flag: the mode comes from the corpus config. The 22-question
blind judge and the record are R3-3.

### R3 close, re-measured with the embedded build — 2026-11-22

**Why.** The R3 close graded a binary that was silently lexical only: `cargo install --path .`
builds the default feature set, and the `embeddings` feature is not in it. The numbers were real,
the artifact was not the product. The install recipe now fails unless the installed binary reports
`embeddings.available: true` (`scripts/install.sh`, PR #158).

**Corpus and build.** Vault copy of 2,704 documents and 35,766 chunks, `format_version` 8,
`index_sha` `2faca186…c33dac2`, built by `janus 0.2.1+format-8` with `AllMiniLML6V2`, alpha 0.5,
`require_terms = off` (the shipped configuration).

**Measured.** The same 22 questions, the same method as §7: bundles anonymised, two independent
readers, no reader saw a setting name or another reader's grades.

| build | top-1 | top-3 |
|---|---|---|
| lexical, R3 close (readers a and b) | 12/22, 12/22 | 16/22, 16/22 |
| **embeddings, this run (readers a and b)** | **13/22, 13/22** | **17/22, 17/22** |

The two readers agreed on the rank of all 22 questions, which is tighter than the one-question noise
recorded in §7.

**The five misses, and where the answering document ranks.** All five exist and are retrieved; none
is missing from the corpus.

| qid | answering document's rank | what the top three do instead |
|---|---|---|
| H3 | 4 | name the platform threshold, not the shorts goal |
| P5 | 7 | name a platform floor, not the year-end target |
| P4 | 8 | give the daily-log naming rule, not the work-record rule |
| P3 | 12 | name the cold-rule pattern, not the reason it fails |
| P10 | 33 | name the script's subject, not the defect |

**What this says about G1.** SPEC §2.1 asks for the active authoritative document in the top three
on 90% of a hand-labelled set: 20 of 22. The reader instrument reads 17. Every one of the five is an
ordering miss inside the top 33, so the gap is bounded and testable, not a recall problem.

**Not comparable: gold-path grading.** A gold-path check on the same corpus reports higher, because
it asks whether a named path is present rather than whether a reader accepts the document. The R3
record uses readers; a gold-path number is not a substitute and must be labelled as one.
