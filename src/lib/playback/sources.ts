import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api";
import { getLocale, t, useLocale } from "../i18n";
import { keys } from "../net/queryKeys";
import { preferredGroups } from "../anime/shelves";
import { usePref } from "../settings/prefs";
import { languageName, langMatches } from "./languages";
import { formatBytes } from "../format";
import { bestScoredMatch, NEUTRAL, scorePoolWithPenalties, scoreSources, type Match, type MatchContext } from "./bestMatch";
import { detectDeviceForm, useDeviceCaps } from "./device";
import { knownReadiness } from "./readiness";
import { connectionMbps, sourceRecord } from "./sourceHistory";
import { findWrongTitles, type WantedTitle } from "./titleMatch";
import type { RankedStream, Settings, SourceSort } from "../types";

export function screenResolution(): number {
  const w = Math.round(window.screen.width * window.devicePixelRatio);
  const h = Math.round(window.screen.height * window.devicePixelRatio);
  const tall = Math.min(w, h);
  if (tall >= 2000 || Math.max(w, h) >= 3800) return 2160;
  return tall >= 1300 ? 1440 : tall >= 1000 ? 1080 : tall >= 700 ? 720 : 480;
}

export type ResKey = "2160" | "1080" | "720" | "other";
export const RES_LABELS: Record<ResKey, string> = {
  "2160": "4K",
  "1080": "1080p",
  "720": "720p",
  get other() { return t("player.sources.sdUnknown"); },
};
export const resKey = (r: RankedStream): ResKey => {
  const v = r.quality.resolution;
  return v === 2160 ? "2160" : v === 1080 || v === 1440 ? "1080" : v === 720 ? "720" : "other";
};
export const screenResKey = (): ResKey => {
  const s = screenResolution();
  return s >= 2160 ? "2160" : s >= 1080 ? "1080" : "720";
};

export const TAG_LABELS: Record<string, string> = {
  dv: "Dolby Vision", "hdr10+": "HDR10+", hdr: "HDR", remux: "Remux", atmos: "Atmos", truehd: "TrueHD",
  "dts:x": "DTS:X", "dts-hd": "DTS-HD", "7.1": "7.1", "5.1": "5.1", "10-bit": "10-bit",
  hevc: "HEVC", av1: "AV1", av2: "AV2", "h.264": "H.264", imax: "IMAX", "3d": "3D", bluray: "BluRay", "web-dl": "WEB",
};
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
let rowCacheLocale = getLocale();
let rowCache = new WeakMap<RankedStream, { title: string; size: string | null; detail: string }>();
const badgesCache = new WeakMap<RankedStream, SourceBadge[]>();

