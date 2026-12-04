#!/usr/bin/env python3
"""
Smart Search v2 — Step 6: Compile `PSRC v2` binary (`polar-search-v2.bin`)
matching `scripts/smart-search/SPEC_V2.md` §3 BYTE-FOR-BYTE.

Sections emitted:
  - Header (48 B): MAGIC="PSRC", version=2, flags, n_docs, view_dim=128, n_views=3,
                   n_tones=64, encoder_kind (1=Tier2A, 2=Tier2B), n_sections=7, dir_offset=48
  - Section Directory (7 × 32 B)
  - META (zlib): why_tags dict + string_pool + N × 48 B fixed records
  - VECS (raw): 3 views (plot, vibe, queries) × FWHT_128 clipped int4 + eff_scale f32
  - TONE (zlib): N × 32 B packed 4-bit nibbles (64 calibrated axes)
  - BM25 (zlib): 3-field delta-varint CSR BM25F + canonical phrase lexicon (zero JSON!)
  - ENTS (zlib): Entity CSR (cast=0, director_creator=1, studio_network=2, franchise=3, award=4)
  - GRPH (zlib): Top-20 Teacher kNN + franchise graph
  - QENC (zlib): Exported Tier 2A or Tier 2B query encoder binary blob

Usage:
  python3 build_index.py \
      --catalog work/catalog_pilot500.jsonl \
      --cards work/cards_pilot500.jsonl \
      --tones work/tones_pilot500.jsonl \
      --doc-views work/pilot500_doc_views_128.npy \
      --graph work/pilot500_graph.npz \
      --qenc work/pilot500_qenc_tier2b.bin \
      --encoder-kind 2 \
      --out work/polar-search-v2-pilot.bin
"""

from __future__ import annotations

import argparse
import json
import math
import struct
import time
import zlib
from collections import Counter, defaultdict
from pathlib import Path
from typing import Dict, List, Optional, Sequence, Set, Tuple

import numpy as np

from common_v2 import (
    BASE_CANONICAL_PHRASES,
    CANONICAL_GENRES,
    FLAG_FWHT_VECS,
    FLAG_HAS_ENTITIES,
    FLAG_HAS_GRAPH,
    FLAG_HAS_WHY_TAGS,
    GENRE_BIT,
    MAGIC,
    META_FLAG_IS_MOVIE,
    META_FLAG_IS_SERIES,
    VERSION,
    bm25_tokenize_v2,
    diacritic_fold,
    encode_uvarint,
    norm_title_v2,
    quantize_fwht_int4,
)

HEADER_FMT = "<4sIIIHHHHIIQ8s"
assert struct.calcsize(HEADER_FMT) == 48

DIR_ENTRY_FMT = "<4sIQQQ"
assert struct.calcsize(DIR_ENTRY_FMT) == 32

META_REC_FMT = "<IHIHIHIIIHH2sBBBB3H2s"
assert struct.calcsize(META_REC_FMT) == 48


def load_jsonl_list(path: Path) -> List[dict]:
    out = []
    with path.open("r", encoding="utf-8") as f:
        for line in f:
            line = line.strip()
            if line:
                out.append(json.loads(line))
    return out


def load_jsonl_map(path: Path) -> Dict[str, dict]:
    out: Dict[str, dict] = {}
    if path and path.exists():
        for obj in load_jsonl_list(path):
            out[obj["id"]] = obj
    return out


def compute_notability(sitelinks: int, recent_views: int, max_sl: int) -> float:
    sl_term = math.log1p(max(sitelinks, 0)) / math.log1p(max(max_sl, 50))
    pv_term = min(1.0, math.log1p(max(recent_views, 0)) / math.log1p(3_000_000))
    return min(1.0, max(0.05, 0.78 * sl_term + 0.22 * pv_term))


def compute_acclaim(awards: int, award_tags: List[str], sitelinks: int, recent_views: int) -> float:
    """Razzie-free CC0 acclaim proxy using positive awards + prestigious award tags + sitelinks."""
    aw_term = min(1.0, math.log1p(max(awards, 0)) / math.log1p(12))
    prestige_bonus = min(0.15, 0.05 * len(award_tags))
    sl_term = min(1.0, math.log1p(max(sitelinks, 0)) / math.log1p(100))
    pv_term = min(0.08, 0.08 * (math.log1p(max(recent_views, 0)) / math.log1p(5_000_000)))
    return min(1.0, max(0.35, 0.42 + 0.33 * aw_term + prestige_bonus + 0.16 * sl_term + pv_term))


