# R2b — Why a stale document wins

> Branch: `r2b-plan` (this document), then one branch per phase from `main`.
> Spec: §6.3, §7.2, §16.1, §11 (R2 done).
> Evidence: the R2 calibration of 2026-11-14 on a 2,575-document corpus, and the three-question
> test of the same date.
>
> **Done when:** the stale document that ranks first for two of three real questions stops
> winning. The rule below decides whether that is the date rule, the timeless rule, or neither.
>
> **Amended 2026-11-18 (R2b-4).** R2b-1 to R2b-3 are closed: the date rule and the `age` mode
> shipped, and the calibration kept today's setting. The calibration also found the real lever:
> authority, 1.50 against 1.00, with the word match 48% the other way (§12 R2b-3). This amendment
> adds the authority sweep, its rows, its rule, and the close. §5, §7 and §8 gain a subsection
> each. The old text stays as history: it is not rewritten.
>
> **Review posture: fast.** One round per PR. P0 and P1 resolve in the same PR. P2 becomes debt
> with an owner and a reviewable date.

**Words used here.** **Undated**: a document whose `date` resolves to nothing. **Argmax**: a
document's score is its best chunk's. **Canary**: a question whose answer must not move.
**Held-out**: a question not used to tune, graded once at the end.

## 0. Scope

**Decision: R2b changes what a missing date means. It adds no tool and no new signal.**

Measured on 2,575 documents: an undated `decision` ranks first for two of the owner's three
questions. It wins with lexical 0.367 against a rival's 0.545. Two causes stack:

| cause | measured |
|---|---|
| **the type is `timeless`** | `decay()` returns 1.0 for a timeless type before it reads the undated rule (`src/score.rs:621`), and `decision` is timeless, so no undated rule can touch it |
| **the type weight is 1.5** | against 1.00 for the `finding` that should win; the word gap is 48% in the other direction |
| a date in the middle of a filename was invisible | only a prefix date was read; fixed by R2b-1 |

| item | state today | evidence |
|---|---|---|
| the undated rule | `median` or `none` | `[decay] undated` (§16.1) |
| a date anywhere in the stem | not read | prefix only (§6.3) |
| `date_source` values | `filename`, `folder`, … | `scan --json` |
| the three-question test | Q3 rank 19, Q1 A, Q2 C | R2 close-out |

### 0.1 In scope

1. **Candidate A — read a date where it is written.** **Shipped** in R2b-1: a full `YYYY-MM-DD`
   inside a file stem, with `date_source: filename_inner`.
2. **Candidate C — a decision fades slowly instead of never.** `timeless_types` without
   `decision`, and `[decay.by_type] decision = 1095` days. Supersession already retires a decision;
   immortality adds nothing but a stale document that outranks fresh work. **Refused in R2b-3:** C
   is inert on the case, because the winning document is two days old and a 1095-day half-life
   leaves decay at 0.9956. The gap is authority, 1.5 against 1.00, not age (§12 R2b-3).
3. **Candidate B — a missing date can mean old.** `[decay] undated = "age"` with
   `undated_age_days`, default 365. Useful only if C ships: without C, the document that wins is
   timeless and never reads the rule. **Measured in R2b-3:** admissible, and kept as an opt-in
   mode; the default stays `median`.
4. **The measurement.** Four rows: today, C, B and B+C, with A already shipped. The rule is in §7.
5. **The record.** Which combination shipped, which was reverted, and the numbers that decided.
6. **Candidate D — compress authority.** Move `[authority] decision` down and the answering
   document's type up, by config alone, and measure each row. This is the lever R2b-3 named, and
   it is the only lever left in this milestone. Rows and rule: §7.1.

### 0.2 Not in scope

| Item | Owner | Why |
|---|---|---|
| Embeddings | later | the packets measure one wording failure in ten |
| Frontmatter values as searchable text | later | it changes the index format |
| The funnel document's fragmentation | a corpus task | writing, not code |
| The chunk-ordinal inconsistency | its own PR | a report bug |
| A per-folder or per-document exception | never | a rule that names one document does not generalise |

### 0.3 Why three phases

| Phase | Unit | Why it is one reviewable change |
|---|---|---|
| R2b-1 | date detection | a parser change and its provenance, measured |
| R2b-2 | the `age` mode | one config key and one branch in the decay input |
| R2b-3 | the calibration | the numbers, the rule, the default |

## 1. Dependencies

None.

## 2. Data model

### 2.1 Date detection (A)

