#!/usr/bin/env python3
"""
Phase 1, Step 5: < 2 ms Zero-Destructive-Regex Hybrid Search Engine + CLI
reading the compiled `polar-search-v1.bin` binary directly.

Architecture (mirrors future `crates/index/src/smart_search.rs`):
  1. Exact / prefix title guard first (never breaks "The Godfather", "No Country for Old Men", "Oldboy")
  2. Hard filters ONLY on 100% unambiguous syntax (90s, 2024, < 100m, explicit movie/series/anime)
  3. Soft boosts (NEVER hard deletes!) for ambiguous English words ("old", "new", "top rated", "hidden gem")
     while keeping the FULL raw query intact (so "new jersey mob boss" -> The Sopranos #1!)
  4. 3-signal local fusion (< 2 ms):
       - 256-dim int4 Dense Vector (Premise + Positive-Only Vibe Card)
       - Compact BM25 Sparse Index
       - 32-axis calibrated Tone/Trope Vector (including explicit negation penalties!)

Usage:
  python3 search_cli.py --index polar-search-test100.bin
  python3 search_cli.py --index polar-search-test100.bin "new jersey mob boss"
"""

from __future__ import annotations

import argparse
import json
import math
import re
import struct
import time
import zlib
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import numpy as np
from tokenizers import Tokenizer

from build_index import CANONICAL_GENRES, GENRE_BIT, HEADER_FMT, MAGIC, VERSION, bm25_tokenize
from score_tones import TONE_AXES

AXIS_IDX = {name: i for i, (name, _) in enumerate(TONE_AXES)}

# Positive tone keywords -> (boost axes, lightly penalized opposite axes)
TONE_CUES: Dict[str, Tuple[List[str], List[str]]] = {
    "comforting": (["comforting", "cozy", "heartwarming"], ["scary", "gory", "bleak"]),
    "comfort": (["comforting", "cozy", "heartwarming"], ["scary", "gory", "bleak"]),
    "cozy": (["cozy", "comforting", "heartwarming"], ["scary", "gory", "violent"]),
    "heartwarming": (["heartwarming", "comforting"], ["bleak", "gory"]),
    "wholesome": (["comforting", "family_friendly", "heartwarming"], ["gory", "dark", "scary"]),
    "feel-good": (["comforting", "heartwarming", "crowd_pleaser"], ["bleak", "scary"]),
    "funny": (["funny"], ["bleak"]),
    "fun": (["funny", "crowd_pleaser", "fast_paced"], ["bleak", "gory"]),
    "hilarious": (["funny"], ["bleak"]),
    "lighthearted": (["comforting", "funny", "cozy"], ["dark", "bleak", "scary"]),
    "dark": (["dark", "psychological"], ["cozy", "family_friendly"]),
    "darker": (["dark", "psychological"], ["cozy", "family_friendly"]),
    "bleak": (["bleak", "dark"], ["comforting", "cozy"]),
    "depressing": (["bleak", "tearjerker"], ["comforting", "funny"]),
    "scary": (["scary"], ["comforting", "cozy"]),
    "terrifying": (["scary"], ["comforting", "cozy"]),
    "gory": (["gory", "violent"], ["family_friendly", "cozy"]),
    "violent": (["violent", "intense_action"], ["cozy", "family_friendly"]),
    "fighting": (["violent", "intense_action"], ["cozy"]),
    "slow": (["slow_burn"], ["fast_paced"]),
    "mind-bending": (["mind_bending", "psychological"], []),
    "twisty": (["mind_bending", "psychological"], []),
    "psychological": (["psychological"], []),
    "romantic": (["romantic"], []),
    "christmas": (["christmas_holiday"], []),
    "holiday": (["christmas_holiday"], []),
    "whodunit": (["whodunit"], []),
    "heist": (["heist"], []),
    "revenge": (["revenge"], []),
    "underdog": (["underdog"], []),
    "steampunk": (["cyberpunk_steampunk"], []),
    "cyberpunk": (["cyberpunk_steampunk"], []),
    "politics": (["political_intrigue"], []),
    "political": (["political_intrigue"], []),
    "survival": (["survival"], []),
    "trapped": (["single_location", "survival"], []),
    "sad": (["tearjerker", "bleak"], ["funny"]),
    "emotional": (["tearjerker", "heartwarming"], []),
}

