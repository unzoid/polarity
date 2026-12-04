import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api } from "../api";
import { listOf, storedJson } from "../parse";
import { warnFailed } from "../errors";
import { readProfile } from "./backend";
import { backend, type AccountUser, type Profile, type ProfileInput } from ".";
import { forgetPlaylists, importLocalPlaylists } from "../library/playlists";
import { clearRecentSearches } from "../catalog/recentSearches";
import { forgetSettings, keepDeviceSettings, markDeviceSettings, restoreDeviceSettings, restoreSettings, startProfile } from "./settingsSync";
import { refreshLocalViews, sync } from "./sync";
import { deviceLabel, waitForApproval, type TvSignInRequest, type TvWaitResult } from "./tvSignIn";
import { isTvDevice, os } from "../platform/device";
import { formFactor } from "../platform/formFactor";
import type { ProfileLock } from "./profileLock";
import { hasPin } from "./profileRules";
import { guardEnter, guardLockChange, guardManage, type GuardContext } from "./profileGuard";
import { endUnlocks, setActiveLock, type Reauth } from "./unlock";
import type { Authenticator } from "./backend";
import { accountSecurity, forgetSignedInByDevice, markSignedInByDevice, secondStepFor, tidyCode, type AccountSecurity } from "./twoStep";

/**
 *  - loading:    restoring the session
 *  - signed-out: show the sign-in screen
 *  - guest:      using Polarity without an account (local library only)
 *  - onboarding: new account, naming and picking an icon for the first profile
 *  - profiles:   signed in, "Who's watching?"
 *  - ready:      signed in with a profile; the app is showing
 */
export type AccountStatus = "loading" | "signed-out" | "guest" | "onboarding" | "profiles" | "ready";

export interface Account {
  /** False when no provider is configured: no sign-in UI anywhere. */
  enabled: boolean;
  status: AccountStatus;
  user: AccountUser | null;
  profiles: Profile[];
  profile: Profile | null;
  /** The profile picked last time, highlighted on "Who's watching?". */
  lastProfileId: string | null;
  /** Guest asked to sign in; the sign-in screen can go back to the app. */
  canCancelSignIn: boolean;

  /** Email a sign-in code (new emails get an account automatically). */
  sendCode(email: string, captchaToken?: string): Promise<void>;
  verifyCode(email: string, code: string): Promise<void>;
  /** Whether this runtime supports WebAuthn passkeys. */
  passkeysSupported: boolean;
  /** Sign in directly with a registered passkey. */
  signInWithPasskey(captchaToken?: string): Promise<void>;
  /**
   * True right after signing in (or creating an account) when the account has no passkeys yet and
   * this device supports them: AuthScreen shows the "Setup Passkey" step before entering the app.
   */
  passkeyPrompt: boolean;
  /** Register a passkey from the post-login prompt and finish entering the app. */
  addPasskey(): Promise<void>;
  /** Dismiss the post-login passkey prompt and finish entering the app. */
  skipPasskeySetup(): Promise<void>;
  /**
   * Signing in on a TV from a device that's already signed in (#133): `start` and `wait` on the
   * device signing in (it lands on the profiles once approved), `look` and `answer` on the one
   * approving it.
   */
  tvSignIn: {
    start(): Promise<TvSignInRequest>;
    wait(request: TvSignInRequest, signal: AbortSignal): Promise<TvWaitResult>;
    look(code: string): Promise<string>;
    answer(code: string, approve: boolean): Promise<void>;
  };
  /** Signed in but loading profiles failed: try that part again. */
  resume(): Promise<void>;
  continueAsGuest(): void;
  showSignIn(): void;
  cancelSignIn(): void;
  chooseProfile(profile: Profile): Promise<void>;
  /** Back to the profile screen, picking or straight into managing. */
  switchProfile(view?: "pick" | "manage"): void;
  profilesView: "pick" | "manage";
  createProfile(input: ProfileInput): Promise<Profile>;
  /** Onboarding: create the account's first profile and go straight in. */
  createFirstProfile(input: ProfileInput): Promise<void>;
  updateProfile(id: string, patch: Partial<ProfileInput>): Promise<void>;
  deleteProfile(id: string): Promise<void>;
  /** A profile's PIN or viewing limit (profileLock.ts); the screens ask first (profileGuard.ts `guardLockChange`). */
  setProfileLock(id: string, patch: Partial<ProfileLock>): Promise<void>;
  /** What the PIN prompts need from the account (profileGuard.ts). */
  guardContext(): GuardContext;
  /**
   * Pushes every profile's changes first. When some still haven't reached the account (offline,
   * a server error), nothing is dropped: `signOutBlocked` says how many, and the sign-out dialog
   * asks; `{ discard: true }` signs out anyway.
   */
  signOut(opts?: { discard?: boolean }): Promise<void>;
  /** Changes that would be lost by signing out now; set by a `signOut()` that stopped to ask. */
  signOutBlocked: number | null;
  cancelSignOut(): void;
  deleteAccount(): Promise<void>;
  /**
   * Two-step sign-in: the email code was right, and the account asks for a code from an authenticator
   * app too. The authenticators to pick from; until `verifyTwoStep`, nobody is signed in and nothing syncs.
   */
  twoStep: Authenticator[] | null;
  verifyTwoStep(id: string, code: string): Promise<void>;
  /** Back to the start of signing in; the half-done session is dropped. */
  cancelTwoStep(): Promise<void>;
  /** Settings → Account: changing the email address, two-step sign-in. `null` without a provider. */
  security: AccountSecurity | null;
}

