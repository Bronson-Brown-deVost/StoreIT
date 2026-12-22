#!/usr/bin/env python3
"""Compare Claude models for StoreIT's photo identification.

Runs each candidate model on a stratified sample of inventory items, using the
same prompt, image preprocessing and request settings as the server
(crates/storeit-ai/src/{prompt,image_prep,anthropic}.rs). A judge model then
grades all answers for a photo together, blind and shuffled, against the
item's saved name/category/description. Three control answers per photo (the
reference itself, another item's reference, an empty answer) check the judge.

Run on the server, where the photos and the API key are:

    . /etc/conf.d/storeit
    ANTHROPIC_API_KEY="$STOREIT_ANTHROPIC_API_KEY" venv/bin/python eval.py --out out

Results are appended to out/results.jsonl (one row per photo and model) and
out/judge.jsonl (one row per photo); a rerun resumes where it stopped.
"""

from __future__ import annotations

import argparse
import base64
import io
import json
import random
import re
import sqlite3
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import anthropic
from PIL import Image, ImageOps

DB = "/root/.local/share/storeit/storeit.db"
IMAGES = Path("/root/.local/share/storeit/images")

# Same text as crates/storeit-ai/src/prompt.rs (build_identify_prompt).
SYSTEM_PROMPT = """You are an AI assistant that identifies household objects from photos. Analyze the image and return a JSON object with the following fields:

- "name": string (required) — a short, descriptive name for the object
- "category": string or null — a general category (e.g. "electronics", "kitchen", "tools", "clothing", "furniture", "office supplies")
- "description": string or null — a brief description of the object
- "aliases": array of strings — alternative names or common synonyms
- "keywords": array of strings — searchable tags relevant to the object
- "color": string or null — the primary color or color description
- "material": string or null — the primary material (e.g. "plastic", "metal", "wood", "fabric")
- "condition_notes": string or null — any visible condition notes (e.g. "good condition", "minor scratches", "worn")

Return ONLY valid JSON with no additional text, no markdown fences, no explanation."""
IDENTIFY_PROMPT = SYSTEM_PROMPT + "\n\nIdentify the object in this image and return the JSON response."

CONFIGS = [
    ("haiku-5-5/low", "claude-haiku-5-5", "low"),
    ("haiku-5-5/medium", "claude-haiku-5-5", "medium"),
    ("sonnet-5-6/low", "claude-sonnet-5-6", "low"),
    ("sonnet-5-6/medium", "claude-sonnet-5-6", "medium"),
    ("opus-5-6/low", "claude-opus-5-6", "low"),
    ("opus-5-5/low", "claude-opus-5-5", "low"),
]
FALLBACK_MODELS = {"claude-opus-5-6", "claude-opus-5-5", "claude-sonnet-5-6", "claude-fable-5-2"}
FALLBACK_BETA = "server-side-fallback-2026-07-01"

JUDGE_MODEL = "claude-fable-5-2"
JUDGE_EFFORT = "medium"

# USD per million tokens (input, output), from the pricing page, 2026-12-22.
# Haiku 5.5's price is for prompts up to 100K tokens, which these all are.
PRICES = {
    "claude-haiku-5-5": (0.10, 0.50),
    "claude-sonnet-5-6": (2.0, 10.0),
    "claude-sonnet-5": (2.0, 10.0),
    "claude-sonnet-5-5": (2.0, 10.0),
    "claude-opus-5-6": (4.0, 20.0),
    "claude-opus-5-5": (4.0, 20.0),
    "claude-opus-5": (5.0, 25.0),
    "claude-opus-4-8": (5.0, 25.0),
    "claude-fable-5-2": (8.0, 40.0),
}

SAMPLE_PLAN = {"electronics": 17, "hardware": 6, "tools": 6}
SAMPLE_OTHER = 11
SEED = 20261222


