#!/usr/bin/env python3
"""Alias probe-15 runner: alias-layer expansion OFF vs ON, same 15 queries.

Usage: run_probe.py <binary> <off|on> <out.jsonl>

Builds the probe vault index with `--no-embeddings` first (lexical, the
pre-registered condition of the prior trial), then searches with
`--no-rebuild`. OFF leaves JANUS_ALIAS_TRIAL unset; ON sets it to
registry.json in this directory. Metric: reach@5 (target in top 5).
Secondary: reach@3, queries firing, alias fires.
"""
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
VAULT = os.path.join(HERE, "vault")
BANK = os.path.join(HERE, "probe-15.json")
REGISTRY = os.path.join(HERE, "registry.json")
LIMIT = 10


def run(cmd, env):
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env)
    if proc.returncode != 0:
        raise SystemExit(f"{cmd[0]} failed: {proc.stderr[-500:]}")
    return proc


def main():
    binary, mode, out_path = sys.argv[1:4]
    assert mode in ("off", "on"), mode
    env = dict(os.environ)
    env.pop("JANUS_ALIAS_TRIAL", None)
    if mode == "on":
        env["JANUS_ALIAS_TRIAL"] = REGISTRY
    # Index once, lexically, before either run's searches use --no-rebuild.
    run([binary, "--vault", VAULT, "index", "--no-embeddings"], env)
    bank = json.load(open(BANK))
    rows = []
    for row in bank["rows"]:
        doc = json.loads(
            run(
                [
                    binary,
                    "--vault",
                    VAULT,
                    "search",
                    row["query"],
                    "--json",
                    "--limit",
                    str(LIMIT),
                    "--no-rebuild",
                ],
                env,
            ).stdout
        )
        paths = [r["rel_path"] for r in doc.get("results", [])]
        rank = next((i + 1 for i, p in enumerate(paths) if p == row["target"]), None)
        fired = [n for n in doc.get("notes", []) if n.startswith("alias expansion")]
        rows.append(
            {
                "qid": row["qid"],
                "kind": row["kind"],
                "mode": mode,
                "query": row["query"],
                "target": row["target"],
                "rank": rank,
                "reach5": rank is not None and rank <= 5,
                "reach3": rank is not None and rank <= 3,
                "fired": fired,
                "top5": paths[:5],
            }
        )
    with open(out_path, "w") as f:
        for r in rows:
            f.write(json.dumps(r) + "\n")
    n = len(rows)
    print(
        f"mode={mode} reach@5 {sum(r['reach5'] for r in rows)}/{n} "
        f"reach@3 {sum(r['reach3'] for r in rows)}/{n} "
        f"queries firing {sum(1 for r in rows if r['fired'])}/{n} "
        f"alias fires {sum(len(r['fired']) for r in rows)}"
    )
    for r in rows:
        print(f"  {r['qid']} {r['kind']:<6} rank={r['rank']} fired={len(r['fired'])} {r['query'][:50]}")


if __name__ == "__main__":
    main()
