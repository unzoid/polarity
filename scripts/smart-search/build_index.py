#!/usr/bin/env python3
"""
Phase 1, Step 4: Compile catalog.jsonl + cards.jsonl + tones.jsonl into a single
portable binary index (`polar-search-v1.bin`) ready for pure-Rust `crates/index`.

Binary layout (magic = b"PSRC", version = 1):
  [Header]  4s magic, I version, I n_titles, H dim, H n_tones,
            I meta_len, I vec_len, I tone_len, I bm25_len, I vocab_len
  [Meta]    zlib-compressed JSON array of compact title metadata records
  [Vecs]    n_titles * (dim/2) uint8 packed int4 + n_titles * float32 scales (132 B/title)
  [Tones]   n_titles * n_tones uint8 calibrated probabilities [0..255] (32 B/title)
  [BM25]    zlib-compressed JSON inverted index (avgdl, doc_lens, postings)
  [Vocab]   zlib-compressed binary: I tok_len + tokenizer.json + I vocab_size + int8 weights + float32 scales

Usage:
  python3 build_index.py --catalog catalog_test100.jsonl --cards cards_test100.jsonl \
                         --tones tones_test100.jsonl --out polar-search-test100.bin
"""

from __future__ import annotations

import argparse
import json
import math
import re
import struct
import time
import zlib
from collections import Counter, defaultdict
from pathlib import Path
from typing import Dict, List, Sequence, Tuple

import numpy as np
from huggingface_hub import hf_hub_download
from safetensors import safe_open
from tokenizers import Tokenizer

MAGIC = b"PSRC"
VERSION = 1
HEADER_FMT = "<4sIIHHIIIII"

CANONICAL_GENRES = [
    "Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary",
    "Drama", "Family", "Fantasy", "History", "Horror", "Music", "Mystery",
    "Romance", "Sci-Fi", "Thriller", "War", "Western",
]
GENRE_BIT = {g: 1 << i for i, g in enumerate(CANONICAL_GENRES)}

STOPWORDS = frozenset({
    "a", "an", "the", "and", "or", "but", "of", "in", "on", "at", "to", "for",
    "with", "about", "by", "from", "as", "is", "are", "was", "were", "be", "been",
    "it", "its", "this", "that", "these", "those", "i", "me", "my", "you", "your",
    "we", "they", "them", "something", "some", "any", "really", "very", "just",
    "want", "watch", "looking", "find", "give",
})


def bm25_tokenize(text: str) -> List[str]:
    out = []
    for t in re.findall(r"[a-z0-9]+", text.lower()):
        if len(t) <= 1 or t in STOPWORDS:
            continue
        if len(t) > 5 and t.endswith("ies"):
            t = t[:-3] + "y"
        elif len(t) > 5 and t.endswith("ing"):
            t = t[:-3]
        elif len(t) > 4 and t.endswith("s") and not t.endswith("ss"):
            t = t[:-1]
        out.append(t)
    return out


