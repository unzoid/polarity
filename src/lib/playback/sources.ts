import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api";
import { keys } from "../net/queryKeys";
import { preferredGroups } from "../anime/groups";
import { usePref } from "../settings/prefs";
import { languageName, langMatches } from "./languages";
import { formatBytes } from "../format";
import { NEUTRAL, scorePoolNumbers, scoreSources, type Match, type MatchContext } from "./bestMatch";
import { detectDeviceForm, useDeviceCaps } from "./device";
import { knownReadiness } from "./readiness";
import { connectionMbps, sourceRecord } from "./sourceHistory";
import { findWrongTitles, type WantedTitle } from "./titleMatch";
import type { RankedStream, Settings, SourceSort } from "../types";

/**
 * Filtering and sorting a title's sources, shared by every source list (the
 * title page's sheet, TV mode's panel and the player's picker):
 *
 *  - which add-on, which resolution, which audio language;
 *  - a file-size range;
 *  - tags (Dolby Vision, HDR, Remux, Atmos…) that narrow the list one by one,
 *    some switched on by themselves when available (Settings → Sources);
 *  - "Best match" (bestMatch.ts): this screen, this device, this connection, your
 *    preferences and what played before.
 */

// --- This screen ---------------------------------------------------------

/** The display's real height in pixels (zoom and scaling don't fool it), as a video resolution. */
export function screenResolution(): number {
  const w = Math.round(window.screen.width * window.devicePixelRatio);
  const h = Math.round(window.screen.height * window.devicePixelRatio);
  const tall = Math.min(w, h);
  if (tall >= 2000 || Math.max(w, h) >= 3800) return 2160;
  if (tall >= 1300) return 1440;
  if (tall >= 1000) return 1080;
  if (tall >= 700) return 720;
  return 480;
}

// --- Facets --------------------------------------------------------------

export type ResKey = "2160" | "1080" | "720" | "other";

export const RES_LABELS: Record<ResKey, string> = { "2160": "4K", "1080": "1080p", "720": "720p", other: "SD / Unknown" };

export const resKey = (r: RankedStream): ResKey => {
  const v = r.quality.resolution;
  if (v === 2160) return "2160";
  if (v === 1080 || v === 1440) return "1080";
  if (v === 720) return "720";
  return "other";
};

/** The resolution bucket that suits this screen. */
export const screenResKey = (): ResKey => {
  const s = screenResolution();
  return s >= 2160 ? "2160" : s >= 1080 ? "1080" : "720";
};

/** Tag keys, in the order the chips show. */
export const TAG_LABELS: Record<string, string> = {
  dv: "Dolby Vision",
  "hdr10+": "HDR10+",
  hdr: "HDR",
  remux: "Remux",
  atmos: "Atmos",
  truehd: "TrueHD",
  "dts:x": "DTS:X",
  "dts-hd": "DTS-HD",
  "7.1": "7.1",
  "5.1": "5.1",
  "10-bit": "10-bit",
  hevc: "HEVC",
  av1: "AV1",
  av2: "AV2",
  "h.264": "H.264",
  imax: "IMAX",
  "3d": "3D",
  bluray: "BluRay",
  "web-dl": "WEB",
};

/** Tags offered in Settings → Sources to switch on by themselves. */
export const AUTO_TAG_CHOICES = ["dv", "hdr", "hdr10+", "remux", "atmos", "hevc", "10-bit"];

const CH_71_RE = /(?:^|\b)7\.1(?:\b|$)/;
const CH_51_RE = /(?:^|\b)5\.1(?:\b|$)/;
const DV_WORD_RE = /\bdv\b/;
const HDR_WORD_RE = /\bhdr\b|\bhdr10\b/;
const AV1_WORD_RE = /\bav1\b/;
const HEVC_WORD_RE = /\bhevc\b|\bx265\b|\bh\.?265\b/;
const D3_WORD_RE = /\b3d\b/;
const SIZE_TAIL_RE = / · [\d.]+ [MGT]B$/;
const ON_SCREEN_RE = /on a \S+ screen$/;

const tagsCache = new WeakMap<RankedStream, string[]>();
const rowCache = new WeakMap<RankedStream, { title: string; size: string | null; detail: string }>();
const badgesCache = new WeakMap<RankedStream, SourceBadge[]>();

