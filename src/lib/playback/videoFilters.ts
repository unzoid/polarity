import type { MpvChapter } from "../../components/player/mpvMedia";
import { t } from "../i18n";
import type { SkipSegments } from "../types";

export interface VideoAdjust {
  brightness: number;
  contrast: number;
  saturation: number;
  gamma: number;
}

export type VideoAdjustKey = keyof VideoAdjust;
export type VideoAdjustPresetId = "neutral" | "cinema" | "vivid" | "night";

export interface VideoAdjustPreset {
  id: VideoAdjustPresetId;
  label: string;
  values: Readonly<VideoAdjust>;
}

export const VIDEO_ADJUST_MIN = -50;
export const VIDEO_ADJUST_MAX = 50;

export const VIDEO_ADJUST_KEYS: readonly VideoAdjustKey[] = ["brightness", "contrast", "saturation", "gamma"];

export const DEFAULT_VIDEO_ADJUST: Readonly<VideoAdjust> = Object.freeze({
  brightness: 0,
  contrast: 0,
  saturation: 0,
  gamma: 0,
});

export const VIDEO_ADJUST_PRESETS: readonly VideoAdjustPreset[] = [
  { id: "neutral", label: "Neutral", values: DEFAULT_VIDEO_ADJUST },
  { id: "cinema", label: "Cinema", values: Object.freeze({ brightness: -4, contrast: 8, saturation: -4, gamma: -4 }) },
  { id: "vivid", label: "Vivid", values: Object.freeze({ brightness: 2, contrast: 10, saturation: 16, gamma: 0 }) },
  { id: "night", label: "Night", values: Object.freeze({ brightness: -14, contrast: -6, saturation: -8, gamma: -10 }) },
];

export const VIDEO_ADJUST_PRESET_MAP: Readonly<Record<VideoAdjustPresetId, Readonly<VideoAdjust>>> = {
  neutral: VIDEO_ADJUST_PRESETS[0].values,
  cinema: VIDEO_ADJUST_PRESETS[1].values,
  vivid: VIDEO_ADJUST_PRESETS[2].values,
  night: VIDEO_ADJUST_PRESETS[3].values,
};

export const VIDEO_ADJUST_STORAGE_KEY = "polarity.videoAdjust.v1";

/** Clamps a single picture adjustment channel into [-50, 50] and normalizes -0 / non-finite values. */
export function clampVideoAdjustValue(value: number): number {
  if (!Number.isFinite(value)) return 0;
  const rounded = Math.round(Math.max(VIDEO_ADJUST_MIN, Math.min(VIDEO_ADJUST_MAX, value)));
  return rounded === 0 ? 0 : rounded;
}

/** Normalizes a partial or raw VideoAdjust into a valid clamped VideoAdjust object. */
export function clampVideoAdjust(adj: Partial<VideoAdjust> | null | undefined): VideoAdjust {
  return {
    brightness: clampVideoAdjustValue(adj?.brightness ?? 0),
    contrast: clampVideoAdjustValue(adj?.contrast ?? 0),
    saturation: clampVideoAdjustValue(adj?.saturation ?? 0),
    gamma: clampVideoAdjustValue(adj?.gamma ?? 0),
  };
}

/** True when all four picture adjustment channels are at neutral (0). */
export function isNeutralVideoAdjust(adj: Partial<VideoAdjust> | null | undefined): boolean {
  if (!adj) return true;
  return (
    clampVideoAdjustValue(adj.brightness ?? 0) === 0 &&
    clampVideoAdjustValue(adj.contrast ?? 0) === 0 &&
    clampVideoAdjustValue(adj.saturation ?? 0) === 0 &&
    clampVideoAdjustValue(adj.gamma ?? 0) === 0
  );
}

