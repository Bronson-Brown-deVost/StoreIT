#!/usr/bin/env python3
"""Summarize eval.py output: one row per model config, plus the judge checks."""

import json
import statistics
import sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1] if len(sys.argv) > 1 else "out")
verbose = "-v" in sys.argv

rows = [json.loads(l) for l in (out / "results.jsonl").read_text().splitlines()]
judge = [json.loads(l) for l in (out / "judge.jsonl").read_text().splitlines()]

by = defaultdict(list)
for r in rows:
    by[r["config"]].append(r)

print(f"photos: {len(judge)}\n")
hdr = f"{'config':20s} {'correct':>8s} {'spec':>5s} {'fabr':>5s} {'parse':>6s} {'trunc':>6s} {'fallbk':>6s} {'¢/photo':>8s} {'out tok':>8s} {'p50 s':>6s} {'p90 s':>6s}"
print(hdr)
print("-" * len(hdr))
for config, rs in by.items():
    n = len(rs)
    ok = [r for r in rs if r["stop_reason"] not in ("error", "max_tokens")]
    correct = sum(r["grade"]["correct_item"] for r in rs) / n
    spec = statistics.mean(r["grade"]["specificity"] for r in rs)
    fabr = sum(r["grade"]["fabricated"] for r in rs) / n
    parse = sum(r["parsed"] is not None for r in rs) / n
    trunc = sum(r["stop_reason"] == "max_tokens" for r in rs)
    fallback = sum(r.get("fallback_used", False) for r in rs)
    cents = 100 * statistics.mean(r["cost_usd"] for r in rs)
    out_tok = statistics.mean(r["usage"].get("output_tokens", 0) for r in ok) if ok else 0
    lat = sorted(r["latency_s"] for r in ok)
    p50 = lat[len(lat) // 2] if lat else 0
    p90 = lat[min(len(lat) - 1, int(0.9 * len(lat)))] if lat else 0
    print(f"{config:20s} {correct:8.0%} {spec:5.2f} {fabr:5.0%} {parse:6.0%} {trunc:6d} {fallback:6d} "
          f"{cents:8.2f} {out_tok:8.0f} {p50:6.1f} {p90:6.1f}")

print("\njudge controls (expected: reference correct, other-item and empty incorrect):")
for control in ("control:reference", "control:other-item", "control:empty"):
    vals = [j["grades"][control]["correct_item"] for j in judge]
    print(f"  {control:20s} marked correct {sum(vals)}/{len(vals)}")
judge_cost = sum(j["judge_cost_usd"] for j in judge)
model_cost = sum(r["cost_usd"] for r in rows)
print(f"\nspend: models ${model_cost:.2f}, judge ${judge_cost:.2f}, total ${model_cost + judge_cost:.2f}")
served = {r["model"] for r in rows} | {j["judge_model"] for j in judge}
print(f"served models: {', '.join(sorted(served))}")

if verbose:
    print("\nincorrect answers:")
    ref = {j["item_id"]: j["reference"] for j in judge}
    for r in rows:
        g = r["grade"]
        if not g["correct_item"] or g["fabricated"]:
            name = (r["parsed"] or {}).get("name") if r["parsed"] else r["text"][:60]
            flag = "WRONG" if not g["correct_item"] else "FABR "
            print(f"  {flag} {r['config']:18s} ref={ref[r['item_id']][:40]!r:42s} got={name!r} — {g['note']}")
