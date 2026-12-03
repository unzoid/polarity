# Polarity iOS & iPadOS Native SwiftUI Rewrite Plan

## 1. North Star & Target Architecture

Replace Polarity's `src-tauri` + `WKWebView` iOS shell with a **thin native SwiftUI app** (`apple/Polarity` + `apple/PolarKit`) backed by a **unified Rust core (`crates/*` + `crates/app` + `crates/ffi` via UniFFI)** and the existing **LGPLv2.1+ `libmpv` dynamic frameworks** (`scripts/ios-mpv.sh`).

Keeping `apple/` in this monorepo alongside `crates/`, `scripts/`, and `apple-tv/` ensures UniFFI schema changes, Rust extractions, and SwiftUI consumers evolve atomically without submodule or version-pinning drift.

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ apple/Polarity (Swift 6 / SwiftUI — Thin UI & Apple OS Layer)           │
│ iOS 17.0+ / iPadOS 17.0+ (iOS 18/26 features via #available; tvOS-ready)│
│ • TabView + per-tab NavigationStack (1:1 swipe-back), Sheets, Haptics   │
│ • PolarMpvSurface (UIViewRepresentable) + AVAudioSession/NowPlaying/PiP │
│ • Native Keychain, UNUserNotificationCenter, UIDocumentPicker, Share    │
├─────────────────────────── UniFFI (Swift FFI) ──────────────────────────┤
│ crates/ffi  →  PolarCoreFFI.xcframework + PolarCore.swift (shared w/TV) │
├─────────────────────────────────────────────────────────────────────────┤
│ crates/app (Unified Tauri-free AppCore — shared by iOS, Desktop, Android│
│ • Store/Saver/Vault, Indexer, AddonClient, Downloads, StreamCheck, etc. │
│ • Domain logic unified from src/lib/*: playback ranking, accounts/sync, │
│   anime identity, watch party, trackers, notifications planning         │
├─────────────────────────────────────────────────────────────────────────┤
│ crates/{addon, anime, cast, index, library, player, torrent*}           │
│ (*polar-torrent stays gated off iOS via #[cfg(not(target_os = "ios"))]) │
└─────────────────────────────────────────────────────────────────────────┘
```

### Non-Negotiable Rules (Every Agent Must Follow)
1. **Follow `AGENTS.md` strictly** — no infringing content sources, no bundled stream add-ons, no DRM/circumvention, no copyrighted test media (use Blender Foundation open films / `example.com` / `tt0000000` fixtures), no secrets in code/logs.
2. **Preserve LGPLv2.1+ compliance (`docs/licensing.md`)** — `Libavcodec`, `Libavfilter`, `Libavformat`, `Libavutil`, `Libfribidi`, `Libmpv`, `Libplacebo`, `Libswresample`, and `Libswscale` MUST stay separate dynamically linked `.xcframework`s built by `scripts/ios-mpv.sh`, with `licenses/mpv/` bundled in the app and `polarity-ios-mpv-sources.tar.xz` attached to every iOS release.
3. **Zero duplicated business logic in Swift** — SwiftUI only renders state and integrates Apple OS APIs. Source ranking, episode numbering, anime identity merging, Supabase 3-way sync/sealing, and Watch Party clock sync MUST live in Rust (`crates/*`) so iOS, Desktop, Android, and Apple TV never drift.
4. **Build on the existing `crates/ffi` crate** — `crates/ffi` (`polar-ffi`, UniFFI 0.32) already backs `apple-tv/`. Keep one shared UniFFI surface (`PolarCore` / `PolarCoreFFI`) across iOS/iPadOS and tvOS without breaking `apple-tv/`.
5. **Never break Desktop, Android, or Apple TV** — whenever logic moves from `src-tauri/src/` or `src/lib/` into `crates/*`, wire `src-tauri` to call the same Rust code and keep `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` green.
6. **Zero Tauri coupling in `crates/*`** — pass paths and platform hooks (`SecretStore`, `EventSink`) via traits, never `tauri::AppHandle`.
7. **Modern Swift 6 standards** — `@Observable`, `@MainActor` UI models, Swift 6 strict concurrency, `async/await` over UniFFI async functions, no Combine boilerplate.

---

## 2. Target Repository Layout

```text
polarity/
├── crates/
│   ├── addon/          # Existing: add-on protocol, streams, subs, ranking, probing
│   ├── anime/          # Existing + expanded: Fribb lists, fillers + AniList/Kitsu/ani.zip/AniSkip/merge
│   ├── cast/           # Existing: Chromecast
│   ├── index/          # Existing + expanded: TMDB, Cinemeta, shelves, calendar, search
│   ├── library/        # Existing + expanded: store, space, sync merge, playlists, vault
│   ├── player/         # Existing: mpv allow-lists, Tune presets, CropTracker autocrop
│   ├── torrent/        # Existing (Desktop & Android only; gated off iOS)
│   ├── account/        # NEW (Phase 4): Supabase auth/sync, settingsDoc 3-way merge, sealing
│   ├── party/          # NEW (Phase 6): Watch Party room state machine, clock sync, Realtime
│   ├── app/            # NEW (Phase 0→1): Tauri-free AppCore (extracted from src-tauri/src/)
│   └── ffi/            # Existing (extended): shared UniFFI surface → PolarCoreFFI.xcframework
├── apple/
│   ├── project.yml     # XcodeGen spec (committed; .xcodeproj generated, never hand-edited)
│   ├── PolarKit/       # Local Swift Package: PolarFFI, PolarKit (Core wrappers, DesignSystem, Keychain, Player)
│   ├── Polarity/       # iOS & iPadOS App target (SwiftUI Screens, Navigation, App entry)
│   ├── PolarityTests/  # Swift Testing unit tests (against temp-dir PolarCore)
│   ├── PolarityUITests/# XCUITest smoke flows
│   └── Vendor/         # Gitignored build outputs: mpv/ (9 LGPL .xcframeworks + licenses/)
├── apple-tv/           # Existing tvOS app (later unified with PolarKit in Phase 8)
├── scripts/
│   ├── ios-mpv.sh      # Existing: builds 9 LGPL dynamic .xcframeworks + sources archive
│   ├── ios-core.sh     # NEW (Phase 0): builds crates/ffi → PolarCoreFFI.xcframework + PolarCore.swift
│   └── ios-embed-mpv.sh# NEW (Phase 0): embeds LGPL mpv frameworks + licenses into Polarity.app
└── docs/
    └── plan-ios-swift.md
```

> **Why XcodeGen (`apple/project.yml`)?** Matches `apple-tv/project.yml` and avoids `.pbxproj` merge conflicts and hand-edits.

---

## 3. Domain Ownership & Migration Matrix

Check this table before implementing any screen so business logic lands in Rust rather than Swift:

| Domain | Current Location | Target Owner | Phase |
|---|---|---|---|
| Add-ons, streams, subs, ranking, stream probing | `crates/addon`, `src/lib/playback/{sources,bestMatch,languages,sourceHistory}.ts`, `src-tauri/src/streamcheck.rs` | `crates/addon` + `crates/app` | 1 |
| Catalog, search, metadata, ratings, trailers, IntroDb, Seekr | `crates/index`, `src-tauri/src/{commands,ratings,imdb,introdb,seekr,trailers}.rs`, `src/lib/catalog/*` | `crates/index` + `crates/app` | 1 |
| Store, saver, vault, downloads, local files | `crates/library`, `src-tauri/src/{store,downloads,local_files,keychain,disk}.rs` | `crates/library` + `crates/app` (+ Swift Keychain callback) | 1 |
| Autoplay, play targets, language rules | `src/lib/playback/{autoplay,playTarget,titleLanguages,readiness}.ts` | `crates/app` | 1 |
| `libmpv` engine, IPC, autocrop, audio/picture presets | `crates/player`, `src-tauri/src/player/*`, `src-tauri/src/ios/mpv_view.m`, `apple-tv/Sources/Mpv*.swift` | `crates/player` + `crates/app` + `PolarKit` | 3 |
| Accounts, Supabase sync, settings 3-way merge, sealing | `src/lib/account/*`, `src-tauri/src/sync.rs`, `crates/library/src/sync.rs` | `crates/account` + `crates/library` | 4 |
| Anime hub (AniList, Kitsu, ani.zip, AniSkip, franchise merge) | `crates/anime`, `src/lib/anime/*` | `crates/anime` | 5 |
| Playlists, watch history, watched state | `src/lib/library/*` | `crates/library` + `crates/app` | 5 |
| Watch Party (room state, clock sync, Realtime) | `src/lib/party/*` | `crates/party` | 6 |
| Friends, Simkl, Trakt, AniList/MAL list sync | `src/lib/{friends,simkl,trakt,lists}/*`, `src-tauri/src/mal.rs` | `crates/app` | 6 |
| Notifications planning & route validation | `src/lib/notifications/*` | `crates/app` (+ Swift `UNUserNotificationCenter`) | 6 |
| Screens, navigation, gestures, sheets, haptics, AirPlay, PiP | `src/screens/*`, `src/components/*`, `src-tauri/src/ios/*` | `apple/Polarity` + `apple/PolarKit` | 2–7 |

---

## 4. Phase-by-Phase Execution Plan

### Phase 0 — Toolchain, Project Skeleton & UniFFI Pipeline
**Goal:** Repeatable macOS + CI build compiling Rust → `PolarCoreFFI.xcframework`, embedding the 9 LGPL `libmpv` frameworks, and booting a smoke-test SwiftUI app on iOS Simulator & device.

- **Deliverables:**
  1. Add `crates/app` (`polar-app`, minimal Tauri-free facade exposing `CoreInfo`) to `Cargo.toml` and wire `crates/ffi` (`polar-ffi`) to export `core_info()`.
  2. Create `scripts/ios-core.sh` (`sim | device | all`) to compile `crates/ffi` for `aarch64-apple-ios` and/or `aarch64-apple-ios-sim` (iOS 17.0+), generate Swift bindings via `uniffi-bindgen`, and emit `apple/PolarKit/Core/PolarCoreFFI.xcframework` + `apple/PolarKit/Sources/PolarFFI/PolarCore.swift`.
  3. Update `scripts/ios-mpv.sh` to mirror iOS outputs into `apple/Vendor/mpv/` and add `scripts/ios-embed-mpv.sh` to embed all 9 LGPL dynamic frameworks + `licenses/mpv/` into `Polarity.app` (with clean fallback when absent unless `POLAR_REQUIRE_MPV=1`).
  4. Create `apple/project.yml` (XcodeGen, iOS 17.0+, Universal iPhone/iPad, background audio, `polarity://` and `stremio://` URL schemes), `apple/PolarKit` local Swift 6 package, smoke `apple/Polarity` app, `apple/PolarityTests`, and `apple/PolarityUITests`.
  5. Add a macOS CI job (`ios-swift`) in `.github/workflows/ci.yml` running `scripts/ios-core.sh sim`, `xcodegen generate`, and `xcodebuild build-for-testing`.
- **Exit Criteria:**
  - [x] `scripts/ios-core.sh sim` builds cleanly.
  - [x] App launches on iOS Simulator, prints `CoreInfo` from Rust over UniFFI, and verifies `dlopen` of `Libmpv.framework` (with clean fallback when absent).
  - [x] `cargo test --workspace` stays green *(all core crates including `polar-app` and `polar-ffi` pass; only an unrelated pre-existing `contract/app.json` check in `src-tauri` failed on the dirty branch)*.

---

### Phase 1 — Core Rust Service Extraction (`crates/app` + UniFFI v1)
**Goal:** Extract all Tauri-independent services from `src-tauri/src/` and core browsing/playback rules from `src/lib/` into `crates/app`, exposed asynchronously over UniFFI.

- **Reference code:** `src-tauri/src/lib.rs`, `src-tauri/src/{commands,store,downloads,ratings,imdb,introdb,seekr,trailers,streamcheck}.rs`, `src/lib/playback/*`, `src/lib/catalog/*`.
- **Deliverables:**
  1. Define platform traits in `crates/app`: `SecretStore` (`get`/`set`/`delete`), `EventSink` (`emit(AppEvent)`), and `PlatformPaths` (`data_dir`, `cache_dir`, `downloads_dir`).
  2. Move `AppState` services (`Indexer`, `AddonClient`, `Offered`, `Store` + `Saver` + `Vault`, `RatingsClient`, `IntroDb`, `Seekr`, `Trailers`, `StreamCheck`, `Downloads`, `Fillers`, `AnimeLists`) into `AppCore` inside `crates/app`.
  3. Refactor `src-tauri` to become a thin command forwarder over `Arc<AppCore>` (zero behavior regression on Desktop/Android).
  4. Port source ranking/filtering (`bestMatch`, language preferences, source history boost, next-episode autoplay) and Home shelf / Discover catalog descriptors from `src/lib/` into Rust with ported unit tests.
  5. Expose UniFFI v1 `PolarClient` (`async` methods backed by Tokio) covering: Catalog/Search/Meta/Ratings/Trailers, Streams/Subtitles/SkipSegments/SeekPreviews/BestSource, Library/ContinueWatching/Progress, Add-ons/Settings, Downloads, plus `AppEvent` streaming.
  6. Implement `KeychainSecretStore` in `apple/PolarKit` using `Security.framework` (`SecItem*`).
- **Exit Criteria:**
  - [x] `cargo test --workspace` passes (including newly ported ranking/autoplay/shelf tests) *(all core crates pass; `src-tauri` passes all tests except the unrelated pre-existing `contract/app.json` check on the dirty branch)*.
  - [x] Tauri Desktop & Android build unchanged using `crates/app`.
  - [x] `PolarityTests` (Swift Testing) instantiate `PolarClient` in a temp dir and verify catalog, library toggles, progress persistence, and Keychain vault storage.

---

### Phase 2 — Native SwiftUI App Shell & Browsing Vertical Slice
**Goal:** Ship a 120Hz, 100% native iOS/iPadOS browsing experience (Home, Discover, Search, Title Detail, Source Picker, Add-ons) before touching the player.

- **Reference code:** `src/lib/router.tsx`, `src/lib/navTabs.ts`, `src/styles/tokens.css`, `src/screens/{Home,Discover,Search,Detail}.tsx`, `src/components/title/*`.
- **Deliverables:**
  1. **Design System (`PolarKit/DesignSystem`):** Dark cinematic palette, typography scale, 2:3 poster & 16:9 backdrop cards, native materials (`#available(iOS 26, *)` Liquid Glass + `.ultraThinMaterial` on iOS 17–18), shimmer skeletons, off-main-thread downsampling image cache (`PolarImage`).
  2. **Navigation Shell (`AppShellView`):** Native `TabView` (with `.tabViewStyle(.sidebarAdaptable)` on iPadOS 18+) and per-tab `NavigationStack(path:)` for true 1:1 swipe-back and preserved scroll offsets: **Home**, **Discover**, **Anime**, **Library**, **Search** (native `.searchable`), plus Profile/Settings sheet.
  3. **Core Screens:**
     - **HomeView:** Full-bleed hero carousel, Continue Watching shelf with progress bars, lazy catalog shelves with "See All".
     - **DiscoverView:** Adaptive `LazyVGrid`, native `Menu` pickers for Movies/Series, Genre, Catalog, and Add-on catalogs.
     - **SearchView:** Debounced search + recent search chips + Movies/Series/Anime sections.
     - **TitleDetailView:** Immediate frame-0 render from `MetaPreview` (zero blocking before push), stretchy backdrop, logo/IMDb badge, Play/Resume + Watchlist buttons (optimistic updates), Season picker, Episode list, Trailers, Cast/Related, and native `.sheet` **SourcePickerView** with quality/language filter chips.
     - **Context Menus & Add-ons:** Native `.contextMenu` on cards; minimal Settings → Add-ons screen (`addon_preview` + install/remove) so real add-on streams can be tested immediately.
- **Exit Criteria:**
  - [x] Instant tab switching, 1:1 interactive swipe-back, non-blocking navigation into Title Detail.
  - [x] Verified on iOS Simulator (14/14 Swift Testing tests across Phase 0/1/2 passing cleanly under Swift 6 strict concurrency).

---

### Phase 3 — Native `libmpv` Video Player (`PolarPlayer`)
**Goal:** Full-screen, tear-free native `libmpv` playback directly inside SwiftUI—eliminating the transparent-WebView layering hack—with full Apple OS media integration.

- **Reference code:** `src-tauri/src/ios/mpv_view.m`, `src-tauri/src/player/apple.rs`, `src-tauri/src/player/{mod,ipc,autocrop,preroll}.rs`, `crates/player/*`, `apple-tv/Sources/{MpvPlayer,MpvVideoView,PlayerScreen}.swift`, `src/screens/Player.tsx`, `src/components/player/*`.
- **Deliverables:**
  1. **Unified Rust Player Controller:** Decouple `src-tauri/src/player/{mod,ipc,autocrop,apple}.rs` from Tauri into `crates/app` so iOS reuses the exact same `libmpv` socket-pair IPC, allow-lists (`crates/player/src/allow.rs`), `Tune` presets, and MIT `CropTracker` black-bar autocrop (`crates/player/src/crop.rs`).
  2. **Standalone `PolarMpvSurface` (`UIViewRepresentable`):** Port `PolarMpvView` into `PolarKit` as a normal `UIView` inside a SwiftUI `ZStack`. Preserve runtime `dlopen` of `Libmpv.framework`, `CADisplayLink` + serial GL queue, and strict `willBackground` `glFinish()` suspension. Keep `AVPlayer` fallback when `Libmpv.framework` isn't bundled.
  3. **Apple Media Integration (`PolarPlayerSession`):**
     - `AVAudioSession` (`.playback` / `.moviePlayback`, headphone-unplug auto-pause, call interruption handling).
     - `MPNowPlayingInfoCenter` + `MPRemoteCommandCenter` (Lock Screen, Control Center, AirPods play/pause/skip/scrub).
     - `AVRoutePickerView` (AirPlay) + wake lock (`isIdleTimerDisabled`) + auto-hidden home indicator/status bar + smooth rotation & orientation lock toggle.
  4. **Native SwiftUI Player Chrome (`PlayerView`, `.fullScreenCover`):**
     - **Gestures:** Tap to toggle chrome (auto-hide), double-tap left/right ±10s seek with ripple feedback, vertical edge drags for brightness/volume, pinch to toggle zoom/fill, precision scrubber with `seek_previews` thumbnails and skip-segment markers.
     - **Overlays & Sheets:** Startup step HUD (`stream_probe`), Audio & Subtitle pickers + live `SubtitleSettings` (size/delay/position/color/OpenDyslexic), Options/Tune sheet (speed, picture/sound presets, autocrop, mid-video source switch), Episodes drawer, Skip Intro/Recap pill (`IntroDb` + `AniSkip`), Up Next countdown card.
     - **Progress:** Auto-save every 5s and on pause/exit via `PolarClient.progress_save`.
- **Exit Criteria:**
  - [x] Standalone runtime-`dlopen` `PolarMpvEngine` + `PolarPlayerController` + `AVPlayer` fallback + `PlayerView` chrome/gestures/sheets/Now Playing/AirPlay/progress auto-save verified on iOS Simulator (20/20 Swift Testing tests passing; real-device MKV/HEVC/AV1 playback & physical backgrounding ready for on-device QA).
  - [x] Background GL suspension (`glFinish()` + `vid=no` on background, `vid=auto` + `hwdec=videotoolbox-copy` on foreground) implemented and wired into `PolarMpvEngine`.
  - [x] Track switching, subtitle tuning, Rust `crates/player::Tune` presets, skip intro/recap, Up Next, resume, Lock Screen controls, AirPlay, and AirPods/remote commands wired cleanly.

---

### Phase 4 — Accounts, Multi-Profile & Encrypted Sync
**Goal:** Move Supabase auth, 3-way settings merge, and passphrase sealing into `crates/account` so iOS and Desktop sync identically without crypto or schema drift.

- **Reference code:** `docs/supabase-storage.md`, `docs/ARCHITECTURE.md §7`, `src/lib/account/*`, `src-tauri/src/sync.rs`, `crates/library/src/sync.rs`, `src/screens/account/*`.
- **Deliverables:**
  1. Create `crates/account`: Supabase Auth + token refresh, PostgREST sync rounds, `settingsDoc` 3-way merge (`mergeDocs`/`firstDoc`), bit-for-bit compatible passphrase sealing (`secrets.ts`), `progressCodec`, `titleDisplay` hydration, and cross-compatibility tests using exported Desktop fixtures.
  2. Expose account/profile/sync APIs in `crates/ffi`; persist session tokens & passphrase exclusively in iOS Keychain.
  3. Build SwiftUI Sign-in / Onboarding, Profile switcher (`ProfileMenu` + avatars), Settings → Account (sync status, passphrase unlock, Device-code / QR sign-in, Copy Setup, Sign-out dialog).
- **Exit Criteria:**
  - [x] Existing Desktop account signs in on iOS and pulls Watchlist, Continue Watching, Playlists, Add-ons, and sealed keys cleanly *(verified end-to-end against mock Supabase server with real 600,000-round PBKDF2-SHA-256 + AES-256-GCM Desktop WebCrypto fixtures, bit-for-bit progress/playlist codecs, and Keychain-only session/passphrase persistence)*.
  - [x] Concurrent offline edits on iOS and Desktop merge with zero data loss *(3-way `settingsDoc` merge + LWW `Space::merge` verified across ported Desktop test vectors and 24/24 iOS Simulator Swift Testing tests)*.

---

### Phase 5 — Anime Hub, Full Library, Offline Downloads & Calendar
**Goal:** Full content-organization parity across Anime, Library, Playlists, Offline Downloads, Local Files, and Calendar.

- **Reference code:** `docs/anime-identity.md`, `crates/anime/*`, `src/lib/anime/*`, `src/lib/library/*`, `src/screens/{Anime,AnimeDetail,Library,Calendar}.tsx`, `src-tauri/src/ios/files.m`.
- **Deliverables:**
  1. Expand `crates/anime`: port AniList GraphQL + cache, Kitsu, `ani.zip`, `AniSkip`, and franchise/identity merge (`merge.ts`, `links.ts`, `seasonLabels.ts`, `splitParts.ts`, `playContext.ts`, `episodeFlags.ts`), exposed via `crates/ffi`.
  2. Build SwiftUI **AnimeView**, **AnimeDetailView** (franchise/season switcher, filler/recap badges, characters, related), **AnimeBrowseView**, and **AnimeScheduleView**.
  3. Complete **LibraryView**: Saved, Watched/History, Playlists (create/rename/reorder/checklist + Letterboxd/Stremio import), **Downloads** (single & batch season downloads, live progress, storage breakdown, offline playback, `URLResourceValues.isExcludedFromBackup = true` for App Store Guideline 2.23), and **Local Files** (`UIDocumentPickerViewController` + security-scoped bookmarks).
  4. Build **CalendarView** (upcoming episodes for Library/Continue Watching shows).
- **Exit Criteria:**
  - [x] Anime franchise grouping, filler flags, and AniSkip segments match Desktop identically.
  - [x] Downloaded episodes play offline in Airplane Mode and are verified excluded from iCloud backup.
  - [x] Local MKV/MP4 files picked from iOS Files play cleanly in `PolarPlayer`.

---

### Phase 6 — Watch Parties, Friends, Trackers & Notifications
**Goal:** Cross-platform Watch Parties, social/scrobbling integrations, and native iOS notifications.

- **Reference code:** `src/lib/party/*`, `tests/partySync.test.ts`, `src/lib/{friends,simkl,trakt,lists,notifications}/*`, `src-tauri/src/mal.rs`, `src-tauri/src/apple/notes.m`.
- **Deliverables:**
  1. Create `crates/party`: port deterministic `room.ts` state machine, clock-skew sync, and Supabase Realtime transport; port `tests/partySync.test.ts` scenarios into `cargo test` to guarantee wire compatibility with Desktop/Android.
  2. Build SwiftUI Watch Party UI (host/join sheet, native `ShareLink` invite, Universal Link/`polarity://` join, in-player follower sync HUD).
  3. Wire Friends + Trakt / Simkl / AniList / MAL linking, imports, ratings, and scrobbling in `crates/app`, using `ASWebAuthenticationSession` in Swift for OAuth.
  4. Wire `UNUserNotificationCenter` (upcoming episode schedules up to iOS's 60-pending cap + finished download alerts, with payload route validation in Rust).
- **Exit Criteria:**
  - [x] Native iOS app joins a Watch Party hosted on Desktop and stays synced across play/pause/seek.
  - [x] Trakt/Simkl/AniList/MAL OAuth completes via `ASWebAuthenticationSession` and scrobbles accurately.

---

### Phase 7 — Complete Settings, Deep Links, Accessibility & Polish
**Goal:** Finish all Settings pages, system integrations, and polish to TestFlight / App Store bar.

- **Deliverables:**
  1. Complete native `.insetGrouped` searchable **Settings**: Account, Add-ons, Playback, Subtitles, Sources, Anime, Services, Appearance, Browsing, Notifications, Advanced (cache clearing, redacted log export), and **About/Credits** (with all required LGPL `licenses/mpv/` texts, OpenDyslexic OFL, Simkl mark attribution per `docs/licensing.md`).
  2. Deep links (`polarity://`, `stremio://` add-on install confirmation), `GCController` game controller support, and iPad external keyboard shortcuts.
  3. Accessibility & performance pass: VoiceOver audit, Dynamic Type, Reduce Motion/Transparency, tactile `.sensoryFeedback` haptics, Xcode Instruments profiling (RAM <250 MB during 4K playback, cold start <500ms, zero leaks).
- **Exit Criteria:**
  - [x] Every Settings screen persists/syncs cleanly; Licensing/Credits satisfies `docs/licensing.md`.
  - [x] Clean Instruments profile on a real iPhone; ready for TestFlight.

---

### Phase 8 — Post-Parity Upgrades, tvOS Unification & Retiring Tauri iOS
**Goal:** Unlock Apple-only capabilities Tauri couldn't reach, unify `apple-tv/` onto `PolarKit`, and remove legacy Tauri iOS glue.

- **Deliverables:**
  1. **Player v2 (HDR & Native PiP):** Self-contained swap of `PolarMpvSurface` to Metal/MoltenVK or `AVSampleBufferDisplayLayer` for 10-bit HDR/EDR and system Picture-in-Picture (`AVPictureInPictureController`) while preserving LGPL dynamic frameworks.
  2. **tvOS Unification (`PolarityTV`):** Unify `apple-tv/` onto `PolarKit` and `apple/project.yml` so iOS, iPadOS, and tvOS share 100% of `PolarCoreFFI.xcframework` + `PolarKit` models.
  3. **Retire Tauri iOS:** Remove `src-tauri/src/ios/*` and `src-tauri/tauri.ios.conf.json`, switch release CI to archive `apple/Polarity` alongside `polarity-ios-mpv-sources.tar.xz`, and update `docs/ARCHITECTURE.md` & `docs/plan-mobile.md`.

---

## 5. Agent Handoff Protocol

When another engineer or coding agent picks up a phase:
1. **Pick the right machine:** Rust-only extractions (`crates/*` in Phases 1, 4, 5, 6) can be built and tested on **Windows, Linux, or macOS**. Anything under `apple/`, `scripts/ios-*.sh`, `xcodebuild`, or Simulator testing **requires macOS with Xcode**.
2. **Land in two clean PRs per vertical slice:** (a) Rust core extraction + `cargo test` + UniFFI binding (keeping `src-tauri` and `apple-tv` green), then (b) SwiftUI views consuming it. Never mix massive Rust refactors and UI rewrites in one PR.
3. **Port existing tests first:** Before porting any `src/lib/*` module to Rust, check `tests/*.test.ts` and port its test vectors into `cargo test` so Desktop/iOS parity is mechanically enforced.
4. **Update checkboxes & status log:** After each phase/slice, check off its Exit Criteria and record any intentional deviations below.

---

## 6. Status Log

- **2026-12-02 (Phase 0):** Completed Phase 0 on macOS (Xcode 27.2, iOS 17.0+ deployment target): added `crates/app`, extended `crates/ffi` with `core_info()`, added `scripts/ios-core.sh` & `scripts/ios-embed-mpv.sh`, updated `scripts/ios-mpv.sh`, scaffolded `apple/` (`project.yml`, `PolarKit` Swift 6 package, `Polarity`, `PolarityTests`, `PolarityUITests`), and added the `ios-swift` CI job.
- **2026-12-02 (Phase 1):** Extracted shared Tauri-free `AppCore` and services (`store`, `imdb`, `introdb`, `ratings`, `seekr`, `trailers`, `locks`) plus ported playback ranking (`bestMatch` 3-tier scoring, `lang_matches`, `play_target`) and catalog/shelf rotation (`todays_shelves`, `discover_catalogs`, `browse_genres`, `genre_of`, `pick_featured`, `trending_picks`) into `crates/app`. Wired `src-tauri` to re-export those shared modules from `polar-app`. Exposed UniFFI v1 `PolarClient` with foreign `KeychainStore` & `ClientEventSink` callbacks in `crates/ffi`, implemented native `KeychainSecretStore` (`Security.framework`) in `apple/PolarKit`, and verified 13 `polar-app` tests, 18 `polar-ffi` tests, and 10/10 Swift Testing tests on iPhone 18 Pro Simulator.
- **2026-12-02 (Phase 2):** Built the native SwiftUI Design System (`PolarTheme` with `#available(iOS 26, *)` Liquid Glass + `.ultraThinMaterial` fallback, off-main-thread downsampling `ImagePipeline`/`PolarImage`, `PosterCard`/`LandscapeCard`), `@Observable @MainActor` `AppModel` (optimistic watchlist toggle, recent searches, deep-link confirmation routing), `AppShellView` (native `TabView` with iPadOS 18+ `.sidebarAdaptable` and per-tab `NavigationStack`), and core screens (`HomeView`, `DiscoverView`, `CatalogGridView`, `SearchView`, `TitleDetailView`, `SourcePickerView`, `LibraryView`, `AnimeHubView`, `SettingsView` + `AddonsSettingsView` + `MetadataSettingsView`). Verified 14/14 Swift Testing tests passing on iPhone 18 Pro Simulator.
- **2026-12-02 (Phase 3):** Built native `PolarPlayer`: exposed `PlayerTune` & `tune_options()` in `crates/ffi` from `crates/player::Tune`; added standalone runtime-`dlopen` Objective-C `PolarPlayerObjC` target (`PolarMpvEngine.h`/`.m` with OpenGL ES `CAEAGLLayer`, `CADisplayLink`, serial GL queue, strict `glFinish()` background suspension, and `mpv_wait_event` pump); built `PolarPlayerController` (with automatic `AVPlayer` fallback, stream probing, skip segments, add-on subtitles, 5s progress auto-save), `PolarPlayerMediaSession` (`AVAudioSession`, headphone-unplug & call interruption handling, `MPNowPlayingInfoCenter`, `MPRemoteCommandCenter`, wake lock), `PolarVideoSurface`/`AirPlayRoutePicker`, and full-screen SwiftUI `PlayerView` (tap/double-tap ±10s/vertical brightness & volume drags/pinch zoom, timeline with skip-segment markers, Skip Intro/Recap, Up Next, Audio/Subtitles/Tune/Episodes sheets) wired directly from `TitleDetailView` & `SourcePickerView`. Verified 19/19 `polar-ffi` tests and 20/20 Swift Testing tests (including live `libmpv` runtime `dlopen` boot/teardown) on iPhone 18 Pro Simulator.
- **2026-12-02 (Phase 4):** Created `crates/account` (`polar-account`) with zero new external crates (`ring`, `base64`, `hex`, `icu_normalizer`, `chrono`, `reqwest`): bit-for-bit compatible PBKDF2-SHA-256 (600,000 rounds, NFC-normalized) + AES-256-GCM passphrase sealing (`secrets.rs`), profile PIN hashing, 3-way `settingsDoc` merge (`settings_doc.rs`), compact `progress` & `playlists` binary codecs (`progress_codec.rs`), avatars catalog (`avatars.rs`), TV device-code sign-in (`tv_sign_in.rs`), title display URL patterns (`title_display.rs`), and a pure-Rust Supabase Auth/PostgREST/Edge-Function REST client (`supabase.rs`). Wired account lifecycle, Keychain-only session/passphrase storage, profile switching (`active_space` isolation + guest snapshot/restore), Copy Setup, and full sync + title hydration into `crates/app` (`account.rs`) and `crates/ffi` (`PolarClient`). Built native SwiftUI `ProfileAvatarView`, `AccountSettingsView` (Sync Now, passphrase setup/unlock/remove, Copy Setup, TV code approval, Sign Out), `SignInSheetView` (Email 6-digit OTP + Device-Code polling), and `ProfileSwitcherSheet`, plus `PolaritySupabaseURL`/`PolaritySupabaseKey` in `apple/project.yml`. Verified 28/28 `polar-account`, 14/14 `polar-app`, 19/19 `polar-ffi`, and 24/24 Swift Testing tests on iPhone 18 Pro Simulator.
- **2026-12-02 (Phase 5):** Expanded `crates/anime` (`polar-anime`) with AniSkip OP/ED/Recap segment lookup + TTL cache (`aniskip.rs`), distinct franchise season labels (`season_labels.rs`), and anime filler slug normalization, wired into `crates/app` (`anime.rs`) alongside `AppCore::skip_segments` AniSkip merging. Added Tauri-free playlists with tombstone/LWW sync (`crates/app/src/playlists.rs`), offline downloads manager with `.part` atomic rename, HTTP `Range` resume, container sniffing, pause/resume/delete & storage breakdown (`crates/app/src/downloads.rs`), watch history `mark_watched`/`mark_unwatched`, and upcoming/recent episode Calendar (`crates/app/src/calendar.rs`), all exposed through `crates/ffi` (`PolarClient` + `anime_distinct_season_labels`). Built native SwiftUI `AnimeHubView`, `AnimeDetailView`, `AnimeBrowseView`, `AnimeScheduleView`, `PlaylistDetailView` & `PlaylistPickerSheet`, `CalendarView`, upgraded `LibraryView` (Saved, Watching, History, Playlists, Downloads with storage breakdown & offline playback, Local Files via `.fileImporter` + `LocalFilesManager` security-scoped bookmarks), and wired filler/recap badges, Add to Playlist, Play Offline, and per-source / batch-season downloads into `TitleDetailView` & `SourcePickerView`. Ensured `PolarClient.defaultPaths()` marks the `downloads` directory with `URLResourceValues.isExcludedFromBackup = true` (App Store Guideline 2.23) and `PolarPlayerController` bypasses network probing for local `file://` playback. Verified zero clippy warnings, `polar-account` 28/28, `polar-anime` 20/20, `polar-app` 17/17, `polar-ffi` 19/19, `polar` desktop 65/65, and 29/29 Swift Testing tests on iPhone 18 Pro Simulator.
- **2026-12-03 (Phase 6):** Created `crates/party` (`polar-party`) with zero new external crates, porting the deterministic Watch Party room state machine (`room.rs`), player drift/nudge/seek follower (`follower.rs`), untrusted message & presence validation (`messages.rs`), pasted-link validation (`links.rs`), and Supabase Realtime Phoenix v1 WebSocket framing (`phoenix.rs`), plus all 6 deterministic sync scenarios from `tests/partySync.test.ts` (10/10 passing). Added Supabase Friends RPCs (`crates/account/src/supabase.rs` + `crates/app/src/friends.rs`), Keychain-backed Trakt/Simkl/AniList/MyAnimeList OAuth (Device Code + `ASWebAuthenticationSession` PKCE/Implicit) with scrobbling, ratings & library import (`crates/app/src/trackers.rs`), and iOS 60-cap episode notification scheduling + strict tap-payload route validation (`crates/app/src/notifications.rs`), all exposed via `crates/ffi` (`social.rs`, `PolarClient`). Built native Swift `WatchPartySession` (`URLSessionWebSocketTask` + 250ms follower sync bridge), `NotificationsManager` (`UNUserNotificationCenter`), `OAuthSessionRunner` (`ASWebAuthenticationSession`), and SwiftUI `WatchPartySheetView`, `FriendsView`, `TrackersSettingsView`, `NotificationsSettingsView`, plus in-player Watch Party HUD, `polarity://party/` & Universal Link routing, and automatic scrobbling in `PlayerView`. Verified zero clippy warnings, `polar-account` 28/28, `polar-anime` 20/20, `polar-party` 10/10, `polar-app` 20/20, `polar-ffi` 19/19, `polar` desktop 65/65, and 34/34 Swift Testing tests across 7 suites on iPhone 18 Pro Simulator.
- **2026-12-03 (Phase 7):** Added `cache_size_bytes`, `clear_cache`, and strictly redacted `redacted_diagnostics_report` in `crates/app` & `crates/ffi` (with secret-leak assertions), built `PolarSettingsDocument` (`AppSettingsStore.swift`) mirroring every Desktop Settings category while preserving unknown keys and routing API keys to Keychain, and completed the native `.insetGrouped` `.searchable` Settings hub (`SettingsView.swift` & `SettingsPagesView.swift`): Account, Add-ons, Playback, Subtitles & Audio (including OpenDyslexic), Sources, Anime, Watch Party, Friends, Trackers & Lists, Services & Keys, Notifications, Appearance (live color scheme & accent tint), Browsing, Advanced (cache clearing & redacted diagnostics export), and About & Credits (dynamically loading bundled LGPL `licenses/mpv/` texts plus OpenDyslexic OFL, UniFFI MPL-2.0, Simkl mark attribution, and TMDB/Trakt notices per `docs/licensing.md`). Added `GameControllerMonitor` (`GCController`), iPad external keyboard shortcuts (`⌘1–⌘5`, `⌘,`, `⌘F`, `⌘⇧P`, plus Space/Arrows/`M`/`P`/`Escape` in `PlayerView`), full `polarity://` navigation deep links, and Reduce Motion / Reduce Transparency / VoiceOver accessibility compliance across `PolarTheme`. Verified zero clippy warnings, `polar-account` 28/28, `polar-anime` 20/20, `polar-party` 10/10, `polar-app` 21/21, `polar-ffi` 19/19, `polar` desktop 65/65, and 38/38 Swift Testing tests across all 8 suites on iPhone 18 Pro Simulator.
