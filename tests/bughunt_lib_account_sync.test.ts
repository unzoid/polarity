import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { AccountBackend, Profile, ProfileLock } from "../src/lib/account/backend";
import { setPrivateStorage } from "../src/lib/account/localSecrets";
import { hashPin } from "../src/lib/account/pin";
import { guardEnter, guardManage, type GuardContext } from "../src/lib/account/profileGuard";
import { setDefaultRoundsForTests } from "../src/lib/account/secrets";
import {
  applying, forgetSettings, keepDeviceSettings,
  restoreSettings, setSecretsPassphrase, secretsState, syncSettings,
} from "../src/lib/account/settingsSync";
import { serverKeepsEveryEpisode, subscribeChannel, toProgressRows } from "../src/lib/account/supabase";
import { clearAccountQueries, sync } from "../src/lib/account/sync";
import { endUnlocks, setPinAsker, type PinAnswer } from "../src/lib/account/unlock";
import { SignedOut } from "../src/lib/lists/entry";
import { clearQueue as clearListQueue, enqueue as enqueueList, flush as flushList, pendingOps as pendingListOps } from "../src/lib/lists/queue";
import {
  forgetListEntries, isListPaused, keepEntry, listSpace, noteWatched as noteListWatched,
  pauseList, seenEntry, setListSpace, setListSyncDeps, syncList,
} from "../src/lib/lists/listSync";
import { liveLink, onLinkChange, type Link } from "../src/lib/lists/services";
import { queryClient } from "../src/lib/net/queryClient";
import { addToQueue, forgetPlayQueue, getPlayQueue, setPlayQueueSpace } from "../src/lib/playback/playQueue";
import { closeSettings, openSettings, useSettingsOverlay } from "../src/lib/settings/overlay";
import { forgetSimklSeen, noteSimklItem, pullSimkl, simklItems, simklSeenKey } from "../src/lib/simkl/pull";
import { clearSimklQueue, enqueueSimkl, pendingSimklOps } from "../src/lib/simkl/queue";
import { noteSimklLibrary, pauseSimkl, setSimklSpace, setSimklStatus, setSimklSyncDeps, simklSpace } from "../src/lib/simkl/simklSync";
import { clearTraktQueue, pendingTraktOps } from "../src/lib/trakt/queue";
import { noteTraktLibrary, noteTraktWatched, pauseTrakt, rateTrakt, setTraktSpace, setTraktSyncDeps, traktSpace } from "../src/lib/trakt/traktSync";

const g = globalThis as { window?: unknown; document?: unknown };

function makeMemoryKeychain() {
  const map = new Map<string, string>();
  return {
    map,
    storage: {
      getItem: async (k: string) => map.get(k) ?? null,
      setItem: async (k: string, v: string) => void map.set(k, v),
      removeItem: async (k: string) => void map.delete(k),
      peek: (k: string) => map.get(k) ?? null,
    },
  };
}

describe("UI-3: profileGuard verifies answer.profile membership and forgot/reauth preconditions", () => {
  const mk = (id: string, lock: Partial<ProfileLock> = {}): Profile =>
    ({ id, name: id, avatar: "fox", position: 0, lock: { pin: null, viewingLimit: null, hideUnrated: false, ...lock } }) as Profile;

  test("rejects PIN answers naming a profile not in unlock.profiles and rejects account bypass without forgot/reauth", async () => {
    const pinHash = await hashPin("1234", { iterations: 1000 });
    const parent = mk("parent", { pin: pinHash });
    const kid = mk("kid", { viewingLimit: 9, pin: pinHash });
    let answer: PinAnswer = null;
    const undo = setPinAsker(async () => answer);
    endUnlocks();
    try {
      const ctx: GuardContext = {
        actor: kid,
        profiles: [parent, kid],
        reauth: { email: "parent@example.com", start: async () => {}, verify: async () => {} },
        setLock: async () => {},
      };
      // guardManage requires an unrestricted adult profile (`parent`); kid's own profile is NOT in unlock.profiles!
      answer = { profile: "kid", pin: "1234" };
      expect(await guardManage(ctx)).toBe(false);

      // Account answer must be rejected when forgot is disabled (guardManage does not pass forgot=true).
      answer = "account";
      expect(await guardManage(ctx)).toBe(false);

      // Account answer must also be rejected in guardEnter when reauth is null.
      expect(await guardEnter(parent, { ...ctx, reauth: null })).toBe(false);

      // Valid parent profile in unlock.profiles succeeds.
      answer = { profile: "parent", pin: "1234" };
      expect(await guardManage(ctx)).toBe(true);
    } finally {
      undo();
      endUnlocks();
      localStorage.removeItem("polar.pinTries");
    }
  });
});

