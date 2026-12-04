import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api";
import { keys } from "../net/queryKeys";
import { preferredGroups } from "../anime/shelves";
import { usePrefs } from "../settings/prefs";
import { languageName, langMatches } from "./languages";
import { formatBytes } from "../format";
import { NEUTRAL, scoreSources, type Match, type MatchContext } from "./bestMatch";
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
export const RES_LABELS: Record<ResKey, string> = { "2160": "4K", "1080": "1080p", "720": "720p", other: "SD / Unknown" };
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

const TAG_RULES: [RegExp, string, [RegExp, string]?][] = [
  [/dolby vision|^dovi$/, "dv"], [/hdr10(?:\+|plus)/, "hdr10+", [/^hdr/, "hdr"]],
  [/truehd/, "truehd"], [/atmos/, "atmos"], [/dts:?x/, "dts:x", [/dts-?hd/, "dts-hd"]],
  [/(?:^|\b)7\.1(?:\b|$)/, "7.1"], [/(?:^|\b)5\.1(?:\b|$)/, "5.1"],
  [/hevc|^(?:x265|h\.?265)$/, "hevc"], [/^av1$/, "av1"], [/^av2$/, "av2"], [/^(?:h\.?264|x264|avc)$/, "h.264"],
  [/10-?bit/, "10-bit"], [/remux/, "remux"], [/imax/, "imax"], [/^3d$/, "3d"],
];

const tagsCache = new WeakMap<RankedStream, string[]>();

export function tagsOf(r: RankedStream): string[] {
  const hit = tagsCache.get(r);
  if (hit) return hit;
  const q = r.quality;
  const out = new Set<string>();
  if (q.dolbyVision) out.add("dv");
  if (q.hdr10Plus) out.add("hdr10+").add("hdr");
  if (q.hdr) out.add("hdr");
  for (const raw of [...(q.tags ?? []), q.codec]) {
    const low = raw?.trim().toLowerCase();
    if (!low) continue;
    out.add(low);
    for (const [re, tag, fallback] of TAG_RULES) {
      if (re.test(low)) out.add(tag);
      else if (fallback?.[0].test(low)) out.add(fallback[1]);
    }
  }
  const res = [...out];
  tagsCache.set(r, res);
  return res;
}

export type SourceBadgeKind = "range" | "audio" | "codec" | "edition";
export interface SourceBadge { key: string; label: string; kind: SourceBadgeKind }

type BadgeRule = [key: string, label: string, kind: SourceBadgeKind, inTitle: RegExp, unlessHas?: string];
const BADGE_GROUPS: BadgeRule[][] = [
  [["dv", "DV", "range", /dolby vision|\bdv\b/]],
  [["hdr10+", "HDR10+", "range", /hdr10\+/], ["hdr", "HDR", "range", /\bhdr10?\b/, "dv"]],
  [["atmos", "Atmos", "audio", /atmos/]],
  [["truehd", "TrueHD", "audio", /truehd/]],
  [["dts:x", "DTS:X", "audio", /dts:x/], ["dts-hd", "DTS-HD", "audio", /dts-hd/]],
  [["7.1", "7.1", "audio", /(?:^|\b)7\.1(?:\b|$)/], ["5.1", "5.1", "audio", /(?:^|\b)5\.1(?:\b|$)/]],
  [["av1", "AV1", "codec", /\bav1\b/], ["hevc", "HEVC", "codec", /\b(?:hevc|x265|h\.?265)\b/]],
  [["remux", "Remux", "edition", /remux/]],
  [["imax", "IMAX", "edition", /imax/]],
  [["10-bit", "10-bit", "edition", /10-?bit/]],
  [["3d", "3D", "edition", /\b3d\b/]],
];

