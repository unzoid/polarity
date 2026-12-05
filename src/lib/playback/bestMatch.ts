import { langBase, langMatches, languageName, normalizeLangCode } from "./languages";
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
  history: (kind: "addon" | "group", name: string, now?: number) => SourceRecord | undefined;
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
const bucket = (r: RankedStream) => {
  const h = r.quality.resolution ?? 0;
  return h >= 2160 ? 2160 : h >= 1440 ? 1440 : h >= 1080 ? 1080 : h >= 720 ? 720 : 0;
};
export const bitrateMbps = (r: RankedStream, runtimeSec: number | null): number | null =>
  r.quality.sizeBytes && runtimeSec && runtimeSec >= 60 ? (r.quality.sizeBytes * 8) / runtimeSec / 1e6 : null;
export const effectiveBitrateMbps = (r: RankedStream, rawMbps: number): number =>
  rawMbps * (CODEC_EFFICIENCY[r.quality.codec ?? ""] ?? 1);

const HDR10_PLUS_RE = /^hdr10(?:\+|plus)$/i;
const GROUP_KEY_STRIP_RE = /[^\p{L}\p{N}]+/gu;
const ASCII_GROUP_STRIP_RE = /[^a-z0-9]+/g;

export function burstMultiplier(r: RankedStream): number {
  const q = r.quality;
  const tags = q.tags;
  if (tags) {
    for (let i = 0; i < tags.length; i++) {
      const t = tags[i];
      if (t.length === 5 && (t === "Remux" || t === "remux" || t.toLowerCase() === "remux")) return BURST_MULTIPLIER.remux;
    }
  }
  if ((q.resolution ?? 0) >= 2160 && (q.hdr || q.hdr10Plus || q.dolbyVision)) return BURST_MULTIPLIER.hdr4k;
  return BURST_MULTIPLIER.default;
}

const hasHdr10Plus = (q: RankedStream["quality"]) => {
  if (q.hdr10Plus) return true;
  const tags = q.tags;
  if (!tags) return false;
  for (let i = 0; i < tags.length; i++) {
    const t = tags[i];
    if ((t.length === 6 || t.length === 9) && HDR10_PLUS_RE.test(t)) return true;
  }
  return false;
};

function resolutionPoints(h: number | undefined, form: DeviceForm | undefined): number {
  const W = WEIGHTS.resolution;
  if (h == null) return W.unknown;
  if (h >= 2160) return form === "phone" ? 36 : form === "tv" ? 38.5 : W[2160];
  if (h >= 1440) return form === "phone" ? 35.5 : form === "tv" ? 36.5 : W[1440];
  return h >= 1080 ? W[1080] : h >= 720 ? W[720] : W.below;
}

const medianInPlace = (xs: number[]) => {
  xs.sort((a, b) => a - b);
  const m = xs.length >> 1;
  return xs.length % 2 ? xs[m] : (xs[m - 1] + xs[m]) / 2;
};
const groupKey = (g: string) => {
  let ascii = true;
  for (let i = 0; i < g.length; i++) {
    if (g.charCodeAt(i) > 127) {
      ascii = false;
      break;
    }
  }
  const low = g.toLowerCase();
  return ascii ? low.replace(ASCII_GROUP_STRIP_RE, "") : low.replace(GROUP_KEY_STRIP_RE, "");
};

function streamHasPreferredTag(q: RankedStream["quality"], t: string): boolean {
  if (t === "dv" && q.dolbyVision) return true;
  if (t === "hdr10+" && q.hdr10Plus) return true;
  if (t === "hdr" && (q.hdr || q.hdr10Plus)) return true;
  if (q.codec && q.codec.toLowerCase() === t) return true;
  const tags = q.tags;
  if (tags) {
    for (let i = 0; i < tags.length; i++) {
      if (tags[i].toLowerCase() === t) return true;
    }
  }
  return false;
}

