#!/usr/bin/env python3
"""
Smart Search v2 — Step 1: License-clean ~40,000-title catalog builder.

Sources (100% CC0 / open cross-IDs, ZERO TMDB / IMDb TSV / Wikipedia prose):
  - Wikidata (CC0) via QLever SPARQL (split recency-stratified base + 4 fast facet passes)
  - Wikimedia REST Pageviews top-articles API (CC0) for recency/viral popularity signal
  - Fribb/anime-lists (open cross-ID table: anilist_id <-> imdb_id <-> tmdb_id)

Usage:
  python3 fetch_catalog.py --target 40000 \
      --out work/catalog_v2.jsonl --pilot-out work/catalog_pilot500.jsonl
"""

from __future__ import annotations

import argparse
import concurrent.futures
import datetime as dt
import gzip
import json
import os
import re
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import zlib
from pathlib import Path
from typing import Dict, Iterable, List, Optional, Set, Tuple

QLEVER_URL = "https://qlever.dev/api/wikidata"
WDQS_URL = "https://query.wikidata.org/sparql"
FRIBB_URL = "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json"
WIKIMEDIA_TOP_URL = "https://wikimedia.org/api/rest_v1/metrics/pageviews/top/en.wikipedia/all-access/{year:04d}/{month:02d}/all-days"
USER_AGENT = "PolaritySmartSearchBuilder/0.2 (OSS; Wikidata CC0)"

# Classes to exclude from TV series / movies (news programs, talk shows, game shows, sports events)
EXCLUDED_GENRE_QIDS = ["Q1358344", "Q15632919", "Q622812", "Q21191270", "Q846662"]
EXCLUDED_CLASS_QIDS = ["Q622812", "Q15632919", "Q846662", "Q13406554", "Q21191270", "Q15416_NONE"]

# Negative / joke awards to exclude from acclaim & award tags
NEGATIVE_AWARD_QIDS = {"Q189223", "Q182480", "Q512714"}  # Golden Raspberry Award & related
NEGATIVE_AWARD_SUBSTR = ("raspberry", "razzie", "worst ", "stinker", "bad sex")

# Canonical prestigious award mappings (substring on lowercased Wikidata award label -> canonical tag)
PRESTIGIOUS_AWARD_RULES: List[Tuple[str, str]] = [
    ("academy award", "Oscar"),
    ("oscar", "Oscar"),
    ("palme d'or", "Palme d'Or"),
    ("palme d’or", "Palme d'Or"),
    ("golden lion", "Golden Lion"),
    ("golden bear", "Golden Bear"),
    ("cannes", "Cannes"),
    ("emmy", "Emmy"),
    ("bafta", "BAFTA"),
    ("british academy", "BAFTA"),
    ("golden globe", "Golden Globe"),
    ("sundance", "Sundance"),
    ("peabody", "Peabody"),
    ("césar", "César"),
    ("cesar award", "César"),
    ("annie award", "Annie Award"),
    ("saturn award", "Saturn Award"),
    ("hugo award", "Hugo Award"),
    ("nebula award", "Nebula Award"),
    ("critics' choice", "Critics Choice"),
    ("critics choice", "Critics Choice"),
    ("independent spirit", "Independent Spirit"),
    ("national board of review", "National Board of Review"),
    ("venice film festival", "Venice"),
    ("berlin international film festival", "Berlinale"),
    ("anime of the year", "Anime of the Year"),
    ("tokyo anime award", "Tokyo Anime Award"),
    ("japan academy", "Japan Academy Prize"),
    ("blue dragon film", "Blue Dragon"),
    ("baeksang", "Baeksang"),
    ("goya award", "Goya"),
]

# Content rating label -> unified cert_bucket
# 0=Unknown, 1=G/TV-Y/TV-G/All, 2=PG/TV-PG, 3=PG-13/TV-14, 4=R/TV-MA, 5=NC-17
CERT_RULES: List[Tuple[str, int]] = [
    ("nc-17", 5),
    ("x rating", 5),
    ("fsk 18", 4),
    ("bbfc 18", 4),
    ("tv-ma", 4),
    ("rated r", 4),
    ("r-rated", 4),
    ("fsk 16", 4),
    ("bbfc 15", 4),
    ("pg-13", 3),
    ("tv-14", 3),
    ("12a", 3),
    ("fsk 12", 3),
    ("bbfc 12", 3),
    ("tv-pg", 2),
    ("pg", 2),
    ("fsk 6", 2),
    ("tv-y7", 2),
    ("tv-g", 1),
    ("tv-y", 1),
    ("fsk 0", 1),
    ("bbfc u", 1),
    ("general audiences", 1),
]

# Exact Wikidata QIDs for MPA / TV Parental ratings where label is single letter ("G", "R", "PG")
CERT_QID_MAP: Dict[str, int] = {
    "Q18665334": 1,  # MPA G
    "Q18665339": 2,  # MPA PG
    "Q18665344": 3,  # MPA PG-13
    "Q18665347": 4,  # MPA R
    "Q18665349": 5,  # MPA NC-17
    "Q16640958": 1,  # TV-Y
    "Q16640961": 2,  # TV-Y7
    "Q16640964": 1,  # TV-G
    "Q16640967": 2,  # TV-PG
    "Q16640971": 3,  # TV-14
    "Q16640974": 4,  # TV-MA
    "Q20644795": 1,  # FSK 0
    "Q20644796": 2,  # FSK 6
    "Q20644797": 3,  # FSK 12
    "Q20644798": 4,  # FSK 16
    "Q20644799": 4,  # FSK 18
}


def http_json(url: str, data: Optional[bytes] = None, timeout: int = 90) -> dict | list:
    headers = {
        "Accept": "application/sparql-results+json, application/json",
        "Accept-Encoding": "gzip",
        "User-Agent": USER_AGENT,
    }
    if data is not None:
        headers["Content-Type"] = "application/x-www-form-urlencoded"
    req = urllib.request.Request(url, data=data, headers=headers, method="POST" if data is not None else "GET")
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        raw = resp.read()
        if "gzip" in (resp.headers.get("Content-Encoding") or "").lower():
            raw = gzip.decompress(raw)
        return json.loads(raw.decode("utf-8"))


def _unescape_tsv_cell(cell: str) -> Optional[str]:
    if not cell:
        return None
    if cell.startswith("<") and cell.endswith(">"):
        return cell[1:-1]
    if cell.startswith('"'):
        # Literal: "foo"@en or "123"^^<xsd:integer> or "bar"
        # Find closing unescaped quote
        i = 1
        out_chars = []
        n = len(cell)
        while i < n:
            ch = cell[i]
            if ch == "\\" and i + 1 < n:
                nxt = cell[i + 1]
                if nxt == "t":
                    out_chars.append("\t")
                elif nxt == "n":
                    out_chars.append("\n")
                elif nxt == "r":
                    out_chars.append("\r")
                else:
                    out_chars.append(nxt)
                i += 2
            elif ch == '"':
                break
            else:
                out_chars.append(ch)
                i += 1
        return "".join(out_chars)
    return cell


_QLEVER_LOCK = threading.Lock()
_QLEVER_LAST_TS = 0.0


def sparql_curl_tsv(sparql: str, endpoint: str = WDQS_URL, retries: int = 5, timeout: int = 45) -> List[dict]:
    """Execute SPARQL via IPv4 curl --compressed (TSV) — avoids Windows IPv6 SSL hangs & chunked stalls."""
    global _QLEVER_LAST_TS
    for attempt in range(retries):
        with _QLEVER_LOCK:
            now = time.monotonic()
            wait_gap = 0.5 - (now - _QLEVER_LAST_TS)
            if wait_gap > 0:
                time.sleep(wait_gap)
            _QLEVER_LAST_TS = time.monotonic()
        try:
            proc = subprocess.run(
                [
                    "curl.exe", "-4", "-sS", "--compressed", "--max-time", str(timeout),
                    "-H", "Accept: text/tab-separated-values",
                    "-H", f"User-Agent: {USER_AGENT}",
                    "--data-urlencode", f"query={sparql}",
                    endpoint,
                ],
                capture_output=True, text=True, encoding="utf-8", errors="replace",
            )
            lines = proc.stdout.splitlines()
            if proc.returncode == 0 and lines and lines[0].startswith("?"):
                cols = [c.lstrip("?") for c in lines[0].split("\t")]
                out: List[dict] = []
                for line in lines[1:]:
                    if not line:
                        continue
                    parts = line.split("\t")
                    row = {}
                    for k, v in zip(cols, parts):
                        uv = _unescape_tsv_cell(v)
                        if uv is not None:
                            row[k] = {"value": uv}
                    out.append(row)
                return out
            err_msg = (proc.stderr or proc.stdout[:180]).strip()
            raise RuntimeError(f"curl rc={proc.returncode}: {err_msg[:180]}")
        except Exception as exc:
            if attempt == retries - 1:
                raise
            wait = min(30, 2 * (2 ** attempt))
            print(f"  [retry {attempt+1}/{retries}] SPARQL error: {exc} (waiting {wait}s)", file=sys.stderr, flush=True)
            time.sleep(wait)
    return []