export function sourceBadges(r: RankedStream): SourceBadge[] {
  const has = new Set(tagsOf(r));
  const title = sourceRow(r).title.toLowerCase();
  const badges: SourceBadge[] = [];
  for (const group of BADGE_GROUPS) {
    const rule = group.find(([key, , , inTitle, unlessHas]) => has.has(key) && (!unlessHas || !has.has(unlessHas)) && !inTitle.test(title));
    if (rule) badges.push({ key: rule[0], label: rule[1], kind: rule[2] });
  }
  return badges;
}

const SUMMARY_RULES: [RegExp, string | ((m: RegExpMatchArray) => string)][] = [
  [/on a \S+ screen$/, "Fits this display"],
  [/^Dolby Vision on an HDR screen$/, "Dolby Vision"],
  [/^HDR10\+ on an HDR screen$/, "HDR10+"],
  [/^HDR on an HDR screen$/, "HDR display"],
  [/^([^,]+), decoded by this device's hardware$/, (m) => `${m[1]} hardware decode`],
  [/^Audio in .+, the title's own$/, "Original audio"],
  [/^Audio in ([^,]+)/, (m) => `${m[1]} audio`],
  [/^Multi-audio/, "Multi-audio"],
  [/^(.+), which you prefer$/, (m) => `${m[1]} preferred`],
  [/^([^,]+), a release group you prefer$/, (m) => `${m[1]} preferred`],
  [/more detail than the other/, "High bitrate"],
  [/^(?:Release group|Add-on) played through/, "Reliable source"],
  [/^Direct link$/, "Direct stream"],
];

export function featuredMatchSummary(match: Match | undefined): string | null {
  if (!match) return null;
  const positives = match.reasons.filter((r) => r.points > 0 && r.reason !== "Unknown resolution").sort((a, b) => b.points - a.points);
  const out: string[] = [];
  for (const { reason } of positives) {
    let label = reason;
    for (const [re, fmt] of SUMMARY_RULES) {
      const m = reason.match(re);
      if (m) { label = typeof fmt === "string" ? fmt : fmt(m); break; }
    }
    if (label && !out.includes(label)) out.push(label);
    if (out.length >= 3) break;
  }
  return out.length ? out.join(" · ") : null;
}

const langsOf = (r: RankedStream) => (r.quality.languages?.length ? r.quality.languages : ["en"]);
const GB = 1e9;
const res = (r: RankedStream) => r.quality.resolution ?? 0;
const size = (r: RankedStream) => r.quality.sizeBytes ?? 0;

export const languageLabel = (code: string) => (code === "multi" ? "Multi-audio" : (languageName(code) ?? code.toUpperCase()));

export function languagesShort(codes: string[] | undefined) {
  if (!codes?.length) return null;
  const names = codes.map(languageLabel);
  return names.length > 2 ? `${names.slice(0, 2).join(", ")} +${names.length - 2}` : names.join(", ");
}

export const sourceRow = (r: RankedStream) => ({
  title: r.label.replace(/ · [\d.]+ [MGT]B$/, "") || "Unknown quality",
  size: r.quality.sizeBytes ? formatBytes(r.quality.sizeBytes) : null,
  detail: [r.addon, r.quality.source, languagesShort(r.quality.languages)].filter(Boolean).join(" · "),
});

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
  const { hwdec, animePreferredGroups } = usePrefs();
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
  best: "Best Match", quality: "Highest Quality", sizeDesc: "Largest File", sizeAsc: "Smallest File",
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
  const kept: string[] = [];
  for (const t of settings?.sourceAutoTags ?? []) {
    if (streams.some((r) => [...kept, t].every((k) => tagsOf(r).includes(k)))) kept.push(t);
  }
  const pref = settings?.audioLanguage;
  const lang =
    pref && !langMatches("en", pref)
      ? (streams.flatMap((r) => r.quality.languages ?? []).find((l) => langMatches(l, pref)) ?? null)
      : null;
  return { ...NO_FILTER, tags: kept, lang };
}

export function autoPickOrder(streams: RankedStream[], settings?: Settings, show?: string, ctx: MatchContext = NEUTRAL) {
  const wrongTitles = findWrongTitles(streams, ctx.wantedTitle);
  const playable = streams.filter((s) => !s.quality.lowQualitySource && !s.otherEpisode && !wrongTitles.has(s));
  const kept = show ? playerChoices.get(show) : undefined;
  const yours = kept ? playable.filter((r) => matches(r, kept.filter)) : [];
  const preferred = yours.length ? yours : playable.filter((r) => matches(r, defaultFilter(playable, settings)));
  const pool = preferred.length ? preferred : playable;
  const cmp = compareBy(kept?.sort ?? "best", scoreSources(playable, ctx, new Map()));
  const group = show ? bingeGroups.get(show) : undefined;
  return pool
    .map((r, i) => ({
      r, i,
      dead: r.stream.url ? knownReadiness(r.stream.url)?.state === "notReady" : false,
      binge: !!group && r.stream.behaviorHints?.bingeGroup === group,
    }))
    .sort((a, b) => Number(a.dead) - Number(b.dead) || Number(b.binge) - Number(a.binge) || cmp(a.r, b.r) || a.i - b.i)
    .map(({ r }) => r);
}

const playerChoices = new Map<string, { filter: SourceFilter; sort: SourceSort }>();
const bingeGroups = new Map<string, string>();
export const rememberBingeGroup = (show: string, group?: unknown) => {
  if (typeof group === "string" && group.trim()) bingeGroups.set(show, group);
};
export const forgetPlayerSourceChoices = () => { playerChoices.clear(); bingeGroups.clear(); };

export interface Facet<K extends string = string> { key: K; label: string; count: number }

const inc = <K,>(m: Map<K, number>, k: K, by = 1) => m.set(k, (m.get(k) ?? 0) + by);
const seed = <K,>(m: Map<K, number>, k: K) => { if (!m.has(k)) m.set(k, 0); };
const toFacets = (m: Map<string, number>, label = (k: string) => k): Facet[] => [...m].map(([key, count]) => ({ key, label: label(key), count }));
const byCountThenLabel = (a: Facet, b: Facet) => b.count - a.count || a.label.localeCompare(b.label);

export function useSourceFilters(
  streams: RankedStream[] | undefined,
  settings: Settings | undefined,
  show?: string,
  runtimeSec?: number | null,
  aired?: number | null,
  original?: string | null,
  wantedTitle?: WantedTitle | null,
) {
  const [filter, setFilter] = useState<SourceFilter>(NO_FILTER);
  const [sort, setSortState] = useState<SourceSort>(
    () => (show && playerChoices.get(show)?.sort) || (settings?.sourceSort && settings.sourceSort in SORTS ? settings.sourceSort : "best"),
  );
  const seeded = useRef<RankedStream[] | null>(null);
  useEffect(() => {
    if (!streams?.length || seeded.current === streams) return;
    const first = seeded.current == null;
    seeded.current = streams;
    if (!first) return;
    const kept = show ? playerChoices.get(show)?.filter : undefined;
    setFilter(kept && streams.some((r) => matches(r, kept)) ? kept : defaultFilter(streams, settings));
  }, [streams, settings, show]);

  const touched = useRef(false);
  useEffect(() => { if (show && touched.current) playerChoices.set(show, { filter, sort }); }, [show, filter, sort]);
  const change = (next: (f: SourceFilter) => SourceFilter) => { touched.current = true; setFilter(next); };
  const setSort = (s: SourceSort) => { touched.current = true; setSortState(s); };

  const screenRes = useMemo(screenResKey, []);
  const ctx = useMatchContext(settings, runtimeSec, aired, original, wantedTitle);
  const hide = settings?.sourceFiltersHide ?? false;
  const all = useMemo(() => streams ?? [], [streams]);
  const wrongTitles = useMemo(() => findWrongTitles(all, ctx.wantedTitle), [all, ctx.wantedTitle]);
  const scores = useMemo(() => scoreSources(all, ctx, wrongTitles), [all, ctx, wrongTitles]);

  const view = useMemo(() => {
    const cmp = compareBy(sort, scores);
    return all
      .map((r, i) => ({ r, i, match: matches(r, filter), other: !!r.otherEpisode || wrongTitles.has(r) }))
      .filter((x) => !hide || x.match)
      .sort((a, b) => Number(a.other) - Number(b.other) || Number(b.match) - Number(a.match) || cmp(a.r, b.r) || a.i - b.i);
  }, [all, filter, sort, scores, hide, wrongTitles]);

  const otherEpisodes = useMemo(() => {
    const idx = view.findIndex((x) => x.other);
    return idx < 0 ? view.length : idx;
  }, [view]);
  const matched = useMemo(() => view.filter((x) => !x.other && x.match).length, [view]);
  const bestMatch = useMemo(() => [...scores.values()].find((m) => m.rank?.position === 1), [scores]);

  const facets = useMemo(() => {
    const addons = new Map<string, number>();
    const sources = new Map<string, number>();
    const resCounts = new Map<ResKey, number>();
    const langs = new Map<string, number>();
    let multiCount = 0;
    let maxBytes = 0;

    for (const r of all) {
      const rk = resKey(r);
      const rl = langsOf(r);
      seed(addons, r.addon);
      if (r.quality.source) seed(sources, r.quality.source);
      seed(resCounts, rk);
      for (const lc of rl) seed(langs, lc);
      maxBytes = Math.max(maxBytes, r.quality.sizeBytes ?? 0);

      if (matches(r, filter, "addon")) inc(addons, r.addon);
      if (r.quality.source && matches(r, filter, "source")) inc(sources, r.quality.source);
      if (matches(r, filter, "res")) inc(resCounts, rk);
      if (matches(r, filter, "lang")) {
        if (rl.includes("multi")) multiCount++;
        else for (const c of new Set(rl)) inc(langs, c);
      }
    }
    if (multiCount > 0) for (const c of langs.keys()) inc(langs, c, multiCount);

    const tagCounts = new Map<string, number>();
    for (const { r, match } of view) if (match) for (const t of tagsOf(r)) inc(tagCounts, t);
    return {
      addons: toFacets(addons),
      sources: toFacets(sources).sort(byCountThenLabel),
      res: (["2160", "1080", "720", "other"] as ResKey[]).filter((k) => resCounts.has(k)).map((key) => ({ key, label: RES_LABELS[key], count: resCounts.get(key)! })),
      langs: toFacets(langs, languageLabel).sort(byCountThenLabel),
      tags: Object.keys(TAG_LABELS)
        .filter((k) => filter.tags.includes(k) || ((tagCounts.get(k) ?? 0) > 0 && (tagCounts.get(k) ?? 0) < matched))
        .map((key) => ({ key, label: TAG_LABELS[key], count: tagCounts.get(key) ?? 0 })),
      maxGb: maxBytes > 0 ? Math.ceil(maxBytes / GB) : 0,
    };
  }, [all, filter, view, matched]);

  return {
    filter,
    set: (patch: Partial<SourceFilter>) => change((f) => ({ ...f, ...patch })),
    toggleTag: (t: string) => change((f) => ({ ...f, tags: f.tags.includes(t) ? f.tags.filter((x) => x !== t) : [...f.tags, t] })),
    clear: () => change(() => NO_FILTER),
    active: !!filter.addon || !!filter.res || !!filter.lang || !!filter.size || !!filter.source || filter.tags.length > 0,
    sort, setSort, view, matched, otherEpisodes, soft: !hide, total: all.length,
    match: (r: RankedStream) => scores.get(r),
    wrongTitle: (r: RankedStream) => wrongTitles.get(r),
    bestMatch, facets, screenRes,
  };
}

export type SourceFilters = ReturnType<typeof useSourceFilters>;
