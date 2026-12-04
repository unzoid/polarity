# Polarity Smart Search v2 Index Builder (`PSRC v2`)

Offline pipeline that builds `polar-search-v2.bin` for `crates/index/src/smart_search/` (`SPEC_V2.md`).

## Data sources & licensing (`AGENTS.md` compliant)
- **Wikidata (CC0)** via official Wikidata SPARQL (`query.wikidata.org/sparql`) / QLever: title names, release years, runtimes, countries, genres, sitelinks, IMDb/TMDB ids, cast/crew, studios/networks, franchises/sequels, alt/romaji titles, settings, and Razzie-filtered awards.
- **Wikimedia REST Pageviews (CC0)**: monthly English Wikipedia top-article views for recency/viral popularity.
- **Fribb/anime-lists**: open anime cross-ID table (`anilist_id`, `imdb_id`, `tmdb_id`).
- **Offline card & tone enrichment**: SubQ Savant 1.4 (compact factual positive-only search cards stored in the index) + SubQ Snap 1.2 (`POST /v1/systemone`, 64-axis calibrated `noul` probabilities).
- **100% Apache-2.0 Open-Weights Embeddings**: `Qwen/Qwen3-Embedding-0.6B` (Apache-2.0) 3-view doc encoding & Apache-2.0 -> Apache-2.0 Tier 2A/2B query encoder distillation, with `bert-base-uncased` (Apache-2.0) WordPiece vocabulary pruned to 16,384 ASCII domain tokens.
- **Zero TMDB, Wikipedia article prose, IMDb TSVs, Letterboxd, or TVTropes data** is touched offline.

## Environment variables
Never hardcode or commit API keys or local secret paths:
```bash
export SUBQ_API_KEY="..."         # or SUBQ_API_KEY_FILE=/path/to/key (or pass --key-file)
```

## Pipeline steps (`SPEC_V2.md`)
```bash
# 1. Fetch ~40,000 recency-stratified CC0 titles (+ 500-title pilot subset)
python3 fetch_catalog.py --source wdqs --target 40000 \
  --out work/catalog_v2.jsonl --pilot-out work/catalog_pilot500.jsonl

# 2. Generate grounded anti-slop structured cards via SubQ Savant 1.4 (conc <= 8, resumable)
python3 generate_cards.py --catalog work/catalog_v2.jsonl --out work/cards_v2.jsonl \
  --key-file /path/to/subq_key --chunk-size 5 --concurrency 8 --budget-cap 14.50

# 3. Score 64 calibrated Tone/Trope probabilities via SubQ Snap 1.2 ($0 output, ~35-40m for 40k)
python3 score_tones.py --catalog work/catalog_v2.jsonl --cards work/cards_v2.jsonl \
  --out work/tones_v2.jsonl --key-file /path/to/subq_key --concurrency 32 --max-rpm 1000

# 4. Apache-2.0 Qwen3-Embedding-0.6B 3-view encoding, Top-20 kNN+franchise graph, Tier 2A & 2B
python3 train_query_encoder.py --catalog work/catalog_v2.jsonl \
  --cards work/cards_v2.jsonl --tones work/tones_v2.jsonl \
  --out-prefix work/v2_40k --teacher Qwen/Qwen3-Embedding-0.6B \
  --epochs-2a 12 --epochs-2b 10

# 5. Compile `PSRC v2` binary (`--encoder-kind 1` for Tier 2A, `2` for Tier 2B)
python3 build_index.py --catalog work/catalog_v2.jsonl --cards work/cards_v2.jsonl \
  --tones work/tones_v2.jsonl --doc-views work/v2_40k_doc_views_128.npy \
  --graph work/v2_40k_graph.npz --qenc work/v2_40k_qenc_tier2b.bin \
  --encoder-kind 2 --out work/polar-search-v2.bin

# 6. Evaluate compiled Rust binary against 350-query Golden Benchmark
python3 eval_search.py --index work/polar-search-v2.bin --queries eval_queries.jsonl

# 7. Install locally into Polarity's cache folder
# macOS:   ~/Library/Caches/app.getpolar.desktop/polar-search-v2.bin
# Linux:   ~/.cache/app.getpolar.desktop/polar-search-v2.bin
# Windows: %LOCALAPPDATA%\app.getpolar.desktop\polar-search-v2.bin
```
