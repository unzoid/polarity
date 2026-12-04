import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";

import * as fx from "./fixtures";
import { SAGA_FILLER } from "./longAnime";
import { fakeAccount, startSignedOut } from "./account";
import type { Download } from "../../library/downloads";
import type { NativeDialog } from "../nativeDialogs";
import type { NativeTabsState } from "../nativeTabs";
import { showFakeTabBar } from "./tabBar";
import type { AnimeLink } from "../../library/identity";
import type { LibraryItem, MetaPreview, Progress, Settings } from "../../types";

/**
 * A stand-in for the native shell, for looking at the screens in a plain
 * browser (fake.html, `vite` dev server only; never in the app's build).
 * Answers every command from fixtures.ts and keeps changes in memory, so
 * the library, progress and settings behave until the page reloads. The
 * player is the built-in one (mpv is reported missing); sources link to
 * media.example, which a browser test can answer with a file to play.
 */

const library: LibraryItem[] = [...fx.library];
let addons = [...fx.addons];
const seeded = fx.DOWNLOADS ? fx.seededDownloads() : undefined;
const progress: Progress[] = [...fx.progress];
// Episodes watched through (the seeded downloads' marks): read per title only, history keeps one entry each.
const watchedEpisodes: Progress[] = seeded?.watched ?? [];
const animeLinks = new Map<number, AnimeLink>();
// A download finishes the moment it starts; the file is only a name.
let downloads: Download[] = seeded?.downloads ?? [];
// `fake.html?theme=black` and the like start with that setting changed.
const params = new URLSearchParams(location.search);
params.delete("worst"); // fixtures.ts's worst-case switch, not a setting
params.delete("phone"); // dev-only phone emulation switch, not a setting
params.delete("films"); // and its README-screenshot switch
params.delete("downloads"); // and #15's many-downloads switch
params.delete("logos"); // and #437's every-title-has-a-logo switch
const secretsPlace = params.get("secretsPlace") ?? "keychain"; // Settings → Account's "On this device"
params.delete("secretsPlace");
// `fake.html?account=1`: signed in, with watch parties in this page (account.ts); read by lib/account in dev builds only.
// `?account=signed-out`: the same account, starting at the sign-in screen. Without `?account`, stay local even if `.env` names Supabase.
(globalThis as { __polarFakeAccount?: unknown }).__polarFakeAccount = params.get("account") ? fakeAccount : null;
if (params.get("account") === "signed-out") startSignedOut();
params.delete("account");
params.delete("friends"); // `&friends=1`: the profile starts with Friends on (account.ts)
// `?sources=filtered`: Settings → Sources' filters left out every source the add-ons found; `?sources=none`: no
// add-on was asked (#435).
const sourcesCase = params.get("sources");
params.delete("sources");
let settings: Settings = { ...fx.settings, ...Object.fromEntries(params) };

type Args = Record<string, unknown>;

const deepLinks: string[] = [];
(globalThis as { __polarFakeDeepLink?: (url: string) => void }).__polarFakeDeepLink = (url) => {
  deepLinks.push(url);
  void emit("deep-link");
};

/**
 * The system keychain (src-tauri/src/keychain.rs), kept in this tab's session storage so that, like the real one,
 * it outlives a reload. Without it a value moved into the "keychain" was dropped, and a reload lost it.
 */