describe("UI-5: clearAccountQueries drops cached ['account'] queries on sign-out/reset", () => {
  test("removes ['account', ...] keys without removing unrelated queries", () => {
    queryClient.setQueryData(["account", "sessions"], [{ id: "s1" }]);
    queryClient.setQueryData(["account", "passkeys"], [{ id: "pk1" }]);
    queryClient.setQueryData(["settings"], { seekStep: 10 });
    try {
      clearAccountQueries();
      expect(queryClient.getQueryData(["account", "sessions"])).toBeUndefined();
      expect(queryClient.getQueryData(["account", "passkeys"])).toBeUndefined();
      expect(queryClient.getQueryData(["settings"])).toEqual({ seekStep: 10 });
    } finally {
      queryClient.removeQueries({ queryKey: ["account"] });
      queryClient.removeQueries({ queryKey: ["settings"] });
    }
  });
});

describe("UI-37: openSettings preserves embedded when already open", () => {
  afterEach(() => closeSettings());

  function readOverlay() {
    let out!: ReturnType<typeof useSettingsOverlay>;
    function Probe() { out = useSettingsOverlay(); return null; }
    renderToStaticMarkup(createElement(Probe));
    return out;
  }

  test("preserves embedded=true across in-sheet navigation and resets when closed or explicitly overridden", () => {
    closeSettings();
    openSettings("services", { embedded: true });
    expect(readOverlay()).toMatchObject({ open: true, page: "services", embedded: true });

    // Navigating to another page without opts.embedded keeps embedded=true!
    openSettings("account", { settingId: "two-step" });
    expect(readOverlay()).toMatchObject({ open: true, page: "account", embedded: true, settingId: "two-step" });

    // Explicit embedded=false overrides it.
    openSettings("general", { embedded: false });
    expect(readOverlay()).toMatchObject({ open: true, page: "general", embedded: false });

    // Closing resets embedded so next fresh open defaults to false.
    openSettings("services", { embedded: true });
    closeSettings();
    openSettings("general");
    expect(readOverlay()).toMatchObject({ open: true, page: "general", embedded: false });
  });
});

