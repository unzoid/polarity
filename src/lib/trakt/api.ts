import { limitedFetch, Limiter, PRIORITY, realClock } from "../net/limiter";
import { ApiError, bearerHeader, envId, isHttpOffline, parseJson, SignedOutError, unwrapApiAnswer, type BaseCaller } from "../syncCore/http";

export const TRAKT_API_URL = "https://api.trakt.tv";
export const TRAKT_CLIENT_ID = envId(import.meta.env.VITE_TRAKT_CLIENT_ID);
export const traktReady = (clientId = TRAKT_CLIENT_ID) => /^[0-9a-f]{64}$/i.test(clientId);

export const traktReads = new Limiter({ burst: 20, perMinute: 90, retries: 1, defaultWait: 30_000, maxWait: 5 * 60_000 });
export const traktWrites = new Limiter({ burst: 1, perMinute: 60, retries: 1, defaultWait: 2_000, maxWait: 60_000 });

export class TraktSignedOut extends SignedOutError { constructor() { super("Trakt", "TraktSignedOut"); } }
export class TraktError extends ApiError { constructor(message: string, status: number) { super(message, status, "TraktError"); } }

export type TraktCaller = BaseCaller;
export type Method = "GET" | "POST" | "DELETE";
export interface TraktAnswer { status: number; body: unknown; headers: Headers }

export async function traktRaw(method: Method, path: string, body: unknown, caller: TraktCaller = {}): Promise<TraktAnswer> {
  const headers: Record<string, string> = { "Content-Type": "application/json", "trakt-api-version": "2", "trakt-api-key": caller.clientId ?? TRAKT_CLIENT_ID, ...bearerHeader(caller.token) };
  const res = await limitedFetch(
    caller.limiter ?? (method === "GET" || path.startsWith("/oauth/") ? traktReads : traktWrites),
    `${TRAKT_API_URL}${path}`,
    { method, headers, body: body === undefined ? undefined : JSON.stringify(body), signal: caller.signal },
    { fetch: caller.fetch, clock: caller.clock ?? realClock, priority: caller.priority ?? PRIORITY.background },
  );
  return { status: res.status, body: parseJson(await res.text()), headers: res.headers };
}

export const trakt = async (method: Method, path: string, body: unknown, caller: TraktCaller): Promise<unknown> =>
  unwrapApiAnswer(await traktRaw(method, path, body, caller), () => new TraktSignedOut(), (msg, a) => new TraktError(msg, a.status), "Trakt");

export const traktOffline = (e: unknown): boolean => isHttpOffline(e, TraktError);
