import { languageName } from "./languages";

export interface PlayingFormatInput {
  width?: number; height?: number; gamma?: string; dolbyVision?: number;
  audio?: { codec?: string; profile?: string; channels?: number; lang?: string };
}

const RES_BOUNDS: [number, number, string][] = [[3200, 2000, "4K"], [2300, 1400, "1440p"], [1700, 1000, "1080p"], [1100, 700, "720p"]];
const AUDIO_CODECS: Record<string, string> = { truehd: "TrueHD", eac3: "Dolby Digital Plus", ac3: "Dolby Digital" };
const LAYOUT: Record<number, string> = { 8: "7.1", 6: "5.1", 2: "2.0", 1: "Mono" };

export function resolutionLabel(width?: number, height?: number): string | undefined {
  const [w, h] = [width ?? 0, height ?? 0];
  if (w <= 0 && h <= 0) return undefined;
  return RES_BOUNDS.find(([mw, mh]) => w >= mw || h >= mh)?.[2] ?? (h > 0 ? `${h}p` : undefined);
}

export const hdrLabel = (gamma?: string, dolbyVision?: number): string | undefined =>
  dolbyVision != null && dolbyVision > 0 ? "Dolby Vision" : gamma === "pq" ? "HDR10" : gamma === "hlg" ? "HLG" : undefined;

export function audioFormatLabel(codec?: string, profile?: string): string | undefined {
  const p = profile?.toLowerCase() ?? "";
  if (p.includes("atmos")) return "Dolby Atmos";
  if (p.includes("dts:x")) return "DTS:X";
  const c = codec?.toLowerCase() ?? "";
  return c === "dts" ? (p.includes("ma") ? "DTS-HD MA" : p.includes("hd") ? "DTS-HD" : "DTS") : AUDIO_CODECS[c];
}

export function playingFormat(input: PlayingFormatInput): string | undefined {
  const a = input.audio;
  const layout = a?.channels ? (LAYOUT[a.channels] ?? `${a.channels} ch`) : undefined;
  const sound = a && [languageName(a.lang ?? ""), layout].filter(Boolean).join(" ");
  const parts = [resolutionLabel(input.width, input.height), hdrLabel(input.gamma, input.dolbyVision), a && audioFormatLabel(a.codec, a.profile), sound || undefined]
    .filter((p): p is string => !!p);
  return parts.length ? parts.join(" · ") : undefined;
}