```text
1. A prefix date wins: YYYY-MM-DD, YYYY-MM, YYYY, or a quarter, as today.
2. Else the last full YYYY-MM-DD in the stem wins, with date_source = "filename_inner".
3. Else the folder rules apply, as today.
```

Only a full `YYYY-MM-DD` counts inside the stem. A bare year or a month is too easy to confuse
with a version or a range. A document that gains a date keeps its old source in `scan --json`'s
`by_source` count under the new key, so the change is countable.

### 2.2 The decision half-life (C)

```text
[decay]
timeless_types = ["spec", "principle"]          decision removed
[decay.by_type]
decision = 1095                                  three years, replacing "never"
```

A fresh decision still wins: 1.5 authority against 0.9 for a note, even at full decay. A decision
three years old scores `0.5 · 1.5 = 0.75`, so fresh work can overtake it. A superseded decision is
still gated out of `current`, unchanged. This is a config default plus a SPEC correction; it needs
no new code.

### 2.3 The `age` mode (B)

```text
[decay]
undated = "median" | "none" | "age"     default "median"
undated_age_days = 365                  used only by "age"
```

`"age"` gives an undated document an age of `undated_age_days`, so it decays like a document of
that age. `"median"` and `"none"` are unchanged.

## 3. Contracts

### 3.1 Date detection (P1)

**Case 1.1.** `2026-11-11-audit.md` keeps `date_source: filename` and the same date. A prefix
date is never re-read by the new rule.

**Case 1.2.** `audit-2026-11-11.md` gains `date: 2026-11-11` and `date_source: filename_inner`.

**Case 1.3.** `audit-2026-11-11-final-2026-12-01.md` takes the **last** full date, `2026-12-01`.

**Case 1.4.** `audit-2026-11.md` and `audit-2026.md` gain nothing: only a full date counts inside
the stem.

**Case 1.5.** `2026-11-11` in a folder name is not read; the folder rules are unchanged.

**Case 1.6.** A document whose frontmatter declares a date keeps it. The file name never overrides
frontmatter.

**Case 1.7.** `scan --json` gains `by_source.filename_inner`, and `dated + undated` still equals
the document count.

### 3.2 The decision half-life (P2)

**Case 2.6.** With C, a fresh `decision` still outranks a fresh `note`: `1.5 · 1.0` against
`0.9 · 1.0`.

**Case 2.7.** A three-year-old `decision` decays to `0.5`, so its `final` is `0.75` of its fresh
value, derived by hand from `exp(-ln2 · 1095 / 1095)`.

**Case 2.8.** A `superseded` decision is still absent from `current` and present under `history`.
The gate does not depend on decay.

**Case 2.9.** `spec` and `principle` stay timeless; only `decision` moves.

### 3.3 The `age` mode (P3)

**Case 2.1.** With `undated = "age"` and `undated_age_days = 365`, an undated document's decay is
`exp(-ln2 · 365 / half_life)`, derived by hand in the test.

**Case 2.2.** With `undated = "median"`, every score is byte-identical to today.

**Case 2.3.** `undated = "age"` with a negative or zero age is a config warning and falls back to
`median`.

**Case 2.4.** A dated document is unaffected by the mode.

**Case 2.5.** `--decay-half-life` and a timeless type still win over the mode.

### 3.4 The calibration (P4)

**Case 3.1.** The rule in §7 is applied to the four combinations: none, A only, B only, A and B.

**Case 3.2.** The winning combination is the shipped default, and the losing ones' numbers are
recorded in the phase log.

**Case 3.3.** The held-out questions are graded once, after the choice, and reported.

### 3.4 What must not change

1. `api` 1, no code and no exit code.
2. A dated document's score under `median`, without C.
3. The tie-break order, and the status gate.
4. The three-question test's Q1 grade.

## 4. Decisions

