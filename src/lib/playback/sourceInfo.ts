/**
 * Source inspection panel (#229) with unconditional redaction of credentials, query values,
 * secret path segments, headers, home folders, and local/LAN addresses.
 */
import { formatBytes } from "../format";
import { isKitsuId } from "../anime/kitsu";
import { languageLabel, matches, NO_FILTER, SORTS, TAG_LABELS, tagsOf, type SourceFilter } from "./sources";
import { explainDifference, scoreOne, type Match } from "./bestMatch";
import { HOME_RE, isLoopbackHost, isPrivateAddress, URL_RE } from "./startLog";
import type { RankedStream, SourceSort } from "../types";

export const MASK = "•••";

const UUID_RE = /\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi;
const RUN_RE = /[A-Za-z0-9+/=~%]{16,}/g;
const SECRET_NAMES = "api[-_]?key|apikey|key|token|access[-_]?token|auth|authorization|secret|password|passwd|pass|pwd|session|sid|sig|signature|credentials?|bearer|cookie";
const SECRET_WORD = new RegExp(`^(?:${SECRET_NAMES})$`, "i");
const KEY_VALUE_RE = new RegExp(`\\b(${SECRET_NAMES})(\\s*[=:]\\s*)("[^"]*"|'[^']*'|[^\\s&,;"']+)`, "gi");

const keyLike = (run: string) => run.length >= 24 || /^[0-9a-f]{16,}$/i.test(run) || (/\d/.test(run) && /[A-Za-z]/.test(run));
const tryDecode = (s: string) => { try { return decodeURIComponent(s); } catch { return s; } };

export function looksSecret(text: string): boolean {
  const t = tryDecode(text);
  if (/[{}]/.test(t) || /%7B/i.test(text)) return true;
  UUID_RE.lastIndex = 0;
  return UUID_RE.test(t) || (t.match(RUN_RE) ?? []).some(keyLike);
}

function hostLabel(u: URL) {
  const host = u.hostname.replace(/^\[|\]$/g, "");
  if (isLoopbackHost(host)) return "this-computer";
  if (isPrivateAddress(host) || /\.(local|lan|home|internal)$/i.test(host)) return "a-device-on-your-network";
  return u.port ? `${u.hostname}:${u.port}` : u.hostname;
}

export function maskUrl(url: string): string {
  let u: URL;
  try { u = new URL(url); } catch { return MASK; }
  if (u.protocol === "file:") return `file://~/${MASK}`;
  if (!u.host) return `${u.protocol}${MASK}`;
  const segs = u.pathname.split("/");
  const path = segs.map((seg, i) => (seg && (looksSecret(seg) || (i > 0 && SECRET_WORD.test(segs[i - 1]))) ? MASK : tryDecode(seg))).join("/");
  const query = [...new Set([...u.searchParams.keys()].map((k) => `${looksSecret(k) ? MASK : k}=${MASK}`))];
  const creds = u.username || u.password ? `${MASK}@` : "";
  return `${u.protocol}//${creds}${hostLabel(u)}${path}${query.length ? `?${query.join("&")}` : ""}${u.hash ? `#${MASK}` : ""}`;
}

export function maskText(text: string): string {
  return text
    .replace(URL_RE, maskUrl)
    .replace(KEY_VALUE_RE, (_, k: string, sep: string) => `${k}${sep}${MASK}`)
    .replace(HOME_RE, "~")
    .replace(UUID_RE, MASK)
    .replace(RUN_RE, (run) => (keyLike(run) && !run.includes(MASK) ? MASK : run));
}

export interface InfoRow { label: string; value: string }
export interface InfoTable { head: string[]; rows: string[][]; total: string[] }
export interface InfoSection { title: string; rows: InfoRow[]; table?: InfoTable }

export interface PlayingReport {
  container?: string; videoCodec?: string; width?: number; height?: number; fps?: number;
  videoBitrate?: number; audioBitrate?: number;
  tracks?: { type: "video" | "audio" | "sub"; lang?: string; title?: string; codec?: string; selected?: boolean; channels?: number }[];
}

export interface SourceInfoContext {
  filter?: SourceFilter; sort?: SourceSort; match?: Match; wrongTitle?: string; best?: Match; playing?: PlayingReport;
  lastUsed?: { label: string; value: string };
}