export function tagsOf(r: RankedStream): string[] {
  const hit = tagsCache.get(r);
  if (hit) return hit;
  const q = r.quality;
  const out = new Set<string>();
  if (q.dolbyVision) out.add("dv");
  if (q.hdr10Plus) {
    out.add("hdr10+");
    out.add("hdr");
  }
  if (q.hdr) out.add("hdr");
  const addRaw = (raw?: string) => {
    if (!raw) return;
    const low = raw.trim().toLowerCase();
    if (!low) return;
    out.add(low);
    if (low === "remux") return;
    if (low === "bluray" || low === "web-dl" || low === "atmos" || low === "truehd" || low === "10-bit" || low === "hevc" || low === "av1" || low === "av2" || low === "h.264" || low === "imax" || low === "3d" || low === "7.1" || low === "5.1" || low === "dts:x" || low === "dts-hd") return;
    if (low === "hdr10+") {
      out.add("hdr10+");
      return;
    }
    if (low.includes("dolby vision") || low === "dovi") out.add("dv");
    if (low.includes("hdr10+") || low.includes("hdr10plus")) out.add("hdr10+");
    else if (low.startsWith("hdr")) out.add("hdr");
    if (low.includes("truehd")) out.add("truehd");
    if (low.includes("atmos")) out.add("atmos");
    if (low.includes("dts:x") || low.includes("dtsx")) out.add("dts:x");
    else if (low.includes("dts-hd") || low.includes("dtshd")) out.add("dts-hd");
    if (low.includes("7.1") && CH_71_RE.test(low)) out.add("7.1");
    if (low.includes("5.1") && CH_51_RE.test(low)) out.add("5.1");
    if (low.includes("hevc") || low === "x265" || low === "h.265" || low === "h265") out.add("hevc");
    if (low === "h264" || low === "x264" || low === "avc") out.add("h.264");
    if (low.includes("10-bit") || low.includes("10bit")) out.add("10-bit");
    if (low.includes("remux")) out.add("remux");
    if (low.includes("imax")) out.add("imax");
  };
  const tags = q.tags;
  if (tags) {
    for (let i = 0; i < tags.length; i++) addRaw(tags[i]);
  }
  addRaw(q.codec);
  const res = [...out];
  tagsCache.set(r, res);
  return res;
}

export type SourceBadgeKind = "range" | "audio" | "codec" | "edition";

export interface SourceBadge {
  key: string;
  label: string;
  kind: SourceBadgeKind;
}

/**
 * Crisp micro-badges for Dynamic Range, Audio, Codec and Edition derived directly from `r.quality`
 * (even when `r.label` is minimal, e.g. `"2160p"`), omitting any token already named in `sourceRow(r).title`.
 */
export function sourceBadges(r: RankedStream): SourceBadge[] {
  const cached = badgesCache.get(r);
  if (cached) return cached;
  const has = new Set(tagsOf(r));
  const title = sourceRow(r).title.toLowerCase();
  const badges: SourceBadge[] = [];

  // Dynamic range: DV, HDR10+, or HDR.
  if (has.has("dv") && !title.includes("dolby vision") && !DV_WORD_RE.test(title)) {
    badges.push({ key: "dv", label: "DV", kind: "range" });
  }
  if (has.has("hdr10+") && !title.includes("hdr10+")) {
    badges.push({ key: "hdr10+", label: "HDR10+", kind: "range" });
  } else if (!has.has("dv") && has.has("hdr") && !HDR_WORD_RE.test(title)) {
    badges.push({ key: "hdr", label: "HDR", kind: "range" });
  }

  // Audio format & channels.
  if (has.has("atmos") && !title.includes("atmos")) badges.push({ key: "atmos", label: "Atmos", kind: "audio" });
  if (has.has("truehd") && !title.includes("truehd")) badges.push({ key: "truehd", label: "TrueHD", kind: "audio" });
  if (has.has("dts:x") && !title.includes("dts:x")) badges.push({ key: "dts:x", label: "DTS:X", kind: "audio" });
  else if (has.has("dts-hd") && !title.includes("dts-hd")) badges.push({ key: "dts-hd", label: "DTS-HD", kind: "audio" });
  if (has.has("7.1") && (!title.includes("7.1") || !CH_71_RE.test(title))) badges.push({ key: "7.1", label: "7.1", kind: "audio" });
  else if (has.has("5.1") && (!title.includes("5.1") || !CH_51_RE.test(title))) badges.push({ key: "5.1", label: "5.1", kind: "audio" });

  // Video codec.
  if (has.has("av1") && !AV1_WORD_RE.test(title)) {
    badges.push({ key: "av1", label: "AV1", kind: "codec" });
  } else if (has.has("hevc") && !HEVC_WORD_RE.test(title)) {
    badges.push({ key: "hevc", label: "HEVC", kind: "codec" });
  }

  // Edition / mastering tags.
  if (has.has("remux") && !title.includes("remux")) badges.push({ key: "remux", label: "Remux", kind: "edition" });
  if (has.has("imax") && !title.includes("imax")) badges.push({ key: "imax", label: "IMAX", kind: "edition" });
  if (has.has("10-bit") && !title.includes("10-bit") && !title.includes("10bit")) {
    badges.push({ key: "10-bit", label: "10-bit", kind: "edition" });
  }
  if (has.has("3d") && !D3_WORD_RE.test(title)) badges.push({ key: "3d", label: "3D", kind: "edition" });

  badgesCache.set(r, badges);
  return badges;
}

