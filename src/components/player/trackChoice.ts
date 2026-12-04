import { langMatches } from "../../lib/playback";
import type { MpvTrack } from "./mpvMedia";

export const OFF = "off";
export interface AddonSubtitle { key: string; lang: string; url: string; }

export function playingTrack(tracks: MpvTrack[], type: "audio" | "sub", id: number | string | null) {
  return tracks.some((t) => typeof t.selected === "boolean")
    ? tracks.find((t) => t.type === type && t.selected && !t["main-selection"])
    : tracks.find((t) => t.type === type && t.id === id);
}

export const secondaryTrack = (tracks: MpvTrack[]) => tracks.find((t) => t.type === "sub" && t.selected && t["main-selection"] === 1);
export const isAddonTrack = (t: MpvTrack) => !!t.external && /^https?:\/\//i.test(t["external-filename"] ?? "");

export function subtitleMenuId(sub: MpvTrack | undefined, addon: readonly AddonSubtitle[]): string | undefined {
  if (!sub) return OFF;
  if (!isAddonTrack(sub)) return `emb:${sub.id}`;
  return (addon.find((x) => x.url === sub["external-filename"]) ?? addon.find((x) => langMatches(sub.lang, x.lang)))?.key;
}

export function mpvSelection(
  tracks: MpvTrack[],
  aid: number | string | null,
  sid: number | string | null,
  addon: readonly AddonSubtitle[],
): { audioId?: string; subId?: string; secondId?: string } {
  const audio = playingTrack(tracks, "audio", aid);
  return {
    audioId: audio ? String(audio.id) : undefined,
    subId: subtitleMenuId(playingTrack(tracks, "sub", sid), addon),
    secondId: subtitleMenuId(secondaryTrack(tracks), addon),
  };
}
