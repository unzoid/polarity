#!/usr/bin/env python3
"""
Shared constants, math primitives, tokenizer, and SubQ (Savant 1.4 / Snap 1.2) budget-capped client
for Polarity Smart Search v2 (`PSRC v2`, matching `SPEC_V2.md` byte-for-byte).
"""

from __future__ import annotations

import gzip
import json
import math
import os
import re
import threading
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Dict, List, Optional, Sequence, Tuple

import numpy as np

# ---------------------------------------------------------------------------
# SPEC_V2.md §2 Canonical Shared Constants
# ---------------------------------------------------------------------------

MAGIC = b"PSRC"
VERSION = 2

FLAG_HAS_GRAPH = 1 << 0
FLAG_HAS_ENTITIES = 1 << 1
FLAG_HAS_WHY_TAGS = 1 << 2
FLAG_FWHT_VECS = 1 << 3

META_FLAG_IS_MOVIE = 0x01
META_FLAG_IS_SERIES = 0x02

CANONICAL_GENRES: List[str] = [
    "Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary",
    "Drama", "Family", "Fantasy", "History", "Horror", "Music", "Mystery",
    "Romance", "Sci-Fi", "Thriller", "War", "Western",
]
GENRE_BIT: Dict[str, int] = {g: 1 << i for i, g in enumerate(CANONICAL_GENRES)}

# Exact ordered 64 TONE_AXES (SPEC_V2.md §2.4)
TONE_AXES_64: List[str] = [
    # 0..31 (v1 preserved verbatim)
    "comforting", "cozy", "heartwarming", "funny", "dark", "bleak", "scary", "gory",
    "violent", "intense_action", "slow_burn", "fast_paced", "mind_bending", "psychological",
    "romantic", "family_friendly", "tearjerker", "satirical", "whodunit", "time_loop",
    "single_location", "heist", "revenge", "underdog", "political_intrigue",
    "cyberpunk_steampunk", "found_family", "coming_of_age", "christmas_holiday",
    "historical_war", "survival", "crowd_pleaser",
    # 32..63 (v2 extensions)
    "absurdist", "bittersweet", "cerebral", "eat_the_rich", "unreliable_narrator",
    "slice_of_life", "isekai", "shonen", "seinen", "dystopian", "visually_stunning",
    "bingeable", "happy_ending", "noir", "supernatural", "space_opera",
    "monsters_creatures", "true_story", "melancholic", "nostalgic", "campy",
    "gritty_realistic", "epic_fantasy", "mystery_puzzle", "enemies_to_lovers",
    "road_trip", "workplace_drama", "sports_competition", "crime_syndicate",
    "female_led", "arthouse_indie", "music_driven",
]
TONE_AXIS_INDEX: Dict[str, int] = {a: i for i, a in enumerate(TONE_AXES_64)}

# SPEC_V2.md §2.5 Exact 128-dim FWHT signs
SIGN_LO = 0x9E37_79B9_7F4A_7C15
SIGN_HI = 0xD1B5_4A32_D192_ED03
_FWHT_SIGNS = np.array(
    [
        -1.0 if (((SIGN_LO >> k) & 1) if k < 64 else ((SIGN_HI >> (k - 64)) & 1)) else 1.0
        for k in range(128)
    ],
    dtype=np.float32,
)
_INV_SQRT_128 = np.float32(1.0 / math.sqrt(128.0))