/** Concise positive reasons why the top Best Match source won for this screen and connection. */
export function featuredMatchSummary(match: Match | undefined): string | null {
  if (!match) return null;
  const positives = match.reasons
    .filter((r) => r.points > 0 && r.reason !== "Unknown resolution")
    .sort((a, b) => b.points - a.points);
  if (!positives.length) return null;

  const concise = (reason: string): string => {
    if (ON_SCREEN_RE.test(reason)) return "Fits this display";
    if (reason === "Dolby Vision on an HDR screen") return "Dolby Vision";
    if (reason === "HDR10+ on an HDR screen") return "HDR10+";
    if (reason === "HDR on an HDR screen") return "HDR display";
    if (reason.endsWith(", decoded by this device's hardware")) {
      return `${reason.split(",")[0]} hardware decode`;
    }
    if (reason.startsWith("Audio in ")) {
      if (reason.endsWith(", the title's own")) return "Original audio";
      const lang = reason.replace(/^Audio in /, "").split(",")[0];
      return `${lang} audio`;
    }
    if (reason.startsWith("Multi-audio")) return "Multi-audio";
    if (reason.endsWith(", which you prefer")) return `${reason.replace(/, which you prefer$/, "")} preferred`;
    if (reason.endsWith(", a release group you prefer")) return `${reason.split(",")[0]} preferred`;
    if (reason.includes("more detail than the other")) return "High bitrate";
    if (reason.startsWith("Release group played through") || reason.startsWith("Add-on played through")) return "Reliable source";
    if (reason === "Direct link") return "Direct stream";
    return reason;
  };

  const out: string[] = [];
  for (const r of positives) {
    const label = concise(r.reason);
    if (label && !out.includes(label)) out.push(label);
    if (out.length >= 3) break;
  }
  return out.length ? out.join(" · ") : null;
}

/** Sources that say nothing about their audio are counted as English (the usual original). */
const langsOf = (r: RankedStream) => (r.quality.languages?.length ? r.quality.languages : ["en"]);

const GB = 1e9;

export const languageLabel = (code: string) => (code === "multi" ? "Multi-audio" : (languageName(code) ?? code.toUpperCase()));

/** "English, Italian +3": the first two audio languages, then a count. */
export function languagesShort(codes: string[] | undefined) {
  if (!codes?.length) return null;
  const names = codes.map(languageLabel);
  return names.length > 2 ? `${names.slice(0, 2).join(", ")} +${names.length - 2}` : names.join(", ");
}

/**
 * One source as a list row shows it: the picture ("4K · Dolby Vision · HEVC")
 * as the title, the size set apart, and the where-from as one quiet line.
 * The ranker's label ends in the size; it's split off so it can align right.
 */
export function sourceRow(r: RankedStream) {
  const cached = rowCache.get(r);
  if (cached) return cached;
  const langs = languagesShort(r.quality.languages);
  let detail = r.addon || "";
  if (r.quality.source) detail = detail ? `${detail} · ${r.quality.source}` : r.quality.source;
  if (langs) detail = detail ? `${detail} · ${langs}` : langs;
  const out = {
    // A source the add-on says nothing about still gets a title, not an empty line.
    title: r.label.replace(SIZE_TAIL_RE, "") || "Unknown quality",
    size: r.quality.sizeBytes ? formatBytes(r.quality.sizeBytes) : null,
    detail,
  };
  rowCache.set(r, out);
  return out;
}