def infer_anime_film_flag(cat: dict) -> Tuple[bool, bool]:
    """Return (is_movie, is_series) for anime entries based on runtime, description, and Wikidata hints."""
    if cat["type"] == "movie":
        return True, False
    if cat["type"] == "series":
        return False, True
    desc = (cat.get("description") or "").lower()
    rt = int(cat.get("runtime") or 0)
    if "film" in desc or "movie" in desc or (rt >= 55 and "series" not in desc):
        return True, False
    return False, True


def build_meta_section(
    ordered_cats: List[dict],
    cards: Dict[str, dict],
) -> bytes:
    """Exact SPEC_V2.md §3.3 flat binary META section."""
    n = len(ordered_cats)
    max_sl = max((int(c.get("sitelinks") or 1) for c in ordered_cats), default=50)

    # Build shared why_tags dictionary (capped at 65,000 entries, top frequent tags kept)
    tag_counts: Counter = Counter()
    per_doc_tags: List[List[str]] = []
    for cat in ordered_cats:
        card = cards[cat["id"]]
        tags = []
        for t in (card.get("why_tags") or [])[:3]:
            ts = str(t).strip()[:32]
            if ts:
                tags.append(ts)
                tag_counts[ts] += 1
        per_doc_tags.append(tags)

    # Keep all unique tags up to 60,000 (sorted by frequency desc)
    vocab_tags = [t for t, _ in tag_counts.most_common(60_000)]
    tag_to_id = {t: i for i, t in enumerate(vocab_tags)}

    buf = bytearray()
    buf.extend(struct.pack("<H", len(vocab_tags)))
    for t in vocab_tags:
        tb = t.encode("utf-8")[:255]
        buf.append(len(tb))
        buf.extend(tb)

    string_pool = bytearray()
    records = bytearray()

    def intern_str(s: str) -> Tuple[int, int]:
        if not s:
            return 0, 0
        b = s.encode("utf-8")
        if len(b) > 65535:
            b = b[:65535]
        off = len(string_pool)
        string_pool.extend(b)
        return off, len(b)

    for i, cat in enumerate(ordered_cats):
        cid = cat["id"]
        card = cards[cid]
        id_off, id_len = intern_str(cid)
        title_off, title_len = intern_str(cat["title"])

        # Combine Wikidata alt_titles + LLM aliases_nicknames (deduped, '\x1f'-separated)
        alts = []
        seen_a = {cat["title"].lower().strip()}
        for a in (cat.get("alt_titles") or []) + (card.get("aliases_nicknames") or []):
            a_s = str(a).strip()
            al = a_s.lower()
            if a_s and al not in seen_a and len(a_s) <= 80:
                seen_a.add(al)
                alts.append(a_s)
                if len(alts) >= 10:
                    break
        alt_joined = "\x1f".join(alts)
        alt_off, alt_len = intern_str(alt_joined)

        tmdb_id = int(cat.get("tmdb_id") or 0)
        if tmdb_id < 0 or tmdb_id > 0xFFFFFFFF:
            tmdb_id = 0
        anilist_id = int(cat.get("anilist_id") or 0)
        if anilist_id < 0 or anilist_id > 0xFFFFFFFF:
            anilist_id = 0

        gmask = 0
        for g in (card.get("genres") or []):
            gmask |= GENRE_BIT.get(g, 0)

        year = int(cat.get("year") or 0)
        year = year if 0 <= year <= 65535 else 0
        runtime = int(cat.get("runtime") or 0)
        runtime = runtime if 0 <= runtime <= 65535 else 0

        cc = (cat.get("country") or "").upper().encode("ascii", "ignore")[:2]
        cc = cc.ljust(2, b"\x00")

        mtype = {"movie": 0, "series": 1, "anime": 2}.get(cat["type"], 0)
        is_mov, is_ser = infer_anime_film_flag(cat)
        cert = int(cat.get("cert_bucket") or 0) or int(card.get("cert_bucket") or 0)
        cert = max(0, min(5, cert))
        meta_flags = (META_FLAG_IS_MOVIE if is_mov else 0) | (META_FLAG_IS_SERIES if is_ser else 0) | ((cert & 0x07) << 2)

        sl = int(cat.get("sitelinks") or 0)
        rv = int(cat.get("recent_views") or 0)
        aw = int(cat.get("awards") or 0)
        aw_tags = list(dict.fromkeys((cat.get("award_tags") or []) + (card.get("award_tags") or [])))
        if aw == 0 and aw_tags:
            aw = len(aw_tags)
        notability = compute_notability(sl, rv, max_sl) if sl > 0 else float(cat.get("notability") or 0.5)
        acclaim = compute_acclaim(aw, aw_tags, sl, rv) if (sl > 0 or aw_tags) else float(cat.get("acclaim") or 0.55)
        acclaim_u8 = max(0, min(255, int(round(acclaim * 255.0))))
        notability_u8 = max(0, min(255, int(round(notability * 255.0))))

        wids = [tag_to_id.get(t, 0xFFFF) for t in per_doc_tags[i]]
        while len(wids) < 3:
            wids.append(0xFFFF)

        records.extend(
            struct.pack(
                META_REC_FMT,
                id_off, id_len,
                title_off, title_len,
                alt_off, alt_len,
                tmdb_id, anilist_id, gmask,
                year, runtime,
                cc, mtype, meta_flags,
                acclaim_u8, notability_u8,
                wids[0], wids[1], wids[2],
                b"\x00\x00",
            )
        )

    buf.extend(struct.pack("<I", len(string_pool)))
    buf.extend(string_pool)
    buf.extend(records)
    return bytes(buf)


