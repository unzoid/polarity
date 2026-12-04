import { langBase, langMatches, languageName, normalizeLangCode } from "./languages";
import { findWrongTitles, type WantedTitle } from "./titleMatch";
import type { RankedStream, ScoreReason } from "../types";

/**
 * "Best Match" (#230): one score per source, relative to the other sources for the
 * title, this device, this connection and what played before, with every point
 * explained ("+35 1080p on a 1080p screen", "−10 2.1 Mbps is low for 1080p").
 * The add-on side only says what a file is (crates/addon's rank.rs); every weight
 * is here, in WEIGHTS.
 *
 * Factors follow a 3-tier precedence structure (Netflix Hendrix #426):
 *   Tier 1 — Safety & Compatibility Guardrails (`otherEpisode`, `wrongTitle`, `cam`, `notOutYet`, `dolbyVisionUnsupported`)
 *   Tier 2 — User & Connection Constraints (audio language, burst-adjusted connection fit, screen fit, SW decode, reliability)
 *   Tier 3 — Quality Tie-Breakers (viewing-distance resolution, direct link, codec-normalized bitrate, dynamic HDR, HW decode, prefs)
 */

/** Every point the score gives or takes. */
export const WEIGHTS = {
  /** The picture's height (adjusted by Device.form viewing distance when known). */
  resolution: { 2160: 40, 1440: 37, 1080: 35, 720: 22, below: 10, unknown: 15 },
  /** Taller than this screen shows (with Settings → Sources' "prefer this screen"). */
  overScreen: -8,
  /** A link the player opens as is. */
  direct: 10,
  cam: -100,
  /** The file's name says it's another episode: never at the top. */
  otherEpisode: -200,
  /** The file's name clearly names another show or film (e.g. an add-on misindex): never at the top. */
  wrongTitle: -200,
  /** A disc release (BD, Blu-ray) of an episode that aired within NEW_EPISODE_DAYS, or hasn't aired: unlikely to be what it says. */
  notOutYet: -40,

  // Bitrate: size ÷ runtime. Size alone never costs points.
  /** Below the least a file of its height needs to look right (codec-normalized against BITRATE_FLOOR). */
  bitrateLow: -10,
  /** Under half the middle effective bitrate of the other files of its height. */
  bitrateBelowOthers: -4,
  /** At least 1.3× that middle effective bitrate, and the connection carries it: a better picture. */
  bitrateAboveOthers: 3,
  /** Peak bitrate more than the connection has carried (≥ 90 % of it): it would stall. */
  connectionTooSlow: -15,
  /** Peak bitrate over 60 % of the connection: a slow start, stalls on a bad evening. */
  connectionTight: -5,

  // The device.
  hdr: 2,
  /** Dynamic HDR10+ metadata: higher than static HDR10 on HDR displays. */
  hdr10Plus: 2.5,
  dolbyVision: 3,
  /** Dolby Vision without an HDR10 / HDR10+ layer, on a device that can't show Dolby Vision: wrong colours. */
  dolbyVisionUnsupported: -10,
  /** HEVC or AV1 decoded by the hardware: smaller for the same picture. */
  efficientCodec: 1,
  /** HEVC or AV1 this device decodes in software: hot, and it may drop frames. 4K doubles it; desktop dav1d ≤1080p softens it. */
  softwareDecode: -6,

  // The user's preferences (Settings → Subtitles & Audio, Sources, Anime).
  audioLanguage: 8,
  /** Multi-audio: usually has it, but doesn't say. */
  audioMulti: 5,
  /** Says which audio it has, and that's only other languages (a dub): it would play in a language you don't want. */
  audioOtherLanguage: -15,
  /** Each preferred tag (Remux, Atmos, 10-bit…) it has. */
  preferredTag: 3,
  /** The first preferred release group, then each next one less, never below the last. */
  preferredGroup: [12, 9, 6, 3],

  // What happened before on this device (sourceHistory.ts), per add-on and per release group.
  /** Times the share of tries that failed, once it was tried MIN_TRIES times. */
  failRate: -12,
  /** Times the share of starts that played through. */
  playedThrough: 4,
  /** Failed just now, fading out over RECENT_FAIL_HOURS (boosted on rapid outage streaks). */
  recentFail: -15,
  /** Took longer than SLOW_START_MS to start, on average. */
  slowStart: -3,
} as const;

