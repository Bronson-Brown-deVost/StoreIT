#!/usr/bin/env python3
"""Run one model on chosen photos from an eval.py run and print its answers.

    venv/bin/python try_model.py MODEL EFFORT OUT_DIR "Reference name" ...
"""

import json
import sys

import anthropic

import eval as ev

model, effort, out = sys.argv[1], sys.argv[2], sys.argv[3]
wanted = set(sys.argv[4:])

sample = {it["id"]: it for it in ev.load_sample()}
judged = [json.loads(l) for l in open(f"{out}/judge.jsonl")]
ids = [j["item_id"] for j in judged if j["reference"] in wanted]

client = anthropic.Anthropic(max_retries=4)
total = 0.0
for item_id in ids:
    item = sample[item_id]
    b64, mime = ev.prepare_image(ev.image_path(item["storage_key"]), item["mime_type"])
    r = ev.run_candidate(client, f"{model}/{effort}", model, effort, b64, mime)
    total += r["cost_usd"]
    p = r["parsed"] or {}
    print(f"reference: {item['name']} — {item['description']}")
    print(f"  {r['model']} ({r['stop_reason']}, {r['latency_s']}s, {100 * r['cost_usd']:.2f}¢)")
    print(f"  name: {p.get('name')}")
    print(f"  description: {p.get('description')}\n")
print(f"total ${total:.3f}")
