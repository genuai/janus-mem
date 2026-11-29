# Graph trial: declared edges, measured before implementation

> Branch: `graph-trial` (local only, not merged). No `format_version` change; no
> default behaviour changes; the trial code is behind the `graph-trial` feature
> and is deleted after the owner's ruling.
> Design source: the ontology note §4 (uniform `edges:` block, closed 8-verb
> list, stored `since`, `janus graph`), SPEC §8.9.
> Measured 2026-11-28 on the reference vault, `janus 0.4.2+format-8`, lexical
> build (`alpha = 0`), `require_terms = "off"`.

**Verdict: PASS at the pre-registered cell, by one row.** Declared-edge expansion
lifted owner-words reach from 12 to 13 of 18 and primary from 11 to 13 of 18, lost
no top-3 row in either phrasing, and added no measurable query cost. The pass is
thin and depends on one design choice (undirected traversal); the detail below
says where it is fragile.

## 1. The question

Only one half of the graph can move ranked retrieval: expansion through declared
edges. The other half — schema, doctor rules, as-of, the query command — makes
relations readable and does not change a score. This trial answers the first half
and nothing else.

## 2. Method, fixed before measurement

1. **Harvest.** Working set: the 20 bank target documents plus the top 3 results of
   each of the 18 rows in each phrasing, 63 documents. A mechanical pass finds each
   document's references to another member of the set: vault paths (absolute,
   relative to the declaring file, or a unique suffix), backticked paths, and
   `[[wikilinks]]`. A verb is assigned from the reference's own wording and
   section: `Related concepts` → `about`, `Key references` / `Source` / `Promoted`
   / `Journal record` → `cites`, "Follows"/"Refines" → `refines`, "Research saved
   to" → `produced`. One mechanically found row is dropped: `AGENTS.md`'s mention
   of `CLAUDE.md` names its own symlink. No edge is invented from topic
   similarity. Result: **68 edges on 26 documents**, no row the registry refused.
2. **`since`.** The date the relation is stated to begin when the document states
   one (a concept's `Origin` line, a journal's filename date), else the declaring
   document's date, else the harvest date. An undated document with no stated
   origin gets the harvest date, because the edge was declared then.
3. **Expansion.** Rank without expansion; take the first `k` documents as seeds
   (seed weight 1.0, 0.6, 0.4, 0.3, 0.2 by position); follow each firing edge from
   a seed; one factor per document, the maximum over its supporting edges:
   `1 + w · seed_weight · verb_weight`, capped. The factor multiplies `final`
   after every §7.2 factor, so authority, decay, status and aggregation are
   unchanged, and it is reported as `scores.edge`.
4. **Verb weights.** `about` and `refines` 1.0, `implements` and `depends-on` 0.9,
   `cites` and `produced` 0.8, `blocks` 0.6, `supersedes` 0.5.
5. **As-of.** An edge fires when `since <= as_of`, or `since <= today` without
   `--as-of`. An edge with no `since` always fires.
6. **Grid.** `w` ∈ {0.10, 0.20, 0.30, 0.40} × `k` ∈ {3, 5} × {undirected,
   forward-only}, cap 1.25, plus off. **Primary cell: undirected, k = 3,
   w = 0.30, cap = 1.25.** It was fixed before the expansion ran, from the largest
   baseline gap that has a mechanically found bridge (20.3%, cleared by
   `0.30 · 1.0 · 0.8 = 1.24`).

## 3. The bank, both phrasings

| measure | corpus off | corpus expanded | owner off | owner expanded |
|---|---|---|---|---|
| reach (a target in the top 3) | 18 / 18 | 18 / 18 | 12 / 18 | **13 / 18** |
| primary target in the top 3 | 16 / 18 | 16 / 18 | 11 / 18 | **13 / 18** |
| private six, reach | 6 / 6 | 6 / 6 | 6 / 6 | 6 / 6 |
| superseded clean, top-3 and top-10 | 18 / 18 | 18 / 18 | 18 / 18 | 18 / 18 |

## 4. The grid

`owner A` is reach, `owner P` the primary count on the owner-words phrasing.
"lost" lists bank rows that reached the top 3 with expansion off and do not with
it on, in either phrasing.