const TAG_NAMES: Record<string, string> = { dv: "Dolby Vision", hdr: "HDR", "hdr10+": "HDR10+", remux: "Remux", atmos: "Atmos", hevc: "HEVC", "10-bit": "10-bit" };
const FACTOR_KEYS = Object.keys(WEIGHTS) as Factor[];

interface HistorySummary {
  rec: SourceRecord;
  failPts: number;
  throughPts: number;
  slowPts: number;
  lastFail: number;
  burstFails: number;
}

interface PreparedMatchContext {
  ctx: MatchContext;
  days: number | null;
  isNewEpisode: boolean;
  checkOverScreen: boolean;
  screenCap: number;
  own: MatchContext["ownLanguage"] | null;
  pref: string | undefined;
  prefNorm: string;
  prefBase: string;
  preferredTags: string[];
  preferredGroupIdx: ReadonlyMap<string, number>;
  groupRankCache: Map<string, number>;
  addonHistory: Map<string, HistorySummary | null>;
  groupHistory: Map<string, HistorySummary | null>;
}

function summarizeHistory(rec: SourceRecord | undefined): HistorySummary | null {
  if (!rec) return null;
  const W = WEIGHTS;
  const failPts = rec.tries >= MIN_TRIES && rec.fails ? round1(W.failRate * (rec.fails / rec.tries)) : 0;
  const throughPts = rec.starts >= MIN_TRIES && rec.through ? round1(W.playedThrough * (rec.through / rec.starts)) : 0;
  const slowPts = rec.starts >= MIN_TRIES && rec.startMs / rec.starts > SLOW_START_MS ? round1(W.slowStart) : 0;
  return { rec, failPts, throughPts, slowPts, lastFail: rec.lastFail ?? 0, burstFails: rec.recentFails ?? 0 };
}

function prepareContext(ctx: MatchContext, preferredGroupIdx?: ReadonlyMap<string, number>): PreparedMatchContext {
  const days = ctx.aired == null ? null : (ctx.now - ctx.aired) / 86_400_000;
  const d = ctx.device;
  const own = ctx.audioLanguage ? null : ctx.ownLanguage;
  const pref = ctx.audioLanguage || own?.code;
  const prefNorm = pref ? pref.toLowerCase() : "";
  const prefBase = prefNorm ? langBase(prefNorm) : "";
  let grpIdx = preferredGroupIdx;
  if (!grpIdx) {
    const map = new Map<string, number>();
    for (let i = 0; i < ctx.preferredGroups.length; i++) {
      const key = groupKey(ctx.preferredGroups[i]);
      if (!map.has(key)) map.set(key, i);
    }
    grpIdx = map;
  }
  return {
    ctx,
    days,
    isNewEpisode: days != null && days < NEW_EPISODE_DAYS,
    checkOverScreen: d.preferScreen && d.screen < 1300,
    screenCap: Math.max(d.screen, 1080),
    own: own ?? null,
    pref,
    prefNorm,
    prefBase,
    preferredTags: ctx.preferredTags,
    preferredGroupIdx: grpIdx,
    groupRankCache: new Map(),
    addonHistory: new Map(),
    groupHistory: new Map(),
  };
}

function getAddonHist(p: PreparedMatchContext, addon: string): HistorySummary | null {
  let hit = p.addonHistory.get(addon);
  if (hit === undefined) {
    hit = summarizeHistory(p.ctx.history("addon", addon, p.ctx.now > 0 ? p.ctx.now : undefined));
    p.addonHistory.set(addon, hit);
  }
  return hit;
}

function getGroupHist(p: PreparedMatchContext, source: string): HistorySummary | null {
  let hit = p.groupHistory.get(source);
  if (hit === undefined) {
    hit = summarizeHistory(p.ctx.history("group", source, p.ctx.now > 0 ? p.ctx.now : undefined));
    p.groupHistory.set(source, hit);
  }
  return hit;
}