def build_tone_section(ordered_cats: List[dict], tones: Dict[str, dict]) -> bytes:
    """Exact SPEC_V2.md §3.5: N × 32 bytes packed 4-bit nibbles (64 axes)."""
    n = len(ordered_cats)
    mat = np.zeros((n, 64), dtype=np.uint8)
    for i, cat in enumerate(ordered_cats):
        row = tones.get(cat["id"])
        if not row:
            continue
        vals = row.get("tones_u4") or []
        if len(vals) == 64:
            mat[i] = np.clip(np.asarray(vals, dtype=np.int32), 0, 15).astype(np.uint8)
    packed = ((mat[:, 0::2] << 4) | mat[:, 1::2]).astype(np.uint8)
    return packed.tobytes()


def build_phrase_lexicon(ordered_cats: List[dict], cards: Dict[str, dict]) -> Dict[str, str]:
    """Combine BASE_CANONICAL_PHRASES with high-value recurring multi-word tropes/studios/franchises."""
    lex = dict(BASE_CANONICAL_PHRASES)
    cand_counts: Counter = Counter()
    for cat in ordered_cats:
        card = cards[cat["id"]]
        for raw in (
            (card.get("tropes_idioms") or [])
            + (cat.get("studios") or [])
            + (cat.get("networks") or [])
            + (cat.get("award_tags") or [])
        ):
            norm = norm_title_v2(str(raw))
            parts = norm.split()
            if 2 <= len(parts) <= 3 and len(norm) <= 32:
                cand_counts[norm] += 1
    for phrase, cnt in cand_counts.most_common(1500):
        if cnt < 3 and len(ordered_cats) > 1000:
            break
        if phrase not in lex:
            lex[phrase] = phrase.replace(" ", "_")
    return lex