| ID | Decision | Why |
|---|---|---|
| R2b-1 | A prefix date wins over a stem date | The prefix is the documented convention, and a stem date must not rewrite an old reading |
| R2b-2 | Only a full `YYYY-MM-DD` counts inside a stem | A year or a month is too easy to confuse with a version or a range |
| R2b-3 | The last full date wins when a stem holds two | A renamed document usually carries its newest date last |
| R2b-4 | A new `date_source` value, not a silent change | The change must be countable, and a reader must see where the date came from |
| R2b-5 | `age` is a third mode, not a new default | The rule measures it before it ships |
| R2b-6 | The age is in days, next to its mode | One place to look; a bare number detached from its mode invites a wrong reading |
| R2b-7 | A registry that names one document is refused | It does not generalise, and it hides the real cause |
| R2b-8 | `format_version` moves to 7 | A stored date's meaning changed: an old index keeps the old dates because no trigger fires, while `scan` re-parses, so the two can disagree |
| R2b-9 | A stem date feeds decay and identity, never `effective_from` | A date in a name can be a deadline, not an authored date; anchoring valid time to it can drop a document out of `current` |
| R2b-10 | C is a config default, so it needs no code | The half-life is data; only the default and the SPEC sentence change |
| R2b-11 | The authority sweep changes one setting per row | A row that moves two settings cannot say which one moved the rank |
| R2b-12 | A shipped weight is a default, not a corpus exception | A weight that names one document or one folder does not generalise (R2b-7) |
| R2b-13 | The canaries decide C, and they also gate D | A rank gain that costs a canary is not a gain: the sweep must not trade an answer for a rank |
| R2b-14 | A second round runs only on the grid in §7.1 | A row chosen after the numbers are seen is not a measurement, it is a preference |
| R2b-15 | The close grades the three real questions again, whatever the verdict | A verdict with no fresh case number is a claim, not evidence |
| R2b-16 | An `[authority]` row needs no rebuild | The section is read per call and sits outside the config hash, so a weight reaches the next query; the earlier text that said "index time" was wrong |
| R2b-17 | C2 is a guardrail on this corpus, not evidence for the sweep | Every document here resolves to `spec`, so neither row key reaches a score, and the packet reads the same at every row |

## 5. Phases

### Phase 1 — date detection

**Files.** `src/vault/resolve.rs` (the date ladder), `src/document.rs` (the source), `src/scan.rs`
(the counts), `tests/date_ladder.rs`, `tests/golden_scan.rs`, `SPEC.md` §6.3.

**Build.** The stem rule, the new source, the count.

**Tests.** Cases 1.1 to 1.7.

**Accept.** A prefix date is unchanged; a stem date is read; `by_source` reconciles.

**Split seam.** The ladder first; the report fields second.

### Phase 2 — the `age` mode

**Files.** `src/config.rs`, `src/score.rs` (the decay input), `src/main.rs` (the config warning
plumbing if needed), `tests/scoring_decay.rs`, `janus.toml` (a commented key).

**Build.** The mode, the age, the warning.

**Tests.** Cases 2.1 to 2.5.

**Accept.** `median` is byte-identical; `age` is hand-derived.

**Split seam.** The config key first; the scorer branch second.

### Phase 3 — the calibration

**Files.** `docs/r2b-breakdown.md`, `SPEC.md` §6.3 and §16.1, one test pinning the chosen default.

**Build.** The four combinations, the rule, the record.

**Tests.** Cases 3.1 to 3.3, measured.

**Accept.** The rule's verdict is applied, and the losing numbers are written down.

### Phase 5 — the authority sweep (R2b-5)

**Files.** `docs/r2b-breakdown.md` only: the rows table in §12 R2b-5.

**Build.** No code and no config change. Seven rows of `[authority]` on a copy of each corpus,
run on the four instruments of §7, graded by the rule in §7.1.

**Tests.** None. The measured numbers are the deliverable.

**Accept.** Every row has a number per §7.1, the instrument is named per column, and the verdict
follows from the rule as written.

**Split seam.** The private corpus first; the repository packet second. Both land in one record.

### Phase 6 — ship or refuse the weights (R2b-6)

**Files.** `src/config.rs` (the default table), `janus.toml`, `SPEC.md` §6.6, the config tests that
pin a default weight, the three `tests/snapshots/golden_search__*.snap` files whose results are all
`type: decision`, `docs/r2b-breakdown.md`.

**Build.** The chosen row becomes the default: the code table, the corpus config and the SPEC
sentence move in one PR. A refusal changes no setting, and the PR records why.

**Tests.** One test pins every shipped weight, derived by hand. A re-blessed snapshot is allowed
only with its three new scores recorded in §12 R2b-6. `cargo test --all-targets` must stay green.

**Accept.** A shipped weight is visible in the `type_authority` field of `search --json --explain`
for a fixture of each changed type, and no other default moved. `scan --json` carries no weight and
is not the check.

**Split seam.** The code table and its test first; the SPEC sentence second.

### Phase 7 — the close (R2b-7)

**Files.** `docs/r2b-breakdown.md` §8.1 and §12.

**Build.** Re-run the three real questions at the merged build, grade them again, and fill one
number per row of §8.1.

**Tests.** None added. The gates still run.

