import { storeLocal } from "../errors";
import { isRecord, listOf, num, str, storedJson } from "../parse";
import { call } from "../platform/bridge";
import { callRelay, dedupById, envId, paginate, parseJson, readTs, spaceKey, unwrapApiAnswer } from "../syncCore/http";
import { ListError, SignedOut, type Caller, type EntryChange, type ListEntry, type ListStatus, type Relay, type RelayRequest, type Viewer } from "./entry";

const nativeRelay: Relay = (req) => call("mal_api", { ...req });
const STATUS_OUT: Record<ListStatus, string> = { CURRENT: "watching", PLANNING: "plan_to_watch", COMPLETED: "completed", PAUSED: "on_hold", DROPPED: "dropped", REPEATING: "completed" };
const STATUS_IN: Record<string, ListStatus> = { watching: "CURRENT", plan_to_watch: "PLANNING", completed: "COMPLETED", on_hold: "PAUSED", dropped: "DROPPED" };
const LIST_FIELDS = "list_status{status,score,num_episodes_watched,is_rewatching,num_times_rewatched,updated_at}";
const IMPORT_FIELDS = `${LIST_FIELDS},num_episodes,media_type,nsfw,alternative_titles,main_picture`;
const ignore404 = <T>(p: Promise<T>, fallback: T) => p.catch((e) => { if (e instanceof ListError && e.status === 404) return fallback; throw e; });

async function ask(req: Omit<RelayRequest, "token" | "query" | "form"> & Partial<RelayRequest>, { token, relay, signal }: Caller): Promise<unknown> {
  const { status, body } = await callRelay(() => (relay ?? nativeRelay)({ query: [], form: [], ...req, token }), "MyAnimeList", signal);
  return unwrapApiAnswer({ status, body: parseJson(body) }, () => new SignedOut("MyAnimeList"), (msg, a) => new ListError(msg, a.status === 403 ? 429 : a.status), "MyAnimeList", ["message", "error"]);
}

export function readMalStatus(v: unknown, animeId: number): ListEntry | undefined {
  const status = isRecord(v) ? STATUS_IN[str(v.status) ?? ""] : undefined;
  if (!isRecord(v) || !status || !Number.isSafeInteger(animeId) || animeId <= 0) return undefined;
  const updated = readTs(v.updated_at);
  return { id: animeId, mediaId: animeId, status: v.is_rewatching === true ? "REPEATING" : status, progress: num(v.num_episodes_watched) ?? 0, score: num(v.score) ?? 0, repeat: num(v.num_times_rewatched) ?? 0, updatedAt: Number.isFinite(updated) ? Math.floor(updated / 1000) : 0 };
}

export function readMalItem(v: unknown): ListEntry | undefined {
  if (!isRecord(v) || !isRecord(v.node)) return undefined;
  const { node } = v, entry = readMalStatus(v.list_status, num(node.id) ?? 0);
  if (!entry) return undefined;
  const alt = isRecord(node.alternative_titles) ? node.alternative_titles : {}, pic = isRecord(node.main_picture) ? node.main_picture : {}, type = str(node.media_type);
  return Object.assign(entry, { episodes: num(node.num_episodes) || null, isAdult: node.nsfw === "black", ...(type ? { format: type.toUpperCase() } : {}), title: str(alt.en) || str(node.title) || undefined, poster: str(pic.large) || str(pic.medium) || undefined });
}

export async function malViewer(caller: Caller): Promise<Viewer> {
  const me = await ask({ method: "GET", path: "users/@me" }, caller), id = isRecord(me) ? num(me.id) : undefined;
  if (!isRecord(me) || id === undefined) throw new Error("MyAnimeList didn't say who is signed in");
  return { id, name: str(me.name) ?? "", scoreFormat: "POINT_10", adult: false };
}

export const malEntryFor = (_userId: number, animeId: number, caller: Caller): Promise<ListEntry | null> =>
  ignore404(ask({ method: "GET", path: `anime/${animeId}`, query: [["fields", "my_list_status"]] }, caller).then((a) => (isRecord(a) && readMalStatus(a.my_list_status, animeId)) || null), null);

export function malForm(change: EntryChange): [string, string][] {
  const form: [string, string][] = [];
  if (change.status) form.push(["status", STATUS_OUT[change.status]], ["is_rewatching", String(change.status === "REPEATING")]);
  if (change.progress !== undefined) form.push(["num_watched_episodes", String(Math.max(0, Math.round(change.progress)))]);
  if (change.score !== undefined) form.push(["score", String(Math.min(10, Math.max(0, Math.round(change.score))))]);
  if (change.repeat !== undefined) form.push(["num_times_rewatched", String(Math.max(0, Math.round(change.repeat)))]);
  return form;
}

export async function malSaveEntry(animeId: number, change: EntryChange, caller: Caller): Promise<ListEntry> {
  const saved = readMalStatus(await ask({ method: "PATCH", path: `anime/${animeId}/my_list_status`, form: malForm(change) }, caller), animeId);
  if (!saved) throw new Error("MyAnimeList didn't return the saved entry");
  return saved;
}

export const malDeleteEntry = (animeId: number, caller: Caller): Promise<void> =>
  ignore404(ask({ method: "DELETE", path: `anime/${animeId}/my_list_status` }, caller).then(() => undefined), undefined);

const animeList = (query: [string, string][], caller: Caller) => ask({ method: "GET", path: "users/@me/animelist", query: [...query, ["nsfw", "true"]] }, caller);