export function tagsOf(r: RankedStream): string[] {
  const hit = tagsCache.get(r);
  if (hit) return hit;
  const q = r.quality;
  const out = new Set<string>();
  if (q.dolbyVision) out.add("dv");
  if (q.hdr10Plus) out.add("hdr10+").add("hdr");
  if (q.hdr) out.add("hdr");
  const addRaw = (raw?: string) => {
    if (!raw) return;
    const low = raw.trim().toLowerCase();
    if (!low) return;
    out.add(low);
    if (low === "remux") return;
    if (low === "bluray" || low === "web-dl" || low === "atmos" || low === "truehd" || low === "10-bit" || low === "hevc" || low === "av1" || low === "av2" || low === "h.264" || low === "imax" || low === "3d" || low === "7.1" || low === "5.1" || low === "dts:x" || low === "dts-hd") return;
    if (low === "hdr10+") { out.add("hdr10+"); return; }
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
  if (tags) for (let i = 0; i < tags.length; i++) addRaw(tags[i]);
  addRaw(q.codec);
  const res = [...out];
  tagsCache.set(r, res);
  return res;
}

export type SourceBadgeKind = "range" | "audio" | "codec" | "edition";
export interface SourceBadge { key: string; label: string; kind: SourceBadgeKind }

export function sourceBadges(r: RankedStream): SourceBadge[] {
  const cached = badgesCache.get(r);
  if (cached) return cached;
  const has = new Set(tagsOf(r));
  const title = sourceRow(r).title.toLowerCase();
  const badges: SourceBadge[] = [];

  if (has.has("dv") && !title.includes("dolby vision") && !DV_WORD_RE.test(title)) badges.push({ key: "dv", label: "DV", kind: "range" });
  if (has.has("hdr10+") && !title.includes("hdr10+")) badges.push({ key: "hdr10+", label: "HDR10+", kind: "range" });
  else if (!has.has("dv") && has.has("hdr") && !HDR_WORD_RE.test(title)) badges.push({ key: "hdr", label: "HDR", kind: "range" });

  if (has.has("atmos") && !title.includes("atmos")) badges.push({ key: "atmos", label: "Atmos", kind: "audio" });
  if (has.has("truehd") && !title.includes("truehd")) badges.push({ key: "truehd", label: "TrueHD", kind: "audio" });
  if (has.has("dts:x") && !title.includes("dts:x")) badges.push({ key: "dts:x", label: "DTS:X", kind: "audio" });
  else if (has.has("dts-hd") && !title.includes("dts-hd")) badges.push({ key: "dts-hd", label: "DTS-HD", kind: "audio" });
  if (has.has("7.1") && (!title.includes("7.1") || !CH_71_RE.test(title))) badges.push({ key: "7.1", label: "7.1", kind: "audio" });
  else if (has.has("5.1") && (!title.includes("5.1") || !CH_51_RE.test(title))) badges.push({ key: "5.1", label: "5.1", kind: "audio" });

  if (has.has("av1") && !AV1_WORD_RE.test(title)) badges.push({ key: "av1", label: "AV1", kind: "codec" });
  else if (has.has("hevc") && !HEVC_WORD_RE.test(title)) badges.push({ key: "hevc", label: "HEVC", kind: "codec" });

  if (has.has("remux") && !title.includes("remux")) badges.push({ key: "remux", label: "Remux", kind: "edition" });
  if (has.has("imax") && !title.includes("imax")) badges.push({ key: "imax", label: "IMAX", kind: "edition" });
  if (has.has("10-bit") && !title.includes("10-bit") && !title.includes("10bit")) badges.push({ key: "10-bit", label: "10-bit", kind: "edition" });
  if (has.has("3d") && !D3_WORD_RE.test(title)) badges.push({ key: "3d", label: "3D", kind: "edition" });

  badgesCache.set(r, badges);
  return badges;
}

function conciseSummary(reason: string): string {
  if (ON_SCREEN_RE.test(reason)) return t("player.sources.summaryFitsDisplay");
  if (reason === "Dolby Vision on an HDR screen") return "Dolby Vision";
  if (reason === "HDR10+ on an HDR screen") return "HDR10+";
  if (reason === "HDR on an HDR screen") return t("player.sources.summaryHdrDisplay");
  if (reason.endsWith(", decoded by this device's hardware")) return t("player.sources.summaryHardwareDecode", { codec: reason.split(",")[0] });
  if (reason.startsWith("Audio in ")) {
    if (reason.endsWith(", the title's own")) return t("player.sources.summaryOriginalAudio");
    return t("player.sources.summaryLanguageAudio", { language: reason.slice(9).split(",")[0] });
  }
  if (reason.startsWith("Multi-audio")) return t("player.sources.multiAudio");
  if (reason.endsWith(", which you prefer")) return t("player.sources.summaryPreferred", { label: reason.slice(0, -18) });
  if (reason.endsWith(", a release group you prefer")) return t("player.sources.summaryPreferred", { label: reason.split(",")[0] });
  if (reason.includes("more detail than the other")) return t("player.sources.summaryHighBitrate");
  if (reason.startsWith("Release group played through") || reason.startsWith("Add-on played through")) return t("player.sources.summaryReliable");
  if (reason === "Direct link") return t("player.sources.summaryDirectStream");
  return reason;
}

export function featuredMatchSummary(match: Match | undefined): string | null {
  if (!match) return null;
  const positives = match.reasons.filter((r) => r.points > 0 && r.reason !== "Unknown resolution").sort((a, b) => b.points - a.points);
  if (!positives.length) return null;
  const out: string[] = [];
  for (const { reason } of positives) {
    const label = conciseSummary(reason);
    if (label && !out.includes(label)) out.push(label);
    if (out.length >= 3) break;
  }
  return out.length ? out.join(" · ") : null;
}

const langsOf = (r: RankedStream) => (r.quality.languages?.length ? r.quality.languages : ["en"]);
const GB = 1e9;
const res = (r: RankedStream) => r.quality.resolution ?? 0;
const size = (r: RankedStream) => r.quality.sizeBytes ?? 0;

export const languageLabel = (code: string) => (code === "multi" ? t("player.sources.multiAudio") : (languageName(code) ?? code.toUpperCase()));

export function languagesShort(codes: string[] | undefined) {
  if (!codes?.length) return null;
  const names = codes.map(languageLabel);
  return names.length > 2 ? `${names.slice(0, 2).join(", ")} +${names.length - 2}` : names.join(", ");
}

export function sourceRow(r: RankedStream) {
  const locale = getLocale();
  if (locale !== rowCacheLocale) {
    rowCacheLocale = locale;
    rowCache = new WeakMap();
  }
  const cached = rowCache.get(r);
  if (cached) return cached;
  const langs = languagesShort(r.quality.languages);
  let detail = r.addon || "";
  if (r.quality.source) detail = detail ? `${detail} · ${r.quality.source}` : r.quality.source;
  if (langs) detail = detail ? `${detail} · ${langs}` : langs;
  const out = {
    title: r.label.replace(SIZE_TAIL_RE, "") || t("player.sources.unknownQuality"),
    size: r.quality.sizeBytes ? formatBytes(r.quality.sizeBytes) : null,
    detail,
  };
  rowCache.set(r, out);
  return out;
}

export function airedAt(meta: { videos?: { id: string; released?: string }[] } | undefined, videoId: string): number | null {
  const released = meta?.videos?.find((v) => v.id === videoId)?.released;
  const t = released ? Date.parse(released) : NaN;
  return Number.isFinite(t) ? t : null;
}

const deviceLanguage = (): string => {
  try { return (navigator.language || "").split("-")[0].toLowerCase(); } catch { return ""; }
};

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
  const titleKey = wantedTitle
    ? `${wantedTitle.names.join("\0")}\u0001${wantedTitle.episodeTitle ?? ""}\u0001${wantedTitle.originalLanguage ?? ""}\u0001${wantedTitle.isSeries ? 1 : 0}`
    : "";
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
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [screen, preferScreen, form, caps.hdr, caps.dolbyVision, caps.hevc, caps.av1, caps.hevc4k, caps.av14k, runtimeSec, audio, own, tags, groups, aired, titleKey],
  );
}