const KEYCHAIN = "fake.keychain.";
const commands: Record<string, (a: Args) => unknown> = {
  keychain_get: (a) => sessionStorage.getItem(KEYCHAIN + String(a.name)),
  keychain_set: (a) => void sessionStorage.setItem(KEYCHAIN + String(a.name), String(a.value)),
  keychain_delete: (a) => void sessionStorage.removeItem(KEYCHAIN + String(a.name)),
  store_problem: () => null,
  secrets_place: () => secretsPlace,
  settings_get: () => ({ ...settings, metadataSource: "TMDB" }),
  settings_defaults: () => fx.settings,
  settings_set: (a) => (settings = a.settings as Settings),
  settings_reset: () => (settings = { ...fx.settings }),
  catalog: (a) => fx.catalogPage(String(a.ty), String(a.id), Number(a.skip ?? 0)),
  recommend: (a) => (a.ty === "series" ? fx.series : fx.movies).slice(3, 15),
  search: (a) => {
    const q = String(a.query).toLowerCase();
    const hit = (m: MetaPreview) => m.name.toLowerCase().includes(q);
    if (fx.WORST === "empty") return { movies: [], series: [] };
    return { movies: [...fx.movies, ...fx.searchStubs.movies].filter(hit), series: [...fx.series, ...fx.searchStubs.series].filter(hit) };
  },
  search_movies: (a) => {
    const q = String(a.query).toLowerCase();
    return fx.movies.filter((m) => m.name.toLowerCase().includes(q) && (a.year == null || m.releaseInfo === String(a.year)));
  },
  smart_search: () => ({ hits: [], mode: "semantic", correctedTitle: null, signals: [], elapsedMs: 0.4 }),
  smart_search_v2: (a) => {
    const req = (a.req ?? {}) as { query?: string; pivot?: { anchorId?: string; anchorTitle?: string } | null };
    const q = String(req.query ?? "").trim();
    const low = q.toLowerCase();
    const all = [...fx.movies, ...fx.series];
    const matched = q
      ? all.filter((m) => m.name.toLowerCase().includes(low) || (m.genres ?? []).some((g) => low.includes(g.toLowerCase())))
      : req.pivot
        ? all.slice(0, 12)
        : [];
    const exact = matched.find((m) => m.name.toLowerCase() === low);
    const hits = matched.slice(0, 24).map((m, idx) => ({
      preview: m,
      hit: {
        id: m.id,
        tmdbId: null,
        anilistId: null,
        title: m.name,
        mediaType: m.type,
        isMovie: m.type === "movie",
        year: Number(m.releaseInfo?.match(/\d{4}/)?.[0] ?? 2020),
        runtime: m.type === "movie" ? 110 : 45,
        country: "US",
        genres: m.genres ?? [],
        acclaim: 0.78,
        notability: 0.82,
        certBucket: 3,
        score: Math.max(0.2, 1 - idx * 0.04),
        exactTitle: exact?.id === m.id,
        matchReasons: m.genres?.slice(0, 2) ?? [],
        whyTags: [],
      },
    }));
    return {
      query: q,
      intent: req.pivot
        ? { kind: "pivotLike", anchorId: req.pivot.anchorId ?? "", anchorTitle: req.pivot.anchorTitle ?? "" }
        : exact
          ? { kind: "exactTitle", anchorId: exact.id, anchorTitle: exact.name }
          : { kind: "semanticVibe" },
      confidence: exact ? 0.96 : 0.72,
      shouldFetchLiveText: !req.pivot && (!!exact || hits.length < 4),
      mode: exact ? "exact" : "semantic",
      correctedTitle: null,
      signals: req.pivot
        ? [{ id: `pivot:${req.pivot.anchorId ?? ""}`, kind: "pivot", label: `Like: ${req.pivot.anchorTitle ?? "Title"}`, removable: true, hardFilter: false }]
        : [],
      relaxations: [],
      disambiguationQuery: null,
      disambiguationLabel: null,
      hits,
      neighbors: exact ? hits.slice(1, 9) : [],
      elapsedMs: 0.5,
    };
  },
  hydrate_smart_hits: () => [],
  youtube_embed_origin: () => Promise.reject({ code: "unsupported", message: "not in the fake shell" }),
  meta: (a) => fx.meta(String(a.id)) ?? Promise.reject({ code: "not_found", message: "not found" }),
  meta_display: (a) => fx.meta(String(a.id)) ?? Promise.reject({ code: "not_found", message: "not found" }),
  // TMDB title N is the fixtures' Nth movie or show here (tt9100000 + N, tt9200000 + N); from 900000 on there's no IMDb id (#208).
  // Every show has a made-up DVD order: discs of four, its specials left out (lib/library/episodeOrder.ts).
  episode_orders: (a) => {
    const n = fx.meta(String(a.id))?.videos.filter((v) => v.season > 0).length ?? 0;
    return n ? [{ id: "aa01", name: "DVD Order", kind: "dvd", episodeCount: n, groupCount: Math.ceil(n / 4) }] : [];
  },
  episode_order: (a) => {
    const ids = (fx.meta(String(a.id))?.videos ?? []).filter((v) => v.season > 0).map((v) => v.id);
    const groups = Array.from({ length: Math.ceil(ids.length / 4) }, (_, i) => ({ name: `Disc ${i + 1}`, episodes: ids.slice(i * 4, i * 4 + 4) }));
    return a.order === "aa01" ? { id: "aa01", name: "DVD Order", kind: "dvd", groups } : Promise.reject({ code: "not_found", message: "not found" });
  },
  imdb_for_tmdb: (a) => (Number(a.id) < 900000 ? `tt${(a.ty === "series" ? 9200000 : 9100000) + Number(a.id)}` : null),
  person: (a) => fx.person(Number(a.id)) ?? Promise.reject({ code: "not_found", message: "not found" }),
  streams: () =>
    sourcesCase === "filtered" ? { streams: [], failed: [], hidden: 5 } : sourcesCase === "none" ? { streams: [], failed: [], asked: [] } : fx.streams(),
  subtitles: () => [],
  // `polar.fakeIntro` in localStorage: every video opens with an 80-second intro to skip (#331).
  skip_segments: () => (localStorage.getItem("polar.fakeIntro") ? { intro: { start: 0, end: 80 } } : {}),
  // A linked MyAnimeList list (#84): a made-up account with a short list; sign-ins aren't faked.
  mal_api: (a) => fakeMal(a as { method: string; path: string; token: string }),
  mal_token: () => Promise.reject({ code: "upstream", message: "not in the fake shell" }),
  seek_previews: () => null,
  ratings: () =>
    fx.WORST
      ? { rottenTomatoes: 100, audience: 0, metacritic: 100, letterboxd: 5, trakt: 100, tmdb: 0, imdb: 10 }
      : { rottenTomatoes: 91, audience: 87, metacritic: 78, letterboxd: 3.9, trakt: 84, tmdb: 81, imdb: 8.2 },
  // None: the chart shows the fixtures' own episode ratings.
  episode_ratings: () => [],
  // Import Playlist: any list link reads as the fixtures' first films, then one the catalog doesn't have.
  letterboxd_list: () => ({
    name: "A Made-Up List",
    films: [...fx.movies.slice(0, 6).map((m) => ({ name: m.name, year: Number(m.releaseInfo) || undefined })), { name: "A Film Nobody Lists", year: 1990 }],
    truncated: false,
  }),
  trailer: () => null,
  addons_list: () => addons,
  // No TVs on the network and no other players installed here.
  cast_devices: () => [],
  external_players: () => [],
  addon_set_enabled: (a) => void (addons = addons.map((x) => (x.manifest.id === a.id ? { ...x, disabled: !a.enabled } : x))),
  addon_reorder: (a) => {
    const ids = a.ids as string[];
    const at = (x: (typeof addons)[number]) => (ids.includes(x.manifest.id) ? ids.indexOf(x.manifest.id) : ids.length);
    addons = [...addons].sort((x, y) => at(x) - at(y));
  },
  // Install links (#163): any example.com add-on answers; an address with "broken" in it doesn't. Installs are counted.
  addon_preview: (a) =>
    String(a.url).includes("broken")
      ? Promise.reject({ code: "network", message: "network: error sending request" })
      : { id: "example.linked", version: "1.0.0", name: "Linked Add-on", description: "An add-on from an install link.", types: ["movie"], resources: ["stream"] },
  addon_install: (a) => {
    const w = window as { __addonInstalls?: string[] };
    (w.__addonInstalls ??= []).push(String(a.url));
    const addon = { manifestUrl: String(a.url), manifest: { id: "example.linked", version: "1.0.0", name: "Linked Add-on", types: ["movie"], resources: ["stream"] } };
    addons = [...addons.filter((x) => x.manifest.id !== addon.manifest.id), addon as (typeof addons)[number]];
    return addon;
  },
  // Open Stremio links in Polarity (#163): each change is kept for browser tests to read.
  stremio_links_set: (a) => void ((window as { __stremioLinks?: boolean[] }).__stremioLinks ??= []).push(!!a.on),
  // What iOS's tab bar was last told to show (components/NativeTabs.tsx).
  native_tabs: (a) => {
    (window as { __nativeTabs?: unknown }).__nativeTabs = a.tabs;
    showFakeTabBar(a.tabs as NativeTabsState);
  },
  addon_catalog: (a) => fx.addonCatalog(String(a.addon), String(a.ty), String(a.id), a.extra as [string, string][]),
  addons_bundled: () => [],
  library_list: () => library,
  library_toggle: (a) => {
    const item = a.item as MetaPreview;
    const at = library.findIndex((l) => l.id === item.id);
    if (at >= 0) library.splice(at, 1);
    else library.unshift({ id: item.id, type: item.type, name: item.name, poster: item.poster, addedAt: Date.now() });
    return at < 0;
  },
  progress_for: (a) => [...progress, ...watchedEpisodes].filter((p) => p.metaId === a.metaId),
  progress_save: (a) => void progress.unshift(a.progress as Progress),
  progress_save_many: () => undefined,
  library_import: (a) => {
    const { library: items, progress: rows } = a as { library: LibraryItem[]; progress: Progress[] };
    const fresh = items.filter((i) => !library.some((l) => l.id === i.id));
    library.unshift(...fresh);
    progress.unshift(...rows);
    return { library: fresh.length, progress: rows.length };
  },
  library_export: (a) => `polarity-${a.format === "csv" ? "history" : "library"}-2026-01-01.${a.format === "csv" ? "csv" : "json"}`,
  anime_links_import: (a) => {
    const links = (a as { links: AnimeLink[] }).links.filter((l) => (animeLinks.get(l.anilist)?.updatedAt ?? -1) < l.updatedAt);
    for (const l of links) animeLinks.set(l.anilist, l);
    return links.length;
  },
  continue_watching: () => progress,
  watch_history: () => progress,
  anime_links: () => [...animeLinks.values()],
  link_anime: (a) => {
    const link = (a as { link: Omit<AnimeLink, "updatedAt"> }).link;
    animeLinks.set(link.anilist, { ...link, updatedAt: Date.now() });
    return true;
  },
  unlink_anime: (a) => animeLinks.delete((a as { anilist: number }).anilist),
  anime_ids: () => null,
  anime_show_info: () => ({ isAnime: false }),
  anime_characters: () => [],
  anime_details: () => ({ anilistId: 0 }),
  anime_home: () => {
    const hook = (window as { __polarFakeAnime?: { home?: () => unknown } }).__polarFakeAnime?.home;
    if (hook) return hook();
    return { season: [], trending: [], upcoming: [], top: [], popular: [], movies: [] };
  },
  anime_shelf: () => ({ items: [], hasNextPage: false }),
  anime_schedule: () => [],
  anime_browse: (a) => {
    const hook = (window as { __polarFakeAnime?: { browse?: (q: Record<string, unknown>) => unknown } }).__polarFakeAnime?.browse;
    if (hook) return hook((a.query ?? {}) as Record<string, unknown>);
    return { items: [], hasNextPage: false };
  },
  // The invented two-series franchise's long series has filler (its tab's toolbar has Skip filler, #426).
  anime_episode_flags: (a) => ((a as { malId?: number }).malId === SAGA_FILLER.mal ? { filler: SAGA_FILLER.filler, recap: [] } : { filler: [], recap: [] }),
  anime_cache: () => ({ path: "~/.cache/polar/anime", bytes: 1_843_200 }),
  downloads_list: () => downloads,
  // iOS's own menus and sheets (nativeDialogs.ts): the action a test named in __polarFakeDialogPick is tapped, once;
  // otherwise the dialog goes away untouched.
  native_dialog: (a) => {
    const w = window as { __polarFakeDialogPick?: string };
    const pick = w.__polarFakeDialogPick;
    w.__polarFakeDialogPick = undefined;
    const all = (a.dialog as NativeDialog).actions.flatMap((x) => [x, ...(x.children ?? [])]);
    return all.find((x) => x.label === pick)?.id ?? null;
  },
  // Files on this device (#204): none opened, and the file dialog is cancelled.
  local_recent: () => [],
  local_pick: () => [],
  download_start: (a) => {
    const { req } = a as { req: Omit<Download, "id" | "file" | "received" | "state" | "addedAt"> & { videoId: string } };
    const { videoId, ...rest } = req;
    const nulls = Object.fromEntries(Object.entries(rest).filter(([, v]) => v !== null));
    downloads = [{ ...nulls, id: videoId, file: `/downloads/${videoId}.mkv`, received: 1, total: 1, state: "done", addedAt: Date.now() } as Download, ...downloads];
  },
  download_remove: (a) => void (downloads = downloads.filter((d) => d.id !== a.id)),
  download_reveal: () => undefined,
  // Notifications (#209): what would be shown or planned is kept for browser tests to read.
  notifications_permission: () => "granted",
  notifications_request: () => "granted",
  notifications_show: (a) => void ((window as { __notes?: unknown[] }).__notes ??= []).push(a.note),
  notifications_plan: (a) => void ((window as { __plannedNotes?: unknown }).__plannedNotes = a.notes),
  notifications_take_launch: () => null,
  download_pause: (a) => void (downloads = downloads.map((d) => (d.id === a.id ? { ...d, state: "paused" } : d))),
  download_resume: (a) => void (downloads = downloads.map((d) => (d.id === a.id ? { ...d, state: "downloading" } : d))),
  downloads_storage: () => ({ dir: "~/Videos/Polarity", free: null, custom: false }),
  // The download folder: no SD card, the folder dialog cancelled, the default kept.
  downloads_volumes: () => [],
  downloads_pick_folder: () => null,
  downloads_set_folder: () => ({ dir: "~/Videos/Polarity", free: null, custom: false }),
  controllers_list: () => [],
  mpv_available: () => false,
  mpv_thumbs_available: () => false,
  mpv_thumb: () => ({ status: "unavailable", reason: "no-reader" }),
  // The screen's brightness (the player's swipe, iOS): what the screen was told is kept for browser tests to read.
  player_brightness: () => (window as { __brightness?: number }).__brightness ?? 0.5,
  player_set_brightness: (a) => void ((window as { __brightness?: number | null }).__brightness = a.level as number | null),
  // Discord: what the player sends is kept for browser tests to read.
  discord_available: () => true,
  discord_presence: (a) => void ((window as { __discord?: unknown[] }).__discord ??= []).push(a.activity),
  // polarity:// links, and stremio:// ones (#163), as `__polarFakeDeepLink(url)` opens them (#153).
  deep_links_take: () => deepLinks.splice(0),
  resolve_stream: (a) => {
    const stream = a.stream as { url?: string; infoHash?: string };
    return stream.infoHash ? { kind: "torrent" } : { kind: "url", url: stream.url };
  },
  // Each open is counted for browser tests (#137); the fake has no engine.
  torrent_open: () => {
    const w = window as { __torrentOpens?: number };
    w.__torrentOpens = (w.__torrentOpens ?? 0) + 1;
    return Promise.reject({ code: "unsupported", message: "Torrent sources play in the app, not in the browser." });
  },
  torrent_close: () => undefined,
  stream_probe: (a) => a.url,
  // One source a placeholder, the rest quick (#21).
  stream_ready: (a) =>
    String(a.url).endsWith("/1.mp4")
      ? { state: "notReady", reason: "Not ready at the source" }
      : String(a.url).endsWith(".html")
        ? { state: "notReady", reason: "Answered with a page, not a video" }
        : { state: "ready", ms: 400 },
  space_untitled: () => [],
  sync_changes: () => ({ library: [], progress: [], links: [], cursor: 0, pulledAt: null }),
  // Window, app and plugin calls: answered with nothing.
  "plugin:app|version": () => "0.17.0",
  "plugin:window|is_fullscreen": () => false,
  "plugin:window|is_maximized": () => false,
  "plugin:window|is_minimized": () => false,
  // Pin window (#266): what the window was told is kept for browser tests to read.
  window_can_pin: () => true,
  ...Object.fromEntries(
    ["set_always_on_top", "set_resizable", "set_minimizable", "set_maximizable"].map((name) => [
      `plugin:window|${name}`,
      (a: Args) => void (((window as { __window?: Record<string, unknown> }).__window ??= {})[name] = a.value),
    ]),
  ),
};

