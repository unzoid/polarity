import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { api } from "../api";
import { isKitsuId } from "../anime/kitsu";
import { useIsAnime, useSettings } from "../net/queries";
import { keys } from "../net/queryKeys";
import type { ContentType, Settings } from "../types";
import { langMatches, ORIGINAL_LANGUAGE, SAME_AS_OTHERS } from "./languages";

const ANIME_ORIGINAL = "ja";

export interface TitleLanguages { audio: string; subtitle: string }

function own(value: string | undefined, others: string, original: string | undefined) {
  const v = value === undefined || value === SAME_AS_OTHERS ? others : value;
  return v === ORIGINAL_LANGUAGE ? original || ANIME_ORIGINAL : v;
}

export function titleLanguages(settings: Settings | undefined, anime: boolean, original?: string): TitleLanguages {
  const audio = settings?.audioLanguage ?? "";
  const subtitle = settings?.subtitleLanguage ?? "";
  return anime
    ? { audio: own(settings?.animeAudioLanguage, audio, original), subtitle: own(settings?.animeSubtitleLanguage, subtitle, original) }
    : { audio: audio === ORIGINAL_LANGUAGE ? (original ?? "") : audio, subtitle };
}

export function settingsForTitle(settings: Settings | undefined, anime: boolean, original?: string): Settings | undefined {
  if (!settings || (!anime && settings.audioLanguage !== ORIGINAL_LANGUAGE)) return settings;
  const { audio, subtitle } = titleLanguages(settings, anime, original);
  return { ...settings, audioLanguage: audio, subtitleLanguage: subtitle };
}

export function rememberLanguage(
  settings: Settings | undefined,
  anime: boolean,
  original: string | undefined,
  patch: { audioLanguage?: string; subtitleLanguage?: string },
): Partial<Settings> {
  const isOriginal = (lang: string, others: string | undefined, fallback?: string) =>
    others === ORIGINAL_LANGUAGE && !!lang && !!(original || fallback) && langMatches(lang, (original || fallback)!);
  if (!anime) {
    const { audioLanguage, ...rest } = patch;
    return audioLanguage !== undefined && isOriginal(audioLanguage, settings?.audioLanguage) ? rest : patch;
  }
  const out: Partial<Settings> = {};
  const pairs = [
    ["audioLanguage", "animeAudioLanguage"],
    ["subtitleLanguage", "animeSubtitleLanguage"],
  ] as const;
  for (const [others, ownKey] of pairs) {
    const lang = patch[others];
    if (lang === undefined) continue;
    const value = settings?.[ownKey];
    if (value === undefined || value === SAME_AS_OTHERS) {
      if (!isOriginal(lang, settings?.[others], ANIME_ORIGINAL)) out[others] = lang;
    } else if (!(value === ORIGINAL_LANGUAGE && lang && langMatches(lang, original || ANIME_ORIGINAL))) {
      out[ownKey] = lang;
    }
  }
  return out;
}

export function titleIdOf(videoId: string) {
  const parts = videoId.split(":");
  return isKitsuId(videoId) ? parts.slice(0, 2).join(":") : parts[0];
}

export function useTitleSettings(type: ContentType, videoId: string | undefined) {
  const { data: settings } = useSettings();
  const anime = useIsAnime(videoId);
  const titleId = videoId ? titleIdOf(videoId) : "";
  const { data: meta } = useQuery({
    queryKey: keys.meta(type, titleId),
    queryFn: () => api.meta(type, titleId),
    enabled: false,
    staleTime: 60 * 60_000,
  });
  const original = meta?.details?.originalLanguage;
  return { settings: useMemo(() => settingsForTitle(settings, anime, original), [settings, anime, original]), anime, original };
}