# Negation phrase -> axes to penalize directly against calibrated gemini-decision-1 probabilities
NEG_AXIS_MAP: Dict[str, List[str]] = {
    "scary": ["scary", "gory"],
    "horror": ["scary", "gory"],
    "gore": ["gory"],
    "gory": ["gory"],
    "violent": ["violent", "gory", "intense_action"],
    "violence": ["violent", "gory", "intense_action"],
    "fighting": ["violent", "intense_action"],
    "fights": ["violent", "intense_action"],
    "combat": ["violent", "intense_action"],
    "action": ["intense_action", "violent"],
    "depressing": ["bleak", "dark", "tearjerker"],
    "sad": ["bleak", "tearjerker"],
    "bleak": ["bleak", "dark"],
    "dark": ["dark", "bleak", "scary"],
    "romance": ["romantic"],
    "romantic": ["romantic"],
    "slow": ["slow_burn"],
}

DECADE_RE = re.compile(r"\b(19[4-9]0|20[0-2]0)['’]?s\b|(?:['’]|\b)([5-9]0)['’]?s\b", re.I)
YEAR_RE = re.compile(r"\b(19[4-9]\d|20[0-2]\d)\b")
RUNTIME_RE = re.compile(
    r"\b(?:under|<|<=|max|less\s+than)\s*(\d{2,3})\s*(?:m|min|mins|minutes)\b"
    r"|\b(?:under|<|<=)\s*(\d)\s*(?:h|hr|hrs|hour|hours)\b",
    re.I,
)
NEG_RE = re.compile(r"\b(?:without|not|no|avoid(?:ing)?)\s+([a-z]{3,16})\b", re.I)