**Accept.** Every row of §8.1 carries a number and the command or instrument that produced it. A
missed row says why, and names who closes it.

**Split seam.** None. The close is one record.

## 6. Cross-cutting requirements

- The gates of `AGENTS.md`.
- Deterministic tests: a fixed clock, fixture corpora, no sleep.
- After each phase merges, rebuild the install and re-run the three questions.

## 7. The evaluation packet, and the rule

Four instruments, fixed before the work starts:

1. **This repository's ten questions** (the repository packet): `tests/eval/repo-ten.jsonl`.
   Baseline top-1 4/10, top-3 9/10. **It sets C2.**
2. **The private packet**: ten questions outside this repository. Baseline top-1 3/10, top-3 6/10,
   measured 2026-11-14. **It is recorded beside C2 and never gates a row.**
3. **The three real questions**, outside this repository: Q1 grade A, Q2 C, Q3 C at rank 19.
4. **Five canaries**, outside this repository: answers whose document is a `decision`, `spec` or
   `principle`, and that must stay in the top three. They decide C.

**The rule, fixed before the numbers.** A combination is admissible only if all of these hold:

- **C1** the Q3 case is in the top three;
- **C2** the **repository** packet (`tests/eval/repo-ten.jsonl`) holds top-1 ≥ 4 and top-3 ≥ 9.
  The private packet is not graded here: its numbers are recorded beside C2 as evidence, so a
  private grade can neither admit nor reject a row.
- **C3** all five canaries are in the top three. **This is the bar that decides C**: if one canary
  drops, immortality earns its place and C is refused;
- **C4** p50 stays under 300 ms.

The private packet is **evidence, recorded, not a veto**: R2 made it supplementary and R2b keeps
that rule, because one grade of noise on ten questions must not reject a right setting.

Among the admissible rows, choose the best numbers in this order: **Q3 rank, then the private
packet's top-1, then the repository packet's top-1**. On an exact tie, the smallest change wins,
which prefers a config default over code. If no row is admissible, keep today's setting and say
so.

### 7.1 The authority sweep's rows (fixed before the numbers)

One setting moves per row (R2b-11), measured against that corpus's own `janus.toml`. Rows A1 to A3
move `[authority] decision` down, with everything else fixed. Rows A4 to A6 move `[authority]
finding` up, with `decision` fixed: `finding` is the type of the document that answers the case, and
the private corpus sets it to 1.00 while the repository default is 1.10. So A4 changes nothing on
the repository copy, and the record says so.

| row | `decision` | `finding` | settings changed |
|---|---|---|---|
| A0 today | as shipped | as shipped | 0 |
| A1 | 1.30 | as shipped | 1 |
| A2 | 1.20 | as shipped | 1 |
| A3 | 1.10 | as shipped | 1 |
| A4 | as shipped | 1.10 | 1 in the private corpus, 0 in the repository |
| A5 | as shipped | 1.20 | 1 |
| A6 | as shipped | 1.30 | 1 |

**Round one is those seven rows.** If no row **is admissible**, round two is allowed, and it is this
exact grid and nothing else (R2b-14): `decision` 1.10 with `finding` 1.10, 1.20 and 1.30. A
round-two row changes two settings in the private corpus and one in the repository, so it loses every
tie.

**Instruments per row.** The case (`--intent current`, rank and `final` of the answering document),
the private packet, the five canaries, the repository packet and p50. The private packet and the
canaries are measured in the private project; the repository packet is measured on a copy of this
repository. `[authority]` is read per call and sits outside the config hash (R2b-16), so a weight
reaches the next query with no rebuild. The sweep's runs rebuilt per row before this was known,
which cost time and changed nothing.

**C2 cannot reject a row of this sweep (R2b-17).** This repository holds 22 documents, every one
resolved to `spec`, because `[paths]` types the plan files and `tests/fixtures/**` is excluded. No
row key reaches a document, so the packet's numbers read the same at every row. C2 still runs, as a
guardrail against a regression, and it is recorded as a guardrail, not as evidence that a row won.
The third ordering key is a constant for the same reason.

The **rule** is §7's, unchanged: C1, C2, C3, C4, then the order Q3 rank, private top-1, repository
top-1, settings changed (R2b-13, R2b-11). **A last key, fixed here:** on a dead tie, the row that
moves `decision` wins over the row that moves `finding`, because the case's gap is a top weight that
every decision carries; between two rows on the same axis the value nearer today wins, so A1 beats
A2 beats A3 and A4 beats A5 beats A6; `today` beats every row.