// --- Sorting -------------------------------------------------------------

const res = (r: RankedStream) => r.quality.resolution ?? 0;
const size = (r: RankedStream) => r.quality.sizeBytes ?? 0;

/** When an episode aired (ms), from its show's meta: null for a film, or a date the meta doesn't give. */
export function airedAt(meta: { videos?: { id: string; released?: string }[] } | undefined, videoId: string): number | null {
  const released = meta?.videos?.find((v) => v.id === videoId)?.released;
  const t = released ? Date.parse(released) : NaN;
  return Number.isFinite(t) ? t : null;
}

/** This device's language (ISO 639-1), from the system's: "" when it can't be told. */
function deviceLanguage(): string {
  try {
    return (navigator.language || "").split("-")[0].toLowerCase();
  } catch {
    return "";
  }
}

/**
 * What Best Match weighs a list against (bestMatch.ts): this device, the connection, your settings, what played before.
 * `original`: the language the title was made in (its details' originalLanguage), which "the file's own" audio means.
 */
export function useMatchContext(
  settings: Settings | undefined,
  runtimeSec?: number | null,
  aired?: number | null,
  original?: string | null,
  wantedTitle?: WantedTitle | null,
): MatchContext {
  const hwdec = usePref("hwdec");
  const animePreferredGroups = usePref("animePreferredGroups");
  const engine = useQuery({ queryKey: keys.mpv, queryFn: api.mpvAvailable, staleTime: Infinity });
  const caps = useDeviceCaps(engine.isFetched ? (engine.data ? "mpv" : "html") : null, hwdec);
  const screen = useMemo(screenResolution, []);
  const form = useMemo(detectDeviceForm, []);
  const preferScreen = settings?.preferScreenResolution ?? true;
  const groups = useMemo(() => preferredGroups(animePreferredGroups), [animePreferredGroups]);
  const tags = settings?.sourceAutoTags;
  const audio = settings?.audioLanguage ?? "";
  const own = useMemo((): MatchContext["ownLanguage"] => {
    if (original) return { code: original, from: "title" };
    const device = deviceLanguage();
    return device ? { code: device, from: "device" } : undefined;
  }, [original]);
  const titleKey = wantedTitle ? `${wantedTitle.names.join("\0")}\u0001${wantedTitle.episodeTitle ?? ""}\u0001${wantedTitle.originalLanguage ?? ""}\u0001${wantedTitle.isSeries ? 1 : 0}` : "";
  return useMemo(
    () => ({
      device: { screen, preferScreen, form, ...caps },
      connectionMbps: connectionMbps(),
      runtimeSec: runtimeSec || null,
      audioLanguage: audio,
      ownLanguage: own,
      preferredTags: tags ?? [],
      preferredGroups: groups,
      history: sourceRecord,
      now: Date.now(),
      aired: aired ?? null,
      wantedTitle: wantedTitle ?? null,
    }),
    // The capabilities and wantedTitle are fresh objects each render; their values are what count.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [screen, preferScreen, form, caps.hdr, caps.dolbyVision, caps.hevc, caps.av1, caps.hevc4k, caps.av14k, runtimeSec, audio, own, tags, groups, aired, titleKey],
  );
}

export const SORTS: Record<SourceSort, string> = {
  best: "Best Match",
  quality: "Highest Quality",
  sizeDesc: "Largest File",
  sizeAsc: "Smallest File",
};

/** `scores`: Best Match's, for "best". */
export function compareBy(sort: SourceSort, scores: ReadonlyMap<RankedStream, Match>) {
  const best = (r: RankedStream) => scores.get(r)?.score ?? 0;
  switch (sort) {
    case "quality":
      return (a: RankedStream, b: RankedStream) => res(b) - res(a) || size(b) - size(a);
    case "sizeDesc":
      return (a: RankedStream, b: RankedStream) => size(b) - size(a);
    case "sizeAsc":
      return (a: RankedStream, b: RankedStream) => (size(a) || Infinity) - (size(b) || Infinity);
    default:
      return (a: RankedStream, b: RankedStream) => best(b) - best(a);
  }
}