const sameUser = (a: AccountUser | null, b: AccountUser) => !!a && a.id === b.id && a.email === b.email && a.newEmail === b.newEmail;

/** The account `useAccount` reads; tests provide their own. */
export const AccountContext = createContext<Account | null>(null);

/** How long sign-out waits for the pushes before it counts what's left. */
const SIGN_OUT_PUSH_MS = 8000;

const GUEST_KEY = "polar.guest";
const LAST_PROFILE_KEY = "polar.lastProfile";
const profilesKey = (userId: string) => `polar.profiles.${userId}`;

const cachedProfiles = (userId: string): Profile[] => listOf(storedJson(localStorage, profilesKey(userId)), readProfile);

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
  /** The second step was asked on launch: "Who's watching?" follows it, as after any launch. */
  const twoStepOnLaunch = useRef(false);
  const statusRef = useRef(status);
  statusRef.current = status;
  /** The signed-in account's profiles, as last listed: whose add-ons and keys a new profile may start with (#429). */
  const siblings = useRef<string[]>([]);
  const lastProfilesJson = useRef<{ key: string; json: string } | null>(null);

  const setProfiles = useCallback((userId: string, list: Profile[]) => {
    setProfilesState(list);
    // The profile in use as the list now has it: a PIN or limit set on another device applies here too.
    setProfile((cur) => (cur && list.find((p) => p.id === cur.id)) ?? cur);
    const ids = list.map((p) => p.id);
    siblings.current = ids;
    sync.setProfiles(ids);
    const key = profilesKey(userId);
    const json = JSON.stringify(list);
    if (lastProfilesJson.current?.key !== key || lastProfilesJson.current.json !== json) {
      lastProfilesJson.current = { key, json };
      localStorage.setItem(key, json);
    }
  }, []);

  const enter = useCallback(async (p: Profile) => {
    // Best effort: get the previous profile's last changes up first. Whatever doesn't make it
    // goes up in the background with the next profile's sync rounds.
    await Promise.race([sync.flush(), new Promise((r) => setTimeout(r, 3000))]);
    // From here the store becomes the new profile's: a round still running for the old one must see that (plan 002).
    sync.stop();
    await api.activateSpace(p.id);
    const before = await keepDeviceSettings(p.id).catch(warnFailed("Keeping this device's settings"));
    // New to this device: the add-ons and keys Settings → Account → Share add-ons and keys allows it (#80, #429).
    await startProfile(p.id, before ?? null, siblings.current).catch(warnFailed("Starting the profile with this device's add-ons and keys"));
    // This profile's settings as this device last synced them; reinstalling
    // addons can take a moment, so don't hold the app for it.
    await Promise.race([restoreSettings(p.id, before ?? null).catch(warnFailed("Restoring the profile's settings")), new Promise((r) => setTimeout(r, 1500))]);
    localStorage.setItem(LAST_PROFILE_KEY, p.id);
    setLastProfileId(p.id);
    // Its viewing limit applies from the first render; an unlock of the profile before ends.
    setActiveLock(p.lock);
    endUnlocks();
    setProfile(p);
    refreshLocalViews();
    setStatus("ready");
    void sync.start(p.id);
  }, []);

  /** After sign-in: load profiles (creating the first one), then pick one. */
  const afterSignIn = useCallback(
    async (u: AccountUser, { launch }: { launch: boolean }) => {
      if (!backend) return;
      setUser(u);
      localStorage.removeItem(GUEST_KEY);
      setCanCancel(false);
      let list: Profile[];
      try {
        list = await backend.profiles.list();
      } catch (e) {
        // Offline launch: carry on with the last known profiles.
        list = cachedProfiles(u.id);
        if (!list.length) throw e;
      }
      setProfiles(u.id, list);
      // New account: name the first profile and pick its icon.
      if (!list.length) return setStatus("onboarding");
      // A profile with a PIN isn't gone into without it: "Who's watching?" asks.
      if (list.length === 1 && !hasPin(list[0])) return enter(list[0]);
      // Coming back to the app with one remembered profile: still ask, like
      // every streaming app, unless this is a mid-session re-sign-in.
      const last = list.find((p) => p.id === localStorage.getItem(LAST_PROFILE_KEY));
      if (!launch && last && !hasPin(last)) return enter(last);
      setProfilesView("pick");
      setStatus("profiles");
    },
    [enter, setProfiles],
  );

  /**
   * Right after signing in or creating an account on a passkey-capable non-TV device: if the account
   * has no passkeys yet (and the server has passkeys turned on), show the Setup Passkey step before
   * entering onboarding / profiles. Any error listing passkeys skips the prompt silently.
   */
  const maybeOfferPasskey = useCallback(
    async (b: NonNullable<typeof backend>, u: AccountUser) => {
      if (!isTvDevice && b.passkeys.supported()) {
        const existing = await b.passkeys.list().catch(() => null);
        if (existing && existing.length === 0) {
          setPasskeyPromptUser(u);
          return;
        }
      }
      await afterSignIn(u, { launch: false });
    },
    [afterSignIn],
  );

  // Restore the session on launch.
  useEffect(() => {
    if (!backend) {
      void api.activateSpace(null).then(refreshLocalViews);
      return;
    }
    let cancelled = false;
    (async () => {
      const u = await backend.auth.current().catch(() => null);
      if (cancelled) return;
      // A session that stopped between the email code and the authenticator code asks for the second again.
      const second = u && (await secondStepFor(backend, u).catch(warnFailed("Checking two-step sign-in")));
      if (cancelled) return;
      if (u && second) {
        // Signed out until the code is in, as without a session.
        await api.activateSpace(null);
        markDeviceSettings();
        if (cancelled) return;
        twoStepOnLaunch.current = true;
        setTwoStep(second);
        setStatus("signed-out");
      } else if (u) {
        await afterSignIn(u, { launch: true }).catch(() => setStatus("signed-out"));
      } else {
        await api.activateSpace(null);
        markDeviceSettings();
        setStatus(localStorage.getItem(GUEST_KEY) ? "guest" : "signed-out");
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [afterSignIn]);

  // The viewing limit follows the profile in use (lib/catalog/viewingLimit.ts reads it).
  useEffect(() => setActiveLock(profile?.lock), [profile]);

  // Back to the app: the profiles again, at most once a minute, so a limit or PIN set on another device
  // reaches a profile already in use here.
  useEffect(() => {
    if (!backend || status !== "ready" || !user) return;
    let listedAt = Date.now();
    const onVisible = () => {
      if (document.visibilityState !== "visible" || Date.now() - listedAt < 60_000) return;
      listedAt = Date.now();
      backend?.profiles.list().then((l) => setProfiles(user.id, l), () => {});
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [status, user, setProfiles]);

  // Session ended elsewhere (revoked, expired refresh token).
  useEffect(() => {
    if (!backend) return;
    return backend.auth.onChange((u) => {
      // The same user read again (an email change confirmed): the address shown follows.
      if (u) setUser((cur) => (cur && cur.id === u.id && !sameUser(cur, u) ? u : cur));
      if (!u) {
        setTwoStep(null);
        setPasskeyPromptUser(null);
      }
      if (u || !["ready", "profiles", "onboarding"].includes(statusRef.current)) return;
      forgetSignedInByDevice();
      sync.stop();
      sync.setProfiles([]);
      setUser(null);
      setProfile(null);
      setActiveLock(null);
      endUnlocks();
      void api
        .activateSpace(null)
        .then(() => restoreDeviceSettings().catch(warnFailed("Restoring this device's settings")))
        .then(refreshLocalViews);
      setStatus("signed-out");
    });
  }, []);

  const security = useMemo(() => backend && accountSecurity(backend, (u) => setUser((cur) => (cur && cur.id === u.id && !sameUser(cur, u) ? u : cur))), []);

  // An email change waiting for its codes may be confirmed on another device: read the user again on coming back.
  const waitingEmail = !!user?.newEmail;
  useEffect(() => {
    if (!waitingEmail || !security) return;
    const back = () => document.visibilityState === "visible" && void security.refreshUser().catch(() => {});
    document.addEventListener("visibilitychange", back);
    return () => document.removeEventListener("visibilitychange", back);
  }, [waitingEmail, security]);

  const value = useMemo<Account>(() => {
    const need = () => {
      if (!backend) throw new Error("Accounts aren't configured.");
      return backend;
    };
    const requireUser = () => {
      if (!user) throw new Error("Not signed in.");
      return user;
    };
    /** What this device keeps of one profile, besides its library and history in the Rust store. */
    const forgetProfile = (id: string) => {
      forgetSettings(id);
      forgetPlaylists(id);
    };
    /**
     * Sign-out, deleted account: nothing of the account stays on the device (critique M12), and
     * the settings go back to what they were before a profile was entered.
     */
    const forgetLocal = async () => {
      if (user) localStorage.removeItem(profilesKey(user.id));
      lastProfilesJson.current = null;
      localStorage.removeItem(LAST_PROFILE_KEY);
      setLastProfileId(null);
      profiles.forEach((p) => forgetProfile(p.id));
      clearRecentSearches();
      await api.forgetSpace(null);
      await api.activateSpace(null);
      await restoreDeviceSettings().catch(warnFailed("Restoring this device's settings"));
      refreshLocalViews();
    };

    const setProfileLock = async (id: string, patch: Partial<ProfileLock>) => {
      const u = requireUser();
      const updated = await need().profiles.setLock(id, patch);
      setProfiles(u.id, profiles.map((p) => (p.id === id ? updated : p)));
      if (profile?.id === id) setProfile(updated);
    };
    const guardContext = (): GuardContext => {
      const b = backend;
      const reauth: Reauth | null = b && user ? { email: user.email, start: (t) => b.reauth.start(t), verify: (c) => b.reauth.verify(c) } : null;
      return { actor: profile, profiles, reauth, setLock: setProfileLock };
    };
    /** Refused at a PIN prompt: what the screen shows, if it went on without asking first. */
    const refused = () => new Error("That needs a PIN first.");
    const mayManage = async () => {
      if (!(await guardManage(guardContext()))) throw refused();
    };
    const showProfiles = (view: "pick" | "manage") => {
      setProfilesView(view);
      void sync.finish();
      setStatus("profiles");
      // Refresh the list in the background (renamed on another device…).
      const u = user;
      if (u && backend) backend.profiles.list().then((l) => setProfiles(u.id, l), () => {});
    };

    return {
      enabled: !!backend,
      status,
      user,
      profiles,
      profile,
      lastProfileId,
      canCancelSignIn,

      async sendCode(email, captchaToken) {
        await need().auth.sendCode(email.trim().toLowerCase(), captchaToken);
      },
      async verifyCode(email, code) {
        const b = need();
        forgetSignedInByDevice();
        const u = await b.auth.verifyCode(email.trim().toLowerCase(), code.replace(/\s/g, ""));
        // An authenticator code comes next: not signed in until it's in.
        const second = await secondStepFor(b, u);
        if (second) {
          twoStepOnLaunch.current = false;
          return setTwoStep(second);
        }
        await maybeOfferPasskey(b, u);
      },
      passkeysSupported: !!backend && backend.passkeys.supported(),
      async signInWithPasskey(captchaToken) {
        const b = need();
        forgetSignedInByDevice();
        const u = await b.passkeys.signIn(captchaToken ? { captchaToken } : undefined);
        const second = await secondStepFor(b, u);
        if (second) {
          twoStepOnLaunch.current = false;
          return setTwoStep(second);
        }
        await afterSignIn(u, { launch: false });
      },
      passkeyPrompt: !!passkeyPromptUser,
      async addPasskey() {
        const b = need();
        const u = passkeyPromptUser ?? (await b.auth.current());
        if (!u) throw new Error("Your sign-in expired. Sign in again.");
        await b.passkeys.register(deviceLabel(os, formFactor().form, isTvDevice));
        setPasskeyPromptUser(null);
        await afterSignIn(u, { launch: false });
      },
      async skipPasskeySetup() {
        const b = need();
        const u = passkeyPromptUser ?? (await b.auth.current());
        setPasskeyPromptUser(null);
        if (!u) return;
        await afterSignIn(u, { launch: false });
      },
      twoStep,
      async verifyTwoStep(id, code) {
        const b = need();
        const u = await b.twoStep.verify(id, tidyCode(code));
        setTwoStep(null);
        if (twoStepOnLaunch.current) {
          await afterSignIn(u, { launch: true });
        } else {
          await maybeOfferPasskey(b, u);
        }
      },
      async cancelTwoStep() {
        setTwoStep(null);
        await need().auth.signOut().catch(warnFailed("Signing out on the server"));
      },
      security,
      tvSignIn: {
        start: () => need().tvSignIn.start(deviceLabel(os, formFactor().form, isTvDevice)),
        wait(request, signal) {
          const b = need();
          return waitForApproval(request, {
            claim: b.tvSignIn.claim,
            signal,
            async onApproved(tokenHash) {
              const u = await b.tvSignIn.finish(tokenHash);
              // Approved by a device signed in in full: no authenticator code on this one.
              markSignedInByDevice(u.id);
              // A new device: "Who's watching?" unless the account has one profile.
              await afterSignIn(u, { launch: true });
            },
          });
        },
        look: (code) => need().tvSignIn.look(code),
        answer: (code, approve) => need().tvSignIn.answer(code, approve),
      },
      async resume() {
        const u = await need().auth.current();
        if (!u) throw new Error("Your sign-in expired. Request a new code.");
        await afterSignIn(u, { launch: false });
      },
      continueAsGuest() {
        localStorage.setItem(GUEST_KEY, "1");
        void api.activateSpace(null).then(refreshLocalViews);
        setStatus("guest");
      },
      showSignIn() {
        setCanCancel(true);
        setStatus("signed-out");
      },
      cancelSignIn() {
        setCanCancel(false);
        setStatus("guest");
      },
      async chooseProfile(p) {
        // A profile with a PIN asks for it, from wherever it's chosen (profileGuard.ts); cancelled, nothing happens.
        if (!(await guardEnter(p, guardContext()))) return;
        await enter(p);
      },
      profilesView,
      switchProfile(view = "pick") {
        // From a restricted profile, managing asks first (profileRules.ts).
        if (view === "manage" && status === "ready") {
          void guardManage(guardContext()).then((ok) => ok && showProfiles(view));
          return;
        }
        showProfiles(view);
      },
      setProfileLock,
      guardContext,
      async createProfile(input) {
        await mayManage();
        const u = requireUser();
        const created = await need().profiles.create({ ...input, position: profiles.length });
        setProfiles(u.id, [...profiles, created]);
        return created;
      },
      async createFirstProfile(input) {
        const u = requireUser();
        const first = await need().profiles.create({ ...input, position: 0 });
        // Whatever was saved before signing up becomes this profile's.
        await api.importLocalInto(first.id);
        importLocalPlaylists(first.id);
        setProfiles(u.id, [first]);
        await enter(first);
      },
      async updateProfile(id, patch) {
        await mayManage();
        const u = requireUser();
        const updated = await need().profiles.update(id, patch);
        setProfiles(u.id, profiles.map((p) => (p.id === id ? updated : p)));
        if (profile?.id === id) setProfile(updated);
      },
      async deleteProfile(id) {
        const u = requireUser();
        if (profiles.length <= 1) throw new Error("An account needs at least one profile.");
        // Managing first, then the profile's own PIN when it has one.
        const target = profiles.find((p) => p.id === id);
        if (target && !(await guardLockChange(target, guardContext()))) throw refused();
        await need().profiles.remove(id);
        await api.forgetSpace(id);
        forgetProfile(id);
        setProfiles(u.id, profiles.filter((p) => p.id !== id));
        if (profile?.id === id) setProfile(null);
      },
      signOutBlocked,
      cancelSignOut: () => setSignOutBlocked(null),
      async signOut(opts) {
        const b = need();
        // Every profile's copy is dropped below: get all their changes up first (critique C2).
        if (!opts?.discard) {
          const left = await sync.pushEverything(profiles.map((p) => p.id), SIGN_OUT_PUSH_MS);
          if (left > 0) return setSignOutBlocked(left);
        }
        setSignOutBlocked(null);
        sync.stop();
        sync.setProfiles([]);
        await b.auth.signOut().catch(warnFailed("Signing out on the server"));
        forgetSignedInByDevice();
        await forgetLocal();
        setUser(null);
        setProfile(null);
        setProfilesState([]);
        setCanCancel(false);
        setStatus("signed-out");
      },
      async deleteAccount() {
        const b = need();
        sync.stop();
        sync.setProfiles([]);
        await b.auth.deleteAccount();
        forgetSignedInByDevice();
        await forgetLocal();
        setUser(null);
        setProfile(null);
        setProfilesState([]);
        setStatus("signed-out");
      },
    };
  }, [status, user, profiles, profile, lastProfileId, canCancelSignIn, profilesView, signOutBlocked, twoStep, passkeyPromptUser, security, afterSignIn, maybeOfferPasskey, enter, setProfiles]);

  return <AccountContext.Provider value={value}>{children}</AccountContext.Provider>;
}

export function useAccount() {
  const ctx = useContext(AccountContext);
  if (!ctx) throw new Error("useAccount outside AccountProvider");
  return ctx;
}

export function useOptionalAccount() {
  return useContext(AccountContext);
}
