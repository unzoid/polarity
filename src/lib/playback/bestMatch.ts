import { langMatches, languageName } from "./languages";
import { findWrongTitles, type WantedTitle } from "./titleMatch";
import type { RankedStream, ScoreReason } from "../types";

/** "Best Match" (#230): 3-tier scoring per source, with every point explained in WEIGHTS' order. */
export const WEIGHTS = {
  resolution: { 2160: 40, 1440: 37, 1080: 35, 720: 22, below: 10, unknown: 15 },
  overScreen: -8, direct: 10, cam: -100, otherEpisode: -200, wrongTitle: -200, notOutYet: -40,
  bitrateLow: -10, bitrateBelowOthers: -4, bitrateAboveOthers: 3,
  connectionTooSlow: -15, connectionTight: -5,
  hdr: 2, hdr10Plus: 2.5, dolbyVision: 3, dolbyVisionUnsupported: -10,
  efficientCodec: 1, softwareDecode: -6,
  audioLanguage: 8, audioMulti: 5, audioOtherLanguage: -15,
  preferredTag: 3, preferredGroup: [12, 9, 6, 3],
  failRate: -12, playedThrough: 4, recentFail: -15, slowStart: -3,
} as const;

export type Factor = keyof typeof WEIGHTS;

export const FACTOR_LABELS: Record<Factor, string> = {
  resolution: "Resolution", overScreen: "Bigger than the screen", direct: "Direct link",
  cam: "CAM or telesync", otherEpisode: "Another episode", wrongTitle: "Another title",
  notOutYet: "Disc release of a new episode",
  bitrateLow: "Bitrate for its resolution", bitrateBelowOthers: "Bitrate under the others", bitrateAboveOthers: "Bitrate above the others",
  connectionTooSlow: "More than the connection carries", connectionTight: "Close to the connection's limit",
  hdr: "HDR", hdr10Plus: "HDR10+", dolbyVision: "Dolby Vision", dolbyVisionUnsupported: "Dolby Vision this device can't show",
  efficientCodec: "Hardware decoding", softwareDecode: "Software decoding",
  audioLanguage: "Audio language", audioMulti: "Multi-audio", audioOtherLanguage: "Audio in another language",
  preferredTag: "Preferred tags", preferredGroup: "Preferred release group",
  failRate: "Failed here before", playedThrough: "Played through here before", recentFail: "Failed recently", slowStart: "Slow to start here",
};

export const BITRATE_FLOOR: Record<number, number> = { 2160: 8, 1440: 4, 1080: 2.5, 720: 1.2, 0: 0.6 };
export const CODEC_EFFICIENCY: Record<string, number> = { "H.264": 1, HEVC: 1.35, AV1: 1.6, AV2: 1.8 };
export const BURST_MULTIPLIER = { remux: 1.5, hdr4k: 1.3, default: 1 } as const;
export const MIN_TRIES = 2;
export const RECENT_FAIL_HOURS = 24;
export const SLOW_START_MS = 10_000;
export const NEW_EPISODE_DAYS = 28;

export type DeviceForm = "phone" | "tablet" | "desktop" | "tv";
export interface Device {
  screen: number; preferScreen: boolean; hdr: boolean | null; dolbyVision: boolean | null;
  hevc: boolean | null; av1: boolean | null; hevc4k?: boolean | null; av14k?: boolean | null; form?: DeviceForm;
}
export interface SourceRecord {
  tries: number; starts: number; fails: number; through: number; startMs: number; lastFail?: number; recentFails?: number;
}
export interface MatchContext {
  device: Device; connectionMbps: number | null; runtimeSec: number | null;
  audioLanguage: string; ownLanguage?: { code: string; from: "title" | "device" };
  preferredTags: string[]; preferredGroups: string[];
  history: (kind: "addon" | "group", name: string) => SourceRecord | undefined;
  now: number; aired?: number | null; wantedTitle?: WantedTitle | null;
}
export interface FactorRow { factor: Factor; label: string; input: string | null; points: number }
export interface Match { score: number; reasons: ScoreReason[]; factors: FactorRow[]; rank?: { position: number; of: number } }
export interface FactorDelta { factor: Factor; label: string; delta: number; candidatePoints: number; bestPoints: number }

export const NEUTRAL: MatchContext = {
  device: { screen: 2160, preferScreen: false, hdr: null, dolbyVision: null, hevc: null, av1: null },
  connectionMbps: null, runtimeSec: null, audioLanguage: "",
  preferredTags: [], preferredGroups: [], history: () => undefined, now: 0,
};