describe("LIB-4, LIB-6 & LIB-17: settingsSync active-guard, deleted owner cleanup, and lock CAS", () => {
  const prevWin = g.window;
  let restoreRounds: (() => void) | undefined;

  afterEach(() => {
    restoreRounds?.();
    restoreRounds = undefined;
    setPrivateStorage(undefined);
    if (prevWin === undefined) delete g.window;
    else g.window = prevWin;
    for (const p of ["del-p1", "next-p2", "race-pA", "race-pB", "cas-p1"]) forgetSettings(p);
    localStorage.removeItem("polar.settingsOwner");
  });

  function installTauriDevice(initial: { settings?: Record<string, unknown>; addons?: string[]; onInstall?: (url: string) => Promise<void> | void }) {
    const state = {
      settings: { seekStep: 10, tmdbKey: null as string | null, omdbKey: null as string | null, ...initial.settings },
      addons: [...(initial.addons ?? [])],
    };
    g.window = {
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
          if (cmd === "settings_get") return { ...state.settings };
          if (cmd === "settings_defaults") return { seekStep: 10, tmdbKey: null, omdbKey: null };
          if (cmd === "settings_set") return (state.settings = { ...(args.settings as Record<string, unknown>) });
          if (cmd === "addons_list") return state.addons.map((u) => ({ manifestUrl: u, manifest: { id: u } }));
          if (cmd === "addon_install") {
            const url = args.url as string;
            await initial.onInstall?.(url);
            state.addons.push(url);
            return null;
          }
          if (cmd === "addon_remove") {
            state.addons = state.addons.filter((u) => u !== args.id);
            return null;
          }
          if (cmd === "addons_bundled") return [];
          return null;
        },
      },
    };
    return state;
  }

  test("LIB-6: forgetSettings clears OWNER_KEY so entering another profile never resurrects deleted profile keys in keychain", async () => {
    const kc = makeMemoryKeychain();
    setPrivateStorage(kc.storage);
    installTauriDevice({ settings: { tmdbKey: "deleted-secret-key" }, addons: ["https://addon.example/keyed/manifest.json"] });

    // Profile del-p1 owns the device settings.
    localStorage.setItem("polar.settingsOwner", "del-p1");
    // Delete active profile del-p1 -> forgetSettings MUST clear polar.settingsOwner.
    forgetSettings("del-p1");
    expect(localStorage.getItem("polar.settingsOwner")).toBeNull();
    expect(kc.map.has("polar.sync.del-p1")).toBe(false);

    // Entering next-p2 runs keepDeviceSettings("next-p2") -> must NOT write del-p1 back into keychain!
    await keepDeviceSettings("next-p2");
    expect(kc.map.has("polar.sync.del-p1")).toBe(false);
    expect(localStorage.getItem("polar.settingsSync.del-p1")).toBeNull();
  });

  test("LIB-4: restoreSettings respects isActive cancellation and keepDeviceSettings awaits in-flight restore without leaking across profiles", async () => {
    const kc = makeMemoryKeychain();
    setPrivateStorage(kc.storage);
    let releaseAddon1!: () => void;
    const installedUrls: string[] = [];
    const dev = installTauriDevice({
      settings: { seekStep: 10, tmdbKey: null },
      addons: [],
      onInstall: async (url) => {
        installedUrls.push(url);
        if (url === "https://addon.example/a1.json") {
          await new Promise<void>((r) => (releaseAddon1 = r));
        }
      },
    });

    // Pre-populate race-pA's saved local doc with 2 addons and a secret key.
    const docA = { settings: { seekStep: 25 }, keybinds: {}, prefs: {}, secrets: { keys: { tmdbKey: "key-A" }, addons: ["https://addon.example/a1.json", "https://addon.example/a2.json"] } };
    localStorage.setItem("polar.settingsSync.race-pA", JSON.stringify({ doc: { settings: docA.settings, keybinds: {}, prefs: {} }, at: 10, missing: [] }));
    await kc.storage.setItem("polar.sync.race-pA", JSON.stringify({ secrets: docA.secrets }));

    let activeA = true;
    localStorage.setItem("polar.settingsOwner", "race-pA");
    const restoreA = restoreSettings("race-pA", null, () => activeA);
    await Bun.sleep(10);
    // Still awaiting a1 install; switch profile -> race-pA becomes inactive!
    expect(applying).toBe(true);
    activeA = false;

    // Start keepDeviceSettings("race-pB") while restoreA is still finishing -> must wait for restoreA!
    let keepFinished = false;
    const keepP = keepDeviceSettings("race-pB").then((v) => ((keepFinished = true), v));
    await Bun.sleep(10);
    expect(keepFinished).toBe(false);

    releaseAddon1();
    await restoreA;
    await keepP;

    // a2 must NEVER have been installed after activeA flipped false, and applying refcount must return to false!
    expect(installedUrls).toEqual(["https://addon.example/a1.json"]);
    expect(applying).toBe(false);
    // Because restoreA was aborted (incomplete), keepDeviceSettings must NOT have overwritten race-pA's draft with half-applied device state.
    expect(dev.addons).toEqual(["https://addon.example/a1.json"]);
  });

  test("LIB-17: syncSettings CAS check preserves concurrent passphrase change made while network put is in flight", async () => {
    restoreRounds = setDefaultRoundsForTests(1_000);
    const kc = makeMemoryKeychain();
    setPrivateStorage(kc.storage);
    installTauriDevice({ settings: { tmdbKey: "secret-1" }, addons: [] });

    let releasePut!: () => void;
    let stored: { data: Record<string, unknown>; updatedAt: number } | null = null;
    let putCalls = 0;
    const mockServer = {
      settings: {
        get: async () => stored && structuredClone(stored),
        put: async (_space: string, doc: { data: Record<string, unknown>; updatedAt: number }) => {
          if (++putCalls === 1) await new Promise<void>((r) => (releasePut = r));
          stored = structuredClone(doc);
          return doc.updatedAt;
        },
      },
    } as unknown as AccountBackend;

    // Set initial passphrase (pending: "set") and start syncSettings.
    setSecretsPassphrase("cas-p1", "pass-one");
    const syncP = syncSettings("cas-p1", mockServer, () => true);
    await Bun.sleep(15);

    // While syncSettings is awaiting put(), user changes passphrase to "pass-two"!
    setSecretsPassphrase("cas-p1", "pass-two");
    releasePut();
    await syncP;

    // syncSettings detected the concurrent passphrase change via CAS, retried, and sealed with "pass-two" (never clobbered by "pass-one")!
    expect(putCalls).toBe(2);
    const rawPrivate = kc.map.get("polar.sync.cas-p1");
    expect(rawPrivate).toBeDefined();
    expect(JSON.parse(rawPrivate!).lock).toEqual({ passphrase: "pass-two" });
    expect(secretsState("cas-p1")).toBe("sealed");
  });
});