/** The native MyAnimeList relay's answer for the fake account: its whole list, an entry, a change saved. */
function fakeMal({ method, path, token }: { method: string; path: string; token: string }) {
  const answer = (body: unknown) => ({ status: 200, body: JSON.stringify(body) });
  if (!token) return { status: 401, body: "" };
  const status = (s: string, watched: number) => ({ status: s, score: 0, num_episodes_watched: watched, is_rewatching: false, num_times_rewatched: 0, updated_at: "2026-01-02T00:00:00Z" });
  const node = (id: number, media_type: string, nsfw = "white") => ({ id, title: `Show ${id}`, num_episodes: media_type === "movie" ? 1 : 12, media_type, nsfw });
  if (path === "users/@me") return answer({ id: 77, name: "Lanternfield Fan" });
  if (path === "users/@me/animelist")
    return answer({
      data: [
        { node: node(101, "tv"), list_status: status("watching", 3) },
        { node: node(102, "movie"), list_status: status("completed", 1) },
        { node: node(103, "tv", "black"), list_status: status("plan_to_watch", 0) },
      ],
      paging: {},
    });
  if (method === "GET" && path.startsWith("anime/")) return answer({ id: Number(path.slice(6)) });
  if (method === "PATCH") return answer(status("watching", 1));
  return { status: 200, body: "" };
}

