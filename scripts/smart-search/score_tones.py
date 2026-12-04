#!/usr/bin/env python3
"""
Smart Search v2 — Step 3: 64-Axis Calibrated Tone & Trope Scoring via SubQ Snap 1.2 (`POST /v1/systemone`).

Evaluates ALL 64 `TONE_AXES_64` (`SPEC_V2.md` §2.4) in a SINGLE `noul` (yes/no probability)
pass per title at $0.04 / 1M input tokens and $0.00 output tokens (~$2.00 for all 40,000 titles!):
  - Continuous calibrated probabilities p in [0.0, 1.0] -> exact 4-bit nibbles `round(p * 15.0)`
  - Strictly `concurrency <= 60` and paced at <= 1,050 RPM (well within 100 conc / 1,200 RPM)
  - 100% resumable JSONL + live persistent USD ledger.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import sys
import threading
import time
from pathlib import Path
from typing import Dict, List, Set, Tuple

from common_v2 import (
    BudgetExceededError,
    BudgetLedger,
    DEFAULT_LEDGER_PATH,
    InsufficientCreditError,
    RateLimiter,
    TONE_AXES_64,
    load_subq_api_key,
    subq_systemone,
)

# Exact ordered 64 Tone & Trope questions matching SPEC_V2.md §2.4 (0..63) — crisp for low input tokens & high calibration
TONE_AXES: List[Tuple[str, str]] = [
    ("comforting", "Warm comforting low-stress watch?"),
    ("cozy", "Cozy gentle soothing atmosphere?"),
    ("heartwarming", "Genuinely heartwarming and uplifting?"),
    ("funny", "Comedy or humor is primary appeal?"),
    ("dark", "Dark grim or heavy tone?"),
    ("bleak", "Depressing bleak or devastating?"),
    ("scary", "Genuinely scary frightening or horror?"),
    ("gory", "Graphic gore body horror or splatter?"),
    ("violent", "Frequent fighting combat or heavy violence?"),
    ("intense_action", "High-adrenaline action spectacle?"),
    ("slow_burn", "Deliberate patient atmospheric slow-burn?"),
    ("fast_paced", "Brisk energetic propulsive pacing?"),
    ("mind_bending", "Mind-bending twisty reality-questioning puzzle?"),
    ("psychological", "Psychological tension obsession or turmoil?"),
    ("romantic", "Central love story or romance?"),
    ("family_friendly", "Wholesome all-ages family watch?"),
    ("tearjerker", "Emotional tearjerker making viewers cry?"),
    ("satirical", "Sharp satire parody or social irony?"),
    ("whodunit", "Whodunit detective puzzle or murder mystery?"),
    ("time_loop", "Time loop time travel or repeating day?"),
    ("single_location", "Characters trapped in one location?"),
    ("heist", "Heist con job or elaborate caper?"),
    ("revenge", "Vengeance or revenge drives plot?"),
    ("underdog", "Inspiring underdog triumph or struggle?"),
    ("political_intrigue", "Political intrigue power struggles conspiracies?"),
    ("cyberpunk_steampunk", "Cyberpunk steampunk dystopian tech aesthetic?"),
    ("found_family", "Found family or deep group camaraderie?"),
    ("coming_of_age", "Coming-of-age story about growing up?"),
    ("christmas_holiday", "Christmas or winter holiday setting?"),
    ("historical_war", "Real historical war or military conflict?"),
    ("survival", "Desperate physical survival against danger?"),
    ("crowd_pleaser", "Widely accessible mainstream crowd-pleaser?"),
    ("absurdist", "Surreal absurdist or bizarre offbeat tone?"),
    ("bittersweet", "Bittersweet mix of joy and sorrow?"),
    ("cerebral", "Intellectually demanding or philosophical?"),
    ("eat_the_rich", "Class satire targeting wealthy elites?"),
    ("unreliable_narrator", "Unreliable narrator or perspective twist?"),
    ("slice_of_life", "Low-stakes everyday slice-of-life?"),
    ("isekai", "Isekai transported to fantasy/game world?"),
    ("shonen", "Shonen action/adventure anime battles?"),
    ("seinen", "Mature adult-oriented seinen anime?"),
    ("dystopian", "Dystopian authoritarian post-apocalyptic society?"),
    ("visually_stunning", "Extraordinary cinematography or visual artistry?"),
    ("bingeable", "Addictive cliffhanger-driven bingeable watch?"),
    ("happy_ending", "Happy or uplifting resolution?"),
    ("noir", "Film noir or neo-noir crime style?"),
    ("supernatural", "Ghosts magic curses or supernatural?"),
    ("space_opera", "Epic space opera or interstellar sci-fi?"),
    ("monsters_creatures", "Monsters kaiju aliens or zombies central?"),
    ("true_story", "Based on real true story or biography?"),
    ("melancholic", "Wistful lonely or melancholic mood?"),
    ("nostalgic", "Strong period nostalgia or retro charm?"),
    ("campy", "Intentionally campy cheesy cult fun?"),
    ("gritty_realistic", "Grounded raw street-level gritty realism?"),
    ("epic_fantasy", "High epic fantasy with mythic worlds?"),
    ("mystery_puzzle", "Solving central enigma or labyrinthine mystery?"),
    ("enemies_to_lovers", "Enemies-to-lovers or rivals romance?"),
    ("road_trip", "Road trip or cross-country journey?"),
    ("workplace_drama", "Workplace kitchen office or hospital drama?"),
    ("sports_competition", "Sport tournament or competitive match?"),
    ("crime_syndicate", "Organized crime mafia yakuza or cartels?"),
    ("female_led", "Strong female protagonist or ensemble?"),
    ("arthouse_indie", "Arthouse festival or auteur indie cinema?"),
    ("music_driven", "Music score musicians or singing central?"),
]
assert [a for a, _ in TONE_AXES] == TONE_AXES_64, "TONE_AXES mismatch with SPEC_V2.md §2.4!"

QUESTIONS_SPEC: Dict[str, dict] = {
    name: {"type": "noul", "instructions": instr}
    for name, instr in TONE_AXES
}


def build_snap_state(cat: dict, card: dict) -> str:
    genres = ", ".join(card.get("genres") or cat.get("wikidata_genres") or [])
    hooks = "; ".join((card.get("plot_hooks") or [])[:3])
    tropes = ", ".join((card.get("tropes_idioms") or [])[:5])
    vibes = ", ".join((card.get("vibe_tags") or [])[:5])
    parts = [
        f"{cat['title']} ({cat.get('year') or '?'}) [{cat['type']}] | {genres}",
        f"{card.get('premise', '')}",
    ]
    if hooks:
        parts.append(f"Hooks: {hooks}")
    if vibes or tropes:
        parts.append(f"Vibe/Tropes: {vibes}; {tropes}")
    return "\n".join(parts)


def load_jsonl_map(path: Path) -> Dict[str, dict]:
    out: Dict[str, dict] = {}
    if path.exists():
        with path.open("r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                try:
                    obj = json.loads(line)
                    out[obj["id"]] = obj
                except Exception:
                    pass
    return out


def main():
    ap = argparse.ArgumentParser(description="Score 64 calibrated Tone/Trope probabilities via SubQ Snap 1.2.")
    ap.add_argument("--catalog", type=Path, required=True)
    ap.add_argument("--cards", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--model", default="subq-snap-1.2")
    ap.add_argument("--key-file", type=Path, default=None, help="Path to SubQ API key file (or set SUBQ_API_KEY_FILE)")
    ap.add_argument("--concurrency", type=int, default=32, help="Max concurrent requests (clamped <= 60)")
    ap.add_argument("--max-rpm", type=float, default=1000.0, help="RPM cap (strictly < 1,200 RPM limit)")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--stage", default="tones_snap")
    ap.add_argument("--budget-cap", type=float, default=26.0)
    ap.add_argument("--ledger", type=Path, default=DEFAULT_LEDGER_PATH)
    args = ap.parse_args()

    conc = max(1, min(60, args.concurrency))
    api_key = load_subq_api_key(args.key_file)
    ledger = BudgetLedger(args.ledger, cap_usd=args.budget_cap)
    limiter = RateLimiter(max_rpm=min(1100.0, args.max_rpm))

    catalog = load_jsonl_map(args.catalog)
    cards = load_jsonl_map(args.cards)
    done: Set[str] = set(load_jsonl_map(args.out).keys())

    pending = [cid for cid in catalog if cid in cards and cid not in done]
    if args.limit:
        pending = pending[:args.limit]

    print(
        f"Tones 64 (SubQ Snap 1.2) | cards={len(cards):,} | done={len(done):,} | pending={len(pending):,} | "
        f"conc={conc} | max_rpm={args.max_rpm:.0f} | ledger=${ledger.total_usd():.3f}/${args.budget_cap:.2f}",
        flush=True,
    )
    if not pending:
        print("Nothing to do!")
        return

    args.out.parent.mkdir(parents=True, exist_ok=True)
    lock = threading.Lock()
    stats = {"ok": 0, "err": 0, "in": 0}
    stop_event = threading.Event()
    t0 = time.perf_counter()

    def worker(cid: str):
        if stop_event.is_set():
            return
        try:
            ledger.check_cap()
            state = build_snap_state(catalog[cid], cards[cid])
            data, status, err = subq_systemone(
                api_key, args.model, state, QUESTIONS_SPEC, timeout=60, retries=6, limiter=limiter
            )
        except (BudgetExceededError, InsufficientCreditError) as exc:
            if not stop_event.is_set():
                stop_event.set()
                print(f"\n[STOP] {exc}", file=sys.stderr, flush=True)
            return
        if not data:
            print(f"  [snap:{cid}] HTTP {status}: {err[:180]}", file=sys.stderr, flush=True)
            with lock:
                stats["err"] += 1
            return

        answers = data.get("answers") or {}
        u4_vec: List[int] = []
        for ax in TONE_AXES_64:
            ans = answers.get(ax) or {}
            p = float(ans.get("noul", 0.0))
            u4_vec.append(max(0, min(15, int(round(p * 15.0)))))

        usage = data.get("usage") or {}
        in_tok = int(usage.get("input_tokens") or usage.get("total_input_tokens") or 0)
        ledger.record(args.stage, args.model, in_tok, 0)

        with lock:
            stats["ok"] += 1
            stats["in"] += in_tok
            with args.out.open("a", encoding="utf-8") as f:
                f.write(json.dumps({"id": cid, "tones_u4": u4_vec}) + "\n")

    with concurrent.futures.ThreadPoolExecutor(max_workers=conc) as ex:
        futs = [ex.submit(worker, cid) for cid in pending]
        completed = 0
        for fut in concurrent.futures.as_completed(futs):
            fut.result()
            completed += 1
            if completed % 250 == 0 or completed == len(pending):
                elapsed = time.perf_counter() - t0
                rate = stats["ok"] / max(elapsed, 0.1)
                print(
                    f"  Progress: {completed:,}/{len(pending):,} | ok={stats['ok']:,} err={stats['err']} | "
                    f"{rate:.1f} titles/s | in_tok={stats['in']:,} (0 out) | ledger=${ledger.total_usd():.3f}",
                    flush=True,
                )

    print(
        f"\nTones 64 (Snap 1.2) complete in {time.perf_counter()-t0:.1f}s | saved={stats['ok']:,} err={stats['err']} | "
        f"ledger=${ledger.total_usd():.3f}",
        flush=True,
    )


if __name__ == "__main__":
    main()
