#!/usr/bin/env python3
"""
Phase 1, Step 1: Fetch a license-clean catalog from Wikidata (CC0) via QLever
+ Fribb/anime-lists (for AniList <-> IMDb <-> TMDB cross-IDs).

Zero TMDB API data is touched. Everything here is CC0 / public IDs.

Usage:
  # Quick 100-title test catalog (movies + series + anime)
  python3 fetch_catalog.py --movies 60 --series 20 --anime 20 --out catalog_test100.jsonl

  # Full 50,000-title production catalog
  python3 fetch_catalog.py --movies 35000 --series 10000 --anime 5000 --out catalog_50k.jsonl
"""

from __future__ import annotations

import argparse
import json
import sys
import time
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Dict, List, Optional, Tuple

QLEVER_URL = "https://qlever.dev/api/wikidata"
FRIBB_URL = "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json"
USER_AGENT = "PolaritySmartSearchBuilder/0.1 (OSS; Wikidata CC0)"


def http_get_json(url: str, timeout: int = 60) -> dict | list:
    req = urllib.request.Request(
        url,
        headers={
            "Accept": "application/sparql-results+json, application/json",
            "User-Agent": USER_AGENT,
        },
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8"))


def qlever_query(sparql: str, retries: int = 3) -> List[dict]:
    params = urllib.parse.urlencode({"query": sparql})
    url = f"{QLEVER_URL}?{params}"
    for attempt in range(retries):
        try:
            data = http_get_json(url, timeout=90)
            return data["results"]["bindings"]
        except Exception as exc:
            if attempt == retries - 1:
                raise
            wait = 2 ** (attempt + 1)
            print(f"  [retry {attempt+1}/{retries}] QLever error: {exc} (waiting {wait}s)", file=sys.stderr)
            time.sleep(wait)
    return []


def fetch_fribb_anime_map() -> Tuple[Dict[str, dict], Dict[int, dict]]:
    """Map imdb_id -> Fribb entry and tmdb_id -> Fribb entry for AniList ID enrichment."""
    print("Fetching Fribb/anime-lists cross-ID table...", flush=True)
    rows = http_get_json(FRIBB_URL, timeout=60)
    by_imdb: Dict[str, dict] = {}
    by_tmdb: Dict[int, dict] = {}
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
    print(f"  Loaded {len(rows)} Fribb entries ({len(by_imdb)} IMDb IDs, {len(by_tmdb)} TMDB IDs).", flush=True)
    return by_imdb, by_tmdb


def _val(binding: dict, key: str) -> Optional[str]:
    cell = binding.get(key)
    return cell["value"] if cell else None


def _int_val(binding: dict, key: str) -> Optional[int]:
    v = _val(binding, key)
    if v is None:
        return None
    try:
        return int(float(v))
    except ValueError:
        return None


def fetch_type_from_wikidata(
    kind: str,
    class_qids: List[str],
    limit: int,
    min_sitelinks: int,
    tmdb_prop: str,
    extra_filter: str = "",
) -> List[dict]:
    """Fetch top `limit` titles of a given media type from QLever Wikidata."""
    values = " ".join(f"wd:{q}" for q in class_qids)
    # Paginate cleanly in chunks of 10,000 so large queries stay fast
    page_size = min(limit, 10_000)
    collected: Dict[str, dict] = {}
    offset = 0

    while len(collected) < limit:
        want = min(page_size, limit - len(collected) + 500)
        sparql = f"""
PREFIX wdt: <http://www.wikidata.org/prop/direct/>
PREFIX wd: <http://www.wikidata.org/entity/>
PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
PREFIX wikibase: <http://wikiba.se/ontology#>
SELECT ?item
       (COALESCE(SAMPLE(?labelEn), SAMPLE(?labelMul)) AS ?label)
       ?imdb
       (SAMPLE(?tmdbVal) AS ?tmdb)
       (MIN(YEAR(?dateVal)) AS ?year)
       (SAMPLE(?dur) AS ?runtime)
       (SAMPLE(?countryCode) AS ?country)
       (COALESCE(SAMPLE(?dirEn), SAMPLE(?dirMul)) AS ?director)
       (GROUP_CONCAT(DISTINCT ?genreLabel; separator="|") AS ?genres)
       (COUNT(DISTINCT ?award) AS ?awards)
       ?sitelinks
WHERE {{
  VALUES ?cls {{ {values} }}
  ?item wdt:P31 ?cls .
  ?item wdt:P345 ?imdb .
  ?item wikibase:sitelinks ?sitelinks .
  FILTER(?sitelinks >= {min_sitelinks})
  {extra_filter}
  OPTIONAL {{ ?item rdfs:label ?labelEn . FILTER(LANG(?labelEn) = "en") }}
  OPTIONAL {{ ?item rdfs:label ?labelMul . FILTER(LANG(?labelMul) = "mul") }}
  OPTIONAL {{ ?item wdt:{tmdb_prop} ?tmdbVal . }}
  OPTIONAL {{ ?item wdt:P4947 ?tmdbVal . }}
  OPTIONAL {{ ?item wdt:P577 ?dateVal . }}
  OPTIONAL {{ ?item wdt:P580 ?dateVal . }}
  OPTIONAL {{ ?item wdt:P2047 ?dur . }}
  OPTIONAL {{
    ?item wdt:P495 ?c .
    ?c wdt:P297 ?countryCode .
  }}
  OPTIONAL {{
    ?item wdt:P57 ?dir .
    OPTIONAL {{ ?dir rdfs:label ?dirEn . FILTER(LANG(?dirEn) = "en") }}
    OPTIONAL {{ ?dir rdfs:label ?dirMul . FILTER(LANG(?dirMul) = "mul") }}
  }}
  OPTIONAL {{
    ?item wdt:P170 ?dir .
    OPTIONAL {{ ?dir rdfs:label ?dirEn . FILTER(LANG(?dirEn) = "en") }}
    OPTIONAL {{ ?dir rdfs:label ?dirMul . FILTER(LANG(?dirMul) = "mul") }}
  }}
  OPTIONAL {{
    ?item wdt:P136 ?g .
    ?g rdfs:label ?genreLabel . FILTER(LANG(?genreLabel) = "en")
  }}
  OPTIONAL {{ ?item wdt:P166 ?award . }}
}}
GROUP BY ?item ?imdb ?sitelinks
ORDER BY DESC(?sitelinks)
LIMIT {want}
OFFSET {offset}
"""
        t0 = time.perf_counter()
        rows = qlever_query(sparql)
        dt = time.perf_counter() - t0
        print(f"  [{kind}] offset={offset} fetched {len(rows)} rows in {dt:.2f}s", flush=True)
        if not rows:
            break

        for b in rows:
            imdb = _val(b, "imdb")
            title = _val(b, "label")
            if not imdb or not imdb.startswith("tt") or not title:
                continue
            if imdb in collected:
                continue
            year = _int_val(b, "year")
            if year is not None and (year < 1900 or year > 2027):
                year = None
            rt = _int_val(b, "runtime")
            if rt is not None and (rt <= 0 or rt > 1200):
                rt = None
            raw_genres = _val(b, "genres") or ""
            genres = [g.strip() for g in raw_genres.split("|") if g.strip()][:6]
            tmdb_raw = _val(b, "tmdb")
            tmdb_id = int(tmdb_raw) if (tmdb_raw and tmdb_raw.isdigit()) else None

            collected[imdb] = {
                "id": imdb,
                "qid": (_val(b, "item") or "").rsplit("/", 1)[-1],
                "tmdb_id": tmdb_id,
                "anilist_id": None,
                "title": title,
                "type": kind,
                "year": year,
                "runtime": rt,
                "country": _val(b, "country"),
                "director_or_creator": _val(b, "director"),
                "wikidata_genres": genres,
                "sitelinks": _int_val(b, "sitelinks") or 0,
                "awards": _int_val(b, "awards") or 0,
            }
            if len(collected) >= limit:
                break

        if len(rows) < want:
            break
        offset += len(rows)

    return list(collected.values())


def main():
    ap = argparse.ArgumentParser(description="Fetch Wikidata CC0 + Fribb catalog for Polarity Smart Search.")
    ap.add_argument("--movies", type=int, default=60, help="Max movies to fetch (default 60; use 35000 for full)")
    ap.add_argument("--series", type=int, default=20, help="Max TV series to fetch (default 20; use 10000 for full)")
    ap.add_argument("--anime", type=int, default=20, help="Max anime to fetch (default 20; use 5000 for full)")
    ap.add_argument("--min-sitelinks-movie", type=int, default=4)
    ap.add_argument("--min-sitelinks-series", type=int, default=3)
    ap.add_argument("--min-sitelinks-anime", type=int, default=2)
    ap.add_argument("--out", type=Path, default=Path(__file__).parent / "catalog.jsonl")
    args = ap.parse_args()

    fribb_by_imdb, fribb_by_tmdb = fetch_fribb_anime_map()

    catalog: Dict[str, dict] = {}

    if args.anime > 0:
        print(f"Fetching up to {args.anime} anime from Wikidata (QLever)...", flush=True)
        # Q63952888 = anime TV series, Q20650540 = anime film, Q1107 = anime
        anime = fetch_type_from_wikidata(
            kind="anime",
            class_qids=["Q63952888", "Q20650540", "Q1107"],
            limit=args.anime,
            min_sitelinks=args.min_sitelinks_anime,
            tmdb_prop="P4983",
        )
        for it in anime:
            fr = fribb_by_imdb.get(it["id"]) or (fribb_by_tmdb.get(it["tmdb_id"]) if it["tmdb_id"] else None)
            if fr:
                it["anilist_id"] = fr.get("anilist_id")
                raw_tmdb = fr.get("themoviedb_id")
                if not it["tmdb_id"]:
                    if isinstance(raw_tmdb, int):
                        it["tmdb_id"] = raw_tmdb
                    elif isinstance(raw_tmdb, dict):
                        it["tmdb_id"] = next((v for v in raw_tmdb.values() if isinstance(v, int)), None)
            catalog[it["id"]] = it

    if args.series > 0:
        print(f"Fetching up to {args.series} TV series from Wikidata (QLever)...", flush=True)
        # Q5398426 = TV series, Q1259759 = miniseries, Q581714 = animated TV series, Q526877 = web series
        series = fetch_type_from_wikidata(
            kind="series",
            class_qids=["Q5398426", "Q1259759", "Q581714", "Q526877"],
            limit=args.series,
            min_sitelinks=args.min_sitelinks_series,
            tmdb_prop="P4983",
        )
        for it in series:
            if it["id"] in catalog:
                continue
            # Auto-reclassify as anime if present in Fribb/anime-lists
            fr = fribb_by_imdb.get(it["id"])
            if fr and fr.get("anilist_id"):
                it["type"] = "anime"
                it["anilist_id"] = fr["anilist_id"]
            catalog[it["id"]] = it

    if args.movies > 0:
        print(f"Fetching up to {args.movies} movies from Wikidata (QLever)...", flush=True)
        # Q11424 = film, Q202866 = animated film, Q93204 = documentary film, Q24869 = feature film
        movies = fetch_type_from_wikidata(
            kind="movie",
            class_qids=["Q11424", "Q202866", "Q93204", "Q24869"],
            limit=args.movies,
            min_sitelinks=args.min_sitelinks_movie,
            tmdb_prop="P4947",
        )
        for it in movies:
            if it["id"] in catalog:
                continue
            fr = fribb_by_imdb.get(it["id"])
            if fr and fr.get("anilist_id"):
                it["type"] = "anime"
                it["anilist_id"] = fr["anilist_id"]
            catalog[it["id"]] = it

    rows = sorted(catalog.values(), key=lambda x: (-x["sitelinks"], -x["awards"], x["title"]))
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")

    counts = {}
    for r in rows:
        counts[r["type"]] = counts.get(r["type"], 0) + 1
    print(f"\nWrote {len(rows)} titles to {args.out}")
    print(f"Breakdown: {counts}")


if __name__ == "__main__":
    main()
