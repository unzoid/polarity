import { afterEach, beforeEach, describe, expect, jest, test } from "bun:test";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { AnimeListPanels } from "../../src/components/anime/AnimeListPanel";
import { SimklSignIn } from "../../src/components/settings/SimklSignIn";
import { TraktSignIn } from "../../src/components/settings/TraktSignIn";
import { ServicesPage } from "../../src/screens/settings/ServicesPage";
import type { Anime } from "../../src/lib/anime";
import type { RelayRequest } from "../../src/lib/lists/entry";
import { linkName, setLinkStorage, type Link } from "../../src/lib/lists/linkStore";
import { pendingOps, queueKey } from "../../src/lib/lists/queue";
import { keys } from "../../src/lib/net";
import { setLimiterClockForTests } from "../../src/lib/net/limiter";
import { simklReads, simklWrites } from "../../src/lib/simkl/api";
import { setSimklLinkStorage, simklLinkName, type SimklLink } from "../../src/lib/simkl/link";
import { traktReads, traktWrites } from "../../src/lib/trakt/api";
import { setTraktLinkStorage, traktLinkName, type TraktLink } from "../../src/lib/trakt/link";
import { renderWithQuery } from "./helpers";
import { advanceTimers, byText, click, flushMicrotasks, instantClock, jsonRes, memoryKeychain, settle, stubFetch, stubTauriInvoke, waitFor } from "./render";

const advanceFake = (ms: number) => advanceTimers(ms, 8);

const DAY = 86_400_000;
const wrap = (node: React.ReactNode) => renderWithQuery(node, { seed: [[keys.settings, {}]], account: "signed-out" });
const openService = async (name: string) => {
  const view = await wrap(<ServicesPage />);
  await settle();
  await click(byText(view.container, ".settings-row-title, .settings-row-button *", name).closest("button"));
  return view;
};
const stubImport = () => {
  const imported: { library: { id: string }[]; progress: { videoId: string }[] }[] = [];
  const restore = stubTauriInvoke(async (cmd, args) => {
    if (cmd !== "library_import") return null;
    imported.push(args);
    return { library: args.library.length, progress: args.progress.length };
  });
  return { imported, restore };
};

