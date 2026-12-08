/** Supabase implementation of `AccountBackend`. The only file that imports supabase-js. */
import { createClient, type AuthError, type Factor, type PostgrestError, type RealtimeChannel, type User } from "@supabase/supabase-js";
import type { AnimeLink } from "../library/identity";
import type { Progress, SyncLibraryItem } from "../types";
import { count, isRecord, listOf, str } from "../parse";
import {
  AccountError, isLimit, type AccountBackend, type AccountErrorCode, type AccountUser, type Authenticator,
  type FriendEntry, type FriendPresence, type FriendRequestResult, type FriendSettings, type Passkey,
  type Profile, type PushResult, type RemotePlaylist, type SyncChanges,
} from "./backend";
import { parsePresence } from "../party/messages";
import { isProfileId, parseFriendPresence, parseInvite } from "../friends/messages";
import { normalizeAvatar } from "./avatars";
import { lockFromRow, lockToRow, type LockRow } from "./profileLock";
import { fromHex, toHex } from "../library/playlistCodec";
import { decodeEntries, encodeEntries, newestAt, type EntryToPack } from "./progressCodec";
import { keychainStorage } from "../platform/keychain";
import { call as nativeCall, inShell } from "../platform/bridge";
import { isDesktop, isMac } from "../platform/device";
import { normalizeTvCode, type TvClaim, type TvSignInRequest } from "./tvSignIn";
import { qrImage } from "./twoStep";
import { warnFailed } from "../errors";

const PAGE = 1000;
const PULL_OVERLAP_MS = 10_000;
const EVERY_EPISODE_TTL_MS = 10 * 60_000;
const HEX_RE = /^(\\x)?([0-9a-f]{2})*$/i;
const partyClosing = new Map<string, Promise<unknown>>();
const err = (code: AccountErrorCode, message: string) => new AccountError(code, message);

const EXPIRED_MSG = "Your sign-in expired. Sign in again.";
const EXPIRED_DEVICE_MSG = "Your sign-in on this device has expired. Sign in again first.";
const BAD_CODE_MSG = "That code is wrong or has expired.";
const NETWORK_MSG = "Can't reach the server. Check your connection.";

