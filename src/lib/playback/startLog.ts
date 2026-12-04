/** Redacted start-up log for the player loading screen and "Copy details". */
import type { Stream } from "../types";

export type StartStage = "sources" | "link" | "server" | "peers" | "player";
export type StepTone = "info" | "ok" | "warn" | "fail";
export interface StartStep { at: number; text: string; tone: StepTone; stage?: StartStage }

export function filterBoilerplateSteps(steps: readonly StartStep[], threshold = 0.3): StartStep[] {
  if (steps.length < 6) return [...steps];
  const keyOf = (s: StartStep) => `${s.stage ?? ""}|${s.tone}|${s.text}`;
  const counts = new Map<string, number>();
  for (const s of steps) counts.set(keyOf(s), (counts.get(keyOf(s)) ?? 0) + 1);
  const noisy = new Set([...counts].filter(([, c]) => c >= 3 && c / steps.length > threshold).map(([k]) => k));
  if (!noisy.size) return [...steps];

  const out: StartStep[] = [];
  const seen = new Map<string, number>();
  for (const s of steps) {
    const key = keyOf(s);
    if (!noisy.has(key)) { out.push(s); continue; }
    const n = (seen.get(key) ?? 0) + 1;
    seen.set(key, n);
    const total = counts.get(key)!;
    if (n === 1) out.push(s);
    else if (n === total) out.push({ ...s, text: `${s.text} (repeated ${total}× total)` });
  }
  return out;
}

export type ProbeEvent =
  | { kind: "request"; host: string; attempt: number }
  | { kind: "redirect"; from: string; to: string; status: number; ms: number }
  | { kind: "response"; host: string; status: number; reason?: string | null; contentType?: string | null; container?: string | null; size?: number | null; ms: number }
  | { kind: "retry"; afterMs: number }
  | { kind: "unreachable"; host: string; error: string; ms: number }
  | { kind: "skipped"; reason: string };

export const STAGE_LABEL: Record<StartStage, string> = {
  sources: "finding sources (your add-ons)", link: "preparing the link",
  server: "the source's server", peers: "the torrent's peers", player: "the player",
};

export const URL_RE = /\b[a-z][a-z0-9+.-]*:\/\/[^\s"'<>()]+/gi;
export const HOME_RE = /(?:\/home\/|\/Users\/|[A-Za-z]:\\Users\\)[^\s/\\"']+/g;
export const isLoopbackHost = (host: string) => host === "localhost" || host === "127.0.0.1" || host === "::1";

export function isPrivateAddress(host: string) {
  const v4 = host.match(/^(\d+)\.(\d+)\.\d+\.\d+$/);
  if (v4) {
    const [a, b] = [Number(v4[1]), Number(v4[2])];
    return a === 10 || a === 127 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254);
  }
  return /^(fc|fd|fe[89ab])[0-9a-f]*:/i.test(host);
}

export function hostOf(url: string): string {
  let u: URL;
  try { u = new URL(url); } catch { return "a link"; }
  if (u.protocol === "file:") return "a file on this computer";
  const host = u.hostname.replace(/^\[|\]$/g, "");
  if (isLoopbackHost(host)) return "this computer";
  if (isPrivateAddress(host)) return "a device on your network";
  return u.port ? `${host}:${u.port}` : host;
}

export const redact = (text: string): string => text.replace(URL_RE, (u) => `<${hostOf(u)}>`).replace(HOME_RE, "~");
export const formatMs = (ms: number) => (ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(1)} s`);

export function formatBytes(n: number) {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i === 0 ? n : n.toFixed(n < 10 ? 1 : 0)} ${units[i]}`;
}

const ORDINAL = ["", "1st", "2nd", "3rd"];