function getGroupRank(p: PreparedMatchContext, source: string): number {
  if (p.preferredGroupIdx.size === 0) return -1;
  let rank = p.groupRankCache.get(source);
  if (rank === undefined) {
    rank = p.preferredGroupIdx.get(groupKey(source)) ?? -1;
    p.groupRankCache.set(source, rank);
  }
  return rank;
}

function langMatchesPre(code: string, prefNorm: string, prefBase: string): boolean {
  const norm = normalizeLangCode(code);
  return norm === prefNorm || langBase(norm) === prefBase;
}

/** Zero-allocation numeric scoring matching `explainOne` bit-for-bit. */
function scoreNumeric(
  r: RankedStream,
  p: PreparedMatchContext,
  middle: number | null,
  wrongTitle: string | null,
  heavyOut?: { flag: boolean },
): number {
  const W = WEIGHTS;
  const q = r.quality;
  const ctx = p.ctx;
  const d = ctx.device;
  let sum = 0;
  let heavy = false;

  let hasBluRay = false;
  let hasRemux = false;
  let hdr10p = Boolean(q.hdr10Plus);
  const qTags = q.tags;
  if (qTags) {
    for (let i = 0; i < qTags.length; i++) {
      const t = qTags[i];
      if (!hasBluRay && t === "BluRay") hasBluRay = true;
      if (!hasRemux && t.length === 5 && (t === "Remux" || t === "remux" || t.toLowerCase() === "remux")) hasRemux = true;
      if (!hdr10p && (t.length === 6 || t.length === 9) && HDR10_PLUS_RE.test(t)) hdr10p = true;
    }
  }

  // Tier 1: Safety & Compatibility Guardrails
  if (q.lowQualitySource) { sum += W.cam; heavy = true; }
  if (r.otherEpisode) { sum += W.otherEpisode; heavy = true; }
  if (wrongTitle) { sum += W.wrongTitle; heavy = true; }
  if (p.isNewEpisode && hasBluRay) { sum += W.notOutYet; heavy = true; }
  if (q.dolbyVision && !(q.hdr || hdr10p) && d.dolbyVision === false) { sum += W.dolbyVisionUnsupported; heavy = true; }

  // Tier 2: User, Device & Connection Constraints
  const h = q.resolution;
  if (p.checkOverScreen && (h ?? 0) > p.screenCap) sum += W.overScreen;

  const rate = bitrateMbps(r, ctx.runtimeSec);
  if (rate != null && !q.lowQualitySource) {
    const b = bucket(r);
    const eff = effectiveBitrateMbps(r, rate);
    const burst = hasRemux ? BURST_MULTIPLIER.remux : (h ?? 0) >= 2160 && (q.hdr || q.hdr10Plus || q.dolbyVision) ? BURST_MULTIPLIER.hdr4k : BURST_MULTIPLIER.default;
    const peak = rate * burst;
    const conn = ctx.connectionMbps;
    const fits = conn == null || peak < conn * 0.6;
    if (eff < BITRATE_FLOOR[b]) sum += W.bitrateLow;
    else if (b >= 1440 && eff < BITRATE_FLOOR[b] * 1.25) sum += round1(W.bitrateLow * 0.6);
    else if (middle != null && eff < middle * 0.5) sum += W.bitrateBelowOthers;
    else if (middle != null && eff >= middle * 1.3 && fits) sum += W.bitrateAboveOthers;
    if (conn != null) {
      if (peak >= conn * 0.9) { sum += W.connectionTooSlow; heavy = true; }
      else if (peak >= conn * 0.6) sum += W.connectionTight;
    }
  }

  const is4k = (h ?? 0) >= 2160;
  const codecCap =
    q.codec === "HEVC" ? (is4k && d.hevc4k !== undefined ? d.hevc4k : d.hevc)
    : q.codec === "AV1" ? (is4k && d.av14k !== undefined ? d.av14k : d.av1)
    : undefined;
  if (codecCap === true) sum += W.efficientCodec;
  else if (codecCap === false) sum += is4k ? W.softwareDecode * 2 : q.codec === "AV1" && d.form === "desktop" ? -2 : W.softwareDecode;

  if (p.pref) {
    const langs = q.languages;
    if (langs && langs.length > 0) {
      let matchedPref = false;
      let hasMulti = false;
      for (let i = 0; i < langs.length; i++) {
        const l = langs[i];
        if (langMatchesPre(l, p.prefNorm, p.prefBase)) { matchedPref = true; break; }
        if (l === "multi") hasMulti = true;
      }
      if (matchedPref) sum += W.audioLanguage;
      else if (hasMulti) sum += W.audioMulti;
      else { sum += W.audioOtherLanguage; heavy = true; }
    }
  }

  const addonH = getAddonHist(p, r.addon);
  const groupH = q.source ? getGroupHist(p, q.source) : null;
  let lastFail = 0;
  let burstFails = 0;
  if (addonH) {
    if (addonH.failPts) { sum += addonH.failPts; heavy = true; }
    if (addonH.throughPts) sum += addonH.throughPts;
    if (addonH.slowPts) sum += addonH.slowPts;
    lastFail = addonH.lastFail;
    burstFails = addonH.burstFails;
  }
  if (groupH) {
    if (groupH.failPts) { sum += groupH.failPts; heavy = true; }
    if (groupH.throughPts) sum += groupH.throughPts;
    if (groupH.slowPts) sum += groupH.slowPts;
    if (groupH.lastFail > lastFail) lastFail = groupH.lastFail;
    if (groupH.burstFails > burstFails) burstFails = groupH.burstFails;
  }
  if (lastFail) {
    const hours = (ctx.now - lastFail) / 3_600_000;
    if (hours >= 0 && hours < RECENT_FAIL_HOURS) {
      const burstScale = burstFails >= 2 && hours < 0.5 ? Math.min(1.5, 1 + 0.25 * (burstFails - 1)) : 1;
      const pts = W.recentFail * (1 - hours / RECENT_FAIL_HOURS) * burstScale;
      if (pts) { sum += round1(pts); heavy = true; }
    }
  }

  // Tier 3: Quality Tie-Breakers & Preferences
  const resPts = resolutionPoints(h, d.form);
  if (resPts) sum += round1(resPts);
  if (q.direct) sum += W.direct;

  if (d.hdr) {
    if (q.dolbyVision && d.dolbyVision) sum += W.dolbyVision;
    else if (hdr10p) sum += W.hdr10Plus;
    else if (q.hdr || q.dolbyVision) sum += W.hdr;
  }

  const prefTags = p.preferredTags;
  for (let i = 0; i < prefTags.length; i++) {
    if (streamHasPreferredTag(q, prefTags[i])) sum += W.preferredTag;
  }

  if (q.source) {
    const group = getGroupRank(p, q.source);
    if (group >= 0) sum += W.preferredGroup[Math.min(group, W.preferredGroup.length - 1)];
  }

  if (heavyOut) heavyOut.flag = heavy;
  return round1(sum);
}

