import { afterEach, describe, expect, jest, test } from "bun:test";
import { act, useState } from "react";
import { Gate } from "../../src/App";
import { useAnimeHandlers } from "../../src/components/anime/AnimeCard";
import { CardMenuHost, openCardMenu } from "../../src/components/CardMenu";
import { Dropdown } from "../../src/components/Dropdown";
import { FriendsHost } from "../../src/components/friends/FriendsHost";
import { FriendsBody } from "../../src/components/friends/FriendsPanel";
import { ImportPlaylistDialog } from "../../src/components/library/ImportPlaylist";
import { MarketplacePage } from "../../src/components/Marketplace";
import { OpenFilesHost } from "../../src/components/OpenFiles";
import { PartyHost } from "../../src/components/party/PartyHost";
import { PartyMenu } from "../../src/components/party/PartyMenu";
import { AccountCheck } from "../../src/components/profileLock/AccountCheck";
import { ManageGate } from "../../src/components/profileLock/ManageGate";
import { PinFlow } from "../../src/components/profileLock/PinFlow";
import { PinHost } from "../../src/components/profileLock/PinHost";
import { ProfileLockRows } from "../../src/components/profileLock/ProfileLockRows";
import { ProfileMenu } from "../../src/components/ProfileMenu";
import { Segmented } from "../../src/components/Segmented";
import { AccountSecurityCard } from "../../src/components/settings/AccountSecurity";
import { LetterboxdImport } from "../../src/components/settings/LetterboxdImport";
import { showWhereStored, useSecretsNote } from "../../src/components/settings/secretsNote";
import { SettingRow } from "../../src/components/settings/SettingRow";
import { StremioImport } from "../../src/components/settings/StremioImport";
import { DownloadsSelectionBar, useDownloadsModel } from "../../src/components/shared/downloads";
import { ServiceImport } from "../../src/components/shared/settingsImports";
import {
  dateLine,
  episodeTiming,
  formatFullDate,
  formatShortDate,
  useAnimeEpisodesCore,
} from "../../src/components/shared/title/titleModel";
import { SliderField } from "../../src/components/SliderField";
import { EpisodeRatingsViews } from "../../src/components/title/EpisodeRatingsViews";
import { CommandPalette } from "../../src/desk/CommandPalette";
import { DeskAnime } from "../../src/desk/DeskAnime";
import { DeskAnimeBrowse } from "../../src/desk/DeskAnimeSection";
import { DeskApp } from "../../src/desk/DeskApp";
import { Billboard } from "../../src/desk/DeskHome";
import { DeskPartyPanel } from "../../src/desk/DeskParty";
import { DeskSearch } from "../../src/desk/DeskSearch";
import { NavBar } from "../../src/desk/Nav";
import { PickForMeDialog } from "../../src/desk/PickForMeDialog";
import {
  AccountContext,
  forgetSettings,
  setSecretsPassphrase,
  startAccountBackend,
  type Account,
  type AccountBackend,
  type AccountSecurity,
  type AccountUser,
  type FriendEntry,
  type FriendsHandlers,
  type FriendSettings,
  type PartyHandlers,
  type PartyPresence,
  type Profile,
  type ProfileLock,
} from "../../src/lib/account";
import { hashPin } from "../../src/lib/account/pin";
import { askPin, endUnlocks, grantManage, MANAGE_UNLOCK_MS, setActiveLock, setPinAsker, type PinAnswer } from "../../src/lib/account/unlock";
import { aniZipQuery, type Anime } from "../../src/lib/anime";
import { api } from "../../src/lib/api";
import { clearSearchPivot, setSearchPhase, setSearchText } from "../../src/lib/catalog";
import { clearRecentCommands } from "../../src/lib/commands/palette";
import { friends, setFriendsOpen } from "../../src/lib/friends";
import { ratingGrid } from "../../src/lib/library/episodeRatings";
import { closePickForMe, isPickForMeOpen, openPickForMe } from "../../src/lib/library/picker";
import { setOpenFilesOpen, useOpenFilesOpen } from "../../src/lib/localFiles";
import { keys } from "../../src/lib/net";
import { DEFAULT_RULES, getParty, leaveParty, linkMedia, startParty, type PartyMedia, type PartyState } from "../../src/lib/party";
import { MOD } from "../../src/lib/platform/device";
import { RouterProvider, useNavigation, useRouter, type Route } from "../../src/lib/router";
import {
  bind,
  closeSettings,
  openSettings,
  resetBindings,
  resetPrefs,
  setPrefs,
  useSettingsOverlay,
} from "../../src/lib/settings";
import type { Download, LibraryItem, MetaPreview, Video } from "../../src/lib/types";
import { useDismiss } from "../../src/lib/ui/dismiss";
import { PhoneApp } from "../../src/phone/PhoneApp";
import { categories, notifications } from "../../src/phone/store";
import { AccountShell } from "../../src/screens/account/AccountShell";
import { ProfilesScreen } from "../../src/screens/account/ProfilesScreen";
import { AnimeBrowse } from "../../src/screens/Anime";
import { useHomeFeed } from "../../src/screens/homeFeed";
import { Search } from "../../src/screens/Search";
import { AccountPage } from "../../src/screens/settings/AccountPage";
import { setTvMode } from "../../src/tv/tvMode";
import { animeEntry, makeQueryClient, renderWithQuery } from "./helpers";
import {
  advanceTimers,
  byText,
  click,
  flushFake,
  flushMicrotasks,
  press,
  render,
  stubTauriInvoke,
  tick,
  typeInput,
  unmountRendered,
  waitFor,
} from "./render";

const HASH = await hashPin("2468", { iterations: 1000 });

const makeProfile = (id: string, name: string, lock: Partial<ProfileLock> | null = {}): Profile =>
  ({
    id,
    name,
    avatar: "fox",
    position: 0,
    ...(lock && { lock: { pin: null, viewingLimit: null, hideUnrated: false, ...lock } }),
  }) as Profile;

const makeAccount = (over: Partial<Account> = {}): Account => {
  const actor = over.profile ?? null;
  const profiles = over.profiles ?? (actor ? [actor] : []);
  return {
    enabled: true,
    status: "ready",
    user: { id: "user-1", email: "viewer@example.com" },
    profile: actor,
    profiles,
    lastProfileId: actor?.id ?? null,
    profilesView: "pick",
    twoStep: null,
    security: null,
    signOutBlocked: null,
    chooseProfile: async () => {},
    switchProfile: () => {},
    showSignIn: () => {},
    signOut: async () => {},
    setProfileLock: async () => {},
    guardContext: () => ({ actor, profiles, reauth: null, setLock: async () => {} }),
    ...over,
  } as unknown as Account;
};

const MEDIA: PartyMedia = {
  type: "series",
  metaId: "tt0000156",
  videoId: "tt0000156:1:3",
  label: "S1:E3 · The Harbour Light",
};

const deferred = <T,>() => {
  let resolve!: (v: T) => void;
  let reject!: (e: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
};

const modEvent = (key: string) =>
  new KeyboardEvent("keydown", {
    key,
    ctrlKey: MOD === "Ctrl",
    metaKey: MOD === "Meta",
    bubbles: true,
    cancelable: true,
  });

function stubTauriWindow() {
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __TAURI_EVENT_PLUGIN_INTERNALS__?: unknown };
  const prevInt = w.__TAURI_INTERNALS__;
  const prevEvt = w.__TAURI_EVENT_PLUGIN_INTERNALS__;
  w.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback: () => 0,
    unregisterCallback: () => {},
    invoke: async (cmd: string) => {
      if (cmd === "plugin:window|is_fullscreen" || cmd === "plugin:window|is_minimized") return false;
      if (cmd === "settings") return { colorScheme: "dark", startPage: "home", showCalendar: false };
      return [];
    },
  };
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  return () => {
    if (prevInt === undefined) delete w.__TAURI_INTERNALS__;
    else w.__TAURI_INTERNALS__ = prevInt;
    if (prevEvt === undefined) delete w.__TAURI_EVENT_PLUGIN_INTERNALS__;
    else w.__TAURI_EVENT_PLUGIN_INTERNALS__ = prevEvt;
  };
}

let savedFakeShellEnv: string | undefined;
let hasSavedFakeShellEnv = false;

async function installFakeBackend(b: AccountBackend) {
  if (!hasSavedFakeShellEnv) {
    savedFakeShellEnv = process.env.VITE_POLAR_FAKE_SHELL;
    hasSavedFakeShellEnv = true;
  }
  process.env.VITE_POLAR_FAKE_SHELL = "1";
  (globalThis as { __polarFakeAccount?: AccountBackend | null }).__polarFakeAccount = b;
  await startAccountBackend();
}

