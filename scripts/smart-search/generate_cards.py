#!/usr/bin/env python3
"""
Phase 1, Step 2: Generate Premise + Positive-Only Vibe Cards + Natural Queries
using Gemini (default: gemini-3.1-flash-lite, thinkingBudget=0).

Supports TWO modes:
  --mode realtime  : Concurrent direct calls (great for 100-title test run in ~15s)
  --mode batch     : Gemini Batch API (50% off — use this for the full 50,000-title run!)

100% resumable: skips any ID already present in --out.

Usage:
  export GEMINI_API_KEY="your-key"

  # 100-title test run (~$0.015 realtime, ~15s)
  python3 generate_cards.py --catalog catalog_test100.jsonl --out cards_test100.jsonl --mode realtime

  # Full 50k run (~$5.50-$6.50 in Batch API, 50% off)
  python3 generate_cards.py --catalog catalog_50k.jsonl --out cards_50k.jsonl --mode batch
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
from typing import Dict, List, Optional, Tuple

BASE_URL = "https://generativelanguage.googleapis.com"
CANONICAL_GENRES = [
    "Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary",
    "Drama", "Family", "Fantasy", "History", "Horror", "Music", "Mystery",
    "Romance", "Sci-Fi", "Thriller", "War", "Western",
]

TONE_KEYS = [
    "comforting", "cozy", "heartwarming", "funny", "dark", "bleak", "scary", "gory",
    "violent", "intense_action", "slow_burn", "fast_paced", "mind_bending", "psychological",
    "romantic", "family_friendly", "tearjerker", "satirical", "whodunit", "time_loop",
    "single_location", "heist", "revenge", "underdog", "political_intrigue",
    "cyberpunk_steampunk", "found_family", "coming_of_age", "christmas_holiday",
    "historical_war", "survival", "crowd_pleaser",
]

SYSTEM_INSTRUCTION = """You generate concise, factual, high-recall movie/TV/anime search cards for a semantic media search engine.

Return a JSON array with one object per input item, in the EXACT same order, preserving the integer "idx" (0, 1, 2, ...).
Each object MUST have:
- "idx": exact integer index from input
- "genres": 1 to 4 genres strictly from: Action, Adventure, Animation, Comedy, Crime, Documentary, Drama, Family, Fantasy, History, Horror, Music, Mystery, Romance, Sci-Fi, Thriller, War, Western
- "premise": 1-2 crisp sentences describing the iconic plot hook, concrete setting, and main conflict.
- "vibe_card": 50-75 words covering mood, tone, pacing, style, themes, tropes, and 2-3 comparable titles.
  CRITICAL: Describe ONLY what the title IS. NEVER write negative descriptions like "not cozy", "not comforting", or "opposite of lighthearted".
