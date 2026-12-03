# Polarity Smart Search Index Builder

Offline pipeline that builds `polar-search-v1.bin` for `crates/index/src/smart_search.rs`.

## Data sources & licensing
- **Wikidata (CC0)** via QLever SPARQL: title names, release years, runtimes, countries, creators, genres, sitelinks, awards, and IMDb/TMDB ids.
- **Fribb/anime-lists**: anime cross-ids (`anilist_id`, `imdb_id`, `tmdb_id`).
- **`sentence-transformers/static-retrieval-mrl-en-v1`** (Apache-2.0): 256-dim MRL static embeddings quantized to int4 (documents) + int8 (query vocabulary).
- **No TMDB data** is used to generate or validate cards.

## Pipeline steps
```bash
# 1. Fetch catalog (movies + series + anime)
python3 fetch_catalog.py --movies 15000 --series 4500 --anime 2500 --out catalog.jsonl

# 2. Generate Premise + Positive-Only Vibe Cards + 32-axis Tone Vectors
GEMINI_API_KEY="..." python3 generate_cards.py --catalog catalog.jsonl --out cards.jsonl --mode realtime --vertex --chunk-size 10 --concurrency 16

# 3. Compile portable binary index (`PSRC` v1)
python3 build_index.py --catalog catalog.jsonl --cards cards.jsonl --out polar-search-v1.bin

# 4. Copy into Polarity's cache folder to test locally
# macOS:   ~/Library/Caches/app.getpolar.desktop/polar-search-v1.bin
# Linux:   ~/.cache/app.getpolar.desktop/polar-search-v1.bin
# Windows: %LOCALAPPDATA%\app.getpolar.desktop\polar-search-v1.bin
```