def load_v1_cc0_seed() -> Dict[str, dict]:
    """Seed from existing local CC0 Wikidata polar-search-v1.bin if present (21,467 verified titles)."""
    from common_v2 import CANONICAL_GENRES
    candidates = [
        Path(os.environ.get("LOCALAPPDATA", "")) / "app.getpolar.desktop" / "polar-search-v1.bin",
        Path(__file__).parent / "polar-search-v1.bin",
    ]
    for p in candidates:
        if not p.is_file():
            continue
        raw = p.read_bytes()
        hs = struct.calcsize("<4sIIHHIIIII")
        magic, ver, n, dim, nt, m_len, v_len, t_len, b_len, voc_len = struct.unpack("<4sIIHHIIIII", raw[:hs])
        if magic != b"PSRC" or ver != 1:
            continue
        meta = json.loads(zlib.decompress(raw[hs:hs + m_len]).decode("utf-8"))
        out: Dict[str, dict] = {}
        for m in meta:
            gmask = int(m.get("gmask") or 0)
            gs = [CANONICAL_GENRES[i] for i in range(18) if gmask & (1 << i)]
            yr = int(m.get("year") or 0) or None
            if m["id"] == "tt1520211" and yr == 2003:
                yr = 2010
            if yr and yr > 2026:
                continue  # skip unmade 2027+ vaporware
            out[m["id"]] = {
                "id": m["id"],
                "qid": "",
                "tmdb_id": m.get("tmdb"),
                "anilist_id": m.get("anilist"),
                "title": m["title"],
                "type": m["type"],
                "year": yr,
                "runtime": int(m.get("runtime") or 0) or None,
                "description": "",
                "enwiki": "",
                "wikidata_genres": gs,
                "sitelinks": max(1, int(round(float(m.get("notability") or 0.3) * 110))),
                "recent_views": 0,
                "recent_bucket": (yr or 0) >= 2018,
                "acclaim": float(m.get("acclaim") or 0.55),
                "notability": float(m.get("notability") or 0.5),
                "cast": [], "directors": [], "creators": [], "writers": [], "composers": [],
                "studios": [], "networks": [], "franchises": [], "franchise_qids": [],
                "sequel_qids": [], "based_on": [], "alt_titles": [], "orig_lang": "",
                "countries": [m["country"]] if m.get("country") else [],
                "country": m.get("country") or "",
                "cert_bucket": 0, "locations": [], "periods": [], "subjects": [],
                "awards": 0, "award_tags": [],
            }
        print(f"Loaded {len(out):,} CC0 Wikidata seed titles from {p}.", flush=True)
        return out
    return {}


def fetch_wdqs_slice(kind: str, sparql: str, label: str, year_hint: Optional[int] = None) -> List[dict]:
    t0 = time.perf_counter()
    try:
        rows = sparql_curl_tsv(sparql, endpoint=WDQS_URL, retries=4, timeout=45)
    except Exception as exc:
        print(f"  [wdqs:{label}] skipped after error: {exc}", file=sys.stderr, flush=True)
        return []
    out = []
    seen = set()
    for b in rows:
        imdb = _val(b, "imdb")
        title = _val(b, "label")
        qid = _qid(_val(b, "item"))
        if not imdb or not imdb.startswith("tt") or not title or imdb in seen:
            continue
        seen.add(imdb)
        yr = _int_val(b, "yr") or year_hint
        if yr is not None and (yr < 1900 or yr > 2026):
            yr = None
        rt = _int_val(b, "rt")
        if rt is not None and (rt <= 0 or rt > 600):
            rt = None
        tmdb_raw = _val(b, "tmdb")
        tmdb_id = int(tmdb_raw) if (tmdb_raw and tmdb_raw.isdigit()) else None
        cc = (_val(b, "cc") or "").upper()[:2]
        out.append({
            "id": imdb,
            "qid": qid or "",
            "tmdb_id": tmdb_id,
            "anilist_id": None,
            "title": title.strip(),
            "type": kind,
            "year": yr,
            "runtime": rt,
            "description": "",
            "enwiki": "",
            "wikidata_genres": [],
            "sitelinks": _int_val(b, "sitelinks") or 1,
            "recent_views": 0,
            "recent_bucket": (yr or 0) >= 2018,
            "cast": [], "directors": [], "creators": [], "writers": [], "composers": [],
            "studios": [], "networks": [], "franchises": [], "franchise_qids": [],
            "sequel_qids": [], "based_on": [], "alt_titles": [], "orig_lang": "",
            "countries": [cc] if cc else [], "country": cc, "cert_bucket": 0,
            "locations": [], "periods": [], "subjects": [], "awards": 0, "award_tags": [],
        })
    print(f"  [wdqs:{label}] fetched {len(out):,} unique titles in {time.perf_counter()-t0:.1f}s", flush=True)
    return out