| `w` | `k` | direction | owner A | owner P | lost |
|---|---|---|---|---|---|
| — | — | off | 12 | 11 | — |
| 0.10 | 3 | undirected | 12 | 12 | — |
| 0.10 | 3 | forward-only | 11 | 10 | L2 |
| 0.10 | 5 | undirected | 12 | 12 | — |
| 0.10 | 5 | forward-only | 11 | 10 | L2 |
| 0.20 | 3 | undirected | 12 | 12 | — |
| 0.20 | 3 | forward-only | 11 | 11 | L2 |
| 0.20 | 5 | undirected | 12 | 12 | — |
| 0.20 | 5 | forward-only | 11 | 11 | L2 |
| **0.30** | **3** | **undirected** | **13** | **13** | **—** |
| 0.30 | 3 | forward-only | 13 | 13 | L2 |
| 0.30 | 5 | undirected | 13 | 13 | — |
| 0.30 | 5 | forward-only | 13 | 13 | L2 |
| 0.40 | 3 | undirected | 13 | 13 | — |
| 0.40 | 3 | forward-only | 13 | 13 | L2 |
| 0.40 | 5 | undirected | 13 | 13 | — |
| 0.40 | 5 | forward-only | 13 | 13 | L2 |

The grid is reported for sensitivity; the verdict is read at the primary cell only.

## 5. Where the rows moved (primary cell)

Owner-words: **L5 17 → 1** (the one reach gain), **L11 43 → 6**, **L12 absent → 4**,
L9 20 → 20, L10 48 → 48, L8 absent → absent.
Corpus-vocabulary: nothing enters or leaves the top 3; L11's target falls 1 → 2
and L9's primary target 15 → 17.

L11 and L12 move a long way but stop short of the top 3 with undirected traversal.
With forward-only traversal they do reach the top 3, and L2 falls from rank 1 to 5.
The undirected choice is what keeps criterion (b): L2's target is itself a neighbour
of a seed, and the reverse direction returns 9.6% to it, enough to hold rank 3.

## 6. Functional gates

| gate | result |
|---|---|
| as-of | L5's target edge begins 2026-10-18. At `--as-of 2026-10-17` it does not fire and the target stays at rank 17; at `--as-of 2026-10-18` it fires and the target reads rank 1. Four unit tests cover before, on, undated-query and no-`since`. |
| 8-verb doctor rule | 68 clean edges produce no `doctor` row. One copy with `rel: refnes` produces one `unknown_relation` warning that names the document. |
| one file, one identity | `janus scan` reports the same 2 829 walked files, 2 `symlinked_duplicate` skips and no read skips. No scan, walk or identity module changed on the branch. |

## 7. Cost

Wall time of the 18-row bank in both phrasings, best of five: **0.93x, 0.98x,
0.99x** expanded against plain. The expansion is an O(seeds × edges) walk over 68
rows after the index is already scored, so the cost sits under the instrument's
noise. The figure includes re-reading the harvest from disk on every process, which
a shipped build would pay once at index load.

## 8. What the trial does not prove