export const SORTS: Record<SourceSort, string> = {
  get best() { return t("player.sources.sortBest"); },
  get quality() { return t("player.sources.sortQuality"); },
  get sizeDesc() { return t("player.sources.sortLargest"); },
  get sizeAsc() { return t("player.sources.sortSmallest"); },
};

export const compareBy = (sort: SourceSort, scores: ReadonlyMap<RankedStream, Match>) =>
  sort === "quality" ? (a: RankedStream, b: RankedStream) => res(b) - res(a) || size(b) - size(a)
  : sort === "sizeDesc" ? (a: RankedStream, b: RankedStream) => size(b) - size(a)
  : sort === "sizeAsc" ? (a: RankedStream, b: RankedStream) => (size(a) || Infinity) - (size(b) || Infinity)
  : (a: RankedStream, b: RankedStream) => (scores.get(b)?.score ?? 0) - (scores.get(a)?.score ?? 0);

export interface SourceFilter {
  addon: string | null; res: ResKey | null; lang: string | null;
  size: [number, number] | null; tags: string[]; source: string | null;
}

export const NO_FILTER: SourceFilter = { addon: null, res: null, lang: null, size: null, tags: [], source: null };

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
  return !(skip !== "tags" && f.tags.length && !f.tags.every((t) => tagsOf(r).includes(t)));
}