def load_jsonl_map(path: Path) -> Dict[str, dict]:
    out = {}
    if path and path.exists():
        with path.open("r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                obj = json.loads(line)
                out[obj["id"]] = obj
    return out


def load_static_mrl(repo_id: str, dim: int) -> Tuple[Tokenizer, bytes, np.ndarray, np.ndarray]:
    w_path = hf_hub_download(repo_id, "0_StaticEmbedding/model.safetensors")
    t_path = hf_hub_download(repo_id, "0_StaticEmbedding/tokenizer.json")
    tok_bytes = Path(t_path).read_bytes()
    tok = Tokenizer.from_file(t_path)
    tok.no_padding()
    tok.no_truncation()

    with safe_open(w_path, framework="numpy") as f:
        weights = f.get_tensor("embedding.weight")[:, :dim].astype(np.float32)

    scales = np.max(np.abs(weights), axis=1, keepdims=True)
    scales = np.where(scales == 0, 1.0, scales) / 127.0
    q_weights = np.clip(np.round(weights / scales), -127, 127).astype(np.int8)
    q_scales = scales.squeeze(1).astype(np.float32)
    return tok, tok_bytes, q_weights, q_scales


def encode_texts(tok: Tokenizer, q_weights: np.ndarray, q_scales: np.ndarray, texts: Sequence[str]) -> np.ndarray:
    dim = q_weights.shape[1]
    out = np.zeros((len(texts), dim), dtype=np.float32)
    for i, t in enumerate(texts):
        ids = tok.encode(t, add_special_tokens=False).ids
        if not ids:
            continue
        idx = np.asarray(ids, dtype=np.int32)
        vecs = q_weights[idx].astype(np.float32) * q_scales[idx, None]
        mean = vecs.mean(axis=0)
        norm = np.linalg.norm(mean)
        if norm > 1e-12:
            mean /= norm
        out[i] = mean
    return out


def pack_int4(vecs: np.ndarray) -> bytes:
    scales = np.max(np.abs(vecs), axis=1, keepdims=True)
    scales = np.where(scales == 0, 1.0, scales) / 7.0
    q = np.clip(np.round(vecs / scales), -7, 7).astype(np.int8)
    u = (q + 8).astype(np.uint8)
    packed = (u[:, 0::2] << 4) | u[:, 1::2]
    return packed.tobytes() + scales.squeeze(1).astype("<f4").tobytes()


def build_bm25_payload(docs: Sequence[str], max_df_ratio: float = 0.45) -> bytes:
    n = len(docs)
    doc_lens = []
    postings: Dict[str, List[int]] = defaultdict(list)  # flat [doc_id, tf, doc_id, tf, ...]
    for i, doc in enumerate(docs):
        toks = bm25_tokenize(doc)
        doc_lens.append(len(toks))
        for term, tf in Counter(toks).items():
            postings[term].append(i)
            postings[term].append(min(tf, 255))
    # Prune overly generic terms that appear in >45% of documents
    max_df = max(20, int(n * max_df_ratio))
    pruned = {k: v for k, v in postings.items() if (len(v) // 2) <= max_df}
    avgdl = sum(doc_lens) / n if n else 1.0
    payload = {
        "avgdl": round(avgdl, 3),
        "doc_lens": doc_lens,
        "postings": pruned,
    }
    return zlib.compress(json.dumps(payload, separators=(",", ":")).encode("utf-8"), level=6)


def compute_notability(sitelinks: int, max_sitelinks: int) -> float:
    if sitelinks <= 0:
        return 0.1
    return round(min(1.0, math.log1p(sitelinks) / math.log1p(max(max_sitelinks, 50))), 4)


def compute_acclaim(awards: int, sitelinks: int) -> float:
    # CC0 acclaim proxy from Wikidata awards + notability; runtime hydration refines with real ratings
    award_term = min(1.0, math.log1p(awards) / math.log1p(12))
    site_term = min(1.0, math.log1p(sitelinks) / math.log1p(100))
    return round(0.45 + 0.35 * award_term + 0.20 * site_term, 4)


def main():
    ap = argparse.ArgumentParser(description="Compile Polarity Smart Search binary index (polar-search-v1.bin).")
    ap.add_argument("--catalog", type=Path, required=True)
    ap.add_argument("--cards", type=Path, required=True)
    ap.add_argument("--tones", type=Path, default=None, help="Optional tones.jsonl from score_tones.py")
    ap.add_argument("--out", type=Path, default=Path(__file__).parent / "polar-search-v1.bin")
    ap.add_argument("--dim", type=int, default=256)
    ap.add_argument("--model", default="sentence-transformers/static-retrieval-mrl-en-v1")
    args = ap.parse_args()

    t0 = time.perf_counter()
    catalog = load_jsonl_map(args.catalog)
    cards = load_jsonl_map(args.cards)
    tones = load_jsonl_map(args.tones) if args.tones else {}

    ids = [cid for cid in catalog.keys() if cid in cards]
    if not ids:
        raise SystemExit("Error: no overlapping IDs between --catalog and --cards.")

    max_sl = max((catalog[cid].get("sitelinks") or 1) for cid in ids)
    n_tones = 32

    meta_rows = []
    doc_texts = []
    tone_mat = np.zeros((len(ids), n_tones), dtype=np.uint8)

    for idx, cid in enumerate(ids):
        cat = catalog[cid]
        card = cards[cid]
        genres = card.get("genres") or []
        gmask = 0
        for g in genres:
            gmask |= GENRE_BIT.get(g, 0)

        sl = int(cat.get("sitelinks") or 0)
        aw = int(cat.get("awards") or 0)
        notability = cat.get("notability") if cat.get("notability") is not None else compute_notability(sl, max_sl)
        acclaim = cat.get("acclaim") if cat.get("acclaim") is not None else compute_acclaim(aw, sl)

        meta_rows.append({
            "id": cid,
            "tmdb": cat.get("tmdb_id"),
            "anilist": cat.get("anilist_id"),
            "title": cat["title"],
            "type": cat["type"],
            "year": cat.get("year") or 0,
            "runtime": cat.get("runtime") or 0,
            "country": cat.get("country") or "",
            "gmask": gmask,
            "acclaim": round(float(acclaim), 3),
            "notability": round(float(notability), 3),
        })

        queries_str = "; ".join(card.get("queries") or [])
        creator = cat.get("director_or_creator") or ""
        doc_texts.append(
            f"{cat['title']} ({cat.get('year') or ''}). {cat['type']}. "
            f"By {creator}. Genres: {', '.join(genres)}. "
            f"{card['premise']} {card['vibe_card']} {queries_str}"
        )

        if cid in tones:
            probs = tones[cid].get("tones") or []
            if len(probs) == n_tones:
                tone_mat[idx] = np.clip(np.round(np.asarray(probs, dtype=np.float32) * 255.0), 0, 255).astype(np.uint8)
        elif isinstance(card.get("tones"), dict) and card["tones"]:
            from score_tones import TONE_AXES
            for ax_i, (ax_name, _) in enumerate(TONE_AXES):
                val = card["tones"].get(ax_name)
                if isinstance(val, (int, float)) and val > 0:
                    tone_mat[idx, ax_i] = int(round(min(1.0, max(0.0, float(val))) * 255.0))

    print(f"Encoding {len(ids)} titles with {args.model} (dim={args.dim})...", flush=True)
    tok, tok_bytes, q_weights, q_scales = load_static_mrl(args.model, args.dim)
    doc_vecs = encode_texts(tok, q_weights, q_scales, doc_texts)

    meta_blob = zlib.compress(json.dumps(meta_rows, separators=(",", ":")).encode("utf-8"), level=6)
    vec_blob = pack_int4(doc_vecs)
    tone_blob = tone_mat.tobytes()
    bm25_blob = build_bm25_payload(doc_texts)
    vocab_raw = (
        struct.pack("<I", len(tok_bytes))
        + tok_bytes
        + struct.pack("<I", q_weights.shape[0])
        + q_weights.tobytes()
        + q_scales.astype("<f4").tobytes()
    )
    vocab_blob = zlib.compress(vocab_raw, level=6)

    header = struct.pack(
        HEADER_FMT,
        MAGIC,
        VERSION,
        len(ids),
        args.dim,
        n_tones,
        len(meta_blob),
        len(vec_blob),
        len(tone_blob),
        len(bm25_blob),
        len(vocab_blob),
    )

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("wb") as f:
        f.write(header)
        f.write(meta_blob)
        f.write(vec_blob)
        f.write(tone_blob)
        f.write(bm25_blob)
        f.write(vocab_blob)

    total_mb = args.out.stat().st_size / 1e6
    dt = time.perf_counter() - t0
    print(f"\nBuilt {args.out} ({total_mb:.2f} MB) for {len(ids)} titles in {dt:.2f}s")
    print(
        f"  Sections: meta={len(meta_blob)/1e3:.1f}KB | int4_vecs={len(vec_blob)/1e3:.1f}KB | "
        f"tones={len(tone_blob)/1e3:.1f}KB | bm25={len(bm25_blob)/1e3:.1f}KB | vocab(zlib)={len(vocab_blob)/1e6:.2f}MB"
    )
    toned_count = int(np.sum(np.any(tone_mat > 0, axis=1)))
    print(f"  Titles with 32-axis Tone Vector: {toned_count}/{len(ids)}")


if __name__ == "__main__":
    main()