export type Factor = keyof typeof WEIGHTS;

/**
 * Each factor's row in a source's info (#274), in WEIGHTS' order: every source gets every row,
 * "n/a" and 0 where the factor doesn't apply. The row's input is what scoreOne says about the
 * source ("1080p on a 1080p screen"), its points what it gave. tests/bestMatch.test.ts fails when
 * a factor here has no row.
 */
export const FACTOR_LABELS: Record<Factor, string> = {
  resolution: "Resolution",
  overScreen: "Bigger than the screen",
  direct: "Direct link",
  cam: "CAM or telesync",
  otherEpisode: "Another episode",
  wrongTitle: "Another title",
  notOutYet: "Disc release of a new episode",
  bitrateLow: "Bitrate for its resolution",
  bitrateBelowOthers: "Bitrate under the others",
  bitrateAboveOthers: "Bitrate above the others",
  connectionTooSlow: "More than the connection carries",
  connectionTight: "Close to the connection's limit",
  hdr: "HDR",
  hdr10Plus: "HDR10+",
  dolbyVision: "Dolby Vision",
  dolbyVisionUnsupported: "Dolby Vision this device can't show",
  efficientCodec: "Hardware decoding",
  softwareDecode: "Software decoding",
  audioLanguage: "Audio language",
  audioMulti: "Multi-audio",
  audioOtherLanguage: "Audio in another language",
  preferredTag: "Preferred tags",
  preferredGroup: "Preferred release group",
  failRate: "Failed here before",
  playedThrough: "Played through here before",
  recentFail: "Failed recently",
  slowStart: "Slow to start here",
};

/** H.264-equivalent Mbps below which a file of each height is squeezed too small. */
export const BITRATE_FLOOR: Record<number, number> = { 2160: 8, 1440: 4, 1080: 2.5, 720: 1.2, 0: 0.6 };
/** Perceptual compression efficiency relative to H.264 (Netflix AV1/HEVC VMAF studies #467/#590/#614). */
export const CODEC_EFFICIENCY: Record<string, number> = { "H.264": 1, HEVC: 1.35, AV1: 1.6, AV2: 1.8 };
/** Scene-cut VBR peak burst headroom over average bitrate (Netflix #533/#628). */
export const BURST_MULTIPLIER = { remux: 1.5, hdr4k: 1.3, default: 1 } as const;
export const MIN_TRIES = 2;
export const RECENT_FAIL_HOURS = 24;
export const SLOW_START_MS = 10_000;
/** How long after an episode airs a disc release of it can't be out yet. */
export const NEW_EPISODE_DAYS = 28;

/** Viewing distance / screen class (Netflix VMAF v1: Phone@5H, TV@3H, Desktop@1.5H). */
export type DeviceForm = "phone" | "tablet" | "desktop" | "tv";

/** What this device can show and decode; `null` = couldn't tell (no points either way). */
export interface Device {
  /** The display's height as a video resolution (sources.ts' screenResolution). */
  screen: number;
  /** Settings → Sources: no bigger picture than the screen first. */
  preferScreen: boolean;
  hdr: boolean | null;
  dolbyVision: boolean | null;
  hevc: boolean | null;
  av1: boolean | null;
  /** 10-bit 4K hardware decode capability when probed separately from 1080p. */
  hevc4k?: boolean | null;
  av14k?: boolean | null;
  /** Viewing form factor for resolution uplift scaling and desktop dav1d SW decode nuance. */
  form?: DeviceForm;
}

/** How a kind of source has done on this device (sourceHistory.ts). */
export interface SourceRecord {
  tries: number;
  starts: number;
  fails: number;
  /** Starts that played to the end (or near it). */
  through: number;
  /** Sum over `starts` of how long each took to show a picture. */
  startMs: number;
  /** When it last failed (ms since the epoch). */
  lastFail?: number;
  /** Consecutive failures within the fast 30-minute outage window, when ≥ 2. */
  recentFails?: number;
}