export function createSupabaseBackend(url: string, key: string): AccountBackend {
  const db = createClient(url, key, {
    auth: { persistSession: true, autoRefreshToken: true, detectSessionInUrl: false, storageKey: "polar.auth", storage: keychainStorage() },
  });
  const { passkey: pk, mfa } = db.auth;

  const toUser = (u: User): AccountUser => ({ id: u.id, email: u.email ?? "", ...(u.new_email && { newEmail: u.new_email }) });
  const session = async () => (await db.auth.getSession()).data.session;
  const requireSession = async () => {
    const { data, error } = await db.auth.getSession();
    if (error) throw authError(error);
    if (!data.session?.access_token) throw err("unknown", EXPIRED_MSG);
    return data.session;
  };
  const unwrap = async <R extends { data: unknown; error: unknown }>(p: PromiseLike<R>, map: (e: never) => AccountError) => {
    const res = await p;
    if (res.error) throw map(res.error as never);
    return res.data as Extract<R, { error: null }>["data"];
  };
  const okAuth = <R extends { data: unknown; error: AuthError | null }>(p: PromiseLike<R>) => unwrap(p, authError);
  const okDb = <R extends { data: unknown; error: PostgrestError | null }>(p: PromiseLike<R>) => unwrap(p, dbError);
  const authedDb = async <R extends { data: unknown; error: PostgrestError | null }>(run: () => PromiseLike<R>) => {
    await requireSession();
    return okDb(run());
  };
  const okPasskey = async <T,>(p: PromiseLike<{ data: T; error: unknown }>, elapsed?: number): Promise<T> => {
    const { data, error } = await p;
    if (error) throw passkeyError(error, elapsed);
    return data;
  };
  const timedPasskey = async <T,>(run: () => PromiseLike<{ data: T; error: unknown }>): Promise<T> => {
    const t0 = performance.now();
    const { data, error } = await run();
    if (error) throw passkeyError(error, performance.now() - t0);
    return data;
  };
  const handoff = async <S extends { options: unknown; challenge_id: string }, R>(
    mode: "register" | "authenticate",
    start: PromiseLike<{ data: S | null; error: unknown }>,
    startErr: string,
    verify: (challengeId: string, credential: never) => PromiseLike<{ data: R; error: unknown }>,
    signal?: AbortSignal,
  ): Promise<R> => {
    const started = await okPasskey(start);
    if (!started) throw err("unknown", startErr);
    return okPasskey(verify(started.challenge_id, (await handoffPasskey(mode, started.options, signal)) as never));
  };
  const call = async <T = void,>(fn: string, args: Record<string, unknown> = {}): Promise<T> => (await authedDb(() => db.rpc(fn, args))) as T;
  const pRpc = <T = void,>(fn: string) => (p: string) => call<T>(fn, { p });
  const poRpc = (fn: string) => (p: string, other: string) => call(fn, { p, other });
  const dropCh = (c: RealtimeChannel) => db.removeChannel(c).catch(() => {});
  const subCh = (ready: Promise<unknown>, c: RealtimeChannel, isLive: () => boolean, cb: (status: string, err?: Error) => void, onErr: (e: Error) => void) =>
    void subscribeChannel(ready, c, isLive, cb, onErr);
  const totp = async (factorId: string, code: string) => void (await okAuth(mfa.challengeAndVerify({ factorId, code })));
  const verifyOtpUser = async (params: Parameters<typeof db.auth.verifyOtp>[0]) => {
    const { user } = await okAuth(db.auth.verifyOtp(params));
    if (!user) throw err("invalid_code", BAD_CODE_MSG);
    return toUser(user);
  };
  const requireUser = async (msg: string, needEmail = false) => {
    const u = (await session())?.user;
    if (!u || (needEmail && !u.email)) throw err("unknown", msg);
    return u;
  };
  const refreshUser = async () => ((await session()) ? toUser((await okAuth(db.auth.getUser())).user) : null);
  const tvFn = async (body: Record<string, unknown>): Promise<Record<string, unknown>> => {
    const { data, error } = await db.functions.invoke("tv-sign-in", { body });
    if (!error) return isRecord(data) ? data : {};
    const ctx = (error as { context?: unknown }).context;
    const res = ctx instanceof Response ? ctx : null;
    const answer: unknown = res ? await res.json().catch(() => null) : null;
    throw tvSignInError(error.name, res?.status ?? 0, isRecord(answer) ? str(answer.error) : undefined);
  };
  const everyEpisode = serverKeepsEveryEpisode(async () => await db.rpc("polar_every_episode"));
  const pullSince = (cursor: string | null) => (cursor ? new Date(Date.parse(cursor) - PULL_OVERLAP_MS).toISOString() : null);
  const readFriendSettings = async (p: string) => listOf(await call<unknown[]>("friend_settings", { p }), toFriendSettings)[0] ?? null;
  const prof = async (run: (cols: string) => PromiseLike<{ data: unknown; error: PostgrestError | null }>) =>
    toProfile((await authedDb(() => withLockColumns(run))) as unknown as ProfileRow);

  async function paginatedPull(table: string, key: string, profileId: string, since: string | null, columns = "*"): Promise<unknown[]> {
    await requireSession();
    const out: unknown[] = [];
    for (let from = 0; ; from += PAGE) {
      let q = db.from(table).select(columns).eq("profile_id", profileId);
      if (since) q = q.gt("synced_at", since);
      const data = (await okDb(q.order("synced_at").order(key).range(from, from + PAGE - 1))) as unknown[];
      out.push(...data);
      if (data.length < PAGE) return out;
    }
  }

  return {
    name: "supabase",

    party: {
      connect(code, me, { onMessage, onPresence, onStatus }) {
        const topic = `party:${code}`;
        let ch: RealtimeChannel | null = null;
        let closed = false;
        const open = () => {
          const c = db.channel(topic, { config: { private: true, broadcast: { self: true }, presence: { key: me.id } } });
          ch = c;
          const mine = () => ch === c && !closed;
          let why = "";
          c.on("broadcast", { event: "m" }, ({ payload }) => mine() && onMessage(payload as Record<string, unknown>));
          c.on("presence", { event: "sync" }, () => mine() && onPresence(parsePresence(c.presenceState())));
          c.on("system", {}, (p: { status?: string; message?: string }) => {
            if (mine() && p?.status === "error") why = String(p.message ?? "").slice(0, 120);
          });
          const fail = (e?: Error) => {
            if (!mine()) return;
            const message = e?.message ?? "";
            if (message) console.warn("[party] realtime:", message);
            onStatus("error", { setup: /unauthori[sz]ed|permission|policy|not allowed/i.test(message), message });
          };
          subCh(db.realtime.setAuth(), c, mine, (status, e) => {
            if (!mine()) return;
            if (status === "SUBSCRIBED") onStatus("joined");
            else if (status === "CHANNEL_ERROR" || status === "TIMED_OUT") fail(e);
            else if (status === "CLOSED") onStatus("closed", { setup: false, message: why });
          }, fail);
        };
        const takeDown = () => {
          const c = ch;
          ch = null;
          if (!c) return partyClosing.get(topic) ?? Promise.resolve();
          const done: Promise<unknown> = dropCh(c).finally(() => partyClosing.get(topic) === done && partyClosing.delete(topic));
          partyClosing.set(topic, done);
          return done;
        };
        void (partyClosing.get(topic) ?? Promise.resolve()).then(() => !closed && open());
        return {
          send: (payload) => void ch?.send({ type: "broadcast", event: "m", payload }),
          track: (presence) => void ch?.track(presence),
          reconnect: () => void takeDown().then(() => !closed && !ch && open()),
          close: () => { closed = true; void takeDown(); },
        };
      },
    },

    friends: {
      settings: readFriendSettings,
      async on(p) {
        await call<string>("friend_on", { p });
        const s = await readFriendSettings(p);
        if (!s) throw err("unknown", "Friends didn't turn on. Try again.");
        return s;
      },
      async defaultOn(p) {
        const { data, error } = await db.rpc("friend_default_on", { p });
        if (error) { if (isMissingFunction(error)) return null; throw dbError(error); }
        return typeof data === "string" ? readFriendSettings(p) : null;
      },
      off: pRpc("friend_off"),
      resetCode: pRpc<string>("friend_code_reset"),
      setPrivacy: (p, v) => call("friend_privacy", { p, show_online: v.online, show_watching: v.watching, joinable: v.join }),
      list: async (p) => listOf(await call<unknown[]>("friend_list", { p }), toFriend),
      async request(p, code) {
        const out = await call<string>("friend_request", { p, friend_code: code });
        if (out === "unknown") throw err("friend_code_unknown", UNKNOWN_CODE);
        return (["sent", "accepted", "already", "blocked"].includes(out) ? out : "sent") as FriendRequestResult;
      },
      respond: (p, other, accept) => call("friend_respond", { p, other, accept }),
      remove: poRpc("friend_remove"),
      block: poRpc("friend_block"),
      unblock: poRpc("friend_unblock"),
      invite: (p, other, party) => call("friend_invite", { p, other, party }),
      connect(profileId, { onPresence, onInvite, onChanged }) {
        let closed = false;
        let wish: FriendPresence | null | undefined;
        let followedIds = new Set<string>();
        const ready = db.realtime.setAuth();
        const sub = (c: RealtimeChannel, onJoined?: () => void) =>
          subCh(ready, c, () => !closed, (status, e) => {
            if (closed) return;
            if (status === "SUBSCRIBED") onJoined?.();
            else if (status === "CHANNEL_ERROR" || status === "TIMED_OUT") console.warn("[friends] realtime:", e?.message ?? status);
          }, warnFailed("friends realtime"));
        // Single multiplexed private channel per online user (replaces up to 52 per-friend channels).
        const inbox = db.channel(`invites:${profileId}`, { config: { private: true } });
        inbox.on("broadcast", { event: "invite" }, ({ payload }) => { const inv = parseInvite(payload); if (inv && !closed) onInvite(inv); });
        inbox.on("broadcast", { event: "changed" }, () => !closed && onChanged());
        inbox.on("broadcast", { event: "presence" }, ({ payload }) => {
          if (closed || !isRecord(payload) || typeof payload.from !== "string" || !isProfileId(payload.from)) return;
          if (!followedIds.has(payload.from)) return;
          const next = payload.presence == null ? null : (parseFriendPresence(payload.presence, payload.from) ?? null);
          onPresence(payload.from, next);
        });
        const pushPresence = (p: FriendPresence | null) =>
          Promise.resolve(db.rpc("friend_set_presence", { p: profileId, state: p })).then(({ error }) => {
            if (error && !isMissingFunction(error)) warnFailed("friends presence")(error);
          }).catch(() => {});
        const pullPresence = (ids: readonly string[]) => {
          if (closed || !ids.length) return;
          void db.rpc("friend_list_presence", { p: profileId }).then(({ data, error }) => {
            if (closed) return;
            if (error) {
              if (!isMissingFunction(error)) warnFailed("friends presence")(error);
              return;
            }
            const seen = new Set<string>();
            for (const row of listOf(data, (r) => (isRecord(r) ? r : undefined))) {
              const id = str(row.id);
              if (!id || !followedIds.has(id)) continue;
              seen.add(id);
              onPresence(id, parseFriendPresence(row.presence, id) ?? null);
            }
            for (const id of ids) {
              if (!seen.has(id) && followedIds.has(id)) onPresence(id, null);
            }
          });
        };
        const keepalive = setInterval(() => {
          if (!closed && wish) pushPresence(wish);
        }, 3 * 60_000);
        sub(inbox, () => {
          if (wish !== undefined) pushPresence(wish);
          if (followedIds.size) pullPresence([...followedIds]);
        });
        return {
          track(p) {
            wish = p;
            pushPresence(p);
          },
          follow(ids) {
            const next = new Set(ids.filter(isProfileId));
            for (const old of followedIds) {
              if (!next.has(old)) onPresence(old, null);
            }
            followedIds = next;
            pullPresence([...next]);
          },
          close() {
            closed = true;
            clearInterval(keepalive);
            const clear = wish ? pushPresence(null) : Promise.resolve();
            wish = null;
            followedIds.clear();
            return Promise.allSettled([clear, dropCh(inbox)]);
          },
        };
      },
    },

    auth: {
      current: async () => { const s = await session(); return s ? toUser(s.user) : null; },
      onChange: (cb) => {
        const { data } = db.auth.onAuthStateChange((_e, s) => cb(s ? toUser(s.user) : null));
        return () => data.subscription.unsubscribe();
      },
      sendCode: async (email, captchaToken) => void (await okAuth(db.auth.signInWithOtp({ email, options: { shouldCreateUser: true, captchaToken } }))),
      verifyCode: (email, token) => verifyOtpUser({ email, token, type: "email" }),
      signOut: async () => { const { error } = await db.auth.signOut({ scope: "local" }); if (error) throw authError(error); },
      deleteAccount: async () => { await call("delete_own_account"); await db.auth.signOut({ scope: "local" }); },
      changeEmail: async (email) => void (await okAuth(db.auth.updateUser({ email }))),
      async confirmEmailChange(email, token) {
        await okAuth(db.auth.verifyOtp({ email, token, type: "email_change" }));
        const u = await refreshUser();
        if (!u) throw err("unknown", EXPIRED_MSG);
        return u;
      },
      refreshUser,
    },

    passkeys: {
      supported: () => useBrowserPasskeyHandoff() || browserSupportsPasskeys(),
      list: async () =>
        ((await okPasskey(pk.list())) ?? []).map((p, i) => ({
          id: p.id, name: p.friendly_name?.trim() || `Passkey ${i + 1}`, createdAt: p.created_at, ...(p.last_used_at && { lastUsedAt: p.last_used_at }),
        })),
      async register(friendlyName) {
        const data: { id: string; friendly_name?: string | null; created_at: string } | null = useBrowserPasskeyHandoff()
          ? await handoff("register", pk.startRegistration(), "Passkey registration didn't start. Try again.", (challengeId, credential) => pk.verifyRegistration({ challengeId, credential }))
          : await timedPasskey(() => db.auth.registerPasskey());
        if (!data) throw err("unknown", "Passkey registration didn't finish. Try again.");
        let name = data.friendly_name?.trim() || "";
        if (!name && friendlyName?.trim()) {
          const clean = friendlyName.trim().slice(0, 120);
          const renamed = await pk.update({ passkeyId: data.id, friendlyName: clean }).catch(() => null);
          name = renamed && !renamed.error && renamed.data?.friendly_name ? renamed.data.friendly_name.trim() : clean;
        }
        return { id: data.id, name: name || "Passkey", createdAt: data.created_at } satisfies Passkey;
      },
      async signIn(opts) {
        if (useBrowserPasskeyHandoff() && opts?.conditional) throw err("cancelled", "Passkey autofill is skipped during browser handoff.");
        const data: { user?: User | null } | null = useBrowserPasskeyHandoff()
          ? await handoff(
              "authenticate",
              pk.startAuthentication(opts?.captchaToken ? { options: { captchaToken: opts.captchaToken } } : undefined),
              "Passkey sign-in didn't start. Try again.",
              (challengeId, credential) => pk.verifyAuthentication({ challengeId, credential }),
              opts?.signal,
            )
          : await timedPasskey(() =>
              db.auth.signInWithPasskey({
                options: {
                  ...(opts?.captchaToken && { captchaToken: opts.captchaToken }),
                  ...(opts?.signal && { signal: opts.signal }),
                  ...(opts?.conditional && { mediation: "conditional" as const }),
                },
              }),
            );
        if (!data?.user) throw err("invalid_code", "No account matched that passkey.");
        return toUser(data.user);
      },
      remove: async (passkeyId) => void (await okPasskey(pk.delete({ passkeyId }))),
    },

    twoStep: {
      list: async () => authenticators((await okAuth(mfa.listFactors())).all),
      async pending() {
        const { currentLevel, nextLevel } = await okAuth(mfa.getAuthenticatorAssuranceLevel());
        return currentLevel === "aal1" && nextLevel === "aal2" ? authenticators((await session())?.user.factors ?? []) : [];
      },
      async add() {
        const { all } = await okAuth(mfa.listFactors());
        for (const f of all) if (f.factor_type === "totp" && f.status !== "verified") await mfa.unenroll({ factorId: f.id });
        const taken = new Set(all.map((f) => f.friendly_name));
        let n = authenticators(all).length + 1;
        while (taken.has(`Authenticator ${n}`)) n++;
        const data = await okAuth(mfa.enroll({ factorType: "totp", friendlyName: `Authenticator ${n}` }));
        return { id: data.id, qr: qrImage(data.totp.qr_code), secret: data.totp.secret };
      },
      confirmAdd: totp,
      cancelAdd: async (factorId) => void (await okAuth(mfa.unenroll({ factorId }))),
      verify: async (id, code) => { await totp(id, code); return toUser(await requireUser(EXPIRED_MSG)); },
      async remove(ids, proof) {
        await totp(proof.id, proof.code);
        for (const factorId of ids) await okAuth(mfa.unenroll({ factorId }));
        await db.auth.refreshSession().catch(warnFailed("Refreshing the session"));
      },
    },

    reauth: {
      async start(captchaToken) {
        const { email } = await requireUser(EXPIRED_DEVICE_MSG, true);
        await okAuth(db.auth.signInWithOtp({ email: email!, options: { shouldCreateUser: false, captchaToken } }));
      },
      async verify(code) {
        const before = await requireUser(EXPIRED_DEVICE_MSG, true);
        const { user } = await okAuth(db.auth.verifyOtp({ email: before.email!, token: code.replace(/\s/g, ""), type: "email" }));
        if (user?.id !== before.id) throw err("invalid_code", BAD_CODE_MSG);
      },
    },

    tvSignIn: {
      async start(device) {
        const r = await tvFn({ action: "start", device });
        const [code, poll, expiresIn] = [str(r.code), str(r.poll), count(r.expiresIn)];
        if (!code || !poll || expiresIn === undefined) throw err("unknown", "The server's answer didn't make sense.");
        return { code, poll, expiresAt: Date.now() + expiresIn * 1000 } satisfies TvSignInRequest;
      },
      async claim(poll) {
        const r = await tvFn({ action: "claim", poll });
        const tokenHash = str(r.tokenHash);
        return r.state === "approved" && tokenHash
          ? { state: "approved", tokenHash }
          : ({ state: r.state === "pending" || r.state === "denied" ? r.state : "expired" } satisfies TvClaim);
      },
      finish: (token_hash) => verifyOtpUser({ token_hash, type: "magiclink" }),
      look: async (code) => str((await tvFn({ action: "look", code: normalizeTvCode(code) })).device) ?? "a device",
      answer: async (code, approve) => void (await tvFn({ action: "answer", code: normalizeTvCode(code), approve })),
    },

    profiles: {
      list: async () => ((await authedDb(() => withLockColumns((c) => db.from("profiles").select(c).order("position").order("created_at")))) as unknown as ProfileRow[]).map(toProfile),
      create: (input) => prof((c) => db.from("profiles").insert(input).select(c).single()),
      update: (id, patch) => prof((c) => db.from("profiles").update(patch).eq("id", id).select(c).single()),
      setLock: async (id, patch) => toProfile((await authedDb(() => db.from("profiles").update(lockToRow(patch)).eq("id", id).select(PROFILE_LOCK_COLUMNS).single())) as unknown as ProfileRow),
      remove: async (id) => void (await authedDb(() => db.from("profiles").delete().eq("id", id))),
    },

    sync: {
      async pull(profileId, cursor) {
        const since = pullSince(cursor);
        const [lib, prog, links] = await Promise.all([
          paginatedPull("library", "meta_id", profileId, since, "meta_id, kind, added_at, updated_at, synced_at"),
          paginatedPull("progress", "meta_id", profileId, since, "meta_id, kind, entries, updated_at, synced_at"),
          paginatedPull("anime_links", "anilist", profileId, since, "anilist, canonical, mal, kitsu, deleted, updated_at, synced_at").catch((e) => {
            if (e instanceof AccountError && e.code === "not_set_up") return null;
            throw e;
          }),
        ]);
        return {
          library: listOf(lib, fromLibraryRow),
          progress: listOf(prog, fromProgressRow).flat(),
          links: links && listOf(links, fromLinkRow),
          cursor: newestSynced([...lib, ...prog, ...(links ?? [])], cursor),
        };
      },
      async push(profileId, { library, progress, links }) {
        await requireSession();
        let full: PushResult["full"];
        const send = async (kind: keyof SyncChanges, table: string, rows: object[], onConflict: string) => {
          for (let i = 0; i < rows.length; i += 500) {
            const { error } = await db.from(table).upsert(rows.slice(i, i + 500), { onConflict });
            if (!error) continue;
            if (table === "anime_links" && isMissingSchema(error)) return false;
            const e = dbError(error);
            if (!isLimit(e)) throw e;
            full = { kinds: [...(full?.kinds ?? []), kind], error: full?.error ?? e };
            break;
          }
          return true;
        };
        await send("library", "library", toLibraryRows(profileId, library), "profile_id,meta_id");
        const { rows: progressRows, unsent } = toProgressRows(profileId, progress, progress.length > 0 && (await everyEpisode()));
        await send("progress", "progress", progressRows, "profile_id,meta_id");
        const stored = await send("links", "anime_links", links.map((l) => toLinkRow(profileId, l)), "profile_id,anilist");
        return { links: stored, unsent, ...(full && { full }) };
      },
    },

    settings: {
      async get(profileId) {
        const data = await authedDb(() => db.from("profile_settings").select("data, updated_at").eq("profile_id", profileId).maybeSingle());
        return data && isRecord(data.data) ? { data: data.data, updatedAt: count(data.updated_at) ?? 0 } : null;
      },
      async put(profileId, { data, updatedAt }) {
        const rows = await authedDb(() => db.from("profile_settings").upsert({ profile_id: profileId, data, updated_at: updatedAt }, { onConflict: "profile_id" }).select("updated_at"));
        return rows.length ? (count(rows[0].updated_at) ?? updatedAt) : null;
      },
    },

    playlists: {
      async pull(profileId, cursor) {
        const rows = await paginatedPull("playlists", "id", profileId, pullSince(cursor));
        return { playlists: listOf(rows, fromPlaylistRow), cursor: newestSynced(rows, cursor) };
      },
      async push(profileId, playlists) {
        await requireSession();
        const rows = playlists.map((p) => ({ id: p.id, profile_id: profileId, name: p.name, items: toHex(p.items), deleted: p.deleted, updated_at: p.updatedAt }));
        for (let i = 0; i < rows.length; i += 200) await okDb(db.from("playlists").upsert(rows.slice(i, i + 200), { onConflict: "profile_id,id" }));
      },
    },
  };
}