- "queries": 5 short natural search phrases viewers would type (mix mood queries AND tip-of-the-tongue plot queries).
- "tones": JSON object scoring ONLY the strongly applicable axes (integer 1-10, omit axes that don't apply) from: comforting, cozy, heartwarming, funny, dark, bleak, scary, gory, violent, intense_action, slow_burn, fast_paced, mind_bending, psychological, romantic, family_friendly, tearjerker, satirical, whodunit, time_loop, single_location, heist, revenge, underdog, political_intrigue, cyberpunk_steampunk, found_family, coming_of_age, christmas_holiday, historical_war, survival, crowd_pleaser.

If a title is obscure and you are uncertain about specific plot details, rely strictly on the provided metadata without inventing facts."""

# Approximate standard rates (Batch API is 50% off)
MODEL_RATES = {
    "gemini-3.1-flash-lite": (0.25, 1.50),
    "gemini-3.5-flash-lite": (0.30, 2.50),
    "gemini-3.8-flash": (0.75, 3.75),
    "gemini-2.5-flash-lite": (0.10, 0.40),
}


def format_chunk_prompt(chunk: List[dict]) -> str:
    lines = ["Generate search cards for these titles:\n"]
    for idx, it in enumerate(chunk):
        meta = [
            f"idx={idx}",
            f"title={it['title']}",
            f"type={it['type']}",
        ]
        if it.get("year"):
            meta.append(f"year={it['year']}")
        if it.get("country"):
            meta.append(f"country={it['country']}")
        if it.get("director_or_creator"):
            meta.append(f"creator={it['director_or_creator']}")
        if it.get("wikidata_genres"):
            meta.append(f"hints={', '.join(it['wikidata_genres'][:4])}")
        lines.append("- " + " | ".join(meta))
    return "\n".join(lines)


def build_generate_request(chunk: List[dict], disable_thinking: bool = True) -> dict:
    gen_cfg: dict = {
        "temperature": 0.2,
        "responseMimeType": "application/json",
    }
    if disable_thinking:
        gen_cfg["thinkingConfig"] = {"thinkingBudget": 0}
    return {
        "systemInstruction": {"parts": [{"text": SYSTEM_INSTRUCTION}]},
        "contents": [{"role": "user", "parts": [{"text": format_chunk_prompt(chunk)}]}],
        "generationConfig": gen_cfg,
    }


def api_request(
    method: str,
    url: str,
    api_key: str,
    body: Optional[bytes] = None,
    content_type: str = "application/json",
    extra_headers: Optional[Dict[str, str]] = None,
    timeout: int = 120,
) -> Tuple[int, bytes, dict]:
    headers = {"x-goog-api-key": api_key}
    if body is not None:
        headers["Content-Type"] = content_type
    if extra_headers:
        headers.update(extra_headers)
    req = urllib.request.Request(url, data=body, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, resp.read(), dict(resp.headers)
    except urllib.error.HTTPError as e:
        return e.code, e.read(), dict(e.headers)


def parse_card_list(raw_text: str, chunk_ids: List[str]) -> List[dict]:
    txt = raw_text.strip()
    if txt.startswith("```"):
        txt = txt.split("\n", 1)[-1].rsplit("```", 1)[0].strip()
    parsed = json.loads(txt)
    if isinstance(parsed, dict) and "items" in parsed:
        parsed = parsed["items"]
    if not isinstance(parsed, list):
        return []
    valid = []
    seen_idx = set()
    allowed_genres = set(CANONICAL_GENRES)
    allowed_tones = set(TONE_KEYS)
    for pos, obj in enumerate(parsed):
        if not isinstance(obj, dict):
            continue
        raw_idx = obj.get("idx")
        idx = int(raw_idx) if isinstance(raw_idx, (int, float)) else pos
        if idx < 0 or idx >= len(chunk_ids) or idx in seen_idx:
            continue
        seen_idx.add(idx)
        cid = chunk_ids[idx]
        premise = str(obj.get("premise") or "").strip()
        vibe = str(obj.get("vibe_card") or "").strip()
        queries = [str(q).strip() for q in (obj.get("queries") or []) if str(q).strip()]
        genres = [g for g in (obj.get("genres") or []) if g in allowed_genres]
        tones_raw = obj.get("tones") or {}
        tones = {}
        if isinstance(tones_raw, dict):
            for k, v in tones_raw.items():
                if k in allowed_tones and isinstance(v, (int, float)) and v > 0:
                    tones[k] = round(min(10.0, max(0.0, float(v))) / 10.0, 3)
        if premise and vibe:
            valid.append({
                "id": cid,
                "genres": genres,
                "premise": premise,
                "vibe_card": vibe,
                "queries": queries[:6],
                "tones": tones,
            })
    return valid


def load_done_ids(out_path: Path) -> set:
    done = set()
    if out_path.exists():
        with out_path.open("r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                try:
                    done.add(json.loads(line)["id"])
                except Exception:
                    pass
    return done


# ---------------------------------------------------------------------------
# Realtime mode (concurrent direct calls — fast for 100-title test)
# ---------------------------------------------------------------------------

def run_realtime(
    pending: List[dict],
    out_path: Path,
    api_key: str,
    model: str,
    chunk_size: int,
    concurrency: int,
    disable_thinking: bool,
    vertex: bool = False,
):
    chunks = [pending[i:i + chunk_size] for i in range(0, len(pending), chunk_size)]
    if vertex:
        url = f"https://aiplatform.googleapis.com/v1/publishers/google/models/{model}:generateContent"
    else:
        url = f"{BASE_URL}/v1beta/models/{model}:generateContent"
    write_lock = threading.Lock()
    totals = {"in": 0, "out": 0, "ok": 0, "err": 0}

    def worker(chunk_idx: int, chunk: List[dict]):
        payload = json.dumps(build_generate_request(chunk, disable_thinking)).encode("utf-8")
        chunk_ids = [c["id"] for c in chunk]
        for attempt in range(5):
            status, raw, _ = api_request("POST", url, api_key, payload, timeout=90)
            if status == 200:
                data = json.loads(raw.decode("utf-8"))
                usage = data.get("usageMetadata") or {}
                in_tok = int(usage.get("promptTokenCount") or 0)
                out_tok = int(usage.get("candidatesTokenCount") or 0) + int(usage.get("thoughtsTokenCount") or 0)
                try:
                    text = data["candidates"][0]["content"]["parts"][0]["text"]
                    cards = parse_card_list(text, chunk_ids)
                except Exception as exc:
                    print(f"  [chunk {chunk_idx}] JSON parse error: {exc}", file=sys.stderr)
                    cards = []
                with write_lock:
                    totals["in"] += in_tok
                    totals["out"] += out_tok
                    totals["ok"] += len(cards)
                    with out_path.open("a", encoding="utf-8") as f:
                        for c in cards:
                            f.write(json.dumps(c, ensure_ascii=False) + "\n")
                return
            if status in (429, 500, 502, 503, 504):
                wait = min(60, 2 ** (attempt + 1))
                time.sleep(wait)
                continue
            print(f"  [chunk {chunk_idx}] HTTP {status}: {raw.decode('utf-8', 'replace')[:300]}", file=sys.stderr)
            break
        with write_lock:
            totals["err"] += len(chunk)

    t0 = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as ex:
        futs = [ex.submit(worker, i, ch) for i, ch in enumerate(chunks)]
        done_chunks = 0
        for f in concurrent.futures.as_completed(futs):
            f.result()
            done_chunks += 1
            if done_chunks % 5 == 0 or done_chunks == len(chunks):
                print(
                    f"  Progress: {done_chunks}/{len(chunks)} chunks | "
                    f"cards={totals['ok']} err={totals['err']} | "
                    f"tokens={totals['in']:,} in / {totals['out']:,} out",
                    flush=True,
                )

    dt = time.perf_counter() - t0
    r_in, r_out = MODEL_RATES.get(model, (0.25, 1.50))
    cost = (totals["in"] * r_in + totals["out"] * r_out) / 1e6
    print(f"\nDone in {dt:.1f}s | saved {totals['ok']} cards to {out_path}")
    print(f"Tokens: {totals['in']:,} in / {totals['out']:,} out | Est. cost (realtime): ${cost:.4f}")


# ---------------------------------------------------------------------------
# Batch API mode (50% off — recommended for full 50,000-title build!)
# ---------------------------------------------------------------------------

def upload_jsonl_file(jsonl_path: Path, api_key: str) -> str:
    """Resumable upload to Gemini Files API; returns 'files/...' resource name."""
    raw = jsonl_path.read_bytes()
    init_url = f"{BASE_URL}/upload/v1beta/files"
    meta = json.dumps({"file": {"display_name": jsonl_path.name}}).encode("utf-8")
    status, resp_body, headers = api_request(
        "POST",
        init_url,
        api_key,
        body=meta,
        extra_headers={
            "X-Goog-Upload-Protocol": "resumable",
            "X-Goog-Upload-Command": "start",
            "X-Goog-Upload-Header-Content-Length": str(len(raw)),
            "X-Goog-Upload-Header-Content-Type": "application/jsonl",
        },
    )
    if status not in (200, 201):
        raise RuntimeError(f"File upload init failed ({status}): {resp_body.decode('utf-8', 'replace')}")
    upload_url = headers.get("x-goog-upload-url") or headers.get("X-Goog-Upload-URL")
    if not upload_url:
        raise RuntimeError(f"Missing x-goog-upload-url header: {headers}")

    status, resp_body, _ = api_request(
        "POST",
        upload_url,
        api_key,
        body=raw,
        content_type="application/jsonl",
        extra_headers={
            "X-Goog-Upload-Offset": "0",
            "X-Goog-Upload-Command": "upload, finalize",
        },
        timeout=300,
    )
    if status not in (200, 201):
        raise RuntimeError(f"File upload finalize failed ({status}): {resp_body.decode('utf-8', 'replace')}")
    info = json.loads(resp_body.decode("utf-8"))
    return info["file"]["name"]


def run_batch(
    pending: List[dict],
    out_path: Path,
    api_key: str,
    model: str,
    chunk_size: int,
    disable_thinking: bool,
    poll_interval: int,
):
    work_dir = out_path.parent / f".batch_{out_path.stem}"
    work_dir.mkdir(parents=True, exist_ok=True)
    req_jsonl = work_dir / "requests.jsonl"
    state_file = work_dir / "job_state.json"

    # Map chunk key -> expected IDs
    chunks = [pending[i:i + chunk_size] for i in range(0, len(pending), chunk_size)]
    key_to_ids: Dict[str, set] = {}

    if state_file.exists():
        state = json.loads(state_file.read_text())
        job_name = state["job_name"]
        key_to_ids = {k: list(v) for k, v in state["key_to_ids"].items()}
        print(f"Resuming existing batch job: {job_name}", flush=True)
    else:
        with req_jsonl.open("w", encoding="utf-8") as f:
            for idx, ch in enumerate(chunks):
                key = f"chunk-{idx:06d}"
                key_to_ids[key] = [c["id"] for c in ch]
                line = {"key": key, "request": build_generate_request(ch, disable_thinking)}
                f.write(json.dumps(line, ensure_ascii=False) + "\n")

        print(f"Uploading {req_jsonl} ({len(chunks)} batch requests, {req_jsonl.stat().st_size/1e6:.2f} MB)...", flush=True)
        file_name = upload_jsonl_file(req_jsonl, api_key)
        print(f"  Uploaded as {file_name}", flush=True)

        create_url = f"{BASE_URL}/v1beta/models/{model}:batchGenerateContent"
        body = json.dumps({
            "batch": {
                "display_name": f"polarity-cards-{out_path.stem}",
                "input_config": {"file_name": file_name},
            }
        }).encode("utf-8")
        status, resp_body, _ = api_request("POST", create_url, api_key, body=body)
        if status not in (200, 201):
            raise RuntimeError(f"Batch create failed ({status}): {resp_body.decode('utf-8', 'replace')}")
        job = json.loads(resp_body.decode("utf-8"))
        job_name = job["name"]
        state_file.write_text(json.dumps({
            "job_name": job_name,
            "file_name": file_name,
            "key_to_ids": key_to_ids,
        }))
        print(f"Submitted batch job: {job_name}", flush=True)

    # Poll until complete
    poll_url = f"{BASE_URL}/v1beta/{job_name}"
    while True:
        status, resp_body, _ = api_request("GET", poll_url, api_key)
        if status != 200:
            print(f"  Poll error ({status}): {resp_body.decode('utf-8', 'replace')[:200]}", file=sys.stderr)
            time.sleep(poll_interval)
            continue
        info = json.loads(resp_body.decode("utf-8"))
        meta = info.get("metadata") or info
        state_str = meta.get("state") or info.get("state") or ("JOB_STATE_SUCCEEDED" if info.get("done") else "RUNNING")
        print(f"  Batch state: {state_str}", flush=True)
        if info.get("done") or state_str in ("JOB_STATE_SUCCEEDED", "JOB_STATE_FAILED", "JOB_STATE_CANCELLED"):
            if state_str == "JOB_STATE_FAILED" or info.get("error"):
                raise RuntimeError(f"Batch failed: {json.dumps(info)[:500]}")
            resp_obj = info.get("response") or info.get("dest") or meta.get("output") or {}
            out_file = resp_obj.get("responsesFile") or resp_obj.get("fileName") or resp_obj.get("responses_file")
            if not out_file:
                raise RuntimeError(f"Could not find output file name in batch response: {json.dumps(info)[:600]}")
            break
        time.sleep(poll_interval)

    # Download results JSONL
    dl_url = f"{BASE_URL}/download/v1beta/{out_file}:download?alt=media"
    print(f"Downloading batch output {out_file}...", flush=True)
    status, raw, _ = api_request("GET", dl_url, api_key, timeout=300)
    if status != 200:
        raise RuntimeError(f"Download failed ({status}): {raw.decode('utf-8', 'replace')[:300]}")

    saved, in_tok, out_tok = 0, 0, 0
    with out_path.open("a", encoding="utf-8") as f:
        for line in raw.decode("utf-8").splitlines():
            if not line.strip():
                continue
            row = json.loads(line)
            key = row.get("key")
            resp = row.get("response") or {}
            usage = resp.get("usageMetadata") or {}
            in_tok += int(usage.get("promptTokenCount") or 0)
            out_tok += int(usage.get("candidatesTokenCount") or 0) + int(usage.get("thoughtsTokenCount") or 0)
            try:
                text = resp["candidates"][0]["content"]["parts"][0]["text"]
                cards = parse_card_list(text, key_to_ids.get(key, []))
            except Exception:
                cards = []
            for c in cards:
                f.write(json.dumps(c, ensure_ascii=False) + "\n")
                saved += 1

    r_in, r_out = MODEL_RATES.get(model, (0.25, 1.50))
    cost_batch = 0.5 * (in_tok * r_in + out_tok * r_out) / 1e6
    state_file.unlink(missing_ok=True)
    print(f"\nBatch complete! Saved {saved} cards to {out_path}")
    print(f"Tokens: {in_tok:,} in / {out_tok:,} out | Est. cost (50% off Batch): ${cost_batch:.4f}")


def main():
    ap = argparse.ArgumentParser(description="Generate Premise + Positive-Only Vibe Cards via Gemini API.")
    ap.add_argument("--catalog", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--model", default="gemini-3.1-flash-lite")
    ap.add_argument("--mode", choices=["realtime", "batch"], default="realtime")
    ap.add_argument("--chunk-size", type=int, default=5, help="Titles per prompt (default 5)")
    ap.add_argument("--concurrency", type=int, default=8, help="Concurrent workers in realtime mode")
    ap.add_argument("--limit", type=int, default=0, help="Optional cap on titles to process (0 = all)")
    ap.add_argument("--poll-interval", type=int, default=20, help="Batch poll interval in seconds")
    ap.add_argument("--allow-thinking", action="store_true", help="Keep thinking tokens enabled (not recommended)")
    ap.add_argument("--vertex", action="store_true", help="Use Vertex AI Express endpoint (aiplatform.googleapis.com)")
    args = ap.parse_args()

    api_key = os.environ.get("GEMINI_API_KEY", "").strip()
    if not api_key:
        sys.exit("Error: set GEMINI_API_KEY in your environment before running.")

    done = load_done_ids(args.out)
    pending = []
    with args.catalog.open("r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            obj = json.loads(line)
            if obj["id"] not in done:
                pending.append(obj)
                if args.limit and len(pending) >= args.limit:
                    break

    print(f"Catalog: {args.catalog} | already done: {len(done)} | pending: {len(pending)} | model: {args.model} ({args.mode})")
    if not pending:
        print("Nothing to do!")
        return

    args.out.parent.mkdir(parents=True, exist_ok=True)
    if args.mode == "realtime":
        run_realtime(
            pending, args.out, api_key, args.model,
            args.chunk_size, args.concurrency, not args.allow_thinking,
            vertex=args.vertex,
        )
    else:
        run_batch(
            pending, args.out, api_key, args.model,
            args.chunk_size, not args.allow_thinking, args.poll_interval,
        )


if __name__ == "__main__":
    main()