export function describeProbe(e: ProbeEvent): Omit<StartStep, "at"> {
  const step = (text: string, tone: StepTone): Omit<StartStep, "at"> => ({ text, tone, stage: "server" });
  switch (e.kind) {
    case "request": return step(e.attempt > 1 ? `Asking ${e.host} again (${ORDINAL[e.attempt] ?? `${e.attempt}th`} try)` : `Contacting ${e.host}`, "info");
    case "redirect": return step(`${e.status}: sent on from ${e.from} to ${e.to} (${formatMs(e.ms)})`, "info");
    case "response": {
      const parts = [
        `${e.status}${e.reason ? ` ${e.reason}` : ""} from ${e.host}`,
        e.contentType,
        e.container && (!e.contentType || !e.contentType.includes(e.container.split(" ")[0])) && `sniffed ${e.container}`,
        e.size != null && formatBytes(e.size),
        formatMs(e.ms),
      ].filter(Boolean);
      return step(parts.join(" · "), e.status >= 200 && e.status < 300 ? "ok" : "warn");
    }
    case "retry": return step(`Link not ready yet, waiting ${formatMs(e.afterMs)}`, "warn");
    case "unreachable": return step(`No answer from ${e.host} (${e.error}, ${formatMs(e.ms)}); the player tries it anyway`, "warn");
    case "skipped": return step(`Not checked: ${e.reason}`, "info");
  }
}

export function describeStream(stream: Stream, url?: string): string {
  const link = url ?? stream.url;
  if (!link) {
    if (stream.infoHash) return "a torrent from your add-on (played by the built-in engine)";
    if (stream.ytId) return "a YouTube video (opens outside the player)";
    return stream.externalUrl ? `a page on ${hostOf(stream.externalUrl)} (opens outside the player)` : "no playable link";
  }
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(link)) return "a downloaded file";
  let path = "";
  try { path = new URL(link).pathname.toLowerCase(); } catch { /* hostOf says "a link" */ }
  const ext = path.match(/\.([a-z0-9]{2,4})$/)?.[1];
  const kind = ext === "m3u8" || path.includes("m3u8") ? "HLS stream" : ext === "mpd" ? "DASH stream" : ext ? `direct file (.${ext})` : "direct link";
  return `${kind} on ${hostOf(link)}`;
}

export const failedStage = (steps: StartStep[]): StartStage | undefined =>
  ([...steps].reverse().find((s) => s.tone === "fail") ?? steps[steps.length - 1])?.stage;

const TLS_ERROR_RE = /\b(tls|ssl|x509|cert(?:ificate)?|handshake|mbedtls|gnutls|verify(?:_peer)?)\b/i;

export const isSplitBrainTls = (steps: readonly StartStep[], outcome: string): boolean =>
  steps.some((s) => s.stage === "server" && s.tone === "ok") &&
  (TLS_ERROR_RE.test(outcome) || steps.some((s) => s.stage === "player" && s.tone === "fail" && TLS_ERROR_RE.test(s.text)));

const TONE_MARK: Record<StepTone, string> = { info: "  ", ok: "✓ ", warn: "! ", fail: "✗ " };

export function formatReport(
  steps: StartStep[],
  info: { app: string; platform: string; backend: string; outcome: string; stage?: StartStage },
): string {
  return redact([
    `Polarity ${info.app} · ${info.platform} · player: ${info.backend}`,
    `Result: ${info.outcome}${info.stage ? ` (at ${STAGE_LABEL[info.stage]})` : ""}`,
    ...(isSplitBrainTls(steps, info.outcome) ? ["Diagnosis: split-brain TLS (rustls link check succeeded, player TLS verification failed)"] : []),
    "",
    ...filterBoilerplateSteps(steps).map((s) => `${`+${(s.at / 1000).toFixed(2)}s`.padStart(8)}  ${TONE_MARK[s.tone]}${s.text}`),
  ].join("\n"));
}

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;
export const noneFound = (asked: number) => `No sources from the ${plural(asked, "add-on")} asked`;
export const askedLine = (asked: string[], ids: string[]) =>
  asked.length ? `Asked ${plural(asked.length, "add-on")} (${asked.join(", ")}) for ${ids.join(", ")}` : `None of your add-ons serves ${ids.join(", ")}, so none was asked`;

export function noSources(r: { asked?: number; answered?: number; found: number; filtered: number }): { reason: string; settings?: "sources" | "addons" } {
  if (r.found && r.filtered >= r.found) return { reason: "Your source filters left out every source.", settings: "sources" };
  if (!r.asked) return { reason: "No sources found. Install a stream add-on in Settings.", settings: "addons" };
  return { reason: r.answered ? "Your add-ons found no sources for this." : "None of your add-ons answered. Try again in a moment." };
}