export function defaultFilter(streams: RankedStream[], settings?: Settings): SourceFilter {
  if (!streams.length) return NO_FILTER;
  let remaining: RankedStream[] = streams;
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
    if (lang !== null) {
      const matchedLang = streams.filter((s) => hasLanguage(s, lang!));
      if (matchedLang.length > 0) remaining = matchedLang;
      else lang = null;
    }
  }
  const autoTags = settings?.sourceAutoTags;
  const kept: string[] = [];
  if (autoTags && autoTags.length > 0) {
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
  return kept.length === 0 && lang === null ? NO_FILTER : { ...NO_FILTER, tags: kept, lang };
}

export const BINGE_GROUP_BONUS = 12;

export interface AutoPickOptions {
  torrentsBlocked?: boolean;
  wrongTitles?: ReadonlyMap<RankedStream, string>;
}

export function autoPickOrder(
  streams: RankedStream[],
  settings?: Settings,
  show?: string,
  ctx: MatchContext = NEUTRAL,
  opts?: AutoPickOptions,
) {
  const wrongTitles = opts?.wrongTitles ?? findWrongTitles(streams, ctx.wantedTitle);
  const playable: RankedStream[] = [];
  for (let i = 0; i < streams.length; i++) {
    const s = streams[i];
    if (!s.quality.lowQualitySource && !s.otherEpisode && !wrongTitles.has(s)) playable.push(s);
  }
  if (playable.length <= 1) return playable;
  const torrentsBlocked = !!opts?.torrentsBlocked;
  const eligible = torrentsBlocked ? playable.filter((r) => !r.stream.infoHash) : playable;
  const activePool = eligible.length > 0 ? eligible : playable;

  const kept = show ? playerChoices.get(show) : undefined;
  const yours = kept ? activePool.filter((r) => matches(r, kept.filter)) : [];
  let pool: RankedStream[];
  if (yours.length) {
    pool = yours;
  } else {
    const f = defaultFilter(activePool, settings);
    const preferred = f === NO_FILTER ? activePool : activePool.filter((r) => matches(r, f));
    pool = preferred.length ? preferred : activePool;
  }
  const sort: SourceSort = kept?.sort ?? (settings?.sourceSort && settings.sourceSort in SORTS ? settings.sourceSort : "best");
  const group = show ? bingeGroups.get(show) : undefined;
  const n = pool.length;
  if (sort === "best") {
    const { scores, penalized } = scorePoolWithPenalties(playable, pool, ctx);
    const wrapped = new Array<{ r: RankedStream; i: number; blocked: number; dead: number; score: number }>(n);
    for (let i = 0; i < n; i++) {
      const r = pool[i];
      const url = r.stream.url;
      const bingeBonus = !penalized[i] && group && r.stream.behaviorHints?.bingeGroup === group ? BINGE_GROUP_BONUS : 0;
      wrapped[i] = {
        r, i,
        blocked: torrentsBlocked && r.stream.infoHash ? 1 : 0,
        dead: url && knownReadiness(url)?.state === "notReady" ? 1 : 0,
        score: scores[i] + bingeBonus,
      };
    }
    wrapped.sort((a, b) => a.blocked - b.blocked || a.dead - b.dead || b.score - a.score || a.i - b.i);
    const out = new Array<RankedStream>(n);
    for (let i = 0; i < n; i++) out[i] = wrapped[i].r;
    return out;
  }
  const cmp = compareBy(sort, EMPTY_SCORES);
  const wrapped = new Array<{ r: RankedStream; i: number; blocked: number; dead: number; binge: number }>(n);
  for (let i = 0; i < n; i++) {
    const r = pool[i];
    const url = r.stream.url;
    wrapped[i] = {
      r, i,
      blocked: torrentsBlocked && r.stream.infoHash ? 1 : 0,
      dead: url && knownReadiness(url)?.state === "notReady" ? 1 : 0,
      binge: group && r.stream.behaviorHints?.bingeGroup === group ? 1 : 0,
    };
  }
  wrapped.sort((a, b) => a.blocked - b.blocked || a.dead - b.dead || cmp(a.r, b.r) || b.binge - a.binge || a.i - b.i);
  const out = new Array<RankedStream>(n);
  for (let i = 0; i < n; i++) out[i] = wrapped[i].r;
  return out;
}