describe("LIB-5: sync.pause() preserves local spaces and pauses all trackers without writing to 'local'", () => {
  const prevWin = g.window;
  const prevDoc = g.document;
  afterEach(() => {
    sync.stop();
    setTraktSyncDeps(undefined);
    setSimklSyncDeps(undefined);
    setListSyncDeps(undefined);
    forgetPlayQueue("prof-5");
    setPlayQueueSpace(null);
    clearTraktQueue(null);
    clearTraktQueue("prof-5");
    clearSimklQueue(null);
    clearSimklQueue("prof-5");
    clearListQueue("anilist", null);
    clearListQueue("anilist", "prof-5");
    if (prevWin === undefined) delete g.window;
    else g.window = prevWin;
    if (prevDoc === undefined) delete g.document;
    else g.document = prevDoc;
  });

  test("sync.pause() keeps playQueue on profile and blocks Trakt/Simkl/Lists writes from leaking to 'local'", async () => {
    g.window = {
      addEventListener: () => {},
      removeEventListener: () => {},
      setInterval: globalThis.setInterval.bind(globalThis),
      clearInterval: globalThis.clearInterval.bind(globalThis),
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
    };
    g.document = { addEventListener: () => {}, removeEventListener: () => {}, visibilityState: "visible" };

    setTraktSyncDeps({
      storage: localStorage,
      getLink: async () => ({ token: "T", refreshToken: "R", expiresAt: Date.now() + 999999, slug: "u", name: "U", watchlist: true }),
      liveLink: async () => undefined,
      flush: async () => "empty",
      pull: async () => null,
      now: Date.now,
    });
    setSimklSyncDeps({
      storage: localStorage,
      getLink: async () => ({ token: "T", refreshToken: "R", expiresAt: Date.now() + 999999, account: 1, name: "U", watchlist: true }),
      liveLink: async () => undefined,
      flush: async () => "empty",
      pull: async () => null,
      now: Date.now,
    });
    setListSyncDeps({
      storage: localStorage,
      getLink: async () => ({ token: "T", expiresAt: Date.now() + 999999, userId: 1, userName: "U", scoreFormat: "POINT_10", adult: false }),
      liveLink: async () => undefined,
      listEpisode: () => ({ anilist: 55, episode: 2, total: 12 }),
      flush: async () => "empty",
      changedSince: async () => [],
    });

    // Seed profile-specific play queue and activate trackers on "prof-5".
    setPlayQueueSpace("prof-5");
    addToQueue({ metaId: "tt1", videoId: "tt1:1:1", type: "series", name: "Show", episodeTitle: "Ep 1", season: 1, episode: 1 }, { silent: true });
    setTraktSpace("prof-5");
    setSimklSpace("prof-5");
    setListSpace("prof-5");

    // Simulate deferred playback sign-out -> sync.pause()!
    sync.pause();

    // 1. Live Play Queue MUST remain on "prof-5" (not wiped/switched to "local").
    expect(getPlayQueue()).toHaveLength(1);
    expect(getPlayQueue()[0]!.videoId).toBe("tt1:1:1");

    // 2. All three trackers preserve space="prof-5" and are paused.
    expect([traktSpace(), simklSpace(), listSpace(), isListPaused()]).toEqual(["prof-5", "prof-5", "prof-5", true]);

    // 3. Writes while paused MUST NOT write to "local" OR "prof-5"!
    await noteTraktWatched([{ videoId: "tt0000001", type: "movie" }], true);
    await rateTrakt({ id: "tt0000001", type: "movie" }, 8);
    await noteTraktLibrary({ id: "tt0000001", type: "movie" }, true);
    await noteSimklLibrary({ id: "tt0000001", type: "movie" }, true);
    await setSimklStatus({ id: "tt0000001", type: "movie" }, "watching");
    await noteListWatched(["tt0000001:1:2"]);

    expect(pendingTraktOps(null)).toEqual([]);
    expect(pendingTraktOps("prof-5")).toEqual([]);
    expect(pendingSimklOps(null)).toEqual([]);
    expect(pendingSimklOps("prof-5")).toEqual([]);
    expect(pendingListOps("anilist", null)).toEqual([]);
    expect(pendingListOps("anilist", "prof-5")).toEqual([]);

    // 4. sync.stop() resets spaces to null while keeping trackers paused.
    sync.stop();
    expect([traktSpace(), simklSpace(), listSpace(), isListPaused()]).toEqual([null, null, null, true]);
    await noteListWatched(["tt0000001:1:3"]);
    expect(pendingListOps("anilist", null)).toEqual([]);
  });
});

