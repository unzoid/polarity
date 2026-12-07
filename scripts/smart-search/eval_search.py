#!/usr/bin/env python3
"""
Polarity Smart Search Objective Evaluation Harness (`eval_search.py`).

Drives the compiled Rust `polar-search-eval` binary (auto-detecting PSRC v1 & v2)
against `eval_queries.jsonl` (350 queries, 10 archetypes) and computes:
  - Overall & per-archetype NDCG@10, MRR@10, Recall@20, Franchise Recall@5
  - Negation Violation Rate (query-level & top-10 hit-level)
  - Title Hijack Rate (non-title queries hijacked by Exact/Fuzzy title gates)
  - Semantic Hijack Rate (exact-title queries hijacked into semantic/filter/pivot mode)
  - Intent Routing Accuracy & False Live-Suppression Rate (`should_fetch_live_text=false` on titles)
  - Hard Constraint Satisfaction Rate (multi-constraint queries)
  - p50 / p95 / p99 Query Latency (ms), Cold Load (ms), Steady RAM (MB), Index Size (MB)

Supports optional `--judge-unseen` live dual-judge TREC pooling (Vertex `gemini-3.8-flash`
+ SubQ `subq-savant-1.4`) to grade unjudged top-10 hits so v1 vs v2 comparisons have
zero pooling bias while keeping total eval spend strictly capped.

Usage:
  # Run compiled Rust binary on v1 or v2 index:
  python scripts/smart-search/eval_search.py \
      --index %LOCALAPPDATA%\\app.getpolar.desktop\\polar-search-v1.bin \
      --label v1-baseline \
      --save-report eval_report_v1.json

  # Compare two saved reports side-by-side:
  python scripts/smart-search/eval_search.py --compare eval_report_v1.json eval_report_v2.json
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import math
import os
import re
import struct
import subprocess
import sys
import tempfile
import threading
import unicodedata
import zlib
from collections import defaultdict
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

SCRIPT_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPT_DIR.parent.parent
DEFAULT_QUERIES = SCRIPT_DIR / "eval_queries.jsonl"
DEFAULT_POOL_CACHE = Path(tempfile.gettempdir()) / "polar-eval-cache" / "pooled_qrels.json"

ARCHETYPES = [
    "exact_colliding",
    "typos_nearmiss",
    "plot_memory",
    "relational_analogy",
    "entity_vibe",
    "compositional_negation",
    "multi_constraint",
    "idioms_tropes",
    "non_english_acronyms",
    "recent_tail",
]

# Calibrated tone threshold above which an explicitly negated axis counts as a violation
NEGATION_TONE_THRESHOLD = 0.55

CANONICAL_GENRES = [
    "Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary",
    "Drama", "Family", "Fantasy", "History", "Horror", "Music", "Mystery",
    "Romance", "Sci-Fi", "Thriller", "War", "Western",
]

TONE_AXES_64 = [
    "comforting", "cozy", "heartwarming", "funny", "dark", "bleak", "scary", "gory",
    "violent", "intense_action", "slow_burn", "fast_paced", "mind_bending", "psychological",
    "romantic", "family_friendly", "tearjerker", "satirical", "whodunit", "time_loop",
    "single_location", "heist", "revenge", "underdog", "political_intrigue",
    "cyberpunk_steampunk", "found_family", "coming_of_age", "christmas_holiday",
    "historical_war", "survival", "crowd_pleaser",
    "absurdist", "bittersweet", "cerebral", "eat_the_rich", "unreliable_narrator",
    "slice_of_life", "isekai", "shonen", "seinen", "dystopian", "visually_stunning",
    "bingeable", "happy_ending", "noir", "supernatural", "space_opera",
    "monsters_creatures", "true_story", "melancholic", "nostalgic", "campy",
    "gritty_realistic", "epic_fantasy", "mystery_puzzle", "enemies_to_lovers",
    "road_trip", "workplace_drama", "sports_competition", "crime_syndicate",
    "female_led", "arthouse_indie", "music_driven",
]


def load_index_enrichment(index_path: Optional[Path]) -> Dict[str, Dict[str, Any]]:
    """Read compact per-ID metadata (runtime, country, genres, is_movie, tones) from PSRC v1 or v2."""
    if not index_path or not index_path.exists():
        return {}
    raw = index_path.read_bytes()
    if len(raw) < 12 or raw[:4] != b"PSRC":
        return {}
    ver = struct.unpack("<I", raw[4:8])[0]
    out: Dict[str, Dict[str, Any]] = {}

    if ver == 1:
        fmt = "<4sIIHHIIIII"
        h_size = struct.calcsize(fmt)
        _, _, n, _dim, n_tones, m_len, v_len, t_len, *_ = struct.unpack(fmt, raw[:h_size])
        meta = json.loads(zlib.decompress(raw[h_size:h_size + m_len]).decode("utf-8"))
        t_off = h_size + m_len + v_len
        t_blob = raw[t_off:t_off + t_len]
        for i, m in enumerate(meta):
            gmask = int(m.get("gmask") or 0)
            genres = [g for bit, g in enumerate(CANONICAL_GENRES) if gmask & (1 << bit)]
            tones: Dict[str, float] = {}
            base = i * n_tones
            if base + n_tones <= len(t_blob):
                for a in range(min(n_tones, len(TONE_AXES_64))):
                    v = t_blob[base + a]
                    if v > 0:
                        tones[TONE_AXES_64[a]] = v / 255.0
            mtype = str(m.get("type") or "movie")
            out[str(m["id"])] = {
                "runtime": int(m.get("runtime") or 0),
                "country": str(m.get("country") or ""),
                "genres": genres,
                "media_type": mtype,
                "is_movie": mtype == "movie",
                "tones": tones,
            }
        return out

    if ver == 2:
        # Header: 48 bytes per SPEC_V2.md §3.1
        _, _, _flags, n_docs, _vdim, _nviews, n_tones, _ekind, n_sec, dir_off = struct.unpack("<4sIIIHHHHII", raw[:32])
        sections: Dict[bytes, Tuple[int, int, int, int]] = {}
        for s in range(n_sec):
            off = dir_off + s * 32
            tag, codec, s_off, s_len, r_len = struct.unpack("<4sIQQQ", raw[off:off + 32])
            sections[tag] = (codec, s_off, s_len, r_len)

        def read_sec(tag: bytes) -> bytes:
            if tag not in sections:
                return b""
            codec, s_off, s_len, _ = sections[tag]
            blob = raw[s_off:s_off + s_len]
            return zlib.decompress(blob) if codec == 1 else blob

        m_raw = read_sec(b"META")
        t_raw = read_sec(b"TONE")
        if not m_raw:
            return {}
        pos = 0
        n_why = struct.unpack("<H", m_raw[pos:pos + 2])[0]; pos += 2
        for _ in range(n_why):
            slen = m_raw[pos]; pos += 1 + slen
        pool_len = struct.unpack("<I", m_raw[pos:pos + 4])[0]; pos += 4
        pool = m_raw[pos:pos + pool_len]; pos += pool_len
        rec_fmt = "<IHIHIHIIIHH2sBBBB3H2s"
        rec_sz = struct.calcsize(rec_fmt)  # 48 bytes
        mtype_map = {0: "movie", 1: "series", 2: "anime"}
        for i in range(n_docs):
            r = struct.unpack(rec_fmt, m_raw[pos + i * rec_sz:pos + (i + 1) * rec_sz])
            id_off, id_len = r[0], r[1]
            gmask, _year, runtime, c_bytes, mt_u8, mflags = r[8], r[9], r[10], r[11], r[12], r[13]
            cid = pool[id_off:id_off + id_len].decode("utf-8", errors="replace")
            country = c_bytes.rstrip(b"\x00").decode("ascii", errors="ignore")
            genres = [g for bit, g in enumerate(CANONICAL_GENRES) if gmask & (1 << bit)]
            tones: Dict[str, float] = {}
            stride = (n_tones + 1) // 2
            t_base = i * stride
            if t_base + stride <= len(t_raw):
                for a in range(min(n_tones, len(TONE_AXES_64))):
                    b = t_raw[t_base + (a >> 1)]
                    nib = (b >> 4) if (a & 1) == 0 else (b & 0x0F)
                    if nib > 0:
                        tones[TONE_AXES_64[a]] = nib / 15.0
            mtype = mtype_map.get(mt_u8, "movie")
            is_movie = (mt_u8 == 0) or (mt_u8 == 2 and bool(mflags & 0x01))
            out[cid] = {
                "runtime": int(runtime),
                "country": country,
                "genres": genres,
                "media_type": mtype,
                "is_movie": is_movie,
                "tones": tones,
            }
        return out

    return {}


def fold_norm(text: str) -> str:
    s = unicodedata.normalize("NFKD", text or "")
    s = "".join(ch for ch in s if not unicodedata.combining(ch))
    s = s.lower().replace("ß", "ss").replace("æ", "ae").replace("œ", "oe")
    s = re.sub(r"['’]s\b", "", s)
    s = re.sub(r"[^a-z0-9]+", " ", s).strip()
    return s


def percentile(values: List[float], p: float) -> float:
    if not values:
        return 0.0
    xs = sorted(values)
    k = (len(xs) - 1) * (p / 100.0)
    lo = math.floor(k)
    hi = math.ceil(k)
    if lo == hi:
        return xs[int(k)]
    return xs[lo] + (xs[hi] - xs[lo]) * (k - lo)


def load_queries(path: Path) -> List[Dict[str, Any]]:
    rows = []
    with path.open("r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def load_pool_cache(path: Path) -> Dict[str, Dict[str, Dict[str, Any]]]:
    if path and path.exists():
        try:
            return json.loads(path.read_text(encoding="utf-8"))
        except Exception:
            return {}
    return {}


def save_pool_cache(path: Path, data: Dict[str, Dict[str, Dict[str, Any]]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")
    tmp.replace(path)


def find_or_build_eval_bin(bin_arg: Optional[Path], build: bool) -> Path:
    if bin_arg:
        if not bin_arg.exists():
            raise FileNotFoundError(f"Specified eval binary not found: {bin_arg}")
        return bin_arg
    exe_name = "polar-search-eval.exe" if os.name == "nt" else "polar-search-eval"
    release_bin = REPO_ROOT / "target" / "release" / exe_name
    if build or not release_bin.exists():
        print(f"Building compiled Rust binary `{exe_name}` (release)...", flush=True)
        cmd = ["cargo", "build", "--release", "-p", "polar-index", "--bin", "polar-search-eval"]
        res = subprocess.run(cmd, cwd=str(REPO_ROOT))
        if res.returncode != 0:
            raise RuntimeError(f"cargo build failed with exit code {res.returncode}")
    if not release_bin.exists():
        raise FileNotFoundError(f"Expected binary not found at {release_bin}")
    return release_bin


def run_rust_eval(
    eval_bin: Path,
    index_path: Path,
    queries_path: Path,
    out_jsonl: Path,
    top_k: int = 20,
    extra_args: Optional[List[str]] = None,
) -> None:
    if not index_path.exists():
        raise FileNotFoundError(f"Index binary not found: {index_path}")
    out_jsonl.parent.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(eval_bin),
        "--index", str(index_path),
        "--queries", str(queries_path),
        "--top-k", str(top_k),
        "--out", str(out_jsonl),
    ]
    if extra_args:
        cmd.extend(extra_args)
    print(f"Running: {' '.join(cmd)}", flush=True)
    res = subprocess.run(cmd, cwd=str(REPO_ROOT))
    if res.returncode != 0:
        raise RuntimeError(f"polar-search-eval failed with exit code {res.returncode}")


def load_rust_results(results_path: Path) -> Tuple[Dict[str, Any], Dict[str, Dict[str, Any]]]:
    meta: Dict[str, Any] = {}
    by_qid: Dict[str, Dict[str, Any]] = {}
    with results_path.open("r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            obj = json.loads(line)
            if obj.get("_meta"):
                meta = obj
            elif "qid" in obj:
                by_qid[obj["qid"]] = obj
    return meta, by_qid


def hit_title_key(hit: Dict[str, Any]) -> str:
    return f"{fold_norm(hit.get('title', ''))}|{int(hit.get('year') or 0)}"


def strip_article(norm: str) -> str:
    for art in ("the ", "a ", "an "):
        if norm.startswith(art) and len(norm) > len(art) + 1:
            return norm[len(art):]
    return norm


def lookup_grade_and_viol(
    q: Dict[str, Any],
    hit: Dict[str, Any],
    pool_for_q: Dict[str, Dict[str, Any]],
) -> Tuple[Optional[int], bool]:
    """Return (grade or None if unjudged, violates_negation_flag)."""
    hid = str(hit.get("id") or "")
    tkey = hit_title_key(hit)
    title_only = fold_norm(hit.get("title", ""))
    noart_only = strip_article(title_only)

    # 1. Explicit forbidden check
    if hid and hid in (q.get("forbidden_ids") or []):
        return 0, True
    if tkey in (q.get("forbidden_titles") or []):
        return 0, True

    # 2. Check pooled dual-judge cache first (by id, then title|year)
    if hid and hid in pool_for_q:
        entry = pool_for_q[hid]
        return int(entry["grade"]), bool(entry.get("violates_negation", False))
    if tkey in pool_for_q:
        entry = pool_for_q[tkey]
        return int(entry["grade"]), bool(entry.get("violates_negation", False))

    # 3. Pre-judged eval_queries.jsonl qrels
    qrels = q.get("qrels") or {}
    if hid and hid in qrels:
        return int(qrels[hid]), False

    qbt = q.get("qrels_by_title") or {}
    if tkey in qbt:
        return int(qbt[tkey]), False
    # Allow ±2 year tolerance and optional leading-article stripping on title fallback
    h_year = int(hit.get("year") or 0)
    if h_year > 0 and qbt:
        for t_cand in (title_only, noart_only):
            for dy in (0, -1, 1, -2, 2):
                alt_k = f"{t_cand}|{h_year + dy}"
                if alt_k in qbt:
                    return int(qbt[alt_k]), False

    return None, False


def judge_unseen_hits(
    queries: List[Dict[str, Any]],
    results_by_qid_list: List[Dict[str, Dict[str, Any]]],
    pool_cache: Dict[str, Dict[str, Dict[str, Any]]],
    pool_cache_path: Path,
    *,
    top_n: int = 10,
    vertex_key_file: Optional[Path] = None,
    subq_key_file: Optional[Path] = None,
    judge_provider: str = "auto",
    vertex_model: str = "gemini-3.8-flash",
    max_usd: float = 3.00,
) -> Dict[str, Any]:
    """Judge any unjudged top-N hits across one or more runs in a single unified pass, with incremental caching."""
    sys.path.insert(0, str(SCRIPT_DIR))
    from build_eval_set import (
        SpendTracker,
        SUBQ_GRADE_SCHEMA,
        VERTEX_GRADE_SCHEMA,
        _read_secret_file,
        build_grade_prompt,
        call_subq_json,
        call_vertex_json,
    )

    tasks: List[Dict[str, Any]] = []
    cand_meta: Dict[Tuple[str, str], Dict[str, Any]] = {}
    for q in queries:
        qid = q["qid"]
        p_q = pool_cache.get(qid, {})
        unseen = []
        seen_ck = set()
        for results_by_qid in results_by_qid_list:
            res = results_by_qid.get(qid)
            if not res:
                continue
            for hit in (res.get("hits") or [])[:top_n]:
                g, _ = lookup_grade_and_viol(q, hit, p_q)
                if g is not None:
                    continue
                ck = str(hit.get("id") or hit_title_key(hit))
                if ck in seen_ck:
                    continue
                seen_ck.add(ck)
                c = {
                    "cand_key": ck,
                    "title": hit.get("title", ""),
                    "year": int(hit.get("year") or 0),
                    "media_type": hit.get("media_type", "movie"),
                }
                unseen.append(c)
                cand_meta[(qid, ck)] = c
        if unseen:
            tasks.append({"qid": qid, "query": q["query"], "archetype": q["archetype"], "candidates": unseen})

    if not tasks:
        print("[pool] 0 unseen top-10 hits to judge (100% cached).")
        return {"judged_pairs": 0, "est_usd": 0.0}

    use_vertex = False
    use_subq = False
    vertex_key = ""
    subq_key = ""
    if judge_provider in ("both", "vertex", "auto"):
        try:
            vertex_key = _read_secret_file(vertex_key_file, env_key="VERTEX_API_KEY", env_file_key="VERTEX_API_KEY_FILE")
            use_vertex = True
        except Exception:
            if judge_provider in ("both", "vertex"):
                raise
    if judge_provider in ("both", "subq", "auto"):
        try:
            subq_key = _read_secret_file(subq_key_file, env_key="SUBQ_API_KEY", env_file_key="SUBQ_API_KEY_FILE")
            use_subq = True
        except Exception:
            if judge_provider in ("both", "subq"):
                raise
    if not use_vertex and not use_subq:
        raise ValueError("No judge API key configured for --judge-unseen (pass --subq-key-file or set SUBQ_API_KEY_FILE)")

    active = [j for j, on in (("vertex", use_vertex), ("subq", use_subq)) if on]
    total_cands = sum(len(t["candidates"]) for t in tasks)
    print(f"[pool] Judging {total_cands} unseen top-{top_n} hits across {len(tasks)} queries via {active}...", flush=True)
    tracker = SpendTracker(max_usd=max_usd)

    chunks = [tasks[i:i + 5] for i in range(0, len(tasks), 5)]
    v_out: Dict[str, Dict[str, Dict[str, Any]]] = defaultdict(dict)
    s_out: Dict[str, Dict[str, Dict[str, Any]]] = defaultdict(dict)
    lock = threading.Lock()

    def run_judge(judge: str, concurrency: int) -> None:
        done = 0

        def worker(ch: List[Dict[str, Any]]) -> Tuple[int, Dict[str, Dict[str, Any]]]:
            prompt = build_grade_prompt(ch)
            if judge == "vertex":
                resp = call_vertex_json(vertex_key, vertex_model, prompt, VERTEX_GRADE_SCHEMA, tracker)
            else:
                resp = call_subq_json(subq_key, prompt, SUBQ_GRADE_SCHEMA, "pool_grades", tracker)
            out: Dict[str, Dict[str, Any]] = {}
            for r in resp.get("results") or []:
                qid = str(r.get("qid") or "")
                if not qid:
                    continue
                jmap = {}
                for j in r.get("judgments") or []:
                    ck = str(j.get("cand_key") or "")
                    if ck:
                        jmap[ck] = {
                            "grade": max(0, min(3, int(j.get("grade", 0)))),
                            "violates_negation": bool(j.get("violates_negation", False)),
                        }
                out[qid] = jmap
            return len(ch), out

        with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as ex:
            futs = [ex.submit(worker, ch) for ch in chunks]
            for fut in concurrent.futures.as_completed(futs):
                n_ch, res_map = fut.result()
                with lock:
                    target = v_out if judge == "vertex" else s_out
                    for qid, jmap in res_map.items():
                        target[qid].update(jmap)
                        if len(active) == 1:
                            for ck, jv in jmap.items():
                                cm = cand_meta.get((qid, ck), {})
                                viol = bool(jv["violates_negation"])
                                pool_cache.setdefault(qid, {})[ck] = {
                                    "grade": 0 if viol else jv["grade"],
                                    "grade_vertex": jv["grade"] if judge == "vertex" else None,
                                    "grade_subq": jv["grade"] if judge == "subq" else None,
                                    "violates_negation": viol,
                                    "title": cm.get("title", ""),
                                    "year": cm.get("year", 0),
                                }
                    done += n_ch
                    if done % 50 < n_ch or done == len(tasks):
                        if len(active) == 1:
                            save_pool_cache(pool_cache_path, pool_cache)
                        print(f"  [pool/{judge}] {done}/{len(tasks)} queries | est_usd=${tracker.estimated_usd():.3f}", flush=True)

    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, len(active))) as top_ex:
        futs = []
        if use_vertex:
            futs.append(top_ex.submit(run_judge, "vertex", 8))
        if use_subq:
            futs.append(top_ex.submit(run_judge, "subq", 6))
        for fut in futs:
            fut.result()

    judged = 0
    for t in tasks:
        qid = t["qid"]
        for c in t["candidates"]:
            ck = c["cand_key"]
            vj = v_out.get(qid, {}).get(ck)
            sj = s_out.get(qid, {}).get(ck)
            if vj and sj:
                gv, gs = vj["grade"], sj["grade"]
                viol = bool(vj["violates_negation"] and sj["violates_negation"])
                grade = 0 if viol else (gv + gs) // 2
            elif vj:
                gv, gs = vj["grade"], None
                viol = bool(vj["violates_negation"])
                grade = 0 if viol else gv
            elif sj:
                gv, gs = None, sj["grade"]
                viol = bool(sj["violates_negation"])
                grade = 0 if viol else gs
            else:
                continue
            pool_cache.setdefault(qid, {})[ck] = {
                "grade": grade,
                "grade_vertex": gv,
                "grade_subq": gs,
                "violates_negation": viol,
                "title": c["title"],
                "year": c["year"],
            }
            judged += 1

    save_pool_cache(pool_cache_path, pool_cache)
    return {"judged_pairs": judged, **tracker.summary()}


# ---------------------------------------------------------------------------
# Metric Computation
# ---------------------------------------------------------------------------


def dcg_at_k(grades: List[int], k: int) -> float:
    total = 0.0
    for i, g in enumerate(grades[:k], 1):
        if g > 0:
            total += ((2 ** g) - 1.0) / math.log2(i + 1.0)
    return total


def check_hard_constraint_ok(hc: Dict[str, Any], hit: Dict[str, Any]) -> Optional[bool]:
    """Return True/False if constraint can be evaluated on hit, else None."""
    if not hc:
        return None
    checked = False
    year = int(hit.get("year") or 0)
    runtime = int(hit.get("runtime") or 0)
    mtype = str(hit.get("media_type") or "").lower()
    country = str(hit.get("country") or "").upper()
    is_movie = hit.get("is_movie")

    if "year_min" in hc and year > 0:
        checked = True
        if year < int(hc["year_min"]):
            return False
    if "year_max" in hc and year > 0:
        checked = True
        if year > int(hc["year_max"]):
            return False
    if "max_runtime" in hc and runtime > 0:
        checked = True
        if runtime > int(hc["max_runtime"]):
            return False
    if "media_type" in hc and mtype:
        checked = True
        if mtype != str(hc["media_type"]).lower():
            return False
    if "is_movie" in hc and is_movie is not None:
        checked = True
        if bool(is_movie) != bool(hc["is_movie"]):
            return False
    if "country" in hc and country:
        checked = True
        if country != str(hc["country"]).upper():
            return False
    return True if checked else None


def check_intent_routing(
    expected_intent: str,
    res: Dict[str, Any],
) -> Tuple[Optional[bool], Optional[bool], Optional[bool]]:
    """Evaluate intent routing against `expected_intent`.

    Returns `(intent_ok, semantic_hijacked, false_live_suppressed)`:
      - `intent_ok`: True/False if `expected_intent` is recognized, else None.
      - `semantic_hijacked`: True/False on `expected_intent == "exact_title"`, else None.
      - `false_live_suppressed`: True/False on title intents when `should_fetch_live_text` is reported, else None.
    """
    exp = (expected_intent or "").strip().lower()
    if not exp:
        return None, None, None

    intent_str = str(res.get("intent") or "").strip().lower()
    mode_str = str(res.get("mode") or "").strip().lower()
    signals = [str(s) for s in (res.get("signals") or [])]

    is_exact = intent_str in ("exacttitle", "exact_title") or (not intent_str and mode_str == "exact")
    is_fuzzy = intent_str in ("fuzzytitle", "fuzzy_title") or (not intent_str and mode_str == "fuzzy")
    is_person = intent_str == "person"
    is_pivot = intent_str in ("pivotlike", "pivot_like")
    is_filter = intent_str in ("filterbrowse", "filter_browse")
    is_semantic = intent_str in ("semanticvibe", "semantic_vibe") or (not intent_str and mode_str == "semantic")
    has_entity_sig = any(s.startswith("entity:") for s in signals)

    semantic_hijacked: Optional[bool] = None
    false_live_suppressed: Optional[bool] = None

    if exp == "exact_title":
        semantic_hijacked = bool(is_semantic or is_filter or is_pivot or mode_str == "semantic")
        intent_ok = is_exact
        if "should_fetch_live_text" in res and res["should_fetch_live_text"] is not None:
            false_live_suppressed = not bool(res["should_fetch_live_text"])
    elif exp == "fuzzy_title":
        intent_ok = is_fuzzy or is_exact
        if "should_fetch_live_text" in res and res["should_fetch_live_text"] is not None:
            false_live_suppressed = not bool(res["should_fetch_live_text"])
    elif exp == "pivot":
        # Studio/creator pivots (e.g. "like studio ghibli but darker") intentionally resolve via Entity CSR.
        intent_ok = is_pivot or (is_semantic and has_entity_sig)
    elif exp == "entity":
        intent_ok = is_person or ((is_semantic or is_filter) and (has_entity_sig or not intent_str))
    elif exp == "filter":
        intent_ok = is_filter or (is_semantic and len(signals) > 0)
    elif exp == "semantic":
        intent_ok = (is_semantic or is_filter) and not is_exact and not is_fuzzy
    else:
        return None, None, None

    return intent_ok, semantic_hijacked, false_live_suppressed


def evaluate_run(
    queries: List[Dict[str, Any]],
    meta: Dict[str, Any],
    results_by_qid: Dict[str, Dict[str, Any]],
    pool_cache: Dict[str, Dict[str, Dict[str, Any]]],
    label: str,
    index_enrichment: Optional[Dict[str, Dict[str, Any]]] = None,
) -> Dict[str, Any]:
    index_enrichment = index_enrichment or {}
    latencies: List[float] = []
    per_arch: Dict[str, Dict[str, List[float]]] = {
        a: defaultdict(list) for a in ARCHETYPES
    }
    overall_ndcg10: List[float] = []
    overall_mrr10: List[float] = []
    overall_mrr10_any: List[float] = []
    overall_recall20: List[float] = []
    overall_judged_cov10: List[float] = []
    overall_franchise_recall5: List[float] = []

    neg_query_viols: List[float] = []
    neg_hit_viols: List[float] = []
    hijack_all_non_title: List[float] = []
    hijack_nearmiss: List[float] = []
    semantic_hijacks: List[float] = []
    intent_routing_hits: List[float] = []
    false_live_suppressions: List[float] = []
    constraint_sat_hits: List[float] = []

    worst_failures: List[Dict[str, Any]] = []
    intent_failures: List[Dict[str, Any]] = []

    for q in queries:
        qid = q["qid"]
        arch = q["archetype"]
        res = results_by_qid.get(qid)
        if res is None:
            continue

        elapsed = float(res.get("elapsed_ms") or 0.0)
        latencies.append(elapsed)
        hits = res.get("hits") or []
        pool_q = pool_cache.get(qid, {})

        # Build ideal grade list across all known positive qrels (eval_queries + pool_cache)
        all_pos_grades: Dict[str, int] = {}
        for k, g in (q.get("qrels") or {}).items():
            if g > 0:
                all_pos_grades[k] = max(all_pos_grades.get(k, 0), int(g))
        for k, g in (q.get("qrels_by_title") or {}).items():
            if g > 0:
                all_pos_grades[f"t:{k}"] = max(all_pos_grades.get(f"t:{k}", 0), int(g))
        for k, entry in pool_q.items():
            g = int(entry.get("grade") or 0)
            if g > 0:
                all_pos_grades[k] = max(all_pos_grades.get(k, 0), g)

        ideal_sorted = sorted(all_pos_grades.values(), reverse=True)
        idcg10 = dcg_at_k(ideal_sorted, 10)

        # Grade returned top-20 hits (deduplicating same ID if engine ever returned duplicates)
        hit_grades: List[int] = []
        hit_viols: List[bool] = []
        judged_in_10 = 0
        seen_ids = set()

        for rank_idx, h in enumerate(hits[:20]):
            hid = str(h.get("id") or hit_title_key(h))
            if hid in seen_ids:
                hit_grades.append(0)
                hit_viols.append(False)
                continue
            seen_ids.add(hid)

            g_opt, judge_viol = lookup_grade_and_viol(q, h, pool_q)
            if rank_idx < 10 and g_opt is not None:
                judged_in_10 += 1
            g = g_opt if g_opt is not None else 0

            # Merge any missing fields (runtime, country, genres, is_movie, tones) from index enrichment
            enr = index_enrichment.get(hid) or {}
            h_tones = h.get("tones") or enr.get("tones") or {}
            h_genres = h.get("genres") or enr.get("genres") or []

            # Check objective tone/genre negation violation
            tone_viol = False
            f_tones = q.get("forbidden_tones") or []
            if f_tones and isinstance(h_tones, dict):
                for ax in f_tones:
                    val = h_tones.get(ax)
                    if val is not None and float(val) >= NEGATION_TONE_THRESHOLD:
                        tone_viol = True
                        break
            f_genres = set(g_name.lower() for g_name in (q.get("forbidden_genres") or []))
            h_genres_l = set(g_name.lower() for g_name in h_genres)
            genre_viol = bool(f_genres and (f_genres & h_genres_l))

            is_viol = bool(judge_viol or tone_viol or genre_viol)
            if is_viol:
                g = 0
            hit_grades.append(g)
            hit_viols.append(is_viol)

        # NDCG@10
        ndcg10 = (dcg_at_k(hit_grades, 10) / idcg10) if idcg10 > 0 else 0.0

        # MRR@10 (primary: strong/ideal grade >= 2; secondary: any grade >= 1)
        mrr10 = 0.0
        for idx, g in enumerate(hit_grades[:10], 1):
            if g >= 2:
                mrr10 = 1.0 / idx
                break
        mrr10_any = 0.0
        for idx, g in enumerate(hit_grades[:10], 1):
            if g >= 1:
                mrr10_any = 1.0 / idx
                break

        # Recall@20 (over strong/ideal grade >= 2 if any exist, else grade >= 1)
        strong_total = sum(1 for g in ideal_sorted if g >= 2)
        if strong_total > 0:
            denom = min(20, strong_total)
            found = sum(1 for g in hit_grades[:20] if g >= 2)
        else:
            denom = min(20, len(ideal_sorted))
            found = sum(1 for g in hit_grades[:20] if g >= 1)
        recall20 = (found / denom) if denom > 0 else 0.0

        cov10 = judged_in_10 / max(1, min(10, len(hits)))

        overall_ndcg10.append(ndcg10)
        overall_mrr10.append(mrr10)
        overall_mrr10_any.append(mrr10_any)
        overall_recall20.append(recall20)
        overall_judged_cov10.append(cov10)

        pa = per_arch[arch]
        pa["ndcg10"].append(ndcg10)
        pa["mrr10"].append(mrr10)
        pa["recall20"].append(recall20)
        pa["elapsed_ms"].append(elapsed)
        pa["judged_cov10"].append(cov10)

        # Negation Violation Rate (evaluated strictly on compositional_negation archetype)
        is_neg_query = (arch == "compositional_negation")
        if is_neg_query:
            top10_v = hit_viols[:10]
            q_viol = 1.0 if any(top10_v) else 0.0
            h_viol = (sum(1 for v in top10_v if v) / len(top10_v)) if top10_v else 0.0
            neg_query_viols.append(q_viol)
            neg_hit_viols.append(h_viol)
            pa["neg_q_viol"].append(q_viol)
            pa["neg_h_viol"].append(h_viol)

        # Franchise Recall@5 on exact-title queries with >= 2 strong positive qrels (e.g. Dune, South Park)
        exp_intent = str(q.get("expected_intent") or "").strip().lower()
        if exp_intent == "exact_title" and strong_total >= 2:
            fr_denom = min(5, strong_total)
            fr_found = sum(1 for g in hit_grades[:5] if g >= 2)
            fr_rec5 = fr_found / fr_denom
            overall_franchise_recall5.append(fr_rec5)
            pa["franchise_recall5"].append(fr_rec5)

        # Intent Routing Accuracy, Semantic Hijack Rate, and False Live-Suppression Rate
        intent_ok, sem_hijack, live_suppressed = check_intent_routing(exp_intent, res)
        if intent_ok is not None:
            intent_routing_hits.append(1.0 if intent_ok else 0.0)
            pa["intent_routing_acc"].append(1.0 if intent_ok else 0.0)
        if sem_hijack is not None:
            semantic_hijacks.append(1.0 if sem_hijack else 0.0)
            pa["semantic_hijack"].append(1.0 if sem_hijack else 0.0)
        if live_suppressed is not None:
            false_live_suppressions.append(1.0 if live_suppressed else 0.0)
            pa["false_live_suppression"].append(1.0 if live_suppressed else 0.0)
        if (intent_ok is False) or (sem_hijack is True) or (live_suppressed is True):
            intent_failures.append({
                "qid": qid,
                "archetype": arch,
                "query": q["query"],
                "expected_intent": exp_intent,
                "actual_intent": res.get("intent") or res.get("mode"),
                "should_fetch_live_text": res.get("should_fetch_live_text"),
                "signals": res.get("signals") or [],
                "top3": [f"{h.get('title')} ({h.get('year')})" for h in hits[:3]],
            })

        # Title Hijack Rate (only evaluated on expect_non_title=True queries)
        if q.get("expect_non_title"):
            intent_str = str(res.get("intent") or "").lower()
            mode_str = str(res.get("mode") or "").lower()
            gate_hijack = (
                intent_str in ("exacttitle", "fuzzytitle", "exact_title", "fuzzy_title")
                or mode_str in ("exact", "fuzzy")
            )
            rank1_bad_exact = bool(hits and hits[0].get("exact_title") and hit_grades and hit_grades[0] == 0)
            hijacked = 1.0 if (gate_hijack or rank1_bad_exact) else 0.0
            hijack_all_non_title.append(hijacked)
            pa["title_hijack"].append(hijacked)
            if arch == "typos_nearmiss":
                hijack_nearmiss.append(hijacked)

        # Hard constraint satisfaction (multi_constraint)
        hc = q.get("hard_constraints") or {}
        if hc and hits:
            for h in hits[:10]:
                enr = index_enrichment.get(str(h.get("id") or "")) or {}
                merged_h = {**enr, **{k: v for k, v in h.items() if v not in (None, "", 0)}}
                ok = check_hard_constraint_ok(hc, merged_h)
                if ok is not None:
                    constraint_sat_hits.append(1.0 if ok else 0.0)

        # Track worst examples for diagnostic visibility
        if ndcg10 < 0.15:
            worst_failures.append({
                "qid": qid,
                "archetype": arch,
                "query": q["query"],
                "intent": res.get("intent") or res.get("mode"),
                "ndcg10": round(ndcg10, 3),
                "top3": [f"{h.get('title')} ({h.get('year')})" for h in hits[:3]],
            })

    def mean(xs: List[float]) -> float:
        return sum(xs) / len(xs) if xs else 0.0

    arch_summary: Dict[str, Dict[str, Any]] = {}
    for a in ARCHETYPES:
        pa = per_arch[a]
        entry: Dict[str, Any] = {
            "n": len(pa["ndcg10"]),
            "ndcg10": round(mean(pa["ndcg10"]), 4),
            "mrr10": round(mean(pa["mrr10"]), 4),
            "recall20": round(mean(pa["recall20"]), 4),
            "judged_cov10": round(mean(pa["judged_cov10"]), 4),
            "p50_ms": round(percentile(pa["elapsed_ms"], 50), 3),
            "p95_ms": round(percentile(pa["elapsed_ms"], 95), 3),
        }
        if pa["neg_q_viol"]:
            entry["neg_query_viol_rate"] = round(mean(pa["neg_q_viol"]), 4)
            entry["neg_hit_viol_rate"] = round(mean(pa["neg_h_viol"]), 4)
        if pa["title_hijack"]:
            entry["title_hijack_rate"] = round(mean(pa["title_hijack"]), 4)
        if pa["semantic_hijack"]:
            entry["semantic_hijack_rate"] = round(mean(pa["semantic_hijack"]), 4)
        if pa["intent_routing_acc"]:
            entry["intent_routing_acc"] = round(mean(pa["intent_routing_acc"]), 4)
        if pa["false_live_suppression"]:
            entry["false_live_suppression_rate"] = round(mean(pa["false_live_suppression"]), 4)
        if pa["franchise_recall5"]:
            entry["franchise_recall5"] = round(mean(pa["franchise_recall5"]), 4)
        arch_summary[a] = entry

    return {
        "label": label,
        "index_meta": {
            "version": meta.get("version"),
            "encoder_kind": meta.get("encoder_kind"),
            "n_docs": meta.get("n_docs"),
            "index_mb": round(float(meta.get("index_bytes") or 0) / (1024 * 1024), 2),
            "load_ms": round(float(meta.get("load_ms") or 0.0), 2),
            "rss_mb": round(float(meta.get("rss_mb") or 0.0), 2),
        },
        "overall": {
            "n_queries": len(overall_ndcg10),
            "ndcg10": round(mean(overall_ndcg10), 4),
            "mrr10": round(mean(overall_mrr10), 4),
            "mrr10_rel1": round(mean(overall_mrr10_any), 4),
            "recall20": round(mean(overall_recall20), 4),
            "franchise_recall5": round(mean(overall_franchise_recall5), 4) if overall_franchise_recall5 else None,
            "judged_cov10": round(mean(overall_judged_cov10), 4),
            "neg_query_viol_rate": round(mean(neg_query_viols), 4),
            "neg_hit_viol_rate": round(mean(neg_hit_viols), 4),
            "title_hijack_rate": round(mean(hijack_all_non_title), 4),
            "nearmiss_hijack_rate": round(mean(hijack_nearmiss), 4),
            "semantic_hijack_rate": round(mean(semantic_hijacks), 4) if semantic_hijacks else None,
            "intent_routing_acc": round(mean(intent_routing_hits), 4) if intent_routing_hits else None,
            "false_live_suppression_rate": round(mean(false_live_suppressions), 4) if false_live_suppressions else None,
            "constraint_sat_rate": round(mean(constraint_sat_hits), 4) if constraint_sat_hits else None,
            "latency_p50_ms": round(percentile(latencies, 50), 3),
            "latency_p95_ms": round(percentile(latencies, 95), 3),
            "latency_p99_ms": round(percentile(latencies, 99), 3),
            "latency_mean_ms": round(mean(latencies), 3),
        },
        "by_archetype": arch_summary,
        "sample_failures": worst_failures[:25],
        "intent_failures": intent_failures[:25],
    }


def print_report(rep: Dict[str, Any]) -> None:
    im = rep["index_meta"]
    ov = rep["overall"]
    print(f"\n================ SMART SEARCH EVAL: {rep['label']} ================")
    print(
        f"Index: v{im['version']} (enc={im['encoder_kind']}) | Docs: {im['n_docs']} | "
        f"Size: {im['index_mb']:.2f} MB | Load: {im['load_ms']:.1f} ms | Steady RAM: {im['rss_mb']:.2f} MB"
    )
    fr_str = f" | FranchiseRec@5={ov['franchise_recall5']:.4f}" if ov.get("franchise_recall5") is not None else ""
    print(
        f"OVERALL ({ov['n_queries']}q): "
        f"NDCG@10={ov['ndcg10']:.4f} | MRR@10={ov['mrr10']:.4f} | Recall@20={ov['recall20']:.4f}"
        f"{fr_str} | JudgedCov@10={ov['judged_cov10']:.1%}"
    )
    print(
        f"SAFETY / GATES: "
        f"NegViol(Q)={ov['neg_query_viol_rate']:.1%} | NegViol(Hit@10)={ov['neg_hit_viol_rate']:.1%} | "
        f"TitleHijack(All)={ov['title_hijack_rate']:.1%} | TitleHijack(NearMiss)={ov['nearmiss_hijack_rate']:.1%}"
    )
    intent_parts = []
    if ov.get("semantic_hijack_rate") is not None:
        intent_parts.append(f"SemanticHijack={ov['semantic_hijack_rate']:.1%}")
    if ov.get("intent_routing_acc") is not None:
        intent_parts.append(f"IntentAcc={ov['intent_routing_acc']:.1%}")
    if ov.get("false_live_suppression_rate") is not None:
        intent_parts.append(f"FalseLiveSuppress={ov['false_live_suppression_rate']:.1%}")
    if intent_parts:
        print(f"INTENT ROUTING: {' | '.join(intent_parts)}")
    if ov.get("constraint_sat_rate") is not None:
        print(f"CONSTRAINTS:    HardConstraintSat@10={ov['constraint_sat_rate']:.1%}")
    print(
        f"LATENCY (ms):   p50={ov['latency_p50_ms']:.2f} | p95={ov['latency_p95_ms']:.2f} | "
        f"p99={ov['latency_p99_ms']:.2f} | mean={ov['latency_mean_ms']:.2f}"
    )
    print("\nPer-Archetype Breakdown:")
    print(f"{'Archetype':<24} {'N':>3} {'NDCG@10':>8} {'MRR@10':>8} {'Rec@20':>8} {'Cov@10':>7} {'p50ms':>7} {'p95ms':>7} {'Extra'}")
    print("-" * 98)
    for a in ARCHETYPES:
        d = rep["by_archetype"][a]
        extra = []
        if "neg_query_viol_rate" in d:
            extra.append(f"NegQ={d['neg_query_viol_rate']:.0%},NegH={d['neg_hit_viol_rate']:.0%}")
        if "title_hijack_rate" in d and d["title_hijack_rate"] > 0:
            extra.append(f"Hijack={d['title_hijack_rate']:.0%}")
        if "semantic_hijack_rate" in d and d["semantic_hijack_rate"] > 0:
            extra.append(f"SemHijack={d['semantic_hijack_rate']:.0%}")
        if "false_live_suppression_rate" in d and d["false_live_suppression_rate"] > 0:
            extra.append(f"LiveSup={d['false_live_suppression_rate']:.0%}")
        if "franchise_recall5" in d:
            extra.append(f"FrRec5={d['franchise_recall5']:.2f}")
        if "intent_routing_acc" in d:
            extra.append(f"IntAcc={d['intent_routing_acc']:.0%}")
        print(
            f"{a:<24} {d['n']:>3} {d['ndcg10']:>8.4f} {d['mrr10']:>8.4f} {d['recall20']:>8.4f} "
            f"{d['judged_cov10']:>6.1%} {d['p50_ms']:>7.2f} {d['p95_ms']:>7.2f} {' '.join(extra)}"
        )


def print_comparison(base: Dict[str, Any], cand: Dict[str, Any]) -> None:
    bo, co = base["overall"], cand["overall"]
    bi, ci = base["index_meta"], cand["index_meta"]
    print(f"\n================ COMPARISON: {base['label']} -> {cand['label']} ================")
    print(f"| Metric | {base['label']} | {cand['label']} | Delta |")
    print("|---|---:|---:|---:|")
    rows = [
        ("NDCG@10", bo["ndcg10"], co["ndcg10"], False, "{:.4f}"),
        ("MRR@10", bo["mrr10"], co["mrr10"], False, "{:.4f}"),
        ("Recall@20", bo["recall20"], co["recall20"], False, "{:.4f}"),
        ("Franchise Recall@5", bo.get("franchise_recall5"), co.get("franchise_recall5"), False, "{:.4f}"),
        ("Intent Routing Acc", bo.get("intent_routing_acc"), co.get("intent_routing_acc"), False, "{:.1%}"),
        ("Semantic Hijack (Titles)", bo.get("semantic_hijack_rate"), co.get("semantic_hijack_rate"), True, "{:.1%}"),
        ("False Live Suppression", bo.get("false_live_suppression_rate"), co.get("false_live_suppression_rate"), True, "{:.1%}"),
        ("Negation Viol (Query)", bo["neg_query_viol_rate"], co["neg_query_viol_rate"], True, "{:.1%}"),
        ("Negation Viol (Hit@10)", bo["neg_hit_viol_rate"], co["neg_hit_viol_rate"], True, "{:.1%}"),
        ("Title Hijack (Non-Title)", bo["title_hijack_rate"], co["title_hijack_rate"], True, "{:.1%}"),
        ("Title Hijack (Near-Miss)", bo["nearmiss_hijack_rate"], co["nearmiss_hijack_rate"], True, "{:.1%}"),
        ("p50 Latency (ms)", bo["latency_p50_ms"], co["latency_p50_ms"], True, "{:.2f}"),
        ("p95 Latency (ms)", bo["latency_p95_ms"], co["latency_p95_ms"], True, "{:.2f}"),
        ("Cold Load (ms)", bi["load_ms"], ci["load_ms"], True, "{:.1f}"),
        ("Steady RAM (MB)", bi["rss_mb"], ci["rss_mb"], True, "{:.2f}"),
        ("Index Size (MB)", bi["index_mb"], ci["index_mb"], True, "{:.2f}"),
    ]
    for name, bval, cval, _lower_better, fmt in rows:
        if bval is None or cval is None:
            continue
        delta = cval - bval
        sign = "+" if delta >= 0 else ""
        print(f"| {name} | {fmt.format(bval)} | {fmt.format(cval)} | {sign}{fmt.format(delta)} |")

    print("\nPer-Archetype NDCG@10 Delta:")
    print(f"| Archetype | {base['label']} | {cand['label']} | Delta |")
    print("|---|---:|---:|---:|")
    for a in ARCHETYPES:
        bn = base["by_archetype"][a]["ndcg10"]
        cn = cand["by_archetype"][a]["ndcg10"]
        d = cn - bn
        sign = "+" if d >= 0 else ""
        print(f"| {a} | {bn:.4f} | {cn:.4f} | {sign}{d:.4f} |")


def main() -> None:
    ap = argparse.ArgumentParser(description="Evaluate Polarity Smart Search v1/v2 via compiled Rust polar-search-eval")
    ap.add_argument("--index", type=Path, help="Path to polar-search-v1.bin or polar-search-v2.bin")
    ap.add_argument("--results", type=Path, help="Existing eval_results.jsonl (skips running Rust binary)")
    ap.add_argument("--queries", type=Path, default=DEFAULT_QUERIES, help="Path to eval_queries.jsonl")
    ap.add_argument("--bin", type=Path, default=None, help="Path to compiled polar-search-eval binary")
    ap.add_argument("--build", action="store_true", help="Force `cargo build --release -p polar-index --bin polar-search-eval`")
    ap.add_argument("--top-k", type=int, default=20)
    ap.add_argument("--label", default="run")
    ap.add_argument("--out-results", type=Path, default=None, help="Where to write raw Rust eval_results.jsonl")
    ap.add_argument("--save-report", type=Path, default=None, help="Where to save JSON evaluation report")
    ap.add_argument("--pool-cache", type=Path, default=DEFAULT_POOL_CACHE, help="Shared dual-judge pool cache JSON")
    ap.add_argument("--judge-unseen", action="store_true", help="Judge unseen top-N hits via configured judge(s)")
    ap.add_argument("--judge-pool-results", nargs="*", type=Path, default=[], help="Extra eval_results.jsonl files to pool together in one pass")
    ap.add_argument("--judge-top-n", type=int, default=10, help="Top-N cutoff for --judge-unseen pooling")
    ap.add_argument("--judge-provider", choices=["auto", "both", "subq", "vertex"], default="auto")
    ap.add_argument("--vertex-key-file", type=Path, default=None, help="Path to Vertex key file (or set VERTEX_API_KEY / VERTEX_API_KEY_FILE)")
    ap.add_argument("--subq-key-file", type=Path, default=None, help="Path to SubQ key file (or set SUBQ_API_KEY / SUBQ_API_KEY_FILE)")
    ap.add_argument("--judge-max-usd", type=float, default=2.50)
    ap.add_argument("--compare", nargs=2, type=Path, metavar=("BASE_JSON", "CAND_JSON"), help="Compare two saved reports")
    args = ap.parse_args()

    if args.compare:
        b = json.loads(args.compare[0].read_text(encoding="utf-8"))
        c = json.loads(args.compare[1].read_text(encoding="utf-8"))
        print_comparison(b, c)
        return

    if not args.results and not args.index:
        ap.error("Provide either --index <path> or --results <eval_results.jsonl> (or --compare)")

    queries = load_queries(args.queries)

    results_path = args.results
    if not results_path:
        eval_bin = find_or_build_eval_bin(args.bin, args.build)
        results_path = args.out_results or (Path(tempfile.gettempdir()) / f"polar_eval_{args.label}.jsonl")
        run_rust_eval(eval_bin, args.index, args.queries, results_path, top_k=args.top_k)

    meta, results_by_qid = load_rust_results(results_path)
    pool_cache = load_pool_cache(args.pool_cache)

    if args.judge_unseen:
        pool_runs = [results_by_qid]
        for extra_p in (args.judge_pool_results or []):
            _, extra_res = load_rust_results(extra_p)
            pool_runs.append(extra_res)
        pool_stats = judge_unseen_hits(
            queries,
            pool_runs,
            pool_cache,
            args.pool_cache,
            top_n=args.judge_top_n,
            vertex_key_file=args.vertex_key_file,
            subq_key_file=args.subq_key_file,
            judge_provider=args.judge_provider,
            max_usd=args.judge_max_usd,
        )
        print(f"[pool] stats: {json.dumps(pool_stats)}")

    index_enrichment = load_index_enrichment(args.index) if args.index else {}
    report = evaluate_run(queries, meta, results_by_qid, pool_cache, label=args.label, index_enrichment=index_enrichment)
    print_report(report)

    if args.save_report:
        args.save_report.parent.mkdir(parents=True, exist_ok=True)
        args.save_report.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
        print(f"\nSaved report -> {args.save_report}")


if __name__ == "__main__":
    main()
