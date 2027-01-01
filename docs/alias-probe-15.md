# Alias probe-15

The alias layer answers one question: does expanding a query through a
concept registry surface documents plain search missed?

## How it works

A registry maps aliases to a concept label. When `JANUS_ALIAS_TRIAL` names
a registry file, search adds the label's tokens to the query before scoring.
The expanded tokens enter the existing scorer unchanged. Unset, search
behaves exactly as before. A registry the code cannot read fails the query
closed instead of silently running as an OFF run.

## The probe

`eval/alias-probe-15/` holds a synthetic public vault: 15 queries, 15
target documents, 15 distractor documents. Ten queries use only an alias
phrase. Three control queries use the label itself. Two frame queries put
the label once in a long target. Target documents use only the label.
Distractors repeat the alias phrase. No private corpus content is in the
probe.

Run it with a release binary:

```bash
cargo build --release
python3 eval/alias-probe-15/run_probe.py ./target/release/janus off out-off.jsonl
python3 eval/alias-probe-15/run_probe.py ./target/release/janus on out-on.jsonl
```

The runner indexes the probe vault lexically first, then searches with
`--no-rebuild`. The metric is reach@5: the target document in the top 5.

## Result, 2026-12-24

| measure | OFF | ON |
|---|---|---|
| reach@5 | 7/15 | 14/15 |
| reach@3 | 7/15 | 14/15 |
| queries firing | 0/15 | 11/15 |
| rows lost | - | 0 |

One alias query did not fire: the alias "delivery channel" does not match
the question's "deliver work". Alias wording must match the words a reader
actually uses. The synthetic probe proves the mechanism only. It does not
prove a real registry helps on a real vault.
