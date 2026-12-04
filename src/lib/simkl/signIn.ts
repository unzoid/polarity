import { isRecord, num, str } from "../parse";
import { createDeviceCodeFlow, parseOAuthTokens, type DeviceCodeBase } from "../syncCore/oauth";
import { simkl, SIMKL_CLIENT_ID, simklRaw, SimklError, SimklSignedOut, type SimklAnswer, type SimklCaller } from "./api";
import type { SimklLink } from "./link";

export interface DeviceCode extends DeviceCodeBase { completeUrl?: string }
export const SIMKL_SCOPE = "media:read media:write";
export interface SimklTokens { token: string; refreshToken: string; expiresAt: number; canWrite: boolean }
export type PollResult = { state: "allowed"; tokens: SimklTokens } | { state: "waiting"; slower?: boolean } | { state: "expired" | "invalid" };

const POLL_CODES: Record<string, PollResult> = { authorization_pending: { state: "waiting" }, slow_down: { state: "waiting", slower: true }, expired_token: { state: "expired" } };

const flow = createDeviceCodeFlow<DeviceCode, SimklTokens, PollResult, SimklLink, SimklCaller, SimklAnswer>({
  service: "Simkl", defaultClientId: SIMKL_CLIENT_ID,
  codePath: "/oauth2/device", tokenPath: "/oauth2/token", revokePath: "/oauth2/revoke",
  codeOpts: {
    urlField: "verification_uri", completeField: "verification_uri_complete", rejectQueryInUrl: true,
    pageRe: /^https:\/\/(?:www\.)?simkl\.com\/[A-Za-z0-9/_-]*(?:\?user_code=[A-Za-z0-9-]{4,16})?$/,
    defaultPage: "https://simkl.com/pin", defaultExpires: 900, minInterval: 5,
  },
  codeBody: (client_id) => ({ client_id, scope: SIMKL_SCOPE }),
  pollBody: (code, client_id) => ({ grant_type: "urn:ietf:params:oauth:grant-type:device_code", client_id, device_code: code.deviceCode }),
  rawPost: (path, body, caller) => simklRaw("POST", path, body, caller, { form: true }),
  readTokens: (v, now, fallback) => {
    const p = parseOAuthTokens(v, now, fallback);
    return p ? { token: p.token, refreshToken: p.refreshToken, expiresAt: p.expiresAt, canWrite: (str(p.raw.scope) ?? "").split(/\s+/).includes("media:write") } : undefined;
  },
  mapPollError: (a) => (a.code && POLL_CODES[a.code]) || (a.status === 429 && a.code !== "user_limit_exceeded" ? { state: "waiting", slower: true } : a.status >= 500 ? { state: "waiting" } : { state: "invalid" }),
  isRefreshBusy: (a) => a.code?.toUpperCase() === "RATE_LIMIT",
  makeSignedOut: () => new SimklSignedOut(),
  makeError: (msg, a) => new SimklError(msg, a.status, a.code),
  applyTokens: (link, { canWrite: _, ...fresh }) => ({ ...link, ...fresh }),
});

export const { readDeviceCode, startDeviceSignIn, readTokens, pollDeviceSignIn, waitForDeviceSignIn, refresh: refreshSimkl, revoke: revokeSimkl } = flow;

export async function simklViewer(caller: SimklCaller): Promise<{ account: number; name: string }> {
  const body = await simkl("GET", "/users/settings", undefined, caller);
  const user = isRecord(body) && isRecord(body.user) ? body.user : {};
  const account = isRecord(body) && isRecord(body.account) ? num(body.account.id) : undefined;
  if (account === undefined) throw new SimklError("Simkl didn't say who signed in", 0);
  return { account, name: str(user.name)?.trim() || `Simkl ${account}` };
}