// --- Row mapping -------------------------------------------------------------

const newestSynced = (rows: unknown[], cursor: string | null) =>
  rows.reduce<string | null>((max, r) => {
    const at = isRecord(r) ? str(r.synced_at) : undefined;
    return at && (!max || at > max) ? at : max;
  }, cursor);

const toFriendSettings = (v: unknown): FriendSettings | undefined =>
  isRecord(v) && str(v.code) ? { code: str(v.code)!, online: v.show_online !== false, watching: v.show_watching !== false, join: v.joinable !== false } : undefined;

const toFriend = (v: unknown): FriendEntry | undefined => {
  if (!isRecord(v)) return;
  const id = str(v.id);
  const state = v.state === "pending" || v.state === "accepted" || v.state === "blocked" ? v.state : undefined;
  return id && state ? { id, name: str(v.name) ?? "", avatar: normalizeAvatar(str(v.avatar) ?? ""), state, incoming: v.incoming === true } : undefined;
};

type ProfileRow = { id: string; name: string; avatar: string; position: number } & LockRow;
const toProfile = (r: ProfileRow): Profile => {
  const lock = lockFromRow(r);
  return { id: r.id, name: r.name, avatar: normalizeAvatar(r.avatar), position: r.position, ...(lock && { lock }) };
};

