# R4 — the control loop, and the instrument that can see it

> Branch: `r4-plan` (this document only). No code.
> Spec: §3.9, §3.6, §6.10, §9.2, §11, §15.
> Evidence: the R2b gate logs, the R3 close (`docs/r3-breakdown.md` §8 and §12), and the four-layer
> analysis of 2026-11-21.
>
> **Done when:** a fresh agent, given only what janus returns, answers **10 of 12** current-decision
> questions correctly and **no superseded document** appears in what it read. One run, one record.

**Words used here.** **Loop**: measure, decide, record, retrieve, act, measure again. **Fresh agent**:
an agent with no memory of the vault, given one question and only the output of janus. **Superseded
document**: one whose effective status is not `active`, or whose validity window excludes the date
asked about. **Current answer**: the decision that holds on the date the question names.

## 0. The vision, in one page

An agent should get the right context every time: the decision that holds now, the trail that shows
what it replaced, and the experiment numbers that made us choose it. That must work in 2031 on
records written in 2026. The household runs one loop for decades, and agents are the hands.

```text
measure ──► decide ──► record (date, authority, what it replaced) ──► retrieve the state ──► act
   ▲                        janus owns this span                    ─────────────┘           │
   └──────────────────────────────────────────────────────────────────────────────────────────┘
```

**Janus owns the middle: the record and the retrieval of it.** It does not run the loop, and it does
not decide. It keeps the decisions and their timeline so an agent can act on the current one.

**A floor, not the target.** gbrain scored 19 of 22 on a keyword match over personal questions, and
janus scored 16 before R3. That number measures one layer, on one day, over 22 questions. Beating it
is an engineering task. The loop is the product.

## 1. The four layers, and what exists today

| # | layer | the question it answers | in the product today | measured against an agent? |
|---|---|---|---|---|
| 1 | reach | which document holds this? | lexical BM25 and hybrid, intents, scopes | yes: 22 questions, two packets, five canaries (R3 close) |
| 2 | authority | which decision holds now? | `facts` by inclusion rule (`src/search/facts.rs:1`), effective status from the supersession graph (`src/graph.rs`), `--as-of` on search (`src/cli.rs:403`), four intents (`src/score.rs:66`) | **no** |
| 3 | continuity | what did it replace, and when? | `lineage` (`src/cli.rs:119`), path history and move hints (`src/moves.rs`), content etags | **no** |
| 4 | the loop | what did we try, and what did it teach us? | nothing: no experiment record, no result series, no point-in-time facts listing | **no** |

Two facts from the record explain why six levers died:

1. **Every instrument measured layer 1.** R1, R2, R2b and R3 all asked "is the answering document in
   the top three". Decay, authority, coverage, graph expansion, journal archiving and strict matching
   changed that number by zero to two questions. None of them could move a number no instrument read.
2. **The gate logs describe layer-2 failures in their own words.** "A document that mentions the topic
   outranks the document that states the rule." "The wrong member of the right family." A matcher
   cannot fix either. That is why the R3 leak was a three-word rule and not a design.

**The gap this milestone names.** Janus can carry a decision across years, but nothing proves an agent
receives the current one. `facts` has no `--as-of`, so it answers "today" only, and no command
assembles a brief for a task. Layer 4 has no surface at all.

## 2. The instrument

**The one-line test.** A fresh agent, given only janus's output, does it answer the current-decision
question correctly, and does it avoid the superseded answer?

### 2.1 The 12 questions

The owner writes them. Each carries five fields, kept outside this repository:

```json
{"qid": "L1",
 "question": "what is our rule for a promise that misses its date",
 "as_of": "2027-03-01",
 "current": "the decision that holds on 2027-03-01, in one sentence",
 "current_docs": ["path/that/holds/it.md"],
 "superseded_docs": ["path/that/held/the/old/rule.md"]}
```

Twelve questions across the household's real domains, at least three of them about a decision that
changed, and at least two whose `as_of` is in the past. A question whose answer never changed tests
reach; a question whose answer changed tests authority; a question that spans two years tests
continuity.

### 2.2 The run

1. For each question, a **fresh agent** gets the question and the vault through MCP only: `search`,
   `get_authoritative_facts`, `get_lineage`, `read_document`. It chooses the calls. No other context.
2. The agent writes one answer and the paths it read.
3. The same agent, with janus removed, answers the same question from its own knowledge. That is the
   control: a question the agent can answer without janus measures nothing.

### 2.3 The four numbers, per question

| measure | pass |
|---|---|
| **A** the current answer | the answer states the key fact the owner wrote, in words a reader accepts |
| **B** no superseded document in the context | none of `superseded_docs` is in the paths it read |
| **C** a citation | at least one of `current_docs` is among them |
| **D** the control | the answer without janus is wrong or missing |

The bar: **A at 10 of 12**, **B at 12 of 12**. C and D are reported, not gated.

### 2.4 What this costs

Twelve fresh agents and one reader per answer set. No corpus is copied into the repository, the
question file stays outside it, and a question that names a private decision never appears in a
commit.

## 3. The decision rule, fixed before the numbers

The next milestone is chosen by the failure the instrument shows, not by preference:

| outcome | the next lever |
|---|---|
| A ≥ 10 and B = 12 | layers 1 and 2 are good enough. Build layer 4: an experiment record and a point-in-time facts listing. |
| A < 10, and most misses read a superseded document | layer 2. Supersession authoring and the effective-status rule, not matching. |
| A < 10, and most contexts lack the document that holds the answer | layer 1. The function-word rule from the R3 close is the first candidate, then the retrieval surface. |
| A < 10, and the misses read the right document but answer the wrong date | layer 3. Validity windows and the as-of path. |

**Tie-break, pre-declared:** if two counts are equal, the earlier layer wins, because a later layer
built on a broken one is measured against noise. **If A ≥ 10 but B < 12**, layer 2 wins regardless of
A: presenting a retired decision as current is the one failure that damages trust in every answer.

## 4. Phases

| phase | what it does | budget |
|---|---|---|
| R4-0 | this plan, reviewed, merged | 0 logic / 0 tests |
| R4-1 | the runner: write the 12 questions with the owner, run the fresh agents, record A–D per question | to be budgeted once the question file exists |
| R4-2 | the lever §3 names | planned from the R4-1 numbers, not before |

R4-1 owns one reusable script and one record. The questions, the answers and the keys live outside
the tree; a question file inside it is refused, exactly as R3-0's harness refuses one (R3-14).

## 5. Not in scope

| item | why |
|---|---|
| A ranking, score or weight change | layer 1 is measured and its levers are recorded dead |
| The function-word rule | a candidate under §3, not a plan. It ships only if the instrument says layer 1 is the binding layer |
| Embeddings | the parked trigger (I-7) has not fired, and a semantic miss is not what the gate logs record |
| Graph expansion | 96.5% of documents have no inbound link |
| A new storage format | nothing here changes what is stored |

## 6. Owner actions

1. Write the 12 questions with `current`, `current_docs`, `superseded_docs` and `as_of`.
2. Say which three decisions changed on a date the corpus records.
3. Keep the file outside every repository. The runner refuses one inside.

## 7. Implementation logs

### R4-1 — the instrument, first run (2026-11-24)

**Built.** A harness where each of the twelve questions gets a fresh agent whose only channel is the
janus CLI (`search`, `facts`, `lineage`, `read`), then the same model with no tools as the control.
One reader grades A to D. Record in the workspace (`your-vault/janus/r4-1-record.md`); the
questions and keys stay outside every repository.

**Result.** A **2 of 12**, B **12 of 12**, C 4, D 0. The bar was A 10 and B 12, so A missed by eight.
The control never knew an answer (D 0), so no question was voided.

**Two defects in the run, both fixed inside it.** The agent loop returned nothing when it hit its
lookup cap, which measures the cap and not the system: six answers were empty. And a grader nested its
verdict in a string. Re-run and re-graded, A 3 of 12.

**What the number was really about.** The run had used a binary whose `embeddings` feature had been
replaced by a plain `cargo install` that morning, and the diagnostic had missed the date gate: eleven
of twelve questions carry an `as_of`, six answering documents are undated, and an undated document was
excluded from every `--as-of` query. One query, one flag: `what is the pricing rule` returned its
answering document at rank 10, and with `--as-of 2026-12-01` the top 400 held nothing.

**Size.** Logic 0. The harness lives outside the tree by design; its numbers are in the record.

### R4-2 — the candidate ladder (2026-11-24)

Three candidates, one at a time, same twelve questions, same snapshot, same judge. Two shipped and one
was reverted; the record and the comparison are in the workspace.

| candidate | PR | A | B | judge top-3 | canaries | reach, top 50 |
|---|---|---|---|---|---|---|
| baseline | — | 2 | 12 | 20, 20 | 5/5 | 3 of 12 |
| undated document visible at every date | #169 | 2 | 12 | 20, 20 | 5/5 | **7 of 12** |
| score the query's content terms only | #172 | **3** | 12 | 20, 20 | 5/5 | 7 of 12 |
| coverage rule in the filter | reverted | — | — | — | — | 7 of 12 |

**The stop.** With the filter off, ten of twelve answering documents are in the top 50 and four in the
top 3. The filter removes three answering documents before any score is computed, so every ranking
change is measured through a gate that has already dropped the target. The two levers left are a
rarity cutoff, which is the knob the R3 trials rejected, and term positions in the index, which is a
`format_version` bump. Neither starts because a bar is unmet.

**The ceiling, recorded before the ruling.** With `require_terms = "off"` the reach ceiling on these
twelve is 10 of 12, and A lands below that ceiling because only four are in the top 3.

**The one line.** The engine reads the corpus's words, not the owner's: asked in his own words, it
fails to find the document that answers, even though that document is in the vault and says the thing
almost word for word.

**Not done here.** Term positions, the rarity cutoff, and any re-ranking. A stop was proposed and the
owner accepted it; the format-bump design is queued as v2.

### R4-3 — the close (2026-11-25)

**Owner ruling: accept.** v1 ships on `format_version` 8. The v1 claim is reworded to what the numbers
support: point-in-time answers from your own notes, with the question phrased in the engine's
vocabulary. The format bump is v2.

**Size.** Logic 0, tests 0. Documentation only.