**What ships.** A chosen row becomes the default, not a corpus exception (R2b-12): the code table,
`janus.toml` and SPEC §6.6 move together in one PR. A corpus that pins its own value keeps that
value; the plan names it as an owner action, never as a repository edit.

**The tie-break the R2b-3 run exposed.** `B` against `B+C` tied on all three keys, and both are
config-only, so "prefers a config default over code" could not separate them. The rule is now: on
an exact tie the row that changes **fewer settings** wins, and `today` beats any change. So `B`
wins over `B+C`, and `today` wins over every row. A chosen row must still pass C1 to C4.

**Held-out.** Five questions the owner asked in the last month stay unread until the choice is
made. They are graded once, after, and a gain there counts as evidence, not as a selection.

## 8. Definition of done

**The milestone's goal: not met. Q3 rank 25**, from 19 when this plan was written, because the
corpus moved from 2,575 to 2,576 documents. The rule's verdict still applies; the case itself did
not improve (§12 R2b-3).

1. The rule's verdict is applied: **1 of 4** combinations shipped, or today's setting kept.
   **Met:** no row was better on the deciding keys, so today's setting is kept.
2. The Q3 case's rank before and after: **19 → 25**, with the number recorded either way.
   The build's own rank, with the corpus as it is. **Not met:** 25, from 19, because the corpus
   moved; the case's own `final` did not change at any row.
3. The repository packet: top-1 **≥ 4/10**, top-3 **≥ 9/10**. **Met:** R2b changes no ranking, so
   its recorded top-1 4/10 and top-3 9/10 hold. The 3/2/5 column in §12 is the private packet.
4. The private packet: no worse than **3/10 and 6/10**. **Reported, never a gate:** identical at
   every row.
5. Five canaries: **5 of 5** in the top three. **Met:** 5 at rank 1 at every row.
6. Held-out: **5 questions** graded once, after the choice. **Not run in this phase.**
7. `format_version` **7** (R2b-8), `api` **1**, **0** codes added. **Met:** the constant moves to
   7 and SPEC §8.3 states it; the next `index` rebuilds once.
8. `cargo doc --no-deps`: **0** warnings. **Met:** 0 warnings.
9. Retrieval claims: **3**, one per instrument, each with its number. **Met:** §12 R2b-3 records
   the packet, the canaries and the case.

### 8.1 Definition of done — the authority sweep's rows

This table supersedes §8's rows for the close. §8 stays as the R2b-3 record. Each row carries the
number the close fills.

| # | condition | the number |
|---|---|---|
| 1 | The rule is applied as written, and the chosen row ships or today's setting is kept | **`today`**: 0 of 10 rows admissible, so no setting moved |
| 2 | The Q3 answering document reaches the top three, and its rank is recorded either way | **Not met.** Rank 25, `final` 0.4132. R2b-3 recorded rank 25 and 0.4132; the plan's first draft recorded 19 on 2,575 documents. Ten rows did not move it past 9 |
| 3 | Guardrail: the repository packet holds top-1 ≥ 4/10 and top-3 ≥ 9/10 | **Held.** 4/10 and 9/10 on all seven round-one rows |
| 4 | The private packet is recorded beside row 3, and never gates a row | **3/10 and 6/10** at every row except `finding = 1.30`, where top-3 fell to 5 |
| 5 | All five canaries stay in the top three | **5 of 5 at rank 1** at all ten rows |
| 6 | The held-out five are graded once, after the choice | **Met, 2026-11-19.** A 1, B 2, C 2; top-1 1/5, top-3 3/5 at today's setting, on 2,579 documents. The owner supplied the five after the close, and the run changed no setting |
| 7 | Guardrail: p50 stays under 300 ms | **158 to 164 ms** on the 2,578-document corpus; **6 ms** on the 22-document repository |
| 8 | `format_version` stays 7, `api` stays 1, and no exit or error code is added or removed | **7 / 1 / 0** |
| 9 | `cargo doc --no-deps` gives 0 warnings | **0** |
| 10 | Every retrieval claim names its instrument and its denominator | **3 instruments, 4 numbers**: the case (rank, `final`), the repository packet (4/10, 9/10), the private packet (3/10, 6/10) |

**The milestone's goal is not met.** The stale document still ranks first, at rank 25. Two causes
were tested and both are ruled out by measurement: decay (R2b-3) and authority (R2b-5). What is
left is relevance: the case's `final` rose 0.4132 to 0.5372 while its rank moved 25 to 9, and the
document above it rose with it. No lever in this milestone touches relevance. §11 names what comes
next.