const PROFILE_COLUMNS = "id, name, avatar, position";
const PROFILE_LOCK_COLUMNS = `${PROFILE_COLUMNS}, pin_hash, viewing_limit, viewing_hide_unrated`;

export async function withLockColumns<R extends { error: PostgrestError | null }>(run: (columns: string) => PromiseLike<R>): Promise<R> {
  const first = await run(PROFILE_LOCK_COLUMNS);
  return first.error && isMissingColumn(first.error) ? run(PROFILE_COLUMNS) : first;
}

const [SERIES, REMOVED, STARTED_S, U32_MAX] = [1, 128, 30, 0xffff_ffff];
export const ONE_ENTRY_MAX = 512;

export const toLibraryRow = (profileId: string, i: SyncLibraryItem) => ({
  profile_id: profileId, meta_id: i.id, kind: (i.type === "series" ? SERIES : 0) + (i.deleted ? REMOVED : 0),
  added_at: Math.floor(i.addedAt / 1000), updated_at: i.updatedAt,
});

export const syncableId = (id: string) => id.length > 0 && new TextEncoder().encode(id).length <= 200 && !/[\u0000-\u001f\u007f-\u009f]/.test(id);
export const toLibraryRows = (profileId: string, items: SyncLibraryItem[]) => items.filter((i) => syncableId(i.id)).map((i) => toLibraryRow(profileId, i));

