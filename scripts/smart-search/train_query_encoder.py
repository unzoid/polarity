#!/usr/bin/env python3
"""
Smart Search v2 — Step 4: 100% Apache-2.0 Open-Weights GPU Teacher Encoding,
Top-20 Full-Dim Teacher kNN + Franchise Graph, and Apache-2.0 -> Apache-2.0
Tier 2A & Tier 2B Query Encoder Distillation on CUDA (RTX 3060 Ti, `SPEC_V2.md` §3.9).

Zero Google/Vertex or proprietary embedding APIs are used anywhere:
  - Teacher: `Qwen/Qwen3-Embedding-0.6B` (Apache-2.0, 1024d fp16 on RTX 3060 Ti)
  - Base WordPiece vocab: `bert-base-uncased` (Apache-2.0) pruned to 16,384 ASCII domain tokens
  - Student Tier 2A (`encoder_kind=1`): 16,384 WordPiece + 2,000 domain phrases + SIF weights
  - Student Tier 2B (`encoder_kind=2`): Pre-LN `L=3, H=256, FFN=1024, Heads=4, MaxSeq=32, OutDim=128`
    int8 quantized Transformer matching `SPEC_V2.md` §3.9 Branch B byte-for-byte!

Produces:
  1. `<prefix>_doc_views_128.npy` : (3, N, 128) float32 teacher 3-view embeddings (plot, vibe, queries)
  2. `<prefix>_graph.npz`         : Top-20 full-1024d teacher kNN + Wikidata/card franchise graph
  3. `<prefix>_qenc_tier2a.bin`   : Uncompressed QENC payload (`encoder_kind=1`)
  4. `<prefix>_qenc_tier2b.bin`   : Uncompressed QENC payload (`encoder_kind=2`)
  5. `<prefix>_ref_vecs.json`     : Pure-NumPy quantized reference query vectors (after FWHT_128)
"""

from __future__ import annotations

import argparse
import json
import math
import os
import random
import re
import struct
import time
import zlib
from collections import Counter, defaultdict
from pathlib import Path
from typing import Dict, List, Optional, Sequence, Tuple

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from transformers import AutoModel, AutoTokenizer

from common_v2 import (
    BASE_CANONICAL_PHRASES,
    TONE_AXES_64,
    TONE_AXIS_INDEX,
    diacritic_fold,
    fwht_128,
    norm_title_v2,
)

QUERY_INSTRUCT = (
    "Instruct: Given a movie, TV series, or anime search query, retrieve relevant titles matching the plot, mood, constraints, or entities.\nQuery: "
)

PARITY_TEST_QUERIES = [
    "movies like inception but funnier",
    "like studio ghibli but darker",
    "eat the rich satire",
    "cozy 90s romance not sad",
    "a24 slow burn horror",
    "girl moves to a new town and discovers spirit bathhouse",
    "astronaut stranded alone on mars growing potatoes",
    "leonardo dicaprio thriller",
    "shingeki no kyojin",
    "funny horror movie not gory",
    "unreliable narrator plot twist",
    "new jersey mob boss",
    "christmas movie not scary",
    "existential crisis animated movie",
    "palme dor winning movies",
    "short sci-fi movie under 100 minutes",
]


def load_jsonl_list(path: Path) -> List[dict]:
    out = []
    with path.open("r", encoding="utf-8") as f:
        for line in f:
            if line.strip():
                out.append(json.loads(line))
    return out


def load_jsonl_map(path: Path) -> Dict[str, dict]:
    return {r["id"]: r for r in load_jsonl_list(path)} if path and path.exists() else {}


# ---------------------------------------------------------------------------
# 1. Compact 16,384-token Domain WordPiece Vocab (Apache-2.0 bert-base-uncased)
# ---------------------------------------------------------------------------

def load_base_bert_vocab() -> Dict[str, int]:
    """Load Apache-2.0 bert-base-uncased WordPiece vocab from local polar-search-v1.bin or HF."""
    candidates = [
        Path(os.environ.get("LOCALAPPDATA", "")) / "app.getpolar.desktop" / "polar-search-v1.bin",
        Path(__file__).parent / "polar-search-v1.bin",
    ]
    for p in candidates:
        if p.is_file():
            raw = p.read_bytes()
            fmt = "<4sIIHHIIIII"
            hs = struct.calcsize(fmt)
            magic, ver, n, dim, nt, m_len, v_len, t_len, b_len, voc_len = struct.unpack(fmt, raw[:hs])
            if magic == b"PSRC" and ver == 1:
                off = hs + m_len + v_len + t_len + b_len
                vraw = zlib.decompress(raw[off:off + voc_len])
                tok_len = struct.unpack("<I", vraw[:4])[0]
                tok_json = json.loads(vraw[4:4 + tok_len].decode("utf-8"))
                return dict(tok_json["model"]["vocab"])
    return dict(AutoTokenizer.from_pretrained("bert-base-uncased").get_vocab())


class CompactWordPiece:
    """Matches Rust WordPiece in SPEC_V2.md §3.9 verbatim."""

    def __init__(self, tokens: List[str], unk_id: int = 0, cls_id: int = 1, sep_id: int = 2):
        self.tokens = tokens
        self.vocab = {t: i for i, t in enumerate(tokens)}
        self.unk_id = unk_id
        self.cls_id = cls_id
        self.sep_id = sep_id

    def encode_raw(self, text: str) -> List[int]:
        s = diacritic_fold(text)
        ids: List[int] = []
        for word in re.findall(r"[a-z0-9]+|[^\s\w]", s):
            if word in self.vocab:
                ids.append(self.vocab[word])
                continue
            start = 0
            sub: List[int] = []
            bad = False
            while start < len(word):
                end = len(word)
                cur = None
                while start < end:
                    piece = word[start:end] if start == 0 else ("##" + word[start:end])
                    if piece in self.vocab:
                        cur = self.vocab[piece]
                        break
                    end -= 1
                if cur is None:
                    bad = True
                    break
                sub.append(cur)
                start = end
            if bad:
                ids.append(self.unk_id)
            else:
                ids.extend(sub)
        return ids

    def encode_transformer(self, text: str, max_seq: int = 32, use_cls_sep: bool = True) -> List[int]:
        raw = self.encode_raw(text)
        if use_cls_sep:
            body = raw[: max(0, max_seq - 2)]
            return [self.cls_id] + body + [self.sep_id]
        return raw[:max_seq] or [self.unk_id]

    def serialize_vocab_table(self) -> bytes:
        pool = bytearray()
        offsets = [0]
        for t in self.tokens:
            tb = t.encode("utf-8")
            pool.extend(tb)
            offsets.append(len(pool))
        return (
            struct.pack("<IIII", self.unk_id, self.cls_id, self.sep_id, len(pool))
            + bytes(pool)
            + np.asarray(offsets, dtype="<u4").tobytes()
        )