def build_bm25_section(
    ordered_cats: List[dict],
    cards: Dict[str, dict],
    sparse_weights: Optional[Dict[str, Dict[str, float]]] = None,
    max_df_ratio: float = 0.45,
) -> bytes:
    """
    Exact SPEC_V2.md §3.6: 3-field binary delta-varint CSR BM25F + canonical phrase lexicon.
    Fields:
      bit 0x20: title + alt_titles + aliases_nicknames
      bit 0x40: entities (cast, directors, creators, writers, studios, networks, franchises, awards)
      bit 0x80: body (premise, plot_hooks, tropes_idioms, vibe_tags, queries, settings, subjects, sparse expansion)
      Note: comparable_titles are EXCLUDED from BM25 to prevent cross-title pollution!
    """
    n = len(ordered_cats)
    phrase_lex = build_phrase_lexicon(ordered_cats, cards)

    doc_lens = np.zeros((n, 3), dtype=np.uint16)
    # term -> list of (doc_id, field_mask, w_q)
    postings: Dict[str, List[Tuple[int, int, int]]] = defaultdict(list)

    for i, cat in enumerate(ordered_cats):
        cid = cat["id"]
        card = cards[cid]

        # Field 0: Title + Alt titles + Aliases/Nicknames
        title_str = " ".join(
            [cat["title"]] + (cat.get("alt_titles") or []) + (card.get("aliases_nicknames") or [])
        )
        t_toks = bm25_tokenize_v2(title_str, phrase_lex)

        # Field 1: Entities (merge Wikidata + LLM card structured entities)
        ent_parts = (
            (cat.get("directors") or [])
            + (cat.get("creators") or [])
            + (card.get("directors_creators") or [])
            + (cat.get("cast") or [])
            + (card.get("cast") or [])
            + (cat.get("writers") or [])[:2]
            + (cat.get("studios") or [])
            + (cat.get("networks") or [])
            + (card.get("studios_networks") or [])
            + (cat.get("franchises") or [])
            + (card.get("franchises") or [])
            + (cat.get("award_tags") or [])
            + (card.get("award_tags") or [])
        )
        e_toks = bm25_tokenize_v2(" ".join(ent_parts), phrase_lex)

        # Field 2: Body (premise + plot_hooks + tropes + vibes + queries + locations + periods + subjects)
        # Deliberately excludes comparable_titles!
        body_parts = (
            [card.get("premise") or ""]
            + (card.get("plot_hooks") or [])
            + (card.get("tropes_idioms") or [])
            + (card.get("vibe_tags") or [])
            + (card.get("queries") or [])
            + (cat.get("locations") or [])
            + (card.get("locations") or [])
            + (cat.get("periods") or [])
            + (cat.get("subjects") or [])
            + (card.get("genres") or [])
        )
        b_toks = bm25_tokenize_v2(" ".join(body_parts), phrase_lex)

        doc_lens[i, 0] = min(65535, len(t_toks))
        doc_lens[i, 1] = min(65535, len(e_toks))
        doc_lens[i, 2] = min(65535, len(b_toks))

        c_t = Counter(t_toks)
        c_e = Counter(e_toks)
        c_b = Counter(b_toks)
        doc_terms: Set[str] = set(c_t) | set(c_e) | set(c_b)

        extra_sparse = sparse_weights.get(cid, {}) if sparse_weights else {}
        doc_terms |= set(extra_sparse)

        for term in doc_terms:
            fmask = 0
            eff_w = 0.0
            if term in c_t:
                fmask |= 0x20
                eff_w += float(c_t[term])
            if term in c_e:
                fmask |= 0x40
                eff_w += float(c_e[term])
            if term in c_b:
                fmask |= 0x80
                eff_w += float(c_b[term])
            if term in extra_sparse:
                fmask |= 0x80
                eff_w += float(extra_sparse[term])
            # SPEC_V2.md §3.6: w_q in 1..=31 where w = w_q / 4.0
            w_q = max(1, min(31, int(round(eff_w * 4.0))))
            postings[term].append((i, fmask, w_q))

    max_df = max(25, int(n * max_df_ratio))
    # Sort terms deterministically; prune overly generic unigrams (never prune canonical _ phrases!)
    kept_terms = sorted(
        k for k, v in postings.items() if ("_" in k) or (len(v) <= max_df)
    )

    avgdl = [
        float(doc_lens[:, 0].mean()) if n else 1.0,
        float(doc_lens[:, 1].mean()) if n else 1.0,
        float(doc_lens[:, 2].mean()) if n else 1.0,
    ]
    avgdl = [max(a, 1.0) for a in avgdl]

    buf = bytearray()
    buf.extend(struct.pack("<3f", avgdl[0], avgdl[1], avgdl[2]))
    buf.extend(doc_lens.astype("<u2").tobytes())

    # Phrase lexicon
    sorted_phrases = sorted(phrase_lex.items())
    buf.extend(struct.pack("<I", len(sorted_phrases)))
    for ph, tok in sorted_phrases:
        pb = ph.encode("utf-8")[:255]
        tb = tok.encode("utf-8")[:255]
        buf.append(len(pb))
        buf.extend(pb)
        buf.append(len(tb))
        buf.extend(tb)

    # Term dictionary + CSR postings
    n_terms = len(kept_terms)
    term_pool = bytearray()
    term_offsets = [0]
    idfs = np.empty(n_terms, dtype="<f4")
    posting_byte_offsets = [0]
    postings_stream = bytearray()

    for idx_t, term in enumerate(kept_terms):
        tb = term.encode("utf-8")
        term_pool.extend(tb)
        term_offsets.append(len(term_pool))

        pl = postings[term]
        df = len(pl)
        idfs[idx_t] = math.log(1.0 + (n - df + 0.5) / (df + 0.5))

        prev_doc = 0
        for doc_id, fmask, w_q in pl:
            delta = doc_id - prev_doc
            prev_doc = doc_id
            encode_uvarint(delta, postings_stream)
            postings_stream.append((fmask & 0xE0) | (w_q & 0x1F))
        posting_byte_offsets.append(len(postings_stream))

    buf.extend(struct.pack("<I", n_terms))
    buf.extend(struct.pack("<I", len(term_pool)))
    buf.extend(term_pool)
    buf.extend(np.asarray(term_offsets, dtype="<u4").tobytes())
    buf.extend(idfs.tobytes())
    buf.extend(np.asarray(posting_byte_offsets, dtype="<u4").tobytes())
    buf.extend(postings_stream)
    return bytes(buf)