describe("LIB-12: AniList/MAL flush preserves re-linked tokens on 401 and emits onLinkChange", () => {
  afterEach(() => {
    clearListQueue("anilist", "p12");
    clearListQueue("mal", "p12");
  });

  test("flush does not overwrite a freshly re-linked token when an older token gets 401, and liveLink notifies onLinkChange on refusal", async () => {
    const stale: Link = { token: "OLD-TOKEN", expiresAt: Date.now() + 3600_000, userId: 7, userName: "A", scoreFormat: "POINT_10", adult: false };
    const fresh: Link = { ...stale, token: "NEW-TOKEN" };
    let stored: Link = stale;
    let refusedEvents = 0;

    enqueueList("anilist", "p12", { kind: "set", mediaId: 9, change: { progress: 4 } });
    const res = await flushList("anilist", "p12", {
      storage: localStorage,
      liveLink: async () => stale,
      getLink: async () => stored,
      saveLink: async (_s, next) => void (stored = next),
      onLinkRefused: () => refusedEvents++,
      client: {
        name: "AniList",
        entryFor: async () => null,
        deleteEntry: async () => {},
        saveEntry: async () => {
          // User re-links with NEW-TOKEN while the request with OLD-TOKEN is in flight!
          stored = fresh;
          throw new SignedOut("AniList");
        },
      },
    });
    expect(res).toBe("signed-out");
    // Fresh token MUST NOT be overwritten with `{ ...stale, refused: true }`!
    expect(stored.token).toBe("NEW-TOKEN");
    expect(stored.refused).toBeUndefined();
    expect(refusedEvents).toBe(0);

    // When token is NOT replaced, liveLink refresh 401 marks refused and fires onLinkChange listeners!
    let linkChangedCalls = 0;
    const off = onLinkChange(() => linkChangedCalls++);
    try {
      const expiringMal: Link = {
        token: "MAL-OLD", expiresAt: Date.now() - 1000, refreshToken: "REF", refreshBy: Date.now() + 999999,
        userId: 1, userName: "M", scoreFormat: "POINT_10", adult: false,
      };
      let malStored: Link = expiringMal;
      const out = await liveLink("mal", "p12", false, {
        now: Date.now,
        getLink: async () => malStored,
        saveLink: async (_svc, _sp, next) => void (malStored = next),
        client: () => ({
          refresh: async () => { throw new SignedOut("MyAnimeList"); },
        }) as never,
      });
      expect(out).toBeUndefined();
      expect(malStored.refused).toBe(true);
      expect(linkChangedCalls).toBe(1);
    } finally {
      off();
    }
  });
});