export function fromLibraryRow(r: unknown): SyncLibraryItem | undefined {
  if (!isRecord(r)) return;
  const [id, kind, added, updatedAt] = [str(r.meta_id), count(r.kind), count(r.added_at), count(r.updated_at)];
  if (!id || kind === undefined || ![0, 1, REMOVED, REMOVED + 1].includes(kind) || added === undefined || updatedAt === undefined) return;
  const deleted = kind >= REMOVED;
  return { id, type: deleted ? "" : kind & SERIES ? "series" : "movie", name: "", poster: null, addedAt: Math.floor(updatedAt / 1000) === added ? updatedAt : added * 1000, deleted, updatedAt };
}

function oneEntryRow(list: Progress[]): Progress[] {
  const started = list.filter((p) => p.position > STARTED_S).reduce<Progress | undefined>((a, b) => (!a || b.updatedAt > a.updatedAt ? b : a), undefined);
  const resets = list.filter((p) => p.position === 0 && p.updatedAt > (started?.updatedAt ?? -1)).sort((a, b) => b.updatedAt - a.updatedAt);
  return started ? [started, ...resets] : resets;
}

export function toProgressRows(profileId: string, progress: Progress[], everyEpisode: boolean) {
  const titles = new Map<string, Progress[]>();
  for (const p of progress) if (syncableId(p.metaId)) titles.set(p.metaId, [...(titles.get(p.metaId) ?? []), p]);
  const rows = [];
  const unsent: string[] = [];
  const toPack = (ps: Progress[]): EntryToPack[] =>
    ps.map(({ videoId, season, episode, position, duration, updatedAt }) => ({ videoId, season, episode, position, duration, updatedAt }));
  for (const [metaId, list] of titles) {
    const sent = everyEpisode ? list : oneEntryRow(list);
    if (!sent.length) continue;
    const newest = sent.reduce((a, b) => (b.updatedAt > a.updatedAt ? b : a));
    let entries = toPack(sent);
    try {
      let packed = encodeEntries(metaId, entries);
      for (let n = sent.length - 1; !everyEpisode && packed.length > ONE_ENTRY_MAX && n > 0; n--) {
        entries = toPack(sent.slice(0, n));
        packed = encodeEntries(metaId, entries);
      }
      if (!everyEpisode && packed.length > ONE_ENTRY_MAX) {
        unsent.push(metaId);
        continue;
      }
      rows.push({ profile_id: profileId, meta_id: metaId, kind: newest.type === "series" ? SERIES : 0, entries: toHex(packed), updated_at: newestAt(entries) });
    } catch (e) {
      warnFailed("sync: packing a title's progress")(e);
      unsent.push(metaId);
    }
  }
  return { rows, unsent };
}

