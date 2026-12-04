import { useQuery } from "@tanstack/react-query";
import { call } from "../platform/bridge";
import type { Meta } from "../types";
import { keys } from "../net/queryKeys";

export interface FileTrailer { name: string; url: string; quality: string }

export interface TrailerRequest {
  name: string; imdbId?: string; ytId?: string; ytFirst?: boolean; ytFrom?: string;
}

const SIX_HOURS = 6 * 60 * 60_000;

export function useFileTrailer(imdbId: string | undefined, enabled = true) {
  return useQuery({
    queryKey: keys.trailer(imdbId),
    queryFn: () => call<FileTrailer | null>("trailer", { imdbId }).catch(() => null),
    enabled: enabled && !!imdbId?.startsWith("tt"),
    staleTime: SIX_HOURS,
    gcTime: SIX_HOURS,
    retry: false,
  });
}

export const trailerSourceLabel = (open: Pick<TrailerRequest, "ytFrom">, playing: "file" | "youtube"): string =>
  playing === "file" ? "IMDb" : open.ytFrom ? `${open.ytFrom} · YouTube` : "YouTube";

export const trailerFor = (name: string, imdbId: string | undefined, meta?: Pick<Meta, "trailerYtId" | "trailerSource">): TrailerRequest => ({
  name,
  imdbId: imdbId?.startsWith("tt") ? imdbId : undefined,
  ytId: meta?.trailerYtId,
  ytFirst: meta?.trailerSource === "tmdb" && !!meta.trailerYtId,
  ytFrom: meta?.trailerYtId ? (meta.trailerSource === "tmdb" ? "TMDB" : "Add-on") : undefined,
});
