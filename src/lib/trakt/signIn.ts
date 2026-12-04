import { isRecord, str } from "../parse";
import { createDeviceCodeFlow, parseOAuthTokens, type DeviceCodeBase } from "../syncCore/oauth";
import { trakt, TRAKT_CLIENT_ID, traktRaw, TraktError, TraktSignedOut, type TraktAnswer, type TraktCaller } from "./api";
import type { TraktLink } from "./link";

export type DeviceCode = DeviceCodeBase;
export interface TraktTokens { token: string; refreshToken: string; expiresAt: number }
export type PollResult = { state: "allowed"; tokens: TraktTokens } | { state: "waiting"; slower?: boolean } | { state: "denied" | "expired" | "used" | "invalid" };

const POLL_STATUS: Record<number, PollResult> = { 400: { state: "waiting" }, 404: { state: "invalid" }, 409: { state: "used" }, 410: { state: "expired" }, 418: { state: "denied" }, 429: { state: "waiting", slower: true } };

const flow = createDeviceCodeFlow<DeviceCode, TraktTokens, PollResult, TraktLink, TraktCaller, TraktAnswer>({
  service: "Trakt", defaultClientId: TRAKT_CLIENT_ID,
  codePath: "/oauth/device/code", tokenPath: "/oauth/device/token", refreshPath: "/oauth/token", revokePath: "/oauth/revoke",
  codeOpts: { urlField: "verification_url", pageRe: /^https:\/\/(?:www\.)?trakt\.tv\/[A-Za-z0-9/_-]*$/, defaultPage: "https://trakt.tv/activate", defaultExpires: 600, minInterval: 1 },
  codeBody: (client_id) => ({ client_id }),
  pollBody: (code, client_id) => ({ code: code.deviceCode, client_id }),
  rawPost: (path, body, caller) => traktRaw("POST", path, body, caller),
  readTokens: (v, now) => { const p = parseOAuthTokens(v, now); return p && { token: p.token, refreshToken: p.refreshToken, expiresAt: p.expiresAt }; },
  mapPollError: (a) => POLL_STATUS[a.status] ?? (a.status >= 500 ? { state: "waiting" } : { state: "invalid" }),
  makeSignedOut: () => new TraktSignedOut(),
  makeError: (msg, a) => new TraktError(msg, a.status >= 200 && a.status < 300 ? 0 : a.status),
});

export const { readDeviceCode, startDeviceSignIn, readTokens, pollDeviceSignIn, waitForDeviceSignIn, refresh: refreshTrakt, revoke: revokeTrakt } = flow;

export async function traktViewer(caller: TraktCaller): Promise<{ slug: string; name: string }> {
  const body = await trakt("GET", "/users/settings", undefined, caller);
  const user = isRecord(body) && isRecord(body.user) ? body.user : {};
  const slug = (isRecord(user.ids) ? str(user.ids.slug) : undefined) ?? str(user.username);
  if (!slug) throw new TraktError("Trakt didn't say who signed in", 0);
  return { slug, name: str(user.name) || str(user.username) || slug };
}