export function fromProgressRow(r: unknown): Progress[] | undefined {
  if (!isRecord(r)) return;
  const [metaId, kind, hex, updatedAt] = [str(r.meta_id), count(r.kind), str(r.entries), count(r.updated_at)];
  if (!metaId || (kind !== 0 && kind !== SERIES) || hex === undefined || !HEX_RE.test(hex) || updatedAt === undefined) return;
  const entries = decodeEntries(metaId, fromHex(hex), updatedAt);
  return entries?.filter((e) => (e.season ?? 0) <= U32_MAX && (e.episode ?? 0) <= U32_MAX).map((e) => ({ metaId, type: kind === SERIES ? "series" : "movie", name: "", ...e }));
}

export const toLinkRow = (profileId: string, l: AnimeLink) => ({
  profile_id: profileId, anilist: l.anilist, canonical: l.canonical, mal: l.mal ?? null, kitsu: l.kitsu ?? null, deleted: l.removed === true, updated_at: l.updatedAt,
});

export function fromLinkRow(r: unknown): AnimeLink | undefined {
  if (!isRecord(r)) return;
  const [canonical, anilist, mal, kitsu, updatedAt] = [str(r.canonical), count(r.anilist), count(r.mal), count(r.kitsu), count(r.updated_at)];
  if (canonical && anilist !== undefined && updatedAt !== undefined) {
    return { canonical, anilist, ...(mal !== undefined && { mal }), ...(kitsu !== undefined && { kitsu }), updatedAt, ...(r.deleted === true && { removed: true }) };
  }
}

export function fromPlaylistRow(r: unknown): RemotePlaylist | undefined {
  if (!isRecord(r)) return;
  const [id, name, items, updatedAt] = [str(r.id), str(r.name), str(r.items), count(r.updated_at)];
  if (id && name !== undefined && items !== undefined && HEX_RE.test(items) && updatedAt !== undefined) {
    return { id, name, items: fromHex(items), deleted: r.deleted === true, updatedAt };
  }
}