- **A one-row pass is not a wall move.** Three walls stood before (owner-words
  reach at 12, the private-bank dependency on one distillation, L8's absent row)
  and the same three stand after. Expansion moved one row across.
- **The harvest was handed the right neighbourhood.** The working set came from the
  bank's own result lists, so a bridge exists only where the bank already reaches.
  A PASS under that harvest is weaker evidence than a FAIL would have been.
- **A real vault must earn the edge.** The gain comes from one relation a document
  already declared: the journal entry was promoted into the digest that outranks it,
  and the digest is the seed. A vault whose authoring agents do not declare that
  edge gets nothing.
- **The pass depends on two defaults**: `since` defaulting to the declaring
  document's date (not the harvest date), and `since <= as_of` being inclusive.
  Change either and L5 does not fire at its own date.
- Not measured: a second vault, a second bank, embeddings, a relation-question
  bank, or whether a reader prefers the expanded order.

## 9. Recommendation

Build the expansion half with **undirected traversal, `k = 3`, `w = 0.30`,
cap 1.25**, and add a second bank to G5 before the expansion ships. The thin
margin and the forward-only failure are the argument for that second check, not
against the mechanism. The ontology-lite core (registry, `edges:` parse, six
doctor rules, `janus graph`) ships either way.

Reversible in one line: the factor is a feature-gated post-score multiplier, so
turning it off restores the measured 12 / 18 exactly.

## 10. Second bank: the four classes the ontology unlocks

Bank 1 was written for a keyword engine: each row names a topic and the answering
document shares its words. The second bank asks the questions a graph should serve
and a keyword index should not. Twenty rows, five per class, drawn from real files,
phrasings and targets fixed before any run.

| qid | class | owner-words question | corpus-vocabulary question | owner rank, off → on | corpus rank, off → on | verdict change |
|---|---|---|---|---|---|---|
| E1 | entity | Who is Justin, and what has he done for Martin? | Justin C. bodyworker somatic experiencing craniosacral sessions practitioner | 23 → 6 | 7 → 4 | none |
| E2 | entity | What is Uncoffer and where does it stand? | uncoffer inc purpose tokenize objets de vertu scope personal items strategy | 45 → 46 | 1 → 1 | none |
| E3 | entity | Who is Itza and what does she matter to the work? | Itza wife spouse family Round Rock homestead aether witness preferences | 41 → 41 | 1 → 1 | none |
| E4 | entity | What is the factory and what runs inside it? | factory machinery lanes contracts rituals budgets elements loops spec | absent → absent | 1 → 1 | none |
| E5 | entity | What is the ABL Med Spa account and what state is its pipeline in? | ABL Med Spa Google Ads campaign pipeline baseline GA4 Clarity GSC homepage lead gen | 9 → 9 | 2 → 2 | none |
| T1 | typed | What local businesses are in the B2B prospect database, and how are they found? | b2b prospects SizeUp business index apiKey customer portal local-business offer indexing | 5 → 5 | 3 → 3 | none |
| T2 | typed | Which business ideas rank best right now, and in what order? | ranked ideas tiers A B C D gates payback margin durability market context | 1 → 1 | 1 → 1 | none |
| T3 | typed | What rules must a business opportunity pass? | opportunity criteria gates capital rule score arithmetic candidate | absent → absent | 11 → 6 | none |
| T4 | typed | Which standing facts and decisions were promoted in the last memory cycle? | standing facts promoted identity positioning operating principles memory cycle supersedes | 2 → 1 | 1 → 1 | none |
| T5 | typed | Which rooms does Aether list, and how do they differ? | Aether Domains listings main room king room bright room ensuite Jack-and-Jill ADR | 17 → 18 | 3 → 2 | corpus primary lost |
| M1 | temporal | What was he working through in the last week of March 2026? | March arc liberation over acquisition stillness discomfort breath retention insights | 2 → 2 | 1 → 1 | none |
| M2 | temporal | What did the Grok birthday conversation say on 2026-03-02? | grok voice conversation birthday March 2 2026 share | 2 → 2 | 2 → 2 | none |
| M3 | temporal | What was the breath-retention benchmark in March 2026? | breath retention 90 seconds TRE breathwork CO2 alarm BOLT somatic experiment | 1 → 1 | 1 → 1 | none |
| M4 | temporal | What was true about the Aether pricing floors before July 2026? | pricelabs floor base price two-floor structure blended ADR manual lowering | 12 → 12 | 1 → 2 | none |
| M5 | temporal | What did the family office runway show on 2026-11-09? | family office loop runway 13 days opportunity criteria scouting | 1 → 3 | 1 → 2 | none |
| R1 | relational | What connects the voice journal to the software factory? | voice journal Inner Works wait for the software factory be-genuai H-020 blocker | 1 → 1 | 1 → 1 | none |
| R2 | relational | What connects the inner-work loop to the digital creator model? | inner-work loop product digital creator model voice journal main product pipeline anchors | 1 → 2 | 2 → 2 | none |
| R3 | relational | What connects the AI-OS maturity ladder to his journals? | AI-OS operating maturity level 4 ladder roadmap control loop journal | 1 → 1 | 1 → 1 | primary lost |
| R4 | relational | What produced the price-at-worth posture, and what does it connect to? | price at worth pricing posture underpricing refunds feedback origin 2026-08-12 | **1 → 6** | 1 → 1 | **owner reach lost** |
| R5 | relational | What does the Q4 plan depend on for the trading advance? | Q4 plan O2 trading v3 readiness paper test advancement 45 days net-of-cost | 1 → 1 | 1 → 1 | none |

The `as-of` dates are fixed per row: M1 and M3 read 2026-03-31, M2 2026-03-05, M4
2026-07-02, M5 2026-11-10, the relational rows 2026-12-01.

### The bank, by class

| class | owner off | owner on | corpus off | corpus on |
|---|---|---|---|---|
| entity | 0 / 5 | 0 / 5 | 4 / 5 | 4 / 5 |
| typed | 2 / 5 | 2 / 5 | 4 / 5 | 4 / 5 |
| temporal | 4 / 5 | 4 / 5 | 5 / 5 | 5 / 5 |
| relational | 5 / 5 | 4 / 5 | 5 / 5 | 5 / 5 |
| **all** | **11 / 20** | **10 / 20** | **18 / 20** | **18 / 20** |

Primary target in the top 3, all rows: 11 → 10 owner, 18 → 17 corpus. The
superseded check holds at 20 / 20 in every cell.

### The grid, bank 2

Sixteen cells, both phrasings, plus off. **No cell gains a single row.** The best
cells reproduce the baseline and still lose one primary row (T5). Every cell with a
positive weight loses R4's reach or T5's primary, and the k = 3 cells lose both.

### Why it fails: the hub outranks its neighbours

R4 is the case that names the mechanism. Its answer, `price-at-worth`, is already
rank 1. It is also the hub: it declares `about` edges to the concepts it descends
from. Undirected expansion reads that edge backwards and boosts the neighbours by
up to 25%, so the answer drops to rank 6 while the documents it points at take the
top. A document that declares many edges cannot benefit from them, because it is
never its own neighbour.

The same shape repeats where a bank row is answered by a hub: T5's primary room
falls behind its sibling room (3 → 4, corpus), M4's `pricelabs` falls behind
`main-room` (1 → 2), and M5's journal falls behind its neighbours (1 → 3). The
rank *improvements* are real but never cross the line: E1's person page 23 → 6,
T3's criteria page 11 → 6 (corpus), T4 2 → 1. A one-hop, one-edge factor reaches
the neighbourhood and stops short of the answer, because the seeds themselves are
boosted and stay ahead.

### Trajectory verdict

Bank 1: one reach gain, one primary gain, nothing lost. Bank 2: zero reach gains in
sixteen cells, one reach loss and one primary loss at the pre-registered cell.

**Two moved rows, both losses. The trajectory fails.** The ontology-lite core
ships; the scorer tie-in does not.

## 11. The owner-set six, and the frozen 26-row run

The owner specified six questions in his own words. They ride first, verbatim. The
full bank is 26 rows: his six (O1–O6) plus the designed twenty, frozen before this
run, and **all 26 rows were re-run**, because six new rows add neighbours and
therefore edges. Comparing a 20-row run against a 26-row run would mix two corpora
of evidence.

The questions, the answers and the files each answer rests on are held outside this
repository, with the owner. This record carries ids, classes and counts only.

One measurement-hygiene fix came first: a product note that describes this tool was
indexed as corpus content and outranked a real answer for a B2B question. The
reference vault's config now excludes its own product-notes folder (one glob,
reversible). The corpus at measurement time: 2 834 documents, `format_version` 8,
lexical build.