// --- Filter --------------------------------------------------------------

export interface SourceFilter {
  addon: string | null;
  res: ResKey | null;
  lang: string | null;
  /** GB, inclusive; null = any. Sources of unknown size always pass. */
  size: [number, number] | null;
  tags: string[];
  /** Release group or site (StreamQuality.source). */
  source: string | null;
}

export const NO_FILTER: SourceFilter = { addon: null, res: null, lang: null, size: null, tags: [], source: null };

/**
 * Whether a source has this audio language. "Multi-audio" (MULTI, Dual Audio)
 * releases rarely list what's inside, but almost always carry the original
 * and English: they count for every language, so asking for Japanese still
 * finds the dual-audio anime release. The Multi-audio choice itself is only those.
 */
function hasLanguage(r: RankedStream, code: string) {
  const langs = langsOf(r);
  return langs.includes(code) || (code !== "multi" && langs.includes("multi"));
}

export function matches(r: RankedStream, f: SourceFilter, skip?: keyof SourceFilter) {
  if (skip !== "addon" && f.addon && r.addon !== f.addon) return false;
  if (skip !== "res" && f.res && resKey(r) !== f.res) return false;
  if (skip !== "lang" && f.lang && !hasLanguage(r, f.lang)) return false;
  if (skip !== "source" && f.source && r.quality.source !== f.source) return false;
  if (skip !== "size" && f.size && r.quality.sizeBytes) {
    const gb = r.quality.sizeBytes / GB;
    if (gb < f.size[0] - 0.05 || gb > f.size[1] + 0.05) return false;
  }
  if (skip !== "tags" && f.tags.length) {
    const has = tagsOf(r);
    if (!f.tags.every((t) => has.includes(t))) return false;
  }
  return true;
}

/**
 * The filters a list opens with: tags from Settings → Sources that some
 * source has, and the preferred audio language if any source offers it.
 */
export function defaultFilter(streams: RankedStream[], settings?: Settings): SourceFilter {
  const autoTags = settings?.sourceAutoTags;
  const kept: string[] = [];
  if (autoTags && autoTags.length > 0 && streams.length > 0) {
    let remaining: RankedStream[] = streams;
    for (let ti = 0; ti < autoTags.length; ti++) {
      const t = autoTags[ti];
      const next: RankedStream[] = [];
      for (let i = 0; i < remaining.length; i++) {
        if (tagsOf(remaining[i]).includes(t)) next.push(remaining[i]);
      }
      if (next.length > 0) {
        kept.push(t);
        remaining = next;
      }
    }
  }
  const pref = settings?.audioLanguage;
  let lang: string | null = null;
  if (pref && !langMatches("en", pref)) {
    outer: for (let i = 0; i < streams.length; i++) {
      const langs = streams[i].quality.languages;
      if (!langs) continue;
      for (let j = 0; j < langs.length; j++) {
        if (langMatches(langs[j], pref)) {
          lang = langs[j];
          break outer;
        }
      }
    }
  }
  return kept.length === 0 && lang === null ? NO_FILTER : { ...NO_FILTER, tags: kept, lang };
}

/**
 * The order the player tries sources in on its own (auto-pick): CAM rips and other episodes' files out,
 * the filters you set in the player for this show if they leave something
 * (so the next episode is the same kind of file), else the list's default
 * filters if they do, best match (or your sort) first — demoting links already
 * known not ready, and preferring the binge group already playing for this show.
 */