const EMPTY_SCORES: ReadonlyMap<RankedStream, Match> = new Map();
const playerChoices = new Map<string, { filter: SourceFilter; sort: SourceSort }>();
const bingeGroups = new Map<string, string>();
export const rememberBingeGroup = (show: string, group?: unknown) => {
  if (typeof group === "string" && group.trim()) bingeGroups.set(show, group);
};
export const clearBingeGroup = (show: string, group?: unknown) => {
  if (group === undefined) bingeGroups.delete(show);
  else if (typeof group === "string" && bingeGroups.get(show) === group) bingeGroups.delete(show);
};
export const forgetPlayerSourceChoices = () => { playerChoices.clear(); bingeGroups.clear(); };

export interface Facet<K extends string = string> { key: K; label: string; count: number }

const inc = <K,>(m: Map<K, number>, k: K, by = 1) => m.set(k, (m.get(k) ?? 0) + by);
const seed = <K,>(m: Map<K, number>, k: K) => { if (!m.has(k)) m.set(k, 0); };
const toFacets = (m: Map<string, number>, label = (k: string) => k): Facet[] => [...m].map(([key, count]) => ({ key, label: label(key), count }));
const byCountThenLabel = (a: Facet, b: Facet) => b.count - a.count || a.label.localeCompare(b.label);

function seedFilter(
  streams: RankedStream[],
  settings: Settings | undefined,
  show: string | undefined,
  wrongTitles?: ReadonlyMap<RankedStream, string>,
): SourceFilter {
  const valid = streams.filter((s) => !s.otherEpisode && !wrongTitles?.has(s));
  const pool = valid.length > 0 ? valid : streams;
  const kept = show ? playerChoices.get(show)?.filter : undefined;
  return kept && pool.some((r) => matches(r, kept)) ? kept : defaultFilter(pool, settings);
}

const FAIL_ADDON = 1;
const FAIL_SOURCE = 2;
const FAIL_RES = 4;
const FAIL_LANG = 8;