def fetch_wdqs_supplement(catalog: Dict[str, dict], apply_fribb, target: int = 40000):
    """Fast year- & sitelink-sliced official Wikidata WDQS queries (100% CC0) to reach ~40k titles."""
    print(f"\n=== Expanding CC0 catalog via official Wikidata WDQS (start={len(catalog):,}, target={target:,}) ===", flush=True)
    slices: List[Tuple[str, str, str, Optional[int]]] = []

    # Keep queries lean (no 2-hop P495/P297 or FILTER NOT EXISTS) so every WDQS slice returns in 5-15s!
    # 0. Flagship animated TV series first (Q581714 + Q117467246, ordered by sitelinks desc) so iconic
    #    shows like South Park, The Simpsons, Family Guy, Rick and Morty, Futurama, BoJack Horseman,
    #    Adventure Time, Gravity Falls, and SpongeBob are NEVER dropped by the target cap!
    for cls_q, tag in [("Q117467246", "anim_tv_series_top"), ("Q581714", "anim_series_top")]:
        slices.append((
            "series", tag,
            f"""
SELECT ?item ?imdb ?sitelinks ?label ?tmdb WHERE {{
  ?item wdt:P31 wd:{cls_q} ; wdt:P345 ?imdb ; wikibase:sitelinks ?sitelinks .
  FILTER(?sitelinks >= 10)
  ?item rdfs:label ?label . FILTER(LANG(?label) = "en")
  OPTIONAL {{ ?item wdt:P4983 ?tmdb . }}
}} ORDER BY DESC(?sitelinks) LIMIT 2500""", None,
        ))

    # 1. Recent 2019-2026 Movies
    for y in range(2026, 2018, -1):
        slices.append((
            "movie", f"movie_{y}",
            f"""
SELECT ?item ?imdb ?sitelinks ?label ?tmdb WHERE {{
  ?item wdt:P31 wd:Q11424 ; wdt:P345 ?imdb ; wdt:P577 ?d ; wikibase:sitelinks ?sitelinks .
  FILTER(?d >= "{y}-01-01T00:00:00Z"^^xsd:dateTime && ?d <= "{y}-12-31T23:59:59Z"^^xsd:dateTime)
  FILTER(?sitelinks >= 2)
  ?item rdfs:label ?label . FILTER(LANG(?label) = "en")
  OPTIONAL {{ ?item wdt:P4947 ?tmdb . }}
}} LIMIT 2500""", y,
        ))

    # 2. Recent 2018-2026 TV Series (P580 start time)
    for y in range(2026, 2017, -1):
        slices.append((
            "series", f"series_{y}",
            f"""
SELECT ?item ?imdb ?sitelinks ?label ?tmdb WHERE {{
  ?item wdt:P31 wd:Q5398426 ; wdt:P345 ?imdb ; wdt:P580 ?d ; wikibase:sitelinks ?sitelinks .
  FILTER(?d >= "{y}-01-01T00:00:00Z"^^xsd:dateTime && ?d <= "{y}-12-31T23:59:59Z"^^xsd:dateTime)
  FILTER(?sitelinks >= 1)
  ?item rdfs:label ?label . FILTER(LANG(?label) = "en")
  OPTIONAL {{ ?item wdt:P4983 ?tmdb . }}
}} LIMIT 1500""", y,
        ))

    # 3. Anime TV + Anime Films (all years, min_sitelinks=1)
    for cls_q, tag in [("Q63952888", "anime_tv"), ("Q20650540", "anime_film")]:
        slices.append((
            "anime", tag,
            f"""
SELECT ?item ?imdb ?sitelinks ?label ?tmdb WHERE {{
  ?item wdt:P31 wd:{cls_q} ; wdt:P345 ?imdb ; wikibase:sitelinks ?sitelinks .
  FILTER(?sitelinks >= 1)
  ?item rdfs:label ?label . FILTER(LANG(?label) = "en")
  OPTIONAL {{ ?item wdt:P4983 ?tmdb . }}
}} LIMIT 4500""", None,
        ))

    # 4. Mid-tier all-time TV series, miniseries, animated series, documentaries & films to hit 40k
    for cls_q, kind, tag, sl_min, sl_max, lim in [
        ("Q1259759", "series", "miniseries", 2, 999, 2500),
        ("Q117467246", "series", "anim_tv_series_mid", 2, 9, 2500),
        ("Q581714", "series", "anim_series", 2, 9, 2500),
        ("Q93204", "movie", "doc_films", 2, 999, 3000),
        ("Q202866", "movie", "anim_films", 2, 999, 3000),
        ("Q5398426", "series", "series_sl3_7", 3, 7, 5000),
        ("Q11424", "movie", "movies_sl4_6", 4, 6, 8000),
        ("Q11424", "movie", "movies_sl3", 3, 3, 8000),
    ]:
        tm_p = "P4947" if kind == "movie" else "P4983"
        slices.append((
            kind, tag,
            f"""
SELECT ?item ?imdb ?sitelinks ?label ?tmdb WHERE {{
  ?item wdt:P31 wd:{cls_q} ; wdt:P345 ?imdb ; wikibase:sitelinks ?sitelinks .
  FILTER(?sitelinks >= {sl_min} && ?sitelinks <= {sl_max})
  ?item rdfs:label ?label . FILTER(LANG(?label) = "en")
  OPTIONAL {{ ?item wdt:{tm_p} ?tmdb . }}
}} LIMIT {lim}""", None,
        ))

    # Filter obvious news/talk show titles client-side (zero SPARQL overhead!)
    skip_title_re = re.compile(r"\b(nightly news|world news|evening news|news at|late show with|tonight show|good morning america|meet the press|sports center)\b", re.I)

    for kind, tag, sparql, y_hint in slices:
        if len(catalog) >= target + 2500:
            break
        rows = fetch_wdqs_slice(kind, sparql, tag, year_hint=y_hint)
        added = 0
        for it in rows:
            if kind == "series" and skip_title_re.search(it["title"]):
                continue
            if it["id"] in catalog:
                ex = catalog[it["id"]]
                if not ex.get("qid") and it.get("qid"):
                    ex["qid"] = it["qid"]
                if not ex.get("tmdb_id") and it.get("tmdb_id"):
                    ex["tmdb_id"] = it["tmdb_id"]
                continue
            apply_fribb(it, allow_reclassify=(kind != "anime"))
            catalog[it["id"]] = it
            added += 1
        print(f"    -> catalog size: {len(catalog):,} (+{added:,} new from {tag})", flush=True)


def qlever_query(sparql: str, retries: int = 7, timeout: int = 120) -> List[dict]:
    """Execute SPARQL via QLever using TSV + gzip (20x smaller wire payload) with polite pacing."""
    global _QLEVER_LAST_TS
    body = urllib.parse.urlencode({"query": sparql}).encode("utf-8")
    headers = {
        "Accept": "text/tab-separated-values",
        "Accept-Encoding": "gzip",
        "Content-Type": "application/x-www-form-urlencoded",
        "User-Agent": USER_AGENT,
    }
    for attempt in range(retries):
        with _QLEVER_LOCK:
            now = time.monotonic()
            wait_gap = 0.8 - (now - _QLEVER_LAST_TS)
            if wait_gap > 0:
                time.sleep(wait_gap)
            _QLEVER_LAST_TS = time.monotonic()
        try:
            req = urllib.request.Request(QLEVER_URL, data=body, headers=headers, method="POST")
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                raw = resp.read()
                if "gzip" in (resp.headers.get("Content-Encoding") or "").lower():
                    raw = gzip.decompress(raw)
                lines = raw.decode("utf-8").splitlines()
            if not lines:
                return []
            cols = [c.lstrip("?") for c in lines[0].split("\t")]
            out: List[dict] = []
            for line in lines[1:]:
                if not line:
                    continue
                parts = line.split("\t")
                row = {}
                for k, v in zip(cols, parts):
                    uv = _unescape_tsv_cell(v)
                    if uv is not None:
                        row[k] = {"value": uv}
                out.append(row)
            return out
        except Exception as exc:
            if attempt == retries - 1:
                raise
            wait = min(45, 3 * (2 ** attempt))
            print(f"  [retry {attempt+1}/{retries}] QLever error: {exc} (waiting {wait}s)", file=sys.stderr, flush=True)
            time.sleep(wait)
    return []


def _val(b: dict, key: str) -> Optional[str]:
    cell = b.get(key)
    return cell["value"] if cell else None


def _int_val(b: dict, key: str) -> Optional[int]:
    v = _val(b, key)
    if v is None:
        return None
    try:
        return int(float(v))
    except ValueError:
        return None


def _qid(uri: Optional[str]) -> Optional[str]:
    if not uri:
        return None
    q = uri.rsplit("/", 1)[-1]
    return q if q.startswith("Q") and q[1:].isdigit() else None


def fetch_fribb_anime_map() -> Tuple[Dict[str, dict], Dict[int, dict], Dict[int, dict]]:
    """Map imdb_id -> Fribb row, tmdb_id -> Fribb row, anilist_id -> Fribb row."""
    import os
    local_candidates = [
        Path(os.environ.get("LOCALAPPDATA", "")) / "app.getpolar.desktop" / "anime-list-mini.json",
        Path(__file__).parent / "work" / "anime-list-mini.json",
    ]
    rows = None
    for lp in local_candidates:
        if lp.is_file() and lp.stat().st_size > 100_000:
            print(f"Loading cached Fribb/anime-lists from {lp}...", flush=True)
            rows = json.loads(lp.read_text(encoding="utf-8"))
            break
    if rows is None:
        print("Fetching Fribb/anime-lists cross-ID table...", flush=True)
        rows = http_json(FRIBB_URL, timeout=60)
    by_imdb: Dict[str, dict] = {}
    by_tmdb: Dict[int, dict] = {}
    by_anilist: Dict[int, dict] = {}
    for row in rows:
        raw_imdb = row.get("imdb_id")
        imdb_list = raw_imdb if isinstance(raw_imdb, list) else ([raw_imdb] if isinstance(raw_imdb, str) else [])
        for imdb in imdb_list:
            if isinstance(imdb, str) and imdb.startswith("tt"):
                by_imdb.setdefault(imdb, row)
        raw_tmdb = row.get("themoviedb_id")
        if isinstance(raw_tmdb, int):
            by_tmdb.setdefault(raw_tmdb, row)
        elif isinstance(raw_tmdb, dict):
            for v in raw_tmdb.values():
                if isinstance(v, int):
                    by_tmdb.setdefault(v, row)
        al = row.get("anilist_id")
        if isinstance(al, int):
            by_anilist.setdefault(al, row)
    print(
        f"  Loaded {len(rows):,} Fribb entries ({len(by_imdb):,} IMDb, {len(by_tmdb):,} TMDB, {len(by_anilist):,} AniList).",
        flush=True,
    )
    return by_imdb, by_tmdb, by_anilist