def build_ents_section(ordered_cats: List[dict], cards: Dict[str, dict]) -> bytes:
    """
    Exact SPEC_V2.md §3.7: Compact Entity CSR table.
    entity_kinds: 0=cast, 1=director_creator, 2=studio_network, 3=franchise, 4=award
    """
    # (norm_name, kind) -> sorted set of doc_ids
    ent_docs: Dict[Tuple[str, int], Set[int]] = defaultdict(set)

    # Canonical alias expansions for famous studios/awards so exact span matches work naturally
    studio_aliases = {
        "a24 films": "a24",
        "studio ghibli": "studio ghibli",
        "pixar animation studios": "pixar",
        "home box office": "hbo",
        "mappa": "mappa",
        "kyoto animation": "kyoto animation",
        "blumhouse productions": "blumhouse",
        "walt disney animation studios": "disney",
        "marvel studios": "marvel",
        "warner bros pictures": "warner bros",
        "apple tv+": "apple tv",
    }

    # Filter out canonical genres/subgenres/generic nouns so they never pollute Entity CSR (eval catch #54)
    blocked_entities = {
        "action", "adventure", "animation", "comedy", "crime", "documentary",
        "drama", "family", "fantasy", "history", "horror", "music", "mystery",
        "romance", "sci fi", "science fiction", "thriller", "war", "western",
        "anime", "murder mystery", "romantic comedy", "dark comedy", "black comedy",
        "psychological thriller", "superhero", "noir", "film noir", "neo noir",
        "satire", "slasher", "romcom", "sitcom", "miniseries", "franchise",
        "television", "film", "movie", "series", "show", "cinema", "classic",
        "independent", "indie", "arthouse", "short", "anthology", "biopic",
        "musical", "sports", "supernatural", "dystopian", "cyberpunk", "steampunk",
        "time travel", "time loop", "heist", "revenge", "survival", "coming of age",
        "found family", "slow burn", "feel good", "cozy mystery", "space opera",
    }

    for i, cat in enumerate(ordered_cats):
        card = cards.get(cat["id"], {})
        for name in (cat.get("cast") or []) + (card.get("cast") or []):
            nn = norm_title_v2(name)
            if len(nn) >= 3 and nn not in blocked_entities:
                ent_docs[(nn, 0)].add(i)
        for name in (cat.get("directors") or []) + (cat.get("creators") or []) + (card.get("directors_creators") or []):
            nn = norm_title_v2(name)
            if len(nn) >= 3 and nn not in blocked_entities:
                ent_docs[(nn, 1)].add(i)
        for name in (cat.get("studios") or []) + (cat.get("networks") or []) + (card.get("studios_networks") or []):
            nn = norm_title_v2(name)
            if len(nn) >= 2 and nn not in blocked_entities:
                ent_docs[(nn, 2)].add(i)
                if nn in studio_aliases:
                    ent_docs[(studio_aliases[nn], 2)].add(i)
                # Also index short prefix before "pictures"/"productions"/"studios"/"entertainment"
                for suffix in (" productions", " pictures", " animation studios", " studios", " entertainment", " films"):
                    if nn.endswith(suffix) and len(nn) - len(suffix) >= 3:
                        short_nn = nn[:-len(suffix)].strip()
                        if short_nn not in blocked_entities:
                            ent_docs[(short_nn, 2)].add(i)
        for name in (cat.get("franchises") or []) + (card.get("franchises") or []):
            nn = norm_title_v2(name)
            if len(nn) >= 3 and nn not in blocked_entities:
                ent_docs[(nn, 3)].add(i)
        for name in (cat.get("award_tags") or []) + (card.get("award_tags") or []):
            nn = norm_title_v2(name)
            if len(nn) >= 3 and nn not in blocked_entities:
                ent_docs[(nn, 4)].add(i)

    # Prune singleton minor cast/studios ONLY if > 200k entities (at 40k titles ~55k entities fits easily)
    sorted_ents = sorted(ent_docs.items(), key=lambda kv: (kv[0][0], kv[0][1]))
    n_ents = len(sorted_ents)

    name_pool = bytearray()
    name_offsets = [0]
    entity_kinds = bytearray()
    doc_byte_offsets = [0]
    doc_stream = bytearray()

    for (nn, kind), doc_set in sorted_ents:
        nb = nn.encode("utf-8")
        name_pool.extend(nb)
        name_offsets.append(len(name_pool))
        entity_kinds.append(kind)
        prev = 0
        for did in sorted(doc_set):
            encode_uvarint(did - prev, doc_stream)
            prev = did
        doc_byte_offsets.append(len(doc_stream))

    buf = bytearray()
    buf.extend(struct.pack("<I", n_ents))
    buf.extend(struct.pack("<I", len(name_pool)))
    buf.extend(name_pool)
    buf.extend(np.asarray(name_offsets, dtype="<u4").tobytes())
    buf.extend(entity_kinds)
    buf.extend(np.asarray(doc_byte_offsets, dtype="<u4").tobytes())
    buf.extend(doc_stream)
    return bytes(buf)