/** Single-pass 5-bit match mask facet computation, exact equivalent to calling `matches(r, filter, skip)` 4x per stream. */
export function computeFacets(
  all: readonly RankedStream[],
  filter: SourceFilter,
  view: readonly { r: RankedStream; match: boolean; other: boolean }[],
  matched: number,
) {
  const addons = new Map<string, number>();
  const sources = new Map<string, number>();
  const resCounts = new Map<ResKey, number>();
  const langs = new Map<string, number>();
  let multiCount = 0;
  let maxBytes = 0;

  const fAddon = filter.addon;
  const fSource = filter.source;
  const fRes = filter.res;
  const fLang = filter.lang;
  const fSize = filter.size;
  const sizeLo = fSize ? fSize[0] - 0.05 : 0;
  const sizeHi = fSize ? fSize[1] + 0.05 : 0;
  const fTags = filter.tags;
  const fTagsLen = fTags.length;

  for (let i = 0; i < all.length; i++) {
    const r = all[i];
    const rk = resKey(r);
    const rl = langsOf(r);
    seed(addons, r.addon);
    const src = r.quality.source;
    if (src) seed(sources, src);
    seed(resCounts, rk);
    for (let j = 0; j < rl.length; j++) seed(langs, rl[j]);
    const b = r.quality.sizeBytes ?? 0;
    if (b > maxBytes) maxBytes = b;

    // Bit 4 (FAIL_OTHER): size & tags apply to every facet dimension; short-circuit immediately if failed.
    if (fSize && b) {
      const gb = b / GB;
      if (gb < sizeLo || gb > sizeHi) continue;
    }
    if (fTagsLen > 0) {
      const rt = tagsOf(r);
      let ok = true;
      for (let t = 0; t < fTagsLen; t++) {
        if (!rt.includes(fTags[t])) { ok = false; break; }
      }
      if (!ok) continue;
    }

    let failMask = 0;
    if (fAddon && r.addon !== fAddon) failMask |= FAIL_ADDON;
    if (fSource && src !== fSource) failMask |= FAIL_SOURCE;
    if (fRes && rk !== fRes) failMask |= FAIL_RES;
    if (fLang && !rl.includes(fLang) && (fLang === "multi" || !rl.includes("multi"))) failMask |= FAIL_LANG;

    if ((failMask & ~FAIL_ADDON) === 0) inc(addons, r.addon);
    if (src && (failMask & ~FAIL_SOURCE) === 0) inc(sources, src);
    if ((failMask & ~FAIL_RES) === 0) inc(resCounts, rk);
    if ((failMask & ~FAIL_LANG) === 0) {
      if (rl.length === 1) {
        if (rl[0] === "multi") multiCount++;
        else inc(langs, rl[0]);
      } else if (rl.includes("multi")) {
        multiCount++;
      } else {
        for (let j = 0; j < rl.length; j++) {
          const c = rl[j];
          if (rl.indexOf(c) === j) inc(langs, c);
        }
      }
    }
  }
  if (multiCount > 0) for (const c of langs.keys()) inc(langs, c, multiCount);

  const tagCounts = new Map<string, number>();
  for (let i = 0; i < view.length; i++) {
    const item = view[i];
    if (!item.other && item.match) {
      const rt = tagsOf(item.r);
      for (let t = 0; t < rt.length; t++) inc(tagCounts, rt[t]);
    }
  }
  return {
    addons: toFacets(addons),
    sources: toFacets(sources).sort(byCountThenLabel),
    res: (["2160", "1080", "720", "other"] as ResKey[]).filter((k) => resCounts.has(k)).map((key) => ({ key, label: RES_LABELS[key], count: resCounts.get(key)! })),
    langs: toFacets(langs, languageLabel).sort(byCountThenLabel),
    tags: Object.keys(TAG_LABELS)
      .filter((k) => fTags.includes(k) || ((tagCounts.get(k) ?? 0) > 0 && (tagCounts.get(k) ?? 0) < matched))
      .map((key) => ({ key, label: TAG_LABELS[key], count: tagCounts.get(key) ?? 0 })),
    maxGb: maxBytes > 0 ? Math.ceil(maxBytes / GB) : 0,
  };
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
  const locale = useLocale();
  const screenRes = useMemo(screenResKey, []);
  const ctx = useMatchContext(settings, runtimeSec, aired, original, wantedTitle);
  const hide = settings?.sourceFiltersHide ?? false;
  const all = useMemo(() => streams ?? [], [streams]);
  const wrongTitles = useMemo(() => findWrongTitles(all, ctx.wantedTitle), [all, ctx.wantedTitle]);

  const touched = useRef(false);
  const [filter, setFilter] = useState<SourceFilter>(() =>
    all.length ? seedFilter(all, settings, show, wrongTitles) : NO_FILTER,
  );
  const [sort, setSortState] = useState<SourceSort>(
    () => (show && playerChoices.get(show)?.sort) || (settings?.sourceSort && settings.sourceSort in SORTS ? settings.sourceSort : "best"),
  );
  useEffect(() => {
    if (touched.current || !all.length) return;
    const next = seedFilter(all, settings, show, wrongTitles);
    setFilter((prev) =>
      prev.addon === next.addon && prev.res === next.res && prev.lang === next.lang &&
      prev.source === next.source && prev.size === next.size &&
      prev.tags.length === next.tags.length && prev.tags.every((t, i) => t === next.tags[i])
        ? prev
        : next,
    );
  }, [all, settings, show, wrongTitles]);
  useEffect(() => {
    if (touched.current) return;
    const nextSort: SourceSort = (show && playerChoices.get(show)?.sort) || (settings?.sourceSort && settings.sourceSort in SORTS ? settings.sourceSort : "best");
    setSortState((prev) => (prev === nextSort ? prev : nextSort));
  }, [settings?.sourceSort, show]);

  useEffect(() => { if (show && touched.current) playerChoices.set(show, { filter, sort }); }, [show, filter, sort]);
  const change = useCallback((next: (f: SourceFilter) => SourceFilter) => { touched.current = true; setFilter(next); }, []);
  const setSort = useCallback((s: SourceSort) => { touched.current = true; setSortState(s); }, []);
  const set = useCallback((patch: Partial<SourceFilter>) => change((f) => ({ ...f, ...patch })), [change]);
  const toggleTag = useCallback((t: string) => change((f) => ({ ...f, tags: f.tags.includes(t) ? f.tags.filter((x) => x !== t) : [...f.tags, t] })), [change]);
  const clear = useCallback(() => change(() => NO_FILTER), [change]);

  // Skip scoreSources completely when sort !== "best"; lazily compute on demand if Source Info opens.
  const eagerScores = useMemo(
    () => (sort === "best" ? scoreSources(all, ctx, wrongTitles) : null),
    [sort, all, ctx, wrongTitles],
  );
  const lazyScoresRef = useRef<{ all: RankedStream[]; ctx: MatchContext; wrongTitles: ReadonlyMap<RankedStream, string>; map: Map<RankedStream, Match> } | null>(null);
  const getScores = useCallback((): ReadonlyMap<RankedStream, Match> => {
    if (eagerScores) return eagerScores;
    const cur = lazyScoresRef.current;
    if (cur && cur.all === all && cur.ctx === ctx && cur.wrongTitles === wrongTitles) return cur.map;
    const map = scoreSources(all, ctx, wrongTitles);
    lazyScoresRef.current = { all, ctx, wrongTitles, map };
    return map;
  }, [eagerScores, all, ctx, wrongTitles]);

  const view = useMemo(() => {
    const isBest = sort === "best";
    const cmp = isBest ? null : compareBy(sort, EMPTY_SCORES);
    const items: { r: RankedStream; i: number; match: boolean; other: boolean; score: number }[] = [];
    for (let i = 0; i < all.length; i++) {
      const r = all[i];
      const match = matches(r, filter);
      if (hide && !match) continue;
      items.push({ r, i, match, other: !!r.otherEpisode || wrongTitles.has(r), score: isBest ? (eagerScores?.get(r)?.score ?? 0) : 0 });
    }
    items.sort((a, b) =>
      Number(a.other) - Number(b.other) ||
      Number(b.match) - Number(a.match) ||
      (isBest ? b.score - a.score : cmp!(a.r, b.r)) ||
      a.i - b.i,
    );
    return items;
  }, [all, filter, sort, eagerScores, hide, wrongTitles]);

  const { matched, otherEpisodes } = useMemo(() => {
    let m = 0;
    let firstOther = view.length;
    for (let i = 0; i < view.length; i++) {
      const x = view[i];
      if (x.other) {
        if (firstOther === view.length) firstOther = i;
      } else if (x.match) {
        m++;
      }
    }
    return { matched: m, otherEpisodes: firstOther };
  }, [view]);

  const eagerBestMatch = useMemo(() => (eagerScores ? bestScoredMatch(eagerScores) : undefined), [eagerScores]);
  const facets = useMemo(() => computeFacets(all, filter, view, matched), [all, filter, view, matched, locale]);
  const matchFn = useCallback((r: RankedStream) => getScores().get(r), [getScores]);
  const wrongTitleFn = useCallback((r: RankedStream) => wrongTitles.get(r), [wrongTitles]);
  const active = !!filter.addon || !!filter.res || !!filter.lang || !!filter.size || !!filter.source || filter.tags.length > 0;
  const total = all.length;
  const soft = !hide;

  return useMemo(
    () => ({
      filter,
      set,
      toggleTag,
      clear,
      active,
      sort,
      setSort,
      view,
      matched,
      otherEpisodes,
      soft,
      total,
      match: matchFn,
      wrongTitle: wrongTitleFn,
      get bestMatch(): Match | undefined {
        return eagerScores ? eagerBestMatch : bestScoredMatch(getScores());
      },
      facets,
      screenRes,
    }),
    [filter, set, toggleTag, clear, active, sort, setSort, view, matched, otherEpisodes, soft, total, matchFn, wrongTitleFn, eagerScores, eagerBestMatch, getScores, facets, screenRes],
  );
}

export type SourceFilters = ReturnType<typeof useSourceFilters>;