### The owner-set six: outcome by id

| qid | reach, owner off → on | reach, corpus off → on | primary in top 3, corpus |
|---|---|---|---|
| O1 | none → 16 | 7 → 4 | no |
| O2 | 11 → 11 | 1 → 1 | yes |
| O3 | 22 → 23 | 3 → 3 | gained (4 → 3) |
| O4 | none | 2 → 2 | yes |
| O5 | 5 → 5 | 1 → 1 | yes |
| O6 | none | 2 → 3 | yes |

All six have evidence; none is a no-evidence case. In the owner's words **none of the
six reaches the top 3, before or after expansion**: the answering document is found
(O1 at rank 16, O5 at 5) and the questions use words the files do not ("bodyworker"
for a page titled by name; "regulate" for a routine page). In the corpus words, five
of six reach and the sixth reads rank 4. The gap between those columns is the
vocabulary wall, measured on the owner's own questions.

### The frozen 26-row result

| measure | owner off | owner on | corpus off | corpus on |
|---|---|---|---|---|
| all 26, reach | 11 / 26 | 10 / 26 | 23 / 26 | 23 / 26 |
| all 26, primary in top 3 | 11 / 26 | 10 / 26 | 22 / 26 | 22 / 26 |
| owner-set six, reach | 0 / 6 | 0 / 6 | 5 / 6 | 5 / 6 |
| owner-set six, primary | 0 / 6 | 0 / 6 | 4 / 6 | 5 / 6 |
| designed twenty, reach | 11 / 20 | 10 / 20 | 18 / 20 | 18 / 20 |
| superseded check | 26 / 26 | 26 / 26 | 26 / 26 | 26 / 26 |

Rows whose verdict changed at the pre-registered cell: **R4** (owner reach and
primary 1 → 6, lost), **T5** (corpus primary 3 → 4, lost), **O3** (owner-set corpus
primary 4 → 3, gained). On the designed twenty that is **two moved rows, both
losses**; the owner-set adds one primary gain, which the trajectory count excludes by
pre-registration.

### Trajectory verdict, final

**Two moved rows on the designed set, both losses; zero reach gains among the
owner's six. The trajectory fails: the ontology-lite core ships, the scorer tie-in
does not.**