// #86: Simkl link in Settings & device-code sign-in.
describe("Simkl link", () => {
  const link: SimklLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 6 * DAY, account: 42, name: "Someone" };
  let kc: ReturnType<typeof memoryKeychain>;
  let asked: { path: string; body: Record<string, string> | undefined; auth?: string }[] = [];
  let tokenAnswer: () => Response;
  let restoreFetch: () => void;
  let restoreLimiters: (() => void)[] = [];

  beforeEach(() => {
    restoreLimiters = [simklReads, simklWrites].map((l) => setLimiterClockForTests(l, instantClock()));
    kc = memoryKeychain();
    setSimklLinkStorage(kc.storage);
    asked = [];
    tokenAnswer = () => jsonRes({ access_token: "NEW", refresh_token: "NEWR", expires_in: 604800, scope: "media:read media:write" });
    restoreFetch = stubFetch(async (url, init) => {
      const u = new URL(url);
      const path = u.pathname;
      asked.push({ path, body: init.body ? Object.fromEntries(new URLSearchParams(String(init.body))) : undefined, auth: (init.headers as Record<string, string>)?.Authorization });
      if (u.origin !== "https://api.simkl.com") return new Response(null, { status: 404 });
      if (path === "/oauth2/device")
        return jsonRes({ device_code: "DEVICE", user_code: "BDWP-HQPK", verification_uri: "https://simkl.com/pin", verification_uri_complete: "https://simkl.com/pin?user_code=BDWP-HQPK", expires_in: 900, interval: 5 });
      if (path === "/oauth2/token") return tokenAnswer();
      if (path === "/users/settings") return jsonRes({ user: { name: "Someone" }, account: { id: 42 } });
      if (path === "/oauth2/revoke") return jsonRes({});
      if (path === "/sync/all-items/movies")
        return jsonRes({
          movies: [
            { status: "completed", last_watched_at: "2026-03-03T00:00:00Z", movie: { title: "Night Train", ids: { simkl: 1, imdb: "tt0000001" } } },
            { status: "plantowatch", movie: { title: "Morning Ferry", ids: { simkl: 2, imdb: "tt0000004" } } },
            { status: "plantowatch", movie: { title: "Unknown", ids: { simkl: 3 } } },
          ],
        });
      if (path.startsWith("/sync/all-items/")) return jsonRes({});
      return new Response(null, { status: 404 });
    });
  });
  afterEach(() => {
    jest.useRealTimers();
    restoreFetch();
    while (restoreLimiters.length) restoreLimiters.pop()!();
    setSimklLinkStorage(undefined);
  });

  test("Settings: without a client id the row says so and asks Simkl nothing", async () => {
    const view = await openService("Simkl");
    expect(view.container.textContent).toContain("signing in to Simkl needs Polarity registered with Simkl first");
    expect(asked).toEqual([]);
  });

  test("Settings: a linked profile sees its account and unlinks, which revokes the sign-in", async () => {
    kc.map.set(simklLinkName(null), JSON.stringify(link));
    const view = await openService("Simkl");
    expect(view.container.textContent).toContain("Linked as Someone");
    await click(byText(view.container, "button", "Unlink"));
    await settle();
    expect(kc.map.has(simklLinkName(null))).toBe(false);
    expect(asked.at(-1)).toMatchObject({ path: "/oauth2/revoke", body: { token: "REFRESH" } });
  });

  test("the sign-in shows the code, waits for Simkl and links the profile", async () => {
    jest.useFakeTimers();
    const view = await wrap(<SimklSignIn space={null} />);
    await click(byText(view.container, "button", "Get a code"));
    await flushMicrotasks();
    expect(view.container.querySelector(".device-code")?.textContent).toBe("BDWP-HQPK");
    expect(view.container.textContent).toContain("simkl.com/pin");
    expect(view.container.textContent).toContain("Waiting for you to allow Polarity on Simkl");
    expect(asked[0].body).toMatchObject({ scope: "media:read media:write" });
    await advanceFake(5_000);
    expect(kc.map.has(simklLinkName(null))).toBe(true);
    expect(JSON.parse(kc.map.get(simklLinkName(null))!)).toMatchObject({ token: "NEW", refreshToken: "NEWR", account: 42, name: "Someone" });
    expect(asked.find((a) => a.path === "/users/settings")?.auth).toBe("Bearer NEW");
  }, 20_000);

  test("a sign-in allowed read-only isn't kept: it says why and offers a new code", async () => {
    jest.useFakeTimers();
    tokenAnswer = () => jsonRes({ access_token: "NEW", refresh_token: "NEWR", expires_in: 604800, scope: "media:read" });
    const view = await wrap(<SimklSignIn space={null} />);
    await click(byText(view.container, "button", "Get a code"));
    await flushMicrotasks();
    await advanceFake(5_000);
    expect(view.container.querySelector('[role="alert"]')).not.toBeNull();
    expect(view.container.textContent).toContain("Simkl only allowed reading your lists");
    expect(kc.map.has(simklLinkName(null))).toBe(false);
    expect(asked.at(-1)).toMatchObject({ path: "/oauth2/revoke", body: { token: "NEWR" } });
    expect(byText(view.container, "button", "Get a new code")).toBeTruthy();
  }, 20_000);

  test("Settings: a linked profile imports its Simkl Plan to Watch and watched films into the library", async () => {
    kc.map.set(simklLinkName(null), JSON.stringify(link));
    const { imported, restore } = stubImport();
    try {
      const view = await openService("Simkl");
      await click(byText(view.container, "button", "Import from Simkl…"));
      await waitFor(() => view.container.textContent?.includes("on Plan to Watch."), 100, 100);
      expect(view.container.textContent).toContain("1 title on Plan to Watch. 1 film watched. 1 title without an IMDb page or a Kitsu entry left out.");
      expect(asked.filter((a) => a.path.startsWith("/sync/all-items/")).map((a) => a.path)).toEqual(["/sync/all-items/shows", "/sync/all-items/movies", "/sync/all-items/anime"]);
      await click(byText(view.container, "label", "Mark watched films and episodes").querySelector("input"));
      await click(byText(view.container, "button", "Import"));
      await settle();
      expect(imported).toHaveLength(1);
      expect(imported[0].library.map((l) => l.id)).toEqual(["tt0000004"]);
      expect(imported[0].progress).toEqual([]);
      expect(view.container.textContent).toContain("Added 1 title to your library and 0 watched films and episodes.");
    } finally {
      restore();
    }
  }, 20_000);
});