export function autoPickOrder(streams: RankedStream[], settings?: Settings, show?: string, ctx: MatchContext = NEUTRAL) {
  const wrongTitles = findWrongTitles(streams, ctx.wantedTitle);
  const playable: RankedStream[] = [];
  for (let i = 0; i < streams.length; i++) {
    const s = streams[i];
    if (!s.quality.lowQualitySource && !s.otherEpisode && !wrongTitles.has(s)) playable.push(s);
  }
  if (playable.length <= 1) return playable;
  const kept = show ? playerChoices.get(show) : undefined;
  const yours = kept ? playable.filter((r) => matches(r, kept.filter)) : [];
  let pool: RankedStream[];
  if (yours.length) {
    pool = yours;
  } else {
    const f = defaultFilter(playable, settings);
    const preferred = f === NO_FILTER ? playable : playable.filter((r) => matches(r, f));
    pool = preferred.length ? preferred : playable;
  }
  const sort = kept?.sort ?? "best";
  const group = show ? bingeGroups.get(show) : undefined;
  const n = pool.length;
  if (sort === "best") {
    const scores = scorePoolNumbers(playable, pool, ctx);
    const wrapped = new Array<{ r: RankedStream; i: number; dead: number; binge: number; score: number }>(n);
    for (let i = 0; i < n; i++) {
      const r = pool[i];
      const url = r.stream.url;
      wrapped[i] = {
        r,
        i,
        dead: url && knownReadiness(url)?.state === "notReady" ? 1 : 0,
        binge: group && r.stream.behaviorHints?.bingeGroup === group ? 1 : 0,
        score: scores[i],
      };
    }
    wrapped.sort((a, b) => a.dead - b.dead || b.binge - a.binge || b.score - a.score || a.i - b.i);
    const out = new Array<RankedStream>(n);
    for (let i = 0; i < n; i++) out[i] = wrapped[i].r;
    return out;
  }
  const cmp = compareBy(sort, EMPTY_SCORES);
  const wrapped = new Array<{ r: RankedStream; i: number; dead: number; binge: number }>(n);
  for (let i = 0; i < n; i++) {
    const r = pool[i];
    const url = r.stream.url;
    wrapped[i] = {
      r,
      i,
      dead: url && knownReadiness(url)?.state === "notReady" ? 1 : 0,
      binge: group && r.stream.behaviorHints?.bingeGroup === group ? 1 : 0,
    };
  }
  wrapped.sort((a, b) => a.dead - b.dead || b.binge - a.binge || cmp(a.r, b.r) || a.i - b.i);
  const out = new Array<RankedStream>(n);
  for (let i = 0; i < n; i++) out[i] = wrapped[i].r;
  return out;
}

const EMPTY_SCORES: ReadonlyMap<RankedStream, Match> = new Map();

/**
 * The filters and sort you set in the player, per show, while it stays open.
 * The player is rebuilt for every episode and every source you pick
 * (PlayerLayer keys it on both), which used to put them back to the defaults
 * each time. PlayerLayer forgets them when the player closes; the title
 * page's source lists aren't affected.
 */
const playerChoices = new Map<string, { filter: SourceFilter; sort: SourceSort }>();
/** The release bingeGroup last played for a show while the player stays open, for consistent next episodes. */
const bingeGroups = new Map<string, string>();

export function rememberBingeGroup(show: string, group?: unknown) {
  if (typeof group === "string" && group.trim()) bingeGroups.set(show, group);
}

export const bingeGroupOf = (show: string) => bingeGroups.get(show);

/** The player closed: its next visit starts from the defaults again. */
export const forgetPlayerSourceChoices = () => {
  playerChoices.clear();
  bingeGroups.clear();
};

export interface Facet<K extends string = string> {
  key: K;
  label: string;
  count: number;
}

/**
 * A source list's filters, sort and the resulting view. Each facet counts
 * what the *other* filters leave, so a choice never shows a dead end. The
 * defaults apply once, when the list first arrives.
 *
 * `show`: the player's list for this show. It starts from what you last set
 * in the player for it (while the player stays open), as long as that leaves
 * something here, and remembers what you change.
 *
 * `runtimeSec`: the title's length, for Best Match's bitrates; `aired`: the episode's air date (airedAt), for its disc releases;
 * `original`: the language it was made in, for Best Match's audio when the setting is the file's own.
 */
function seedFilter(streams: RankedStream[], settings: Settings | undefined, show: string | undefined): SourceFilter {
  const kept = show ? playerChoices.get(show)?.filter : undefined;
  return kept && streams.some((r) => matches(r, kept)) ? kept : defaultFilter(streams, settings);
}