def fetch_wikimedia_recent_pageviews(months: int = 24, cache_path: Optional[Path] = None) -> Dict[str, int]:
    """Fetch CC0 Wikimedia top-1000 monthly English Wikipedia views for recent popularity signal."""
    if cache_path and cache_path.is_file():
        views = json.loads(cache_path.read_text(encoding="utf-8"))
        print(f"Loaded cached Wikimedia pageviews ({len(views):,} articles) from {cache_path}.", flush=True)
        return views
    print(f"Fetching CC0 Wikimedia monthly top pageviews (last {months} months)...", flush=True)
    # Anchor at current wall-clock date
    today = dt.date.today()
    cur_y, cur_m = today.year, today.month
    views: Dict[str, int] = {}
    ok_months = 0
    for offset in range(1, months + 8):
        if ok_months >= months:
            break
        m = cur_m - offset
        y = cur_y
        while m <= 0:
            m += 12
            y -= 1
        url = WIKIMEDIA_TOP_URL.format(year=y, month=m)
        try:
            data = http_json(url, timeout=15)
            items = data.get("items") or []
            if not items:
                continue
            for art in items[0].get("articles") or []:
                title = art.get("article")
                cnt = int(art.get("views") or 0)
                if title and cnt > 0:
                    norm = title.replace("_", " ")
                    views[norm] = views.get(norm, 0) + cnt
            ok_months += 1
        except Exception:
            continue
    print(f"  Loaded Wikimedia top views across {ok_months} months ({len(views):,} unique articles).", flush=True)
    if cache_path and views:
        cache_path.parent.mkdir(parents=True, exist_ok=True)
        cache_path.write_text(json.dumps(views), encoding="utf-8")
    return views


def fetch_base_bucket(
    kind: str,
    class_qids: List[str],
    limit: int,
    min_sitelinks: int,
    year_min: Optional[int] = None,
    year_max: int = 2026,
    exclude_non_fiction_tv: bool = False,
) -> List[dict]:
    """Fetch base titles from QLever with fixed year extraction, description, and enwiki title."""
    values = " ".join(f"wd:{q}" for q in class_qids)
    page_size = min(limit, 10_000)
    collected: Dict[str, dict] = {}
    offset = 0

    exclude_clause = ""
    if exclude_non_fiction_tv:
        ex_cls = " ".join(f"wd:{q}" for q in ("Q622812", "Q15632919", "Q846662", "Q13406554", "Q21191270"))
        ex_gen = " ".join(f"wd:{q}" for q in ("Q1358344", "Q15632919", "Q622812", "Q846662"))
        exclude_clause = f"""
  FILTER NOT EXISTS {{ VALUES ?exC {{ {ex_cls} }} ?item wdt:P31 ?exC . }}
  FILTER NOT EXISTS {{ VALUES ?exG {{ {ex_gen} }} ?item wdt:P136 ?exG . }}
"""

    year_filter_clause = ""
    if year_min is not None:
        yr_prop = "P577" if kind == "movie" else "P580"
        year_filter_clause = f"""
  ?item wdt:{yr_prop} ?yrCheck .
  FILTER(?yrCheck >= "{year_min}-01-01T00:00:00Z"^^<http://www.w3.org/2001/XMLSchema#dateTime> && ?yrCheck <= "{year_max}-12-31T23:59:59Z"^^<http://www.w3.org/2001/XMLSchema#dateTime>)
"""

    tmdb_clauses = ""
    if kind == "movie":
        tmdb_clauses = "OPTIONAL { ?item wdt:P4947 ?tmdbMovie . }"
    elif kind == "series":
        tmdb_clauses = "OPTIONAL { ?item wdt:P4983 ?tmdbTv . }"
    else:
        tmdb_clauses = """
  OPTIONAL { ?item wdt:P4983 ?tmdbTv . }
  OPTIONAL { ?item wdt:P4947 ?tmdbMovie . }
  OPTIONAL { ?item wdt:P8729 ?anilistDirect . }
"""

    while len(collected) < limit:
        want = min(page_size, limit - len(collected) + 800)
        sparql = f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX wikibase: <http://wikiba.se/ontology#>
SELECT ?item
       (COALESCE(SAMPLE(?labelEn), SAMPLE(?labelMul)) AS ?label)
       ?imdb
       ?sitelinks
WHERE {{
  VALUES ?cls {{ {values} }}
  ?item wdt:P31 ?cls .
  ?item wdt:P345 ?imdb .
  ?item wikibase:sitelinks ?sitelinks .
  FILTER(?sitelinks >= {min_sitelinks})
  {exclude_clause}
  {year_filter_clause}
  OPTIONAL {{ ?item rdfs:label ?labelEn . FILTER(LANG(?labelEn) = "en") }}
  OPTIONAL {{ ?item rdfs:label ?labelMul . FILTER(LANG(?labelMul) = "mul") }}
}}
GROUP BY ?item ?imdb ?sitelinks
ORDER BY DESC(?sitelinks)
LIMIT {want}
OFFSET {offset}
"""
        t0 = time.perf_counter()
        rows = qlever_query(sparql)
        dt_s = time.perf_counter() - t0
        tag = f"{kind}" + (f">={year_min}" if year_min else "")
        print(f"  [{tag}] offset={offset} fetched {len(rows):,} rows in {dt_s:.2f}s", flush=True)
        if not rows:
            break

        for b in rows:
            imdb = _val(b, "imdb")
            title = _val(b, "label")
            qid = _qid(_val(b, "item"))
            if not imdb or not imdb.startswith("tt") or not title or not qid:
                continue
            if imdb in collected:
                continue

            collected[imdb] = {
                "id": imdb,
                "qid": qid,
                "tmdb_id": None,
                "anilist_id": None,
                "title": title.strip(),
                "type": kind,
                "year": None,
                "runtime": None,
                "description": "",
                "enwiki": "",
                "wikidata_genres": [],
                "sitelinks": _int_val(b, "sitelinks") or 0,
                "recent_views": 0,
                "recent_bucket": year_min is not None,
                # Facets populated in passes 0..4
                "cast": [],
                "directors": [],
                "creators": [],
                "writers": [],
                "composers": [],
                "studios": [],
                "networks": [],
                "franchises": [],
                "franchise_qids": [],
                "sequel_qids": [],
                "based_on": [],
                "alt_titles": [],
                "orig_lang": "",
                "countries": [],
                "country": "",
                "cert_bucket": 0,
                "locations": [],
                "periods": [],
                "subjects": [],
                "awards": 0,
                "award_tags": [],
            }
            if len(collected) >= limit:
                break

        if len(rows) < want:
            break
        offset += len(rows)

    return list(collected.values())


def fetch_anime_without_imdb_via_anilist(
    fribb_by_anilist: Dict[int, dict],
    existing_imdb: Set[str],
    limit: int = 1500,
) -> List[dict]:
    """Catch anime on Wikidata that carry AniList ID (P8729) or TMDB TV (P4983) without P345, resolved via Fribb."""
    sparql = f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX wikibase: <http://wikiba.se/ontology#>
SELECT ?item
       (COALESCE(SAMPLE(?labelEn), SAMPLE(?labelMul)) AS ?label)
       (SAMPLE(?al) AS ?anilistVal)
       ?sitelinks
WHERE {{
  VALUES ?cls {{ wd:Q63952888 wd:Q20650540 wd:Q1107 }}
  ?item wdt:P31 ?cls .
  ?item wdt:P8729 ?al .
  ?item wikibase:sitelinks ?sitelinks .
  OPTIONAL {{ ?item rdfs:label ?labelEn . FILTER(LANG(?labelEn) = "en") }}
  OPTIONAL {{ ?item rdfs:label ?labelMul . FILTER(LANG(?labelMul) = "mul") }}
}}
GROUP BY ?item ?sitelinks
ORDER BY DESC(?sitelinks)
LIMIT {limit}
"""
    t0 = time.perf_counter()
    rows = qlever_query(sparql)
    print(f"  [anime-no-P345] fetched {len(rows):,} rows in {time.perf_counter()-t0:.2f}s", flush=True)
    out = []
    for b in rows:
        qid = _qid(_val(b, "item"))
        title = _val(b, "label")
        al_raw = _val(b, "anilistVal")
        if not qid or not title or not al_raw or not al_raw.isdigit():
            continue
        al_id = int(al_raw)
        fr = fribb_by_anilist.get(al_id)
        if not fr:
            continue
        raw_imdb = fr.get("imdb_id")
        imdb = raw_imdb[0] if isinstance(raw_imdb, list) and raw_imdb else (raw_imdb if isinstance(raw_imdb, str) else None)
        if not imdb or not imdb.startswith("tt") or imdb in existing_imdb:
            continue
        existing_imdb.add(imdb)
        start_y = _int_val(b, "startYear")
        pub_y = _int_val(b, "pubYear")
        year = start_y if (start_y and 1930 <= start_y <= 2026) else pub_y
        if year is not None and (year < 1900 or year > 2026):
            year = None
        rt = _int_val(b, "runtime")
        if rt is not None and (rt <= 0 or rt > 600):
            rt = None
        tmdb_raw = _val(b, "tmdbTvVal")
        tmdb_id = int(tmdb_raw) if (tmdb_raw and tmdb_raw.isdigit()) else None
        if not tmdb_id:
            ft = fr.get("themoviedb_id")
            if isinstance(ft, int):
                tmdb_id = ft
            elif isinstance(ft, dict):
                tmdb_id = next((v for v in ft.values() if isinstance(v, int)), None)
        raw_genres = _val(b, "genres") or ""
        out.append({
            "id": imdb,
            "qid": qid,
            "tmdb_id": tmdb_id,
            "anilist_id": al_id,
            "title": title.strip(),
            "type": "anime",
            "year": year,
            "runtime": rt,
            "description": (_val(b, "desc") or "").strip(),
            "enwiki": (_val(b, "enwiki") or "").strip(),
            "wikidata_genres": [g.strip() for g in raw_genres.split("|") if g.strip()][:6],
            "sitelinks": _int_val(b, "sitelinks") or 0,
            "recent_views": 0,
            "cast": [], "directors": [], "creators": [], "writers": [], "composers": [],
            "studios": [], "networks": [], "franchises": [], "franchise_qids": [],
            "sequel_qids": [], "based_on": [], "alt_titles": [], "orig_lang": "",
            "countries": [], "country": "", "cert_bucket": 0,
            "locations": [], "periods": [], "subjects": [], "awards": 0, "award_tags": [],
        })
    print(f"  [anime-no-P345] recovered {len(out):,} extra anime via Fribb AniList bridge", flush=True)
    return out


