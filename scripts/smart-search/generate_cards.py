#!/usr/bin/env python3
"""
Smart Search v2 — Step 2: Grounded Anti-Slop Structured Card Builder via SubQ Savant 1.4.

Generates compact, factual, positive-only media search cards stored in the offline index:
  - Uses SubQ `subq-savant-1.4` (`reasoning_effort="low"`, `temperature=1`, strict `json_schema`)
  - Strictly `concurrency <= 8` (respecting single-org 10-req limit, never dual-wielding keys!)
  - Omits tones (scored separately at $0 output by `score_tones.py` via `subq-snap-1.2`!)
  - Chunk size 5 + per-ID completeness retry (zero silent drops) + 100% resumable JSONL
  - Cleanly stops on HTTP 402 or --budget-cap so progress is safely resumable.

Usage:
  python3 generate_cards.py --catalog work/catalog_pilot500.jsonl --out work/cards_pilot500.jsonl \
      --key-file /path/to/key --chunk-size 5 --concurrency 8 --budget-cap 14.50
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import sys
import threading
import time
from pathlib import Path
from typing import Dict, List, Optional, Set, Tuple

from common_v2 import (
    BudgetExceededError,
    BudgetLedger,
    CANONICAL_GENRES,
    DEFAULT_LEDGER_PATH,
    InsufficientCreditError,
    load_subq_api_key,
    subq_chat_completions,
)

SYSTEM_INSTRUCTION = """You generate dense, factual, anti-slop structured search cards for a media search engine (movies, TV series, anime).

STRICT RULES:
1. Ground every fact in the provided Wikidata metadata and your verified knowledge. For obscure titles where plot details are uncertain, rely strictly on the provided metadata without inventing facts.
2. NEVER use filler prose ("explores themes of", "must navigate", "captures the essence", "compelling blend"). Write concrete nouns, settings, actions, and tropes.
3. POSITIVE-ONLY DESCRIPTIONS: Describe ONLY what the title IS. Never write negative phrases ("not scary", "not cozy").
4. Return JSON object {"items": [...]} with EXACTLY one object per input item preserving integer "idx". Keep arrays crisp and compact!