export function videoAdjustEquals(a: VideoAdjust, b: VideoAdjust): boolean {
  return (
    clampVideoAdjustValue(a.brightness) === clampVideoAdjustValue(b.brightness) &&
    clampVideoAdjustValue(a.contrast) === clampVideoAdjustValue(b.contrast) &&
    clampVideoAdjustValue(a.saturation) === clampVideoAdjustValue(b.saturation) &&
    clampVideoAdjustValue(a.gamma) === clampVideoAdjustValue(b.gamma)
  );
}

/** Returns the matching preset id if all channels equal a preset, otherwise null. */
export function matchVideoAdjustPreset(adj: VideoAdjust): VideoAdjustPresetId | null {
  const clamped = clampVideoAdjust(adj);
  for (const preset of VIDEO_ADJUST_PRESETS) {
    if (videoAdjustEquals(clamped, preset.values)) return preset.id;
  }
  return null;
}

const fmtFactor = (n: number) => String(Number(n.toFixed(3)));

/**
 * Generates a CSS `filter` string for HTML5 `<video>`.
 * Returns `""` when neutral so the compositor pays zero GPU filter cost.
 */
export function videoCssFilter(adj: Partial<VideoAdjust> | null | undefined): string {
  const v = clampVideoAdjust(adj);
  if (isNeutralVideoAdjust(v)) return "";

  const parts: string[] = [];
  // HTML5 CSS has no native gamma() filter; blend gamma gently into brightness so gamma tweaks still take effect.
  const brightness = Math.max(0.25, Math.min(1.75, 1 + (v.brightness + v.gamma * 0.5) / 100));
  const contrast = Math.max(0.25, Math.min(1.75, 1 + v.contrast / 100));
  const saturate = Math.max(0, Math.min(2, 1 + v.saturation / 100));

  if (brightness !== 1) parts.push(`brightness(${fmtFactor(brightness)})`);
  if (contrast !== 1) parts.push(`contrast(${fmtFactor(contrast)})`);
  if (saturate !== 1) parts.push(`saturate(${fmtFactor(saturate)})`);

  // Edge case: brightness and gamma cancelled out exactly while contrast/saturation are neutral.
  if (parts.length === 0 && v.gamma !== 0) {
    const fallback = Math.max(0.25, Math.min(1.75, 1 + (v.gamma * 0.25) / 100));
    parts.push(`brightness(${fmtFactor(fallback)})`);
  }

  return parts.join(" ");
}

export interface MpvPropertyTarget {
  set: (name: string, value: unknown) => unknown;
}

const mpvApplied = new WeakMap<object, VideoAdjust>();

/** Clears the cached mpv property state for a media instance (e.g. after a fresh file load). */
export function resetMpvVideoAdjustCache(media: MpvPropertyTarget | null | undefined): void {
  if (media) mpvApplied.delete(media);
}

/**
 * Applies picture adjustments to an mpv media instance via `media.set(...)`.
 * Skips redundant IPC calls when neutral on first apply or when individual channel values have not changed.
 * Returns true if at least one property was sent.
 */
export function applyVideoAdjustToMpv(
  media: MpvPropertyTarget | null | undefined,
  adj: Partial<VideoAdjust> | null | undefined,
): boolean {
  if (!media) return false;
  const next = clampVideoAdjust(adj);
  const prev = mpvApplied.get(media);

  if (!prev && isNeutralVideoAdjust(next)) return false;

  const baseline = prev ?? DEFAULT_VIDEO_ADJUST;
  let changed = false;

  for (const key of VIDEO_ADJUST_KEYS) {
    if (next[key] !== baseline[key]) {
      changed = true;
      void media.set(key, next[key]);
    }
  }

  if (changed || !prev) {
    mpvApplied.set(media, next);
  }
  return changed;
}

export interface StoredVideoAdjust {
  adjust: VideoAdjust;
  remember: boolean;
}

function getStorage(): Storage | null {
  try {
    return typeof localStorage !== "undefined" ? localStorage : null;
  } catch {
    return null;
  }
}

/**
 * Loads persisted picture adjustments from localStorage.
 * Defaults to session-only neutral settings unless the user opted into remembering across videos.
 */