def chunked(seq: List[str], size: int) -> Iterable[List[str]]:
    for i in range(0, len(seq), size):
        yield seq[i:i + size]


def run_batched_facet(
    name: str,
    qids: List[str],
    chunk_size: int,
    concurrency: int,
    query_builder,
    merger,
):
    chunks = list(chunked(qids, chunk_size))
    t0 = time.perf_counter()
    print(f"Enriching facet [{name}] across {len(qids):,} QIDs ({len(chunks)} chunks, conc={concurrency})...", flush=True)

    def worker(idx: int, ch: List[str]):
        sparql = query_builder(ch)
        return idx, qlever_query(sparql, retries=7, timeout=120)

    done = 0
    total_rows = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as ex:
        futs = [ex.submit(worker, i, ch) for i, ch in enumerate(chunks)]
        for f in concurrent.futures.as_completed(futs):
            _, rows = f.result()
            total_rows += len(rows)
            merger(rows)
            done += 1
            if done % 10 == 0 or done == len(chunks):
                print(
                    f"  [{name}] {done}/{len(chunks)} chunks | rows={total_rows:,} | {time.perf_counter()-t0:.1f}s",
                    flush=True,
                )


def _dedupe_keep_order(items: List[str], cap: int) -> List[str]:
    seen = set()
    out = []
    for x in items:
        xl = x.lower().strip()
        if not xl or xl in seen:
            continue
        seen.add(xl)
        out.append(x.strip())
        if len(out) >= cap:
            break
    return out


def classify_cert(label: str, qid: Optional[str]) -> int:
    if qid and qid in CERT_QID_MAP:
        return CERT_QID_MAP[qid]
    low = (label or "").lower().strip()
    if low in ("g", "u"):
        return 1
    if low == "pg":
        return 2
    if low in ("r", "18", "16", "15"):
        return 4
    for sub, bucket in CERT_RULES:
        if sub in low:
            return bucket
    return 0


def classify_award(label: str, qid: Optional[str]) -> Tuple[bool, Optional[str]]:
    """Returns (is_positive_award, optional_canonical_prestigious_tag)."""
    low = (label or "").lower().strip()
    if (qid and qid in NEGATIVE_AWARD_QIDS) or any(s in low for s in NEGATIVE_AWARD_SUBSTR):
        return False, None
    for sub, tag in PRESTIGIOUS_AWARD_RULES:
        if sub in low:
            return True, tag
    return True, None


def enrich_all_facets(items: List[dict], chunk_size: int = 1000, concurrency: int = 4):
    by_qid: Dict[str, dict] = {it["qid"]: it for it in items}
    qids = list(by_qid.keys())

    # --- Pass 0: Core facts (start_year P580, pub_year P577, runtime P2047, tmdb P4947/P4983, anilist P8729, genres P136) ---
    core_accum: Dict[str, Dict[str, List[str]]] = {}

    def q_core(ch: List[str]) -> str:
        vals = " ".join(f"wd:{q}" for q in ch)
        return f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
SELECT ?item ?role ?val WHERE {{
  VALUES ?item {{ {vals} }}
  {{
    ?item wdt:P580 ?d . BIND(STR(YEAR(?d)) AS ?val) BIND("sy" AS ?role)
  }} UNION {{
    ?item wdt:P577 ?d . BIND(STR(YEAR(?d)) AS ?val) BIND("py" AS ?role)
  }} UNION {{
    ?item wdt:P2047 ?val . BIND("rt" AS ?role)
  }} UNION {{
    ?item wdt:P4947 ?val . BIND("tm" AS ?role)
  }} UNION {{
    ?item wdt:P4983 ?val . BIND("tt" AS ?role)
  }} UNION {{
    ?item wdt:P8729 ?val . BIND("al" AS ?role)
  }} UNION {{
    ?item wdt:P136 ?g . ?g rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("gn" AS ?role)
  }}
}}
"""

    def m_core(rows: List[dict]):
        for b in rows:
            q = _qid(_val(b, "item"))
            role = _val(b, "role")
            val = _val(b, "val")
            if q and role and val and q in by_qid:
                core_accum.setdefault(q, {}).setdefault(role, []).append(val)

    run_batched_facet("core-dates+ids+genres", qids, chunk_size, concurrency, q_core, m_core)
    for q, roles in core_accum.items():
        it = by_qid[q]
        sys_ys = [int(float(x)) for x in roles.get("sy", []) if x.lstrip("-").isdigit() and 1900 <= int(float(x)) <= 2026]
        pub_ys = [int(float(x)) for x in roles.get("py", []) if x.lstrip("-").isdigit() and 1900 <= int(float(x)) <= 2026]
        sy = min(sys_ys) if sys_ys else None
        py = min(pub_ys) if pub_ys else None
        if it["type"] == "movie":
            it["year"] = py or sy
        else:
            it["year"] = sy if (sy and sy >= 1930) else py
        rts = []
        for x in roles.get("rt", []):
            try:
                v = int(float(x))
                if 1 <= v <= 600:
                    rts.append(v)
            except ValueError:
                pass
        if rts:
            it["runtime"] = rts[0]
        if not it.get("tmdb_id"):
            t_cands = roles.get("tm", []) if it["type"] == "movie" else (roles.get("tt", []) + roles.get("tm", []))
            for tc in t_cands:
                if tc.isdigit():
                    it["tmdb_id"] = int(tc)
                    break
        if not it.get("anilist_id"):
            for ac in roles.get("al", []):
                if ac.isdigit():
                    it["anilist_id"] = int(ac)
                    break
        it["wikidata_genres"] = _dedupe_keep_order(roles.get("gn", []), 6)

    # --- Pass 1A: Top Cast (P161) ranked by actor sitelinks ---
    cast_accum: Dict[str, Dict[str, int]] = {}

    def q_cast(ch: List[str]) -> str:
        vals = " ".join(f"wd:{q}" for q in ch)
        return f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX wikibase: <http://wikiba.se/ontology#>
SELECT ?item ?pLabel ?pSl WHERE {{
  VALUES ?item {{ {vals} }}
  ?item wdt:P161 ?p .
  ?p wikibase:sitelinks ?pSl .
  ?p rdfs:label ?pLabel . FILTER(LANG(?pLabel) = "en")
}}
"""

    def m_cast(rows: List[dict]):
        for b in rows:
            q = _qid(_val(b, "item"))
            lbl = _val(b, "pLabel")
            sl = _int_val(b, "pSl") or 0
            if q and lbl and q in by_qid:
                d = cast_accum.setdefault(q, {})
                if sl > d.get(lbl, -1):
                    d[lbl] = sl

    run_batched_facet("cast", qids, chunk_size, concurrency, q_cast, m_cast)
    for q, cmap in cast_accum.items():
        ranked = sorted(cmap.items(), key=lambda kv: (-kv[1], kv[0]))
        by_qid[q]["cast"] = [name for name, _ in ranked[:8]]

    # --- Pass 1B: Crew (Directors P57, Creators P170, Writers P58, Composers P86) ---
    crew_accum: Dict[str, Dict[str, List[str]]] = {}

    def q_crew(ch: List[str]) -> str:
        vals = " ".join(f"wd:{q}" for q in ch)
        return f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