const rowsOf = (entries: [string, unknown][]): InfoRow[] =>
  entries.flatMap(([label, v]) => (v == null || v === "" || (Array.isArray(v) && !v.length) ? [] : [{ label, value: String(v) }]));
const signed = (n: number) => `${n > 0 ? "+" : n < 0 ? "−" : "±"}${Math.abs(Math.round(n * 10) / 10)}`;
const ordinal = (n: number) => `${n}${n % 100 >= 11 && n % 100 <= 13 ? "th" : ({ 1: "st", 2: "nd", 3: "rd" } as Record<number, string>)[n % 10] ?? "th"}`;
const kbps = (bps?: number) => (bps ? `${Math.round(bps / 1000)} kb/s` : null);
const TRACK_KIND = { video: "Video track", audio: "Audio track", sub: "Subtitle track" } as const;

export function describeRequest(id: string): string {
  const parts = id.split(":");
  if (isKitsuId(id)) return [`Kitsu ${parts[1]}`, parts[2] && `episode ${parts[2]}`].filter(Boolean).join(", ");
  if (/^tt\d+$/.test(parts[0])) return [`IMDb ${parts[0]}`, parts[1] && `season ${parts[1]}`, parts[2] && `episode ${parts[2]}`].filter(Boolean).join(", ");
  return id;
}

function hintRows(hints: Record<string, unknown> | undefined): InfoRow[] {
  const rows: InfoRow[] = [];
  for (const [key, value] of Object.entries(hints ?? {})) {
    if (key === "proxyHeaders" && value && typeof value === "object") {
      for (const [side, headers] of Object.entries(value as Record<string, unknown>)) {
        if (headers && typeof headers === "object") {
          for (const name of Object.keys(headers)) rows.push({ label: `${side === "response" ? "Response" : "Request"} header ${maskText(name)}`, value: MASK });
        }
      }
    } else if (key === "videoSize" && typeof value === "number") {
      rows.push({ label: "videoSize", value: `${formatBytes(value)} (${value} bytes)` });
    } else {
      rows.push({ label: key, value: value && typeof value === "object" ? `{ ${Object.keys(value).join(", ")} }` : String(value) });
    }
  }
  return rows;
}

function hiddenBy(r: RankedStream, f: SourceFilter): string[] {
  const only = (patch: Partial<SourceFilter>) => !matches(r, { ...NO_FILTER, ...patch });
  const checks: [unknown, Partial<SourceFilter>, string][] = [
    [f.addon, { addon: f.addon }, `Add-on: ${f.addon}`],
    [f.res, { res: f.res }, "Resolution"],
    [f.lang, { lang: f.lang }, `Audio: ${f.lang ? languageLabel(f.lang) : ""}`],
    [f.size, { size: f.size }, f.size ? `Size: ${f.size[0]}–${f.size[1]} GB` : ""],
    [f.source, { source: f.source }, `Release group: ${f.source}`],
  ];
  const has = tagsOf(r);
  return [
    ...checks.filter(([on, patch]) => on && only(patch)).map(([, , label]) => label),
    ...f.tags.filter((t) => !has.includes(t)).map((t) => `Tag: ${TAG_LABELS[t] ?? t}`),
  ];
}

function scoreSection(r: RankedStream, ctx: SourceInfoContext): InfoSection {
  const match = ctx.match ?? scoreOne(r);
  const { score, factors, rank } = match;
  const diffs =
    rank && rank.position > 1 && ctx.best && ctx.best !== match
      ? explainDifference(match, ctx.best, 3).map((d) => `${d.label} (${signed(d.delta)})`)
      : [];
  return {
    title: "Best Match",
    table: {
      head: ["Factor", "This source", "Points"],
      rows: factors.map((f) => [f.label, f.input ?? "n/a", f.input == null ? "0" : signed(f.points)]),
      total: ["Total", "", String(Math.round(score * 10) / 10)],
    },
    rows: rowsOf([
      ["Rank", rank && `${ordinal(rank.position)} of ${rank.of}`],
      ["Why #1 beat this", diffs.length ? diffs.join(" · ") : null],
      ["List sorted by", ctx.sort && ctx.sort !== "best" ? SORTS[ctx.sort] : null],
    ]),
  };
}