afterEach(async () => {
  jest.useRealTimers();
  await unmountRendered();
  leaveParty();
  await friends.disconnect();
  setFriendsOpen(false);
  setTvMode(false);
  endUnlocks();
  setActiveLock(null);
  closeSettings();
  closePickForMe();
  setOpenFilesOpen(false);
  clearRecentCommands();
  resetBindings();
  resetPrefs();
  setSearchText("");
  clearSearchPivot();
  setSearchPhase("idle");
  notifications.set(false);
  categories.set(null);
  localStorage.removeItem("polar.pinTries");
  localStorage.removeItem("polar.downloadsView");
  localStorage.removeItem("polar.episodeRatingsView");
  localStorage.removeItem("polar.episodeRatingsAxis");
  forgetSettings("p-sec");
  const g = globalThis as { __polarFakeAccount?: AccountBackend | null };
  if ("__polarFakeAccount" in g) {
    g.__polarFakeAccount = null;
    await startAccountBackend();
    delete g.__polarFakeAccount;
  }
  if (hasSavedFakeShellEnv) {
    if (savedFakeShellEnv === undefined) delete process.env.VITE_POLAR_FAKE_SHELL;
    else process.env.VITE_POLAR_FAKE_SHELL = savedFakeShellEnv;
    hasSavedFakeShellEnv = false;
  }
});