const round1 = (n: number) => Math.round(n * 10) / 10;
const fmtCount = (n: number) => (Number.isInteger(n) ? n : round1(n));
const resName = (r: number) => (r >= 2160 ? "4K" : `${r}p`);
const mbps = (n: number) => `${n >= 10 ? Math.round(n) : round1(n)} Mbps`;
const RES_TIERS: [number, string][] = [[2160, "4K"], [1440, "1440p"], [1080, "1080p"], [720, "720p"]];
const bucket = (r: RankedStream) => RES_TIERS.find(([min]) => (r.quality.resolution ?? 0) >= min)?.[0] ?? 0;

export const bitrateMbps = (r: RankedStream, runtimeSec: number | null): number | null =>
  r.quality.sizeBytes && runtimeSec && runtimeSec >= 60 ? (r.quality.sizeBytes * 8) / runtimeSec / 1e6 : null;

export const effectiveBitrateMbps = (r: RankedStream, rawMbps: number): number =>
  rawMbps * (CODEC_EFFICIENCY[r.quality.codec ?? ""] ?? 1);

export function burstMultiplier(r: RankedStream): number {
  const q = r.quality;
  if ((q.tags ?? []).some((t) => t.toLowerCase() === "remux")) return BURST_MULTIPLIER.remux;
  return (q.resolution ?? 0) >= 2160 && (q.hdr || q.hdr10Plus || q.dolbyVision) ? BURST_MULTIPLIER.hdr4k : BURST_MULTIPLIER.default;
}

const hasHdr10Plus = (q: RankedStream["quality"]) => Boolean(q.hdr10Plus || (q.tags ?? []).some((t) => /^hdr10(?:\+|plus)$/i.test(t)));

function resolutionPoints(h: number | undefined, form: DeviceForm | undefined): number {
  const W = WEIGHTS.resolution;
  if (h == null) return W.unknown;
  if (h >= 2160) return form === "phone" ? 36 : form === "tv" ? 38.5 : W[2160];
  if (h >= 1440) return form === "phone" ? 35.5 : form === "tv" ? 36.5 : W[1440];
  return h >= 1080 ? W[1080] : h >= 720 ? W[720] : W.below;
}

const median = (xs: number[]) => {
  const s = [...xs].sort((a, b) => a - b);
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
};
const groupKey = (g: string) => g.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "");
const groupTags = (r: RankedStream) => {
  const q = r.quality;
  return [
    ...(q.tags ?? []).map((x) => x.toLowerCase()),
    ...(q.dolbyVision ? ["dv"] : []),
    ...(q.hdr10Plus ? ["hdr10+"] : []),
    ...(q.hdr || q.hdr10Plus ? ["hdr"] : []),
    ...(q.codec ? [q.codec.toLowerCase()] : []),
  ];
};
const TAG_NAMES: Record<string, string> = {
  dv: "Dolby Vision", hdr: "HDR", "hdr10+": "HDR10+", remux: "Remux", atmos: "Atmos", hevc: "HEVC", "10-bit": "10-bit",
};
const FACTOR_KEYS = Object.keys(WEIGHTS) as Factor[];

export function scoreSources(
  streams: RankedStream[],
  ctx: MatchContext = NEUTRAL,
  precomputedWrongTitles?: ReadonlyMap<RankedStream, string>,
): Map<RankedStream, Match> {
  const wrongTitles = precomputedWrongTitles ?? findWrongTitles(streams, ctx.wantedTitle);
  const rates = new Map<number, number[]>();
  for (const r of streams) {
    const b = bitrateMbps(r, ctx.runtimeSec);
    if (b != null && !r.quality.lowQualitySource && !r.otherEpisode && !wrongTitles.has(r)) {
      const k = bucket(r);
      (rates.get(k) ?? rates.set(k, []).get(k)!).push(effectiveBitrateMbps(r, b));
    }
  }
  const middle = new Map([...rates].filter(([, xs]) => xs.length >= 3).map(([k, xs]) => [k, median(xs)]));
  const preferredGroupIdx = new Map(ctx.preferredGroups.map((g, i) => [groupKey(g), i] as const).reverse());

  const out = new Map<RankedStream, Match>(
    streams.map((r) => [r, scoreOne(r, ctx, middle.get(bucket(r)) ?? null, wrongTitles.get(r) ?? null, preferredGroupIdx)]),
  );
  const byScore = [...out.values()].sort((a, b) => b.score - a.score);
  let pos = 1;
  byScore.forEach((m, i) => {
    if (i > 0 && m.score < byScore[i - 1].score) pos = i + 1;
    m.rank = { position: pos, of: streams.length };
  });
  return out;
}