def cost(model: str, usage: dict) -> float:
    if model not in PRICES:
        raise SystemExit(f"no price for served model {model!r}; add it to PRICES")
    pin, pout = PRICES[model]
    inp = usage.get("input_tokens", 0)
    inp += 1.25 * usage.get("cache_creation_input_tokens", 0)
    inp += 0.1 * usage.get("cache_read_input_tokens", 0)
    return (inp * pin + usage.get("output_tokens", 0) * pout) / 1e6


# -- data --------------------------------------------------------------------

def load_sample() -> list[dict]:
    con = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    con.row_factory = sqlite3.Row
    rows = con.execute(
        """SELECT i.id, i.name, i.category, i.description, p.storage_key, p.mime_type
           FROM items i
           JOIN photos p ON p.entity_type = 'item' AND p.entity_id = i.id
           WHERE p.id = (SELECT p2.id FROM photos p2
                         WHERE p2.entity_type = 'item' AND p2.entity_id = i.id
                         ORDER BY p2.is_primary DESC, p2.created_at LIMIT 1)
           ORDER BY i.id"""
    ).fetchall()
    items = [dict(r) for r in rows]
    rng = random.Random(SEED)
    sample = []
    for cat, n in SAMPLE_PLAN.items():
        pool = [it for it in items if (it["category"] or "").lower() == cat]
        sample += rng.sample(pool, n)
    others = [it for it in items if (it["category"] or "").lower() not in SAMPLE_PLAN]
    sample += rng.sample(others, SAMPLE_OTHER)
    return sample


def image_path(storage_key: str) -> Path:
    direct = IMAGES / storage_key
    if direct.exists():
        return direct
    matches = list(IMAGES.glob(f"*/{storage_key}*"))
    if not matches:
        raise FileNotFoundError(storage_key)
    return matches[0]


def prepare_image(path: Path, mime: str) -> tuple[str, str]:
    """Mirror image_prep.rs: if the long edge is over 1568px, apply EXIF
    orientation, shrink to fit 1568x1568 and re-encode as WebP quality 80."""
    data = path.read_bytes()
    img = Image.open(io.BytesIO(data))
    if img.width > 1568 or img.height > 1568:
        img = ImageOps.exif_transpose(img)
        img.thumbnail((1568, 1568))
        buf = io.BytesIO()
        img.save(buf, "WEBP", quality=80)
        data, mime = buf.getvalue(), "image/webp"
    return base64.standard_b64encode(data).decode(), mime


# -- candidate calls ---------------------------------------------------------

def parse_answer(text: str):
    """Like parse.rs: accept bare JSON, a fenced block, or JSON inside text."""
    t = text.strip()
    m = re.search(r"```(?:json)?\s*(.*?)```", t, re.S)
    if m:
        t = m.group(1).strip()
    for candidate in (t, t[t.find("{"): t.rfind("}") + 1] if "{" in t else ""):
        try:
            value = json.loads(candidate)
            if isinstance(value, dict) and value.get("name"):
                return value
        except (json.JSONDecodeError, ValueError):
            pass
    return None


def run_candidate(client, label, model, effort, b64, mime) -> dict:
    kwargs = dict(
        model=model,
        max_tokens=16000,
        output_config={"effort": effort},
        messages=[{
            "role": "user",
            "content": [
                {"type": "image", "source": {"type": "base64", "media_type": mime, "data": b64}},
                {"type": "text", "text": IDENTIFY_PROMPT},
            ],
        }],
    )
    start = time.monotonic()
    if model in FALLBACK_MODELS:
        resp = client.beta.messages.create(betas=[FALLBACK_BETA], fallbacks="default", **kwargs)
    else:
        resp = client.messages.create(**kwargs)
    latency = time.monotonic() - start
    text = "".join(b.text for b in resp.content if b.type == "text")
    usage = resp.usage.to_dict()
    served = resp.model
    return {
        "config": label,
        "requested_model": model,
        "model": served,
        "fallback_used": served != model,
        "stop_reason": resp.stop_reason,
        "latency_s": round(latency, 2),
        "usage": {k: usage.get(k, 0) for k in
                  ("input_tokens", "output_tokens", "cache_read_input_tokens", "cache_creation_input_tokens")},
        "cost_usd": cost(served, usage),
        "text": text,
        "parsed": parse_answer(text),
        "request_id": resp._request_id,
    }