export interface MatchContext {
  device: Device;
  /** What this connection has carried while playing, in Mbps. */
  connectionMbps: number | null;
  /** The title's (or episode's) length: bitrate = size ÷ runtime. */
  runtimeSec: number | null;
  /** Settings → Subtitles & Audio's audio language ("" = the file's own). */
  audioLanguage: string;
  /**
   * What "the file's own" (`audioLanguage` "") stands for: the language the title was made in when its details
   * say, else this device's. A file that's only a dub into another language isn't the file's own track.
   */
  ownLanguage?: { code: string; from: "title" | "device" };
  /** Settings → Sources' tags (sources.ts' TAG_LABELS keys). */
  preferredTags: string[];
  /** Settings → Anime's release groups, most preferred first. */
  preferredGroups: string[];
  history: (kind: "addon" | "group", name: string) => SourceRecord | undefined;
  now: number;
  /** When the episode aired (ms since the epoch), when known; null for a film or an unknown date. */
  aired?: number | null;
  /** Known titles for the requested show or film, so misindexed files of another title are demoted. */
  wantedTitle?: WantedTitle | null;
}

/** One row of a source's score table: `input` null where the factor doesn't apply. */
export interface FactorRow {
  factor: Factor;
  label: string;
  input: string | null;
  points: number;
}

export interface Match {
  score: number;
  reasons: ScoreReason[];
  /** Every factor in WEIGHTS, in order; their points add up to `score`. */
  factors: FactorRow[];
  /** Where the score puts it in the list it was scored with (ties share a place); only from scoreSources. */
  rank?: { position: number; of: number };
}

/** No device, connection, preferences or history known: only what the files say. */
export const NEUTRAL: MatchContext = {
  device: { screen: 2160, preferScreen: false, hdr: null, dolbyVision: null, hevc: null, av1: null },
  connectionMbps: null,
  runtimeSec: null,
  audioLanguage: "",
  preferredTags: [],
  preferredGroups: [],
  history: () => undefined,
  now: 0,
};

const resName = (r: number) => (r >= 2160 ? "4K" : `${r}p`);
const mbps = (n: number) => `${n >= 10 ? Math.round(n) : Math.round(n * 10) / 10} Mbps`;
/** The bucket a file's bitrate is compared in. */
const bucket = (r: RankedStream) => {
  const h = r.quality.resolution ?? 0;
  return h >= 2160 ? 2160 : h >= 1440 ? 1440 : h >= 1080 ? 1080 : h >= 720 ? 720 : 0;
};
/** Megabits per second, from the size and the runtime; null when either is unknown. */
export function bitrateMbps(r: RankedStream, runtimeSec: number | null): number | null {
  const size = r.quality.sizeBytes;
  if (!size || !runtimeSec || runtimeSec < 60) return null;
  return (size * 8) / runtimeSec / 1e6;
}
/** H.264-equivalent quality bitrate accounting for HEVC/AV1/AV2 coding efficiency. */
export function effectiveBitrateMbps(r: RankedStream, rawMbps: number): number {
  return rawMbps * (CODEC_EFFICIENCY[r.quality.codec ?? ""] ?? 1);
}
const HDR10_PLUS_RE = /^hdr10(?:\+|plus)$/i;
const GROUP_KEY_STRIP_RE = /[^\p{L}\p{N}]+/gu;
const ASCII_GROUP_STRIP_RE = /[^a-z0-9]+/g;

/** Peak burst factor over average bitrate for connection headroom checks. */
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

/** Resolution points scaled by viewing distance (Phone@5H flattens 4K uplift; TV@3H is modest; Desktop@1.5H is full). */
function resolutionPoints(h: number | undefined, form: DeviceForm | undefined): number {
  const W = WEIGHTS.resolution;
  if (h == null) return W.unknown;
  if (h >= 2160) return form === "phone" ? 36 : form === "tv" ? 38.5 : W[2160];
  if (h >= 1440) return form === "phone" ? 35.5 : form === "tv" ? 36.5 : W[1440];
  if (h >= 1080) return W[1080];
  if (h >= 720) return W[720];
  return W.below;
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

const round1 = (n: number) => Math.round(n * 10) / 10;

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
    hit = summarizeHistory(p.ctx.history("addon", addon));
    p.addonHistory.set(addon, hit);
  }
  return hit;
}

