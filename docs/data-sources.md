# External data sources

Owner-approved external services Polarity contacts, what each requires, and the limits the app respects. New endpoints or scraping must be approved by the owner and recorded here first (`AGENTS.md`). WebView `connect-src` hosts are enforced by `tests/webviewPolicy.test.ts`.

## 1. Approved sources

| Source | Used for | Key / Auth | Rate limits & caching |
|---|---|---|---|
| TMDB API v3 | Catalogs, search, metadata, episodes, episode groups/orders, people pages, recommendations/"More like this", trailers/extras (YouTube IDs), logos, age ratings, evergreen anime catalogs & cached fanart | User's own | ~40 req/s; 429 backoff; day-long caches |
| Cinemeta | Catalog, search, and metadata without a TMDB key; fallback IMDb ID lookup for anime | None | None published |
| Metahub images | Posters, backgrounds, logos, and episode stills for IMDb IDs | None | None published |
| IMDb GraphQL | Video-file trailers (for title backdrop); per-episode IMDb ratings (owner decision 15/11/2026: TMDB per-episode scores were too sparse) | None | Trailer URLs expire ~24 h; episode ratings cached 12 h (<= 5 pages of 250) |
| IMDb suggestion | Cast photos when catalog provides none | None | None published |
| MDBList | Aggregated scores & certification | User's own | 1,000/day free tier; cached 6 h |
| OMDb | Scores, awards, rating | User's own | 1,000/day free tier |
| AniList GraphQL | Batched anime home shelves, airing schedules, browse/search, lazy character/VA details | None | 30 req/min; singleflight coalescing, 350 ms pacing, Retry-After backoff, 2 h–7 d disk cache |
| AniList account | Per-profile anime list sync & import | User's OAuth sign-in (local keychain only; never sent to Polarity's DB) | Shares AniList catalog budget; batched queue; <= 50 updated entries read on start |
| MyAnimeList account | Per-profile anime list sync & import | User's OAuth PKCE (`VITE_MAL_CLIENT_ID`, local keychain only) | Native proxy allows list paths only; 403/429 backoff; batched queue |
| Trakt account | Scrobbling, watched marks, watchlist sync, ratings, import (IMDb IDs only) | User's device-code OAuth (`VITE_TRAKT_CLIENT_ID`, local keychain only) | <= 90 reads/min, 1 write/s; Retry-After backoff; incremental via `last_activities` |
| Simkl account | Scrobbling, watched marks, Plan to Watch sync, ratings, import (IMDb & Kitsu IDs) | User's PIN OAuth (`VITE_SIMKL_CLIENT_ID`, local keychain only) | Serialized; respects `X-RateLimit-Remaining`, pauses background reads < 50 remaining; incremental `/sync/activities` |
| animefillerlist.com | Anime filler episodes (public Jikan API shut down Oct 2026) | None | 1 page/show, cached 24 h (30 d fallback, max 500 shows) |
| Fribb/anime-lists | Local cross-ID & franchise/season index (`anilist` ↔ `mal` ↔ `kitsu` ↔ `tmdb` ↔ `imdb` ↔ `tvdb`) | None | Single JSON from GitHub, warmed in background, refreshed weekly |
| ani.zip | Anime cross-ID & episode metadata lookup (with Fribb/anime-lists fallback) | None | Cached locally |
| Smart Search index (`polar-search-v1.bin`) | Local natural-language movie/series/anime index (Wikidata CC0 + Fribb/anime-lists + `static-retrieval-mrl-en-v1`; zero TMDB data offline) | None | Downloaded once from GitHub Releases (`POLAR_SMART_SEARCH_URL` override), refreshed weekly; zero per-query network calls |
| AniSkip | Anime opening, ending, and recap timestamps | None | None published |
| IntroDB | Intro, recap, and credits timestamps by IMDb ID | None for reads | Rate limited |
| Seekr | Seek-bar thumbnail sprites | User's own | Per key |
| YouTube (`youtube-nocookie.com`) | Trailer fallback when no video file exists; Watch-a-Link YouTube embeds | None | — |
| YouTube links in the desktop player | Video, sound and subtitles of a link the user puts on, found by yt-dlp on their computer (owner decision 2026-12-29) | None; no account or cookies | Only when a link is opened; 10 MB at a time |
| yt-dlp and Deno (GitHub Releases) | Programs that YouTube links need, downloaded only if missing and after the user agrees; SHA-256 checked | None | Again only if the app's own yt-dlp fails and is over 12 h old |
| OpenSubtitles v3 add-on | Subtitles (installed by default) | None | — |
| User-installed add-ons | Streams, subtitles, catalogs | Per add-on | Per add-on |
| [Self-hosted Polarity Index](catalog.md) | Optional catalog add-on serving a local metadata snapshot. The operator supplies the URL. Search terms and requested title IDs go to that host. | No shipped URL or key | Catalog pages cached for 5 minutes, details for 30 minutes at the HTTP layer |
| Add-on directory | Curated non-infringing list in Settings → Add-ons | None | — |
| GitHub Releases API | App updates and release notes | None | 60 unauthenticated req/h |
| Letterboxd export (local file) | Watchlist & watched film import | None | Read locally only; no Letterboxd requests; catalog matched 2 searches at a time |
| Letterboxd public list pages (`letterboxd.com`) | Import Playlist from user-pasted URL (owner decision 2026-11-23) | None | User-initiated only; <= 5 pages (500 films), single `boxd.it` redirect; only list name, titles, and years read |
| Supabase | Optional accounts, sync, profiles, friends, watch parties | Owner's publishable key | See `supabase/migrations/` |

## 2. Owner policy decisions

- **Catalog & keys:** TMDB when the user supplies a key. Without a key, the app uses the operator's Polarity Index when `POLAR_CATALOG_URL` is set and Cinemeta otherwise. Polarity ships no third-party metadata keys.
- **Trailers & extras:** TMDB first (with key), then IMDb video files, then add-on/AniList YouTube trailers. Title backdrops play video files only, never YouTube embeds.
- **More like this:** Ranked on-device from TMDB recommendations, keywords, creators, collections, and genres; TMDB `/similar` is intentionally unused.
- **Fillers:** Public `api.jikan.moe` shut down Oct 2026 and is skipped at runtime; `animefillerlist.com` is queried directly and cached 24 h (up to 30 d fallback).
- **Anime IDs:** Runtime `ani.zip` lookup falls back to cached `Fribb/anime-lists` (`anime-list-mini.json`, fetched at runtime, never bundled in the binary); native/Rust cross-ID lookups use Fribb directly.
- **Tracker OAuth tokens (AniList, MAL, Trakt, Simkl):** Sign-in tokens and imported list caches stay strictly on-device (OS keychain or webview storage) and never sync to Polarity's Supabase database. Client IDs are injected at release build time (`VITE_*_CLIENT_ID`). Unlinking revokes (where supported) and deletes local state.
- **No Kitsu account link:** Omitted because Kitsu's API requires sending the user's password through the app.
- **Letterboxd:** No account link (API is invite-only). File exports never contact Letterboxd; public list imports (approved 2026-11-23) read only list name and film title/year when the user pastes a URL.
- **Attribution:** Settings → About → Credits lists every source and displays TMDB's notice/logo, Trakt's non-endorsement notice, MyAnimeList API notice, and Simkl's attribution/monochrome mark ([licensing.md](licensing.md)).
