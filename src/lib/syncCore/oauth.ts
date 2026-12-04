import { isRecord, num, str } from "../parse";
import { TOKEN_RE } from "./http";

export interface DeviceCodeBase { deviceCode: string; userCode: string; verificationUrl: string; expiresAt: number; interval: number }
type TokensBase = { token: string; refreshToken: string; expiresAt: number };
const USER_CODE_RE = /^[A-Za-z0-9-]{4,16}$/;

export function parseOAuthTokens(v: unknown, now: number, fallbackRefresh?: string) {
  if (!isRecord(v)) return undefined;
  const [token, refreshToken] = [str(v.access_token), str(v.refresh_token) ?? fallbackRefresh];
  if (!token || !refreshToken || !TOKEN_RE.test(token) || !TOKEN_RE.test(refreshToken)) return undefined;
  const life = Math.min(Math.max(num(v.expires_in) ?? 7 * 86_400, 60), 365 * 86_400);
  return { token, refreshToken, expiresAt: now + life * 1000, raw: v };
}

const abortableSleep = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((go, stop) => { const t = setTimeout(go, ms); signal?.addEventListener("abort", () => (clearTimeout(t), stop(signal.reason)), { once: true }); });

export function createDeviceCodeFlow<
  Code extends DeviceCodeBase, Tokens extends TokensBase, Poll extends { state: string; slower?: boolean },
  Link extends TokensBase, Caller extends { clientId?: string; signal?: AbortSignal }, Answer extends { status: number; body: unknown },
>(cfg: {
  service: string; defaultClientId: string; codePath: string; tokenPath: string; refreshPath?: string; revokePath: string;
  codeOpts: { urlField: string; pageRe: RegExp; defaultPage: string; defaultExpires: number; minInterval: number; rejectQueryInUrl?: boolean; completeField?: string };
  codeBody: (clientId: string) => Record<string, string>; pollBody: (code: Code, clientId: string) => Record<string, string>;
  rawPost: (path: string, body: Record<string, string>, caller: Caller) => Promise<Answer>;
  readTokens: (v: unknown, now: number, fallbackRefresh?: string) => Tokens | undefined;
  mapPollError: (answer: Answer) => Poll; isRefreshBusy?: (answer: Answer) => boolean;
  makeSignedOut: () => Error; makeError: (message: string, answer: Answer) => Error; applyTokens?: (link: Link, tokens: Tokens) => Link;
}) {
  const clientOf = (caller: Pick<Caller, "clientId">) => caller.clientId ?? cfg.defaultClientId, { codeOpts: o } = cfg;

  const readDeviceCode = (v: unknown, now: number): Code | undefined => {
    if (!isRecord(v)) return undefined;
    const [deviceCode, userCode] = [str(v.device_code), str(v.user_code)];
    if (!deviceCode || !userCode || !USER_CODE_RE.test(userCode)) return undefined;
    const url = str(v[o.urlField]) ?? "", complete = o.completeField ? (str(v[o.completeField]) ?? "") : "";
    const expiresIn = Math.min(Math.max(num(v.expires_in) ?? o.defaultExpires, 1), 1800);
    const interval = Math.min(Math.max(num(v.interval) ?? 5, o.minInterval), 30) * 1000;
    return {
      deviceCode, userCode, expiresAt: now + expiresIn * 1000, interval,
      verificationUrl: o.pageRe.test(url) && (!o.rejectQueryInUrl || !url.includes("?")) ? url : o.defaultPage,
      ...(complete && o.pageRe.test(complete) && complete.endsWith(`?user_code=${userCode}`) ? { completeUrl: complete } : {}),
    } as unknown as Code;
  };

  const startDeviceSignIn = async (caller = {} as Caller & { now?: number }): Promise<Code> => {
    const answer = await cfg.rawPost(cfg.codePath, cfg.codeBody(clientOf(caller)), { ...caller, token: undefined });
    const code = answer.status >= 200 && answer.status < 300 ? readDeviceCode(answer.body, caller.now ?? Date.now()) : undefined;
    if (!code) throw cfg.makeError(`${cfg.service} didn't give a code`, answer);
    return code;
  };

  const pollDeviceSignIn = async (code: Code, caller = {} as Caller & { now?: number }): Promise<Poll> => {
    const now = caller.now ?? Date.now();
    if (now >= code.expiresAt) return { state: "expired" } as Poll;
    const answer = await cfg.rawPost(cfg.tokenPath, cfg.pollBody(code, clientOf(caller)), { ...caller, token: undefined });
    if (answer.status !== 200) return cfg.mapPollError(answer);
    const tokens = cfg.readTokens(answer.body, now);
    return (tokens ? { state: "allowed", tokens } : { state: "invalid" }) as Poll;
  };

  const waitForDeviceSignIn = async (
    code: Code, { signal, sleep = abortableSleep, now = Date.now, ...caller } = {} as Omit<Caller, "token"> & { sleep?: (ms: number, signal?: AbortSignal) => Promise<void>; now?: () => number },
  ): Promise<Exclude<Poll, { state: "waiting" }>> => {
    for (let interval = code.interval; ;) {
      await sleep(interval, signal);
      if (signal?.aborted) throw signal.reason;
      let result: Poll;
      try { result = await pollDeviceSignIn(code, { ...(caller as unknown as Caller), signal, now: now() }); } catch (e) {
        if (signal?.aborted) throw e;
        if (now() >= code.expiresAt) return { state: "expired" } as Exclude<Poll, { state: "waiting" }>;
        continue;
      }
      if (result.state !== "waiting") return result as Exclude<Poll, { state: "waiting" }>;
      if (result.slower) interval = Math.min(interval + 5000, 60_000);
    }
  };

  const refresh = async (link: Link, caller = {} as Omit<Caller, "token"> & { now?: number }): Promise<Link> => {
    const answer = await cfg.rawPost(cfg.refreshPath ?? cfg.tokenPath, { grant_type: "refresh_token", client_id: clientOf(caller), refresh_token: link.refreshToken }, caller as unknown as Caller);
    if (answer.status === 400 || answer.status === 401) {
      if (cfg.isRefreshBusy?.(answer)) throw cfg.makeError(`${cfg.service} is busy`, answer);
      throw cfg.makeSignedOut();
    }
    if (answer.status < 200 || answer.status >= 300) throw cfg.makeError(`${cfg.service} answered ${answer.status}`, answer);
    const tokens = cfg.readTokens(answer.body, caller.now ?? Date.now(), link.refreshToken);
    if (!tokens) throw cfg.makeSignedOut();
    return cfg.applyTokens ? cfg.applyTokens(link, tokens) : { ...link, ...tokens };
  };

  const revoke = async (token: string, caller = {} as Omit<Caller, "token">): Promise<void> =>
    void (await cfg.rawPost(cfg.revokePath, { client_id: clientOf(caller), token }, caller as unknown as Caller).catch(() => undefined));

  return { readDeviceCode, startDeviceSignIn, readTokens: cfg.readTokens, pollDeviceSignIn, waitForDeviceSignIn, refresh, revoke };
}