**The three real questions, re-run 2026-11-18.** Q3: rank **25**, `final` **0.4132**. Q1: rank
**2**, grade **B**, from A in the R2b-3 record; the corpus gained two documents since, and the
rank-1 document is now a journal entry, so the plan moved down one place and the grade
dropped one letter. That is corpus drift, not a ranking change: nothing shipped. Q2: **not
re-run.** No record of the question or its expected document exists, so its R2b-3 grade C stands
unverified.

**Row 3 is a guardrail, not a target.** §7.1 explains why this corpus cannot move it (R2b-17).
**Row 8's third number counts codes, not lines.** Phase 6 may add a line to the default table; a
`format_version`, an `api` version and a code list are what must not move.

**Row 6 is an input the milestone could not supply.** The five questions came from the owner, after
the close, and the row moved from missed to met the same day. No work in this milestone invented
them.

**The held-out set is no longer blind.** The five were graded after the choice, so the next
milestone knows their answers and cannot use them as a check on a rule nobody tuned against. They
are now a fourth instrument, recorded with the packets outside this repository. The next milestone
needs a fresh held-out set for a blind check, or it must say it has none.

## 9. PR plan and size budget

| phase | logic ceiling | estimate | test ceiling | estimate |
|---|---|---|---|---|
| R2b-1 date detection | 250 | ~180 | 350 | ~220 |
| R2b-2 the `age` mode | 150 | ~100 | 250 | ~150 |
| R2b-3 calibration | 100 | ~60 | 150 | ~100 |
| R2b-4 the sweep amendment | 0 | 0 | 0 | 0 |
| R2b-5 the sweep's record | 0 | 0 | 0 | 0 |
| R2b-6 ship or refuse the weights | 60 | ~30 | 120 | ~60 |
| R2b-7 the close | 0 | 0 | 0 | 0 |

R2b-4, R2b-5 and R2b-7 are Markdown only, so they are reported and not budgeted.

Each phase names its split seam and splits before its ceiling.

## 10. SPEC corrections

1. **§6.3.** State the stem rule, the last-date-wins rule, and the new `date_source`.
2. **§16.1.** Add `undated = "age"` and `undated_age_days`.
3. **§11.** Add R2b between R2 and M8.
4. **§7.2.** Name the `age` mode in the undated sentence.
5. **§6.6.** Only if a row ships: the authority table's two changed rows, and one sentence that
   states why the gap between a choice and the evidence for it is smaller than it was.
6. **§8.3.** `format_version` is **7**, applied here (R2b-8). R2b-1 changed what a stored date
   means and no trigger fires: the file bytes and the four hashed config sections are unchanged,
   so an old index keeps the date it stored while `scan` re-parses. The constant and one sentence
   in §8.3 land together, and the next `index` rebuilds once.

## 11. Handoff

- **M8** still inherits `watch`, mmap and cross-corpus supersession.
- **The funnel document** is a corpus task: one document should state the funnel under its own
  name. That is writing, not code, and it belongs to the vault owner.
- **Embeddings** stay parked until the wording count reaches three in ten.
- **The next candidate is relevance**, because authority and decay are both ruled out on the same
  case (R2b-3, R2b-5). Not started. The held-out five and Q2's missing record are the owner's
  inputs to it.

## 12. Implementation logs

### R2b-1 — date detection

**Built.** The date ladder reads a full `YYYY-MM-DD` inside a file stem, after a prefix date and
before the folder rules, and reports `date_source: filename_inner`. `scan --json` counts the rung
under `by_source`, so the change is countable. SPEC §6.3 states the rule.

**Size.** logic 79 / 250, tests 262 / 350.

**Not done here.** Any rule for a document with no date at all. A stem date feeds decay and
identity; it never anchors `effective_from` (R2b-9).

### R2b-2 — the `age` mode

**Built.** `[decay] undated = "age"` gives an undated document the age in `undated_age_days`,
default 365. An unknown mode or an unusable age warns and falls back to `median`. `median` and
`none` are unchanged, byte for byte.

**Known smell.** `undated_age_days` means two things: the configured age for `"age"`, and a value
that is still 365 when the mode is `median` or `none`, where it applies to nothing. A reader sees
the key in `janus.toml` and cannot tell from its name whether it is in force. Fixing the name or
resolving the value to absent is later work.

**Size.** logic 135 / 150, tests 250 / 250.

**Not done here.** A default change. The mode is measured by R2b-3 before it ships.