// --- Errors & Passkeys -------------------------------------------------------

const isMissingColumn = (e: PostgrestError) => e.code === "PGRST204" || e.code === "42703";
const isMissingSchema = (e: PostgrestError) => isMissingColumn(e) || e.code === "PGRST205" || e.code === "42P01";
const isMissingFunction = (e: { code: string }) => e.code === "PGRST202" || e.code === "42883";

export function subscribeChannel(
  ready: Promise<unknown>,
  c: Pick<RealtimeChannel, "subscribe">,
  isLive: () => boolean,
  cb: (status: string, err?: Error) => void,
  onErr: (e: Error) => void,
): Promise<void> {
  return ready.then(() => { if (isLive()) c.subscribe(cb); }).catch((e) => { if (isLive()) onErr(e as Error); });
}

export function serverKeepsEveryEpisode(
  ask: () => Promise<{ data: unknown; error: { code: string; message?: string } | null }>,
  now = Date.now,
  ttl = EVERY_EPISODE_TTL_MS,
): () => Promise<boolean> {
  let [keeps, askedAt] = [false, -Infinity];
  return async () => {
    if (now() - askedAt < ttl) return keeps;
    const { data, error } = await ask();
    if (!error || isMissingFunction(error)) { keeps = !error && data === true; askedAt = now(); }
    else if (askedAt === -Infinity) throw dbError(error as PostgrestError);
    return keeps;
  };
}

export const authenticators = (factors: readonly Factor[]): Authenticator[] =>
  factors.filter((f) => f.factor_type === "totp" && f.status === "verified").map((f, i) => ({ id: f.id, name: f.friendly_name || `Authenticator ${i + 1}` }));

export const useBrowserPasskeyHandoff = () => isDesktop && inShell;
export const passkeyHandoffUrl = (): string =>
  (import.meta.env.VITE_PASSKEY_HANDOFF_URL as string | undefined)?.trim() || (import.meta.env.DEV ? "http://localhost:1420/passkey.html" : "https://getpolar.app/passkey/");

async function handoffPasskey(mode: "register" | "authenticate", options: unknown, signal?: AbortSignal): Promise<Record<string, unknown>> {
  if (signal?.aborted) throw err("cancelled", PK_CANCELLED);
  const onAbort = () => void nativeCall<void>("passkey_handoff_cancel").catch(() => {});
  signal?.addEventListener("abort", onAbort, { once: true });
  try {
    const parsed: unknown = JSON.parse(await nativeCall<string>("passkey_handoff", { baseUrl: passkeyHandoffUrl(), mode, optionsJson: JSON.stringify(options) }));
    if (!isRecord(parsed)) throw err("unknown", "Passkey verification returned an invalid response.");
    return parsed;
  } catch (e) { throw passkeyError(e); } finally { signal?.removeEventListener("abort", onAbort); }
}

export const browserSupportsPasskeys = (): boolean =>
  typeof window !== "undefined" && window.isSecureContext !== false && typeof window.PublicKeyCredential === "function" &&
  typeof navigator?.credentials?.create === "function" && typeof navigator?.credentials?.get === "function";

type ErrorEntry = readonly [AccountErrorCode, string];
const errFrom = (table: Record<string, ErrorEntry>, key: string | undefined) => (key && table[key] ? err(table[key][0], table[key][1]) : null);
const mapErrors = (groups: [string | readonly string[], AccountErrorCode, string][]): Record<string, ErrorEntry> =>
  Object.fromEntries(groups.flatMap(([ks, code, msg]) => (typeof ks === "string" ? [ks] : ks).map((k) => [k, [code, msg] as const])));

const PK_CANCELLED = "Passkey request was cancelled.";
const PK_OFF = "Passkeys aren't turned on on this account server.";

const PK_ERRORS = mapErrors([
  [["cancelled", "ERROR_CEREMONY_ABORTED"], "cancelled", PK_CANCELLED],
  [["timeout", "webauthn_challenge_expired"], "invalid_code", "That passkey prompt timed out. Try again."],
  [["already_registered", "ERROR_AUTHENTICATOR_PREVIOUSLY_REGISTERED"], "unknown", "This device already has a passkey saved for this account."],
  [["ERROR_AUTHENTICATOR_MISSING_DISCOVERABLE_CREDENTIAL_SUPPORT", "ERROR_AUTHENTICATOR_MISSING_USER_VERIFICATION_SUPPORT", "ERROR_AUTHENTICATOR_NO_SUPPORTED_PUBKEYCREDPARAMS_ALG"], "not_set_up", "This device doesn't support passkeys."],
  [["webauthn_disabled", "passkey_disabled", "feature_disabled"], "not_set_up", PK_OFF],
  ["webauthn_credential_not_found", "invalid_code", "No account matched that passkey."],
]);