export function loadStoredVideoAdjust(): StoredVideoAdjust {
  const storage = getStorage();
  if (!storage) return { adjust: { ...DEFAULT_VIDEO_ADJUST }, remember: false };
  try {
    const raw = storage.getItem(VIDEO_ADJUST_STORAGE_KEY);
    if (!raw) return { adjust: { ...DEFAULT_VIDEO_ADJUST }, remember: false };
    const parsed = JSON.parse(raw) as { remember?: unknown; adjust?: Partial<VideoAdjust> } | null;
    if (!parsed || parsed.remember !== true) {
      return { adjust: { ...DEFAULT_VIDEO_ADJUST }, remember: false };
    }
    return {
      adjust: clampVideoAdjust(parsed.adjust),
      remember: true,
    };
  } catch {
    return { adjust: { ...DEFAULT_VIDEO_ADJUST }, remember: false };
  }
}

/** Persists picture adjustments when `remember` is true, or clears saved state when session-only. */
export function saveStoredVideoAdjust(adjust: VideoAdjust, remember: boolean): void {
  const storage = getStorage();
  if (!storage) return;
  try {
    if (!remember) {
      storage.removeItem(VIDEO_ADJUST_STORAGE_KEY);
      return;
    }
    storage.setItem(
      VIDEO_ADJUST_STORAGE_KEY,
      JSON.stringify({ remember: true, adjust: clampVideoAdjust(adjust) }),
    );
  } catch {
    // Ignore storage quota or restricted context errors.
  }
}

export function clearStoredVideoAdjust(): void {
  const storage = getStorage();
  if (!storage) return;
  try {
    storage.removeItem(VIDEO_ADJUST_STORAGE_KEY);
  } catch {
    // Ignore restricted context errors.
  }
}

export type ChapterSource = "chapter" | "segment";
export type ChapterSegmentKind = "recap" | "intro" | "outro" | "postCredits";

export interface ChapterItem {
  id: string;
  index: number;
  title: string;
  time: number;
  end: number;
  duration: number;
  source: ChapterSource;
  segmentKind?: ChapterSegmentKind;
}

export const CHAPTER_RESTART_THRESHOLD_S = 3;

const SEGMENT_ORDER: readonly ChapterSegmentKind[] = ["recap", "intro", "outro", "postCredits"];
function segmentLabel(kind: ChapterSegmentKind): string {
  switch (kind) {
    case "recap": return t("player.chapters.recap");
    case "intro": return t("player.chapters.intro");
    case "outro": return t("player.chapters.credits");
    case "postCredits": return t("player.chapters.postCredits");
  }
}
const MIN_SYNTHETIC_GAP_S = 5;

/**
 * Normalizes MKV/mpv chapters with computed durations and fallback titles ("Chapter 1").
 * When the file has no chapters, synthesizes clean navigable markers from SkipSegments if available.
 */
