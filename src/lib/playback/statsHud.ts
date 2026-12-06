/**
 * Pure playback telemetry types, ring buffer, sparkline SVG generator,
 * formatters, and strictly redacted plain-text diagnostics builder.
 */
import { audioFormatLabel, hdrLabel, resolutionLabel } from "./playingFormat";

export type StatsEngine = "mpv" | "html5" | "unknown";
export type StatsSourceKind = "http" | "torrent" | "local";

export interface StatsSourceInfo {
  kind?: StatsSourceKind;
  label?: string;
  /** Live throughput in bytes per second. */
  throughputBps?: number;
  /** Audio sync offset in seconds. */
  audioDelay?: number;
  /** Subtitle sync offset in seconds. */
  subDelay?: number;
  /** Active crop / aspect mode label. */
  cropMode?: string;
}

export interface PlaybackStatsSnapshot {
  engine: StatsEngine;
  width?: number;
  height?: number;
  /** Estimated output/display frames per second. */
  fps?: number;
  /** Container nominal frames per second. */
  containerFps?: number;
  videoCodec?: string;
  /** Active hardware decoder (e.g. "d3d11va", "videotoolbox", "no"). */
  hwdec?: string;
  colormatrix?: string;
  primaries?: string;
  gamma?: string;
  dolbyVision?: number;
  /** Output/VO dropped frames (or HTML5 droppedVideoFrames). */
  droppedFrames?: number;
  /** Decoder dropped frames (mpv decoder-frame-drop-count). */
  decoderDroppedFrames?: number;
  /** Total presented/decoded frames when reported by the engine. */
  totalFrames?: number;
  audioCodec?: string;
  audioProfile?: string;
  audioChannels?: number;
  /** Audio sample rate in Hz. */
  audioSampleRate?: number;
  /** Buffered media ahead of current playback position in seconds. */
  bufferAheadSec?: number;
  /** Cache/demuxer download speed in bytes per second. */
  cacheSpeedBps?: number;
  /** Video bitrate in bits per second. */
  videoBitrateBps?: number;
  /** Audio bitrate in bits per second. */
  audioBitrateBps?: number;
  playbackRate?: number;
  readyState?: number;
  container?: string;
  currentTime?: number;
  duration?: number;
  paused?: boolean;
}

export type MpvStatsSnapshot = PlaybackStatsSnapshot & { engine: "mpv" };

export const DEFAULT_RING_CAPACITY = 30;
export const DROP_RATE_WARN_PCT = 1;

/** Fixed-capacity numeric ring buffer for live throughput and buffer samples. */
export class StatsRingBuffer {
  private readonly cap: number;
  private readonly data: number[] = [];

  constructor(capacity = DEFAULT_RING_CAPACITY) {
    this.cap = Math.max(1, Math.floor(capacity));
  }

  get capacity(): number {
    return this.cap;
  }

  get length(): number {
    return this.data.length;
  }

  push(value: number): void {
    if (!Number.isFinite(value)) return;
    const clamped = Math.max(0, value);
    if (this.data.length >= this.cap) this.data.shift();
    this.data.push(clamped);
  }

  values(): number[] {
    return this.data.slice();
  }

  latest(): number | undefined {
    return this.data.length ? this.data[this.data.length - 1] : undefined;
  }

  max(): number {
    let m = 0;
    for (const v of this.data) if (v > m) m = v;
    return m;
  }

  clear(): void {
    this.data.length = 0;
  }
}

/** Pure helper that appends a sample to a fixed-capacity window. */
export function appendRingSample(
  samples: readonly number[],
  value: number,
  capacity = DEFAULT_RING_CAPACITY,
): number[] {
  const cap = Math.max(1, Math.floor(capacity));
  if (!Number.isFinite(value)) return samples.slice(-cap);
  const next = samples.length >= cap ? samples.slice(samples.length - cap + 1) : samples.slice();
  next.push(Math.max(0, value));
  return next;
}

