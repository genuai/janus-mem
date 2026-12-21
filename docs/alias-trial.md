# Alias trial: concept-registry expansion, measured before implementation

> Branch: `aliases-proto` (trial, not merged). No `format_version` change; no
> index change; the trial is one env gate in the search path and is deleted
> after the owner's ruling.
> Design source: the locked idea of 2026-12-21 — a `concepts:` frontmatter
> block (id, label, aliases), an alias -> concept -> document index built at
> load, and retrieval expansion through the alias layer before scoring.
> Measured 2026-12-21 on the reference vault, `janus 0.4.4+format-8`, lexical
> build (`alpha = 0`), `require_terms = "off"`.

**Verdict: the falsifier did not fire.** Owner-words reach@5 went from 13 to 15
of 18 with expansion on, lost no row, and fired on 8 of 18 queries. The wall is
vocabulary for the two rows that moved. It is not vocabulary alone for the three
that fired and still missed.

## 1. The question

The graph trial moved one row with declared edges and left three walls standing.
One candidate explanation for the rest: the owner asks in one vocabulary and the
documents answer in another. A concept registry is the bridge — every concept
carries an id, a label in the corpus's vocabulary, and the aliases readers use
in place of it. The trial answers one question and nothing else:

> Does expanding the query through the alias layer surface documents plain
> search missed?

Success, pre-registered: reach goes up. Falsifier: reach does not move, the wall
is not vocabulary, park the registry.

## 2. Method, fixed before measurement

1. **Metric.** Reach@5 on the owner-words bank — the 18-row bank of the graph
   trial — same questions, same corpus. The bank runs twice: expansion off,
   expansion on. Secondary number: the alias-layer fire rate, does expansion
   ever fire in a real retrieval trace.
2. **Build.** Parse the `concepts:` frontmatter; index alias -> concept ->
   document at load; expand the query's tokens before scoring. No new scorer:
   the expanded tokens enter the existing BM25, authority, decay and status
   path unchanged, so a document reached through an alias ranks exactly as one
   reached through the query's own words. An alias whose tokens already sit in
   the query adds nothing twice.
3. **The registry.** For the trial it is a harvest of the vault's `concepts:`
   blocks, read through `JANUS_ALIAS_TRIAL`; unset is the off run, and a
   registry the code cannot read fails the query closed rather than degrading
   to off. A shipped build would move the parse into the index build.
4. **Seeds.** 12 concepts in 9 documents, authored before the first run. Six
   target the bank's deep-miss rows; three are controls on rows that already
   reach; three are path runners no bank row mentions. Each concept pairs a
   label that occurs in the answering document's own vocabulary with two or
   three aliases drawn from the owner's vocabulary in the bank's questions.
5. **Conditions.** Lexical build, `require_terms = "off"`, `title_boost = 0.0`
   — the graph trial's conditions, so the numbers sit beside its.

## 3. The numbers

| measure | off | on |
|---|---|---|
| reach@5 (pre-registered) | 13 / 18 | **15 / 18** |
| reach@3 (graph-trial comparability) | 13 / 18 | 14 / 18 |
| rows lost | — | 0 |
| queries firing | 0 / 18 | 8 / 18 |
| alias fires | — | 9 |
| superseded in top-3 (B-gate) | clean | clean |
| bank wall time, best of 3 | 4.15 s | 4.16 s (1.00x) |

The off run returns identical results before and after the seed documents were
edited: the `concepts:` block is an unknown frontmatter key, the index ignores
it, and document identity held (3 038 documents, 38 392 chunks, unchanged).

## 4. Where the rows moved

| row | off | on | read |
|---|---|---|---|
| L8 | absent (>50) | 4 | the clearest vocabulary wall: the question names the rule, the document names the posture |
| L9 | 19 | 1 | reached through the secondary target; the primary journal stayed at 34 |
| L5 | 3 | 2 | already reached; the layer changed little |
| L11 | 41 | 7 | fired, moved 34 ranks, stopped short of top-5 |
| L12 | 50 | 15 | fired, moved 35 ranks, stopped short |
| L10 | absent | absent | fired, did not move: the question's phrase is a frame change, one label does not bridge it |

Controls L1 and L7 fired and held rank 1. The six private rows never fired and
never moved.

## 5. Fire rate

8 of 18 queries fired (44%); 9 alias hits, one query firing twice. Every concept
that targeted a deep-miss row fired on its own row. One alias was the label's
own token: it fired and added nothing under dedup, which inflates the fire rate
without moving a rank — a registry-hygiene finding: never seed an alias equal to
the label. The three path runners never fired on the bank, as intended; they
exist for queries the bank does not ask.

## 6. What the trial does not prove

- **+2 of 5 deep misses is thin.** Three rows fired and still missed. The bridge
  is one label deep: a frame change (L10) or a crowded ranking (L11, L12) is not
  a gap one alias closes. Whether a richer registry — more aliases per concept,
  or a second concept per frame — moves them is unmeasured.
- **The seeds were authored for this trial**, from the bank's own questions and
  the documents' vocabulary. A real registry is authored by the vault's writers,
  and the fire rate on real, non-bank queries is unmeasured.
- **Lexical only.** The shipped build blends a semantic layer. Embeddings narrow
  the same gaps without closing them: the two rows above sit at rank 15 and 36
  under the hybrid build with expansion off, still outside top-5. The alias
  layer's marginal value on a hybrid build is unmeasured.
- **One vault, one bank, 12 concepts.** A second bank and a second registry are
  the next check, as in the graph trial.
- **Where concepts live decides who benefits.** L9 reached through a hub
  document that declares the concept, not through the journal that answers. A
  registry that lives in hub documents would look better than one that lives
  where the answers are.

## 7. Recommendation

The mechanism works, fires, and costs nothing measurable; the falsifier says the
wall is (at least partly) vocabulary. **Keep the branch.** The next step is one
second pass — a registry authored from real vault writing instead of trial
seeds, run against a second bank — before any ship decision. Reversible in one
line: `JANUS_ALIAS_TRIAL` unset restores the measured 13 / 18 exactly.