function getGroupHist(p: PreparedMatchContext, source: string): HistorySummary | null {
  let hit = p.groupHistory.get(source);
  if (hit === undefined) {
    hit = summarizeHistory(p.ctx.history("group", source));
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
function scoreNumeric(r: RankedStream, p: PreparedMatchContext, middle: number | null, wrongTitle: string | null): number {
  const W = WEIGHTS;
  const q = r.quality;
  const ctx = p.ctx;
  const d = ctx.device;
  let sum = 0;

  // Single-pass tag inspection for BluRay, Remux, HDR10+.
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

  // --- Tier 1: Safety & Compatibility Guardrails ---
  if (q.lowQualitySource) sum += W.cam;
  if (r.otherEpisode) sum += W.otherEpisode;
  if (wrongTitle) sum += W.wrongTitle;
  if (p.isNewEpisode && hasBluRay) sum += W.notOutYet;
  if (q.dolbyVision && !(q.hdr || hdr10p) && d.dolbyVision === false) sum += W.dolbyVisionUnsupported;

  // --- Tier 2: User, Device & Connection Constraints ---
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
    if (eff < BITRATE_FLOOR[b]) {
      sum += W.bitrateLow;
    } else if (b >= 1440 && eff < BITRATE_FLOOR[b] * 1.25) {
      sum += round1(W.bitrateLow * 0.6);
    } else if (middle != null && eff < middle * 0.5) {
      sum += W.bitrateBelowOthers;
    } else if (middle != null && eff >= middle * 1.3 && fits) {
      sum += W.bitrateAboveOthers;
    }
    if (conn != null) {
      if (peak >= conn * 0.9) sum += W.connectionTooSlow;
      else if (peak >= conn * 0.6) sum += W.connectionTight;
    }
  }

  const is4k = (h ?? 0) >= 2160;
  const codecCap =
    q.codec === "HEVC"
      ? (is4k && d.hevc4k !== undefined ? d.hevc4k : d.hevc)
      : q.codec === "AV1"
        ? (is4k && d.av14k !== undefined ? d.av14k : d.av1)
        : undefined;
  if (codecCap === true) {
    sum += W.efficientCodec;
  } else if (codecCap === false) {
    sum += is4k ? W.softwareDecode * 2 : q.codec === "AV1" && d.form === "desktop" ? -2 : W.softwareDecode;
  }

  if (p.pref) {
    const langs = q.languages;
    if (langs && langs.length > 0) {
      let matchedPref = false;
      let hasMulti = false;
      for (let i = 0; i < langs.length; i++) {
        const l = langs[i];
        if (langMatchesPre(l, p.prefNorm, p.prefBase)) {
          matchedPref = true;
          break;
        }
        if (l === "multi") hasMulti = true;
      }
      if (matchedPref) sum += W.audioLanguage;
      else if (hasMulti) sum += W.audioMulti;
      else sum += W.audioOtherLanguage;
    }
  }

  const addonH = getAddonHist(p, r.addon);
  const groupH = q.source ? getGroupHist(p, q.source) : null;
  let lastFail = 0;
  let burstFails = 0;
  if (addonH) {
    if (addonH.failPts) sum += addonH.failPts;
    if (addonH.throughPts) sum += addonH.throughPts;
    if (addonH.slowPts) sum += addonH.slowPts;
    lastFail = addonH.lastFail;
    burstFails = addonH.burstFails;
  }
  if (groupH) {
    if (groupH.failPts) sum += groupH.failPts;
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
      if (pts) sum += round1(pts);
    }
  }

  // --- Tier 3: Quality Tie-Breakers & Preferences ---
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
    let list = by.get(factor);
    if (!list) {
      list = [];
      by.set(factor, list);
    }
    list.push(x);
  };

  // --- Tier 1: Safety & Compatibility Guardrails ---
  if (q.lowQualitySource) add("cam", "CAM or telesync", W.cam);
  if (r.otherEpisode) add("otherEpisode", `The file says ${r.fileEpisode ?? "another episode"}`, W.otherEpisode);
  if (wrongTitle) add("wrongTitle", `The file says "${wrongTitle}"`, W.wrongTitle);
  const days = p.days;
  if (days != null && days < NEW_EPISODE_DAYS && (q.tags ?? []).includes("BluRay")) {
    const when = days < 0 ? "hasn't aired yet" : days < 1 ? "aired today" : `aired ${Math.floor(days)} day${Math.floor(days) === 1 ? "" : "s"} ago`;
    add("notOutYet", `A disc release, but the episode ${when}`, W.notOutYet);
  }
  const hdr10p = hasHdr10Plus(q);
  const hasHdrFallback = Boolean(q.hdr || hdr10p);
  if (q.dolbyVision && !hasHdrFallback && d.dolbyVision === false) {
    add("dolbyVisionUnsupported", "Dolby Vision only, which this device can't show", W.dolbyVisionUnsupported);
  }

  // --- Tier 2: User, Device & Connection Constraints ---
  const h = q.resolution;
  const onScreen = d.preferScreen ? ` on a ${resName(d.screen)} screen` : "";
  if (p.checkOverScreen && (h ?? 0) > p.screenCap) {
    add("overScreen", "Bigger than this screen shows", W.overScreen);
  }

  const rate = bitrateMbps(r, ctx.runtimeSec);
  if (rate != null && !q.lowQualitySource) {
    const b = bucket(r);
    const eff = effectiveBitrateMbps(r, rate);
    const burst = burstMultiplier(r);
    const peak = rate * burst;
    const fits = ctx.connectionMbps == null || peak < ctx.connectionMbps * 0.6;
    if (eff < BITRATE_FLOOR[b]) {
      add("bitrateLow", `${mbps(rate)} is low for ${b ? resName(b) : "its size"}`, W.bitrateLow);
    } else if (b >= 1440 && eff < BITRATE_FLOOR[b] * 1.25) {
      add("bitrateLow", `${mbps(rate)} is thin for ${resName(b)}`, W.bitrateLow * 0.6);
    } else if (middle != null && eff < middle * 0.5) {
      add("bitrateBelowOthers", `${mbps(rate)}, under half the other ${b ? resName(b) : "small"} files' ${mbps(middle)}`, W.bitrateBelowOthers);
    } else if (middle != null && eff >= middle * 1.3 && fits) {
      add("bitrateAboveOthers", `${mbps(rate)}, more detail than the other ${b ? resName(b) : "small"} files' ${mbps(middle)}`, W.bitrateAboveOthers);
    }
    if (ctx.connectionMbps != null) {
      const rateLabel = burst > 1 ? `${mbps(rate)} (peaks ~${mbps(peak)})` : mbps(rate);
      if (peak >= ctx.connectionMbps * 0.9) {
        add("connectionTooSlow", `${rateLabel} is more than this connection carries (${mbps(ctx.connectionMbps)})`, W.connectionTooSlow);
      } else if (peak >= ctx.connectionMbps * 0.6) {
        add("connectionTight", `${rateLabel} is close to this connection's ${mbps(ctx.connectionMbps)}`, W.connectionTight);
      }
    }
  }

  const is4k = (h ?? 0) >= 2160;
  const codecCap =
    q.codec === "HEVC"
      ? (is4k && d.hevc4k !== undefined ? d.hevc4k : d.hevc)
      : q.codec === "AV1"
        ? (is4k && d.av14k !== undefined ? d.av14k : d.av1)
        : undefined;
  if (codecCap === true) {
    add("efficientCodec", `${q.codec}, decoded by this device's hardware`, W.efficientCodec);
  } else if (codecCap === false) {
    const penalty = is4k ? W.softwareDecode * 2 : q.codec === "AV1" && d.form === "desktop" ? -2 : W.softwareDecode;
    add("softwareDecode", `${q.codec} without hardware decoding here`, penalty);
  }

  if (p.pref) {
    const langs = q.languages ?? [];
    const name = languageName(p.pref) ?? p.pref;
    const whose = !p.own ? "your language" : p.own.from === "title" ? "the title's own" : "this device's language";
    if (langs.some((l) => langMatches(l, p.pref!))) add("audioLanguage", `Audio in ${name}, ${whose}`, W.audioLanguage);
    else if (langs.includes("multi")) add("audioMulti", `Multi-audio, may have ${p.own ? name : "your language"}`, W.audioMulti);
    else if (langs.length) {
      const other = langs.map((l) => languageName(l) ?? l).join(", ");
      add("audioOtherLanguage", `Audio in ${other}, not ${name}`, W.audioOtherLanguage);
    }
  }

  const seen: [string, SourceRecord | undefined][] = [
    ["Add-on", getAddonHist(p, r.addon)?.rec],
    ["Release group", q.source ? getGroupHist(p, q.source)?.rec : undefined],
  ];
  let lastFail = 0;
  let burstFails = 0;
  for (const [who, rec] of seen) {
    if (!rec) continue;
    if (rec.tries >= MIN_TRIES && rec.fails) {
      const failsLabel = Number.isInteger(rec.fails) ? rec.fails : round1(rec.fails);
      const triesLabel = Number.isInteger(rec.tries) ? rec.tries : round1(rec.tries);
      add("failRate", `${who} failed ${failsLabel} of ${triesLabel} times here`, W.failRate * (rec.fails / rec.tries));
    }
    if (rec.starts >= MIN_TRIES && rec.through) {
      const throughLabel = Number.isInteger(rec.through) ? rec.through : round1(rec.through);
      const startsLabel = Number.isInteger(rec.starts) ? rec.starts : round1(rec.starts);
      add("playedThrough", `${who} played through ${throughLabel} of ${startsLabel} times here`, W.playedThrough * (rec.through / rec.starts));
    }
    if (rec.starts >= MIN_TRIES && rec.startMs / rec.starts > SLOW_START_MS) {
      add("slowStart", `${who} takes ${Math.round(rec.startMs / rec.starts / 1000)} s to start here`, W.slowStart);
    }
    lastFail = Math.max(lastFail, rec.lastFail ?? 0);
    burstFails = Math.max(burstFails, rec.recentFails ?? 0);
  }
  const hours = (ctx.now - lastFail) / 3_600_000;
  if (lastFail && hours >= 0 && hours < RECENT_FAIL_HOURS) {
    const burstScale = burstFails >= 2 && hours < 0.5 ? Math.min(1.5, 1 + 0.25 * (burstFails - 1)) : 1;
    const when = hours < 1 ? "within the hour" : `${Math.floor(hours)} h ago`;
    const suffix = burstScale > 1 ? ` (${burstFails}× in a row)` : "";
    add("recentFail", `Failed here ${when}${suffix}`, W.recentFail * (1 - hours / RECENT_FAIL_HOURS) * burstScale);
  }

  // --- Tier 3: Quality Tie-Breakers & Preferences ---
  const resPts = resolutionPoints(h, d.form);
  if (h == null) add("resolution", "Unknown resolution", resPts);
  else if (h >= 2160) add("resolution", `4K${onScreen}`, resPts);
  else if (h >= 1440) add("resolution", `1440p${onScreen}`, resPts);
  else if (h >= 1080) add("resolution", `1080p${onScreen}`, resPts);
  else if (h >= 720) add("resolution", `720p${onScreen}`, resPts);
  else add("resolution", "Below 720p", resPts);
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