export function buildChapterList(
  chapters: readonly MpvChapter[] | null | undefined,
  duration: number,
  segments?: SkipSegments | null,
): ChapterItem[] {
  const validDuration = Number.isFinite(duration) && duration > 0 ? duration : NaN;

  const validChapters = (chapters ?? [])
    .filter((c) => Number.isFinite(c.time))
    .map((c, rawIndex) => ({
      time: Math.max(0, c.time),
      title: c.title?.trim() ?? "",
      rawIndex,
    }))
    .sort((a, b) => a.time - b.time || a.rawIndex - b.rawIndex);

  if (validChapters.length > 0) {
    return validChapters.map((ch, i) => {
      const nextTime = validChapters[i + 1]?.time;
      let end: number;
      if (nextTime !== undefined) {
        end = Math.max(ch.time, nextTime);
        if (Number.isFinite(validDuration)) end = Math.min(validDuration, end);
      } else if (Number.isFinite(validDuration)) {
        end = Math.max(ch.time, validDuration);
      } else {
        end = ch.time;
      }
      return {
        id: `chapter-${i}-${Math.round(ch.time * 1000)}`,
        index: i,
        title: ch.title || t("player.chapters.numbered", { number: i + 1 }),
        time: ch.time,
        end,
        duration: Math.max(0, end - ch.time),
        source: "chapter",
      };
    });
  }

  if (!segments) return [];

  const spans: { kind: ChapterSegmentKind; title: string; start: number; end: number }[] = [];
  for (const kind of SEGMENT_ORDER) {
    const sp = segments[kind];
    if (!sp || !Number.isFinite(sp.start) || !Number.isFinite(sp.end)) continue;
    const start = Math.max(0, sp.start);
    const rawEnd = Number.isFinite(validDuration) ? Math.min(validDuration, sp.end) : sp.end;
    if (rawEnd <= start) continue;
    spans.push({ kind, title: segmentLabel(kind), start, end: rawEnd });
  }

  if (spans.length === 0) return [];
  spans.sort((a, b) => a.start - b.start || a.end - b.end);

  const built: Omit<ChapterItem, "id" | "index">[] = [];
  let cursor = 0;

  for (const sp of spans) {
    if (sp.start - cursor >= MIN_SYNTHETIC_GAP_S) {
      const label =
        cursor === 0
          ? sp.kind === "outro" || sp.kind === "postCredits"
            ? t("player.chapters.main")
            : t("player.chapters.start")
          : sp.kind === "intro"
            ? t("player.chapters.opening")
            : t("player.chapters.main");
      built.push({
        title: label,
        time: cursor,
        end: sp.start,
        duration: sp.start - cursor,
        source: "segment",
      });
    }
    built.push({
      title: sp.title,
      time: sp.start,
      end: sp.end,
      duration: sp.end - sp.start,
      source: "segment",
      segmentKind: sp.kind,
    });
    cursor = Math.max(cursor, sp.end);
  }

  if (Number.isFinite(validDuration) && validDuration - cursor >= MIN_SYNTHETIC_GAP_S) {
    const lastKind = spans[spans.length - 1]?.kind;
    built.push({
      title: lastKind === "outro" ? t("player.chapters.afterCredits") : t("player.chapters.main"),
      time: cursor,
      end: validDuration,
      duration: validDuration - cursor,
      source: "segment",
    });
  }

  return built.map((item, index) => ({
    ...item,
    id: `segment-${index}-${Math.round(item.time * 1000)}`,
    index,
  }));
}

/** Returns the index of the chapter containing `currentTime`, or -1 if none/before first chapter. */
export function activeChapterIndex(chapters: readonly { time: number }[], currentTime: number): number {
  if (!chapters.length || !Number.isFinite(currentTime)) return -1;
  let active = -1;
  for (let i = 0; i < chapters.length; i++) {
    if (chapters[i].time <= currentTime) active = i;
    else break;
  }
  return active;
}

/**
 * Computes the target seek time for Previous (`-1`) or Next (`1`) chapter navigation.
 * Follows standard VLC/mpv/Apple TV behavior: pressing Previous within 3 seconds of the
 * current chapter's start jumps to the previous chapter; otherwise restarts the current chapter.
 */
export function adjacentChapterTime(
  chapters: readonly { time: number }[],
  currentTime: number,
  dir: -1 | 1,
  restartThreshold = CHAPTER_RESTART_THRESHOLD_S,
): number | null {
  if (!chapters.length) return null;
  const t = Number.isFinite(currentTime) ? currentTime : 0;
  const idx = activeChapterIndex(chapters, t);

  if (dir === 1) {
    if (idx < 0) return chapters[0].time;
    return idx + 1 < chapters.length ? chapters[idx + 1].time : null;
  }

  if (idx < 0) return null;
  const elapsed = t - chapters[idx].time;
  if (elapsed > restartThreshold) {
    return chapters[idx].time;
  }
  return idx > 0 ? chapters[idx - 1].time : null;
}