def fwht_128(x: np.ndarray) -> np.ndarray:
    """
    Exact SPEC_V2.md §2.5 orthogonal 128-dim Walsh-Hadamard Transform.
    Accepts shape (128,) or (N, 128) float32; returns float32 of same shape.
    """
    arr = np.asarray(x, dtype=np.float32)
    single = arr.ndim == 1
    if single:
        arr = arr[None, :]
    assert arr.shape[-1] == 128, f"Expected dim 128, got {arr.shape}"
    y = arr * _FWHT_SIGNS[None, :]
    h = 1
    while h < 128:
        y = y.reshape(-1, 128 // (2 * h), 2, h)
        u = y[:, :, 0, :].copy()
        v = y[:, :, 1, :].copy()
        y[:, :, 0, :] = u + v
        y[:, :, 1, :] = u - v
        y = y.reshape(-1, 128)
        h *= 2
    y *= _INV_SQRT_128
    return y[0] if single else y


def quantize_fwht_int4(vecs_128: np.ndarray) -> Tuple[bytes, np.ndarray]:
    """
    Exact SPEC_V2.md §3.4 doc view encoding:
      1. L2-normalize -> FWHT_128
      2. Symmetric clipped int4 (clip = min(max(|x|), 3.2 * rms), scale = clip / 7.0)
      3. Pack 2 nibbles/byte with +8 offset, plus eff_scale = scale / post_quant_norm.
    """
    arr = np.asarray(vecs_128, dtype=np.float32)
    norms = np.linalg.norm(arr, axis=1, keepdims=True)
    arr = np.where(norms > 1e-12, arr / np.where(norms > 1e-12, norms, 1.0), 0.0)
    rot = fwht_128(arr)

    rms = np.sqrt(np.mean(rot * rot, axis=1, keepdims=True))
    max_abs = np.max(np.abs(rot), axis=1, keepdims=True)
    clip = np.minimum(max_abs, np.float32(3.2) * rms)
    scale = np.where(clip < 1e-9, np.float32(1.0), clip / np.float32(7.0))

    q = np.clip(np.round(rot / scale), -7, 7).astype(np.int8)
    x_hat = q.astype(np.float32) * scale
    n_hat = np.linalg.norm(x_hat, axis=1)
    scale_1d = scale.squeeze(1)
    eff_scale = np.where(n_hat > 1e-12, scale_1d / np.where(n_hat > 1e-12, n_hat, 1.0), np.float32(0.0)).astype("<f4")

    u = (q + 8).astype(np.uint8)
    packed = ((u[:, 0::2] << 4) | u[:, 1::2]).astype(np.uint8)
    return packed.tobytes() + eff_scale.tobytes(), eff_scale


# ---------------------------------------------------------------------------
# SPEC_V2.md §2.6 Shared Diacritic Folding, BM25F Tokenizer & Safe Stemmer
# ---------------------------------------------------------------------------

_DIACRITIC_MAP = str.maketrans({
    "é": "e", "è": "e", "ê": "e", "ë": "e",
    "á": "a", "à": "a", "â": "a", "ä": "a", "ã": "a", "å": "a",
    "í": "i", "ì": "i", "î": "i", "ï": "i",
    "ó": "o", "ò": "o", "ô": "o", "ö": "o", "õ": "o", "ø": "o",
    "ú": "u", "ù": "u", "û": "u", "ü": "u",
    "ñ": "n", "ç": "c", "ý": "y", "ÿ": "y",
    "ā": "a", "ē": "e", "ī": "i", "ō": "o", "ū": "u",
    "š": "s", "ž": "z", "č": "c", "ř": "r", "ł": "l", "ń": "n", "ś": "s", "ź": "z", "ż": "z",
    "ğ": "g", "ş": "s", "ı": "i",
})


def diacritic_fold(text: str) -> str:
    s = text.lower().replace("ß", "ss").replace("æ", "ae").replace("œ", "oe")
    s = s.replace("’", "'").replace("‘", "'").replace("`", "'")
    return s.translate(_DIACRITIC_MAP)


def norm_title_v2(text: str) -> str:
    s = diacritic_fold(text)
    s = re.sub(r"([a-z0-9])'s\b", r"\1", s)
    s = re.sub(r"[^a-z0-9]+", " ", s)
    return " ".join(s.split())


STOPWORDS_V2 = frozenset({
    "a", "an", "the", "and", "or", "but", "of", "in", "on", "at", "to", "for", "with",
    "about", "by", "from", "as", "is", "are", "was", "were", "be", "been", "being",
    "have", "has", "had", "do", "does", "did", "it", "its", "this", "that", "these",
    "those", "i", "me", "my", "you", "your", "we", "our", "they", "them", "their",
    "he", "him", "his", "she", "her", "hers", "who", "whom", "which", "what", "where",
    "when", "while", "into", "onto", "than", "then", "there", "here", "very", "really",
    "just", "also", "only", "some", "any", "something", "want", "watch", "looking",
    "find", "give", "please", "recommend", "suggestion", "suggestions",
})

IRREGULAR_STEMS: Dict[str, str] = {
    "movies": "movie",
    "stories": "story",
    "zombies": "zombie",
    "comedies": "comedy",
    "tragedies": "tragedy",
    "mysteries": "mystery",
    "fantasies": "fantasy",
    "documentaries": "documentary",
    "biographies": "biography",
}

PROTECTED_WORDS = frozenset({
    "series", "species", "anime", "movie", "movies", "stories", "zombies",
    "comedies", "tragedies", "mysteries", "fantasies", "documentaries", "biographies",
})

PROTECTED_ING = frozenset({
    "king", "ring", "sing", "wing", "thing", "bring", "spring", "string", "swing",
    "living", "loving", "coming", "moving", "making", "taking", "breaking", "shining",
})

BASE_CANONICAL_PHRASES: Dict[str, str] = {
    "eat the rich": "eat_the_rich",
    "slow burn": "slow_burn",
    "time loop": "time_loop",
    "time travel": "time_travel",
    "found family": "found_family",
    "coming of age": "coming_of_age",
    "unreliable narrator": "unreliable_narrator",
    "enemies to lovers": "enemies_to_lovers",
    "friends to lovers": "friends_to_lovers",
    "mind bending": "mind_bending",
    "plot twist": "plot_twist",
    "single location": "single_location",
    "locked room": "locked_room",
    "bottle episode": "bottle_episode",
    "feel good": "feel_good",
    "slice of life": "slice_of_life",
    "studio ghibli": "studio_ghibli",
    "palme dor": "palme_dor",
    "golden lion": "golden_lion",
    "golden bear": "golden_bear",
    "golden globe": "golden_globe",
    "academy award": "academy_award",
    "french new wave": "french_new_wave",
    "film noir": "film_noir",
    "neo noir": "neo_noir",
    "space opera": "space_opera",
    "sci fi": "sci_fi",
    "science fiction": "sci_fi",
    "found footage": "found_footage",
    "body horror": "body_horror",
    "folk horror": "folk_horror",
    "cosmic horror": "cosmic_horror",
    "psychological thriller": "psychological_thriller",
    "murder mystery": "murder_mystery",
    "cozy mystery": "cozy_mystery",
    "true story": "true_story",
    "based on a true story": "true_story",
    "road trip": "road_trip",
    "happy ending": "happy_ending",
    "existential crisis": "existential_crisis",
    "existential dread": "existential_dread",
    "world war": "world_war",
    "cold war": "cold_war",
    "martial arts": "martial_arts",
    "kung fu": "kung_fu",
    "new jersey": "new_jersey",
    "new york": "new_york",
    "high school": "high_school",
    "secret agent": "secret_agent",
    "serial killer": "serial_killer",
    "artificial intelligence": "artificial_intelligence",
    "post apocalyptic": "post_apocalyptic",
    "video game": "video_game",
    "spirit bathhouse": "spirit_bathhouse",
    "moon landing": "moon_landing",
    "dark comedy": "dark_comedy",
    "black comedy": "black_comedy",
    "romantic comedy": "romantic_comedy",
    "rom com": "romantic_comedy",
    "prestige tv": "prestige_tv",
    "kyoto animation": "kyoto_animation",
    "apple tv": "apple_tv",
    "marvel studios": "marvel_studios",
    "korean revenge": "korean_revenge",
    "shingeki no kyojin": "shingeki_no_kyojin",
    "kimetsu no yaiba": "kimetsu_no_yaiba",
    "boku no hero": "boku_no_hero",
    "la casa de papel": "la_casa_de_papel",
    "squid game": "squid_game",
    "no country": "no_country",
}


def stem_token_v2(t: str) -> str:
    if t in IRREGULAR_STEMS:
        return IRREGULAR_STEMS[t]
    if t in PROTECTED_WORDS:
        return t
    if len(t) > 5 and t.endswith("ies"):
        return t[:-3] + "y"
    if len(t) > 5 and t.endswith("ing") and t not in PROTECTED_ING:
        return t[:-3]
    if len(t) > 4 and t.endswith("s") and not t.endswith(("ss", "us", "is")):
        return t[:-1]
    return t


def bm25_tokenize_v2(text: str, phrase_lexicon: Optional[Dict[str, str]] = None) -> List[str]:
    """Exact SPEC_V2.md §2.6 tokenizer + safe stemmer + canonical phrase emission."""
    s = diacritic_fold(text)
    s = re.sub(r"([a-z])'s\b", r"\1", s)
    s = re.sub(r"([0-9])'s\b", r"\1s", s)
    raw_tokens = re.findall(r"[a-z0-9]+", s)

    out: List[str] = []
    if phrase_lexicon:
        n = len(raw_tokens)
        for i in range(n):
            if i + 2 < n:
                tri = f"{raw_tokens[i]} {raw_tokens[i+1]} {raw_tokens[i+2]}"
                if tri in phrase_lexicon:
                    out.append(phrase_lexicon[tri])
            if i + 1 < n:
                bi = f"{raw_tokens[i]} {raw_tokens[i+1]}"
                if bi in phrase_lexicon:
                    out.append(phrase_lexicon[bi])

    for t in raw_tokens:
        if len(t) <= 1 or t in STOPWORDS_V2:
            continue
        out.append(stem_token_v2(t))
    return out


def encode_uvarint(val: int, buf: bytearray) -> None:
    while val >= 0x80:
        buf.append((val & 0x7F) | 0x80)
        val >>= 7
    buf.append(val)


# ---------------------------------------------------------------------------
# SubQ API Client (Savant 1.4 Chat + Snap 1.2 SystemOne) + Persistent Ledger
# ---------------------------------------------------------------------------

SUBQ_CHAT_URL = "https://api.subq.ai/v1/chat/completions"
SUBQ_SNAP_URL = "https://api.subq.ai/v1/systemone"
DEFAULT_LEDGER_PATH = Path(__file__).parent / "work" / "subq_spend.json"

# Per-1M-token USD pricing for SubQ models: (input, cached_input, output)
SUBQ_MODEL_RATES: Dict[str, Tuple[float, float, float]] = {
    "subq-savant-1.4": (0.20, 0.05, 1.00),
    "subq-snap-1.2": (0.04, 0.04, 0.00),
}


def load_subq_api_key(key_file: Optional[Path] = None) -> str:
    """Resolve SubQ API key strictly from env var or explicit --key-file. NEVER hardcode or log keys."""
    env_key = os.environ.get("SUBQ_API_KEY", "").strip()
    if env_key:
        return env_key
    kf = key_file
    if kf is None:
        env_file = os.environ.get("SUBQ_API_KEY_FILE", "").strip()
        if env_file:
            kf = Path(env_file)
    if kf is not None and kf.is_file():
        k = kf.read_text(encoding="utf-8").strip()
        if k:
            return k
    raise RuntimeError("No SubQ API key found. Set SUBQ_API_KEY, SUBQ_API_KEY_FILE, or pass --key-file.")


class BudgetExceededError(RuntimeError):
    pass


class InsufficientCreditError(RuntimeError):
    pass


class BudgetLedger:
    """Thread-safe persistent USD spend ledger across SubQ scripts with hard safety ceiling."""

    def __init__(self, path: Path = DEFAULT_LEDGER_PATH, cap_usd: float = 14.20):
        self.path = path
        self.cap_usd = cap_usd
        self._lock = threading.Lock()
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self._state = self._read_disk()

    def _read_disk(self) -> dict:
        if self.path.exists():
            try:
                return json.loads(self.path.read_text(encoding="utf-8"))
            except Exception:
                pass
        return {"total_usd": 0.0, "by_stage": {}}

    def total_usd(self) -> float:
        with self._lock:
            return float(self._state.get("total_usd", 0.0))

    def stage_usd(self, stage: str) -> float:
        with self._lock:
            return float((self._state.get("by_stage") or {}).get(stage, {}).get("usd", 0.0))

    def check_cap(self) -> None:
        with self._lock:
            cur = float(self._state.get("total_usd", 0.0))
            if cur >= self.cap_usd:
                raise BudgetExceededError(f"SubQ ledger ceiling reached: ${cur:.3f} >= ${self.cap_usd:.2f}")

    def record(self, stage: str, model: str, in_tokens: int, out_tokens: int, cached_tokens: int = 0) -> float:
        r_in, r_cached, r_out = SUBQ_MODEL_RATES.get(model, (0.20, 0.05, 1.00))
        billable_in = max(0, int(in_tokens) - int(cached_tokens))
        delta = (billable_in * r_in + int(cached_tokens) * r_cached + int(out_tokens) * r_out) / 1_000_000.0
        with self._lock:
            disk = self._read_disk()
            disk["total_usd"] = round(float(disk.get("total_usd", 0.0)) + delta, 6)
            st = disk.setdefault("by_stage", {}).setdefault(
                stage, {"model": model, "in_tokens": 0, "cached_tokens": 0, "out_tokens": 0, "usd": 0.0, "calls": 0}
            )
            st["in_tokens"] += int(in_tokens)
            st["cached_tokens"] += int(cached_tokens)
            st["out_tokens"] += int(out_tokens)
            st["usd"] = round(float(st["usd"]) + delta, 6)
            st["calls"] += 1
            self._state = disk
            tmp = self.path.with_suffix(".tmp")
            tmp.write_text(json.dumps(disk, indent=2), encoding="utf-8")
            os.replace(tmp, self.path)
            return float(disk["total_usd"])


class RateLimiter:
    """Simple thread-safe token-bucket RPM pacer to stay strictly under provider RPM limits."""

    def __init__(self, max_rpm: float):
        self.interval = 60.0 / max(1.0, max_rpm)
        self._lock = threading.Lock()
        self._next_ts = 0.0

    def wait(self) -> None:
        with self._lock:
            now = time.monotonic()
            if now < self._next_ts:
                sleep_s = self._next_ts - now
                self._next_ts += self.interval
            else:
                sleep_s = 0.0
                self._next_ts = now + self.interval
        if sleep_s > 0:
            time.sleep(sleep_s)


def _subq_post_json(
    url: str,
    api_key: str,
    payload: dict,
    timeout: int = 120,
    retries: int = 6,
    limiter: Optional[RateLimiter] = None,
) -> Tuple[Optional[dict], int, str]:
    body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    headers = {
        "Authorization": f"Bearer {api_key}",
        "Content-Type": "application/json",
        "Accept-Encoding": "gzip",
    }
    last_status = 0
    last_err = ""
    for attempt in range(retries):
        if limiter is not None:
            limiter.wait()
        req = urllib.request.Request(url, data=body, headers=headers, method="POST")
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                raw = resp.read()
                if "gzip" in (resp.headers.get("Content-Encoding") or "").lower():
                    raw = gzip.decompress(raw)
                return json.loads(raw.decode("utf-8")), resp.status, ""
        except urllib.error.HTTPError as e:
            last_status = e.code
            raw_e = e.read()
            if "gzip" in (e.headers.get("Content-Encoding") or "").lower():
                try:
                    raw_e = gzip.decompress(raw_e)
                except Exception:
                    pass
            last_err = raw_e.decode("utf-8", "replace")[:300]
            if e.code == 402:
                raise InsufficientCreditError(f"SubQ HTTP 402 (credits exhausted): {last_err}")
            if e.code in (429, 500, 502, 503, 504):
                ra = e.headers.get("Retry-After")
                wait = float(ra) if (ra and ra.replace(".", "", 1).isdigit()) else min(45.0, 1.5 * (2 ** attempt))
                time.sleep(wait)
                continue
            return None, last_status, last_err
        except Exception as exc:
            last_status = -1
            last_err = str(exc)[:300]
            time.sleep(min(30.0, 1.5 * (2 ** attempt)))
    return None, last_status, last_err


def subq_chat_completions(
    api_key: str,
    payload: dict,
    timeout: int = 120,
    retries: int = 6,
    limiter: Optional[RateLimiter] = None,
) -> Tuple[Optional[dict], int, str]:
    return _subq_post_json(SUBQ_CHAT_URL, api_key, payload, timeout=timeout, retries=retries, limiter=limiter)


def subq_systemone(
    api_key: str,
    model: str,
    state: str,
    questions: Dict[str, dict],
    timeout: int = 60,
    retries: int = 6,
    limiter: Optional[RateLimiter] = None,
) -> Tuple[Optional[dict], int, str]:
    payload = {"model": model, "state": state, "questions": questions}
    return _subq_post_json(SUBQ_SNAP_URL, api_key, payload, timeout=timeout, retries=retries, limiter=limiter)