export function explainDifference(candidate: Match, best: Match, maxReasons = 3): FactorDelta[] {
  const bestByFactor = new Map(best.factors.map((f) => [f.factor, f.points]));
  return candidate.factors
    .map((f) => {
      const bestPoints = bestByFactor.get(f.factor) ?? 0;
      return { factor: f.factor, label: f.label, delta: round1(f.points - bestPoints), candidatePoints: f.points, bestPoints };
    })
    .filter((d) => d.delta < 0)
    .sort((a, b) => a.delta - b.delta)
    .slice(0, maxReasons);
}

export function scoreOne(
  r: RankedStream,
  ctx: MatchContext = NEUTRAL,
  middle: number | null = null,
  wrongTitle: string | null = null,
  preferredGroupIdx?: ReadonlyMap<string, number>,
): Match {
  const W = WEIGHTS;
  const { quality: q } = r;
  const { device: d } = ctx;
  const reasons: ScoreReason[] = [];
  const by = new Map<Factor, ScoreReason[]>();
  const add = (factor: Factor, reason: string, points: number) => {
    if (!points) return;
    const x = { reason, points: round1(points) };
    reasons.push(x);
    (by.get(factor) ?? by.set(factor, []).get(factor)!).push(x);
  };

  // Tier 1: Safety & Compatibility Guardrails
  if (q.lowQualitySource) add("cam", "CAM or telesync", W.cam);
  if (r.otherEpisode) add("otherEpisode", `The file says ${r.fileEpisode ?? "another episode"}`, W.otherEpisode);
  if (wrongTitle) add("wrongTitle", `The file says "${wrongTitle}"`, W.wrongTitle);
  const days = ctx.aired == null ? null : (ctx.now - ctx.aired) / 86_400_000;
  if (days != null && days < NEW_EPISODE_DAYS && (q.tags ?? []).includes("BluRay")) {
    const when = days < 0 ? "hasn't aired yet" : days < 1 ? "aired today" : `aired ${Math.floor(days)} day${Math.floor(days) === 1 ? "" : "s"} ago`;
    add("notOutYet", `A disc release, but the episode ${when}`, W.notOutYet);
  }
  const hdr10p = hasHdr10Plus(q);
  if (q.dolbyVision && !(q.hdr || hdr10p) && d.dolbyVision === false) {
    add("dolbyVisionUnsupported", "Dolby Vision only, which this device can't show", W.dolbyVisionUnsupported);
  }

  // Tier 2: User, Device & Connection Constraints
  const h = q.resolution;
  if (d.preferScreen && d.screen < 1300 && (h ?? 0) > Math.max(d.screen, 1080)) add("overScreen", "Bigger than this screen shows", W.overScreen);

  const rate = bitrateMbps(r, ctx.runtimeSec);
  if (rate != null && !q.lowQualitySource) {
    const b = bucket(r);
    const eff = effectiveBitrateMbps(r, rate);
    const burst = burstMultiplier(r);
    const peak = rate * burst;
    const fits = ctx.connectionMbps == null || peak < ctx.connectionMbps * 0.6;
    const bName = b ? resName(b) : "small";
    if (eff < BITRATE_FLOOR[b]) add("bitrateLow", `${mbps(rate)} is low for ${b ? resName(b) : "its size"}`, W.bitrateLow);
    else if (b >= 1440 && eff < BITRATE_FLOOR[b] * 1.25) add("bitrateLow", `${mbps(rate)} is thin for ${resName(b)}`, W.bitrateLow * 0.6);
    else if (middle != null && eff < middle * 0.5) add("bitrateBelowOthers", `${mbps(rate)}, under half the other ${bName} files' ${mbps(middle)}`, W.bitrateBelowOthers);
    else if (middle != null && eff >= middle * 1.3 && fits) add("bitrateAboveOthers", `${mbps(rate)}, more detail than the other ${bName} files' ${mbps(middle)}`, W.bitrateAboveOthers);

    if (ctx.connectionMbps != null) {
      const rateLabel = burst > 1 ? `${mbps(rate)} (peaks ~${mbps(peak)})` : mbps(rate);
      if (peak >= ctx.connectionMbps * 0.9) add("connectionTooSlow", `${rateLabel} is more than this connection carries (${mbps(ctx.connectionMbps)})`, W.connectionTooSlow);
      else if (peak >= ctx.connectionMbps * 0.6) add("connectionTight", `${rateLabel} is close to this connection's ${mbps(ctx.connectionMbps)}`, W.connectionTight);
    }
  }

  const is4k = (h ?? 0) >= 2160;
  const codecCap =
    q.codec === "HEVC" ? (is4k && d.hevc4k !== undefined ? d.hevc4k : d.hevc)
    : q.codec === "AV1" ? (is4k && d.av14k !== undefined ? d.av14k : d.av1)
    : undefined;
  if (codecCap === true) add("efficientCodec", `${q.codec}, decoded by this device's hardware`, W.efficientCodec);
  else if (codecCap === false) {
    add("softwareDecode", `${q.codec} without hardware decoding here`, is4k ? W.softwareDecode * 2 : q.codec === "AV1" && d.form === "desktop" ? -2 : W.softwareDecode);
  }

  const own = ctx.audioLanguage ? null : ctx.ownLanguage;
  const pref = ctx.audioLanguage || own?.code;
  if (pref) {
    const langs = q.languages ?? [];
    const name = languageName(pref) ?? pref;
    const whose = !own ? "your language" : own.from === "title" ? "the title's own" : "this device's language";
    if (langs.some((l) => langMatches(l, pref))) add("audioLanguage", `Audio in ${name}, ${whose}`, W.audioLanguage);
    else if (langs.includes("multi")) add("audioMulti", `Multi-audio, may have ${own ? name : "your language"}`, W.audioMulti);
    else if (langs.length) add("audioOtherLanguage", `Audio in ${langs.map((l) => languageName(l) ?? l).join(", ")}, not ${name}`, W.audioOtherLanguage);
  }

  let lastFail = 0;
  let burstFails = 0;
  for (const [who, rec] of [
    ["Add-on", ctx.history("addon", r.addon)],
    ["Release group", q.source ? ctx.history("group", q.source) : undefined],
  ] as [string, SourceRecord | undefined][]) {
    if (!rec) continue;
    if (rec.tries >= MIN_TRIES && rec.fails) add("failRate", `${who} failed ${fmtCount(rec.fails)} of ${fmtCount(rec.tries)} times here`, W.failRate * (rec.fails / rec.tries));
    if (rec.starts >= MIN_TRIES && rec.through) add("playedThrough", `${who} played through ${fmtCount(rec.through)} of ${fmtCount(rec.starts)} times here`, W.playedThrough * (rec.through / rec.starts));
    if (rec.starts >= MIN_TRIES && rec.startMs / rec.starts > SLOW_START_MS) add("slowStart", `${who} takes ${Math.round(rec.startMs / rec.starts / 1000)} s to start here`, W.slowStart);
    lastFail = Math.max(lastFail, rec.lastFail ?? 0);
    burstFails = Math.max(burstFails, rec.recentFails ?? 0);
  }
  const hours = (ctx.now - lastFail) / 3_600_000;
  if (lastFail && hours >= 0 && hours < RECENT_FAIL_HOURS) {
    const burstScale = burstFails >= 2 && hours < 0.5 ? Math.min(1.5, 1 + 0.25 * (burstFails - 1)) : 1;
    const when = hours < 1 ? "within the hour" : `${Math.floor(hours)} h ago`;
    add("recentFail", `Failed here ${when}${burstScale > 1 ? ` (${burstFails}× in a row)` : ""}`, W.recentFail * (1 - hours / RECENT_FAIL_HOURS) * burstScale);
  }

  // Tier 3: Quality Tie-Breakers & Preferences
  const tier = h != null ? RES_TIERS.find(([min]) => h >= min) : undefined;
  const onScreen = d.preferScreen ? ` on a ${resName(d.screen)} screen` : "";
  add("resolution", h == null ? "Unknown resolution" : tier ? `${tier[1]}${onScreen}` : "Below 720p", resolutionPoints(h, d.form));
  if (q.direct) add("direct", "Direct link", W.direct);
  if (q.dolbyVision && d.hdr && d.dolbyVision) add("dolbyVision", "Dolby Vision on an HDR screen", W.dolbyVision);
  else if (hdr10p && d.hdr) add("hdr10Plus", "HDR10+ on an HDR screen", W.hdr10Plus);
  else if ((q.hdr || q.dolbyVision) && d.hdr) add("hdr", "HDR on an HDR screen", W.hdr);

  const tags = groupTags(r);
  for (const t of ctx.preferredTags) if (tags.includes(t)) add("preferredTag", `${TAG_NAMES[t] ?? t}, which you prefer`, W.preferredTag);
  const group = q.source
    ? preferredGroupIdx ? (preferredGroupIdx.get(groupKey(q.source)) ?? -1) : ctx.preferredGroups.findIndex((g) => groupKey(g) === groupKey(q.source!))
    : -1;
  if (group >= 0) add("preferredGroup", `${q.source}, a release group you prefer`, W.preferredGroup[Math.min(group, W.preferredGroup.length - 1)]);

  const total = (xs: ScoreReason[]) => round1(xs.reduce((n, x) => n + x.points, 0));
  const factors = FACTOR_KEYS.map((factor) => {
    const xs = by.get(factor);
    return { factor, label: FACTOR_LABELS[factor], input: xs?.length ? xs.map((x) => x.reason).join("; ") : null, points: xs ? total(xs) : 0 };
  });
  return { score: total(reasons), reasons, factors };
}