Fields per item:
- idx: exact integer index from input
- genres: 1-4 genres from allowed enum
- premise: 1 crisp sentence (max 30 words) naming situation, setting, and hook
- plot_hooks: 3-4 short tip-of-the-tongue memory hooks (concrete scenes viewers remember when forgetting the title)
- tropes_idioms: 4-6 canonical tropes/idioms/micro-genres (e.g. "eat the rich", "unreliable narrator", "time loop", "enemies to lovers", "slow burn", "found family", "folk horror", "cozy mystery")
- vibe_tags: 4-6 short mood/pacing/aesthetic descriptors
- aliases_nicknames: 0-4 alternate/original/romaji titles, acronyms, or iconic character names (e.g. "Shingeki no Kyojin", "ATLA", "FMAB", "Heisenberg"); [] if none
- cast: up to 4 top-billed lead actors (only if certain; [] if obscure)
- directors_creators: up to 2 main directors or showrunners
- studios_networks: up to 2 notable studios/networks (e.g. "A24", "Studio Ghibli", "Pixar", "HBO", "MAPPA", "Netflix", "Apple TV")
- franchises: 0-2 franchise/series names if part of one
- award_tags: 0-3 prestigious awards WON (only: "Oscar", "Palme d'Or", "Golden Lion", "Golden Bear", "Emmy", "BAFTA", "Golden Globe", "Sundance", "Cannes", "Peabody", "César", "Anime of the Year", "Annie Award", "Hugo Award", "Independent Spirit"). NEVER Razzies.
- cert_bucket: 0=Unknown, 1=G/TV-G, 2=PG/TV-PG, 3=PG-13/TV-14, 4=R/TV-MA, 5=NC-17
- locations: 0-3 story settings/locations
- why_tags: EXACTLY 3 ultra-short Title Case UI micro-badges (1-3 words, <= 22 chars each)
- comparable_titles: 3-4 closely related titles (names only)
- queries: 6-8 short diverse natural search queries (mix tip-of-the-tongue plot, mood, "like X but Y", entity+vibe, idiom)."""

CARD_JSON_SCHEMA = {
    "name": "smart_search_cards_v2",
    "strict": True,
    "schema": {
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "idx": {"type": "integer"},
                        "genres": {
                            "type": "array",
                            "items": {"type": "string", "enum": CANONICAL_GENRES},
                        },
                        "premise": {"type": "string"},
                        "plot_hooks": {"type": "array", "items": {"type": "string"}},
                        "tropes_idioms": {"type": "array", "items": {"type": "string"}},
                        "vibe_tags": {"type": "array", "items": {"type": "string"}},
                        "aliases_nicknames": {"type": "array", "items": {"type": "string"}},
                        "cast": {"type": "array", "items": {"type": "string"}},
                        "directors_creators": {"type": "array", "items": {"type": "string"}},
                        "studios_networks": {"type": "array", "items": {"type": "string"}},
                        "franchises": {"type": "array", "items": {"type": "string"}},
                        "award_tags": {"type": "array", "items": {"type": "string"}},
                        "cert_bucket": {"type": "integer"},
                        "locations": {"type": "array", "items": {"type": "string"}},
                        "why_tags": {"type": "array", "items": {"type": "string"}},
                        "comparable_titles": {"type": "array", "items": {"type": "string"}},
                        "queries": {"type": "array", "items": {"type": "string"}},
                    },
                    "required": [
                        "idx", "genres", "premise", "plot_hooks", "tropes_idioms",
                        "vibe_tags", "aliases_nicknames", "cast", "directors_creators",
                        "studios_networks", "franchises", "award_tags", "cert_bucket",
                        "locations", "why_tags", "comparable_titles", "queries",
                    ],
                    "additionalProperties": False,
                },
            }
        },
        "required": ["items"],
        "additionalProperties": False,
    },
}


def format_chunk(chunk: List[dict]) -> str:
    lines = ["Generate compact structured search cards for these titles:\n"]
    for idx, it in enumerate(chunk):
        parts = [f"idx={idx}", f"title={it['title']}", f"type={it['type']}"]
        if it.get("year"):
            parts.append(f"year={it['year']}")
        if it.get("country"):
            parts.append(f"country={it['country']}")
        if it.get("wikidata_genres"):
            parts.append(f"hints={','.join(it['wikidata_genres'][:4])}")
        if it.get("directors"):
            parts.append(f"dir={','.join(it['directors'][:2])}")
        if it.get("cast"):
            parts.append(f"cast={','.join(it['cast'][:4])}")
        if it.get("studios"):
            parts.append(f"studio={','.join(it['studios'][:2])}")
        lines.append("- " + " | ".join(parts))
    return "\n".join(lines)


COMPACT_SYSTEM_INSTRUCTION = """Generate compact, factual, positive-only media search cards as JSON {"items": [...]} preserving integer "idx". No filler prose, no negative descriptions ("not scary"), no invented facts for obscure titles.
Per item:
- genres: 1-3 allowed enum
- premise: 1 short sentence (<=22 words)
- plot_hooks: 2-3 short concrete scene hooks
- tropes_idioms: 3-4 canonical tropes/idioms
- vibe_tags: 3-4 short mood/style words
- aliases_nicknames: 0-3 alt/romaji titles or acronyms
- cast: 0-3 lead actors (if certain)
- directors_creators: 0-2 main directors/creators
- studios_networks: 0-2 notable studios/networks
- franchises: 0-1 franchise name
- award_tags: 0-2 prestigious awards WON (no Razzies)
- cert_bucket: 0..5
- locations: 0-2 story settings
- why_tags: 3 short Title Case badges (1-2 words)
- comparable_titles: 2-3 related titles
- queries: 4-5 short natural search queries (plot/mood/trope/like-X; do not just repeat the title)."""

TAIL_SYSTEM_INSTRUCTION = """Emit terse, factual, positive-only media search cards as JSON {"items":[...]} preserving "idx". No filler, no negative phrasing, no invented plot for obscure titles (rely strictly on provided metadata).
Per item: genres(1-3 enum), premise(<=18w), plot_hooks(2 short concrete hooks), tropes_idioms(2-3), vibe_tags(2-3), why_tags(3 Title Case 1-2w badges), queries(3 short natural plot/mood/trope queries; do not just repeat the title)."""

TAIL_CARD_JSON_SCHEMA = {
    "name": "smart_search_cards_tail",
    "strict": True,
    "schema": {
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "idx": {"type": "integer"},
                        "genres": {"type": "array", "items": {"type": "string", "enum": CANONICAL_GENRES}},
                        "premise": {"type": "string"},
                        "plot_hooks": {"type": "array", "items": {"type": "string"}},
                        "tropes_idioms": {"type": "array", "items": {"type": "string"}},
                        "vibe_tags": {"type": "array", "items": {"type": "string"}},
                        "why_tags": {"type": "array", "items": {"type": "string"}},
                        "queries": {"type": "array", "items": {"type": "string"}},
                    },
                    "required": ["idx", "genres", "premise", "plot_hooks", "tropes_idioms", "vibe_tags", "why_tags", "queries"],
                    "additionalProperties": False,
                },
            }
        },
        "required": ["items"],
        "additionalProperties": False,
    },
}


def format_tail_chunk(chunk: List[dict]) -> str:
    lines = []
    for idx, it in enumerate(chunk):
        parts = [f"{idx}:{it['title']}({it.get('year') or ''},{it['type']},{it.get('country') or ''})"]
        if it.get("wikidata_genres"):
            parts.append("g=" + ",".join(it["wikidata_genres"][:3]))
        if it.get("directors"):
            parts.append("d=" + ",".join(it["directors"][:2]))
        if it.get("cast"):
            parts.append("c=" + ",".join(it["cast"][:3]))
        lines.append(" ".join(parts))
    return "\n".join(lines)


def build_payload(
    chunk: List[dict],
    model: str = "subq-savant-1.4",
    compact: bool = False,
    tail: bool = False,
    reasoning_effort: str = "low",
) -> dict:
    if tail:
        sys_msg = TAIL_SYSTEM_INSTRUCTION
        user_msg = format_tail_chunk(chunk)
        schema = TAIL_CARD_JSON_SCHEMA
    elif compact:
        sys_msg = COMPACT_SYSTEM_INSTRUCTION
        user_msg = format_chunk(chunk)
        schema = CARD_JSON_SCHEMA
    else:
        sys_msg = SYSTEM_INSTRUCTION
        user_msg = format_chunk(chunk)
        schema = CARD_JSON_SCHEMA
    return {
        "model": model,
        "reasoning_effort": reasoning_effort,
        "temperature": 1,
        "messages": [
            {"role": "system", "content": sys_msg},
            {"role": "user", "content": user_msg},
        ],
        "response_format": {
            "type": "json_schema",
            "json_schema": schema,
        },
    }


def _clean_list(raw, cap: int, max_len: int = 120) -> List[str]:
    if not isinstance(raw, list):
        return []
    seen = set()
    out = []
    for x in raw:
        s = str(x or "").strip()
        if not s or len(s) > max_len:
            continue
        sl = s.lower()
        if sl in seen:
            continue
        seen.add(sl)
        out.append(s)
        if len(out) >= cap:
            break
    return out


def parse_cards(raw_text: str, chunk: List[dict]) -> Dict[str, dict]:
    txt = raw_text.strip()
    if txt.startswith("```"):
        txt = txt.split("\n", 1)[-1].rsplit("```", 1)[0].strip()
    parsed = json.loads(txt)
    if isinstance(parsed, dict) and "items" in parsed:
        parsed = parsed["items"]
    if not isinstance(parsed, list):
        return {}
    allowed_genres = set(CANONICAL_GENRES)
    out: Dict[str, dict] = {}
    for pos, obj in enumerate(parsed):
        if not isinstance(obj, dict):
            continue
        raw_idx = obj.get("idx")
        idx = int(raw_idx) if isinstance(raw_idx, (int, float)) else pos
        if idx < 0 or idx >= len(chunk):
            continue
        cid = chunk[idx]["id"]
        if cid in out:
            continue
        premise = str(obj.get("premise") or "").strip()
        plot_hooks = _clean_list(obj.get("plot_hooks"), 6, 120)
        tropes = _clean_list(obj.get("tropes_idioms"), 10, 60)
        vibe_tags = _clean_list(obj.get("vibe_tags"), 10, 60)
        aliases = _clean_list(obj.get("aliases_nicknames"), 6, 80)
        cast = _clean_list(obj.get("cast"), 6, 60) or _clean_list(chunk[idx].get("cast"), 6, 60)
        dirs = _clean_list(obj.get("directors_creators"), 3, 60) or _clean_list(chunk[idx].get("directors"), 3, 60)
        studios = _clean_list(obj.get("studios_networks"), 3, 60) or _clean_list(chunk[idx].get("studios"), 3, 60)
        franchises = _clean_list(obj.get("franchises"), 2, 60)
        award_tags = [
            a for a in _clean_list(obj.get("award_tags"), 4, 40)
            if "razzie" not in a.lower() and "raspberry" not in a.lower()
        ]
        locations = _clean_list(obj.get("locations"), 4, 50)
        try:
            cert_b = max(0, min(5, int(obj.get("cert_bucket") or 0)))
        except Exception:
            cert_b = 0
        why_tags = _clean_list(obj.get("why_tags"), 3, 28)
        comps = _clean_list(obj.get("comparable_titles"), 5, 80)
        queries = _clean_list(obj.get("queries"), 10, 120)
        genres = [g for g in (obj.get("genres") or []) if g in allowed_genres][:4]
        if premise and (plot_hooks or vibe_tags or queries):
            out[cid] = {
                "id": cid,
                "genres": genres,
                "premise": premise,
                "plot_hooks": plot_hooks,
                "tropes_idioms": tropes,
                "vibe_tags": vibe_tags,
                "aliases_nicknames": aliases,
                "cast": cast,
                "directors_creators": dirs,
                "studios_networks": studios,
                "franchises": franchises,
                "award_tags": award_tags,
                "cert_bucket": cert_b,
                "locations": locations,
                "why_tags": why_tags,
                "comparable_titles": comps,
                "queries": queries,
            }
    return out


def load_done_ids(path: Path) -> Set[str]:
    done: Set[str] = set()
    if path.exists():
        with path.open("r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                try:
                    done.add(json.loads(line)["id"])
                except Exception:
                    pass
    return done


def process_chunk_with_retry(
    chunk: List[dict],
    model: str,
    api_key: str,
    ledger: BudgetLedger,
    stage: str,
    compact: bool = False,
    tail: bool = False,
    reasoning_effort: str = "low",
) -> Tuple[List[dict], int, int, int, int]:
    in_tot = cached_tot = out_tot = 0
    collected: Dict[str, dict] = {}

    def call_once(sub: List[dict]) -> Dict[str, dict]:
        nonlocal in_tot, cached_tot, out_tot
        ledger.check_cap()
        payload = build_payload(sub, model=model, compact=compact, tail=tail, reasoning_effort=reasoning_effort)
        data, status, err = subq_chat_completions(api_key, payload, timeout=120, retries=6)
        if not data:
            print(f"  [cards:{model}] HTTP {status}: {err[:200]}", file=sys.stderr, flush=True)
            return {}
        usage = data.get("usage") or {}
        in_t = int(usage.get("prompt_tokens") or 0)
        cached_t = int((usage.get("prompt_tokens_details") or {}).get("cached_tokens") or 0)
        out_t = int(usage.get("completion_tokens") or 0)
        in_tot += in_t
        cached_tot += cached_t
        out_tot += out_t
        ledger.record(stage, model, in_t, out_t, cached_tokens=cached_t)
        try:
            content = data["choices"][0]["message"]["content"]
            return parse_cards(content, sub)
        except Exception as exc:
            print(f"  [cards:{model}] parse error on chunk(n={len(sub)}): {exc}", file=sys.stderr, flush=True)
            return {}

    collected.update(call_once(chunk))
    missing = [it for it in chunk if it["id"] not in collected]
    if missing:
        for item in missing:
            for _ in range(2):
                got = call_once([item])
                if item["id"] in got:
                    collected[item["id"]] = got[item["id"]]
                    break

    return list(collected.values()), in_tot, cached_tot, out_tot, len(chunk) - len(collected)


def main():
    ap = argparse.ArgumentParser(description="Generate Smart Search v2 structured cards via SubQ Savant 1.4.")
    ap.add_argument("--catalog", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--model", default="subq-savant-1.4")
    ap.add_argument("--key-file", type=Path, default=None, help="Path to SubQ API key file (or set SUBQ_API_KEY_FILE)")
    ap.add_argument("--chunk-size", type=int, default=5)
    ap.add_argument("--concurrency", type=int, default=8, help="Max concurrent requests (clamped <= 8 for single-org ToS)")
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--compact", action="store_true", help="Compact prompt for mid-tier titles")
    ap.add_argument("--tail", action="store_true", help="8-field high-throughput tail schema (Wikidata fills cast/dir/studio)")
    ap.add_argument("--reasoning-effort", default="low", choices=["minimal", "low", "medium"], help="SubQ reasoning_effort")
    ap.add_argument("--stage", default="cards_savant")
    ap.add_argument("--budget-cap", type=float, default=14.50)
    ap.add_argument("--ledger", type=Path, default=DEFAULT_LEDGER_PATH)
    args = ap.parse_args()

    # Enforce <= 8 single-org concurrency ceiling
    conc = max(1, min(8, args.concurrency))
    api_key = load_subq_api_key(args.key_file)
    ledger = BudgetLedger(args.ledger, cap_usd=args.budget_cap)
    done = load_done_ids(args.out)

    pending: List[dict] = []
    with args.catalog.open("r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            obj = json.loads(line)
            if obj["id"] in done:
                continue
            pending.append(obj)
            if args.limit and len(pending) >= args.limit:
                break

    print(
        f"Cards v2 (SubQ) | catalog={args.catalog} | model={args.model} | done={len(done):,} | "
        f"pending={len(pending):,} | chunk={args.chunk_size} | conc={conc} | "
        f"ledger=${ledger.total_usd():.3f}/${args.budget_cap:.2f}",
        flush=True,
    )
    if not pending:
        print("Nothing to do!")
        return

    args.out.parent.mkdir(parents=True, exist_ok=True)
    chunks = [pending[i:i + args.chunk_size] for i in range(0, len(pending), args.chunk_size)]

    lock = threading.Lock()
    stats = {"ok": 0, "err": 0, "in": 0, "cached": 0, "out": 0}
    stop_event = threading.Event()
    stop_reason: List[str] = []
    t0 = time.perf_counter()

    def worker(chunk: List[dict]):
        if stop_event.is_set():
            return
        try:
            cards, in_t, cached_t, out_t, failed = process_chunk_with_retry(
                chunk, args.model, api_key, ledger, args.stage,
                compact=args.compact, tail=args.tail, reasoning_effort=args.reasoning_effort,
            )
        except (BudgetExceededError, InsufficientCreditError) as exc:
            if not stop_event.is_set():
                stop_event.set()
                stop_reason.append(str(exc))
                print(f"\n[STOP] {exc}", file=sys.stderr, flush=True)
            return
        with lock:
            stats["ok"] += len(cards)
            stats["err"] += failed
            stats["in"] += in_t
            stats["cached"] += cached_t
            stats["out"] += out_t
            if cards:
                with args.out.open("a", encoding="utf-8") as f:
                    for c in cards:
                        f.write(json.dumps(c, ensure_ascii=False) + "\n")

    with concurrent.futures.ThreadPoolExecutor(max_workers=conc) as ex:
        futs = [ex.submit(worker, ch) for ch in chunks]
        done_chunks = 0
        for fut in concurrent.futures.as_completed(futs):
            fut.result()
            done_chunks += 1
            if done_chunks % 20 == 0 or done_chunks == len(chunks):
                elapsed = time.perf_counter() - t0
                rate = stats["ok"] / max(elapsed, 0.1)
                print(
                    f"  Progress: {done_chunks}/{len(chunks)} chunks | ok={stats['ok']:,} err={stats['err']} | "
                    f"{rate:.1f} cards/s | tok={stats['in']:,}in({stats['cached']:,}cached)/{stats['out']:,}out | "
                    f"ledger=${ledger.total_usd():.3f}",
                    flush=True,
                )

    print(
        f"\nCards v2 complete in {time.perf_counter()-t0:.1f}s | saved={stats['ok']:,} err={stats['err']} | "
        f"ledger=${ledger.total_usd():.3f}",
        flush=True,
    )
    if stop_reason:
        sys.exit(2)


if __name__ == "__main__":
    main()