# -- judge -------------------------------------------------------------------

GRADE_SCHEMA = {
    "type": "object",
    "properties": {
        "correct_item": {"type": "boolean"},
        "specificity": {"type": "integer", "enum": [0, 1, 2]},
        "fabricated": {"type": "boolean"},
        "note": {"type": "string"},
    },
    "required": ["correct_item", "specificity", "fabricated", "note"],
    "additionalProperties": False,
}


def judge_schema(labels: list[str]) -> dict:
    """One required property per answer label, so no answer can be skipped."""
    return {
        "type": "object",
        "properties": {lab: GRADE_SCHEMA for lab in labels},
        "required": labels,
        "additionalProperties": False,
    }

JUDGE_INSTRUCTIONS = """You are grading answers from a home-inventory app. The app shows a photo of one item to an AI model, which names and describes the item so the owner can find it later by searching.

You get the photo, the owner's saved entry for the item (the reference), and several answers labelled A, B, C, .... Grade every answer independently.

The reference is usually right but may be terse, may contain the owner's private notes (such as "(perhaps bad)" or a question mark), and may describe the item more specifically than the photo shows. The photo is the final authority on what the item is. If the photo shows several things, the reference tells you which one is the item.

For each answer decide:
- correct_item (true/false): does it identify the same kind of object? Different wording is fine, and a more general but accurate name (e.g. "USB charger" for a "20W USB-C wall charger") is correct. A different kind of object, or no usable answer, is incorrect.
- specificity (0, 1 or 2): 0 = generic or wrong; 1 = some useful detail; 2 = captures the identifying details visible in the photo or confirmed by the reference (brand, model, size, count, connector type) that would help the owner find it.
- fabricated (true/false): true if it states a brand, model, size, count or spec as fact that the photo or the reference contradicts, or that cannot be seen and is not in the reference. Hedged guesses ("possibly", "appears to be") are not fabrication.
- note: one short sentence explaining the grade.

Return one grade per answer label."""


def answer_text(answer) -> str:
    if answer is None:
        return "(no usable answer)"
    if isinstance(answer, str):
        return answer
    keep = {k: answer.get(k) for k in ("name", "category", "description", "color", "material")}
    return json.dumps(keep, ensure_ascii=False)


def run_judge(client, item, decoy, candidates, b64, mime, rng) -> dict:
    reference = {"name": item["name"], "category": item["category"], "description": item["description"]}
    entries = [(c["config"], c["parsed"] if c["parsed"] else (c["text"] or None)) for c in candidates]
    entries += [
        ("control:reference", reference),
        ("control:other-item", {"name": decoy["name"], "category": decoy["category"],
                                "description": decoy["description"]}),
        ("control:empty", None),
    ]
    rng.shuffle(entries)
    labels = [chr(ord("A") + i) for i in range(len(entries))]
    answers_block = "\n".join(f"{lab}: {answer_text(ans)}" for lab, (_, ans) in zip(labels, entries))
    prompt = (f"{JUDGE_INSTRUCTIONS}\n\nReference (owner's saved entry):\n"
              f"{json.dumps(reference, ensure_ascii=False)}\n\nAnswers:\n{answers_block}")
    start = time.monotonic()
    resp = client.beta.messages.create(
        model=JUDGE_MODEL,
        max_tokens=16000,
        betas=[FALLBACK_BETA],
        fallbacks="default",
        output_config={"effort": JUDGE_EFFORT,
                       "format": {"type": "json_schema", "schema": judge_schema(labels)}},
        messages=[{"role": "user", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": mime, "data": b64}},
            {"type": "text", "text": prompt},
        ]}],
    )
    latency = time.monotonic() - start
    if resp.stop_reason != "end_turn":
        raise RuntimeError(f"judge stopped with {resp.stop_reason}")
    by_label = json.loads("".join(b.text for b in resp.content if b.type == "text"))
    grades = {}
    for lab, (config, _) in zip(labels, entries):
        if lab not in by_label:
            raise RuntimeError(f"judge returned no grade for {lab}")
        g = by_label[lab]
        grades[config] = {k: g[k] for k in ("correct_item", "specificity", "fabricated", "note")}
    usage = resp.usage.to_dict()
    return {
        "judge_model": resp.model,
        "judge_latency_s": round(latency, 2),
        "judge_usage": {k: usage.get(k, 0) for k in ("input_tokens", "output_tokens")},
        "judge_cost_usd": cost(resp.model, usage),
        "label_order": [config for config, _ in entries],
        "grades": grades,
    }


