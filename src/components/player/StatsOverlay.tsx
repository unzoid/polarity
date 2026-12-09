import "./statsOverlay.css";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  buildSparkline,
  computeBufferedAhead,
  DEFAULT_RING_CAPACITY,
  formatAudioSummary,
  formatBitrate,
  formatBufferAhead,
  formatColorPipeline,
  formatDelay,
  formatDiagnosticsText,
  formatDroppedFrames,
  formatFps,
  formatHwdec,
  formatReadyState,
  formatResolution,
  formatSourceKind,
  formatThroughput,
  formatVideoCodec,
  redactDiagnosticsText,
  StatsRingBuffer,
  type PlaybackStatsSnapshot,
  type StatsSourceInfo,
} from "../../lib/playback/statsHud";
import { Check, Close, Copy } from "../icons";
import { useDismiss } from "../../lib/ui";
import { isMpv, type MediaLike } from "./mpvMedia";

export type { StatsSourceInfo };

export interface StatsOverlayProps {
  open: boolean;
  media: MediaLike | null;
  onClose: () => void;
  sourceInfo?: StatsSourceInfo;
  /** Polling interval in milliseconds while open (default 1000). */
  pollMs?: number;
}

const DEFAULT_POLL_MS = 1000;
const COPY_FEEDBACK_MS = 2000;
const SPARK_W = 264;
const SPARK_H = 36;

interface SnapshotProvider {
  getStatsSnapshot(): Promise<PlaybackStatsSnapshot>;
}

function hasStatsSnapshot(media: MediaLike): media is MediaLike & SnapshotProvider {
  return isMpv(media) || typeof (media as Partial<SnapshotProvider>).getStatsSnapshot === "function";
}

interface HtmlVideoLike extends MediaLike {
  videoWidth?: number;
  videoHeight?: number;
  getVideoPlaybackQuality?: () => { droppedVideoFrames?: number; totalVideoFrames?: number };
}

/** Reads a live telemetry snapshot from either MpvMedia or an HTML5 `<video>` element. */
export async function readMediaStats(media: MediaLike | null): Promise<PlaybackStatsSnapshot | null> {
  if (!media) return null;
  if (hasStatsSnapshot(media)) {
    try {
      return await media.getStatsSnapshot();
    } catch {
      return { engine: "mpv" };
    }
  }

  const v = media as HtmlVideoLike;
  const width = typeof v.videoWidth === "number" && v.videoWidth > 0 ? v.videoWidth : undefined;
  const height = typeof v.videoHeight === "number" && v.videoHeight > 0 ? v.videoHeight : undefined;

  let droppedFrames: number | undefined;
  let totalFrames: number | undefined;
  if (typeof v.getVideoPlaybackQuality === "function") {
    try {
      const q = v.getVideoPlaybackQuality();
      if (typeof q?.droppedVideoFrames === "number" && Number.isFinite(q.droppedVideoFrames)) {
        droppedFrames = Math.max(0, q.droppedVideoFrames);
      }
      if (typeof q?.totalVideoFrames === "number" && Number.isFinite(q.totalVideoFrames)) {
        totalFrames = Math.max(0, q.totalVideoFrames);
      }
    } catch {
      // Ignore environments where playback quality API throws.
    }
  }

  const currentTime = Number.isFinite(v.currentTime) ? v.currentTime : undefined;
  const duration = Number.isFinite(v.duration) ? v.duration : undefined;
  const bufferAheadSec = currentTime != null ? computeBufferedAhead(v.buffered, currentTime) : undefined;

  return {
    engine: "html5",
    width,
    height,
    droppedFrames,
    totalFrames,
    bufferAheadSec,
    playbackRate: Number.isFinite(v.playbackRate) ? v.playbackRate : undefined,
    readyState: Number.isFinite(v.readyState) ? v.readyState : undefined,
    currentTime,
    duration,
    paused: typeof v.paused === "boolean" ? v.paused : undefined,
  };
}

/**
 * Live playback diagnostics HUD.
 * Renders nothing and runs zero timers/IPC calls when `open` is false.
 */
export function StatsOverlay(props: StatsOverlayProps) {
  if (!props.open) return null;
  return <StatsOverlayPanel {...props} />;
}

interface RollingDrops {
  baselineDrops: number | null;
  lastTotalDrops: number | null;
  lastDuration: number | undefined;
  lastAt: number;
  observedFrames: number;
  observedDrops: number;
}

