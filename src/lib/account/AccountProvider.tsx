import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api } from "../api";
import { listOf, storedJson } from "../parse";
import { warnFailed } from "../errors";
import { readProfile, type Authenticator } from "./backend";
import { backend, type AccountUser, type Profile, type ProfileInput } from ".";
import { forgetPlaylists, importLocalPlaylists } from "../library/playlists";
import { forgetPlayQueue } from "../playback/playQueue";
import { isPlaybackActive, onPlaybackIdle } from "../playback/activePlayback";
import { forgetRecentSearches } from "../catalog/recentSearches";
import { friends } from "../friends";
import { forgetListEntries } from "../lists/listSync";
import { pendingKey as malPendingKey } from "../lists/malSignIn";
import { clearQueue as clearListQueue } from "../lists/queue";
import { LIST_SERVICES, removeLink as removeListLink } from "../lists/services";
import { removeSimklLink, simklLinkChanged } from "../simkl/linking";
import { forgetSimklSeen } from "../simkl/pull";
import { clearSimklQueue } from "../simkl/queue";
import { removeTraktLink, traktLinkChanged } from "../trakt/linking";
import { forgetTraktRatings, forgetTraktSeen } from "../trakt/pull";
import { clearTraktQueue } from "../trakt/queue";
import { clearTries } from "./pinTries";
import { forgetSettings, keepDeviceSettings, markDeviceSettings, restoreDeviceSettings, restoreSettings, startProfile } from "./settingsSync";
import { clearAccountQueries, refreshLocalViews, sync } from "./sync";
import { deviceLabel, waitForApproval, type TvSignInRequest, type TvWaitResult } from "./tvSignIn";
import { isTvDevice, os } from "../platform/device";
import { formFactor } from "../platform/formFactor";
import type { ProfileLock } from "./profileLock";
import { hasPin, heldBack } from "./profileRules";
import { guardEnter, guardLockChange, guardManage, type GuardContext } from "./profileGuard";
import { endUnlocks, setActiveLock } from "./unlock";
import { accountSecurity, forgetSignedInByDevice, markSignedInByDevice, secondStepFor, tidyCode, type AccountSecurity } from "./twoStep";

export type AccountStatus = "loading" | "signed-out" | "guest" | "onboarding" | "profiles" | "ready";

export interface Account {
  enabled: boolean; status: AccountStatus; user: AccountUser | null; profiles: Profile[]; profile: Profile | null;
  lastProfileId: string | null; canCancelSignIn: boolean; passkeysSupported: boolean; passkeyPrompt: boolean;
  profilesView: "pick" | "manage"; signOutBlocked: number | null; twoStep: Authenticator[] | null; security: AccountSecurity | null;
  sendCode(email: string, captchaToken?: string): Promise<void>;
  verifyCode(email: string, code: string): Promise<void>;
  signInWithPasskey(captchaToken?: string): Promise<void>;
  addPasskey(): Promise<void>; skipPasskeySetup(): Promise<void>;
  tvSignIn: {
    start(): Promise<TvSignInRequest>;
    wait(request: TvSignInRequest, signal: AbortSignal): Promise<TvWaitResult>;
    look(code: string): Promise<string>; answer(code: string, approve: boolean): Promise<void>;
  };
  resume(): Promise<void>; continueAsGuest(): void; showSignIn(): void; cancelSignIn(): void;
  chooseProfile(profile: Profile): Promise<void>; switchProfile(view?: "pick" | "manage"): void;
  createProfile(input: ProfileInput): Promise<Profile>; createFirstProfile(input: ProfileInput): Promise<void>;
  updateProfile(id: string, patch: Partial<ProfileInput>): Promise<void>; deleteProfile(id: string): Promise<void>;
  setProfileLock(id: string, patch: Partial<ProfileLock>): Promise<void>; guardContext(): GuardContext;
  signOut(opts?: { discard?: boolean }): Promise<void>; cancelSignOut(): void; deleteAccount(): Promise<void>;
  verifyTwoStep(id: string, code: string): Promise<void>; cancelTwoStep(): Promise<void>;
}