# -- main --------------------------------------------------------------------

def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="out")
    ap.add_argument("--limit", type=int, default=None, help="only the first N photos")
    ap.add_argument("--cap-usd", type=float, default=12.0)
    ap.add_argument("--check-after", type=int, default=5,
                    help="photos after which the projected total is checked against --cap-usd")
    args = ap.parse_args()

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    results_f, judge_f, errors_f = out / "results.jsonl", out / "judge.jsonl", out / "errors.jsonl"
    done_judged = set()
    spent = 0.0
    if judge_f.exists():
        for line in judge_f.read_text().splitlines():
            row = json.loads(line)
            done_judged.add(row["item_id"])
            spent += row["judge_cost_usd"]
    if results_f.exists():
        for line in results_f.read_text().splitlines():
            row = json.loads(line)
            if row["item_id"] in done_judged:
                spent += row["cost_usd"]

    sample = load_sample()
    decoy_pool = list(sample)
    if args.limit:
        sample = sample[: args.limit]
    (out / "sample.json").write_text(json.dumps(
        [{k: it[k] for k in ("id", "name", "category")} for it in sample], indent=1, ensure_ascii=False))

    client = anthropic.Anthropic(max_retries=4)
    lock = threading.Lock()
    rng_decoy = random.Random(SEED + 1)

    for n, item in enumerate(sample, start=1):
        others = [it for it in decoy_pool if it["id"] != item["id"] and it["category"] != item["category"]]
        decoy = rng_decoy.choice(others)
        if item["id"] in done_judged:
            continue
        b64, mime = prepare_image(image_path(item["storage_key"]), item["mime_type"])

        def one(cfg):
            label, model, effort = cfg
            try:
                return run_candidate(client, label, model, effort, b64, mime)
            except anthropic.APIError as e:
                with lock, errors_f.open("a") as f:
                    f.write(json.dumps({"item_id": item["id"], "config": label, "error": repr(e)}) + "\n")
                return {"config": label, "requested_model": model, "model": model, "fallback_used": False,
                        "stop_reason": "error", "latency_s": None, "usage": {}, "cost_usd": 0.0,
                        "text": "", "parsed": None, "request_id": None, "error": repr(e)}

        with ThreadPoolExecutor(max_workers=len(CONFIGS)) as pool:
            candidates = list(pool.map(one, CONFIGS))

        judged = run_judge(client, item, decoy, candidates, b64, mime, random.Random(f"{SEED}-{item['id']}"))

        with results_f.open("a") as f:
            for c in candidates:
                f.write(json.dumps({"item_id": item["id"], **c, "grade": judged["grades"][c["config"]]},
                                   ensure_ascii=False) + "\n")
        with judge_f.open("a") as f:
            f.write(json.dumps({"item_id": item["id"], "reference": item["name"], "decoy": decoy["name"],
                                **judged}, ensure_ascii=False) + "\n")

        spent += sum(c["cost_usd"] for c in candidates) + judged["judge_cost_usd"]
        print(f"[{n}/{len(sample)}] {item['name'][:50]:50s} spent ${spent:.3f}", flush=True)
        if n == args.check_after:
            projected = spent / n * len(sample)
            print(f"projected total for {len(sample)} photos: ${projected:.2f}", flush=True)
            if projected > args.cap_usd:
                sys.exit(f"projected ${projected:.2f} exceeds cap ${args.cap_usd:.2f}; stopping")

    print(f"done; total spent ${spent:.3f}")


if __name__ == "__main__":
    main()