describe("LIB-18 & LIB-19: Supabase subscribeChannel isLive guard and progress sync loss fixes", () => {
  test("LIB-18: subscribeChannel skips subscribe() and onErr() if closed/replaced before setAuth resolves", async () => {
    let resolveAuth!: () => void;
    let rejectAuth!: (e: Error) => void;
    const ready1 = new Promise<void>((r) => (resolveAuth = r));
    let subscribed = 0;
    let live = true;
    const p1 = subscribeChannel(ready1, { subscribe: () => (subscribed++, {} as never) }, () => live, () => {}, () => {});
    live = false;
    resolveAuth();
    await p1;
    expect(subscribed).toBe(0);

    const ready2 = new Promise<void>((_, rej) => (rejectAuth = rej));
    let errs = 0;
    let live2 = true;
    const p2 = subscribeChannel(ready2, { subscribe: () => ({} as never) }, () => live2, () => {}, () => errs++);
    live2 = false;
    rejectAuth(new Error("auth failed"));
    await p2;
    expect(errs).toBe(0);
  });

  test("LIB-19: serverKeepsEveryEpisode throws on first-probe non-missing error, and !everyEpisode adds oversized metaId to unsent", async () => {
    const probe = serverKeepsEveryEpisode(async () => ({ data: null, error: { code: "503", message: "Service Unavailable" } }));
    await expect(probe()).rejects.toThrow();

    // Missing function (PGRST202) returns false cleanly without throwing.
    const legacyProbe = serverKeepsEveryEpisode(async () => ({ data: null, error: { code: "PGRST202", message: "Not Found" } }));
    expect(await legacyProbe()).toBe(false);

    // Oversized !everyEpisode row (videoId too long for ONE_ENTRY_MAX=512) reports metaId in unsent!
    const hugeVideoId = "x".repeat(600);
    const { rows, unsent } = toProgressRows("p1", [{ metaId: "tt999", videoId: hugeVideoId, type: "series", name: "Big", season: 1, episode: 1, position: 300, duration: 1400, updatedAt: 1000 }], false);
    expect(rows).toEqual([]);
    expect(unsent).toEqual(["tt999"]);
  });
});