class LazyMatch implements Match {
  score: number;
  rank?: { position: number; of: number };
  private _resolved?: { reasons: ScoreReason[]; factors: FactorRow[] };
  private readonly _r: RankedStream;
  private readonly _p: PreparedMatchContext;
  private readonly _middle: number | null;
  private readonly _wrongTitle: string | null;

  constructor(score: number, r: RankedStream, p: PreparedMatchContext, middle: number | null, wrongTitle: string | null) {
    this.score = score;
    this._r = r;
    this._p = p;
    this._middle = middle;
    this._wrongTitle = wrongTitle;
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
  const middle = computeMiddles(playable, ctx.runtimeSec);
  const prepared = prepareContext(ctx);
  const out = new Float64Array(pool.length);
  for (let i = 0; i < pool.length; i++) {
    const r = pool[i];
    out[i] = scoreNumeric(r, prepared, middle.get(bucket(r)) ?? null, null);
  }
  return out;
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
  const out = new Map<RankedStream, Match>();
  for (let i = 0; i < of; i++) {
    const r = streams[i];
    const mid = middle.get(bucket(r)) ?? null;
    const wt = wrongTitles.get(r) ?? null;
    const score = scoreNumeric(r, prepared, mid, wt);
    const m = new LazyMatch(score, r, prepared, mid, wt);
    matches[i] = m;
    out.set(r, m);
  }
  // Compute dense competition ranks (1 + count strictly greater) in O(N log N) instead of O(N²).
  if (of > 0) {
    matches.sort((a, b) => b.score - a.score);
    let pos = 1;
    for (let i = 0; i < of; i++) {
      if (i > 0 && matches[i].score < matches[i - 1].score) pos = i + 1;
      matches[i].rank = { position: pos, of };
    }
  }
  return out;
}

/** Top deciding factor deltas explaining why `#1` (`best`) outscored `candidate` (Netflix #596). */
export interface FactorDelta {
  factor: Factor;
  label: string;
  /** Negative means `best` beat `candidate` by `|delta|` points on this factor. */
  delta: number;
  candidatePoints: number;
  bestPoints: number;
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