def build_grph_section(
    n_docs: int,
    graph_npz_path: Path,
    max_k: int = 20,
) -> bytes:
    """Exact SPEC_V2.md §3.8: Precomputed Top-K Teacher kNN + franchise graph."""
    g = np.load(graph_npz_path)
    nbr_ids = g["neighbor_ids"]  # shape (N, K) int32 (-1 padded)
    nbr_sims = g["neighbor_sims"]  # shape (N, K) float32 [0..1]
    nbr_fr = g["same_franchise"]  # shape (N, K) uint8 (0 or 1)
    assert nbr_ids.shape[0] == n_docs, f"Graph N mismatch: {nbr_ids.shape[0]} vs {n_docs}"

    id_width = 2 if n_docs <= 65535 else 4
    row_offsets = [0]
    flat_ids = []
    flat_meta = bytearray()

    k_use = min(max_k, nbr_ids.shape[1])
    for i in range(n_docs):
        for j in range(k_use):
            nid = int(nbr_ids[i, j])
            if nid < 0 or nid >= n_docs or nid == i:
                continue
            sim_u7 = max(0, min(127, int(round(float(nbr_sims[i, j]) * 127.0))))
            fr_bit = 0x80 if int(nbr_fr[i, j]) else 0
            flat_ids.append(nid)
            flat_meta.append(fr_bit | sim_u7)
        row_offsets.append(len(flat_ids))

    buf = bytearray()
    buf.extend(struct.pack("<BB", id_width, k_use))
    buf.extend(np.asarray(row_offsets, dtype="<u4").tobytes())
    if id_width == 2:
        buf.extend(np.asarray(flat_ids, dtype="<u2").tobytes())
    else:
        buf.extend(np.asarray(flat_ids, dtype="<u4").tobytes())
    buf.extend(flat_meta)
    return bytes(buf)