// #85: Trakt link in Settings & device-code sign-in.
describe("Trakt link", () => {
  const link: TraktLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 6 * DAY, slug: "someone", name: "Someone" };
  let kc: ReturnType<typeof memoryKeychain>;
  let asked: { path: string; body: unknown; auth?: string }[] = [];
  let tokenAnswers: number[] = [];
  let restoreFetch: () => void;
  let restoreLimiters: (() => void)[] = [];

  beforeEach(() => {
    restoreLimiters = [traktReads, traktWrites].map((l) => setLimiterClockForTests(l, instantClock()));
    kc = memoryKeychain();
    setTraktLinkStorage(kc.storage);
    asked = [];
    tokenAnswers = [400, 200];
    restoreFetch = stubFetch(async (url, init) => {
      const path = url.replace("https://api.trakt.tv", "");
      asked.push({ path, body: init.body ? JSON.parse(String(init.body)) : undefined, auth: (init.headers as Record<string, string>)?.Authorization });
      if (path === "/oauth/device/code")
        return jsonRes({ device_code: "DEVICE", user_code: "5055CC52", verification_url: "https://trakt.tv/activate", expires_in: 600, interval: 1 });
      if (path === "/oauth/device/token") {
        const status = tokenAnswers.shift() ?? 400;
        return status === 200 ? jsonRes({ access_token: "NEW", refresh_token: "NEWR", expires_in: 604800 }) : new Response(null, { status });
      }
      if (path === "/users/settings") return jsonRes({ user: { username: "someone", name: "Someone", ids: { slug: "someone" } } });
      if (path === "/oauth/revoke") return jsonRes({});
      if (path.startsWith("/sync/watchlist")) return jsonRes([{ type: "movie", listed_at: "2026-01-02T00:00:00.000Z", movie: { title: "Night Train", ids: { imdb: "tt0000001" } } }]);
      if (path === "/sync/watched/movies") return jsonRes([]);
      if (path === "/sync/watched/shows")
        return jsonRes([
          { last_watched_at: "2026-03-01T00:00:00.000Z", show: { title: "Harbour Lights", ids: { imdb: "tt0000002" } }, seasons: [{ number: 1, episodes: [{ number: 1 }, { number: 2 }] }] },
          { last_watched_at: "2026-03-01T00:00:00.000Z", show: { title: "Elsewhere", ids: {} }, seasons: [] },
        ]);
      if (path === "/sync/last_activities") return jsonRes({ all: "2026-01-01T00:00:00.000Z", movies: {}, episodes: {}, shows: {} });
      return new Response(null, { status: 404 });
    });
  });
  afterEach(() => {
    jest.useRealTimers();
    restoreFetch();
    while (restoreLimiters.length) restoreLimiters.pop()!();
    setTraktLinkStorage(undefined);
  });

  test("Settings: without a client id the row says so, with Trakt's notice", async () => {
    const view = await openService("Trakt");
    expect(view.container.textContent).toContain("signing in to Trakt needs Polarity registered with Trakt first");
    expect(view.container.textContent).toContain("Polarity is not endorsed or certified by Trakt.");
    expect(asked).toEqual([]);
  });

  test("Settings: a linked profile sees its account, switches the watchlist step on and unlinks, which revokes the token", async () => {
    kc.map.set(traktLinkName(null), JSON.stringify(link));
    const view = await openService("Trakt");
    expect(view.container.textContent).toContain("Linked as Someone");
    const step = byText(view.container, "label", "Keep the library and the Trakt watchlist in step").querySelector("input")!;
    expect(step.checked).toBe(false);
    await click(step);
    await settle();
    expect(JSON.parse(kc.map.get(traktLinkName(null))!).watchlist).toBe(true);
    expect((byText(view.container, "label", "Keep the library and the Trakt watchlist in step").querySelector("input") as HTMLInputElement).checked).toBe(true);
    await click(byText(view.container, "button", "Unlink"));
    await settle();
    expect(kc.map.has(traktLinkName(null))).toBe(false);
    expect(asked.at(-1)).toMatchObject({ path: "/oauth/revoke", body: { token: "TOKEN" } });
  });

  test("the sign-in shows the code, waits for Trakt and links the profile", async () => {
    jest.useFakeTimers();
    const view = await wrap(<TraktSignIn space={null} />);
    await click(byText(view.container, "button", "Get a code"));
    await flushMicrotasks();
    expect(view.container.querySelector(".device-code")?.textContent).toBe("5055CC52");
    expect(view.container.textContent).toContain("trakt.tv/activate");
    expect(view.container.textContent).toContain("Waiting for you to allow Polarity on Trakt");
    await advanceFake(1_000);
    await advanceFake(1_000);
    expect(kc.map.has(traktLinkName(null))).toBe(true);
    expect(JSON.parse(kc.map.get(traktLinkName(null))!)).toMatchObject({ token: "NEW", refreshToken: "NEWR", slug: "someone", name: "Someone" });
    expect(asked.filter((a) => a.path === "/oauth/device/token")).toHaveLength(2);
    expect(asked.find((a) => a.path === "/users/settings")?.auth).toBe("Bearer NEW");
  });

  test("a declined code says so and offers a new one; closing stops the polls", async () => {
    jest.useFakeTimers();
    tokenAnswers = [418];
    const view = await wrap(<TraktSignIn space={null} />);
    await click(byText(view.container, "button", "Get a code"));
    await flushMicrotasks();
    await advanceFake(1_000);
    expect(view.container.querySelector('[role="alert"]')).not.toBeNull();
    expect(view.container.textContent).toContain("The code was declined on Trakt");
    expect(byText(view.container, "button", "Get a new code")).toBeTruthy();

    tokenAnswers = [];
    await click(byText(view.container, "button", "Get a new code"));
    await flushMicrotasks();
    await click(byText(view.container, "button", "Cancel"));
    await flushMicrotasks();
    const polls = asked.filter((a) => a.path === "/oauth/device/token").length;
    await advanceFake(1_500);
    expect(asked.filter((a) => a.path === "/oauth/device/token").length).toBe(polls);
    expect(byText(view.container, "button", "Get a code")).toBeTruthy();
  });

  test("Settings: a linked profile imports its Trakt watchlist and watched episodes into the library", async () => {
    kc.map.set(traktLinkName(null), JSON.stringify(link));
    const { imported, restore } = stubImport();
    try {
      const view = await openService("Trakt");
      await click(byText(view.container, "button", "Import from Trakt…"));
      await settle();
      expect(view.container.textContent).toContain("1 film on your watchlist. 2 episodes watched. 1 title without an IMDb page left out.");
      await click(byText(view.container, "label", "Add the watchlist to the library").querySelector("input"));
      await click(byText(view.container, "button", "Import"));
      await settle();
      expect(imported).toHaveLength(1);
      expect(imported[0].library).toEqual([]);
      expect(imported[0].progress.map((r) => r.videoId)).toEqual(["tt0000002:1:1", "tt0000002:1:2"]);
      expect(view.container.textContent).toContain("Added 0 titles to your library and 2 watched films and episodes.");
    } finally {
      restore();
    }
  });
});