export interface SparklinePoint {
  x: number;
  y: number;
}

export interface SparklineGeometry {
  linePoints: string;
  linePath: string;
  areaPath: string;
  maxValue: number;
  latestValue: number;
  endPoint: SparklinePoint | null;
}

export interface SparklineOptions {
  padding?: number;
  /** Minimum upper bound for Y scaling so tiny noise doesn't look maxed out. */
  minMax?: number;
}

const round2 = (n: number): number => Math.round(n * 100) / 100;

/**
 * Generates crisp, zero-NaN SVG polyline/path strings for a monochrome sparkline.
 * Fixed viewBox coordinates keep rendering sharp and free of layout shift.
 */
export function buildSparkline(
  samples: readonly number[],
  width: number,
  height: number,
  options: SparklineOptions = {},
): SparklineGeometry {
  const clean = samples.filter((v) => Number.isFinite(v)).map((v) => Math.max(0, v));
  if (!clean.length || width <= 0 || height <= 0) {
    return { linePoints: "", linePath: "", areaPath: "", maxValue: 0, latestValue: 0, endPoint: null };
  }

  const pad = Math.max(0, Math.min(options.padding ?? 2, width / 4, height / 4));
  const innerW = Math.max(1, width - pad * 2);
  const innerH = Math.max(1, height - pad * 2);
  const bottomY = round2(height - pad);

  let dataMax = 0;
  for (const v of clean) if (v > dataMax) dataMax = v;
  const scaleMax = Math.max(dataMax, options.minMax ?? 0);
  const latestValue = clean[clean.length - 1];

  const yOf = (v: number): number => {
    if (scaleMax <= 0) return bottomY;
    const ratio = Math.min(1, Math.max(0, v / scaleMax));
    return round2(bottomY - ratio * innerH);
  };

  let pts: SparklinePoint[];
  if (clean.length === 1) {
    const y = yOf(clean[0]);
    pts = [
      { x: round2(pad), y },
      { x: round2(width - pad), y },
    ];
  } else {
    const step = innerW / (clean.length - 1);
    pts = clean.map((v, i) => ({
      x: round2(pad + i * step),
      y: yOf(v),
    }));
  }

  const linePoints = pts.map((p) => `${p.x},${p.y}`).join(" ");
  const linePath = pts.map((p, i) => `${i === 0 ? "M" : "L"}${p.x} ${p.y}`).join(" ");
  const first = pts[0];
  const last = pts[pts.length - 1];
  const areaPath = `${linePath} L${last.x} ${bottomY} L${first.x} ${bottomY} Z`;

  return {
    linePoints,
    linePath,
    areaPath,
    maxValue: dataMax,
    latestValue,
    endPoint: last,
  };
}

/** Computes buffered media ahead of `currentTime` in seconds from HTML5/adapter TimeRanges. */
export function computeBufferedAhead(
  buffered: Pick<TimeRanges, "length" | "start" | "end"> | null | undefined,
  currentTime: number,
): number | undefined {
  if (!buffered || !Number.isFinite(currentTime) || buffered.length <= 0) return undefined;
  const pos = Math.max(0, currentTime);
  const EPS = 0.25;
  try {
    for (let i = 0; i < buffered.length; i++) {
      const start = buffered.start(i);
      const end = buffered.end(i);
      if (pos >= start - EPS && pos <= end + EPS) {
        return Math.max(0, end - pos);
      }
    }
    return 0;
  } catch {
    return undefined;
  }
}

export function formatResolution(width?: number, height?: number): string {
  if (!width || !height || !Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) {
    return "—";
  }
  const w = Math.round(width);
  const h = Math.round(height);
  const tag = resolutionLabel(w, h);
  return tag ? `${w} × ${h} (${tag})` : `${w} × ${h}`;
}

