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
