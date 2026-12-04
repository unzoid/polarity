/** Pure TV sign-in helpers: code validation/formatting, device labels, and approval polling. */
import type { Os } from "../platform/device";
import type { FormFactor } from "../platform/formFactor";

export const TV_CODE_ALPHABET = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
export const TV_CODE_LENGTH = 8;
export const TV_POLL_MS = 3000;

export const normalizeTvCode = (typed: string) => typed.toUpperCase().replace(/[^A-Z0-9]/g, "");
export const isTvCode = (typed: string) => {
  const code = normalizeTvCode(typed);
  return code.length === TV_CODE_LENGTH && [...code].every((c) => TV_CODE_ALPHABET.includes(c));
};
export const formatTvCode = (typed: string) => {
  const code = normalizeTvCode(typed).slice(0, TV_CODE_LENGTH);
  return code.length > 4 ? `${code.slice(0, 4)}-${code.slice(4)}` : code;
};

const OS_LABEL: Record<Os, string> = { macos: "Mac", windows: "Windows PC", linux: "Linux computer", android: "Android device", ios: "iPad" };
export const deviceLabel = (os: Os, form: FormFactor, tvDevice: boolean): string =>
  tvDevice ? (os === "android" ? "Android TV" : "TV")
  : form === "phone" ? (os === "ios" ? "iPhone" : "Android phone")
  : form === "tablet" ? (os === "ios" ? "iPad" : "Android tablet")
  : OS_LABEL[os];

export interface TvSignInRequest { code: string; poll: string; expiresAt: number; }
export type TvClaim = { state: "pending" | "denied" | "expired" } | { state: "approved"; tokenHash: string };
export type TvWaitResult = "approved" | "denied" | "expired" | "stopped";

export async function waitForApproval(
  request: TvSignInRequest,
  { claim, onApproved, signal, now = Date.now, sleep = (ms) => new Promise((r) => setTimeout(r, ms)) }: {
    claim: (poll: string) => Promise<TvClaim>;
    onApproved: (tokenHash: string) => Promise<void>;
    signal: AbortSignal;
    now?: () => number;
    sleep?: (ms: number) => Promise<unknown>;
  },
): Promise<TvWaitResult> {
  while (!signal.aborted) {
    await sleep(TV_POLL_MS);
    if (signal.aborted) break;
    if (now() > request.expiresAt + 2 * TV_POLL_MS) return "expired";
    const answer = await claim(request.poll).catch(() => null);
    if (signal.aborted) break;
    if (!answer || answer.state === "pending") continue;
    if (answer.state !== "approved") return answer.state;
    await onApproved(answer.tokenHash);
    return "approved";
  }
  return "stopped";
}