export function passkeyError(e: unknown, elapsedMs = 1000): AccountError {
  if (e instanceof AccountError) return e;
  console.warn("[passkey]", e);
  const rawMessage = isRecord(e) ? str(e.message) : typeof e === "string" ? e : undefined;
  if (rawMessage?.startsWith("passkey:")) {
    const reason = rawMessage.slice(8).trim();
    return errFrom(PK_ERRORS, reason) ?? err("unknown", reason || "Passkey verification didn't go through.");
  }
  if (isRecord(e) && "__isWebAuthnError" in e) {
    const [code, cause] = [str(e.code) ?? "", isRecord(e.cause) ? e.cause : null];
    const [causeName, msg] = [cause ? str(cause.name) : undefined, str(e.message) || (cause ? str(cause.message) : undefined) || ""];
    if (causeName === "AbortError" || (causeName === "NotAllowedError" && elapsedMs >= 500)) return err("cancelled", PK_CANCELLED);
    if (causeName === "NotAllowedError") {
      return isMac && isDesktop
        ? err("not_set_up", "Passkeys are blocked inside macOS's embedded webview (WKWebView). Test passkeys in a browser at http://localhost:1420, or wire native Apple AuthenticationServices.")
        : err("unknown", msg || "This browser blocked the passkey prompt.");
    }
    if (code === "ERROR_INVALID_DOMAIN" || code === "ERROR_INVALID_RP_ID") return err("not_set_up", msg || "Passkeys aren't configured for this app origin on the server.");
    return errFrom(PK_ERRORS, code) ?? err("unknown", msg || "Passkey verification didn't go through.");
  }
  if (isRecord(e)) {
    return errFrom(PK_ERRORS, str(e.code))
      ?? (count(e.status) === 404 ? err("not_set_up", PK_OFF) : e instanceof Error ? authError(e as unknown as AuthError) : err("unknown", "Something went wrong with your passkey. Try again."));
  }
  return err("unknown", "Something went wrong with your passkey. Try again.");
}

const AUTH_ERRORS = mapErrors([
  ["email_exists", "email_taken", "That email address is already used by another account."],
  ["mfa_verification_failed", "invalid_code", "That code is wrong. Check your authenticator app and try again."],
  ["mfa_challenge_expired", "invalid_code", "That took too long. Enter the newest code from your authenticator app."],
  [["mfa_totp_enroll_not_enabled", "mfa_totp_verify_not_enabled"], "not_set_up", "Two-step sign-in isn't turned on on this account server."],
  ["too_many_enrolled_mfa_factors", "unknown", "This account has as many authenticators as it can. Remove one first."],
  ["insufficient_aal", "unknown", "Enter a code from your authenticator app first."],
  ["mfa_factor_not_found", "unknown", "That authenticator isn't on the account any more. Close this and open it again."],
  [["email_address_invalid", "validation_failed"], "invalid_email", "Enter a valid email address."],
  [["otp_expired", "invalid_credentials"], "invalid_code", BAD_CODE_MSG],
  ["captcha_failed", "captcha_needed", "Confirm you're a person to get a code."],
  [["otp_disabled", "signup_disabled"], "unknown", "This server isn't taking sign-ins from this email. Ask whoever runs it to invite you."],
  [["over_email_send_rate_limit", "over_request_rate_limit"], "rate_limited", "Too many attempts. Try again in a few minutes."],
]);

export const authError = (e: AuthError): AccountError =>
  errFrom(AUTH_ERRORS, e.code) ??
  (e.name === "AuthRetryableFetchError" || e.status === 0 ? err("network", NETWORK_MSG) : err("unknown", e.message || "Something went wrong."));

const TV_ERRORS = mapErrors([
  ["invalid_code", "invalid_code", "That code is wrong or has expired. Check the code on the TV."],
  ["rate_limited", "rate_limited", "Too many attempts. Try again in a few minutes."],
  ["signed_out", "unknown", EXPIRED_DEVICE_MSG],
]);

export const tvSignInError = (name: string, status: number, code: string | undefined): AccountError =>
  errFrom(TV_ERRORS, code) ??
  (name === "FunctionsFetchError" || name === "FunctionsRelayError" ? err("network", NETWORK_MSG)
    : status === 404 ? err("not_set_up", "Signing in with a code isn't set up on this account server yet.")
    : err("unknown", "Something went wrong. Try again."));

const UNKNOWN_CODE = "No one has that friend code. Check it with your friend.";
const RAISED_ERRORS: Partial<Record<AccountErrorCode, string>> = {
  profile_limit: "An account can have up to 5 profiles.",
  playlist_limit: "A profile can have up to 100 playlists, and keeps up to 1,000 with the ones removed lately.",
  library_limit: "The account's library is full: up to 5,000 titles a profile and 10,000 an account.",
  progress_limit: "The account's watch history is full: up to 5,000 titles a profile and 10,000 an account.",
  anime_links_limit: "The account's anime choices are full: up to 5,000 a profile.",
  friend_code_unknown: UNKNOWN_CODE,
  friend_tries_limit: "Too many friend codes nobody has were tried. Try again in an hour.",
  friend_invite_limit: "That's a lot of invites at once. Try again in a few minutes.",
  friends_off: "Friends is off for this profile.",
  friend_self: "That's your own friend code.",
  friend_limit: "Friend lists are full at 50 friends (100 with requests and blocks), yours or theirs.",
  friend_requests_limit: "You have 20 requests waiting for an answer. Withdraw one to send another.",
};

export const dbError = (e: PostgrestError): AccountError =>
  e.code === "P0001" && e.message in RAISED_ERRORS ? err(e.message as AccountErrorCode, RAISED_ERRORS[e.message as AccountErrorCode]!)
  : e.code === "23514" && /profile_settings/.test(e.message) ? err("settings_too_large", "This profile's settings are too large to sync.")
  : isMissingSchema(e) ? err("not_set_up", e.message)
  : !e.code ? err("network", NETWORK_MSG)
  : err("unknown", e.message || "Something went wrong.");
