import { concurrency, Limiter, PRIORITY, realClock, retryAfter } from "../net/limiter";
import { isRecord, str } from "../parse";
import { ApiError, bearerHeader, envId, isHttpOffline, parseJson, SignedOutError, unwrapApiAnswer, type BaseCaller } from "../syncCore/http";
import { appVersion } from "../updater";

export const SIMKL_API_URL = "https://api.simkl.com";
export const SIMKL_CLIENT_ID = envId(import.meta.env.VITE_SIMKL_CLIENT_ID);
export const simklReady = (clientId = SIMKL_CLIENT_ID) => /^[A-Za-z0-9_-]{16,128}$/.test(clientId);
export const APP_NAME = "polarity";
export const QUOTA_RESERVE = 50;

export const simklReads = new Limiter({ burst: 5, perMinute: 120, retries: 0, defaultWait: 1_000, maxWait: 60_000 });
export const simklWrites = new Limiter({ burst: 1, perMinute: 60, retries: 0, defaultWait: 1_000, maxWait: 60_000 });
const oneAtATime = concurrency(1);

export class SimklSignedOut extends SignedOutError { constructor() { super("Simkl", "SimklSignedOut"); } }
export class SimklError extends ApiError { constructor(message: string, status: number, code?: string) { super(message, status, "SimklError", code); } }
export class SimklQuota { remaining: number | undefined; blockedUntil = 0; }
export const simklQuota = new SimklQuota();
export const simklQuotaLow = (now = Date.now(), quota = simklQuota): boolean => now < quota.blockedUntil || (quota.remaining !== undefined && quota.remaining < QUOTA_RESERVE);

export interface SimklCaller extends BaseCaller { version?: string; quota?: SimklQuota }
export type Method = "GET" | "POST";
export interface SimklAnswer { status: number; body: unknown; code?: string }

let version: Promise<string> | undefined;
const versionOf = (caller: SimklCaller) => (caller.version ? Promise.resolve(caller.version) : (version ??= appVersion().catch(() => "dev")));
export const simklAppVersion = () => versionOf({});

export function simklUrl(path: string, clientId: string, appVer: string, query: Record<string, string> = {}): string {
  const url = new URL(`${SIMKL_API_URL}${path}`);
  for (const [k, v] of Object.entries({ ...query, client_id: clientId, "app-name": APP_NAME, "app-version": appVer })) url.searchParams.set(k, v);
  return url.toString();
}

export async function simklRaw(
  method: Method, path: string, body: unknown, caller: SimklCaller = {},
  { form = false, query }: { form?: boolean; query?: Record<string, string> } = {},
): Promise<SimklAnswer> {
  const clock = caller.clock ?? realClock, quota = caller.quota ?? simklQuota;
  if (clock.now() < quota.blockedUntil) return { status: 429, body: null, code: "user_limit_exceeded" };
  const url = simklUrl(path, caller.clientId ?? SIMKL_CLIENT_ID, await versionOf(caller), query);
  const headers: Record<string, string> = bearerHeader(caller.token);
  const payload = body === undefined ? undefined : ((headers["Content-Type"] = form ? "application/x-www-form-urlencoded" : "application/json"), form ? new URLSearchParams(body as Record<string, string>).toString() : JSON.stringify(body));
  const limiter = caller.limiter ?? (method === "GET" || path.startsWith("/oauth2/") ? simklReads : simklWrites);
  for (let attempt = 0; ; attempt++) {
    await limiter.take(caller.signal, caller.priority ?? PRIORITY.background);
    const res = await oneAtATime(() => (caller.fetch ?? fetch)(url, { method, headers, body: payload, signal: caller.signal }));
    const remaining = Number(res.headers.get("X-RateLimit-Remaining") ?? NaN);
    if (Number.isFinite(remaining)) quota.remaining = remaining;
    const json = parseJson(await res.text()), code = isRecord(json) ? str(json.error) : undefined;
    if (res.status === 429 && code === "user_limit_exceeded") quota.blockedUntil = clock.now() + Math.min(retryAfter(res.headers.get("Retry-After"), clock.now()) ?? 3_600_000, 86_400_000);
    if (attempt === 0 && ((res.status === 429 && code !== "user_limit_exceeded") || (res.status === 400 && code?.toUpperCase() === "RATE_LIMIT"))) { await clock.sleep(1_100, caller.signal); continue; }
    return { status: res.status, body: json, code };
  }
}

export const simkl = async (method: Method, path: string, body: unknown, caller: SimklCaller, query?: Record<string, string>): Promise<unknown> =>
  unwrapApiAnswer(await simklRaw(method, path, body, caller, { query }), () => new SimklSignedOut(), (msg, a) => new SimklError(msg, a.status, a.code), "Simkl", ["error_description", "message", "error"]);
export const simklOffline = (e: unknown): boolean => isHttpOffline(e, SimklError);