// #83 & #84: AniList & MyAnimeList links in Settings and AnimeListPanels.
describe("AniList & MyAnimeList links", () => {
  const anime = { id: 5, idMal: 21, episodes: 12 } as unknown as Anime;
  const alLink: Link = { token: "TOKEN", expiresAt: Date.now() + 3600_000, userId: 7, userName: "Someone", scoreFormat: "POINT_10", adult: false };
  const malLink: Link = { token: "TOKEN", expiresAt: Date.now() + 20 * DAY, refreshToken: "REFRESH", refreshBy: Date.now() + 25 * DAY, userId: 77, userName: "Someone", scoreFormat: "POINT_10", adult: false };
  let kc: ReturnType<typeof memoryKeychain>;
  let alAsked: { query: string; variables: Record<string, unknown> }[] = [];
  let malAsked: RelayRequest[] = [];
  let restoreFetch: () => void;

  const malStatus = (watched: number) => ({ status: "watching", score: 7, num_episodes_watched: watched, is_rewatching: false, num_times_rewatched: 0, updated_at: "2026-01-02T00:00:00Z" });

  beforeEach(() => {
    kc = memoryKeychain();
    setLinkStorage(kc.storage);
    alAsked = [];
    malAsked = [];
    restoreFetch = stubFetch(async (_url, init) => {
      const body = JSON.parse(String(init.body)) as { query: string; variables: Record<string, unknown> };
      alAsked.push(body);
      if (body.query.includes("SaveMediaListEntry"))
        return jsonRes({ data: { SaveMediaListEntry: { id: 9, mediaId: 5, status: "CURRENT", progress: body.variables.p, score: 7, repeat: 0, updatedAt: 2 } } });
      if (body.query.includes("MediaListCollection")) {
        const media = (format: string, isAdult = false) => ({ episodes: 12, isAdult, format, title: { romaji: "Asagiri" }, coverImage: {} });
        return jsonRes({
          data: {
            MediaListCollection: {
              hasNextChunk: false,
              lists: [{ entries: [
                { id: 1, mediaId: 5, status: "CURRENT", progress: 3, score: 0, repeat: 0, updatedAt: 1, media: media("TV") },
                { id: 2, mediaId: 6, status: "COMPLETED", progress: 1, score: 0, repeat: 0, updatedAt: 1, media: media("MOVIE") },
                { id: 3, mediaId: 7, status: "PLANNING", progress: 0, score: 0, repeat: 0, updatedAt: 1, media: media("TV", true) },
              ] }],
            },
          },
        });
      }
      const mediaList = body.query.includes("mediaList(userId: $u, mediaId: $m)") ? [{ id: 9, mediaId: 5, status: "CURRENT", progress: 3, score: 7, repeat: 0, updatedAt: 1 }] : [];
      return jsonRes({ data: { Page: { mediaList } } });
    });
    mockIPC((cmd, args) => {
      if (cmd !== "mal_api") return null;
      const req = args as unknown as RelayRequest;
      malAsked.push(req);
      const ans = (body: unknown) => ({ status: 200, body: JSON.stringify(body) });
      if (req.method === "PATCH") return ans(malStatus(Number(new Map(req.form).get("num_watched_episodes") ?? 3)));
      if (req.path === "anime/21") return ans({ id: 21, my_list_status: malStatus(3) });
      if (req.path === "users/@me/animelist") {
        const node = (id: number, media_type: string, nsfw = "white") => ({ id, title: `Show ${id}`, num_episodes: 12, media_type, nsfw });
        return ans({
          data: [
            { node: node(21, "tv"), list_status: malStatus(3) },
            { node: node(22, "movie"), list_status: { ...malStatus(1), status: "completed" } },
            { node: node(23, "tv", "black"), list_status: { ...malStatus(0), status: "plan_to_watch" } },
          ],
          paging: {},
        });
      }
      return { status: 404, body: "" };
    });
  });
  afterEach(() => {
    restoreFetch();
    clearMocks();
    localStorage.removeItem(queueKey("anilist", null));
  });

  test("AniList: unlinked shows nothing; linked reads fresh entry and +1 goes out", async () => {
    const off = await wrap(<AnimeListPanels anime={anime} />);
    await settle();
    expect(off.container.textContent).toBe("");
    expect(alAsked).toEqual([]);
    await off.unmount();

    kc.map.set(linkName("anilist", null), JSON.stringify(alLink));
    const on = await wrap(<AnimeListPanels anime={anime} />);
    await settle();
    expect(on.container.textContent).toContain("Watching");
    expect(on.container.textContent).toContain("3 / 12");
    expect((on.container.querySelector("#anime-list-score-anilist") as HTMLInputElement).value).toBe("7");
    await click(on.container.querySelector('[aria-label="One episode more"]'));
    expect(on.container.textContent).toContain("4 / 12");
    await settle();
    expect(alAsked.find((a) => a.query.includes("SaveMediaListEntry"))?.variables).toMatchObject({ m: 5, p: 4 });
    expect(pendingOps("anilist", null)).toEqual([]);
  });

  test("MyAnimeList: linked sees entry by MAL id and +1 patches; anime without MAL id shows no panel", async () => {
    kc.map.set(linkName("mal", null), JSON.stringify(malLink));
    const on = await wrap(<AnimeListPanels anime={anime} />);
    await settle();
    expect(on.container.textContent).toContain("Your MyAnimeList");
    expect(on.container.textContent).not.toContain("Your AniList");
    expect(on.container.textContent).toContain("3 / 12");
    expect(on.container.textContent).toContain("Uses the MyAnimeList API");
    expect(malAsked[0]).toMatchObject({ method: "GET", path: "anime/21", token: "TOKEN" });
    expect((on.container.querySelector("#anime-list-score-mal") as HTMLInputElement).value).toBe("7");
    await click(on.container.querySelector('[aria-label="One episode more"]'));
    expect(on.container.textContent).toContain("4 / 12");
    await settle();
    expect(malAsked.find((a) => a.method === "PATCH")).toMatchObject({ path: "anime/21/my_list_status", form: [["num_watched_episodes", "4"]] });
    expect(pendingOps("mal", null)).toEqual([]);
    await on.unmount();

    malAsked = [];
    const noMal = await wrap(<AnimeListPanels anime={{ ...anime, idMal: null } as Anime} />);
    await settle();
    expect(noMal.container.textContent).toBe("");
    expect(malAsked).toEqual([]);
  });

  test.each([
    {
      service: "anilist" as const,
      rowName: "AniList",
      link: alLink,
      unconfigured: "Not set up in this build",
      importSummary: "1 show and 1 film on your list, 4 episodes and films watched. 1 adult entry left out",
      checkAsked: () => expect(alAsked.at(-1)?.variables).toMatchObject({ u: 7, c: 1 }),
      checkAfterUnlink: (c: HTMLElement) => expect(c.textContent).toContain("Not set up in this build"),
    },
    {
      service: "mal" as const,
      rowName: "MyAnimeList",
      link: malLink,
      unconfigured: "signing in to MyAnimeList needs Polarity registered",
      importSummary: "1 show and 1 film on your list, 4 episodes and films watched. 1 adult entry left out.",
      checkAsked: () => expect(malAsked.at(-1)).toMatchObject({ path: "users/@me/animelist", token: "TOKEN" }),
      checkAfterUnlink: () => {},
    },
  ])("Settings ($rowName): unconfigured message, linked import and unlink", async (cfg) => {
    const off = await openService(cfg.rowName);
    expect(off.container.textContent).toContain(cfg.unconfigured);
    await off.unmount();

    kc.map.set(linkName(cfg.service, null), JSON.stringify(cfg.link));
    const on = await openService(cfg.rowName);
    expect(on.container.textContent).toContain("Linked as Someone");
    await click(byText(on.container, "button", "Import List…"));
    await settle();
    cfg.checkAsked();
    expect(on.container.textContent).toContain(cfg.importSummary);
    expect(byText(on.container, "button", "Import")).toBeTruthy();
    await click(byText(on.container, "button", "Unlink"));
    await settle();
    expect(kc.map.has(linkName(cfg.service, null))).toBe(false);
    cfg.checkAfterUnlink(on.container);
  });
});
