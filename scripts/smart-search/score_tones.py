#!/usr/bin/env python3
"""
Phase 1, Step 3: Score 32 calibrated Mood/Tone/Trope probabilities per title
using Google's Decisions API (`gemini-decision-1`: $0.10 / 1M input, $0 output!).

All 32 `noul` (yes/no) questions are evaluated in a SINGLE pass per title,
returning calibrated probabilities in [0.01, 0.99] packed later into 32 bytes/title.

100% resumable: skips any ID already present in --out.

Usage:
  export GEMINI_API_KEY="your-key"
  python3 score_tones.py --catalog catalog_test100.jsonl --cards cards_test100.jsonl --out tones_test100.jsonl
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import sys
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Dict, List, Tuple

DECISIONS_URL = "https://generativelanguage.googleapis.com/v1beta/decisions"

# Exact ordered 32-axis Tone & Trope vector (order is part of the binary index contract!)
TONE_AXES: List[Tuple[str, str]] = [
    ("comforting", "Is this a warm, comforting, low-stress watch?"),
    ("cozy", "Does this have a cozy, gentle, soothing atmosphere?"),
    ("heartwarming", "Is this genuinely heartwarming and emotionally uplifting?"),
    ("funny", "Is comedy, humor, or making the viewer laugh a primary appeal?"),
    ("dark", "Is the overall tone dark, grim, or heavy?"),
    ("bleak", "Is the story depressing, bleak, or emotionally devastating?"),
    ("scary", "Is this genuinely scary, frightening, or horror-focused?"),
    ("gory", "Does this feature graphic gore, body horror, or extreme splatter?"),
    ("violent", "Does this center on frequent fighting, combat, or heavy violence?"),
    ("intense_action", "Is this high-adrenaline, fast-paced action or thrilling spectacle?"),
    ("slow_burn", "Is this a deliberate, patient, atmospheric slow-burn story?"),
    ("fast_paced", "Is the pacing brisk, energetic, and propulsive?"),
    ("mind_bending", "Is this a mind-bending, twisty, or reality-questioning puzzle?"),
    ("psychological", "Does this center on psychological tension, obsession, or inner turmoil?"),
    ("romantic", "Is a central love story or romance a core pillar of the plot?"),
    ("family_friendly", "Is this wholesome and broadly suitable for family or all-ages viewing?"),
    ("tearjerker", "Is this a deeply emotional tearjerker likely to make viewers cry?"),
    ("satirical", "Is this sharp satire, parody, or darkly ironic social commentary?"),
    ("whodunit", "Is this a whodunit, detective puzzle, or murder mystery investigation?"),
    ("time_loop", "Does the plot revolve around a time loop, time travel, or repeating day?"),
    ("single_location", "Are characters primarily trapped or confined in one room or single location?"),
    ("heist", "Is a heist, con job, or elaborate caper central to the plot?"),
    ("revenge", "Is vengeance or a quest for revenge a primary driving force?"),
    ("underdog", "Is this an inspiring underdog triumph or sports/competition struggle?"),
    ("political_intrigue", "Does this feature deep political intrigue, power struggles, or conspiracies?"),
    ("cyberpunk_steampunk", "Does this have a cyberpunk, steampunk, or dystopian tech-world aesthetic?"),
    ("found_family", "Is found family or deep group camaraderie a central emotional theme?"),
    ("coming_of_age", "Is this a coming-of-age story about youth, identity, or growing up?"),
    ("christmas_holiday", "Is Christmas or the winter holiday season central to the setting or theme?"),
    ("historical_war", "Is a real historical conflict, war, or military history central to this title?"),
    ("survival", "Is desperate physical survival against danger, nature, or monsters central?"),
    ("crowd_pleaser", "Is this a widely accessible, entertaining mainstream crowd-pleaser?"),
]

QUESTIONS_SPEC = {
    name: {"type": "noul", "instructions": instr}
    for name, instr in TONE_AXES
}


def build_decision_input(cat: dict, card: dict) -> str:
    genres = ", ".join(card.get("genres") or cat.get("wikidata_genres") or [])
    parts = [
        f"Title: {cat['title']} ({cat.get('year') or 'unknown year'}) [{cat['type']}]",
        f"Genres: {genres}",
        f"Premise: {card['premise']}",
        f"Vibe: {card['vibe_card']}",
    ]
    return "\n".join(parts)


def load_jsonl_map(path: Path) -> Dict[str, dict]:
    out = {}
    if path.exists():
        with path.open("r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                obj = json.loads(line)
                out[obj["id"]] = obj
    return out


def call_decisions(api_key: str, model: str, text_input: str) -> Tuple[int, bytes]:
    body = json.dumps({
        "model": model,
        "input": text_input,
        "questions": QUESTIONS_SPEC,
    }).encode("utf-8")
    req = urllib.request.Request(
        DECISIONS_URL,
        data=body,
        headers={
            "x-goog-api-key": api_key,
            "Content-Type": "application/json",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            return resp.status, resp.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()


def main():
    ap = argparse.ArgumentParser(description="Score 32 calibrated Tone/Trope probabilities via gemini-decision-1.")
    ap.add_argument("--catalog", type=Path, required=True)
    ap.add_argument("--cards", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--model", default="gemini-decision-1")
    ap.add_argument("--concurrency", type=int, default=12)
    ap.add_argument("--limit", type=int, default=0)
    args = ap.parse_args()

    api_key = os.environ.get("GEMINI_API_KEY", "").strip()
    if not api_key:
        sys.exit("Error: set GEMINI_API_KEY in your environment before running.")

    catalog = load_jsonl_map(args.catalog)
    cards = load_jsonl_map(args.cards)
    done = set(load_jsonl_map(args.out).keys())

    pending = [cid for cid in cards.keys() if cid in catalog and cid not in done]
    if args.limit:
        pending = pending[:args.limit]

    print(
        f"Cards: {len(cards)} | already scored: {len(done)} | pending: {len(pending)} | "
        f"model: {args.model} ({len(TONE_AXES)} axes)"
    )
    if not pending:
        print("Nothing to do!")
        return

    args.out.parent.mkdir(parents=True, exist_ok=True)
    lock = threading.Lock()
    stats = {"ok": 0, "err": 0, "in_tokens": 0}
    axis_names = [a for a, _ in TONE_AXES]

    def worker(cid: str):
        text_in = build_decision_input(catalog[cid], cards[cid])
        for attempt in range(5):
            status, raw = call_decisions(api_key, args.model, text_in)
            if status == 200:
                data = json.loads(raw.decode("utf-8"))
                answers = data.get("answers") or {}
                probs = []
                for name in axis_names:
                    ans = answers.get(name) or {}
                    p = float(ans.get("noul", 0.0))
                    probs.append(round(p, 4))
                usage = data.get("usage") or {}
                in_tok = int(usage.get("total_input_tokens") or usage.get("total_tokens") or 0)
                row = {"id": cid, "tones": probs}
                with lock:
                    stats["ok"] += 1
                    stats["in_tokens"] += in_tok
                    with args.out.open("a", encoding="utf-8") as f:
                        f.write(json.dumps(row) + "\n")
                return
            if status in (429, 500, 502, 503, 504):
                time.sleep(min(60, 2 ** (attempt + 1)))
                continue
            print(f"  [{cid}] HTTP {status}: {raw.decode('utf-8', 'replace')[:250]}", file=sys.stderr)
            break
        with lock:
            stats["err"] += 1

    t0 = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.concurrency) as ex:
        futs = [ex.submit(worker, cid) for cid in pending]
        completed = 0
        for f in concurrent.futures.as_completed(futs):
            f.result()
            completed += 1
            if completed % 25 == 0 or completed == len(pending):
                print(
                    f"  Progress: {completed}/{len(pending)} | ok={stats['ok']} err={stats['err']} | "
                    f"in_tokens={stats['in_tokens']:,} (0 output tokens)",
                    flush=True,
                )

    dt = time.perf_counter() - t0
    cost = (stats["in_tokens"] * 0.10) / 1e6
    print(f"\nDone in {dt:.1f}s | scored {stats['ok']} titles -> {args.out}")
    print(f"Input tokens: {stats['in_tokens']:,} | Output tokens: 0 | Est. cost: ${cost:.4f}")


if __name__ == "__main__":
    main()