def build_domain_wordpiece_vocab(corpus_texts: Sequence[str], vocab_size: int = 16384) -> CompactWordPiece:
    bert_vocab = load_base_bert_vocab()
    clean_bert = {
        tok for tok in bert_vocab
        if not (tok.startswith("[") and tok.endswith("]")) and all(32 <= ord(c) < 127 for c in tok)
    }

    full_list = ["[UNK]", "[CLS]", "[SEP]"] + sorted(clean_bert)
    full_wp = CompactWordPiece(full_list, 0, 1, 2)

    mandatory = ["[UNK]", "[CLS]", "[SEP]"]
    seen = set(mandatory)
    for ch in "abcdefghijklmnopqrstuvwxyz0123456789-_'/.,:;!?&+()\"":
        for cand in (ch, "##" + ch):
            if cand in clean_bert and cand not in seen:
                mandatory.append(cand)
                seen.add(cand)

    freq: Counter = Counter()
    step = max(1, len(corpus_texts) // 120_000)
    for txt in corpus_texts[::step]:
        for tid in full_wp.encode_raw(txt[:240]):
            tok = full_list[tid]
            if tok in clean_bert:
                freq[tok] += 1

    ordered = list(mandatory)
    for tok, _ in freq.most_common():
        if tok not in seen:
            ordered.append(tok)
            seen.add(tok)
            if len(ordered) >= vocab_size:
                break

    if len(ordered) < vocab_size:
        for tok, _ in sorted(bert_vocab.items(), key=lambda kv: kv[1]):
            if tok in clean_bert and tok not in seen:
                ordered.append(tok)
                seen.add(tok)
                if len(ordered) >= vocab_size:
                    break

    return CompactWordPiece(ordered[:vocab_size], unk_id=0, cls_id=1, sep_id=2)


# ---------------------------------------------------------------------------
# 2. Apache-2.0 GPU Teacher (`Qwen/Qwen3-Embedding-0.6B`) + 3-View Builder
# ---------------------------------------------------------------------------

def build_three_views(cat: dict, card: dict, tone_row: Optional[dict]) -> Tuple[str, str, str]:
    title = cat["title"]
    yr = cat.get("year") or ""
    mtype = cat["type"]
    genres = ", ".join(card.get("genres") or [])
    locs = ", ".join(list(dict.fromkeys((cat.get("locations") or []) + (card.get("locations") or [])))[:4])
    pers = ", ".join((cat.get("periods") or [])[:2])
    subs = ", ".join((cat.get("subjects") or [])[:5])
    hooks = "; ".join((card.get("plot_hooks") or [])[:5])

    # View 0: Plot & Setting
    v_plot = f"{title} ({yr}) [{mtype}]. {card.get('premise', '')}"
    if hooks:
        v_plot += f" Plot hooks: {hooks}."
    if locs or pers:
        v_plot += f" Setting: {locs} {pers}."
    if subs:
        v_plot += f" Subjects: {subs}."

    # View 1: Vibe, Mood, Tropes, Aesthetic, Studio, Awards
    vibes = ", ".join((card.get("vibe_tags") or [])[:8])
    tropes = ", ".join((card.get("tropes_idioms") or [])[:8])
    orgs = ", ".join(list(dict.fromkeys((cat.get("studios") or []) + (cat.get("networks") or []) + (card.get("studios_networks") or [])))[:3])
    awards = ", ".join(list(dict.fromkeys((cat.get("award_tags") or []) + (card.get("award_tags") or [])))[:4])
    top_tones = []
    if tone_row and len(tone_row.get("tones_u4") or []) == 64:
        tv = tone_row["tones_u4"]
        ranked = sorted([(tv[i], TONE_AXES_64[i].replace("_", " ")) for i in range(64) if tv[i] >= 9], reverse=True)
        top_tones = [name for _, name in ranked[:8]]
    v_vibe = f"{title} [{mtype}]. Genres: {genres}. Vibe: {vibes}. Tropes: {tropes}."
    if top_tones:
        v_vibe += f" Tone: {', '.join(top_tones)}."
    if orgs:
        v_vibe += f" Studio: {orgs}."
    if awards:
        v_vibe += f" Awards: {awards}."

    # View 2: Natural Queries, Entities & Aliases
    alts = ", ".join(list(dict.fromkeys((cat.get("alt_titles") or []) + (card.get("aliases_nicknames") or [])))[:6])
    dirs = ", ".join(list(dict.fromkeys((cat.get("directors") or []) + (cat.get("creators") or []) + (card.get("directors_creators") or [])))[:3])
    cast = ", ".join(list(dict.fromkeys((cat.get("cast") or []) + (card.get("cast") or [])))[:5])
    queries = "; ".join((card.get("queries") or [])[:10])
    v_queries = f"{title}"
    if alts:
        v_queries += f" ({alts})"
    v_queries += f" [{mtype}, {yr}]."
    if dirs:
        v_queries += f" Directed/created by {dirs}."
    if cast:
        v_queries += f" Starring {cast}."
    if queries:
        v_queries += f" Queries: {queries}"
    return v_plot, v_vibe, v_queries


class Apache2TeacherEncoder:
    """Local GPU fp16 encoder for Apache-2.0 `Qwen/Qwen3-Embedding-0.6B` (or MIT `BAAI/bge-m3`)."""

    def __init__(self, model_name: str = "Qwen/Qwen3-Embedding-0.6B", device: str = "cuda"):
        self.model_name = model_name
        self.device = device
        self.is_qwen = "qwen" in model_name.lower()
        print(f"Loading Apache-2.0 Teacher: {model_name} on {device}...", flush=True)
        self.tok = AutoTokenizer.from_pretrained(model_name, padding_side="left" if self.is_qwen else "right")
        self.model = AutoModel.from_pretrained(
            model_name,
            torch_dtype=torch.float16 if device == "cuda" else torch.float32,
        ).to(device)
        self.model.eval()

    @torch.inference_mode()
    def encode(
        self,
        texts: Sequence[str],
        cache_path: Optional[Path] = None,
        batch_size: int = 128,
        max_len: int = 144,
        is_query: bool = False,
    ) -> np.ndarray:
        n = len(texts)
        if cache_path and cache_path.exists():
            arr = np.load(cache_path)
            if arr.shape[0] == n:
                print(f"  Loaded cached Apache-2.0 teacher embeddings {cache_path} {arr.shape}", flush=True)
                return arr

        prefixed = [QUERY_INSTRUCT + t for t in texts] if (is_query and self.is_qwen) else list(texts)
        order = sorted(range(n), key=lambda i: len(prefixed[i]))
        out = None
        t0 = time.perf_counter()
        for start in range(0, n, batch_size):
            b_idx = order[start:start + batch_size]
            b_txt = [prefixed[i] for i in b_idx]
            enc = self.tok(
                b_txt, padding=True, truncation=True, max_length=max_len, return_tensors="pt"
            ).to(self.device)
            hidden = self.model(**enc).last_hidden_state
            emb = hidden[:, -1, :] if self.is_qwen else hidden[:, 0, :]
            emb = F.normalize(emb.float(), p=2, dim=-1).cpu().numpy()
            if out is None:
                out = np.empty((n, emb.shape[1]), dtype=np.float32)
            out[b_idx] = emb
            if (start // batch_size) % 80 == 0 and start > 0:
                rate = start / max(time.perf_counter() - t0, 0.1)
                print(f"    encoded {start:,}/{n:,} ({rate:.0f} txt/s)", flush=True)
        print(f"  Encoded {n:,} texts -> {out.shape} in {time.perf_counter()-t0:.1f}s", flush=True)
        if cache_path:
            cache_path.parent.mkdir(parents=True, exist_ok=True)
            np.save(cache_path, out)
        return out


def fit_projection_128(doc_views_full: np.ndarray) -> Tuple[np.ndarray, np.ndarray]:
    flat = doc_views_full.reshape(-1, doc_views_full.shape[-1])
    step = max(1, flat.shape[0] // 60_000)
    sub = flat[::step].astype(np.float64)
    mean = sub.mean(axis=0)
    centered = sub - mean
    cov = (centered.T @ centered) / max(1, len(centered) - 1)
    eigvals, eigvecs = np.linalg.eigh(cov)
    top_idx = np.argsort(eigvals)[::-1][:128]
    proj = eigvecs[:, top_idx].astype(np.float32)
    explained = float(eigvals[top_idx].sum() / max(eigvals.sum(), 1e-12))
    print(f"  Centered PCA {flat.shape[-1]}d -> 128d retains {explained*100:.1f}% variance.", flush=True)
    return mean.astype(np.float32), proj


def apply_projection_128(vecs: np.ndarray, mean: np.ndarray, proj: np.ndarray) -> np.ndarray:
    z = (vecs - mean) @ proj
    norms = np.linalg.norm(z, axis=-1, keepdims=True)
    return (z / np.where(norms > 1e-12, norms, 1.0)).astype(np.float32)


# ---------------------------------------------------------------------------
# 3. Full-1024d Teacher kNN + Franchise Graph on GPU
# ---------------------------------------------------------------------------

def build_teacher_knn_graph(
    doc_views_full: np.ndarray,
    ordered_cats: List[dict],
    cards: Dict[str, dict],
    top_k: int = 20,
    device: str = "cuda",
) -> Tuple[np.ndarray, np.ndarray, np.ndarray]:
    n = len(ordered_cats)
    blend = 0.40 * doc_views_full[0] + 0.40 * doc_views_full[1] + 0.20 * doc_views_full[2]
    norms = np.linalg.norm(blend, axis=1, keepdims=True)
    blend = (blend / np.where(norms > 1e-12, norms, 1.0)).astype(np.float32)

    qid_to_idx: Dict[str, int] = {c["qid"]: i for i, c in enumerate(ordered_cats) if c.get("qid")}
    fr_groups: Dict[str, List[int]] = defaultdict(list)
    title_to_idx: Dict[str, int] = {}
    for i, c in enumerate(ordered_cats):
        title_to_idx.setdefault(norm_title_v2(c["title"]), i)
        for fq in (c.get("franchise_qids") or []):
            fr_groups[fq].append(i)
        for fn in (c.get("franchises") or []) + (cards[c["id"]].get("franchises") or []):
            nf = norm_title_v2(fn)
            if len(nf) >= 3:
                fr_groups[f"name:{nf}"].append(i)

    franchise_edges: Dict[int, set] = defaultdict(set)
    for members in fr_groups.values():
        if 2 <= len(members) <= 60:
            for a in members:
                for b in members:
                    if a != b:
                        franchise_edges[a].add(b)
    for i, c in enumerate(ordered_cats):
        for sq in (c.get("sequel_qids") or []):
            j = qid_to_idx.get(sq)
            if j is not None and j != i:
                franchise_edges[i].add(j)
                franchise_edges[j].add(i)

    comp_edges: Dict[int, set] = defaultdict(set)
    for i, c in enumerate(ordered_cats):
        for ct in (cards[c["id"]].get("comparable_titles") or []):
            j = title_to_idx.get(norm_title_v2(ct))
            if j is not None and j != i:
                comp_edges[i].add(j)

    k_cand = min(max(top_k + 8, 32), n - 1)
    nbr_ids = np.full((n, top_k), -1, dtype=np.int32)
    nbr_sims = np.zeros((n, top_k), dtype=np.float32)
    same_fr = np.zeros((n, top_k), dtype=np.uint8)

    t0 = time.perf_counter()
    X = torch.from_numpy(blend).to(device=device, dtype=torch.float16 if device == "cuda" else torch.float32)
    Xt = X.T.contiguous()
    chunk = 2048
    for s in range(0, n, chunk):
        e = min(n, s + chunk)
        sims_blk = (X[s:e] @ Xt).float()
        ar = torch.arange(e - s, device=device)
        sims_blk[ar, ar + s] = -2.0
        vals, idxs = torch.topk(sims_blk, k=k_cand, dim=1)
        vals_np = vals.cpu().numpy()
        idxs_np = idxs.cpu().numpy()

        for r in range(e - s):
            doc_i = s + r
            fr_set = franchise_edges.get(doc_i, set())
            cmp_set = comp_edges.get(doc_i, set())
            merged: Dict[int, Tuple[float, int]] = {}
            for c_id, sim in zip(idxs_np[r], vals_np[r]):
                cid_int = int(c_id)
                is_f = 1 if cid_int in fr_set else 0
                boost = 0.08 if cid_int in cmp_set else 0.0
                merged[cid_int] = (min(1.0, max(0.0, float(sim) + boost)), is_f)
            for fid in list(fr_set)[:6]:
                if fid not in merged:
                    merged[fid] = (min(1.0, max(0.35, float(np.dot(blend[doc_i], blend[fid])))), 1)
            ranked = sorted(merged.items(), key=lambda kv: (-kv[1][1] * 0.12 - kv[1][0]))[:top_k]
            for pos, (nid, (sc, is_f)) in enumerate(ranked):
                nbr_ids[doc_i, pos] = nid
                nbr_sims[doc_i, pos] = sc
                same_fr[doc_i, pos] = is_f

    print(f"  Built Top-{top_k} Full-Dim Teacher kNN + franchise graph for {n:,} titles in {time.perf_counter()-t0:.2f}s", flush=True)
    return nbr_ids, nbr_sims, same_fr


# ---------------------------------------------------------------------------
# 4. Self-Contained Training Query Generator (Card Queries + Deterministic Tone Contrasts)
# ---------------------------------------------------------------------------

def build_training_queries(
    ordered_cats: List[dict],
    cards: Dict[str, dict],
    tones: Dict[str, dict],
    seed: int = 42,
) -> Tuple[List[str], List[int], List[List[int]]]:
    """Assemble training queries strictly from our own catalog/cards + deterministic tone contrasts."""
    rng = random.Random(seed)
    queries: List[str] = []
    pos_idxs: List[int] = []
    neg_lists: List[List[int]] = []

    for i, c in enumerate(ordered_cats):
        card = cards[c["id"]]
        for q in (card.get("queries") or [])[:8]:
            qs = str(q).strip()
            if qs:
                queries.append(qs)
                pos_idxs.append(i)
                neg_lists.append([])
        for hk in (card.get("plot_hooks") or [])[:3]:
            hks = str(hk).strip()
            if hks:
                queries.append(hks)
                pos_idxs.append(i)
                neg_lists.append([])
        for tr in (card.get("tropes_idioms") or [])[:2]:
            trs = str(tr).strip()
            g0 = (card.get("genres") or [""])[0].lower()
            if trs and g0:
                queries.append(f"{trs} {g0}")
                pos_idxs.append(i)
                neg_lists.append([])
        # Entity + genre/vibe templates
        dirs = list(dict.fromkeys((c.get("directors") or []) + (c.get("creators") or []) + (card.get("directors_creators") or [])))[:1]
        cast = list(dict.fromkeys((c.get("cast") or []) + (card.get("cast") or [])))[:2]
        orgs = list(dict.fromkeys((c.get("studios") or []) + (c.get("networks") or []) + (card.get("studios_networks") or [])))[:1]
        g0 = (card.get("genres") or [""])[0].lower()
        for ent in (dirs + cast + orgs)[:3]:
            if ent and g0:
                queries.append(f"{ent} {g0} {c['type']}")
                pos_idxs.append(i)
                neg_lists.append([])

    # Deterministic zero-cost tone-contrastive hard negatives using calibrated 64-axis Snap tones
    by_genre: Dict[str, List[int]] = defaultdict(list)
    for i, c in enumerate(ordered_cats):
        if c["id"] not in tones:
            continue
        for g in (cards[c["id"]].get("genres") or []):
            by_genre[g].append(i)

    contrast_templates = [
        ("cozy {g} not scary", "cozy", "scary"),
        ("comforting {g} without violence", "comforting", "violent"),
        ("funny {g} not gory", "funny", "gory"),
        ("lighthearted {g} not depressing", "heartwarming", "bleak"),
        ("dark {g} not scary", "dark", "scary"),
        ("thrilling {g} without romance", "fast_paced", "romantic"),
        ("slow burn {g} not gory", "slow_burn", "gory"),
        ("family friendly {g} not scary", "family_friendly", "scary"),
        ("mind bending {g} not bleak", "mind_bending", "bleak"),
        ("cozy anime without fighting", "cozy", "violent"),
    ]
    det_added = 0
    for g, g_idxs in by_genre.items():
        if len(g_idxs) < 8:
            continue
        for tmpl, req_ax, forb_ax in contrast_templates:
            req_i = TONE_AXIS_INDEX[req_ax]
            forb_i = TONE_AXIS_INDEX[forb_ax]
            is_anime = tmpl.startswith("cozy anime")
            pool = [idx for idx in g_idxs if (ordered_cats[idx]["type"] == "anime" if is_anime else True)]
            pos_list = [idx for idx in pool if tones[ordered_cats[idx]["id"]]["tones_u4"][req_i] >= 9 and tones[ordered_cats[idx]["id"]]["tones_u4"][forb_i] <= 2]
            neg_list = [idx for idx in pool if tones[ordered_cats[idx]["id"]]["tones_u4"][forb_i] >= 10]
            if not pos_list or not neg_list:
                continue
            q_text = tmpl.format(g=g.lower())
            rng.shuffle(pos_list)
            for pid in pos_list[: min(80, len(pos_list))]:
                negs = rng.sample(neg_list, min(3, len(neg_list)))
                queries.append(q_text)
                pos_idxs.append(pid)
                neg_lists.append([n for n in negs if n != pid])
                det_added += 1

    print(f"  Built {len(queries):,} training queries (incl. {det_added:,} deterministic tone-contrastive triplets).", flush=True)
    return queries, pos_idxs, neg_lists


# ---------------------------------------------------------------------------
# 5. Tier 2A: Domain-Distilled Static + Phrase + SIF (`encoder_kind=1`)
# ---------------------------------------------------------------------------

def build_tier2a_phrase_list(ordered_cats: List[dict], cards: Dict[str, dict], max_phrases: int = 2000) -> List[str]:
    phrases = list(BASE_CANONICAL_PHRASES.keys())
    seen = set(phrases)
    cnt: Counter = Counter()
    for c in ordered_cats:
        card = cards[c["id"]]
        for raw in (
            (card.get("tropes_idioms") or [])
            + (c.get("studios") or []) + (c.get("networks") or []) + (card.get("studios_networks") or [])
            + (c.get("directors") or []) + (card.get("directors_creators") or [])
        ):
            nm = norm_title_v2(str(raw))
            if 2 <= len(nm.split()) <= 3 and len(nm) <= 32 and nm not in seen:
                cnt[nm] += 1
    for ph, _ in cnt.most_common(max_phrases - len(phrases)):
        phrases.append(ph)
        seen.add(ph)
    return phrases


def tokenize_tier2a(text: str, wp: CompactWordPiece, phrase_to_id: Dict[str, int]) -> List[int]:
    s = diacritic_fold(text)
    words = re.findall(r"[a-z0-9]+", s)
    ids: List[int] = []
    i = 0
    n = len(words)
    while i < n:
        matched = False
        for span in (3, 2):
            if i + span <= n:
                cand = " ".join(words[i:i + span])
                pid = phrase_to_id.get(cand)
                if pid is not None:
                    ids.append(pid)
                    i += span
                    matched = True
                    break
        if not matched:
            ids.extend(wp.encode_raw(words[i]))
            i += 1
    return ids or [wp.unk_id]


def train_and_export_tier2a(
    wp: CompactWordPiece,
    phrases: List[str],
    queries: List[str],
    teacher_q_128: np.ndarray,
    pos_idxs: List[int],
    doc_views_128: np.ndarray,
    out_path: Path,
    tok_init_128: Optional[np.ndarray] = None,
    epochs: int = 12,
    batch_size: int = 512,
    emb_bits: int = 8,
    device: str = "cuda",
) -> None:
    V = len(wp.tokens)
    phrase_to_id = {ph: V + i for i, ph in enumerate(phrases)}
    n_total = V + len(phrases)
    print(f"\n=== Training Tier 2A (CUDA Static+Phrase+SIF: V={V:,}+{len(phrases):,}, {epochs} epochs) ===", flush=True)

    tok_seqs = [tokenize_tier2a(q, wp, phrase_to_id) for q in queries]
    tf_cnt: Counter = Counter()
    total_toks = 0
    for seq in tok_seqs:
        tf_cnt.update(seq)
        total_toks += len(seq)
    sif_init = np.ones(n_total, dtype=np.float32)
    a = 1e-3
    for tid, c in tf_cnt.items():
        sif_init[tid] = a / (a + c / max(total_toks, 1))

    max_len = 24
    N = len(tok_seqs)
    id_mat = np.zeros((N, max_len), dtype=np.int64)
    mask_mat = np.zeros((N, max_len), dtype=np.float32)
    for i, seq in enumerate(tok_seqs):
        L = min(len(seq), max_len)
        id_mat[i, :L] = seq[:L]
        mask_mat[i, :L] = 1.0

    # Warm-start from weighted average of Teacher query vectors
    acc_w = np.zeros((n_total, 128), dtype=np.float32)
    acc_c = np.zeros(n_total, dtype=np.float32)
    for i, seq in enumerate(tok_seqs):
        tv = teacher_q_128[i]
        for tid in seq:
            acc_w[tid] += tv
            acc_c[tid] += 1.0
    # Warm-start unseen tokens from Apache-2.0 Teacher per-token embeddings, seen tokens from query average
    w_init = np.random.default_rng(42).standard_normal((n_total, 128)).astype(np.float32) * 0.03
    if tok_init_128 is not None and tok_init_128.shape == (V, 128):
        w_init[:V] = tok_init_128
    seen_m = acc_c > 0
    w_init[seen_m] = acc_w[seen_m] / acc_c[seen_m, None]

    emb_w = nn.Parameter(torch.from_numpy(w_init).to(device))
    sif_log = nn.Parameter(torch.log(torch.from_numpy(sif_init).to(device).clamp(min=1e-3)))
    opt = torch.optim.AdamW([emb_w, sif_log], lr=1.2e-2, weight_decay=1e-4)

    tq_t = torch.from_numpy(teacher_q_128).to(device)
    dv_t = torch.from_numpy(doc_views_128).to(device)
    pos_t = torch.tensor(pos_idxs, dtype=torch.long, device=device)
    id_t = torch.from_numpy(id_mat)
    mk_t = torch.from_numpy(mask_mat)

    t0 = time.perf_counter()
    for ep in range(epochs):
        perm = torch.randperm(N)
        cos_sum = 0.0
        steps = 0
        for s in range(0, N, batch_size):
            b = perm[s:s + batch_size]
            b_ids = id_t[b].to(device, non_blocking=True)
            b_mk = mk_t[b].to(device, non_blocking=True)
            b_tq = tq_t[b]
            b_pos = pos_t[b]

            w_tok = torch.exp(sif_log)[b_ids] * b_mk
            pooled = F.normalize((emb_w[b_ids] * w_tok.unsqueeze(-1)).sum(dim=1), p=2, dim=-1)
            cos_t = (pooled * b_tq).sum(dim=-1)
            loss_cos = (1.0 - cos_t).mean()

            b_dv = dv_t[:, b_pos, :]
            logits_3 = torch.einsum("bd,vkd->vbk", pooled, b_dv)
            logits = (torch.logsumexp(logits_3 * 5.0, dim=0) / 5.0) * 20.0
            loss_nce = F.cross_entropy(logits, torch.arange(len(b), device=device))

            loss = loss_cos + 0.4 * loss_nce
            opt.zero_grad(set_to_none=True)
            loss.backward()
            opt.step()
            cos_sum += float(cos_t.mean().item())
            steps += 1
        if (ep + 1) % max(1, epochs // 4) == 0 or ep == epochs - 1:
            print(f"  [2A] epoch {ep+1}/{epochs} | teacher_cos={cos_sum/max(steps,1):.4f} | {time.perf_counter()-t0:.1f}s", flush=True)

    W = emb_w.detach().cpu().numpy().astype(np.float32)
    sif = torch.exp(sif_log).detach().cpu().numpy().astype(np.float32)

    if emb_bits == 8:
        sc = np.max(np.abs(W), axis=1)
        sc = np.where(sc < 1e-9, 1.0, sc) / 127.0
        q_bytes = np.clip(np.round(W / sc[:, None]), -127, 127).astype(np.int8).tobytes()
    else:
        sc = np.max(np.abs(W), axis=1)
        sc = np.where(sc < 1e-9, 1.0, sc) / 7.0
        q = np.clip(np.round(W / sc[:, None]), -7, 7).astype(np.int8)
        u = (q + 8).astype(np.uint8)
        q_bytes = ((u[:, 0::2] << 4) | u[:, 1::2]).tobytes()
    sc = sc.astype("<f4")

    ph_pool = bytearray()
    ph_off = [0]
    for ph in phrases:
        pb = ph.encode("utf-8")
        ph_pool.extend(pb)
        ph_off.append(len(ph_pool))

    blob = bytearray()
    blob.extend(struct.pack("<HHI8s", 1, 128, V, b"\x00" * 8))
    blob.extend(wp.serialize_vocab_table())
    blob.extend(struct.pack("<II", len(phrases), len(ph_pool)))
    blob.extend(ph_pool)
    blob.extend(np.asarray(ph_off, dtype="<u4").tobytes())
    blob.extend(struct.pack("<B3s", emb_bits, b"\x00\x00\x00"))
    blob.extend(sif.astype("<f4").tobytes())
    blob.extend(q_bytes)
    blob.extend(sc.tobytes())

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(bytes(blob))
    print(f"  Exported Tier 2A QENC -> {out_path} ({len(blob)/1e6:.2f} MB raw)", flush=True)


# ---------------------------------------------------------------------------
# 6. Tier 2B: Pre-LN Distilled Query Transformer (`encoder_kind=2`, SPEC_V2 §3.9)
# ---------------------------------------------------------------------------

class PreLNBlock(nn.Module):
    def __init__(self, hidden: int = 256, ffn_dim: int = 1024, n_heads: int = 4, ln_eps: float = 1e-5):
        super().__init__()
        self.hidden = hidden
        self.n_heads = n_heads
        self.head_dim = hidden // n_heads
        self.ln1 = nn.LayerNorm(hidden, eps=ln_eps)
        self.wq = nn.Linear(hidden, hidden)
        self.wk = nn.Linear(hidden, hidden)
        self.wv = nn.Linear(hidden, hidden)
        self.wo = nn.Linear(hidden, hidden)
        self.ln2 = nn.LayerNorm(hidden, eps=ln_eps)
        self.w1 = nn.Linear(hidden, ffn_dim)
        self.w2 = nn.Linear(ffn_dim, hidden)

    def forward(self, x: torch.Tensor, attn_mask: torch.Tensor) -> torch.Tensor:
        B, S, H = x.shape
        h1 = self.ln1(x)
        q = self.wq(h1).view(B, S, self.n_heads, self.head_dim).transpose(1, 2)
        k = self.wk(h1).view(B, S, self.n_heads, self.head_dim).transpose(1, 2)
        v = self.wv(h1).view(B, S, self.n_heads, self.head_dim).transpose(1, 2)
        scores = torch.matmul(q, k.transpose(-2, -1)) * (1.0 / math.sqrt(self.head_dim))
        scores = scores.masked_fill(~attn_mask[:, None, None, :], -1e4)
        probs = F.softmax(scores, dim=-1)
        ctx = torch.matmul(probs, v).transpose(1, 2).contiguous().view(B, S, H)
        x = x + self.wo(ctx)
        h2 = self.ln2(x)
        x = x + self.w2(F.gelu(self.w1(h2), approximate="tanh"))
        return x


class DistilledQueryTransformer(nn.Module):
    """EXACT SPEC_V2.md §3.9 Branch B architecture."""

    def __init__(
        self,
        vocab_size: int = 16384,
        n_layers: int = 3,
        hidden: int = 256,
        ffn_dim: int = 1024,
        n_heads: int = 4,
        max_seq: int = 32,
        out_dim: int = 128,
        ln_eps: float = 1e-5,
    ):
        super().__init__()
        self.vocab_size = vocab_size
        self.n_layers = n_layers
        self.hidden = hidden
        self.ffn_dim = ffn_dim
        self.n_heads = n_heads
        self.max_seq = max_seq
        self.out_dim = out_dim
        self.ln_eps = ln_eps

        self.tok_emb = nn.Embedding(vocab_size, hidden)
        self.pos_emb = nn.Parameter(torch.randn(max_seq, hidden) * 0.02)
        self.emb_ln = nn.LayerNorm(hidden, eps=ln_eps)
        self.layers = nn.ModuleList([PreLNBlock(hidden, ffn_dim, n_heads, ln_eps) for _ in range(n_layers)])
        self.final_ln = nn.LayerNorm(hidden, eps=ln_eps)
        self.proj = nn.Linear(hidden, out_dim)

    def forward(self, input_ids: torch.Tensor, attn_mask: torch.Tensor) -> torch.Tensor:
        B, S = input_ids.shape
        x = self.tok_emb(input_ids) + self.pos_emb[:S].unsqueeze(0)
        x = self.emb_ln(x)
        for layer in self.layers:
            x = layer(x, attn_mask)
        x = self.final_ln(x)
        m = attn_mask.unsqueeze(-1).to(x.dtype)
        pooled = (x * m).sum(dim=1) / m.sum(dim=1).clamp(min=1.0)
        return F.normalize(self.proj(pooled), p=2, dim=-1)


def _pack_i8_linear(lin: nn.Linear) -> Tuple[bytes, np.ndarray, np.ndarray, np.ndarray]:
    W = lin.weight.detach().cpu().numpy().astype(np.float32)
    b = lin.bias.detach().cpu().numpy().astype("<f4")
    sc = np.max(np.abs(W), axis=1)
    sc = np.where(sc < 1e-9, 1.0, sc) / 127.0
    wi8 = np.clip(np.round(W / sc[:, None]), -127, 127).astype(np.int8)
    sc32 = sc.astype("<f4")
    return wi8.tobytes() + sc32.tobytes() + b.tobytes(), wi8, sc32, b


def export_tier2b_and_ref(
    model: DistilledQueryTransformer,
    wp: CompactWordPiece,
    out_path: Path,
    emb_bits: int = 8,
) -> dict:
    model.eval()
    V = model.vocab_size
    blob = bytearray()
    blob.extend(struct.pack("<HHI8s", 2, model.out_dim, V, b"\x00" * 8))
    blob.extend(wp.serialize_vocab_table())
    blob.extend(
        struct.pack(
            "<HHHHHBBf",
            model.n_layers, model.hidden, model.ffn_dim, model.n_heads,
            model.max_seq, emb_bits, 1, model.ln_eps,
        )
    )
    ref = {
        "n_layers": model.n_layers, "hidden": model.hidden, "ffn_dim": model.ffn_dim,
        "n_heads": model.n_heads, "max_seq": model.max_seq, "out_dim": model.out_dim,
        "ln_eps": model.ln_eps, "layers": [],
    }
    te = model.tok_emb.weight.detach().cpu().numpy().astype(np.float32)
    if emb_bits == 8:
        ts = np.max(np.abs(te), axis=1)
        ts = np.where(ts < 1e-9, 1.0, ts) / 127.0
        te_q = np.clip(np.round(te / ts[:, None]), -127, 127).astype(np.int8)
        blob.extend(te_q.tobytes())
        ref["tok_emb_f"] = te_q.astype(np.float32) * ts[:, None].astype(np.float32)
    else:
        ts = np.max(np.abs(te), axis=1)
        ts = np.where(ts < 1e-9, 1.0, ts) / 7.0
        te_q = np.clip(np.round(te / ts[:, None]), -7, 7).astype(np.int8)
        u = (te_q + 8).astype(np.uint8)
        blob.extend(((u[:, 0::2] << 4) | u[:, 1::2]).tobytes())
        ref["tok_emb_f"] = te_q.astype(np.float32) * ts[:, None].astype(np.float32)
    blob.extend(ts.astype("<f4").tobytes())

    pe = model.pos_emb.detach().cpu().numpy().astype("<f4"); blob.extend(pe.tobytes()); ref["pos_emb"] = pe
    ew = model.emb_ln.weight.detach().cpu().numpy().astype("<f4"); eb = model.emb_ln.bias.detach().cpu().numpy().astype("<f4")
    blob.extend(ew.tobytes()); blob.extend(eb.tobytes()); ref["emb_ln"] = (ew, eb)

    for lay in model.layers:
        l1w = lay.ln1.weight.detach().cpu().numpy().astype("<f4"); l1b = lay.ln1.bias.detach().cpu().numpy().astype("<f4")
        blob.extend(l1w.tobytes()); blob.extend(l1b.tobytes())
        bq, wq_i, wq_s, wq_b = _pack_i8_linear(lay.wq); blob.extend(bq)
        bk, wk_i, wk_s, wk_b = _pack_i8_linear(lay.wk); blob.extend(bk)
        bv, wv_i, wv_s, wv_b = _pack_i8_linear(lay.wv); blob.extend(bv)
        bo, wo_i, wo_s, wo_b = _pack_i8_linear(lay.wo); blob.extend(bo)
        l2w = lay.ln2.weight.detach().cpu().numpy().astype("<f4"); l2b = lay.ln2.bias.detach().cpu().numpy().astype("<f4")
        blob.extend(l2w.tobytes()); blob.extend(l2b.tobytes())
        b1, w1_i, w1_s, w1_b = _pack_i8_linear(lay.w1); blob.extend(b1)
        b2, w2_i, w2_s, w2_b = _pack_i8_linear(lay.w2); blob.extend(b2)
        ref["layers"].append({
            "ln1": (l1w, l1b), "wq": (wq_i, wq_s, wq_b), "wk": (wk_i, wk_s, wk_b),
            "wv": (wv_i, wv_s, wv_b), "wo": (wo_i, wo_s, wo_b),
            "ln2": (l2w, l2b), "w1": (w1_i, w1_s, w1_b), "w2": (w2_i, w2_s, w2_b),
        })

    flw = model.final_ln.weight.detach().cpu().numpy().astype("<f4"); flb = model.final_ln.bias.detach().cpu().numpy().astype("<f4")
    blob.extend(flw.tobytes()); blob.extend(flb.tobytes()); ref["final_ln"] = (flw, flb)
    pw = model.proj.weight.detach().cpu().numpy().astype("<f4"); pb = model.proj.bias.detach().cpu().numpy().astype("<f4")
    blob.extend(pw.tobytes()); blob.extend(pb.tobytes()); ref["proj"] = (pw, pb)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(bytes(blob))
    print(f"  Exported Tier 2B QENC -> {out_path} ({len(blob)/1e6:.2f} MB raw)", flush=True)
    return ref


def ref_tier2b_encode_numpy(ref: dict, wp: CompactWordPiece, query: str) -> np.ndarray:
    ids = wp.encode_transformer(query, max_seq=ref["max_seq"], use_cls_sep=True)
    S = len(ids)
    H = ref["hidden"]
    nh = ref["n_heads"]
    hd = H // nh
    eps = np.float32(ref["ln_eps"])

    def ln(x, w, b):
        mu = x.mean(axis=-1, keepdims=True)
        var = ((x - mu) ** 2).mean(axis=-1, keepdims=True)
        return (x - mu) / np.sqrt(var + eps) * w + b

    def lin_i8(x, spec):
        wi, ws, b = spec
        return x @ (wi.astype(np.float32) * ws[:, None]).T + b

    x = ref["tok_emb_f"][ids] + ref["pos_emb"][:S]
    x = ln(x, *ref["emb_ln"])
    for lay in ref["layers"]:
        h1 = ln(x, *lay["ln1"])
        Q = lin_i8(h1, lay["wq"]).reshape(S, nh, hd)
        K = lin_i8(h1, lay["wk"]).reshape(S, nh, hd)
        V = lin_i8(h1, lay["wv"]).reshape(S, nh, hd)
        ctx = np.zeros((S, H), dtype=np.float32)
        sc = np.float32(1.0 / math.sqrt(hd))
        for h in range(nh):
            scores = (Q[:, h, :] @ K[:, h, :].T) * sc
            scores -= scores.max(axis=-1, keepdims=True)
            ex = np.exp(scores)
            probs = ex / ex.sum(axis=-1, keepdims=True)
            ctx[:, h * hd:(h + 1) * hd] = probs @ V[:, h, :]
        x = x + lin_i8(ctx, lay["wo"])
        h2 = ln(x, *lay["ln2"])
        u = lin_i8(h2, lay["w1"])
        ff1 = 0.5 * u * (1.0 + np.tanh(0.7978845608 * (u + 0.044715 * (u ** 3))))
        x = x + lin_i8(ff1, lay["w2"])

    x = ln(x, *ref["final_ln"])
    pooled = x.mean(axis=0)
    pw, pb = ref["proj"]
    out = pw @ pooled + pb
    nr = np.linalg.norm(out)
    if nr > 1e-12:
        out = out / nr
    return fwht_128(out.astype(np.float32))


def train_tier2b_cuda(
    wp: CompactWordPiece,
    queries: List[str],
    teacher_q_128: np.ndarray,
    pos_idxs: List[int],
    neg_lists: List[List[int]],
    doc_views_128: np.ndarray,
    tok_init_256: Optional[np.ndarray] = None,
    epochs: int = 10,
    batch_size: int = 512,
    lr: float = 1.8e-3,
    device: str = "cuda",
) -> DistilledQueryTransformer:
    print(f"\n=== Training Tier 2B on {device} (L=3 H=256 FFN=1024 Heads=4 V={len(wp.tokens):,}, N={len(queries):,}, {epochs} epochs) ===", flush=True)
    max_seq = 32
    N = len(queries)
    id_mat = np.zeros((N, max_seq), dtype=np.int64)
    mk_mat = np.zeros((N, max_seq), dtype=np.bool_)
    for i, q in enumerate(queries):
        seq = wp.encode_transformer(q, max_seq=max_seq, use_cls_sep=True)
        L = len(seq)
        id_mat[i, :L] = seq
        mk_mat[i, :L] = True

    hn_mat = np.full((N, 3), -1, dtype=np.int64)
    for i, nl in enumerate(neg_lists):
        for j, nid in enumerate(nl[:3]):
            hn_mat[i, j] = nid

    model = DistilledQueryTransformer(
        vocab_size=len(wp.tokens), n_layers=3, hidden=256, ffn_dim=1024, n_heads=4, max_seq=max_seq, out_dim=128
    ).to(device)
    if tok_init_256 is not None and tok_init_256.shape == (len(wp.tokens), 256):
        with torch.no_grad():
            model.tok_emb.weight.copy_(torch.from_numpy(tok_init_256).to(device))
        print("  Warm-started Tier 2B tok_emb (16,384 x 256) from Apache-2.0 Qwen3-Embedding token vectors!", flush=True)
    print(f"  Tier 2B params: {sum(p.numel() for p in model.parameters()):,}", flush=True)

    opt = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=1e-2)
    total_steps = epochs * max(1, (N + batch_size - 1) // batch_size)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=total_steps, eta_min=lr * 0.05)
    scaler = torch.amp.GradScaler("cuda", enabled=(device == "cuda"))

    tq_t = torch.from_numpy(teacher_q_128).to(device)
    dv_t = torch.from_numpy(doc_views_128).to(device)
    pos_t = torch.tensor(pos_idxs, dtype=torch.long, device=device)
    id_t = torch.from_numpy(id_mat)
    mk_t = torch.from_numpy(mk_mat)
    hn_t = torch.from_numpy(hn_mat)

    t0 = time.perf_counter()
    for ep in range(epochs):
        model.train()
        perm = torch.randperm(N)
        loss_sum = 0.0
        cos_sum = 0.0
        steps = 0
        for s in range(0, N, batch_size):
            b = perm[s:s + batch_size]
            b_ids = id_t[b].to(device, non_blocking=True)
            b_mk = mk_t[b].to(device, non_blocking=True)
            b_tq = tq_t[b]
            b_pos = pos_t[b]
            b_hn = hn_t[b].to(device, non_blocking=True)

            with torch.amp.autocast("cuda", dtype=torch.float16, enabled=(device == "cuda")):
                q_pred = model(b_ids, b_mk)
                cos_t = (q_pred * b_tq).sum(dim=-1)
                loss_distill = (1.0 - cos_t).mean() + 0.5 * F.mse_loss(q_pred, b_tq)

                b_dv = dv_t[:, b_pos, :]
                logits_3 = torch.einsum("bd,vkd->vbk", q_pred, b_dv)
                logits = (torch.logsumexp(logits_3 * 6.0, dim=0) / 6.0) * 20.0
                loss_nce = F.cross_entropy(logits, torch.arange(len(b), device=device))

                has_hn = b_hn >= 0
                loss_hn = torch.tensor(0.0, device=device)
                if has_hn.any():
                    safe_hn = b_hn.clamp(min=0)
                    pos_s = torch.einsum("bd,vbd->vb", q_pred, b_dv).max(dim=0).values
                    hn_vecs = dv_t[:, safe_hn, :]
                    hn_s = torch.einsum("bd,vbhd->vbh", q_pred, hn_vecs).max(dim=0).values
                    margin = F.relu(0.18 + hn_s - pos_s.unsqueeze(-1)) * has_hn.float()
                    loss_hn = margin.sum() / has_hn.float().sum().clamp(min=1.0)

                loss = 1.2 * loss_distill + 0.8 * loss_nce + 1.5 * loss_hn

            opt.zero_grad(set_to_none=True)
            scaler.scale(loss).backward()
            scaler.unscale_(opt)
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            scaler.step(opt)
            scaler.update()
            sched.step()
            loss_sum += float(loss.item())
            cos_sum += float(cos_t.mean().item())
            steps += 1
        print(
            f"  [2B] epoch {ep+1}/{epochs} | loss={loss_sum/max(steps,1):.4f} | "
            f"teacher_cos={cos_sum/max(steps,1):.4f} | {time.perf_counter()-t0:.1f}s",
            flush=True,
        )
    return model


def main():
    ap = argparse.ArgumentParser(description="100% Apache-2.0 GPU Teacher + Tier 2A/2B Distillation (RTX 3060 Ti).")
    ap.add_argument("--catalog", type=Path, required=True)
    ap.add_argument("--cards", type=Path, required=True)
    ap.add_argument("--tones", type=Path, required=True)
    ap.add_argument("--out-prefix", type=Path, required=True)
    ap.add_argument("--teacher", default="Qwen/Qwen3-Embedding-0.6B")
    ap.add_argument("--vocab-size", type=int, default=16384)
    ap.add_argument("--epochs-2a", type=int, default=12)
    ap.add_argument("--epochs-2b", type=int, default=10)
    ap.add_argument("--batch-size", type=int, default=512)
    ap.add_argument("--teacher-batch", type=int, default=96)
    ap.add_argument("--emb-bits", type=int, default=8, choices=[4, 8])
    args = ap.parse_args()

    device = "cuda" if torch.cuda.is_available() else "cpu"
    print(f"Device: {device}" + (f" ({torch.cuda.get_device_name(0)})" if device == "cuda" else ""), flush=True)

    catalog_list = load_jsonl_list(args.catalog)
    cards = load_jsonl_map(args.cards)
    tones = load_jsonl_map(args.tones)
    ordered_cats = [c for c in catalog_list if c["id"] in cards]
    n_docs = len(ordered_cats)
    print(f"Loaded {n_docs:,} complete catalog+card titles (tones={sum(1 for c in ordered_cats if c['id'] in tones):,}).", flush=True)

    # 1. Build 3 text views per doc
    views_text: List[List[str]] = [[], [], []]
    for c in ordered_cats:
        vp, vv, vq = build_three_views(c, cards[c["id"]], tones.get(c["id"]))
        views_text[0].append(vp)
        views_text[1].append(vv)
        views_text[2].append(vq)

    # 2. Build self-contained training queries (card queries + hooks + entity combos + deterministic tone contrasts)
    train_queries, pos_idxs, neg_lists = build_training_queries(ordered_cats, cards, tones)
    unique_queries = list(dict.fromkeys(train_queries + PARITY_TEST_QUERIES))
    uq_to_idx = {q: i for i, q in enumerate(unique_queries)}
    print(f"Unique training queries: {len(unique_queries):,}", flush=True)

    # 3. Build compact 16,384 WordPiece vocab BEFORE unloading Teacher so we can warm-start token embeddings!
    wp = build_domain_wordpiece_vocab(views_text[0] + views_text[1] + unique_queries, vocab_size=args.vocab_size)
    print(f"Built compact domain WordPiece vocab: {len(wp.tokens):,} tokens.", flush=True)

    # 4. Encode 3 doc views + unique queries + 16k vocab tokens with Apache-2.0 GPU Teacher (resumable .npy cache!)
    teacher = Apache2TeacherEncoder(args.teacher, device=device)
    doc_views_full = []
    for vi, name in enumerate(("plot", "vibe", "queries")):
        print(f"Encoding doc view {vi} ({name}) for {n_docs:,} titles...", flush=True)
        cache_p = Path(f"{args.out_prefix}_full_view{vi}_{name}.npy")
        doc_views_full.append(
            teacher.encode(views_text[vi], cache_path=cache_p, batch_size=args.teacher_batch, max_len=144, is_query=False)
        )
    doc_views_full_np = np.stack(doc_views_full, axis=0)

    print(f"Encoding {len(unique_queries):,} unique queries with Apache-2.0 Teacher...", flush=True)
    uq_full = teacher.encode(
        unique_queries, cache_path=Path(f"{args.out_prefix}_full_queries.npy"),
        batch_size=args.teacher_batch * 2, max_len=64, is_query=True,
    )

    print(f"Encoding {len(wp.tokens):,} WordPiece vocab tokens for semantic warm-start...", flush=True)
    clean_tok_strs = [t[2:] if t.startswith("##") else t for t in wp.tokens]
    tok_full = teacher.encode(
        clean_tok_strs, cache_path=Path(f"{args.out_prefix}_full_vocab_toks.npy"),
        batch_size=512, max_len=16, is_query=False,
    )

    del teacher
    if device == "cuda":
        torch.cuda.empty_cache()

    # 5. Top-20 Full-Dim Teacher kNN + Franchise Graph
    nbr_ids, nbr_sims, same_fr = build_teacher_knn_graph(doc_views_full_np, ordered_cats, cards, top_k=20, device=device)
    graph_path = Path(f"{args.out_prefix}_graph.npz")
    graph_path.parent.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(graph_path, neighbor_ids=nbr_ids, neighbor_sims=nbr_sims, same_franchise=same_fr)

    # 6. Centered PCA projection (1024d -> 128d for docs/2A, 1024d -> 256d for Tier 2B tok_emb warm-start)
    mean_vec, proj_mat = fit_projection_128(doc_views_full_np)
    doc_views_128 = np.stack([apply_projection_128(doc_views_full_np[v], mean_vec, proj_mat) for v in range(3)], axis=0)
    uq_128 = apply_projection_128(uq_full, mean_vec, proj_mat)
    train_tq_128 = np.stack([uq_128[uq_to_idx[q]] for q in train_queries], axis=0)
    tok_init_128 = apply_projection_128(tok_full, mean_vec, proj_mat) * np.float32(0.25)

    # 256d PCA warm-start for Tier 2B tok_emb
    tc = tok_full.astype(np.float64) - tok_full.mean(axis=0, keepdims=True)
    evals_t, evecs_t = np.linalg.eigh((tc.T @ tc) / max(1, len(tc) - 1))
    proj_256 = evecs_t[:, np.argsort(evals_t)[::-1][:256]].astype(np.float32)
    tok_init_256 = ((tok_full - tok_full.mean(axis=0, keepdims=True)) @ proj_256).astype(np.float32)
    tok_init_256 = tok_init_256 / np.maximum(np.linalg.norm(tok_init_256, axis=1, keepdims=True), 1e-8) * np.float32(0.5)

    doc_views_path = Path(f"{args.out_prefix}_doc_views_128.npy")
    np.save(doc_views_path, doc_views_128)
    print(f"Saved 3-view 128d doc embeddings -> {doc_views_path} {doc_views_128.shape}", flush=True)

    # 7. Train & export Tier 2A
    phrases_2a = build_tier2a_phrase_list(ordered_cats, cards, max_phrases=2000)
    train_and_export_tier2a(
        wp, phrases_2a, train_queries, train_tq_128, pos_idxs, doc_views_128,
        out_path=Path(f"{args.out_prefix}_qenc_tier2a.bin"),
        tok_init_128=tok_init_128,
        epochs=args.epochs_2a, batch_size=args.batch_size, emb_bits=args.emb_bits, device=device,
    )

    # 8. Train & export Tier 2B
    model_2b = train_tier2b_cuda(
        wp, train_queries, train_tq_128, pos_idxs, neg_lists, doc_views_128,
        tok_init_256=tok_init_256,
        epochs=args.epochs_2b, batch_size=args.batch_size, device=device,
    )
    ref_2b = export_tier2b_and_ref(model_2b, wp, Path(f"{args.out_prefix}_qenc_tier2b.bin"), emb_bits=args.emb_bits)

    # 9. Verify quantization & teacher alignment
    model_2b.eval()
    ref_dump = {}
    q_cos_list, t_cos_list = [], []
    with torch.inference_mode():
        for q in PARITY_TEST_QUERIES:
            ids = wp.encode_transformer(q, max_seq=32, use_cls_sep=True)
            inp = torch.tensor([ids], dtype=torch.long, device=device)
            mk = torch.ones_like(inp, dtype=torch.bool)
            fp32_out = fwht_128(model_2b(inp, mk)[0].cpu().numpy())
            int8_out = ref_tier2b_encode_numpy(ref_2b, wp, q)
            q_cos_list.append(float(np.dot(fp32_out, int8_out)))
            t_vec = fwht_128(uq_128[uq_to_idx[q]])
            t_cos_list.append(float(np.dot(int8_out, t_vec)))
            ref_dump[q] = [round(float(x), 6) for x in int8_out]

    print(
        f"\nTier 2B Quantization Parity (fp32 vs int8 on {len(PARITY_TEST_QUERIES)}q): "
        f"mean_cos={np.mean(q_cos_list):.5f} min_cos={np.min(q_cos_list):.5f}",
        flush=True,
    )
    print(
        f"Tier 2B Alignment to Apache-2.0 Qwen3-Embedding Teacher ({len(PARITY_TEST_QUERIES)}q): "
        f"mean_cos={np.mean(t_cos_list):.4f}",
        flush=True,
    )
    Path(f"{args.out_prefix}_ref_vecs.json").write_text(json.dumps(ref_dump, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