function playingRows(p: PlayingReport): InfoRow[] {
  return rowsOf([
    ["Container", p.container],
    ["Video codec", p.videoCodec],
    ["Resolution", p.width && p.height ? `${p.width}×${p.height}` : null],
    ["Frame rate", p.fps ? `${Math.round(p.fps * 1000) / 1000} fps` : null],
    ["Video bitrate", kbps(p.videoBitrate)],
    ["Audio bitrate", kbps(p.audioBitrate)],
    ...(p.tracks ?? []).map((t): [string, string] => [
      TRACK_KIND[t.type],
      [t.lang && languageLabel(t.lang), t.title, t.codec, t.channels && `${t.channels} ch`, t.selected && "playing"].filter(Boolean).join(" · ") || "—",
    ]),
  ]);
}

export function sourceInfo(r: RankedStream, ctx: SourceInfoContext = {}): InfoSection[] {
  const { stream: s, quality: q } = r;
  const sections: InfoSection[] = [
    {
      title: "From the Add-on",
      rows: [
        ...rowsOf([
          ["Name", s.name], ["Title", s.title], ["Description", s.description],
          ["URL", s.url && maskUrl(s.url)], ["External URL", s.externalUrl && maskUrl(s.externalUrl)],
          ["YouTube id", s.ytId], ["Info hash", s.infoHash], ["File index", s.fileIdx],
        ]),
        ...hintRows(s.behaviorHints),
      ],
    },
    {
      title: "Where It Came From",
      rows: rowsOf([["Add-on", r.addon], ["Asked by", r.requestId ? `${describeRequest(r.requestId)} (${r.requestId})` : "Not recorded"]]),
    },
    {
      title: "What Polarity Made of It",
      rows: rowsOf([
        ["Resolution", q.resolution ? (q.resolution === 2160 ? "4K (2160p)" : `${q.resolution}p`) : "Unknown"],
        ["HDR", q.dolbyVision && q.hdr10Plus ? "Dolby Vision · HDR10+" : q.dolbyVision ? "Dolby Vision" : q.hdr10Plus ? "HDR10+" : q.hdr ? "HDR" : null],
        ["Codec", q.codec],
        ["Size", q.sizeBytes ? formatBytes(q.sizeBytes) : null],
        ["Audio languages", q.languages?.length ? q.languages.map(languageLabel).join(", ") : "Not stated"],
        ["Tags", q.tags?.join(", ")],
        ["Release group", q.source],
        ["Link", q.direct ? "Direct, the player opens it as is" : null],
        [ctx.lastUsed?.label ?? "Last used", ctx.lastUsed?.value ?? null],
        ["CAM or telesync", q.lowQualitySource ? "Yes, never picked by itself" : null],
        ["File says", r.fileEpisode],
        ["Another episode", r.otherEpisode ? "Yes, listed last and never picked by itself" : null],
        ["Another title", ctx.wrongTitle ? `Yes (${ctx.wrongTitle}), listed last and never picked by itself` : null],
        ["Hidden by", ctx.filter ? hiddenBy(r, ctx.filter).join(", ") || "Nothing, it matches the filters" : null],
      ]),
    },
    scoreSection(r, ctx),
  ];
  if (ctx.playing) sections.push({ title: "What the Player Reports", rows: playingRows(ctx.playing) });
  const maskRow = (cells: string[]) => cells.map(maskText);
  return sections
    .filter((sec) => sec.rows.length || sec.table)
    .map((sec) => ({
      ...sec,
      rows: sec.rows.map((x) => ({ label: maskText(x.label), value: x.label === "Info hash" ? x.value : maskText(x.value) })),
      table: sec.table && { head: sec.table.head, rows: sec.table.rows.map(maskRow), total: maskRow(sec.table.total) },
    }));
}

function tableText(t: InfoTable): string[] {
  const all = [t.head, ...t.rows, t.total];
  const width = t.head.map((_, c) => Math.max(...all.map((cells) => cells[c].length)));
  const line = (cells: string[]) => "  " + cells.map((x, c) => (c === cells.length - 1 ? x.padStart(width[c]) : x.padEnd(width[c]))).join("  ").trimEnd();
  return [line(t.head), ...t.rows.map(line), line(t.total)];
}

export function sourceInfoText(sections: InfoSection[]): string {
  return sections
    .map((sec) =>
      [sec.title, ...(sec.table ? tableText(sec.table) : []), ...sec.rows.map((x) => `  ${x.label}: ${x.label === "Info hash" ? x.value : maskText(x.value)}`)].join("\n"),
    )
    .join("\n\n");
}