export function formatFps(fps?: number, containerFps?: number): string {
  const val = fps != null && Number.isFinite(fps) && fps > 0
    ? fps
    : containerFps != null && Number.isFinite(containerFps) && containerFps > 0
      ? containerFps
      : undefined;
  return val != null ? `${val.toFixed(2)} fps` : "—";
}

/** Formats bits per second (e.g. video-bitrate, audio-bitrate). */
export function formatBitrate(bps?: number): string {
  if (bps == null || !Number.isFinite(bps) || bps <= 0) return "—";
  if (bps >= 1e9) return `${(bps / 1e9).toFixed(2)} Gbps`;
  if (bps >= 1e6) return `${(bps / 1e6).toFixed(1)} Mbps`;
  if (bps >= 1e3) return `${Math.round(bps / 1e3)} kbps`;
  return `${Math.round(bps)} bps`;
}

/** Formats bytes per second (e.g. mpv cache-speed, torrent/HTTP throughputBps). */
export function formatThroughput(bytesPerSec?: number): string {
  if (bytesPerSec == null || !Number.isFinite(bytesPerSec) || bytesPerSec < 0) return "—";
  if (bytesPerSec === 0) return "0 B/s";
  if (bytesPerSec >= 1e9) return `${(bytesPerSec / 1e9).toFixed(2)} GB/s`;
  if (bytesPerSec >= 1e6) return `${(bytesPerSec / 1e6).toFixed(1)} MB/s`;
  if (bytesPerSec >= 1e3) return `${Math.round(bytesPerSec / 1e3)} KB/s`;
  return `${Math.round(bytesPerSec)} B/s`;
}

export function formatBufferAhead(seconds?: number): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return "—";
  if (seconds >= 60) {
    const mins = Math.floor(seconds / 60);
    const rem = Math.floor(seconds % 60);
    return `${mins}m ${String(rem).padStart(2, "0")}s`;
  }
  return `${seconds.toFixed(1)} s`;
}

export interface DroppedFramesSummary {
  dropped: number;
  decoderDropped: number;
  totalDropped: number;
  totalFrames?: number;
  dropRatePct?: number;
  /** True strictly when drop rate > 1%. */
  warn: boolean;
  text: string;
}

export function formatDroppedFrames(
  droppedFrames?: number,
  decoderDroppedFrames?: number,
  totalFrames?: number,
): DroppedFramesSummary {
  const hasVo = droppedFrames != null && Number.isFinite(droppedFrames) && droppedFrames >= 0;
  const hasDec = decoderDroppedFrames != null && Number.isFinite(decoderDroppedFrames) && decoderDroppedFrames >= 0;
  const hasTotal = totalFrames != null && Number.isFinite(totalFrames) && totalFrames > 0;

  if (!hasVo && !hasDec) {
    return { dropped: 0, decoderDropped: 0, totalDropped: 0, warn: false, text: "—" };
  }

  const dropped = hasVo ? Math.round(droppedFrames!) : 0;
  const decoderDropped = hasDec ? Math.round(decoderDroppedFrames!) : 0;
  const totalDropped = dropped + decoderDropped;

  if (hasTotal) {
    const tf = Math.round(totalFrames!);
    const dropRatePct = Math.min(100, (totalDropped * 100) / tf);
    const warn = dropRatePct > DROP_RATE_WARN_PCT;
    const base = `${totalDropped} (${dropRatePct.toFixed(1)}%)`;
    const text = decoderDropped > 0 ? `${base} · ${decoderDropped} dec` : base;
    return { dropped, decoderDropped, totalDropped, totalFrames: tf, dropRatePct, warn, text };
  }

  const text = decoderDropped > 0
    ? `${totalDropped} (${dropped} vo, ${decoderDropped} dec)`
    : `${totalDropped}`;
  return { dropped, decoderDropped, totalDropped, warn: false, text };
}