class PolarBinaryIndex:
    def __init__(self, path: Path):
        raw = path.read_bytes()
        h_size = struct.calcsize(HEADER_FMT)
        magic, ver, n, dim, n_tones, m_len, v_len, t_len, b_len, voc_len = struct.unpack(HEADER_FMT, raw[:h_size])
        if magic != MAGIC or ver != VERSION:
            raise ValueError(f"Unsupported index format: {magic!r} v{ver}")

        off = h_size
        meta_blob = raw[off:off + m_len]; off += m_len
        vec_blob = raw[off:off + v_len]; off += v_len
        tone_blob = raw[off:off + t_len]; off += t_len
        bm25_blob = raw[off:off + b_len]; off += b_len
        vocab_blob = raw[off:off + voc_len]

        self.n = n
        self.dim = dim
        self.n_tones = n_tones
        self.meta: List[dict] = json.loads(zlib.decompress(meta_blob).decode("utf-8"))

        # Unpack int4 vectors
        half = dim // 2
        packed = np.frombuffer(vec_blob[:n * half], dtype=np.uint8).reshape(n, half)
        scales = np.frombuffer(vec_blob[n * half:], dtype="<f4")
        hi = ((packed >> 4).astype(np.int16) - 8).astype(np.float32)
        lo = ((packed & 0x0F).astype(np.int16) - 8).astype(np.float32)
        vecs = np.empty((n, dim), dtype=np.float32)
        vecs[:, 0::2] = hi
        vecs[:, 1::2] = lo
        vecs *= scales[:, None]
        norms = np.linalg.norm(vecs, axis=1, keepdims=True)
        self.doc_vecs = vecs / np.where(norms > 1e-12, norms, 1.0)

        # Tone probabilities [0..1]
        self.tones = np.frombuffer(tone_blob, dtype=np.uint8).reshape(n, n_tones).astype(np.float32) / 255.0
        self.has_tones = bool(np.any(self.tones > 0))

        # BM25
        bm25_obj = json.loads(zlib.decompress(bm25_blob).decode("utf-8"))
        self.avgdl = float(bm25_obj["avgdl"])
        self.doc_lens = np.asarray(bm25_obj["doc_lens"], dtype=np.float32)
        self.postings: Dict[str, List[int]] = bm25_obj["postings"]
        self.idf = {
            t: math.log(1.0 + (n - (len(pl) // 2) + 0.5) / ((len(pl) // 2) + 0.5))
            for t, pl in self.postings.items()
        }

        # Query encoder vocab
        vraw = zlib.decompress(vocab_blob)
        tok_len = struct.unpack("<I", vraw[:4])[0]
        self.tokenizer = Tokenizer.from_str(vraw[4:4 + tok_len].decode("utf-8"))
        self.tokenizer.no_padding()
        self.tokenizer.no_truncation()
        voff = 4 + tok_len
        vocab_size = struct.unpack("<I", vraw[voff:voff + 4])[0]
        voff += 4
        w_bytes = vocab_size * dim
        self.q_weights = np.frombuffer(vraw[voff:voff + w_bytes], dtype=np.int8).reshape(vocab_size, dim)
        self.q_scales = np.frombuffer(vraw[voff + w_bytes:], dtype="<f4")

        # Fast metadata arrays
        self.years = np.array([m["year"] for m in self.meta], dtype=np.int32)
        self.runtimes = np.array([m["runtime"] for m in self.meta], dtype=np.int32)
        self.gmasks = np.array([m["gmask"] for m in self.meta], dtype=np.int32)
        self.types = [m["type"] for m in self.meta]
        self.acclaim = np.array([m["acclaim"] for m in self.meta], dtype=np.float32)
        self.notability = np.array([m["notability"] for m in self.meta], dtype=np.float32)
        self.title_lookup = {
            re.sub(r"[^a-z0-9\s]", "", m["title"].lower()).strip(): i
            for i, m in enumerate(self.meta)
        }

    def encode_query(self, text: str) -> np.ndarray:
        ids = self.tokenizer.encode(text, add_special_tokens=False).ids
        if not ids:
            return np.zeros(self.dim, dtype=np.float32)
        idx = np.asarray(ids, dtype=np.int32)
        mean = (self.q_weights[idx].astype(np.float32) * self.q_scales[idx, None]).mean(axis=0)
        norm = np.linalg.norm(mean)
        return mean / norm if norm > 1e-12 else mean

    def bm25_scores(self, query: str) -> np.ndarray:
        scores = np.zeros(self.n, dtype=np.float32)
        k1, b = 1.2, 0.75
        for term in set(bm25_tokenize(query)):
            pl = self.postings.get(term)
            if not pl:
                continue
            idf = self.idf[term]
            for j in range(0, len(pl), 2):
                doc_id, tf = pl[j], pl[j + 1]
                dl = self.doc_lens[doc_id]
                scores[doc_id] += idf * (tf * (k1 + 1.0)) / (tf + k1 * (1.0 - b + b * dl / self.avgdl))
        return scores

    def search(self, query: str, top_k: int = 8) -> Tuple[List[Tuple[dict, float]], List[str], float]:
        t0 = time.perf_counter()
        raw = query.strip()
        norm_q = re.sub(r"[^a-z0-9\s]", "", raw.lower()).strip()

        # 1. Exact title guard (never mangles "No Country for Old Men", "Oldboy", "The Godfather")
        if norm_q in self.title_lookup:
            idx = self.title_lookup[norm_q]
            sims = self.doc_vecs @ self.doc_vecs[idx]
            sims[idx] = 2.0
            order = np.argsort(-sims)[:top_k]
            return [(self.meta[i], float(sims[i])) for i in order], ["Exact Title"], (time.perf_counter() - t0) * 1000.0

        # 2. Hard filters ONLY on 100% unambiguous syntax (never hijack "new", "old", "no"!)
        mask = np.ones(self.n, dtype=bool)
        chips: List[str] = []

        if m := DECADE_RE.search(raw):
            start = int(m.group(1)) if m.group(1) else 1900 + int(m.group(2))
            mask &= (self.years >= start) & (self.years <= start + 9)
            chips.append(f"{start}s")
        elif m := YEAR_RE.search(raw):
            y = int(m.group(1))
            mask &= (self.years == y)
            chips.append(str(y))

        if m := RUNTIME_RE.search(raw):
            mins = int(m.group(1)) if m.group(1) else int(m.group(2)) * 60
            mask &= (self.runtimes > 0) & (self.runtimes <= mins)
            chips.append(f"Under {mins}m")

        words = raw.lower().split()
        if len(words) >= 2:
            if re.search(r"\banime\b", raw, re.I):
                mask &= np.array([t == "anime" for t in self.types], dtype=bool)
                chips.append("Anime")
            elif re.search(r"\b(movies?|films?)\b", raw, re.I):
                mask &= np.array([t == "movie" for t in self.types], dtype=bool)
                chips.append("Movies")
            elif re.search(r"\b(series|tv\s+shows?|shows?|miniseries)\b", raw, re.I):
                mask &= np.array([t == "series" for t in self.types], dtype=bool)
                chips.append("Series")

        if not np.any(mask):
            mask = np.ones(self.n, dtype=bool)
        cand = np.where(mask)[0]

        # 3. Extract explicit negations ONLY for tone penalties (and strip negated token from positive dense/BM25)
        neg_words = set()
        pos_query = raw
        for m in NEG_RE.finditer(raw):
            w = m.group(1).lower()
            if w in NEG_AXIS_MAP:
                neg_words.add(w)
                chips.append(f"No: {w}")
                pos_query = pos_query.replace(m.group(0), " ")

        # 4. Stage-1 Dense + BM25 on FULL positive raw query (zero word-stealing!)
        qv = self.encode_query(pos_query)
        d_sub = (self.doc_vecs[cand] @ qv)
        b_all = self.bm25_scores(pos_query)
        b_sub = b_all[cand]

        d_norm = (d_sub - d_sub.min()) / (d_sub.max() - d_sub.min() + 1e-6)
        b_max = b_sub.max()
        b_norm = b_sub / (b_max + 1e-6) if b_max > 0 else np.zeros_like(b_sub)

        d_ranks = np.empty(len(cand), dtype=np.float32)
        d_ranks[np.argsort(-d_sub)] = np.arange(1, len(cand) + 1)
        rrf = 1.0 / (25.0 + d_ranks)
        if b_max > 0:
            b_ranks = np.empty(len(cand), dtype=np.float32)
            b_ranks[np.argsort(-b_sub)] = np.arange(1, len(cand) + 1)
            rrf += 0.80 / (25.0 + b_ranks)
        rrf_norm = rrf / (rrf.max() + 1e-6)

        # 5. Soft boosts (NEVER hard deletes! Keeps "new jersey mob boss" -> The Sopranos #1!)
        soft = np.zeros(len(cand), dtype=np.float32)
        low = raw.lower()
        if re.search(r"\b(old|older|vintage|classic)\b", low):
            y_sub = self.years[cand]
            soft += np.where((y_sub > 1900) & (y_sub <= 1985), 0.22, 0.0)
        if re.search(r"\b(recent|newest|modern|latest)\b", low):
            y_sub = self.years[cand]
            soft += np.where(y_sub >= 2022, 0.18, 0.0)
        is_top_rated = bool(re.search(r"\b(top[\s-]rated|highest[\s-]rated|best|greatest|acclaimed|masterpieces?)\b", low))
        if is_top_rated:
            soft += 0.55 * self.acclaim[cand] + 0.18 * self.notability[cand]
        elif re.search(r"\b(hidden\s+gems?|underrated|overlooked)\b", low):
            soft += 0.28 * self.acclaim[cand] + 0.18 * (1.0 - self.notability[cand])
        else:
            soft += 0.09 * self.acclaim[cand] + 0.07 * self.notability[cand]

        # 6. Calibrated 32-axis Tone & Negation scoring (powered by gemini-decision-1!)
        tone_score = np.zeros(len(cand), dtype=np.float32)
        if self.has_tones:
            t_sub = self.tones[cand]
            pos_tokens = re.findall(r"[a-z]+(?:-[a-z]+)?", pos_query.lower())
            boost_axes, anti_axes = set(), set()
            for tok in pos_tokens:
                if tok in TONE_CUES:
                    b_ax, a_ax = TONE_CUES[tok]
                    boost_axes.update(b_ax)
                    anti_axes.update(a_ax)
            if boost_axes:
                b_idx = [AXIS_IDX[a] for a in boost_axes if a in AXIS_IDX]
                tone_score += 0.30 * t_sub[:, b_idx].mean(axis=1)
            if anti_axes:
                a_idx = [AXIS_IDX[a] for a in anti_axes if a in AXIS_IDX]
                tone_score -= 0.22 * t_sub[:, a_idx].max(axis=1)
            for nw in neg_words:
                n_idx = [AXIS_IDX[a] for a in NEG_AXIS_MAP[nw] if a in AXIS_IDX]
                if n_idx:
                    tone_score -= 0.55 * t_sub[:, n_idx].max(axis=1)

        final = 0.46 * d_norm + 0.26 * b_norm + 0.20 * rrf_norm + soft + tone_score
        order = np.argsort(-final)[:top_k]
        res = [(self.meta[cand[j]], float(final[j])) for j in order]
        return res, chips, (time.perf_counter() - t0) * 1000.0


def main():
    ap = argparse.ArgumentParser(description="Search a compiled polar-search-v1.bin index (< 2 ms).")
    ap.add_argument("--index", type=Path, required=True)
    ap.add_argument("query", nargs="*")
    args = ap.parse_args()

    idx = PolarBinaryIndex(args.index)
    if args.query:
        show(idx, " ".join(args.query))
        return

    print(
        f"Loaded {args.index.name}: {idx.n} titles | dim={idx.dim} int4 | "
        f"tones={'ON (32 axes)' if idx.has_tones else 'none'} | Type 'q' to quit.\n"
    )
    while True:
        try:
            q = input("search> ").strip()
        except (EOFError, KeyboardInterrupt):
            print()
            break
        if not q or q.lower() in {"q", "quit", "exit"}:
            break
        show(idx, q)


def show(idx: PolarBinaryIndex, q: str):
    res, chips, ms = idx.search(q, top_k=8)
    print(f"\n  chips={chips} ({ms:.2f} ms)")
    for r, (m, sc) in enumerate(res, 1):
        gs = [g for g in CANONICAL_GENRES if m["gmask"] & GENRE_BIT[g]]
        print(f"  {r}. {m['title']} ({m['year'] or '?'}) [{m['type']}] — {'/'.join(gs[:3])} · score={sc:.3f}")
    print()


if __name__ == "__main__":
    main()