describe("LIB-22: Simkl and AniList/MAL background pulls preserve concurrent local edits", () => {
  afterEach(() => {
    forgetSimklSeen("p22");
    clearSimklQueue("p22");
    forgetListEntries("anilist", "p22");
    clearListQueue("anilist", "p22");
    setListSyncDeps(undefined);
  });

  test("pullSimkl re-reads simklItems and overlays pending watchlist ops after async HTTP calls", async () => {
    const seen = { all: "2026-01-01T00:00:00Z", kinds: { movies: { lists: "2026-01-01T00:00:00Z", removed: "", rated: "" } } };
    localStorage.setItem(simklSeenKey("p22"), JSON.stringify(seen));
    noteSimklItem("p22", "tt0000010", { kind: "movies", status: "plantowatch" });

    let releasePull!: () => void;
    const pullP = pullSimkl(
      "p22",
      { token: "T", refreshToken: "R", expiresAt: Date.now() + 999999, account: 1, name: "U" },
      {
        storage: localStorage,
        quotaLow: () => false,
        importLibrary: async () => {},
        get: async (path) => {
          if (path === "/sync/activities") {
            return { all: "2026-01-02T00:00:00Z", movies: { completed: "2026-01-02T00:00:00Z" } };
          }
          if (path === "/sync/all-items/movies") {
            await new Promise<void>((r) => (releasePull = r));
            return { movies: [{ status: "completed", last_watched_at: "2026-01-02T00:00:00Z", movie: { title: "Other", ids: { simkl: 99, imdb: "tt0000099" } } }] };
          }
          return {};
        },
      },
    );
    await Bun.sleep(10);

    // Concurrent local status edit happens while pullSimkl is awaiting HTTP!
    noteSimklItem("p22", "tt0000010", { kind: "movies", status: "watching" });
    enqueueSimkl("p22", [{ list: "watchlist", ref: { kind: "movie", ids: { imdb: "tt0000010" } }, extra: { to: "watching" } }]);

    releasePull();
    await pullP;

    const after = simklItems("p22");
    expect(after["tt0000010"]?.status).toBe("watching");
    expect(after["tt0000099"]?.status).toBe("completed");
  });

  test("listSync round re-reads seenStore after changedSince and preserves concurrent local edits", async () => {
    keepEntry("anilist", "p22", { id: 1, mediaId: 5, status: "CURRENT", progress: 1, score: 0, repeat: 0, updatedAt: 10 });
    let releaseChanged!: () => void;

    let calls = 0;
    setListSyncDeps({
      storage: localStorage,
      getLink: async (s) => (s === "anilist" ? { token: "T", expiresAt: Date.now() + 999999, userId: 7, userName: "U", scoreFormat: "POINT_10", adult: false } : undefined),
      liveLink: async (s) => (s === "anilist" ? { token: "T", expiresAt: Date.now() + 999999, userId: 7, userName: "U", scoreFormat: "POINT_10", adult: false } : undefined),
      listEpisode: () => undefined,
      flush: async () => "empty",
      changedSince: async () => {
        if (++calls === 1) await new Promise<void>((r) => (releaseChanged = r));
        return [
          { id: 1, mediaId: 5, status: "CURRENT", progress: 2, score: 0, repeat: 0, updatedAt: 20 },
          { id: 2, mediaId: 6, status: "COMPLETED", progress: 12, score: 9, repeat: 0, updatedAt: 25 },
        ];
      },
    });
    setListSpace("p22");
    await Bun.sleep(10);

    // Concurrent local edit to mediaId=5 while changedSince is in flight!
    keepEntry("anilist", "p22", { id: 1, mediaId: 5, status: "CURRENT", progress: 4, score: 8, repeat: 0, updatedAt: 30 });

    releaseChanged();
    await syncList(false);

    // Local concurrent edit to mediaId=5 MUST survive, while untouched mediaId=6 merges in!
    expect(seenEntry("anilist", 5, "p22")).toMatchObject({ progress: 4, score: 8 });
    expect(seenEntry("anilist", 6, "p22")).toMatchObject({ progress: 12, score: 9 });
  });
});

describe("LIB-3 & LIB-20: AccountProvider MFA fail-closed and showProfiles sign-out cancellation guards", () => {
  test("AccountProvider enforces secondStepFor in resume(), fails closed on launch secondStepFor error, and guards showProfiles with userIdRef", async () => {
    const src = await Bun.file("src/lib/account/AccountProvider.tsx").text();
    // LIB-3: launch effect catches secondStepFor error into secondFailed and refuses to enter afterSignIn.
    expect(src).toContain("secondFailed = true");
    expect(src).toContain("if (u && !second && !secondFailed)");
    // LIB-3: resume() invokes secondStepFor before afterSignIn.
    const resumeIdx = src.indexOf("async resume()");
    const resumeSlice = src.slice(resumeIdx, resumeIdx + 550);
    expect(resumeSlice).toContain("await secondStepFor(b, u)");
    expect(resumeSlice.indexOf("secondStepFor(b, u)")).toBeLessThan(resumeSlice.indexOf("afterSignIn("));
    // LIB-20: showProfiles captures userId and checks leavingRef / userIdRef before setProfiles.
    const showIdx = src.indexOf("const showProfiles =");
    const showSlice = src.slice(showIdx, showIdx + 500);
    expect(showSlice).toContain("userIdRef.current !== capturedUserId");
    expect(showSlice).toContain("leavingRef.current");
    // LIB-20: leaveAccount only clears userIdRef after await action(b) succeeds so failed deleteAccount preserves userIdRef.
    const leaveIdx = src.indexOf("const leaveAccount =");
    const leaveSlice = src.slice(leaveIdx, leaveIdx + 500);
    expect(leaveSlice.indexOf("await action(b)")).toBeGreaterThan(-1);
    expect(leaveSlice.indexOf("userIdRef.current = null")).toBeGreaterThan(leaveSlice.indexOf("await action(b)"));
  });
});