const VIDEO_CODEC_NAMES: Record<string, string> = {
  hevc: "HEVC",
  h265: "HEVC",
  h264: "H.264",
  avc: "H.264",
  av1: "AV1",
  vp9: "VP9",
  vp8: "VP8",
  mpeg2video: "MPEG-2",
  vc1: "VC-1",
};

export function formatVideoCodec(codec?: string): string | undefined {
  if (!codec) return undefined;
  const trimmed = codec.trim();
  if (!trimmed) return undefined;
  const first = trimmed.split(/[\s(]/)[0].toLowerCase();
  return VIDEO_CODEC_NAMES[first] ?? trimmed.toUpperCase();
}

export function formatHwdec(hwdec?: string): string | undefined {
  if (hwdec == null) return undefined;
  const v = hwdec.trim();
  if (!v || v.toLowerCase() === "no" || v.toLowerCase() === "none" || v.toLowerCase() === "software") {
    return "Software";
  }
  return `HW (${v})`;
}

function normalizeColorToken(token?: string): string | undefined {
  if (!token) return undefined;
  const t = token.trim().toLowerCase();
  if (!t || t === "auto" || t === "unknown") return undefined;
  if (t.startsWith("bt.2020")) return "BT.2020";
  if (t.startsWith("bt.709")) return "BT.709";
  if (t.startsWith("bt.601")) return "BT.601";
  if (t.includes("p3")) return "DCI-P3";
  return token.trim().toUpperCase();
}

export function formatColorPipeline(input: {
  colormatrix?: string;
  primaries?: string;
  gamma?: string;
  dolbyVision?: number;
}): string | undefined {
  const hdr = hdrLabel(input.gamma, input.dolbyVision);
  const primaries = normalizeColorToken(input.primaries);
  const matrix = normalizeColorToken(input.colormatrix);
  const gamut = primaries ?? matrix;
  if (!hdr && !gamut) return undefined;
  const dynamicRange = hdr ?? "SDR";
  return gamut ? `${dynamicRange} · ${gamut}` : dynamicRange;
}

const CHANNEL_LAYOUT: Record<number, string> = { 8: "7.1", 6: "5.1", 2: "2.0", 1: "Mono" };

export function formatAudioSummary(input: {
  audioCodec?: string;
  audioProfile?: string;
  audioChannels?: number;
  audioSampleRate?: number;
}): string | undefined {
  const codec = audioFormatLabel(input.audioCodec, input.audioProfile)
    ?? (input.audioCodec?.trim() ? input.audioCodec.trim().toUpperCase() : undefined);
  const layout = input.audioChannels && Number.isFinite(input.audioChannels) && input.audioChannels > 0
    ? (CHANNEL_LAYOUT[Math.round(input.audioChannels)] ?? `${Math.round(input.audioChannels)} ch`)
    : undefined;
  const rate = input.audioSampleRate && Number.isFinite(input.audioSampleRate) && input.audioSampleRate > 0
    ? `${input.audioSampleRate % 1000 === 0 ? (input.audioSampleRate / 1000).toFixed(0) : (input.audioSampleRate / 1000).toFixed(1)} kHz`
    : undefined;
  const parts = [codec, layout, rate].filter((p): p is string => Boolean(p));
  return parts.length ? parts.join(" · ") : undefined;
}

const READY_STATE_LABEL: Record<number, string> = {
  0: "Nothing",
  1: "Metadata",
  2: "Current",
  3: "Future",
  4: "Ready",
};

export function formatReadyState(readyState?: number): string | undefined {
  if (readyState == null || !Number.isFinite(readyState)) return undefined;
  const n = Math.max(0, Math.min(4, Math.round(readyState)));
  return `${READY_STATE_LABEL[n] ?? n} (${n}/4)`;
}

export function formatDelay(seconds?: number): string | undefined {
  if (seconds == null || !Number.isFinite(seconds) || Math.abs(seconds) < 0.0005) return undefined;
  const sign = seconds > 0 ? "+" : "";
  return `${sign}${seconds.toFixed(2)}s`;
}

export function formatSourceKind(kind?: StatsSourceKind): string | undefined {
  if (kind === "http") return "HTTP";
  if (kind === "torrent") return "Torrent";
  if (kind === "local") return "Local";
  return undefined;
}

// Strict redaction patterns per AGENTS.md (no URLs, tokens, secrets, PII, IPs, or local home paths).
const SCHEME_URL_RE = /\b[a-z][a-z0-9+.-]{1,15}:\/\/[^\s"'<>]+/gi;
const MAGNET_RE = /\bmagnet:\?[^\s"'<>()]+/gi;
const AUTH_SCHEME_RE = /\b(Bearer|Basic|Token)\s+[A-Za-z0-9\-._~+/]+=*/gi;
const JWT_RE = /\beyJ[A-Za-z0-9_-]{4,}\.eyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\b/g;
const SECRET_PARAM_RE =
  /\b((?:[A-Za-z0-9]+[_-])*(?:api[_-]?key|access[_-]?token|refresh[_-]?token|auth(?:[_-]?token)?|token|secret|password|passwd|sig(?:nature)?|session(?:[_-]?id)?|key))\s*([=:])\s*(?!Bearer\b|Basic\b|Token\b|\[redacted\])[^\s&;,"')]+/gi;
const EMAIL_RE = /\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b/g;
const LOCAL_HOST_RE = /\b(?:[A-Za-z0-9-]+\.)+local(?::\d{1,5})?\b/gi;
const IPV4_RE = /\b(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d)(?::\d{1,5})?\b/g;
const IPV6_BRACKET_RE = /\[(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}(?:%[A-Za-z0-9._-]+)?\](?::\d{1,5})?/gi;
const IPV6_BARE_RE =
  /(?<![A-Za-z0-9:])(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}(?:%[A-Za-z0-9._-]+)?(?![A-Za-z0-9:])/gi;
const UNIX_HOME_RE =
  /(?:\/Users\/|\/home\/)(?:[^\s\\/\r\n:"'<>)]+(?: [^\s\\/\r\n:"'<>)]+)*\/)*[^\s"'<>)]+/g;
const WIN_PATH_RE =
  /\b[A-Za-z]:\\(?:[^\s\\/\r\n:"'<>)]+(?: [^\s\\/\r\n:"'<>)]+)*\\)*[^\s"'<>)]+/g;
const UNC_PATH_RE =
  /\\\\[^\s\\"'<>)]+\\(?:[^\s\\/\r\n:"'<>)]+(?: [^\s\\/\r\n:"'<>)]+)*\\)*[^\s"'<>)]+/g;
const HEX_HASH_RE = /\b[0-9a-f]{32,}\b/gi;

/**
 * Strictly redacts URLs, magnet links, tokens/JWTs/credentials, IPv4/IPv6 addresses,
 * local `.local` hostnames, emails, hashes, and local file/home paths from diagnostic strings.
 */
export function redactDiagnosticsText(input: string): string {
  return input
    .replace(SCHEME_URL_RE, (match) => {
      const trimmed = match.replace(/[),.;:!?]+$/, "");
      return `[redacted-url]${match.slice(trimmed.length)}`;
    })
    .replace(MAGNET_RE, "[redacted-url]")
    .replace(AUTH_SCHEME_RE, "$1 [redacted]")
    .replace(JWT_RE, "[redacted-token]")
    .replace(SECRET_PARAM_RE, "$1$2[redacted]")
    .replace(EMAIL_RE, "[redacted-email]")
    .replace(LOCAL_HOST_RE, "[redacted-host]")
    .replace(IPV6_BRACKET_RE, "[redacted-ip]")
    .replace(IPV4_RE, "[redacted-ip]")
    .replace(IPV6_BARE_RE, (match) => {
      const addr = match.split("%", 1)[0];
      return (addr.includes("::") && /[0-9a-f]/i.test(addr)) || addr.split(":").filter(Boolean).length >= 4
        ? "[redacted-ip]"
        : match;
    })
    .replace(UNC_PATH_RE, "[redacted-path]")
    .replace(WIN_PATH_RE, "[redacted-path]")
    .replace(UNIX_HOME_RE, "[redacted-path]")
    .replace(HEX_HASH_RE, "[redacted-token]");
}

/** Builds a clean, strictly redacted plain-text technical summary for clipboard export. */
export function formatDiagnosticsText(
  snapshot: PlaybackStatsSnapshot | null,
  sourceInfo?: StatsSourceInfo,
): string {
  const lines: string[] = ["Polarity Playback Diagnostics"];
  const add = (label: string, value?: string) => {
    if (value && value !== "—") lines.push(`${`${label}:`.padEnd(13)} ${value}`);
  };

  if (snapshot) {
    add("Engine", snapshot.engine === "mpv" ? "mpv" : snapshot.engine === "html5" ? "HTML5" : "Unknown");
    if (snapshot.container) add("Container", snapshot.container);
  }

  const sourceParts = [formatSourceKind(sourceInfo?.kind), sourceInfo?.label?.trim()].filter(Boolean);
  if (sourceParts.length) add("Source", sourceParts.join(" · "));

  if (snapshot) {
    const res = formatResolution(snapshot.width, snapshot.height);
    const codec = formatVideoCodec(snapshot.videoCodec);
    const fps = formatFps(snapshot.fps, snapshot.containerFps);
    const videoParts = [res !== "—" ? res : undefined, codec, fps !== "—" ? fps : undefined].filter(Boolean);
    if (videoParts.length) add("Video", videoParts.join(" · "));

    add("Decoder", formatHwdec(snapshot.hwdec));
    add("Color", formatColorPipeline(snapshot));

    const drops = formatDroppedFrames(snapshot.droppedFrames, snapshot.decoderDroppedFrames, snapshot.totalFrames);
    if (drops.text !== "—") add("Dropped", drops.text);

    add("Audio", formatAudioSummary(snapshot));

    const vbr = formatBitrate(snapshot.videoBitrateBps);
    const abr = formatBitrate(snapshot.audioBitrateBps);
    const brParts = [vbr !== "—" ? `Video ${vbr}` : undefined, abr !== "—" ? `Audio ${abr}` : undefined].filter(Boolean);
    if (brParts.length) add("Bitrate", brParts.join(" · "));

    add("Buffer", formatBufferAhead(snapshot.bufferAheadSec));

    const throughput = sourceInfo?.throughputBps ?? snapshot.cacheSpeedBps;
    if (throughput != null && Number.isFinite(throughput) && throughput >= 0) {
      add("Throughput", formatThroughput(throughput));
    }

    const speed = snapshot.playbackRate != null && Number.isFinite(snapshot.playbackRate)
      ? `${snapshot.playbackRate.toFixed(2)}×`
      : undefined;
    const state = snapshot.paused === true ? "Paused" : snapshot.paused === false ? "Playing" : undefined;
    const ready = snapshot.engine === "html5" ? formatReadyState(snapshot.readyState) : undefined;
    const playbackParts = [speed, state, ready].filter(Boolean);
    if (playbackParts.length) add("Playback", playbackParts.join(" · "));
  }

  const syncParts = [
    formatDelay(sourceInfo?.audioDelay) ? `Audio ${formatDelay(sourceInfo?.audioDelay)}` : undefined,
    formatDelay(sourceInfo?.subDelay) ? `Sub ${formatDelay(sourceInfo?.subDelay)}` : undefined,
    sourceInfo?.cropMode?.trim() ? `Crop ${sourceInfo.cropMode.trim()}` : undefined,
  ].filter(Boolean);
  if (syncParts.length) add("Sync / Crop", syncParts.join(" · "));

  return redactDiagnosticsText(lines.join("\n"));
}
