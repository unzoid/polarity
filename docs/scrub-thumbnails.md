# Keyless Native Scrub Thumbnails

Built-in `thumbfast`-style hover previews for `mpv` playback when Seekr has no sprite track (no Seekr key, local files, downloaded episodes, or titles Seekr hasn't indexed).

## 1. Layers and ownership

```
Scrubber.tsx (zero-render DOM refs: <img.scrubber-live-img>, ResizeObserver bounds)
  └─ useLiveThumbs.ts (activates only when Seekr is absent/idle & mpv_thumbs_available)
       └─ lib/playback/liveThumbs.ts (client LRU, debounce, nearest-tile fallback, latest-wins)
            ── bridge: mpv_thumbs_available / mpv_thumb(timeS, durationS) ──
src-tauri/src/player/commands.rs (reads active SourceInfo from Mpv::source — never trusts page URLs)
  └─ src-tauri/src/player/thumbs.rs (lazy headless mpv worker, idle shutdown, kill_all on exit)
       └─ crates/player/src/thumbs.rs (pure quantization, display sizing, 4 MiB LRU, circuit breaker)
```

- **Seekr priority:** If the user configured a Seekr key and Seekr returns a sprite track, `Scrubber` renders Seekr sprites and never starts the local worker. While a Seekr query is actively fetching, the local worker waits for it to settle before activating.
- **Security boundary:** `mpv_thumb` accepts only `(time_s, duration_s)`. The media URL and sanitized headers come exclusively from `Mpv::source`, which `mpv_load` already validated as an add-on stream, Polarity download, or user-opened local file.

## 2. Quantization and two-tier LRU caching

Both Rust (`polar_player::thumbs::quantize`) and TypeScript (`quantizeThumb`) quantize hover timestamps to identical adaptive bucket widths so nearby pointer positions map to the same tile:

| Duration | Bucket step |
|---|---|
| `< 5 min` | `2 s` |
| `5 – 30 min` | `4 s` |
| `30 – 90 min` | `5 s` |
| `>= 90 min` | `8 s` |

- **Client LRU (`liveThumbs.ts`):** Keeps up to 80 tiles per `(videoId, sourceUrl)` session. Cache hits update `<img.scrubber-live-img>` synchronously in 0 ms with zero IPC and zero React re-renders. On a cache miss, if any cached tile lies within 20 seconds of the target, it stays displayed while the exact bucket decodes so sweeping never flashes blank.
- **Native LRU (`ThumbCache`):** Scoped by `load` id (dropping older loads immediately), capped at **120 entries** and **4 MiB** total memory.

## 3. Coalescing, worker lifecycle, and safety guards

- **Debounce + latest-wins coalescing:** Hovering debounces uncached requests (`45 ms` hover, `25 ms` drag). Both client and backend keep at most **one** pending slot—sweeping across the timeline replaces any unstarted job (`ThumbResponse::Superseded`) instead of building a backlog.
- **Fast scaled grabs:** The headless desktop worker runs `--vo=null --ao=null --aid=no --sid=no --hr-seek=no --vd-lavc-skipframe=nonkey --hwdec=no --vf=scale=320:-2 --screenshot-sw=yes --screenshot-format=jpg --screenshot-jpeg-quality=72` (falling back without `--vf` on older `mpv` builds). Each tile is ~8–12 KiB, scaled cleanly to the video's display aspect ratio (`dw`/`dh`).
- **Torrent guard:** When `Mpv::source.torrent` is true, `mpv_thumb` returns `Unavailable(Torrent)` immediately so random seeks never pull distant pieces and starve sequential playback buffering.
- **Circuit breaker (`CircuitBreaker`):** Per-load failure tracking trips cleanly on live streams (`Live`), single-connection hosts refusing a second reader (`NotOpened`), 3 consecutive seek refusals/timeouts (`NoSeeking`), or >2 worker reopens (`Stopped`). Once tripped, the scrubber collapses `.scrubber-preview` back to a time-only pill for that load and makes no further requests.
- **Zero-leak cleanup:** The worker spawns lazily on first hover, auto-exits after **45 s** of idle time, unloads on `mpv_load`, tears down immediately on `mpv_stop`, and is reaped synchronously via `thumbs::kill_all()` inside `Mpv::kill()` on app exit.

## 4. Platform behavior

| Platform | Behavior |
|---|---|
| Windows | Active out of the box using the bundled `mpv.exe`. |
| macOS / Linux | Active whenever an `mpv` binary is found by `mpv_binary()`. |
| iOS / Android | Cleanly disabled (`mpv_thumbs_available` returns `false`, `ThumbUnavailable::ThisDevice`); Seekr remains available when keyed. |
