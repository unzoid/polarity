import { episodeCode } from "../format";
import { t } from "../i18n";
import { parseVideoId } from "../library/identity";
import { isFileId } from "../localFiles";
import { isLinkId } from "../party/links";
import type { ContentType, Progress, RankedStream, Stream } from "../types";

type SavedRef = Pick<Progress, "metaId" | "videoId" | "stream"> | null | undefined;
type WantRef = { metaId: string; videoId: string };

export const sourceKey = (st: Stream): string =>
  st.url ?? (st.infoHash ? `${st.infoHash.toLowerCase()}#${st.fileIdx ?? 0}` : st.ytId ?? st.externalUrl) ?? "";

const savedKey = (saved: SavedRef, want: WantRef) =>
  saved?.stream && saved.metaId === want.metaId && saved.videoId === want.videoId ? sourceKey(saved.stream) || undefined : undefined;

export function savedSource(
  saved: SavedRef,
  want: WantRef,
  answer: readonly RankedStream[],
  excluded?: ReadonlyMap<RankedStream, unknown> | ReadonlySet<RankedStream>,
): RankedStream | undefined {
  const key = savedKey(saved, want);
  const found = key ? answer.find((r) => sourceKey(r.stream) === key) : undefined;
  return found && !found.otherEpisode && !excluded?.has(found) ? found : undefined;
}

export function savedDownload(saved: SavedRef, want: WantRef, downloaded: Stream | undefined): Stream | undefined {
  const key = savedKey(saved, want);
  return key && downloaded && sourceKey(downloaded) === key ? downloaded : undefined;
}

export type LastUsed =
  | { key: string; kind: "exact" }
  | { key: string; kind: "series"; via: "infoHash" | "bingeGroup"; from: Progress };

const bingeGroupOf = (st: Stream | undefined): string => {
  const raw = st?.behaviorHints?.bingeGroup;
  return typeof raw === "string" ? raw.trim() : "";
};

const infoHashOf = (st: Stream | undefined): string => st?.infoHash?.trim().toLowerCase() ?? "";

/**
 * Resolves the single "Last used" source in `view` (already filtered + sorted, in display order)
 * from synced `progress` entries:
 * 1. Exact video match (`videoId === want.videoId`) by `sourceKey`.
 * 2. Series match (`type === "series"`, non-link/file): most recent other episode by `updatedAt`
 *    whose `infoHash` (same season-pack torrent) or `behaviorHints.bingeGroup` matches an eligible row.
 */
export function lastUsedSource(
  progress: readonly Progress[] | undefined,
  want: { type: ContentType; metaId: string; videoId: string },
  view: readonly RankedStream[],
  isEligible: (r: RankedStream) => boolean,
): LastUsed | undefined {
  if (!progress?.length || !view.length) return undefined;

  const exactEntry = progress.find((p) => p.metaId === want.metaId && p.videoId === want.videoId && p.stream);
  if (exactEntry?.stream) {
    const key = sourceKey(exactEntry.stream);
    if (key && view.some((r) => isEligible(r) && sourceKey(r.stream) === key)) {
      return { key, kind: "exact" };
    }
  }

  if (want.type !== "series" || isLinkId(want.metaId) || isFileId(want.metaId)) return undefined;

  let latest: Progress | undefined;
  for (const p of progress) {
    if (p.metaId !== want.metaId || p.videoId === want.videoId || !p.stream) continue;
    if (!latest || (p.updatedAt ?? 0) > (latest.updatedAt ?? 0)) latest = p;
  }
  if (!latest?.stream) return undefined;

  const prevHash = infoHashOf(latest.stream);
  const prevBinge = bingeGroupOf(latest.stream);
  if (!prevHash && !prevBinge) return undefined;

  if (prevHash) {
    for (const r of view) {
      if (!isEligible(r)) continue;
      if (infoHashOf(r.stream) === prevHash) {
        const key = sourceKey(r.stream);
        if (key) return { key, kind: "series", via: "infoHash", from: latest };
      }
    }
  }

  if (prevBinge) {
    for (const r of view) {
      if (!isEligible(r)) continue;
      if (bingeGroupOf(r.stream) === prevBinge) {
        const key = sourceKey(r.stream);
        if (key) return { key, kind: "series", via: "bingeGroup", from: latest };
      }
    }
  }

  return undefined;
}

export function lastUsedEpisodeLabel(from: Progress, currentVideoId?: string): string {
  const parsedFrom = parseVideoId(from.videoId);
  const season = from.season ?? parsedFrom?.season;
  const episode = from.episode ?? parsedFrom?.episode;
  if (episode == null) return "";
  const curSeason = currentVideoId ? parseVideoId(currentVideoId)?.season : undefined;
  if (season == null || (curSeason != null && curSeason === season)) {
    return t("detail.ratings.epShort", { episode });
  }
  return episodeCode(season, episode);
}

export function lastUsedLabel(lastUsed: LastUsed, currentVideoId?: string): string {
  if (lastUsed.kind === "exact") return t("player.sources.lastUsed");
  const ep = lastUsedEpisodeLabel(lastUsed.from, currentVideoId);
  return ep ? t("player.sources.usedOn", { episode: ep }) : t("player.sources.lastUsed");
}

export function lastUsedInfoValue(lastUsed: LastUsed, currentVideoId?: string): string {
  if (lastUsed.kind === "exact") return t("player.sources.infoLastUsed");
  const parsedFrom = parseVideoId(lastUsed.from.videoId);
  const season = lastUsed.from.season ?? parsedFrom?.season;
  const episode = lastUsed.from.episode ?? parsedFrom?.episode;
  const fullCode =
    season != null && episode != null
      ? episodeCode(season, episode)
      : episode != null
        ? t("detail.ratings.epShort", { episode })
        : lastUsedEpisodeLabel(lastUsed.from, currentVideoId);
  if (!fullCode) return t("player.sources.infoLastUsed");
  return lastUsed.via === "infoHash"
    ? t("player.sources.infoSameRelease", { episode: fullCode })
    : t("player.sources.infoSameGroup", { episode: fullCode });
}
