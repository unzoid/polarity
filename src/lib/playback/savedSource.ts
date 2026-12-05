import type { Progress, RankedStream, Stream } from "../types";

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