describe("UI shell bug-hunt regressions", () => {
  test("UI-1 (P0): AccountShell in TV mode lets ArrowDown and edge ArrowLeft leave an input, while Shift+Arrow stays owned", async () => {
    setTvMode(true);
    const { container } = await render(
      <AccountShell>
        <input type="text" defaultValue="abc" aria-label="Email" />
        <button type="button">Continue</button>
      </AccountShell>,
    );
    const input = container.querySelector<HTMLInputElement>("input")!;
    const btn = container.querySelector<HTMLButtonElement>("button")!;
    const rect = (x: number, y: number, w: number, h: number): DOMRect =>
      ({ x, y, left: x, top: y, right: x + w, bottom: y + h, width: w, height: h, toJSON: () => ({}) }) as DOMRect;
    input.getBoundingClientRect = () => rect(100, 100, 200, 40);
    btn.getBoundingClientRect = () => rect(100, 180, 200, 40);
    await act(async () => {
      input.focus();
      input.setSelectionRange(0, 0);
    });

    // Shift+ArrowDown stays owned by the text input (text selection).
    const shifted = new KeyboardEvent("keydown", { key: "ArrowDown", shiftKey: true, bubbles: true, cancelable: true });
    await act(async () => void input.dispatchEvent(shifted));
    expect(shifted.defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(input);

    // ArrowRight at caret 0 stays inside the text input.
    const insideRight = await press("ArrowRight", input);
    expect(insideRight.defaultPrevented).toBe(false);

    // ArrowLeft at caret 0 leaves the input via TV spatial navigation.
    const edgeLeft = await press("ArrowLeft", input);
    expect(edgeLeft.defaultPrevented).toBe(true);

    // ArrowDown escapes the input onto the button below.
    const down = await press("ArrowDown", input);
    expect(down.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(btn);
  });

  test("UI-2: Gate leaves active watch party when exiting a profile to picker or signed-out", async () => {
    const restoreWindow = stubTauriWindow();
    try {
      const p1 = makeProfile("p1", "Ada");
      const p2 = makeProfile("p2", "Ben");
      const acc1 = makeAccount({ status: "ready", profile: p1, profiles: [p1, p2] });
      const GateHost = ({ account }: { account: Account }) => (
        <AccountContext.Provider value={account}>
          <Gate />
        </AccountContext.Provider>
      );
      const qc = makeQueryClient();
      qc.setDefaultOptions({ queries: { enabled: false, retry: false } });
      const view = await renderWithQuery(<GateHost account={acc1} />, { qc });

      startParty(MEDIA, 0, false, { name: "Ada", avatar: "" });
      expect(getParty()).not.toBeNull();

      // Opening profile switcher (status: "profiles") must call leaveParty().
      const switching = makeAccount({ status: "profiles", profile: null, profiles: [p1, p2] });
      await view.rerender(<GateHost account={switching} />);
      await waitFor(() => getParty() === null);
      expect(getParty()).toBeNull();

      // Re-enter profile, start another party, then sign out -> must leave party again.
      await view.rerender(<GateHost account={acc1} />);
      startParty(MEDIA, 10, true, { name: "Ada", avatar: "" });
      expect(getParty()).not.toBeNull();
      const signedOut = makeAccount({ status: "signed-out", profile: null, profiles: [] });
      await view.rerender(<GateHost account={signedOut} />);
      await waitFor(() => getParty() === null);
      expect(getParty()).toBeNull();
    } finally {
      restoreWindow();
    }
  });

  test("UI-3: PinHost scopes finish to request id & resolves on unmount; PinFlow resets checking on error; AccountCheck guards unmount", async () => {
    // 1. PinHost: superseding request resolves earlier request as null; unmount resolves pending as null.
    const host = await render(<PinHost />);
    let p1!: Promise<PinAnswer>;
    let p2!: Promise<PinAnswer>;
    await act(async () => {
      p1 = askPin({ kind: "new", title: "First PIN" });
      p2 = askPin({ kind: "new", title: "Second PIN" });
    });
    expect(await p1).toBeNull();
    let p2Settled = false;
    void p2.then(() => {
      p2Settled = true;
    });
    await flushMicrotasks();
    expect(p2Settled).toBe(false);
    await host.unmount();
    expect(await p2).toBeNull();

    // 2. PinFlow: checkPin rejection clears checking state in try/finally and unmounting skips onDone.
    const parent = makeProfile("parent-u3", "Dana", { pin: HASH });
    const origImportKey = crypto.subtle.importKey;
    const answers: unknown[] = [];
    try {
      crypto.subtle.importKey = (() => Promise.reject(new Error("crypto boom"))) as typeof crypto.subtle.importKey;
      const flow = await render(
        <PinFlow request={{ kind: "check", title: "Enter PIN", profiles: [parent] }} onDone={(a) => answers.push(a)} />,
      );
      for (const d of "2468") await click(byText(flow.container, "button", d));
      await waitFor(() => !byText(flow.container, "button", "5").hasAttribute("disabled"));
      expect(byText(flow.container, "button", "5").hasAttribute("disabled")).toBe(false);
      expect(answers).toEqual([]);
      await flow.unmount();

      // Unmount while checkPin is in flight -> onDone must never fire.
      const pendingKey = deferred<CryptoKey>();
      crypto.subtle.importKey = (() => pendingKey.promise) as typeof crypto.subtle.importKey;
      const flow2 = await render(
        <PinFlow request={{ kind: "check", title: "Enter PIN", profiles: [parent] }} onDone={(a) => answers.push(a)} />,
      );
      for (const d of "2468") await click(byText(flow2.container, "button", d));
      await flow2.unmount();
      pendingKey.reject(new Error("late"));
      await flushMicrotasks();
      expect(answers).toEqual([]);
    } finally {
      crypto.subtle.importKey = origImportKey;
    }

    // 3. AccountCheck: unmounting while verify is in flight does not invoke onDone.
    const verifyGate = deferred<void>();
    let doneCount = 0;
    const check = await render(
      <AccountCheck
        reauth={{ email: "parent@example.com", start: async () => {}, verify: () => verifyGate.promise }}
        onDone={() => doneCount++}
      />,
    );
    await click(byText(check.container, "button", "Send Code"));
    await waitFor(() => check.container.querySelector("input"));
    await typeInput(check.container.querySelector<HTMLInputElement>("input")!, "123456");
    await click(byText(check.container, "button", "Confirm"));
    await check.unmount();
    verifyGate.resolve();
    await flushMicrotasks();
    expect(doneCount).toBe(0);
  });

  test("UI-4: DeskPartyPanel and PartyMenu+PartyHost route peer stream links through LinkConfirm, while own links navigate directly", async () => {
    const peerUrl = "https://stream.example.com/episode.mkv";
    const peerMedia = linkMedia(peerUrl);
    const makeState = (by: string): PartyState => ({
      code: "K7MPQ4",
      status: "live",
      me: "m2",
      hostId: "m1",
      members: [
        { id: "m1", name: "Ash", avatar: "", joinedAt: 1, waiting: false },
        { id: "m2", name: "Bea", avatar: "", joinedAt: 2, waiting: false },
      ],
      playback: { v: 2, by, media: peerMedia, paused: false, held: false, position: 30, lag: 0, at: performance.now() },
      notes: [],
      rules: { ...DEFAULT_RULES, v: 2 },
      knocking: false,
      knockers: [],
      positions: {},
      quiet: false,
      resync: 0,
    });
    const Where = () => <output data-testid="where">{JSON.stringify(useRouter().current)}</output>;
    const me = { name: "Bea", avatar: "" };

    // DeskPartyPanel with peer-supplied link: must confirm first.
    const desk = await renderWithQuery(
      <RouterProvider initial={[{ name: "home" }]}>
        <DeskPartyPanel party={makeState("m1")} me={me} link={false} onClose={() => {}} />
        <Where />
      </RouterProvider>,
    );
    await click(byText(desk.container, ".dk-pp-row-label", "Go to the current stream").closest("button"));
    expect(JSON.parse(desk.container.querySelector("output")!.textContent!)).toMatchObject({ name: "home" });
    expect(document.querySelector("[data-testid=party-link-url]")?.textContent).toBe(peerUrl);
    await click(byText(document.body, "button", "Not Now"));
    expect(JSON.parse(desk.container.querySelector("output")!.textContent!)).toMatchObject({ name: "home" });
    await click(byText(desk.container, ".dk-pp-row-label", "Go to the current stream").closest("button"));
    await click(byText(document.body, "button", "Play"));
    expect(JSON.parse(desk.container.querySelector("output")!.textContent!)).toMatchObject({
      name: "player",
      stream: { url: peerUrl },
    });
    await desk.unmount();

    // PartyMenu with PartyHost mounted: survives menu unmount via onClose because PartyHost hosts LinkConfirm.
    function MenuWithHost() {
      const [open, setOpen] = useState(true);
      return (
        <>
          {open && <PartyMenu party={makeState("m1")} onClose={() => setOpen(false)} />}
          <PartyHost />
          <Where />
        </>
      );
    }
    const hosted = await renderWithQuery(
      <RouterProvider initial={[{ name: "home" }]}>
        <MenuWithHost />
      </RouterProvider>,
      { account: "signed-out" },
    );
    await click(byText(hosted.container, "button", "Go to the Current Stream"));
    expect(document.querySelector("[data-testid=party-link-url]")?.textContent).toBe(peerUrl);
    await click(byText(document.body, "button", "Play"));
    expect(JSON.parse(hosted.container.querySelector("output")!.textContent!)).toMatchObject({
      name: "player",
      stream: { url: peerUrl },
    });
    await hosted.unmount();

    // Own link (by === me): navigates directly without LinkConfirm.
    const own = await renderWithQuery(
      <RouterProvider initial={[{ name: "home" }]}>
        <DeskPartyPanel party={makeState("m2")} me={me} link={false} onClose={() => {}} />
        <Where />
      </RouterProvider>,
    );
    await click(byText(own.container, ".dk-pp-row-label", "Go to the current stream").closest("button"));
    expect(document.querySelector("[data-testid=party-link-url]")).toBeNull();
    expect(JSON.parse(own.container.querySelector("output")!.textContent!)).toMatchObject({
      name: "player",
      stream: { url: peerUrl },
    });
  });

  test("UI-5: AccountSecurityCard keys passkeys and authenticators queries by account.user.id", async () => {
    const qc = makeQueryClient();
    const makeSec = (passkeyName: string | null, authName: string | null): AccountSecurity => ({
      refreshUser: async () => {},
      changeEmail: async () => {},
      confirmEmailChange: async () => true,
      authenticators: async () => (authName ? [{ id: "a1", name: authName, createdAt: "2026-01-01" }] : []),
      addAuthenticator: async () => ({ id: "a2", secret: "SECRET", uri: "otpauth://", qr: "" }),
      confirmAuthenticator: async () => {},
      cancelAuthenticator: async () => {},
      removeAuthenticators: async () => {},
      passkeysSupported: true,
      passkeys: async () => (passkeyName ? [{ id: "pk1", name: passkeyName, createdAt: "2026-01-01" }] : []),
      addPasskey: async () => ({ id: "pk2", name: "New", createdAt: "2026-01-01" }),
      removePasskey: async () => {},
    });

    function Wrapper({ user, security }: { user: AccountUser; security: AccountSecurity }) {
      const [open, setOpen] = useState<string | null>("passkeys");
      const acc = makeAccount({ user, security });
      return (
        <AccountContext.Provider value={acc}>
          <AccountSecurityCard expand={(id) => ({ open: open === id, onToggle: () => setOpen(open === id ? null : id) })} />
        </AccountContext.Provider>
      );
    }

    const view = await renderWithQuery(
      <Wrapper user={{ id: "u-a", email: "a@example.com" }} security={makeSec("Alice Key", "Alice Auth")} />,
      { qc },
    );
    await waitFor(() => view.container.textContent?.includes("Alice Key"));
    expect(view.container.textContent).toContain("Alice Key");

    // Switch to Account B sharing the exact same QueryClient without wiping cache manually.
    await view.rerender(
      <Wrapper user={{ id: "u-b", email: "b@example.com" }} security={makeSec(null, null)} />,
    );
    await waitFor(() => !view.container.textContent?.includes("Alice Key"));
    expect(view.container.textContent).not.toContain("Alice Key");
    expect(view.container.textContent).not.toContain("Alice Auth");
  });

  test("UI-6: Importers capture targetSpace and abort addon/library writes on profile switch or unmount", async () => {
    const importGate = deferred<{ library: number; progress: number }>();
    const importedSpaces: (string | undefined)[] = [];
    const installedAddons: string[] = [];
    const origImport = api.importLibrary;
    const origInstall = api.installAddon;
    const origSearch = api.searchMovies;
    try {
      api.importLibrary = async (_lib, _prog, space) => {
        importedSpaces.push(space);
        return importGate.promise;
      };
      api.installAddon = async (url: string) => {
        installedAddons.push(url);
        return { manifestUrl: url, manifest: { id: url, name: "Addon", version: "1.0.0", resources: [], types: [] } } as never;
      };

      const profA = makeProfile("prof-a", "Ada");
      const profB = makeProfile("prof-b", "Ben");
      const exportJson = JSON.stringify({
        addons: {
          addons: [{ transportUrl: "https://one.example.org/manifest.json", flags: {}, manifest: { id: "org.example.one", name: "Example One" } }],
        },
        library: {
          uid: "0001",
          items: { tt0000005: { _id: "tt0000005", type: "movie", name: "Night Ferry", removed: false, temp: false, state: {} } },
        },
      });
      const StremioHost = ({ account }: { account: Account }) => (
        <AccountContext.Provider value={account}>
          <StremioImport />
        </AccountContext.Provider>
      );
      const stremio = await renderWithQuery(<StremioHost account={makeAccount({ profile: profA, profiles: [profA, profB] })} />, {
        seed: [[keys.addons, []]],
      });
      const input = stremio.container.querySelector<HTMLInputElement>("input[type=file]")!;
      Object.defineProperty(input, "files", { value: [new File([exportJson], "export.json", { type: "application/json" })], configurable: true });
      await act(async () => void input.dispatchEvent(new Event("change", { bubbles: true })));
      await waitFor(() => stremio.container.textContent?.includes("All add-ons"));
      await click(byText(stremio.container, ".settings-row-title", "All add-ons").closest("label")!.querySelector("[role=switch]"));
      await click(byText(stremio.container, "button", "Import"));
      await waitFor(() => importedSpaces.length === 1);
      expect(importedSpaces).toEqual(["prof-a"]);

      // Switch profile while importLibrary is still in flight -> installAddon must not run.
      await stremio.rerender(<StremioHost account={makeAccount({ profile: profB, profiles: [profA, profB] })} />);
      importGate.resolve({ library: 1, progress: 0 });
      await flushMicrotasks();
      await tick(10);
      expect(installedAddons).toEqual([]);
      await stremio.unmount();

      // 2. LetterboxdImport skips importLibrary when unmounted during search.
      const searchGate = deferred<MetaPreview[]>();
      const lbSpaces: (string | undefined)[] = [];
      api.searchMovies = () => searchGate.promise;
      api.importLibrary = async (_lib, _prog, space) => {
        lbSpaces.push(space);
        return { library: 1, progress: 0 };
      };
      const lb = await renderWithQuery(<LetterboxdImport />, { account: makeAccount({ profile: profA }) });
      const lbInput = lb.container.querySelector<HTMLInputElement>("input[type=file]")!;
      const csv = "Date,Name,Year,Letterboxd URI\n2024-03-01,The Lantern Keepers,2001,https://boxd.example.com/a1\n";
      Object.defineProperty(lbInput, "files", { value: [new File([csv], "watched.csv", { type: "text/csv" })], configurable: true });
      await act(async () => void lbInput.dispatchEvent(new Event("change", { bubbles: true })));
      await waitFor(() => lb.container.textContent?.includes("Find and import"));
      const lbBtn = byText(lb.container, ".settings-row-title", "Find and import 1 film").parentElement!.parentElement!.querySelector("button")!;
      await click(lbBtn);
      await lb.unmount();
      searchGate.resolve([{ id: "tt0000001", type: "movie", name: "The Lantern Keepers", releaseInfo: "2001" }]);
      await flushMicrotasks();
      await tick(10);
      expect(lbSpaces).toEqual([]);

      // 3. ServiceImport (shared by ListImport/TraktImport/SimklImport) captures targetSpace and flips isActive on profile switch.
      const svcGate = deferred<void>();
      let capturedSpace: string | undefined;
      let activeAfterSwitch: boolean | undefined;
      const run = async (
        _preview: { n: number },
        _choice: { library: boolean; watched: boolean },
        _setStep: (s: string) => void,
        targetSpace: string,
        isActive: () => boolean,
      ) => {
        capturedSpace = targetSpace;
        await svcGate.promise;
        activeAfterSwitch = isActive();
        return "Done";
      };
      const svcProps = (space: string) => ({
        space,
        intro: "Test intro",
        readLabel: "Load List",
        readStep: "Loading…",
        libraryLabel: "Library",
        watchedLabel: "Watched",
        failImport: "Failed",
        previewText: () => "1 title",
        read: async () => ({ n: 1 }),
        readError: () => "Read failed",
        run,
        counts: () => ({ library: 1, watched: 0, empty: false, nothing: () => false }),
      });
      const svc = await renderWithQuery(<ServiceImport {...svcProps("prof-a")} />);
      await click(byText(svc.container, "button", "Load List"));
      await waitFor(() => [...svc.container.querySelectorAll("button")].some((b) => b.textContent?.trim() === "Import"));
      await click(byText(svc.container, "button", "Import"));
      expect(capturedSpace).toBe("prof-a");
      await svc.rerender(<ServiceImport {...svcProps("prof-b")} />);
      svcGate.resolve();
      await flushMicrotasks();
      expect(activeAfterSwitch).toBe(false);
    } finally {
      api.importLibrary = origImport;
      api.installAddon = origInstall;
      api.searchMovies = origSearch;
    }
  });

  test("UI-7: malformed episode release dates never throw RangeError in title date helpers", () => {
    for (const bad of ["TBA", "0000-00-00", "not-a-date", ""]) {
      expect(() => formatShortDate(bad)).not.toThrow();
      expect(() => formatFullDate(bad)).not.toThrow();
      expect(formatShortDate(bad)).toBeUndefined();
      expect(formatFullDate(bad)).toBeUndefined();
      const v: Video = { id: "tt0000001:1:1", title: "Pilot", season: 1, episode: 1, released: bad };
      expect(() => dateLine(v, true)).not.toThrow();
      expect(dateLine(v, true)).toBe("Not yet released");
      expect(dateLine(v, false)).toBeUndefined();
      expect(() => episodeTiming(v, undefined)).not.toThrow();
    }
    expect(formatShortDate("2025-05-10T00:00:00Z")).toBeTruthy();
    expect(formatFullDate("2025-05-10T00:00:00Z")).toContain("2025");
  });

  test("UI-15: ProfilesScreen IconPicker makes all avatar radios tabIndex=0 in TV mode", async () => {
    const p1 = makeProfile("p1", "Ada");
    const acc = makeAccount({ profile: p1, profiles: [p1] });
    setTvMode(true);
    const tvView = await render(
      <AccountContext.Provider value={acc}>
        <ProfilesScreen initial="manage" />
      </AccountContext.Provider>,
    );
    await click(tvView.container.querySelector(".profile-tile"));
    await click(tvView.container.querySelector('button[aria-label="Change profile icon"]'));
    const tvRadios = [...tvView.container.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    expect(tvRadios.length).toBeGreaterThan(2);
    expect(tvRadios.every((r) => r.tabIndex === 0)).toBe(true);
    await tvView.unmount();

    setTvMode(false);
    const deskView = await render(
      <AccountContext.Provider value={acc}>
        <ProfilesScreen initial="manage" />
      </AccountContext.Provider>,
    );
    await click(deskView.container.querySelector(".profile-tile"));
    await click(deskView.container.querySelector('button[aria-label="Change profile icon"]'));
    const deskRadios = [...deskView.container.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    expect(deskRadios.length).toBeGreaterThan(2);
    expect(deskRadios.filter((r) => r.tabIndex === 0).length).toBeLessThan(deskRadios.length);
  });

  test("UI-16: DeskApp closeRun closes a TitleDialog run even after >8 nested title opens evict initial r.key", async () => {
    const origAnimate = Element.prototype.animate;
    const origGetAnims = Element.prototype.getAnimations;
    Element.prototype.animate = (() => ({
      finished: Promise.resolve(),
      cancel() {},
      finish() {},
      pause() {},
      play() {},
      addEventListener() {},
      removeEventListener() {},
    })) as unknown as typeof Element.prototype.animate;
    Element.prototype.getAnimations = (() => []) as typeof Element.prototype.getAnimations;
    try {
      let navApi: ReturnType<typeof useNavigation> | null = null;
      let stackLen = 0;
      function ScreenProbe({ route }: { route: Route }) {
        navApi = useNavigation();
        stackLen = useRouter().stack.length;
        return <div data-testid={`screen-${route.name}`} />;
      }
      const view = await renderWithQuery(
        <RouterProvider initial={[{ name: "calendar" }]}>
          <DeskApp Screen={ScreenProbe} Settings={() => null} />
        </RouterProvider>,
        {
          account: "signed-out",
          seed: [
            [keys.library, []],
            [keys.history, []],
            [keys.continue, []],
            [["downloads"], []],
            [keys.settings, { colorScheme: "dark", reduceMotion: "on" }],
          ],
        },
      );
      // Open 10 nested details (> MAX_DEPTH = 8), evicting the run's original entry key.
      for (let i = 1; i <= 10; i++) {
        await act(async () => {
          navApi!.navigate({ name: "detail", type: "movie", id: `tt00001${String(i).padStart(2, "0")}` });
        });
      }
      await waitFor(() => document.querySelector('.dk-round[aria-label="Close"]') !== null);
      expect(stackLen).toBeGreaterThan(1);
      await click(document.querySelector('.dk-round[aria-label="Close"]'));
      await waitFor(() => stackLen === 1);
      expect(stackLen).toBe(1);
      await view.unmount();
    } finally {
      Element.prototype.animate = origAnimate;
      Element.prototype.getAnimations = origGetAnims;
    }
  });

  test("UI-18: DeskHome and DeskAnime billboards pause auto-advance when modal/overlay blockers or dismiss layers are active", async () => {
    jest.useFakeTimers();
    const items: MetaPreview[] = [
      { id: "tt0000101", type: "movie", name: "Harbour Lights", background: "https://art.example/1.jpg", description: "One" },
      { id: "tt0000102", type: "movie", name: "Glass Meridian", background: "https://art.example/2.jpg", description: "Two" },
    ];
    let shown = 0;
    const BlockerHost = ({ blockerClass, dismissActive }: { blockerClass?: string; dismissActive?: boolean }) => {
      useDismiss(!!dismissActive, () => {});
      return (
        <div className="dk-tab-page" data-active="true">
          <Billboard items={items} onShown={(i) => { shown = i; }} />
          {blockerClass && <div className={blockerClass} />}
        </div>
      );
    };

    const view = await renderWithQuery(<BlockerHost blockerClass="ph-sources-overlay" />, { router: true });
    expect(shown).toBe(0);
    await advanceTimers(10_000);
    expect(shown).toBe(0);

    for (const cls of ["ph-play-pending", "dk-cmd-panel", "dk-pick-dlg", "dk-list"]) {
      await view.rerender(<BlockerHost blockerClass={cls} />);
      await advanceTimers(10_000);
      expect(shown).toBe(0);
    }

    // Active dismissDepth() > 0 also pauses auto-advance.
    await view.rerender(<BlockerHost dismissActive />);
    await advanceTimers(10_000);
    expect(shown).toBe(0);

    // Removing all blockers resumes auto-advance.
    await view.rerender(<BlockerHost />);
    await advanceTimers(10_000);
    expect(shown).toBe(1);
    await view.unmount();

    // DeskAnime billboard also pauses while .dk-cmd-panel is open.
    const animeSlides = [
      { id: 101, title: "Lantern Keepers", name: "Lantern Keepers", poster: "https://art.example/a1.jpg", background: "https://art.example/ab1.jpg", description: "One", episodes: 12 },
      { id: 102, title: "Glass Orbit", name: "Glass Orbit", poster: "https://art.example/a2.jpg", background: "https://art.example/ab2.jpg", description: "Two", episodes: 12 },
    ];
    const animeView = await renderWithQuery(
      <div className="dk-tab-page" data-active="true">
        <DeskAnime chrome="nav" />
        <div className="dk-cmd-panel" />
      </div>,
      {
        router: true,
        account: "signed-out",
        seed: [
          [keys.anime.catalogHome, { trending: animeSlides, season: [], top: [], upcoming: [], movies: [], popular: [] }],
          [keys.settings, { colorScheme: "dark" }],
        ],
      },
    );
    await flushFake();
    const firstSlideText = animeView.container.querySelector(".dk-billboard")?.textContent ?? "";
    await advanceTimers(10_000);
    expect(animeView.container.querySelector(".dk-billboard")?.textContent ?? "").toBe(firstSlideText);
  });

  test("UI-20: FriendsPanel and PartyInviteFriends disable busy buttons and guard against double-click duplicate RPCs", async () => {
    const turnOnGate = deferred<FriendSettings>();
    const inviteGate = deferred<void>();
    let turnOnCalls = 0;
    let inviteCalls = 0;
    let friendHandlers: FriendsHandlers | null = null;
    const samId = "00000000-0000-4000-8000-00000000005a";
    const samEntry: FriendEntry = { id: samId, name: "Sam", avatar: "fox", state: "accepted", incoming: false };

    await installFakeBackend({
      friends: {
        settings: async () => null,
        defaultOn: async () => null,
        on: () => {
          turnOnCalls++;
          return turnOnGate.promise;
        },
        off: async () => {},
        list: async () => [samEntry],
        setPrivacy: async () => {},
        request: async () => ({ status: "sent" as const }),
        accept: async () => {},
        remove: async () => {},
        invite: () => {
          inviteCalls++;
          return inviteGate.promise;
        },
        connect: (_profileId: string, handlers: FriendsHandlers) => {
          friendHandlers = handlers;
          return { track: () => {}, follow: () => {}, close: async () => {} };
        },
      },
    } as unknown as AccountBackend);

    const p1 = makeProfile("prof-f1", "Ada");
    friends.start(p1.id);
    await waitFor(() => friends.get().checked);

    const panel = await renderWithQuery(<FriendsBody inDialog={false} />, { router: true, account: makeAccount({ profile: p1 }) });
    await waitFor(() => panel.container.textContent?.includes("Turn On Friends"));
    const turnOnBtn = byText(panel.container, "button", "Turn On Friends") as HTMLButtonElement;
    await click(turnOnBtn);
    expect(turnOnBtn.disabled).toBe(true);
    await click(turnOnBtn);
    expect(turnOnCalls).toBe(1);
    turnOnGate.resolve({ code: "ABCD1234", online: true, watching: true, join: true });
    await waitFor(() => friends.get().settings !== null);
    await panel.unmount();

    // Now test PartyInviteFriends inside PartyMenu while online friend Sam is present.
    await waitFor(() => friendHandlers !== null && friends.get().entries.length > 0);
    await act(async () => {
      friendHandlers!.onPresence(samId, { id: samId, seq: 1 });
    });
    startParty(MEDIA, 0, false, { name: "Ada", avatar: "" });
    friends.setShown({ party: getParty()!.code, watching: null });
    const menu = await renderWithQuery(<PartyMenu party={getParty()!} />, {
      router: true,
      account: makeAccount({ profile: p1 }),
    });
    const invBtn = byText(menu.container, "button", "Invite") as HTMLButtonElement;
    await click(invBtn);
    expect(invBtn.disabled).toBe(true);
    await click(invBtn);
    expect(inviteCalls).toBe(1);
    inviteGate.resolve();
    await waitFor(() => menu.container.textContent?.includes("Invited"));
  });

  test("UI-34: ProfileLockRows includes active Kids limit 10 in phone label and desktop Dropdown options", async () => {
    const kid10 = makeProfile("kid-10", "Milo", { viewingLimit: 10, hideUnrated: true });
    const acc = makeAccount({ profile: kid10, profiles: [kid10] });

    const phone = await render(
      <AccountContext.Provider value={acc}>
        <ProfileLockRows profile={kid10} variant="netflix" />
      </AccountContext.Provider>,
    );
    expect(phone.container.textContent).toContain("10 · Unrated hidden");
    expect(phone.container.textContent).not.toContain("No restrictions");
    await phone.unmount();

    const desk = await render(
      <AccountContext.Provider value={acc}>
        <ProfileLockRows profile={kid10} />
      </AccountContext.Provider>,
    );
    const trigger = desk.container.querySelector<HTMLButtonElement>('button[aria-label^="Viewing Restrictions:"]')!;
    expect(trigger).toBeTruthy();
    expect(trigger.textContent).toContain("10 · Unrated hidden");
    expect(trigger.textContent).not.toContain("No restrictions");
    await click(trigger);
    const optionLabels = [...document.querySelectorAll(".select-item-text")].map((el) => el.textContent?.trim());
    expect(optionLabels).toContain("10");
  });

  test("UI-35: SettingRow forwards disabled to Dropdown and NumberRow/SliderField", async () => {
    let changed = 0;
    const view = await renderWithQuery(
      <>
        <SettingRow id="drcProfile" disabled onChanged={() => changed++} />
        <SettingRow id="autoSkipDelay" disabled onChanged={() => changed++} />
        <Dropdown label="Manual" value="a" disabled onChange={() => changed++} options={[{ value: "a", label: "A" }, { value: "b", label: "B" }]} />
      </>,
      { seed: [[keys.settings, {}]] },
    );
    const triggers = [...view.container.querySelectorAll<HTMLButtonElement>(".select-trigger")];
    expect(triggers.length).toBe(2);
    for (const t of triggers) expect(t.disabled).toBe(true);
    const numInput = view.container.querySelector<HTMLInputElement>(".slider-field-box input")!;
    expect(numInput.disabled).toBe(true);
    await click(triggers[0]);
    expect(document.querySelector(".select-popup")).toBeNull();
    expect(changed).toBe(0);
  });

  test("UI-36: useSecretsNote subscribes reactively to secrets state changes", async () => {
    const pSec = makeProfile("p-sec", "Ada");
    const Probe = () => <p data-testid="note">{useSecretsNote() ?? ""}</p>;
    const view = await render(
      <AccountContext.Provider value={makeAccount({ profile: pSec })}>
        <Probe />
      </AccountContext.Provider>,
    );
    expect(view.container.querySelector("[data-testid=note]")?.textContent).toContain("stored readable on the server");

    await act(async () => {
      setSecretsPassphrase("p-sec", "correct horse battery");
    });
    expect(view.container.querySelector("[data-testid=note]")?.textContent).toContain("encrypted with your passphrase");
  });

  test("UI-37: Marketplace preserves embedded mode, showWhereStored sets settingId=secrets, and AccountPage expands live", async () => {
    const OverlayProbe = () => <output data-testid="ov">{JSON.stringify(useSettingsOverlay())}</output>;

    // 1. Marketplace preserves embedded: true when navigating to Add-ons.
    openSettings("marketplace", { embedded: true });
    const market = await renderWithQuery(
      <>
        <MarketplacePage />
        <OverlayProbe />
      </>,
      { seed: [[keys.addons, []]] },
    );
    await typeInput(market.container.querySelector<HTMLInputElement>('input[aria-label="Search add-ons"]')!, "zzzz-no-match");
    await click(byText(market.container, "button", "install it from its URL"));
    expect(JSON.parse(market.container.querySelector("[data-testid=ov]")!.textContent!)).toMatchObject({
      open: true,
      page: "addons",
      embedded: true,
    });
    await market.unmount();

    // 2. ProfileMenu opens Settings via openSettings cleanly.
    closeSettings();
    const pm = await renderWithQuery(
      <>
        <ProfileMenu />
        <OverlayProbe />
      </>,
      {
        router: true,
        account: makeAccount({ enabled: false, status: "guest", profile: null, profiles: [] }),
        seed: [[keys.settings, { showCalendar: true }]],
      },
    );
    await click(pm.container.querySelector("button"));
    await waitFor(() => document.body.textContent?.includes("Settings"));
    await click(byText(document.body, "button.profile-pop-row", "Settings"));
    expect(JSON.parse(pm.container.querySelector("[data-testid=ov]")!.textContent!)).toMatchObject({
      open: true,
    });
    await pm.unmount();

    // 3. showWhereStored sets settingId: "secrets" and already-mounted AccountPage expands secrets row live.
    closeSettings();
    const p1 = makeProfile("p-acc", "Ada");
    const accPage = await renderWithQuery(
      <>
        <AccountPage />
        <OverlayProbe />
      </>,
      {
        account: makeAccount({ profile: p1, profiles: [p1] }),
        seed: [
          [keys.addons, []],
          [keys.settings, {}],
        ],
      },
    );
    const secretsBtn = accPage.container.querySelector<HTMLButtonElement>('[data-setting="secrets"] button.settings-row-button')!;
    expect(secretsBtn.getAttribute("aria-expanded")).toBe("false");
    await act(async () => {
      showWhereStored();
    });
    expect(JSON.parse(accPage.container.querySelector("[data-testid=ov]")!.textContent!)).toMatchObject({
      open: true,
      page: "account",
      settingId: "secrets",
    });
    expect(secretsBtn.getAttribute("aria-expanded")).toBe("true");
  });

  test("UI-38: ManageGate auto-relocks when MANAGE_UNLOCK_MS elapses and security mutations re-check guardManage", async () => {
    jest.useFakeTimers();
    const parent = makeProfile("parent-38", "Dana", { pin: HASH });
    const kid = makeProfile("kid-38", "Milo", { viewingLimit: 9 });
    const acc = makeAccount({ profile: kid, profiles: [parent, kid] });

    grantManage(kid.id);
    const gate = await render(
      <AccountContext.Provider value={acc}>
        <ManageGate>
          <p data-testid="secret-panel">Unlocked account controls</p>
        </ManageGate>
      </AccountContext.Provider>,
    );
    expect(gate.container.querySelector("[data-testid=secret-panel]")).not.toBeNull();

    // Advance past MANAGE_UNLOCK_MS -> ManageGate must re-lock automatically!
    await advanceTimers(MANAGE_UNLOCK_MS + 100);
    expect(gate.container.querySelector("[data-testid=secret-panel]")).toBeNull();
    expect(gate.container.textContent).toContain("This profile has a viewing limit");
    await gate.unmount();

    // Destructive / security mutation (email change) re-checks guardManage and blocks when cancelled.
    jest.useRealTimers();
    endUnlocks();
    let emailChanged = 0;
    let pinAsked = 0;
    const undoPin = setPinAsker(async () => {
      pinAsked++;
      return null;
    });
    try {
      const security: AccountSecurity = {
        refreshUser: async () => {},
        changeEmail: async () => {
          emailChanged++;
        },
        confirmEmailChange: async () => true,
        authenticators: async () => [],
        addAuthenticator: async () => ({ id: "a", secret: "", uri: "", qr: "" }),
        confirmAuthenticator: async () => {},
        cancelAuthenticator: async () => {},
        removeAuthenticators: async () => {},
      };
      const secView = await renderWithQuery(
        <AccountSecurityCard expand={(id) => ({ open: id === "email", onToggle: () => {} })} />,
        { account: makeAccount({ profile: kid, profiles: [parent, kid], security }) },
      );
      await typeInput(secView.container.querySelector<HTMLInputElement>('input[aria-label="New email address"]')!, "new@example.com");
      await click(byText(secView.container, "button", "Change"));
      await flushMicrotasks();
      expect(pinAsked).toBe(1);
      expect(emailChanged).toBe(0);
    } finally {
      undoPin();
    }
  });

  test("UI-39: useHomeFeed top-up includes trending movies even when topUpSeries is empty", async () => {
    setPrefs({ hideWatched: true }, { quiet: true });
    let feedItems: MetaPreview[] | undefined;
    function Probe() {
      feedItems = useHomeFeed().items;
      return null;
    }
    const feat: MetaPreview = { id: "tt0000010", type: "movie", name: "Harbour One", background: "https://art.example/b0.jpg", description: "Lead" };
    const m1: MetaPreview = { id: "tt0000011", type: "movie", name: "Harbour Two", background: "https://art.example/b1.jpg", description: "M1" };
    const m2: MetaPreview = { id: "tt0000012", type: "movie", name: "Harbour Three", background: "https://art.example/b2.jpg", description: "M2" };
    await renderWithQuery(<Probe />, {
      router: true,
      seed: [
        [keys.featured, [feat]],
        [keys.catalog("series", "trending"), []],
        [keys.catalog("movie", "trending"), [m1, m2]],
        [keys.library, []],
        [keys.continue, []],
        [keys.history, [{ metaId: "tt0000999", videoId: "tt0000999", type: "movie", name: "Already Seen", position: 6000, duration: 6000, updatedAt: 100 }]],
        [keys.addons, []],
        [keys.settings, {}],
      ],
    });
    expect(feedItems?.map((x) => x.id)).toEqual(["tt0000010", "tt0000011", "tt0000012"]);
  });

  test("UI-40: FriendsHost InviteToast calls leaveParty on dismiss while knocking and ignores stale rejection", async () => {
    let friendHandlers: FriendsHandlers | null = null;
    const samId = "00000000-0000-4000-8000-00000000005a";
    await installFakeBackend({
      friends: {
        settings: async () => ({ code: "ABCD1234", online: true, watching: true, join: true }),
        defaultOn: async () => null,
        on: async () => ({ code: "ABCD1234", online: true, watching: true, join: true }),
        off: async () => {},
        list: async () => [{ id: samId, name: "Sam", avatar: "fox", state: "accepted", incoming: false }],
        setPrivacy: async () => {},
        request: async () => ({ status: "sent" as const }),
        accept: async () => {},
        remove: async () => {},
        invite: async () => {},
        connect: (_p: string, handlers: FriendsHandlers) => {
          friendHandlers = handlers;
          return { track: () => {}, follow: () => {}, close: async () => {} };
        },
      },
      party: {
        connect: (_code: string, _me: PartyPresence, handlers: PartyHandlers) => {
          setTimeout(() => {
            handlers.onPresence([{ id: "host-1", name: "Sam", avatar: "fox", joinedAt: 1 }]);
            handlers.onMessage({ t: "rules", v: 1, by: "host-1", rules: { ...DEFAULT_RULES, approve: true } });
          }, 0);
          return { send: () => {}, updatePresence: () => {}, close: async () => {} };
        },
      },
    } as unknown as AccountBackend);

    const p1 = makeProfile("prof-host", "Ada");
    const view = await renderWithQuery(<FriendsHost />, { account: makeAccount({ profile: p1 }) });
    await waitFor(() => friendHandlers !== null);

    await act(async () => {
      friendHandlers!.onInvite({ from: samId, party: "KNOCK1" });
    });
    await waitFor(() => document.body.textContent?.includes("Join"));
    await click(byText(document.body, "button", "Join"));
    await waitFor(() => getParty()?.knocking === true);
    expect(getParty()?.code).toBe("KNOCK1");

    // Dismiss the invite toast while knocking -> must call leaveParty() and not show stale error.
    await click(document.querySelector('button[aria-label="Dismiss"]'));
    expect(getParty()).toBeNull();
    await flushMicrotasks();
    expect(view.container.querySelector("[role=alert]")).toBeNull();
  });

  test("UI-41: SliderField pressing Escape reverts typed and arrow-adjusted values without calling onChange", async () => {
    const changes: number[] = [];
    const { container } = await render(
      <SliderField label="Skip" value={10} min={0} max={60} step={1} onChange={(n) => changes.push(n)} />,
    );
    const input = container.querySelector<HTMLInputElement>(".slider-field-box input")!;
    await act(async () => input.focus());
    await typeInput(input, "42");
    await press("Escape", input);
    expect(changes).toEqual([]);
    expect(input.value).toBe("10");

    // ArrowUp shifts live preview to 11; Escape reverts without committing 11.
    await act(async () => input.focus());
    await press("ArrowUp", input);
    expect(input.value).toBe("11");
    await press("Escape", input);
    expect(changes).toEqual([]);
    expect(input.value).toBe("10");
  });

  test("UI-42: useAnimeEpisodesCore separates hasRecaps from hasFiller", async () => {
    const anime = {
      id: 777,
      title: { english: "Starlight Harbour", romaji: "Starlight Harbour", native: null },
    } as unknown as Anime;
    const pb = {
      malId: 7770,
      metaId: "tt0000777",
      episodes: [{ number: 1, video: { id: "tt0000777:1:1", title: "Ep 1", season: 1, episode: 1 } }],
      next: { kind: "start" as const },
      byVideo: new Map(),
    } as unknown as Parameters<typeof useAnimeEpisodesCore>[1];

    let core: ReturnType<typeof useAnimeEpisodesCore> | null = null;
    function Probe() {
      core = useAnimeEpisodesCore(anime, pb, undefined, () => {});
      return null;
    }

    // Filler-only flags -> hasFiller = true, hasRecaps = false.
    const qc1 = makeQueryClient([[keys.anime.episodeFlags(7770, "starlight-harbour"), new Map([[1, { filler: true, recap: false }]])]]);
    const v1 = await renderWithQuery(<Probe />, { qc: qc1 });
    expect(core!.hasFiller).toBe(true);
    expect(core!.hasRecaps).toBe(false);
    await v1.unmount();

    // Recap flag -> hasRecaps = true.
    const qc2 = makeQueryClient([[keys.anime.episodeFlags(7770, "starlight-harbour"), new Map([[1, { filler: false, recap: true }]])]]);
    const v2 = await renderWithQuery(<Probe />, { qc: qc2 });
    expect(core!.hasFiller).toBe(false);
    expect(core!.hasRecaps).toBe(true);
  });

  test("UI-43: useDownloadsModel prunes off-filter selected IDs and DownloadsSelectionBar intersects shownIds", async () => {
    const movieDl: Download = {
      id: "tt0000201",
      metaId: "tt0000201",
      type: "movie",
      name: "Harbour Lights",
      quality: "1080p",
      file: "/tmp/harbour.mkv",
      received: 1000,
      total: 1000,
      state: "done",
      addedAt: 1,
    };
    const seriesDl: Download = {
      id: "tt0000202:1:1",
      metaId: "tt0000202",
      type: "series",
      name: "Orbit Station",
      season: 1,
      episode: 1,
      quality: "1080p",
      file: "/tmp/orbit.mkv",
      received: 1000,
      total: 1000,
      state: "done",
      addedAt: 2,
    };

    let modelRef: ReturnType<typeof useDownloadsModel> | null = null;
    function Probe() {
      const m = useDownloadsModel();
      modelRef = m;
      return (
        <DownloadsSelectionBar
          selectBar={m.selectBar}
          shownIds={m.shownIds}
          setSelected={m.setSelected}
          className="bar"
          countClass="cnt"
          selectAllLabels={["Select all", "Deselect all"]}
          renderSelectAll={(label, onClick, disabled) => (
            <button type="button" disabled={disabled} onClick={onClick}>{label}</button>
          )}
          renderDelete={(ids, disabled) => (
            <button type="button" data-testid="bulk-del" data-ids={ids.join(",")} disabled={disabled}>Delete</button>
          )}
        />
      );
    }

    const view = await renderWithQuery(<Probe />, {
      router: true,
      seed: [
        [["downloads"], [movieDl, seriesDl]],
        [["downloads", "storage"], { dir: "/tmp", free: 5000, custom: false }],
      ],
    });
    await act(async () => {
      modelRef!.setSelected(new Set(["tt0000201", "tt0000202:1:1"]));
    });
    expect(view.container.querySelector(".cnt")?.textContent).toBe("2 selected");

    // Switch filter to "movie": hidden series item must be pruned from selection!
    await act(async () => {
      modelRef!.update({ filter: "movie" });
    });
    expect([...(modelRef!.selected ?? [])]).toEqual(["tt0000201"]);
    expect(view.container.querySelector(".cnt")?.textContent).toBe("1 selected");
    expect(view.container.querySelector("[data-testid=bulk-del]")?.getAttribute("data-ids")).toBe("tt0000201");
  });

  test("UI-44: TV Segmented & EpisodeRatingsViews make radios tabIndex=0, preserve view on arrow move, and let boundary arrows fall through", async () => {
    const ep = (season: number, episode: number, rating: string): Video => ({
      id: `tt0000000:${season}:${episode}`,
      title: `Episode ${episode}`,
      season,
      episode,
      rating,
    });
    const grid = ratingGrid([ep(1, 1, "7.5"), ep(1, 2, "8.2"), ep(1, 3, "9.0")], () => true);
    const { container } = await render(<EpisodeRatingsViews grid={grid} onOpen={() => {}} tv />);
    const radios = [...container.querySelectorAll<HTMLButtonElement>('[aria-label="Chart"] [role="radio"]')];
    expect(radios.length).toBe(4);
    expect(radios.every((r) => r.tabIndex === 0)).toBe(true);

    // At first radio (Grid), ArrowLeft falls through without preventDefault().
    await act(async () => radios[0].focus());
    const leftEdge = await press("ArrowLeft", radios[0]);
    expect(leftEdge.defaultPrevented).toBe(false);

    // ArrowRight moves focus to Wrapped WITHOUT auto-switching view (axis switcher stays mounted!).
    const rightMove = await press("ArrowRight", radios[0]);
    expect(rightMove.defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(radios[1]);
    expect(radios[0].getAttribute("aria-checked")).toBe("true");
    expect(container.querySelector(".ratings-axis")).not.toBeNull();

    // At last radio (Episode List), ArrowRight falls through without preventDefault().
    await act(async () => radios[3].focus());
    const rightEdge = await press("ArrowRight", radios[3]);
    expect(rightEdge.defaultPrevented).toBe(false);

    // Standalone Segmented with tv={false} keeps roving tabindex.
    const deskSeg = await render(
      <Segmented label="Mode" value="a" onChange={() => {}} options={[{ id: "a", label: "A" }, { id: "b", label: "B" }]} tv={false} />,
    );
    const deskRadios = [...deskSeg.container.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
    expect(deskRadios.map((r) => r.tabIndex)).toEqual([0, -1]);
  });

  test("UI-45.1: NavBar sets onSearch=false on pushed pages above Search and icon click / Enter returns to Search", async () => {
    setSearchText("orbit");
    const Where = () => <output data-testid="nav-where">{JSON.stringify(useRouter().current)}</output>;
    const rootEntry = { key: 1, route: { name: "search" as const } };
    const pushedEntry = { key: 2, route: { name: "detail" as const, type: "movie" as const, id: "tt0000101" } };

    const view = await renderWithQuery(
      <RouterProvider initial={[rootEntry.route, pushedEntry.route]}>
        <NavBar
          root={rootEntry}
          pages={[rootEntry, pushedEntry]}
          homeView={{ kind: "all" }}
          onHomeView={() => {}}
          z={10}
        />
        <Where />
      </RouterProvider>,
      { account: "signed-out", seed: [[keys.settings, { colorScheme: "dark" }]] },
    );

    const searchWrap = view.container.querySelector<HTMLElement>(".dk-nav-search")!;
    expect(searchWrap.hasAttribute("data-open")).toBe(true);
    expect(JSON.parse(view.container.querySelector("[data-testid=nav-where]")!.textContent!)).toMatchObject({ name: "detail" });

    // Clicking the search icon button while pushed over Search navigates back to Search.
    await click(searchWrap.querySelector(".dk-nav-search-btn"));
    expect(JSON.parse(view.container.querySelector("[data-testid=nav-where]")!.textContent!)).toMatchObject({ name: "search" });
    await view.unmount();

    // Pressing Enter inside the open search input while off Search also navigates to Search.
    setSearchText("orbit");
    const view2 = await renderWithQuery(
      <RouterProvider initial={[{ name: "home" }]}>
        <NavBar
          root={{ key: 1, route: { name: "home" } }}
          pages={[{ key: 1, route: { name: "home" } }]}
          homeView={{ kind: "all" }}
          onHomeView={() => {}}
          z={10}
        />
        <Where />
      </RouterProvider>,
      { account: "signed-out", seed: [[keys.settings, { colorScheme: "dark" }]] },
    );
    const input = view2.container.querySelector<HTMLInputElement>(".dk-nav-search input")!;
    await press("Enter", input);
    expect(JSON.parse(view2.container.querySelector("[data-testid=nav-where]")!.textContent!)).toMatchObject({ name: "search" });
  });

  test("UI-45.2: DeskAnimeBrowse strips undefined filter keys and falls back from empty genre to Browse Anime", async () => {
    const view = await renderWithQuery(
      <DeskAnimeBrowse from={{ genre: undefined, sort: undefined, tag: undefined }} onBack={() => {}} chrome="nav" />,
      { router: true },
    );
    const sortChip = byText(view.container, "button.dk-chip", "Popularity");
    expect(sortChip.getAttribute("aria-pressed")).toBeNull();
    expect(byText(view.container, "button.dk-chip", "All Genres")).toBeTruthy();
    expect(view.container.querySelector("h1")?.textContent).toBe("Browse Anime");
    await view.unmount();

    const emptyGenre = await renderWithQuery(
      <DeskAnimeBrowse title="" from={{ genre: "" }} onBack={() => {}} chrome="nav" />,
      { router: true },
    );
    expect(emptyGenre.container.querySelector("h1")?.textContent).toBe("Browse Anime");
  });

  test("UI-45.4: CommandPalette closes PickForMeDialog and PickForMeDialog ignores shortcuts under Settings or top modal layers", async () => {
    const saved: LibraryItem[] = [
      { id: "tt0000101", type: "movie", name: "Harbour Lights", addedAt: 400 },
      { id: "tt0000102", type: "movie", name: "Glass Meridian", addedAt: 300 },
    ];
    const view = await renderWithQuery(
      <RouterProvider initial={[{ name: "calendar" }]}>
        <DeskApp Screen={() => <div />} Settings={() => null} />
      </RouterProvider>,
      {
        account: "signed-out",
        seed: [
          [keys.library, saved],
          [keys.history, []],
          [keys.continue, []],
          [["downloads"], []],
          [keys.settings, { colorScheme: "dark" }],
        ],
      },
    );

    // Opening CommandPalette via shortcut closes an open PickForMeDialog.
    await act(async () => openPickForMe());
    expect(isPickForMeOpen()).toBe(true);
    await act(async () => void window.dispatchEvent(modEvent("p")));
    expect(isPickForMeOpen()).toBe(false);
    await view.unmount();

    // Executing a command in CommandPalette also closes PickForMeDialog.
    await act(async () => openPickForMe());
    const pal = await renderWithQuery(
      <RouterProvider initial={[{ name: "home" }]}>
        <CommandPalette open onClose={() => {}} onHomeView={() => {}} onSearch={() => {}} onShortcuts={() => {}} />
      </RouterProvider>,
      {
        seed: [
          [keys.library, saved],
          [keys.history, []],
          [keys.continue, []],
          [keys.settings, { colorScheme: "dark" }],
        ],
      },
    );
    await press("Enter", document.querySelector(".dk-cmd-panel input")!);
    expect(isPickForMeOpen()).toBe(false);
    await pal.unmount();

    // PickForMeDialog ignores R while a higher [data-layer] is portalled on top or Settings is open.
    await act(async () => openPickForMe());
    await renderWithQuery(<PickForMeDialog />, {
      router: true,
      seed: [
        [keys.library, saved],
        [keys.history, []],
      ],
    });
    await waitFor(() => document.querySelector(".dk-pick-dlg"));
    const topLayer = document.createElement("div");
    topLayer.setAttribute("data-layer", "");
    document.body.append(topLayer);
    try {
      const before = document.querySelector(".dk-pick-dlg")?.textContent ?? "";
      const evLayer = await press("r", window);
      expect(evLayer.defaultPrevented).toBe(false);
      expect(document.querySelector(".dk-pick-dlg")?.textContent ?? "").toBe(before);
    } finally {
      topLayer.remove();
    }

    await act(async () => openSettings("general"));
    const evSettings = await press("r", window);
    expect(evSettings.defaultPrevented).toBe(false);
  });

  test("UI-45.5: DeskSearch and classic Search show loading skeletons while anime search is pending", async () => {
    setPrefs({ animeEnabled: true }, { quiet: true });
    const animeGate = deferred<unknown>();
    const restoreInvoke = stubTauriInvoke(async (cmd) => {
      if (cmd === "smart_search_v2") {
        return {
          query: "lantern",
          intent: { kind: "lowConfidence" },
          confidence: 0.4,
          shouldFetchLiveText: true,
          mode: "text",
          correctedTitle: null,
          signals: [],
          relaxations: [],
          disambiguationQuery: null,
          disambiguationLabel: null,
          hits: [],
          neighbors: [],
          elapsedMs: 1,
        };
      }
      if (cmd === "hydrate_smart_hits") return [];
      if (cmd === "smart_search") return { hits: [], mode: "exact", correctedTitle: null, signals: [], elapsedMs: 1 };
      if (cmd === "search_anime" || cmd === "anime_search") return animeGate.promise;
      return [];
    });
    const origSearchAnime = api.searchAnime;
    const origSearchCatalog = api.searchCatalog;
    const origSearchPeople = api.searchPeople;
    const origSmartSearch = api.smartSearch;
    try {
      api.searchAnime = () => animeGate.promise as never;
      api.searchCatalog = async () => [];
      api.searchPeople = async () => [];
      api.smartSearch = async () => ({
        query: "lantern",
        parsed: { raw: "lantern", keywords: ["lantern"], genres: [], excludeGenres: [], moodTags: [], mediaType: null, yearRange: null, runtimeMaxMin: null, ratingMin: null, language: null, sort: null, signals: [] },
        hits: [],
        people: [],
        relaxations: [],
        phase: "complete",
        mode: "exact",
        totalMs: 1,
      }) as never;

      setSearchText("lantern");
      const desk = await renderWithQuery(<DeskSearch active chrome="tabs" />, {
        router: true,
        account: "signed-out",
        seed: [
          [keys.settings, { colorScheme: "dark" }],
          [keys.addons, []],
        ],
      });
      await waitFor(() => desk.container.querySelector(".dk-poster.dk-skeleton") !== null);
      expect(desk.container.querySelector(".dk-poster.dk-skeleton")).not.toBeNull();
      await desk.unmount();

      const classic = await renderWithQuery(<Search />, {
        router: true,
        account: "signed-out",
        seed: [
          [keys.settings, { colorScheme: "dark" }],
          [keys.addons, []],
        ],
      });
      await waitFor(() => classic.container.textContent?.includes("Anime"));
      expect(classic.container.textContent).toContain("Anime");
      expect(classic.container.textContent).not.toContain("Nothing matched");
    } finally {
      restoreInvoke();
      api.searchAnime = origSearchAnime;
      api.searchCatalog = origSearchCatalog;
      api.searchPeople = origSearchPeople;
      api.smartSearch = origSmartSearch;
    }
  });

  test("UI-45.6: PhoneApp clears notifications and categories stores when entering player and on unmount", async () => {
    const restoreWindow = stubTauriWindow();
    const w = window as unknown as { __TAURI_INTERNALS__?: { invoke: (cmd: string) => unknown } };
    const origInv = w.__TAURI_INTERNALS__!.invoke;
    w.__TAURI_INTERNALS__!.invoke = async (cmd: string) => {
      if (cmd === "get_streams" || cmd === "streams" || cmd === "fetch_streams") return { streams: [], hidden: 0, asked: [], failed: [] };
      if (cmd === "meta" || cmd === "meta_display") return { id: "tt0000101", type: "movie", name: "Harbour Lights", videos: [] };
      return origInv(cmd);
    };
    try {
      let navApi: ReturnType<typeof useNavigation> | null = null;
      function PhoneProbe({ route }: { route: Route }) {
        navApi = useNavigation();
        return <div data-testid={`ph-${route.name}`} />;
      }
      notifications.set(true);
      categories.set("all");
      const view = await renderWithQuery(
        <RouterProvider initial={[{ name: "calendar" }]}>
          <PhoneApp Screen={PhoneProbe} />
        </RouterProvider>,
        {
          account: "signed-out",
          seed: [
            [keys.settings, { colorScheme: "dark" }],
            [keys.library, []],
            [keys.history, []],
            [keys.continue, []],
            [["downloads"], []],
          ],
        },
      );
      expect(notifications.get()).toBe(true);
      expect(categories.get()).toBe("all");

      // Navigate to player -> both stores reset immediately.
      await act(async () => {
        navApi!.navigate({ name: "player", type: "movie", metaId: "tt0000101", videoId: "tt0000101" });
      });
      expect(notifications.get()).toBe(false);
      expect(categories.get()).toBeNull();

      // Open again, then unmount PhoneApp -> both stores reset.
      await act(async () => {
        notifications.set(true);
        categories.set("movie");
      });
      await view.unmount();
      expect(notifications.get()).toBe(false);
      expect(categories.get()).toBeNull();
    } finally {
      restoreWindow();
    }
  });

  test("UI-45.7: CardMenuHost clears targetStore on unmount and AnimeCard ignores stale aniZip resolutions", async () => {
    // 1. CardMenuHost clears targetStore on unmount so a remount doesn't resurrect a stale menu.
    const host1 = await renderWithQuery(<CardMenuHost />, { router: true });
    await act(async () => {
      openCardMenu({ id: "tt0000101", type: "movie", name: "Harbour Lights" }, { x: 40, y: 40 });
    });
    await waitFor(() => document.querySelector("[role=menu]") !== null);
    await host1.unmount();

    const host2 = await renderWithQuery(<CardMenuHost />, { router: true });
    await tick(10);
    expect(document.querySelector("[role=menu]")).toBeNull();
    await host2.unmount();

    // 2. AnimeCard ignores stale aniZipQuery resolution after unmount.
    const zipGate = deferred<{ mappings: { anilist_id: number }; episodes: Record<string, never> }>();
    const item = animeEntry(901001, "Starlight Harbour");
    const qc = makeQueryClient();
    qc.setQueryDefaults(aniZipQuery(item.id).queryKey, { queryFn: () => zipGate.promise });
    const CardProbe = () => <button type="button" {...useAnimeHandlers()(item)}>Card</button>;
    const cardView = await renderWithQuery(
      <>
        <CardProbe />
        <CardMenuHost />
      </>,
      { qc, router: true },
    );
    await act(async () => {
      cardView.container.querySelector("button")!.dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 20, clientY: 20 }),
      );
    });
    // Unmount CardProbe while CardMenuHost stays mounted.
    await cardView.rerender(<CardMenuHost />);
    zipGate.resolve({ mappings: { anilist_id: item.id }, episodes: {} });
    await flushMicrotasks();
    await tick(10);
    expect(document.querySelector("[role=menu]")).toBeNull();
  });

  test("UI-45.8: ImportPlaylistDialog cancels in-flight searchMovies loop on close and on unmount", async () => {
    const firstGate = deferred<MetaPreview[]>();
    const secondGate = deferred<MetaPreview[]>();
    const searchedTitles: string[] = [];
    const origList = api.letterboxdList;
    const origSearch = api.searchMovies;
    try {
      api.letterboxdList = async () => ({
        name: "Autumn Picks",
        truncated: false,
        films: [
          { name: "Film One", year: 2020, uri: "https://boxd.example.com/1" },
          { name: "Film Two", year: 2021, uri: "https://boxd.example.com/2" },
          { name: "Film Three", year: 2022, uri: "https://boxd.example.com/3" },
          { name: "Film Four", year: 2023, uri: "https://boxd.example.com/4" },
        ],
      });
      api.searchMovies = async (query: string) => {
        searchedTitles.push(query);
        if (searchedTitles.length === 1) return firstGate.promise;
        if (searchedTitles.length === 2) return secondGate.promise;
        return [];
      };

      const view = await render(<ImportPlaylistDialog open onClose={() => {}} onCreated={() => {}} />);
      await waitFor(() => document.querySelector("input"));
      await typeInput(document.querySelector<HTMLInputElement>("input")!, "https://letterboxd.com/user/list/autumn/");
      await click(byText(document.body, "button", "Import"));
      await waitFor(() => searchedTitles.length === 2);

      // Close dialog via open={false} -> remaining films 3 & 4 must NOT be searched once 1 & 2 resolve.
      await view.rerender(<ImportPlaylistDialog open={false} onClose={() => {}} onCreated={() => {}} />);
      firstGate.resolve([]);
      secondGate.resolve([]);
      await flushMicrotasks();
      await tick(10);
      expect(searchedTitles).toEqual(["Film One", "Film Two"]);
    } finally {
      api.letterboxdList = origList;
      api.searchMovies = origSearch;
    }
  });

  test("UI-45.9: OpenFilesHost ignores unmodified rebound openFile key inside input, textarea, and contentEditable", async () => {
    bind("openFile", 0, "o");
    const OpenProbe = () => <output data-testid="of-open">{String(useOpenFilesOpen())}</output>;
    const view = await renderWithQuery(
      <RouterProvider initial={[{ name: "home" }]}>
        <OpenFilesHost enabled />
        <input data-testid="of-in" type="text" />
        <textarea data-testid="of-ta" />
        <div data-testid="of-ce" contentEditable suppressContentEditableWarning />
        <OpenProbe />
      </RouterProvider>,
    );

    const isOpen = () => view.container.querySelector("[data-testid=of-open]")?.textContent === "true";
    for (const sel of ["[data-testid=of-in]", "[data-testid=of-ta]", "[data-testid=of-ce]"]) {
      const el = view.container.querySelector<HTMLElement>(sel)!;
      await act(async () => el.focus());
      const ev = await press("o", el);
      expect(ev.defaultPrevented).toBe(false);
      expect(isOpen()).toBe(false);
    }

    // Outside editable fields, unmodified "o" triggers OpenFilesHost.
    const outside = await press("o", document.body);
    expect(outside.defaultPrevented).toBe(true);
    expect(isOpen()).toBe(true);
  });

  test("UI-45.10: AnimeBrowse preserves passed title prop when global router navigates to a detail route", async () => {
    let navApi: ReturnType<typeof useNavigation> | null = null;
    function NavGrab() {
      navApi = useNavigation();
      return null;
    }
    const view = await renderWithQuery(
      <RouterProvider initial={[{ name: "anime-browse", title: "Trending Now", sort: "TRENDING_DESC" }]}>
        <AnimeBrowse title="Trending Now" sort="TRENDING_DESC" />
        <NavGrab />
      </RouterProvider>,
    );
    expect(view.container.querySelector("h1")?.textContent).toBe("Trending Now");

    await act(async () => {
      navApi!.navigate({ name: "detail", type: "series", id: "tt0000101" });
    });
    expect(view.container.querySelector("h1")?.textContent).toBe("Trending Now");
  });
});