def main():
    ap = argparse.ArgumentParser(description="Compile Polarity Smart Search v2 binary index (PSRC v2).")
    ap.add_argument("--catalog", type=Path, required=True)
    ap.add_argument("--cards", type=Path, required=True)
    ap.add_argument("--tones", type=Path, required=True)
    ap.add_argument("--doc-views", type=Path, required=True, help=".npy array shape (3, N, 128) float32")
    ap.add_argument("--graph", type=Path, required=True, help=".npz with neighbor_ids, neighbor_sims, same_franchise")
    ap.add_argument("--qenc", type=Path, required=True, help="Uncompressed QENC section payload (Tier 2A or 2B)")
    ap.add_argument("--encoder-kind", type=int, choices=[1, 2], required=True)
    ap.add_argument("--sparse-json", type=Path, default=None, help="Optional offline SPLADE/sparse expansion JSONL")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--zlib-level", type=int, default=6)
    args = ap.parse_args()

    t0 = time.perf_counter()
    catalog_list = load_jsonl_list(args.catalog)
    cards = load_jsonl_map(args.cards)
    tones = load_jsonl_map(args.tones)

    # Preserve EXACT catalog order matching doc_views & graph indices!
    ordered_cats = [c for c in catalog_list if c["id"] in cards]
    n_docs = len(ordered_cats)
    doc_views = np.load(args.doc_views)
    assert doc_views.shape == (3, n_docs, 128), f"doc_views shape {doc_views.shape} != (3, {n_docs}, 128)"

    sparse_weights = None
    if args.sparse_json and args.sparse_json.exists():
        sparse_weights = {}
        with args.sparse_json.open("r", encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    obj = json.loads(line)
                    sparse_weights[obj["id"]] = obj.get("terms") or {}

    print(f"Building PSRC v2 for {n_docs:,} titles (encoder_kind={args.encoder_kind})...", flush=True)

    meta_raw = build_meta_section(ordered_cats, cards)
    vecs_raw = b"".join(quantize_fwht_int4(doc_views[v])[0] for v in range(3))
    tone_raw = build_tone_section(ordered_cats, tones)
    bm25_raw = build_bm25_section(ordered_cats, cards, sparse_weights=sparse_weights)
    ents_raw = build_ents_section(ordered_cats, cards)
    grph_raw = build_grph_section(n_docs, args.graph, max_k=20)
    qenc_raw = args.qenc.read_bytes()

    # Validate QENC header matches encoder_kind
    q_kind, q_dim, q_vocab = struct.unpack("<HHI", qenc_raw[:8])
    assert q_kind == args.encoder_kind, f"QENC encoder_kind {q_kind} != {args.encoder_kind}"
    assert q_dim == 128, f"QENC out_dim {q_dim} != 128"

    # Section table: (tag, codec, raw_bytes)
    section_specs = [
        (b"META", 1, meta_raw),
        (b"VECS", 0, vecs_raw),
        (b"TONE", 1, tone_raw),
        (b"BM25", 1, bm25_raw),
        (b"ENTS", 1, ents_raw),
        (b"GRPH", 1, grph_raw),
        (b"QENC", 1, qenc_raw),
    ]

    stored_blobs: List[Tuple[bytes, int, bytes, int]] = []
    for tag, codec, raw_b in section_specs:
        stored = zlib.compress(raw_b, level=args.zlib_level) if codec == 1 else raw_b
        stored_blobs.append((tag, codec, stored, len(raw_b)))

    n_sections = len(stored_blobs)
    dir_offset = 48
    flags = FLAG_HAS_GRAPH | FLAG_HAS_ENTITIES | FLAG_HAS_WHY_TAGS | FLAG_FWHT_VECS
    header = struct.pack(
        HEADER_FMT,
        MAGIC,
        VERSION,
        flags,
        n_docs,
        128,   # view_dim
        3,     # n_views
        64,    # n_tones
        args.encoder_kind,
        n_sections,
        dir_offset,
        int(time.time()),
        b"\x00" * 8,
    )

    cur_off = dir_offset + n_sections * 32
    directory = bytearray()
    for tag, codec, stored, raw_len in stored_blobs:
        directory.extend(struct.pack(DIR_ENTRY_FMT, tag, codec, cur_off, len(stored), raw_len))
        cur_off += len(stored)

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("wb") as f:
        f.write(header)
        f.write(directory)
        for _, _, stored, _ in stored_blobs:
            f.write(stored)

    total_b = args.out.stat().st_size
    print(f"\nBuilt {args.out} ({total_b / 1e6:.2f} MB) for {n_docs:,} titles in {time.perf_counter()-t0:.2f}s")
    for tag, codec, stored, raw_len in stored_blobs:
        print(
            f"  {tag.decode():4s}: stored={len(stored)/1e6:6.2f} MB ({len(stored)/total_b*100:4.1f}%) | "
            f"raw={raw_len/1e6:6.2f} MB | codec={'zlib' if codec else 'raw'}"
        )


if __name__ == "__main__":
    main()