### R2b-3 — the calibration, and the rule that stays `today`

**Measured.** Four rows on a 2,576-document copy. `C` removes `decision` from `timeless_types` and
sets a 1095-day half-life; `B` sets `undated = "age"` with a 365-day age. The packet column is the
**private** packet, which §7 records as evidence; the repository packet keeps its own bar, C2.

| row | private packet | canaries | Q3 rank | Q3 final | p50 |
|---|---|---|---|---|---|
| today | 3/2/5 | 5 at rank 1 | 25 | 0.413244 | 162 ms |
| C | 3/2/5 | 5 at rank 1 | 25 | 0.413244 | 159 ms |
| B | 3/2/5 | 5 at rank 1 | 24 | 0.413244 | 159 ms |
| B+C | 3/2/5 | 5 at rank 1 | 24 | 0.413244 | 159 ms |

**Verdict: `today`.** All four rows are admissible. The private packet and the case's own `final`
are identical everywhere, and the canaries hold at rank 1. `B`'s one-place gain is incidental: it
pushed an undated competitor out of the top 60, so the case's own document did not improve. On a
tie the smaller change wins, and `today` is no change.

**Why C is inert.** The winning document is two days old. A 1095-day half-life leaves decay at
0.9956, so the date rule changes nothing about it. The gap is authority: 1.5 for the `decision`
against 1.00 for the `finding`, with the word match 48% the other way. Neither the date rule nor
the timeless rule is the lever.

**Tie-break, added to §7.** `B` against `B+C` had no rule: both are config-only, so "the smallest
change wins" could not separate them as written. §7 now says the row that changes fewer settings
wins, and `today` beats any change.

**`format_version` 7 (R2b-8).** R2b-1 changed what a stored date means, and no trigger fires. The
constant moves to 7, SPEC §8.3 says so in one sentence, and the next `index` rebuilds once on an
index written before the change.

**No default moves.** `janus.toml` keeps `[decay] undated = "median"`, its inert
`undated_age_days = 365`, and every `[scoring]` value; no `[decay]` default changes either.

**Size.** logic 10 / 100, tests 15 / 150: one constant, its doc comment, and the seven assertions
that pin it. The rest is this record.

**Not done here.** A scoring change, a new candidate, and the held-out questions, which stay
unread until after the choice.

**Which packet is which.** The packet column in this record is the **private** packet, which §7
makes evidence: it never admits or rejects a row. C2 grades the repository packet,
`tests/eval/repo-ten.jsonl`, on top-1 ≥ 4/10 and top-3 ≥ 9/10. No bar was missed here, and no
number in this record reads as a C2 grade.

### R2b-5 — the authority sweep

**Verdict: `today`.** No row was admissible. C1 failed on all ten rows, and the best case rank
reached 9. §7's fallback applies: keep today's setting.

**Measured.** A copy of the private corpus: **2,578 documents**, 34,034 chunks, cold index
5,457 ms. The repository packet ran on a copy of this repository: **22 documents**, 1,116 chunks,
cold index 117 ms, p50 6 ms, and its one miss sits at rank 5, 0.003 behind rank 4. Each row set one
`[authority]` value, and `--explain` proved it in force before grading. Ten rows ran: the seven of
round one (§7.1, A0 to A6), then three of round two (G1 to G3), which R2b-14 allows only because no
round-one row was admissible. `[authority]` is read per call and sits outside the config hash, so a
row needs no rebuild (R2b-16).

**The rows.** The packet column is the private packet, `top-1 / top-3`. The case columns are the Q3
answering document under `--intent current`: its rank and its `final`. Rank-1 `final` is the score
of the document one place above it.

| row | decision / finding | private packet | canaries | case rank | case final | rank-1 final | p50 |
|---|---|---|---|---|---|---|---|
| A0 today | 1.50 / 1.00 | 3 / 6 | 5 at rank 1 | 25 | 0.4132 | 0.5510 | 163 ms |
| A1 | 1.30 / 1.00 | 3 / 6 | 5 at rank 1 | 25 | 0.4132 | 0.4775 | 158 ms |
| A2 | 1.20 / 1.00 | 3 / 6 | 5 at rank 1 | 25 | 0.4132 | 0.4718 | 159 ms |
| A3 | 1.10 / 1.00 | 3 / 6 | 5 at rank 1 | 24 | 0.4132 | 0.4718 | 158 ms |
| A4 | 1.50 / 1.10 | 3 / 6 | 5 at rank 1 | 14 | 0.4546 | 0.5510 | 164 ms |
| A5 | 1.50 / 1.20 | 3 / 6 | 5 at rank 1 | 10 | 0.4959 | 0.5557 | 158 ms |
| A6 | 1.50 / 1.30 | 3 / 5 | 5 at rank 1 | 10 | 0.5372 | 0.6021 | 158 ms |
| G1 | 1.10 / 1.10 | 3 / 6 | 5 at rank 1 | 13 | 0.4546 | 0.5094 | 158 ms |
| G2 | 1.10 / 1.20 | 3 / 6 | 5 at rank 1 | 9 | 0.4959 | 0.5557 | 159 ms |
| G3 | 1.10 / 1.30 | 3 / 5 | 5 at rank 1 | 9 | 0.5372 | 0.6021 | 159 ms |