export const malWholeList = async (_userId: number, caller: Caller): Promise<ListEntry[]> =>
  dedupById(await paginate(40, async (page) => {
    const list = await animeList([["fields", IMPORT_FIELDS], ["limit", "1000"], ["offset", String((page - 1) * 1000)]], caller);
    return isRecord(list) ? { items: listOf(list.data, readMalItem), more: isRecord(list.paging) && !!str(list.paging.next) } : { items: [], more: false };
  }));

export async function malChangedSince(_userId: number, since: number, caller: Caller): Promise<ListEntry[]> {
  const list = await animeList([["fields", LIST_FIELDS], ["sort", "list_updated_at"], ["limit", "50"]], caller);
  return listOf(isRecord(list) ? list.data : [], readMalItem).filter((e) => e.updatedAt > since);
}

export const MAL_CLIENT_ID = envId(import.meta.env.VITE_MAL_CLIENT_ID);
export const malSignInReady = (clientId = MAL_CLIENT_ID) => /^[A-Za-z0-9]{8,64}$/.test(clientId);
export const MAL_REDIRECT = "http://localhost/polarity-mal-sign-in";
export const MAL_REFRESH_LIFE = 30 * 24 * 60 * 60_000;
export interface MalTokens { token: string; expiresAt: number; refreshToken: string; refreshBy: number }
export type TokenRelay = (form: [string, string][]) => Promise<{ status: number; body: string }>;
export interface MalSignInDeps { storage: Pick<Storage, "getItem" | "removeItem">; now: number; relay?: TokenRelay; clientId?: string }

const nativeTokenRelay: TokenRelay = (form) => call("mal_token", { form });
export const pendingKey = spaceKey("polar.lists.pending.mal");
const VERIFIER_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~", CODE = /^[A-Za-z0-9._~-]{8,4096}$/;

export const randomCode = (length: number, random: (n: number) => Uint8Array = (n) => crypto.getRandomValues(new Uint8Array(n))): string =>
  Array.from(random(length), (b) => VERIFIER_CHARS[b % VERIFIER_CHARS.length]).join("");

export function startMalSignIn(
  space: string | null,
  { storage = localStorage, now = Date.now(), clientId = MAL_CLIENT_ID, random }: { storage?: Pick<Storage, "setItem">; now?: number; clientId?: string; random?: (n: number) => Uint8Array } = {},
): string | null {
  if (!malSignInReady(clientId)) return null;
  const [verifier, state] = [randomCode(96, random), randomCode(24, random)];
  storeLocal(pendingKey(space), JSON.stringify({ verifier, state, at: now }), storage);
  return `https://myanimelist.net/v1/oauth2/authorize?${new URLSearchParams({ response_type: "code", client_id: clientId, code_challenge: verifier, code_challenge_method: "plain", state, redirect_uri: MAL_REDIRECT })}`;
}

export function readMalCode(text: string, state: string): string | null {
  const s = text.trim();
  if (!s || s.length > 8192) return null;
  if (!s.includes("code=")) return CODE.test(s) ? s : null;
  const params = new URLSearchParams(s.slice(s.indexOf("?") + 1).split("#")[0]), code = params.get("code"), said = params.get("state");
  return code && CODE.test(code) && (said === null || said === state) ? code : null;
}

export function readTokens(body: string, now: number): MalTokens | null {
  const v = parseJson(body);
  if (!isRecord(v)) return null;
  const [token, refreshToken, expiresIn] = [str(v.access_token), str(v.refresh_token), num(v.expires_in)];
  if (!token || !refreshToken || token.length > 4096 || refreshToken.length > 4096) return null;
  return { token, refreshToken, expiresAt: now + (expiresIn && expiresIn > 0 ? expiresIn * 1000 : 60 * 60_000), refreshBy: now + MAL_REFRESH_LIFE };
}

export class NoPendingSignIn extends Error { constructor() { super("No MyAnimeList sign-in is waiting for a code"); this.name = "NoPendingSignIn"; } }

async function trade(form: [string, string][], relay: TokenRelay, now: number): Promise<MalTokens> {
  const answer = await callRelay(() => relay(form), "MyAnimeList");
  if (answer.status === 400 || answer.status === 401) throw new SignedOut("MyAnimeList");
  const tokens = answer.status === 200 ? readTokens(answer.body, now) : null;
  if (!tokens) throw new Error(`MyAnimeList answered ${answer.status}`);
  return tokens;
}

export async function finishMalSignIn(space: string | null, pasted: string, deps: MalSignInDeps): Promise<MalTokens | null> {
  const v = storedJson(deps.storage, pendingKey(space));
  const [verifier, state, at] = isRecord(v) ? [str(v.verifier), str(v.state), num(v.at)] : [];
  if (!verifier || !state || at === undefined || deps.now - at >= 30 * 60_000) throw new NoPendingSignIn();
  const code = readMalCode(pasted, state);
  if (!code) return null;
  const tokens = await trade(
    [["client_id", deps.clientId ?? MAL_CLIENT_ID], ["grant_type", "authorization_code"], ["code", code], ["code_verifier", verifier], ["redirect_uri", MAL_REDIRECT]],
    deps.relay ?? nativeTokenRelay, deps.now,
  );
  deps.storage.removeItem(pendingKey(space));
  return tokens;
}

export const refreshMal = (refreshToken: string, now: number, relay: TokenRelay = nativeTokenRelay, clientId = MAL_CLIENT_ID): Promise<MalTokens> =>
  trade([["client_id", clientId], ["grant_type", "refresh_token"], ["refresh_token", refreshToken]], relay, now);