const sameUser = (a: AccountUser | null, b: AccountUser) => !!a && a.id === b.id && a.email === b.email && a.newEmail === b.newEmail;
const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));
const thisDevice = () => deviceLabel(os, formFactor().form, isTvDevice);
const [SIGN_OUT_PUSH_MS, GUEST_KEY, LAST_PROFILE_KEY] = [8000, "polar.guest", "polar.lastProfile"];
const profilesKey = (userId: string) => `polar.profiles.${userId}`;
const cachedProfiles = (userId: string): Profile[] => listOf(storedJson(localStorage, profilesKey(userId)), readProfile);

export const AccountContext = createContext<Account | null>(null);

function useOnVisible(active: boolean, onVisible: () => void) {
  const ref = useRef(onVisible);
  ref.current = onVisible;
  useEffect(() => {
    if (!active) return;
    const handle = () => document.visibilityState === "visible" && ref.current();
    document.addEventListener("visibilitychange", handle);
    return () => document.removeEventListener("visibilitychange", handle);
  }, [active]);
}

export function AccountProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<AccountStatus>(backend ? "loading" : "guest");
  const [user, setUser] = useState<AccountUser | null>(null);
  const [profiles, setProfilesState] = useState<Profile[]>([]);
  const [profile, setProfile] = useState<Profile | null>(null);
  const [lastProfileId, setLastProfileId] = useState<string | null>(() => localStorage.getItem(LAST_PROFILE_KEY));
  const [canCancelSignIn, setCanCancel] = useState(false);
  const [profilesView, setProfilesView] = useState<"pick" | "manage">("pick");
  const [signOutBlocked, setSignOutBlocked] = useState<number | null>(null);
  const [twoStep, setTwoStep] = useState<Authenticator[] | null>(null);
  const [passkeyPromptUser, setPasskeyPromptUser] = useState<AccountUser | null>(null);
  const [twoStepOnLaunch, statusRef, profileRef, leavingRef, siblings, listedAt] = [useRef(false), useRef(status), useRef(profile), useRef(false), useRef<string[]>([]), useRef(0)];
  const userIdRef = useRef<string | null>(null);
  const enterGen = useRef(0);
  const pendingGateRef = useRef<{ kind: "signed-out" } | { kind: "profile-lost"; userId: string; list: Profile[] } | null>(null);
  statusRef.current = status;
  profileRef.current = profile;
  userIdRef.current = user?.id ?? null;
  const lastProfilesJson = useRef<{ key: string; json: string } | null>(null);

  const restoreLocalSpace = useCallback(async () => {
    const gen = enterGen.current;
    const isActive = () => enterGen.current === gen;
    await api.activateSpace(null);
    if (!isActive()) return;
    await restoreDeviceSettings(isActive).catch(warnFailed("Restoring this device's settings"));
    if (!isActive()) return;
    refreshLocalViews();
  }, []);

  const mergeUser = useCallback((u: AccountUser) => setUser((cur) => (cur && cur.id === u.id && !sameUser(cur, u) ? u : cur)), []);
  const resetSyncAndState = useCallback(() => {
    enterGen.current++;
    pendingGateRef.current = null;
    userIdRef.current = null;
    forgetSignedInByDevice();
    sync.stop();
    sync.setProfiles([]);
    clearAccountQueries();
    setUser(null);
    profileRef.current = null;
    setProfile(null);
    setActiveLock(null);
    endUnlocks();
  }, []);

  const setProfiles = useCallback((userId: string, list: Profile[], opts?: { background?: boolean }) => {
    // A background refresh returning `[]` while `"ready"` is a classic transient auth/RLS
    // failure (never an account's only profile disappearing): never wipe local profile cache
    // or kick the user out to onboarding.
    if (opts?.background && list.length === 0 && statusRef.current === "ready") return;

    const cur = profileRef.current;
    const next = cur ? list.find((p) => p.id === cur.id) : undefined;
    if (opts?.background && cur && !next && isPlaybackActive()) {
      // Defer profile-loss gate transitions while watching so `<RouterProvider><Player>` stays mounted.
      sync.pause();
      pendingGateRef.current = { kind: "profile-lost", userId, list };
      return;
    }

    setProfilesState(list);
    const ids = list.map((p) => p.id);
    siblings.current = ids;
    sync.setProfiles(ids);
    const key = profilesKey(userId);
    const json = JSON.stringify(list);
    if (lastProfilesJson.current?.key !== key || lastProfilesJson.current.json !== json) {
      lastProfilesJson.current = { key, json };
      localStorage.setItem(key, json);
    }
    if (cur) {
      if (next) {
        if (pendingGateRef.current?.kind === "profile-lost") pendingGateRef.current = null;
        profileRef.current = next;
        setProfile(next);
      } else {
        enterGen.current++;
        sync.stop();
        setActiveLock(null);
        endUnlocks();
        profileRef.current = null;
        setProfile(null);
        if (localStorage.getItem(LAST_PROFILE_KEY) === cur.id) {
          localStorage.removeItem(LAST_PROFILE_KEY);
          setLastProfileId(null);
        }
        setProfilesView("pick");
        setStatus(list.length ? "profiles" : "onboarding");
      }
    }
  }, []);

  const enter = useCallback(async (p: Profile) => {
    const gen = ++enterGen.current;
    const isActive = () => enterGen.current === gen && !leavingRef.current;
    pendingGateRef.current = null;
    await Promise.race([sync.flush(), delay(3000)]);
    if (!isActive()) return;
    sync.pause();
    await api.activateSpace(p.id);
    if (!isActive()) return;
    const before = (await keepDeviceSettings(p.id, isActive).catch(warnFailed("Keeping this device's settings"))) ?? null;
    if (!isActive()) return;
    await startProfile(p.id, before, siblings.current, isActive).catch(warnFailed("Starting the profile with this device's add-ons and keys"));
    if (!isActive()) return;
    await Promise.race([restoreSettings(p.id, before, isActive).catch(warnFailed("Restoring the profile's settings")), delay(1500)]);
    if (!isActive()) return;
    localStorage.setItem(LAST_PROFILE_KEY, p.id);
    setLastProfileId(p.id);
    setActiveLock(p.lock);
    endUnlocks();
    profileRef.current = p;
    setProfile(p);
    refreshLocalViews();
    setStatus("ready");
    void sync.start(p.id);
  }, []);

  const afterSignIn = useCallback(
    async (u: AccountUser, { launch }: { launch: boolean }) => {
      if (!backend) return;
      userIdRef.current = u.id;
      setUser(u);
      localStorage.removeItem(GUEST_KEY);
      setCanCancel(false);
      let list: Profile[];
      try { list = await backend.profiles.list(); } catch (e) {
        list = cachedProfiles(u.id);
        if (!list.length) throw e;
      }
      if (leavingRef.current || userIdRef.current !== u.id) return;
      setProfiles(u.id, list);
      if (!list.length) return setStatus("onboarding");
      if (list.length === 1 && !hasPin(list[0])) return enter(list[0]);
      const last = list.find((p) => p.id === localStorage.getItem(LAST_PROFILE_KEY));
      if (!launch && last && !hasPin(last)) return enter(last);
      setProfilesView("pick");
      setStatus("profiles");
    },
    [enter, setProfiles],
  );

  const maybeOfferPasskey = useCallback(
    async (b: NonNullable<typeof backend>, u: AccountUser) => {
      if (!isTvDevice && b.passkeys.supported() && (await b.passkeys.list().catch(() => null))?.length === 0) return setPasskeyPromptUser(u);
      await afterSignIn(u, { launch: false });
    },
    [afterSignIn],
  );

  useEffect(() => {
    if (!backend) return void api.activateSpace(null).then(refreshLocalViews);
    let cancelled = false;
    (async () => {
      const u = await backend.auth.current().catch(() => null);
      if (cancelled) return;
      let second: Authenticator[] | null = null;
      let secondFailed = false;
      if (u) {
        try { second = await secondStepFor(backend, u); }
        catch (e) { warnFailed("Checking two-step sign-in")(e); secondFailed = true; }
      }
      if (cancelled) return;
      if (u && !second && !secondFailed) return void (await afterSignIn(u, { launch: true }).catch(() => setStatus("signed-out")));
      await api.activateSpace(null);
      markDeviceSettings();
      if (cancelled) return;
      if (second) { twoStepOnLaunch.current = true; setTwoStep(second); setStatus("signed-out"); }
      else if (secondFailed) setStatus("signed-out");
      else setStatus(localStorage.getItem(GUEST_KEY) ? "guest" : "signed-out");
    })();
    return () => { cancelled = true; };
  }, [afterSignIn]);

  useEffect(() => setActiveLock(profile?.lock), [profile]);
  useEffect(() => { if (status === "ready") listedAt.current = Date.now(); }, [status, user]);

  useOnVisible(!!backend && status === "ready" && !!user, () => {
    if (!user || Date.now() - listedAt.current < 60_000) return;
    listedAt.current = Date.now();
    void (async () => {
      try {
        const current = await backend?.auth.current();
        if (!current || current.id !== user.id || leavingRef.current || userIdRef.current !== user.id) return;
        const list = await backend!.profiles.list();
        if (leavingRef.current || userIdRef.current !== user.id) return;
        setProfiles(user.id, list, { background: true });
      } catch {
        /* ignore transient visibility-refresh failures */
      }
    })();
  });

  useEffect(() => {
    if (!backend) return;
    return backend.auth.onChange((u) => {
      if (u) {
        mergeUser(u);
        if (pendingGateRef.current?.kind === "signed-out") {
          pendingGateRef.current = null;
          if (statusRef.current === "ready" && profileRef.current) {
            void sync.start(profileRef.current.id);
          }
        }
        return;
      }
      if (leavingRef.current) return;
      setTwoStep(null);
      setPasskeyPromptUser(null);
      if (!["ready", "profiles", "onboarding"].includes(statusRef.current)) return;
      if (statusRef.current === "ready" && isPlaybackActive()) {
        // Never unmount `<RouterProvider><Player>` mid-movie on a background session drop;
        // pause cloud sync and defer sign-out until playback exits (unless session recovers).
        sync.pause();
        pendingGateRef.current = { kind: "signed-out" };
        return;
      }
      resetSyncAndState();
      void restoreLocalSpace();
      setStatus("signed-out");
    });
  }, [mergeUser, resetSyncAndState, restoreLocalSpace]);

  useEffect(() => {
    return onPlaybackIdle(() => {
      const pending = pendingGateRef.current;
      if (!pending || leavingRef.current) return;
      pendingGateRef.current = null;
      if (pending.kind === "signed-out") {
        if (!["ready", "profiles", "onboarding"].includes(statusRef.current)) return;
        resetSyncAndState();
        void restoreLocalSpace();
        setStatus("signed-out");
      } else if (pending.kind === "profile-lost" && statusRef.current === "ready") {
        setProfiles(pending.userId, pending.list, { background: true });
      }
    });
  }, [resetSyncAndState, restoreLocalSpace, setProfiles]);

  const security = useMemo(() => backend && accountSecurity(backend, mergeUser), [mergeUser]);
  useOnVisible(!!user?.newEmail && !!security, () => void security?.refreshUser().catch(() => {}));

  const value = useMemo<Account>(() => {
    const need = () => { if (!backend) throw new Error("Accounts aren't configured."); return backend; };
    const requireUser = () => { if (!user) throw new Error("Not signed in."); return user; };
    const forgetProfile = async (id: string) => {
      forgetSettings(id);
      forgetPlaylists(id);
      forgetPlayQueue(id);
      forgetRecentSearches(id);
      clearTries(id);
      clearTraktQueue(id);
      forgetTraktSeen(id);
      forgetTraktRatings(id);
      clearSimklQueue(id);
      forgetSimklSeen(id);
      for (const s of LIST_SERVICES) {
        clearListQueue(s, id);
        forgetListEntries(s, id);
      }
      try { localStorage.removeItem(malPendingKey(id)); } catch { /* ignore */ }
      await Promise.allSettled([
        removeTraktLink(id),
        removeSimklLink(id),
        ...LIST_SERVICES.map((s) => removeListLink(s, id)),
      ]);
      traktLinkChanged();
      simklLinkChanged();
    };
    const patchProfile = (u: AccountUser, id: string, updated: Profile) => {
      setProfiles(u.id, profiles.map((p) => (p.id === id ? updated : p)));
      if (profile?.id === id) setProfile(updated);
    };
    const setProfileLock = async (id: string, patch: Partial<ProfileLock>) =>
      patchProfile(requireUser(), id, await need().profiles.setLock(id, patch));
    const guardContext = (): GuardContext => ({
      actor: profile, profiles, setLock: setProfileLock,
      reauth: backend && user ? { email: user.email, start: (t) => backend!.reauth.start(t), verify: (c) => backend!.reauth.verify(c) } : null,
    });
    const refused = () => new Error("That needs a PIN first.");
    const mayManage = async () => { if (!(await guardManage(guardContext()))) throw refused(); };
    const showProfiles = (view: "pick" | "manage") => {
      enterGen.current++;
      setProfilesView(view);
      void sync.finish();
      setStatus("profiles");
      const capturedUserId = user?.id;
      if (capturedUserId && backend) {
        backend.profiles.list().then((l) => {
          if (leavingRef.current || userIdRef.current !== capturedUserId) return;
          setProfiles(capturedUserId, l);
        }, () => {});
      }
    };
    const signInFlow = async (run: (b: NonNullable<typeof backend>) => Promise<AccountUser>, offerPasskey: boolean) => {
      const b = need();
      forgetSignedInByDevice();
      const u = await run(b);
      const second = await secondStepFor(b, u);
      if (second) { twoStepOnLaunch.current = false; return setTwoStep(second); }
      await (offerPasskey ? maybeOfferPasskey(b, u) : afterSignIn(u, { launch: false }));
    };
    const finishPasskey = async (register: boolean) => {
      const b = need();
      const u = passkeyPromptUser ?? (await b.auth.current());
      if (register) {
        if (!u) throw new Error("Your sign-in expired. Sign in again.");
        await b.passkeys.register(thisDevice());
      }
      if (u) await afterSignIn(u, { launch: false });
      setPasskeyPromptUser(null);
    };
    const leaveAccount = async (
      action: (b: NonNullable<typeof backend>) => Promise<unknown>,
      clearCancel: boolean,
      beforeAction?: () => Promise<unknown>,
    ) => {
      const b = need();
      leavingRef.current = true;
      enterGen.current++;
      try {
        await beforeAction?.();
        await action(b);
        userIdRef.current = null;
        sync.stop();
        sync.setProfiles([]);
        clearAccountQueries();
        await Promise.race([friends.disconnect(), delay(2000)]);
        if (user) localStorage.removeItem(profilesKey(user.id));
        lastProfilesJson.current = null;
        localStorage.removeItem(LAST_PROFILE_KEY);
        setLastProfileId(null);
        await Promise.all(profiles.map((p) => forgetProfile(p.id)));
        await api.forgetSpace(null);
        await restoreLocalSpace();
        resetSyncAndState();
        setProfilesState([]);
        if (clearCancel) setCanCancel(false);
        statusRef.current = "signed-out";
        setStatus("signed-out");
      } finally {
        leavingRef.current = false;
      }
    };

    return {
      enabled: !!backend, status, user, profiles, profile, lastProfileId,
      canCancelSignIn, passkeysSupported: !!backend && backend.passkeys.supported(), passkeyPrompt: !!passkeyPromptUser,
      profilesView, signOutBlocked, twoStep, security,
      sendCode: (email, captchaToken) => need().auth.sendCode(email.trim().toLowerCase(), captchaToken),
      verifyCode: (email, code) => signInFlow((b) => b.auth.verifyCode(email.trim().toLowerCase(), code.replace(/\s/g, "")), true),
      signInWithPasskey: (captchaToken) => signInFlow((b) => b.passkeys.signIn(captchaToken ? { captchaToken } : undefined), false),
      addPasskey: () => finishPasskey(true),
      skipPasskeySetup: () => finishPasskey(false),
      async verifyTwoStep(id, code) {
        const b = need();
        const u = await b.twoStep.verify(id, tidyCode(code));
        setTwoStep(null);
        await (twoStepOnLaunch.current ? afterSignIn(u, { launch: true }) : maybeOfferPasskey(b, u));
      },
      cancelTwoStep: async () => { setTwoStep(null); await need().auth.signOut().catch(warnFailed("Signing out on the server")); },
      tvSignIn: {
        start: () => need().tvSignIn.start(thisDevice()),
        wait: (request, signal) => {
          const b = need();
          return waitForApproval(request, {
            claim: b.tvSignIn.claim, signal,
            async onApproved(tokenHash) {
              const u = await b.tvSignIn.finish(tokenHash);
              markSignedInByDevice(u.id);
              await afterSignIn(u, { launch: true });
            },
          });
        },
        look: (code) => need().tvSignIn.look(code),
        answer: (code, approve) => need().tvSignIn.answer(code, approve),
      },
      async resume() {
        const b = need();
        const u = await b.auth.current();
        if (!u) throw new Error("Your sign-in expired. Request a new code.");
        const second = await secondStepFor(b, u);
        if (second) {
          twoStepOnLaunch.current = false;
          setPasskeyPromptUser(null);
          setTwoStep(second);
          return;
        }
        await afterSignIn(u, { launch: false });
        setPasskeyPromptUser(null);
      },
      continueAsGuest: () => { enterGen.current++; localStorage.setItem(GUEST_KEY, "1"); sync.useLocal(); void api.activateSpace(null).then(refreshLocalViews); setStatus("guest"); },
      showSignIn: () => { setCanCancel(true); setStatus("signed-out"); },
      cancelSignIn: () => { setCanCancel(false); setStatus("guest"); },
      chooseProfile: async (p) => { if (await guardEnter(p, guardContext())) await enter(p); },
      switchProfile: (view = "pick") =>
        view === "manage" && status === "ready" ? void guardManage(guardContext()).then((ok) => ok && showProfiles(view)) : showProfiles(view),
      setProfileLock, guardContext,
      async createProfile(input) {
        await mayManage();
        const created = await need().profiles.create({ ...input, position: profiles.length });
        setProfiles(requireUser().id, [...profiles, created]);
        return created;
      },
      async createFirstProfile(input) {
        const u = requireUser();
        const first = await need().profiles.create({ ...input, position: 0 });
        await api.importLocalInto(first.id);
        importLocalPlaylists(first.id);
        setProfiles(u.id, [first]);
        await enter(first);
      },
      async updateProfile(id, patch) {
        await mayManage();
        patchProfile(requireUser(), id, await need().profiles.update(id, patch));
      },
      async deleteProfile(id) {
        const u = requireUser();
        if (profiles.length <= 1) throw new Error("An account needs at least one profile.");
        const target = profiles.find((p) => p.id === id);
        if (target && !(await guardLockChange(target, guardContext()))) throw refused();
        const wasActive = profile?.id === id;
        await need().profiles.remove(id);
        if (wasActive) {
          enterGen.current++;
          sync.stop();
          setActiveLock(null);
          endUnlocks();
          profileRef.current = null;
          setProfile(null);
        }
        await api.forgetSpace(id);
        await forgetProfile(id);
        if (localStorage.getItem(LAST_PROFILE_KEY) === id) {
          localStorage.removeItem(LAST_PROFILE_KEY);
          setLastProfileId(null);
        }
        const remaining = profiles.filter((p) => p.id !== id);
        setProfiles(u.id, remaining);
        if (wasActive) {
          setProfilesView("pick");
          setStatus(remaining.length ? "profiles" : "onboarding");
        }
      },
      cancelSignOut: () => setSignOutBlocked(null),
      async signOut(opts) {
        if (heldBack(profile, profiles) && !(await guardManage(guardContext()))) return;
        if (!opts?.discard) {
          const left = await sync.pushEverything(profiles.map((p) => p.id), SIGN_OUT_PUSH_MS);
          if (left > 0) return setSignOutBlocked(left);
        }
        setSignOutBlocked(null);
        await leaveAccount(
          (b) => b.auth.signOut().catch(warnFailed("Signing out on the server")),
          true,
          () => Promise.race([friends.disconnect(), delay(2000)]),
        );
      },
      deleteAccount: () => leaveAccount((b) => b.auth.deleteAccount(), false),
    };
  }, [status, user, profiles, profile, lastProfileId, canCancelSignIn, profilesView, signOutBlocked, twoStep, passkeyPromptUser, security, afterSignIn, maybeOfferPasskey, enter, setProfiles, resetSyncAndState, restoreLocalSpace]);

  return <AccountContext.Provider value={value}>{children}</AccountContext.Provider>;
}

export function useAccount() {
  const ctx = useContext(AccountContext);
  if (!ctx) throw new Error("useAccount outside AccountProvider");
  return ctx;
}

export const useOptionalAccount = () => useContext(AccountContext);