**C1 failed on all ten rows.** The case never reached the top three. Its best rank is 9, and eight
rows held it at rank 10 or worse.

**C3 passed at every row.** All five canaries sat at rank 1, so the bar that decides C never
moved.

**C4 passed.** p50 ranged 158 to 164 ms across the ten rows, well under the 300 ms bar.

**C2 held at 4/10 and 9/10 on the seven round-one rows.** It was not re-run for G1 to G3, because
every document in this repository resolves to `spec`, so no row key reaches a score (R2b-17). It
ran as a guardrail, not as evidence for a row.

**Why authority is not the lever either.**

- **Raising `finding` lifts the case and the document above it together, and that document stays
  above.** At A4 the case sits 0.096 below rank 1; at A6 it sits 0.065 below. The gap moved, the
  order did not. In round two, where `decision` is fixed at 1.10, the gap widens from 0.055 at G1
  to 0.065 at G3, and the case stops at rank 9.
- **Lowering `decision` moves the case alone, and not far.** A3 gains one place, from 25 to 24.
  G1 gains twelve, to 13, because `finding` also rises there. Across the grid the case's `final`
  rose 0.4132 → 0.5372, and its rank moved 25 → 9. The residual gap is relevance, not authority.

**The cost that was paid.** At `finding = 1.30` (A6, G3) the private packet's top-3 fell from 6 to
5. §7 records that packet as evidence and never as a gate, so no row was rejected for it. No row
was admitted either.

**No default moves.** `janus.toml`, `src/config.rs` and SPEC §6.6 keep their numbers.

**The corpus moved again.** 2,576 documents in R2b-3, 2,578 here. The case's rank (25) and `final`
(0.4132) did not change.

**Size.** logic 0 / 0, tests 0 / 0. Markdown only; this record is the deliverable.

**Not done here.** The close: the three real questions, §8.1's numbers, and the held-out row.

### R2b-7 — the close

**Closed.** §8.1 records one verdict (`today`), one target missed (the Q3 case at rank 25), one row
missed for a missing input (the held-out five), and every guardrail held. No row was admissible, so
no setting moved.

**What the milestone proved.** Decay and authority are both ruled out on the same case, so the gap
is relevance. Two levers were tested and both were ruled out. At `today` the case's `final` is
0.4132; the best row lifted it to 0.5372 and still left the case at rank 9.

**What ships.** Nothing. `janus.toml`, `src/config.rs` and SPEC §6.6 are byte-identical to
`f88bbb5`. No migration, no `format_version` move, no API change.

**Size.** logic 0 / 0, tests 0 / 0. Markdown only.

**Not done here.** The next milestone. This record does not start one.

### The held-out grades (2026-11-19)

**Graded.** Five questions the owner supplied after the close, on a fresh copy of the corpus:
2,579 documents, 34,055 chunks, cold index 5,410 ms, today's setting unchanged. One run per
question, no rewrite, no config edit. The grade reads the rank of the document that answers the
question: A at rank 1, B at ranks 2 and 3, C at rank 4 or deeper.

**The numbers.** A 1, B 2, C 2. Top-1 **1/5**, top-3 **3/5**. p50 162 ms.

**None of the five failed on the corpus.** Every question has an answer in the vault. Four answers
lose to documents that share more of the query's words. The worst is an answering document at rank
**1,780 of 2,579**: about forty voice journals repeat the query's words, and the short note that
answers it repeats few.

**This is the R2b-3 shape again.** A concise document that answers loses to longer prose that
mentions. The lever is word match, not authority and not decay, which is what §11 names next.

**Why the numbers are not in the row.** No question text, document path or title is recorded here.
The five questions and their graded documents live outside this repository, beside the packets.

**Size.** Markdown only: logic 0 / 0, tests 0 / 0.