export function useSourceFilters(
  streams: RankedStream[] | undefined,
  settings: Settings | undefined,
  show?: string,
  runtimeSec?: number | null,
  aired?: number | null,
  original?: string | null,
  wantedTitle?: WantedTitle | null,
) {
  const seeded = useRef<RankedStream[] | null>(streams?.length ? streams : null);
  const [filter, setFilter] = useState<SourceFilter>(() =>
    streams?.length ? seedFilter(streams, settings, show) : NO_FILTER,
  );
  const [sort, setSortState] = useState<SourceSort>(
    () => (show && playerChoices.get(show)?.sort) || (settings?.sourceSort && settings.sourceSort in SORTS ? settings.sourceSort : "best"),
  );
  useEffect(() => {
    if (!streams?.length || seeded.current === streams) return;
    const first = seeded.current == null;
    seeded.current = streams;
    if (!first) return;
    const next = seedFilter(streams, settings, show);
    if (next !== NO_FILTER) setFilter(next);
  }, [streams, settings, show]);

  // Only your own changes are remembered, not the defaults a list opens with.
  const touched = useRef(false);
  useEffect(() => {
    if (show && touched.current) playerChoices.set(show, { filter, sort });
  }, [show, filter, sort]);
  const change = (next: (f: SourceFilter) => SourceFilter) => {
    touched.current = true;
    setFilter(next);
  };
  const setSort = (s: SourceSort) => {
    touched.current = true;
    setSortState(s);
  };

  const screenRes = useMemo(screenResKey, []);
  const ctx = useMatchContext(settings, runtimeSec, aired, original, wantedTitle);
  // Settings → Sources: filters narrow the list, or only order it.
  const hide = settings?.sourceFiltersHide ?? false;
  const all = useMemo(() => streams ?? [], [streams]);
  const wrongTitles = useMemo(() => findWrongTitles(all, ctx.wantedTitle), [all, ctx.wantedTitle]);
  const scores = useMemo(() => scoreSources(all, ctx, wrongTitles), [all, ctx, wrongTitles]);

  const view = useMemo(() => {
    const isBest = sort === "best";
    const cmp = isBest ? null : compareBy(sort, scores);
    const items: { r: RankedStream; i: number; match: boolean; other: boolean; score: number }[] = [];
    for (let i = 0; i < all.length; i++) {
      const r = all[i];
      const match = matches(r, filter);
      if (hide && !match) continue;
      items.push({
        r,
        i,
        match,
        other: !!r.otherEpisode || wrongTitles.has(r),
        score: isBest ? (scores.get(r)?.score ?? 0) : 0,
      });
    }
    // Without hiding, what matches comes first and the rest follows, each in sort order; files of
    // other episodes or other titles come after all of it.
    items.sort((a, b) =>
      Number(a.other) - Number(b.other) ||
      Number(b.match) - Number(a.match) ||
      (isBest ? b.score - a.score : cmp!(a.r, b.r)) ||
      a.i - b.i,
    );
    return items;
  }, [all, filter, sort, scores, hide, wrongTitles]);
  /** How many of `view`, from the top, match the filters (the rest are "other sources", then "other episodes / titles"). */
  const { matched, otherEpisodes } = useMemo(() => {
    let m = 0;
    let firstOther = -1;
    for (let i = 0; i < view.length; i++) {
      const x = view[i];
      if (x.other) {
        if (firstOther < 0) firstOther = i;
      } else if (x.match) {
        m++;
      }
    }
    return { matched: m, otherEpisodes: firstOther };
  }, [view]);

  const bestMatch = useMemo(() => {
    for (const m of scores.values()) if (m.rank?.position === 1) return m;
    return undefined;
  }, [scores]);

  const facets = useMemo(() => {
    const addons = new Map<string, number>();
    const addonOrder: string[] = [];
    const seenAddons = new Set<string>();
    const sourceCounts = new Map<string, number>();
    const seenSources = new Set<string>();
    const resCounts = new Map<ResKey, number>();
    const seenRes = new Set<ResKey>();
    const langSet = new Set<string>();
    const langMatching: RankedStream[] = [];
    let maxBytes = 0;

    for (let i = 0; i < all.length; i++) {
      const r = all[i];
      if (!seenAddons.has(r.addon)) {
        seenAddons.add(r.addon);
        addonOrder.push(r.addon);
      }
      if (r.quality.source) seenSources.add(r.quality.source);
      const rk = resKey(r);
      seenRes.add(rk);
      const rl = langsOf(r);
      for (let j = 0; j < rl.length; j++) langSet.add(rl[j]);
      const b = r.quality.sizeBytes ?? 0;
      if (b > maxBytes) maxBytes = b;

      if (matches(r, filter, "addon")) addons.set(r.addon, (addons.get(r.addon) ?? 0) + 1);
      if (r.quality.source && matches(r, filter, "source")) sourceCounts.set(r.quality.source, (sourceCounts.get(r.quality.source) ?? 0) + 1);
      if (matches(r, filter, "res")) resCounts.set(rk, (resCounts.get(rk) ?? 0) + 1);
      if (matches(r, filter, "lang")) langMatching.push(r);
    }

    const langCodes = [...langSet];
    const langs = new Map<string, number>();
    let multiCount = 0;
    for (let i = 0; i < langMatching.length; i++) {
      const rl = langsOf(langMatching[i]);
      if (rl.length === 1) {
        const c = rl[0];
        if (c === "multi") multiCount++;
        else langs.set(c, (langs.get(c) ?? 0) + 1);
      } else if (rl.includes("multi")) {
        multiCount++;
      } else {
        for (let j = 0; j < rl.length; j++) {
          const c = rl[j];
          if (rl.indexOf(c) === j) langs.set(c, (langs.get(c) ?? 0) + 1);
        }
      }
    }
    if (multiCount > 0) {
      for (let i = 0; i < langCodes.length; i++) {
        const c = langCodes[i];
        langs.set(c, (langs.get(c) ?? 0) + multiCount);
      }
    }

    // Tags narrow together (all of them must match): count within what's shown.
    const tagCounts = new Map<string, number>();
    for (const { r, match } of view) if (match) for (const t of tagsOf(r)) tagCounts.set(t, (tagCounts.get(t) ?? 0) + 1);
    const base = matched;
    const maxGb = maxBytes > 0 ? Math.ceil(maxBytes / GB) : 0;
    return {
      addons: addonOrder.map((a) => ({ key: a, label: a, count: addons.get(a) ?? 0 })),
      // Most sources first; a group with one file isn't much of a choice, but stays findable.
      sources: [...seenSources]
        .map((k) => ({ key: k, label: k, count: sourceCounts.get(k) ?? 0 }))
        .sort((a, b) => b.count - a.count || a.label.localeCompare(b.label)),
      res: (["2160", "1080", "720", "other"] as ResKey[])
        .filter((k) => seenRes.has(k))
        .map((k) => ({ key: k, label: RES_LABELS[k], count: resCounts.get(k) ?? 0 })),
      langs: langCodes
        .map((code) => ({ key: code, label: languageLabel(code), count: langs.get(code) ?? 0 }))
        .sort((a, b) => b.count - a.count || a.label.localeCompare(b.label)),
      // A tag every listed source has filters nothing; leave it out unless it's on.
      tags: Object.keys(TAG_LABELS)
        .filter((k) => filter.tags.includes(k) || ((tagCounts.get(k) ?? 0) > 0 && (tagCounts.get(k) ?? 0) < base))
        .map((k) => ({ key: k, label: TAG_LABELS[k], count: tagCounts.get(k) ?? 0 })),
      maxGb,
    };
  }, [all, filter, view, matched]);

  const active =
    !!filter.addon || !!filter.res || !!filter.lang || !!filter.size || !!filter.source || filter.tags.length > 0;

  return {
    filter,
    set: (patch: Partial<SourceFilter>) => change((f) => ({ ...f, ...patch })),
    toggleTag: (t: string) =>
      change((f) => ({ ...f, tags: f.tags.includes(t) ? f.tags.filter((x) => x !== t) : [...f.tags, t] })),
    clear: () => change(() => NO_FILTER),
    active,
    sort,
    setSort,
    /** The visible sources, each with its index in the ranked list (ids stay stable). */
    view,
    matched,
    otherEpisodes: otherEpisodes < 0 ? view.length : otherEpisodes,
    /** Filters order the list rather than hide (Settings → Sources). */
    soft: !hide,
    total: all.length,
    /** Best Match's score and reasons for a source of this list. */
    match: (r: RankedStream) => scores.get(r),
    /** The other title this file names when flagged as a misindex, else undefined. */
    wrongTitle: (r: RankedStream) => wrongTitles.get(r),
    /** The #1 ranked Match in this list (for differential "Why #1 beat this" inspection). */
    bestMatch,
    facets,
    screenRes,
  };
}

export type SourceFilters = ReturnType<typeof useSourceFilters>;