SELECT ?item ?role ?pLabel WHERE {{
  VALUES ?item {{ {vals} }}
  {{
    ?item wdt:P57 ?p . BIND("dir" AS ?role)
  }} UNION {{
    ?item wdt:P170 ?p . BIND("cre" AS ?role)
  }} UNION {{
    ?item wdt:P58 ?p . BIND("wri" AS ?role)
  }} UNION {{
    ?item wdt:P86 ?p . BIND("cmp" AS ?role)
  }}
  ?p rdfs:label ?pLabel . FILTER(LANG(?pLabel) = "en")
}}
"""

    def m_crew(rows: List[dict]):
        for b in rows:
            q = _qid(_val(b, "item"))
            role = _val(b, "role")
            lbl = _val(b, "pLabel")
            if q and role and lbl and q in by_qid:
                crew_accum.setdefault(q, {}).setdefault(role, []).append(lbl)

    run_batched_facet("crew", qids, chunk_size, concurrency, q_crew, m_crew)
    for q, roles in crew_accum.items():
        it = by_qid[q]
        it["directors"] = _dedupe_keep_order(roles.get("dir", []), 4)
        it["creators"] = _dedupe_keep_order(roles.get("cre", []), 4)
        it["writers"] = _dedupe_keep_order(roles.get("wri", []), 3)
        it["composers"] = _dedupe_keep_order(roles.get("cmp", []), 2)

    # --- Pass 2: Studios (P272), Networks (P449), Franchises (P179, P8345), Sequels (P155, P156), Based-on (P144) ---
    org_accum: Dict[str, Dict[str, List[Tuple[str, Optional[str]]]]] = {}

    def q_org(ch: List[str]) -> str:
        vals = " ".join(f"wd:{q}" for q in ch)
        return f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
SELECT ?item ?role ?obj ?objLabel WHERE {{
  VALUES ?item {{ {vals} }}
  {{
    ?item wdt:P272 ?obj . BIND("studio" AS ?role)
    ?obj rdfs:label ?objLabel . FILTER(LANG(?objLabel) = "en")
  }} UNION {{
    ?item wdt:P449 ?obj . BIND("network" AS ?role)
    ?obj rdfs:label ?objLabel . FILTER(LANG(?objLabel) = "en")
  }} UNION {{
    ?item wdt:P179 ?obj . BIND("franchise" AS ?role)
    ?obj rdfs:label ?objLabel . FILTER(LANG(?objLabel) = "en")
  }} UNION {{
    ?item wdt:P8345 ?obj . BIND("franchise" AS ?role)
    ?obj rdfs:label ?objLabel . FILTER(LANG(?objLabel) = "en")
  }} UNION {{
    ?item wdt:P144 ?obj . BIND("based" AS ?role)
    ?obj rdfs:label ?objLabel . FILTER(LANG(?objLabel) = "en")
  }} UNION {{
    ?item wdt:P155 ?obj . BIND("seq" AS ?role)
  }} UNION {{
    ?item wdt:P156 ?obj . BIND("seq" AS ?role)
  }}
}}
"""

    def m_org(rows: List[dict]):
        for b in rows:
            q = _qid(_val(b, "item"))
            role = _val(b, "role")
            oq = _qid(_val(b, "obj"))
            lbl = _val(b, "objLabel") or ""
            if q and role and q in by_qid:
                org_accum.setdefault(q, {}).setdefault(role, []).append((lbl, oq))

    run_batched_facet("studios+franchises", qids, chunk_size, concurrency, q_org, m_org)
    for q, roles in org_accum.items():
        it = by_qid[q]
        it["studios"] = _dedupe_keep_order([x[0] for x in roles.get("studio", []) if x[0]], 4)
        it["networks"] = _dedupe_keep_order([x[0] for x in roles.get("network", []) if x[0]], 3)
        fr_pairs = roles.get("franchise", [])
        it["franchises"] = _dedupe_keep_order([x[0] for x in fr_pairs if x[0]], 3)
        it["franchise_qids"] = _dedupe_keep_order([x[1] for x in fr_pairs if x[1]], 4)
        it["sequel_qids"] = _dedupe_keep_order([x[1] for x in roles.get("seq", []) if x[1]], 6)
        it["based_on"] = _dedupe_keep_order([x[0] for x in roles.get("based", []) if x[0]], 2)

    # --- Pass 3: Alt titles, native title, languages, countries, content ratings ---
    meta_accum: Dict[str, Dict[str, List[Tuple[str, Optional[str]]]]] = {}

    def q_meta(ch: List[str]) -> str:
        vals = " ".join(f"wd:{q}" for q in ch)
        return f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX schema: <http://schema.org/>