mockWindows("main");
mockIPC(
  (cmd, payload) => {
    const answer = commands[cmd];
    if (!answer) {
      if (!cmd.startsWith("plugin:")) console.debug("[fake shell] no answer for", cmd, payload);
      return null;
    }
    return answer((payload ?? {}) as Args);
  },
  { shouldMockEvents: true },
);

// A tab picked in iOS's tab bar, as the native shell reports it (components/NativeTabs.tsx).
(window as { __polarFakeNativeTab?: (id: string) => void }).__polarFakeNativeTab = (id) => void emit("native://tab", id);


// A step of the swipe in from the left edge, as iOS's shell reports it (lib/platform/backSwipe.ts, #451).
(window as { __polarFakeBackSwipe?: (swipe: object) => void }).__polarFakeBackSwipe = (swipe) => void emit("native://back-swipe", swipe);

// A click on a note, as the native shell reports it (#209).
(window as { __polarFakeNoteClick?: (payload: string) => void }).__polarFakeNoteClick = (payload) => void emit("notification://click", payload);

// A controller coming, going or reporting its charge, as controllers.rs sends them: `__polarFakeController("connected",
// { id: 0, name: "Example Pad", battery: { level: 85, charging: false } })`, then "battery" or "disconnected".
(window as { __polarFakeController?: (kind: "connected" | "disconnected" | "battery", payload: object) => void }).__polarFakeController = (
  kind,
  payload,
) => void emit(`controller-${kind}`, payload);
