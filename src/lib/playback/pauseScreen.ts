import { episodeCode } from "../format";
import type { Meta, Person } from "../types";

export const PAUSE_SCREEN_AFTER_MS = 3000;
export const PAUSE_SCREEN_EXIT_MS = 160;
export const PAUSE_SCREEN_CAST = 6;

export interface PauseScreenState {
  enabled: boolean; engine: "mpv" | "html" | "youtube" | null;
  playing: boolean; paused: boolean; ended: boolean; buffering: boolean;
  controls: boolean; layer: boolean; nextUp: boolean; notice: boolean;
  casting: boolean; stepping: boolean; details: boolean;
}

export const pauseScreenAllowed = (s: PauseScreenState): boolean =>
  s.enabled && (s.engine === "mpv" || s.engine === "html") && s.playing && s.paused && s.details &&
  !s.ended && !s.buffering && !s.controls && !s.layer && !s.nextUp && !s.notice && !s.casting && !s.stepping;

export interface PauseDetails {
  name: string; logo?: string; logos?: string[];
  episode?: { code: string; title: string };
  facts?: string; overview?: string; cast: Person[];
}

export function pauseDetails(meta: Meta | undefined, videoId: string): PauseDetails | undefined {
  if (!meta?.name) return undefined;
  const video = meta.videos?.find((v) => v.id === videoId);
  const episode = video && video.season != null && video.episode != null ? { code: episodeCode(video.season, video.episode), title: video.title } : undefined;
  const year = video?.released?.slice(0, 4) || meta.releaseInfo?.trim();
  const genres = meta.genres?.filter(Boolean).slice(0, 2).join(", ");
  const facts = [year, meta.certification?.trim(), genres].filter(Boolean).join(" · ") || undefined;
  const overview = (video?.overview || meta.description || "").trim() || undefined;
  const cast = (meta.people ?? []).filter((p) => p.name?.trim()).slice(0, PAUSE_SCREEN_CAST);
  return { name: meta.name, logo: meta.logo, logos: meta.logos, episode, facts, overview, cast };
}