PREFIX skos: <http://www.w3.org/2004/02/skos/core#>
SELECT ?item ?role ?val ?obj WHERE {{
  VALUES ?item {{ {vals} }}
  {{
    ?item skos:altLabel ?val .
    FILTER(LANG(?val) IN ("en", "mul", "ja-latn", "fr", "es"))
    BIND("alt" AS ?role)
  }} UNION {{
    ?item wdt:P1476 ?val . BIND("orig" AS ?role)
  }} UNION {{
    ?item schema:description ?val . FILTER(LANG(?val) = "en") BIND("desc" AS ?role)
  }} UNION {{
    ?article schema:about ?item ; schema:isPartOf <https://en.wikipedia.org/> ; schema:name ?val .
    BIND("enwiki" AS ?role)
  }} UNION {{
    ?item wdt:P364 ?l . ?l wdt:P218 ?val . BIND("lang" AS ?role)
  }} UNION {{
    ?item wdt:P495 ?c . ?c wdt:P297 ?val . BIND("country" AS ?role)
  }} UNION {{
    ?item wdt:P1657 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("cert_mpa" AS ?role)
  }} UNION {{
    ?item wdt:P2363 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("cert_tv" AS ?role)
  }} UNION {{
    ?item wdt:P1981 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("cert_fsk" AS ?role)
  }} UNION {{
    ?item wdt:P2629 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("cert_bbfc" AS ?role)
  }}
}}
"""

    def m_meta(rows: List[dict]):
        for b in rows:
            q = _qid(_val(b, "item"))
            role = _val(b, "role")
            val = _val(b, "val")
            oq = _qid(_val(b, "obj"))
            if q and role and val and q in by_qid:
                meta_accum.setdefault(q, {}).setdefault(role, []).append((val, oq))

    run_batched_facet("aliases+lang+certs", qids, chunk_size, concurrency, q_meta, m_meta)
    for q, roles in meta_accum.items():
        it = by_qid[q]
        if roles.get("desc"):
            it["description"] = roles["desc"][0][0].strip()
        if roles.get("enwiki"):
            it["enwiki"] = roles["enwiki"][0][0].strip()
        title_low = it["title"].lower().strip()
        alts_raw = [x[0] for x in roles.get("orig", [])] + [x[0] for x in roles.get("alt", [])]
        alts_clean = [a for a in alts_raw if a.strip() and a.strip().lower() != title_low and len(a.strip()) <= 90]
        it["alt_titles"] = _dedupe_keep_order(alts_clean, 8)
        langs = _dedupe_keep_order([x[0].lower() for x in roles.get("lang", [])], 2)
        it["orig_lang"] = langs[0] if langs else ""
        countries = _dedupe_keep_order([x[0].upper() for x in roles.get("country", [])], 3)
        it["countries"] = countries
        it["country"] = countries[0] if countries else ""
        # Priority: MPA > TV Parental > BBFC > FSK
        cert = 0
        for rk in ("cert_mpa", "cert_tv", "cert_bbfc", "cert_fsk"):
            for lbl, oq in roles.get(rk, []):
                c = classify_cert(lbl, oq)
                if c > 0:
                    cert = c
                    break
            if cert > 0:
                break
        it["cert_bucket"] = cert

    # --- Pass 4: Narrative locations (P840), periods (P2408), subjects (P921), Awards (P166, Razzie-filtered!) ---
    theme_accum: Dict[str, Dict[str, List[Tuple[str, Optional[str]]]]] = {}

    def q_theme(ch: List[str]) -> str:
        vals = " ".join(f"wd:{q}" for q in ch)
        return f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
SELECT ?item ?role ?obj ?val WHERE {{
  VALUES ?item {{ {vals} }}
  {{
    ?item wdt:P840 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("loc" AS ?role)
  }} UNION {{
    ?item wdt:P2408 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("per" AS ?role)
  }} UNION {{
    ?item wdt:P921 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("sub" AS ?role)
  }} UNION {{
    ?item wdt:P166 ?obj . ?obj rdfs:label ?val . FILTER(LANG(?val) = "en") BIND("aw" AS ?role)
  }}
}}
"""

    def m_theme(rows: List[dict]):
        for b in rows:
            q = _qid(_val(b, "item"))
            role = _val(b, "role")
            val = _val(b, "val")
            oq = _qid(_val(b, "obj"))
            if q and role and val and q in by_qid:
                theme_accum.setdefault(q, {}).setdefault(role, []).append((val, oq))

    run_batched_facet("settings+subjects+awards", qids, chunk_size, concurrency, q_theme, m_theme)
    for q, roles in theme_accum.items():
        it = by_qid[q]
        it["locations"] = _dedupe_keep_order([x[0] for x in roles.get("loc", [])], 5)
        it["periods"] = _dedupe_keep_order([x[0] for x in roles.get("per", [])], 3)
        it["subjects"] = _dedupe_keep_order([x[0] for x in roles.get("sub", [])], 6)
        pos_award_qids: Set[str] = set()
        tags: List[str] = []
        for lbl, oq in roles.get("aw", []):
            is_pos, tag = classify_award(lbl, oq)
            if is_pos:
                pos_award_qids.add(oq or lbl.lower())
                if tag:
                    tags.append(tag)
        it["awards"] = len(pos_award_qids)
        it["award_tags"] = _dedupe_keep_order(tags, 5)


# Curated anchor titles guaranteed in catalog_pilot500.jsonl so every hard archetype is testable
PILOT_MUST_INCLUDE_TITLES = {
    "inception", "the matrix", "the godfather", "parasite", "spirited away",
    "attack on titan", "breaking bad", "the sopranos", "hereditary", "midsommar",
    "the witch", "knives out", "glass onion", "groundhog day", "the martian",
    "free guy", "shutter island", "dune", "dune: part two", "the office",
    "fargo", "the walking dead", "cats", "oldboy", "amélie", "spider-man",
    "spider-man: into the spider-verse", "demon slayer: kimetsu no yaiba",
    "princess mononoke", "my neighbor totoro", "grave of the fireflies",
    "everything everywhere all at once", "palm springs", "being john malkovich",
    "eternal sunshine of the spotless mind", "the menu", "triangle of sadness",
    "saltburn", "snowpiercer", "soul", "inside out", "bojack horseman",
    "no country for old men", "home alone", "elf", "die hard", "black christmas",
    "krampus", "the shining", "get out", "the prestige", "memento", "interstellar",
    "interstellar", "whiplash", "la la land", "mad max: fury road", "blade runner 2049",
    "arrival", "ex machina", "severance", "shōgun", "the bear", "arcane",
    "jujutsu kaisen", "fullmetal alchemist: brotherhood", "death note", "steins;gate",
    "avatar: the last airbender", "vinland saga", "made in abyss", "perfect blue",
    "frieren: beyond journey's end", "chainsaw man", "mob psycho 100", "cowboy bebop",
    "the dark knight", "pulp fiction", "inglourious basterds", "kill bill: volume 1",
    "django unchained", "the wolf of wall street", "the departed", "john wick",
    "the shawshank redemption", "forrest gump", "cast away", "saving private ryan",
    "anora", "the substance", "conclave", "past lives", "anatomy of a fall",
    "talk to me", "oppenheimer", "barbie", "poor things", "the holdovers",
    "perfect days", "challengers", "sinners", "flow", "silo", "fallout",
    "true detective", "succession", "chernobyl", "game of thrones", "stranger things",
    "dark", "squid game", "money heist", "wall-e", "up", "jaws", "her",
    "the usual suspects", "fight club", "se7en", "memories of murder", "cure",
    "the handmaiden", "portrait of a lady on fire", "breathless", "the 400 blows",
    "feel good", "murder mystery", "road trip", "heist", "revenge",
    "10 things i hate about you", "when harry met sally...", "you've got mail",
    "pride & prejudice", "shaun of the dead", "tucker & dale vs. evil", "cabin in the woods",
    "ready or not", "what we do in the shadows", "ted lasso", "the good place",
    "schitt's creek", "brooklyn nine-nine", "paddington 2", "kiki's delivery service",
    "apollo 13", "first man", "hidden figures", "the right stuff", "moon",
}


def build_pilot_500(rows: List[dict], target_n: int = 500) -> List[dict]:
    selected: Dict[str, dict] = {}
    # 1. Guaranteed curated anchor titles (including remakes/collisions like Dune, The Office, Fargo)
    for r in rows:
        tl = r["title"].lower().strip()
        if tl in PILOT_MUST_INCLUDE_TITLES and len(selected) < 230:
            selected[r["id"]] = r
    # 2. Recent 2023-2026 hits (top by recent_views + sitelinks)
    recent = sorted(
        [r for r in rows if (r.get("year") or 0) >= 2023 and r["id"] not in selected],
        key=lambda x: (-(x.get("recent_views") or 0), -x["sitelinks"]),
    )
    for r in recent[:110]:
        selected[r["id"]] = r
    # 3. Anime diversity
    anime = [r for r in rows if r["type"] == "anime" and r["id"] not in selected]
    for r in anime[:60]:
        selected[r["id"]] = r
    # 4. Top series diversity
    series = [r for r in rows if r["type"] == "series" and r["id"] not in selected]
    for r in series[:50]:
        selected[r["id"]] = r
    # 5. Mid-tail / non-English / documentary / studio diversity to hit exact target_n
    non_en = [r for r in rows if r.get("orig_lang") not in ("", "en") and r["id"] not in selected]
    for r in non_en[:30]:
        selected[r["id"]] = r
    for r in rows:
        if len(selected) >= target_n:
            break
        if r["id"] not in selected:
            selected[r["id"]] = r
    out = list(selected.values())[:target_n]
    out.sort(key=lambda x: (-x["sitelinks"], -(x.get("recent_views") or 0), x["title"]))
    return out


