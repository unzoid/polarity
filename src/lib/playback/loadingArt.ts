import type { MetaPreview } from "../types";

export interface LoadingArt { logo?: string; logos?: string[]; background?: string; pending: boolean }
type ArtFields = Pick<MetaPreview, "logo" | "logos" | "background">;

export function loadingArt(meta: ArtFields | undefined, metaPending: boolean, page: ArtFields | null | undefined, anime: boolean): LoadingArt {
  if (anime && page === undefined) return { pending: true };
  const src = anime && page ? page : meta;
  return { logo: src?.logo, logos: src?.logos, background: src?.background, pending: anime && page ? false : metaPending };
}