function explainOne(r: RankedStream, p: PreparedMatchContext, middle: number | null, wrongTitle: string | null): { score: number; reasons: ScoreReason[]; factors: FactorRow[] } {
  const W = WEIGHTS;
  const q = r.quality;
  const ctx = p.ctx;
  const d = ctx.device;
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
  const days = p.days;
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
  if (p.checkOverScreen && (h ?? 0) > p.screenCap) add("overScreen", "Bigger than this screen shows", W.overScreen);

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

  if (p.pref) {
    const langs = q.languages ?? [];
    const name = languageName(p.pref) ?? p.pref;
    const whose = !p.own ? "your language" : p.own.from === "title" ? "the title's own" : "this device's language";
    if (langs.some((l) => langMatches(l, p.pref!))) add("audioLanguage", `Audio in ${name}, ${whose}`, W.audioLanguage);
    else if (langs.includes("multi")) add("audioMulti", `Multi-audio, may have ${p.own ? name : "your language"}`, W.audioMulti);
    else if (langs.length) add("audioOtherLanguage", `Audio in ${langs.map((l) => languageName(l) ?? l).join(", ")}, not ${name}`, W.audioOtherLanguage);
  }

  let lastFail = 0;
  let burstFails = 0;
  for (const [who, rec] of [
    ["Add-on", getAddonHist(p, r.addon)?.rec],
    ["Release group", q.source ? getGroupHist(p, q.source)?.rec : undefined],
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

  for (const t of p.preferredTags) {
    if (streamHasPreferredTag(q, t)) add("preferredTag", `${TAG_NAMES[t] ?? t}, which you prefer`, W.preferredTag);
  }
  const group = q.source ? getGroupRank(p, q.source) : -1;
  if (group >= 0) add("preferredGroup", `${q.source}, a release group you prefer`, W.preferredGroup[Math.min(group, W.preferredGroup.length - 1)]);

  const total = (xs: ScoreReason[]) => round1(xs.reduce((n, x) => n + x.points, 0));
  const factors = FACTOR_KEYS.map((factor) => {
    const xs = by.get(factor);
    return { factor, label: FACTOR_LABELS[factor], input: xs?.length ? xs.map((x) => x.reason).join("; ") : null, points: xs ? total(xs) : 0 };
  });
  return { score: total(reasons), reasons, factors };
}

interface RankPool {
  matches: LazyMatch[];
  resolved: boolean;
}

class LazyMatch implements Match {
  score: number;
  _rank?: { position: number; of: number };
  private _resolved?: { reasons: ScoreReason[]; factors: FactorRow[] };
  private readonly _r: RankedStream;
  private readonly _p: PreparedMatchContext;
  private readonly _middle: number | null;
  private readonly _wrongTitle: string | null;
  private readonly _pool: RankPool;

  constructor(
    score: number,
    r: RankedStream,
    p: PreparedMatchContext,
    middle: number | null,
    wrongTitle: string | null,
    pool: RankPool,
  ) {
    this.score = score;
    this._r = r;
    this._p = p;
    this._middle = middle;
    this._wrongTitle = wrongTitle;
    this._pool = pool;
  }

  get rank(): { position: number; of: number } | undefined {
    if (!this._pool.resolved) {
      this._pool.resolved = true;
      const list = this._pool.matches;
      const of = list.length;
      if (of > 0) {
        list.sort((a, b) => b.score - a.score);
        let pos = 1;
        for (let i = 0; i < of; i++) {
          if (i > 0 && list[i].score < list[i - 1].score) pos = i + 1;
          list[i]._rank = { position: pos, of };
        }
      }
    }
    return this._rank;
  }

  private _ensure() {
    let res = this._resolved;
    if (!res) {
      res = explainOne(this._r, this._p, this._middle, this._wrongTitle);
      this._resolved = res;
    }
    return res;
  }

  get reasons(): ScoreReason[] {
    return this._ensure().reasons;
  }

  get factors(): FactorRow[] {
    return this._ensure().factors;
  }
}

function computeMiddles(streams: readonly RankedStream[], runtimeSec: number | null, wrongTitles?: ReadonlyMap<RankedStream, string>): Map<number, number> {
  const middle = new Map<number, number>();
  if (!runtimeSec || runtimeSec < 60) return middle;
  const rates = new Map<number, number[]>();
  for (let i = 0; i < streams.length; i++) {
    const r = streams[i];
    const size = r.quality.sizeBytes;
    if (size && !r.quality.lowQualitySource && !r.otherEpisode && (!wrongTitles || !wrongTitles.has(r))) {
      const k = bucket(r);
      let arr = rates.get(k);
      if (!arr) {
        arr = [];
        rates.set(k, arr);
      }
      arr.push(effectiveBitrateMbps(r, (size * 8) / runtimeSec / 1e6));
    }
  }
  // Fewer than three files of a height with a known size aren't much to compare with.
  for (const [k, xs] of rates) if (xs.length >= 3) middle.set(k, medianInPlace(xs));
  return middle;
}

/** Fast numeric-only scoring for auto-pick ordering: computes medians over `playable`, scores only `pool`. */
export function scorePoolNumbers(playable: readonly RankedStream[], pool: readonly RankedStream[], ctx: MatchContext = NEUTRAL): Float64Array {
  return scorePoolWithPenalties(playable, pool, ctx).scores;
}

/** Numeric scores plus a flag per stream indicating whether any heavy safety/reliability/language penalty fired. */
export function scorePoolWithPenalties(
  playable: readonly RankedStream[],
  pool: readonly RankedStream[],
  ctx: MatchContext = NEUTRAL,
): { scores: Float64Array; penalized: Uint8Array } {
  const middle = computeMiddles(playable, ctx.runtimeSec);
  const prepared = prepareContext(ctx);
  const scores = new Float64Array(pool.length);
  const penalized = new Uint8Array(pool.length);
  const heavyOut = { flag: false };
  for (let i = 0; i < pool.length; i++) {
    const r = pool[i];
    heavyOut.flag = false;
    scores[i] = scoreNumeric(r, prepared, middle.get(bucket(r)) ?? null, null, heavyOut);
    if (heavyOut.flag) penalized[i] = 1;
  }
  return { scores, penalized };
}

/** Each source's score and its reasons, the list taken together (codec-normalized bitrates compare within it). */
export function scoreSources(
  streams: RankedStream[],
  ctx: MatchContext = NEUTRAL,
  precomputedWrongTitles?: ReadonlyMap<RankedStream, string>,
): Map<RankedStream, Match> {
  const wrongTitles = precomputedWrongTitles ?? findWrongTitles(streams, ctx.wantedTitle);
  const middle = computeMiddles(streams, ctx.runtimeSec, wrongTitles);
  const prepared = prepareContext(ctx);

  const of = streams.length;
  const matches: LazyMatch[] = new Array(of);
  const pool: RankPool = { matches, resolved: false };
  const out = new Map<RankedStream, Match>();
  for (let i = 0; i < of; i++) {
    const r = streams[i];
    const mid = middle.get(bucket(r)) ?? null;
    const wt = wrongTitles.get(r) ?? null;
    const score = scoreNumeric(r, prepared, mid, wt);
    const m = new LazyMatch(score, r, prepared, mid, wt, pool);
    matches[i] = m;
    out.set(r, m);
  }
  return out;
}

/** O(N) highest-scored match without triggering lazy dense rank sorting or copying Map values. */
export function bestScoredMatch(scores: ReadonlyMap<RankedStream, Match>): Match | undefined {
  let best: Match | undefined;
  for (const m of scores.values()) {
    if (!best || m.score > best.score) best = m;
  }
  return best;
}

export function explainDifference(candidate: Match, best: Match, maxReasons = 3): FactorDelta[] {
  const bestByFactor = new Map(best.factors.map((f) => [f.factor, f.points]));
  return candidate.factors
    .map((f) => {
      const bp = bestByFactor.get(f.factor) ?? 0;
      const delta = round1(f.points - bp);
      return { factor: f.factor, label: f.label, delta, candidatePoints: f.points, bestPoints: bp };
    })
    .filter((d) => d.delta < 0)
    .sort((a, b) => a.delta - b.delta)
    .slice(0, maxReasons);
}

/** One source's score; `middle` is the middle codec-normalized bitrate of the other files of its height, when there are enough. */
export function scoreOne(
  r: RankedStream,
  ctx: MatchContext = NEUTRAL,
  middle: number | null = null,
  wrongTitle: string | null = null,
  preferredGroupIdx?: ReadonlyMap<string, number>,
): Match {
  const prepared = prepareContext(ctx, preferredGroupIdx);
  return explainOne(r, prepared, middle, wrongTitle);
}