def main():
    ap = argparse.ArgumentParser(description="Build Smart Search v2 CC0 Wikidata + Fribb + Pageviews catalog.")
    ap.add_argument("--target", type=int, default=40000, help="Target total catalog size (default 40000)")
    ap.add_argument("--out", type=Path, default=Path(__file__).parent / "work" / "catalog_v2.jsonl")
    ap.add_argument("--pilot-out", type=Path, default=Path(__file__).parent / "work" / "catalog_pilot500.jsonl")
    ap.add_argument("--chunk-size", type=int, default=1000, help="QIDs per QLever facet query")
    ap.add_argument("--concurrency", type=int, default=4, help="Concurrent QLever facet workers")
    ap.add_argument("--source", choices=["wdqs", "qlever"], default="wdqs", help="SPARQL backend (default: fast IPv4 wdqs + v1 CC0 seed)")
    ap.add_argument("--skip-pageviews", action="store_true")
    args = ap.parse_args()

    t_start = time.perf_counter()
    fribb_by_imdb, fribb_by_tmdb, fribb_by_anilist = fetch_fribb_anime_map()
    pv_cache = args.out.parent / "wikimedia_pageviews.json"
    pageviews = {} if args.skip_pageviews else fetch_wikimedia_recent_pageviews(months=24, cache_path=pv_cache)

    # Scale bucket quotas proportionally to --target (defaults tuned for 40,000)
    scale = args.target / 40_000.0
    q_anime_all = max(200, int(4_200 * scale))
    q_anime_rec = max(100, int(1_500 * scale))
    q_series_all = max(300, int(7_500 * scale))
    q_series_rec = max(150, int(3_500 * scale))
    q_movie_all = max(500, int(21_500 * scale))
    q_movie_rec = max(250, int(7_000 * scale))

    catalog: Dict[str, dict] = {}

    def apply_fribb(it: dict, allow_reclassify: bool):
        fr = (
            fribb_by_imdb.get(it["id"])
            or (fribb_by_tmdb.get(it["tmdb_id"]) if it.get("tmdb_id") else None)
            or (fribb_by_anilist.get(it["anilist_id"]) if it.get("anilist_id") else None)
        )
        if not fr:
            return
        if fr.get("anilist_id"):
            it["anilist_id"] = fr["anilist_id"]
            if allow_reclassify:
                it["type"] = "anime"
        if not it.get("tmdb_id"):
            raw_t = fr.get("themoviedb_id")
            if isinstance(raw_t, int):
                it["tmdb_id"] = raw_t
            elif isinstance(raw_t, dict):
                it["tmdb_id"] = next((v for v in raw_t.values() if isinstance(v, int)), None)

    if args.source == "wdqs":
        catalog = load_v1_cc0_seed()
        fetch_wdqs_supplement(catalog, apply_fribb, target=args.target)
    else:
        print("\n=== Step 1: Fetching recency-stratified base buckets from QLever (CC0) ===", flush=True)
        for bucket in (
            fetch_base_bucket("anime", ["Q63952888", "Q20650540", "Q1107"], q_anime_all, min_sitelinks=1),
            fetch_base_bucket("anime", ["Q63952888", "Q20650540", "Q1107"], q_anime_rec, min_sitelinks=1, year_min=2018),
        ):
            for it in bucket:
                if it["id"] not in catalog:
                    apply_fribb(it, allow_reclassify=False)
                    catalog[it["id"]] = it
        for it in fetch_anime_without_imdb_via_anilist(fribb_by_anilist, set(catalog.keys()), limit=max(200, int(1500 * scale))):
            if it["id"] not in catalog:
                catalog[it["id"]] = it

        for bucket in (
            fetch_base_bucket("series", ["Q5398426", "Q1259759", "Q581714", "Q117467246", "Q526877"], q_series_all, min_sitelinks=3, exclude_non_fiction_tv=True),
            fetch_base_bucket("series", ["Q5398426", "Q1259759", "Q581714", "Q117467246", "Q526877"], q_series_rec, min_sitelinks=1, year_min=2018, exclude_non_fiction_tv=True),
        ):
            for it in bucket:
                if it["id"] not in catalog:
                    apply_fribb(it, allow_reclassify=True)
                    catalog[it["id"]] = it

        for bucket in (
            fetch_base_bucket("movie", ["Q11424", "Q202866", "Q93204", "Q24869"], q_movie_all, min_sitelinks=3),
            fetch_base_bucket("movie", ["Q11424", "Q202866", "Q93204", "Q24869"], q_movie_rec, min_sitelinks=1, year_min=2018),
        ):
            for it in bucket:
                if it["id"] not in catalog:
                    apply_fribb(it, allow_reclassify=True)
                    catalog[it["id"]] = it

    # Attach Wikimedia CC0 pageviews
    pv_matched = 0
    for it in catalog.values():
        ew = it.get("enwiki") or it["title"]
        pv = pageviews.get(ew) or pageviews.get(it["title"]) or 0
        it["recent_views"] = pv
        if pv > 0:
            pv_matched += 1
    print(f"\nCollected {len(catalog):,} unique base titles (Wikimedia top-view matches: {pv_matched:,}).", flush=True)

    # Cap to target while preserving stratified balance & recent 2020-2026 quota
    all_rows = list(catalog.values())
    if len(all_rows) > args.target:
        def rank_key(x: dict) -> float:
            rec_bonus = 18.0 if x.get("recent_bucket") else 0.0
            pv_bonus = min(35.0, (x.get("recent_views") or 0) / 150_000.0)
            anime_bonus = 6.0 if x["type"] == "anime" else 0.0
            return float(x["sitelinks"]) + rec_bonus + pv_bonus + anime_bonus

        all_rows.sort(key=rank_key, reverse=True)
        all_rows = all_rows[:args.target]

    if args.source == "qlever":
        print(f"\n=== Step 2: Enriching {len(all_rows):,} titles with 4 CC0 QLever facet passes ===", flush=True)
        enrich_all_facets(all_rows, chunk_size=args.chunk_size, concurrency=args.concurrency)
        pv_matched = 0
        for it in all_rows:
            ew = it.get("enwiki") or it["title"]
            pv = pageviews.get(ew) or pageviews.get(it["title"]) or 0
            it["recent_views"] = pv
            if pv > 0:
                pv_matched += 1
        print(f"Matched Wikimedia CC0 top-pageviews on {pv_matched:,}/{len(all_rows):,} titles.", flush=True)

    # Final sort: most notable first (keeps deterministic ordering & pilot/top-tier selection clean)
    all_rows.sort(key=lambda x: (-x["sitelinks"], -(x.get("recent_views") or 0), -x["awards"], x["title"]))

    # Backfill single director_or_creator convenience field for compatibility
    for r in all_rows:
        r["director_or_creator"] = (r["directors"] or r["creators"] or [""])[0]

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("w", encoding="utf-8") as f:
        for r in all_rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")

    counts: Dict[str, int] = {}
    for r in all_rows:
        counts[r["type"]] = counts.get(r["type"], 0) + 1
    rec2020 = sum(1 for r in all_rows if (r.get("year") or 0) >= 2020)
    rec2024 = sum(1 for r in all_rows if (r.get("year") or 0) >= 2024)
    has_cast = sum(1 for r in all_rows if r["cast"])
    has_studio = sum(1 for r in all_rows if r["studios"] or r["networks"])
    has_alt = sum(1 for r in all_rows if r["alt_titles"])
    has_cert = sum(1 for r in all_rows if r["cert_bucket"] > 0)
    has_aw = sum(1 for r in all_rows if r["award_tags"])
    has_fr = sum(1 for r in all_rows if r["franchises"] or r["sequel_qids"])

    print(f"\nWrote {len(all_rows):,} titles to {args.out} in {time.perf_counter()-t_start:.1f}s")
    print(f"  Breakdown : {counts}")
    print(f"  Recency   : >=2020: {rec2020:,} ({rec2020/len(all_rows)*100:.1f}%) | >=2024: {rec2024:,} ({rec2024/len(all_rows)*100:.1f}%)")
    print(
        f"  Coverage  : cast={has_cast:,} ({has_cast/len(all_rows)*100:.1f}%) | "
        f"studio/net={has_studio:,} ({has_studio/len(all_rows)*100:.1f}%) | "
        f"alt_titles={has_alt:,} ({has_alt/len(all_rows)*100:.1f}%) | "
        f"cert={has_cert:,} ({has_cert/len(all_rows)*100:.1f}%) | "
        f"award_tags={has_aw:,} | franchise/seq={has_fr:,}"
    )

    if args.pilot_out:
        pilot = build_pilot_500(all_rows, target_n=500)
        args.pilot_out.parent.mkdir(parents=True, exist_ok=True)
        with args.pilot_out.open("w", encoding="utf-8") as f:
            for r in pilot:
                f.write(json.dumps(r, ensure_ascii=False) + "\n")
        p_counts: Dict[str, int] = {}
        for r in pilot:
            p_counts[r["type"]] = p_counts.get(r["type"], 0) + 1
        print(f"Wrote {len(pilot)} curated pilot titles to {args.pilot_out} ({p_counts})")


if __name__ == "__main__":
    main()
