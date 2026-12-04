import type { Prefs } from "../settings/prefs";
import { formatBytes, formatMs, type StartStep } from "./startLog";

export interface TorrentLimits { cacheGb: number; downloadMbps: number; uploadMbps: number; keepSharing: boolean }

export const torrentLimits = (
  p: Pick<Prefs, "torrentCacheGb" | "torrentSpeedMbps" | "torrentUploadMbps" | "torrentKeepSharing">,
  batterySaver = false,
): TorrentLimits => ({
  cacheGb: p.torrentCacheGb,
  downloadMbps: p.torrentSpeedMbps,
  uploadMbps: p.torrentUploadMbps,
  keepSharing: p.torrentKeepSharing && !batterySaver,
});

export const NO_TORRENT_ENGINE = "Torrent sources can't play on this device.";

export function torrentBlocked(
  p: Pick<Prefs, "torrentMobileData">,
  onMobileData: boolean,
  playsHere = true,
): { reason: string; settings: boolean } | null {
  if (!playsHere) return { reason: NO_TORRENT_ENGINE, settings: false };
  return onMobileData && !p.torrentMobileData
    ? { reason: "Torrent sources don't play on mobile data. Connect to Wi-Fi, or turn on Play torrent streams on mobile data in Settings → Sources.", settings: true }
    : null;
}

export type TorrentStep =
  | { kind: "searching"; trackers: number; dht: boolean }
  | { kind: "metadata"; files: number; chosen: number; ext?: string | null; size: number; ms: number }
  | { kind: "peers"; connected: number; connecting: number; downBps: number; have: number; size: number };

export const PEERS_KEY = "torrent-peers";

export function describeTorrent(step: TorrentStep): Omit<StartStep, "at"> & { key?: string } {
  const stage = "peers" as const;
  if (step.kind === "searching") {
    const where = [step.dht && "the DHT", step.trackers > 0 && `${step.trackers} tracker${step.trackers === 1 ? "" : "s"}`].filter(Boolean);
    return { text: `Looking for peers${where.length ? ` (${where.join(" and ")})` : ""}`, tone: "info", stage };
  }
  if (step.kind === "metadata") {
    const file = [step.ext ? `.${step.ext}` : null, formatBytes(step.size)].filter(Boolean).join(", ");
    const which = step.files > 1 ? `file ${step.chosen} of ${step.files} (${file})` : file;
    return { text: `File list from peers${step.ms > 0 ? ` in ${formatMs(step.ms)}` : ""}: ${which}`, tone: "ok", stage };
  }
  const parts = [
    `${step.connected} peer${step.connected === 1 ? "" : "s"} connected`,
    step.connecting > 0 && `${step.connecting} connecting`,
    `${formatBytes(step.downBps)}/s`,
    `${formatBytes(step.have)} of ${formatBytes(step.size)}`,
  ].filter(Boolean);
  return { text: parts.join(" · "), tone: step.connected > 0 ? "info" : "warn", stage, key: PEERS_KEY };
}