function StatsOverlayPanel({ media, onClose, sourceInfo, pollMs = DEFAULT_POLL_MS }: StatsOverlayProps) {
  const t = useT();
  useDismiss(true, onClose);
  const gradId = useId();
  const [snapshot, setSnapshot] = useState<PlaybackStatsSnapshot | null>(null);
  const [throughputSeries, setThroughputSeries] = useState<number[]>([]);
  const [bufferSeries, setBufferSeries] = useState<number[]>([]);
  const [rollingDropRate, setRollingDropRate] = useState<number | undefined>(undefined);
  const [copyState, setCopyState] = useState<"idle" | "copied" | "failed">("idle");

  const sourceInfoRef = useRef(sourceInfo);
  sourceInfoRef.current = sourceInfo;

  const throughputRing = useRef(new StatsRingBuffer(DEFAULT_RING_CAPACITY));
  const bufferRing = useRef(new StatsRingBuffer(DEFAULT_RING_CAPACITY));
  const rollingRef = useRef<RollingDrops>({
    baselineDrops: null,
    lastTotalDrops: null,
    lastDuration: undefined,
    lastAt: 0,
    observedFrames: 0,
    observedDrops: 0,
  });
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    throughputRing.current.clear();
    bufferRing.current.clear();
    rollingRef.current = {
      baselineDrops: null,
      lastTotalDrops: null,
      lastDuration: undefined,
      lastAt: 0,
      observedFrames: 0,
      observedDrops: 0,
    };
    setThroughputSeries([]);
    setBufferSeries([]);
    setRollingDropRate(undefined);

    let alive = true;
    let inFlight = false;

    const sample = async () => {
      if (!alive || inFlight) return;
      inFlight = true;
      try {
        const snap = await readMediaStats(media);
        if (!alive) return;
        setSnapshot(snap);

        const now = performance.now();
        const info = sourceInfoRef.current;
        const throughput = info?.throughputBps ?? snap?.cacheSpeedBps;
        if (throughput != null && Number.isFinite(throughput) && throughput >= 0) {
          throughputRing.current.push(throughput);
          setThroughputSeries(throughputRing.current.values());
        }

        if (snap?.bufferAheadSec != null && Number.isFinite(snap.bufferAheadSec) && snap.bufferAheadSec >= 0) {
          bufferRing.current.push(snap.bufferAheadSec);
          setBufferSeries(bufferRing.current.values());
        }

        // For engines that report cumulative dropped frames without totalFrames (mpv),
        // track rolling drop rate over observed unpaused playback so >1% drops warn accurately.
        if (snap && snap.totalFrames == null) {
          const totalDrops = (snap.droppedFrames ?? 0) + (snap.decoderDroppedFrames ?? 0);
          const fps = snap.fps ?? snap.containerFps ?? 0;
          const r = rollingRef.current;
          const nextDuration = snap.duration != null && Number.isFinite(snap.duration) ? snap.duration : undefined;
          const durationChanged =
            r.lastDuration != null &&
            nextDuration != null &&
            Math.abs(nextDuration - r.lastDuration) > 1;
          const dropsReset =
            (r.baselineDrops != null && totalDrops < r.baselineDrops) ||
            (r.lastTotalDrops != null && totalDrops < r.lastTotalDrops);
          if (r.baselineDrops == null || dropsReset || durationChanged) {
            r.baselineDrops = totalDrops;
            r.lastTotalDrops = totalDrops;
            r.lastDuration = nextDuration;
            r.lastAt = now;
            r.observedFrames = 0;
            r.observedDrops = 0;
            setRollingDropRate(undefined);
          } else {
            if (r.lastDuration == null && nextDuration != null) {
              r.lastDuration = nextDuration;
            }
            const dtSec = Math.max(0, (now - r.lastAt) / 1000);
            r.lastAt = now;
            r.lastTotalDrops = totalDrops;
            if (!snap.paused && fps > 0 && dtSec > 0) {
              r.observedFrames += dtSec * fps * (snap.playbackRate ?? 1);
            }
            const deltaDrops = Math.max(0, totalDrops - r.baselineDrops);
            r.observedDrops = deltaDrops;
            if (r.observedFrames >= 10) {
              setRollingDropRate(Math.min(100, (r.observedDrops / r.observedFrames) * 100));
            }
          }
        } else {
          setRollingDropRate(undefined);
        }
      } finally {
        inFlight = false;
      }
    };

    void sample();
    const interval = window.setInterval(() => {
      void sample();
    }, Math.max(100, pollMs));

    return () => {
      alive = false;
      window.clearInterval(interval);
    };
  }, [media, pollMs]);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current != null) window.clearTimeout(copyTimerRef.current);
    };
  }, []);

  const handleCopy = useCallback(() => {
    const text = formatDiagnosticsText(snapshot, sourceInfoRef.current);
    const write = navigator.clipboard?.writeText?.(text);
    const finish = (next: "copied" | "failed") => {
      setCopyState(next);
      if (copyTimerRef.current != null) window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(() => {
        setCopyState("idle");
        copyTimerRef.current = null;
      }, COPY_FEEDBACK_MS);
    };
    if (!write) {
      finish("failed");
      return;
    }
    void write.then(() => finish("copied"), () => finish("failed"));
  }, [snapshot]);

  const liveThroughput = sourceInfo?.throughputBps ?? snapshot?.cacheSpeedBps;
  const hasThroughput = throughputSeries.length > 0 && (throughputSeries.some((v) => v > 0) || (liveThroughput ?? 0) > 0);
  const sparkMode = hasThroughput ? "throughput" : "buffer";
  const activeSeries = sparkMode === "throughput" ? throughputSeries : bufferSeries;

  const spark = useMemo(
    () => buildSparkline(activeSeries, SPARK_W, SPARK_H, { padding: 2, minMax: sparkMode === "throughput" ? 1024 : 1 }),
    [activeSeries, sparkMode],
  );

  const engineLabel = snapshot?.engine === "mpv" ? "mpv" : snapshot?.engine === "html5" ? "HTML5" : t("player.stats.enginePlayer");
  const resolution = formatResolution(snapshot?.width, snapshot?.height);
  const codec = formatVideoCodec(snapshot?.videoCodec);
  const fps = formatFps(snapshot?.fps, snapshot?.containerFps);
  const codecFps = [codec, fps !== "—" ? fps : undefined].filter(Boolean).join(" · ") || "—";
  const hwdec = formatHwdec(snapshot?.hwdec);
  const color = snapshot ? formatColorPipeline(snapshot) : undefined;
  const audio = snapshot ? formatAudioSummary(snapshot) : undefined;
  const bufferAhead = formatBufferAhead(snapshot?.bufferAheadSec);
  const throughputText = liveThroughput != null && Number.isFinite(liveThroughput) && liveThroughput >= 0
    ? formatThroughput(liveThroughput)
    : undefined;

  const dropsSummary = useMemo(() => {
    const base = formatDroppedFrames(snapshot?.droppedFrames, snapshot?.decoderDroppedFrames, snapshot?.totalFrames);
    if (base.dropRatePct == null && rollingDropRate != null && base.totalDropped > 0) {
      return {
        ...base,
        dropRatePct: rollingDropRate,
        warn: rollingDropRate > 1,
      };
    }
    return base;
  }, [snapshot?.droppedFrames, snapshot?.decoderDroppedFrames, snapshot?.totalFrames, rollingDropRate]);

  const bitrateText = useMemo(() => {
    const vbr = formatBitrate(snapshot?.videoBitrateBps);
    const abr = formatBitrate(snapshot?.audioBitrateBps);
    const parts = [vbr !== "—" ? vbr : undefined, abr !== "—" ? `${abr} aud` : undefined].filter(Boolean);
    return parts.length ? parts.join(" · ") : undefined;
  }, [snapshot?.videoBitrateBps, snapshot?.audioBitrateBps]);

  const sourceText = useMemo(() => {
    const kind = formatSourceKind(sourceInfo?.kind);
    const cleanLabel = sourceInfo?.label?.trim() ? redactDiagnosticsText(sourceInfo.label.trim()) : undefined;
    const parts = [kind, cleanLabel].filter(Boolean);
    return parts.length ? parts.join(" · ") : undefined;
  }, [sourceInfo?.kind, sourceInfo?.label]);

  const speedStateText = useMemo(() => {
    const speed = snapshot?.playbackRate != null && Number.isFinite(snapshot.playbackRate)
      ? `${snapshot.playbackRate.toFixed(2)}×`
      : undefined;
    const ready = snapshot?.engine === "html5" ? formatReadyState(snapshot.readyState) : undefined;
    const state = snapshot?.paused === true ? t("social.party.statusPaused") : snapshot?.paused === false ? t("player.sources.playing") : undefined;
    const parts = [speed, ready ?? state].filter(Boolean);
    return parts.length ? parts.join(" · ") : "—";
  }, [snapshot?.playbackRate, snapshot?.engine, snapshot?.readyState, snapshot?.paused, t]);

  const syncCropText = useMemo(() => {
    const aDelay = formatDelay(sourceInfo?.audioDelay);
    const sDelay = formatDelay(sourceInfo?.subDelay);
    const crop = sourceInfo?.cropMode?.trim();
    const parts = [
      aDelay ? `A ${aDelay}` : undefined,
      sDelay ? `S ${sDelay}` : undefined,
      crop ? crop : undefined,
    ].filter(Boolean);
    return parts.length ? parts.join(" · ") : undefined;
  }, [sourceInfo?.audioDelay, sourceInfo?.subDelay, sourceInfo?.cropMode]);

  const sparkValueText = sparkMode === "throughput"
    ? formatThroughput(activeSeries.length ? spark.latestValue : liveThroughput)
    : formatBufferAhead(activeSeries.length ? spark.latestValue : snapshot?.bufferAheadSec);

  const sparkPeakText = activeSeries.length > 1
    ? (sparkMode === "throughput" ? formatThroughput(spark.maxValue) : formatBufferAhead(spark.maxValue))
    : undefined;

  return (
    <aside
      className="stats-overlay"
      role="region"
      aria-label={t("player.stats.aria")}
      data-engine={snapshot?.engine ?? "unknown"}
      onClick={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()}
    >
      <div className="stats-overlay-head">
        <div className="stats-overlay-title-wrap">
          <h2 className="stats-overlay-title">{t("player.stats.heading")}</h2>
          <span className="stats-overlay-badge">{engineLabel}</span>
        </div>
        <div className="stats-overlay-actions">
          <button
            type="button"
            className="stats-overlay-btn stats-overlay-copy"
            data-state={copyState}
            aria-label={t("player.stats.copyAria")}
            onClick={handleCopy}
          >
            {copyState === "copied" ? <Check size={12} /> : <Copy size={12} />}
            <span>{copyState === "copied" ? t("common.copied") : copyState === "failed" ? t("player.stats.copyFailed") : t("common.copy")}</span>
          </button>
          <button
            type="button"
            className="stats-overlay-btn stats-overlay-close"
            aria-label={t("player.stats.closeAria")}
            onClick={onClose}
          >
            <Close size={14} />
          </button>
        </div>
      </div>

      <div className="stats-overlay-spark" data-mode={sparkMode}>
        <div className="stats-overlay-spark-head">
          <span className="stats-overlay-spark-label">
            {sparkMode === "throughput" ? t("player.stats.throughput") : t("player.stats.bufferAhead")}
          </span>
          <span className="stats-overlay-spark-nums tabular">
            <span className="stats-overlay-spark-value">{sparkValueText}</span>
            {sparkPeakText && <span className="stats-overlay-spark-peak">{t("player.stats.peakValue", { value: sparkPeakText })}</span>}
          </span>
        </div>
        <svg
          className="stats-overlay-spark-svg"
          width={SPARK_W}
          height={SPARK_H}
          viewBox={`0 0 ${SPARK_W} ${SPARK_H}`}
          preserveAspectRatio="none"
          aria-hidden="true"
        >
          <defs>
            <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor="#ffffff" stopOpacity="0.22" />
              <stop offset="100%" stopColor="#ffffff" stopOpacity="0.01" />
            </linearGradient>
          </defs>
          <line className="stats-overlay-spark-base" x1={2} y1={SPARK_H - 2} x2={SPARK_W - 2} y2={SPARK_H - 2} />
          {spark.areaPath && <path d={spark.areaPath} fill={`url(#${gradId})`} />}
          {spark.linePath && <path className="stats-overlay-spark-line" d={spark.linePath} />}
          {spark.endPoint && (
            <circle className="stats-overlay-spark-dot" cx={spark.endPoint.x} cy={spark.endPoint.y} r={2.25} />
          )}
        </svg>
      </div>

      <dl className="stats-overlay-grid">
        {sourceText && <StatRow label={t("player.sources.sectionSource")} value={sourceText} />}
        <StatRow label={t("player.stats.video")} value={resolution} muted={resolution === "—"} />
        <StatRow label={t("player.stats.stream")} value={codecFps} muted={codecFps === "—"} />
        {hwdec && <StatRow label={t("player.stats.decoder")} value={hwdec} />}
        {color && <StatRow label={t("player.subtitles.color")} value={color} />}
        <StatRow
          label={t("player.stats.dropped")}
          value={dropsSummary.text}
          warn={dropsSummary.warn}
          muted={dropsSummary.text === "—"}
        />
        {audio && <StatRow label={t("player.audio")} value={audio} />}
        {bitrateText && <StatRow label={t("player.stats.bitrate")} value={bitrateText} />}
        <StatRow label={t("player.stats.buffer")} value={bufferAhead} muted={bufferAhead === "—"} />
        {throughputText && <StatRow label={t("player.stats.throughput")} value={throughputText} />}
        <StatRow label={t("player.stats.playback")} value={speedStateText} muted={speedStateText === "—"} />
        {syncCropText && <StatRow label={t("player.stats.syncCrop")} value={syncCropText} />}
      </dl>
    </aside>
  );
}

function StatRow({
  label,
  value,
  warn = false,
  muted = false,
}: {
  label: string;
  value: string;
  warn?: boolean;
  muted?: boolean;
}) {
  return (
    <>
      <dt className="stats-overlay-key">{label}</dt>
      <dd
        className="stats-overlay-val tabular"
        data-warn={warn ? "true" : undefined}
        data-muted={muted ? "true" : undefined}
        title={value}
      >
        {value}
      </dd>
    </>
  );
}
