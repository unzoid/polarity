import { upNext } from "../library/episodes";
import { useEpisodeOrders } from "../library/episodeOrderChoice";
import { episodeCode, formatTime } from "../format";
import { useProgress } from "../net/queries";
import type { Meta, MetaPreview } from "../types";
import { watchedFraction } from "../library/watched";

export function usePlayTarget(item: MetaPreview, meta?: Meta) {
  const { data: progress } = useProgress(item.id);
  const isSeries = item.type === "series";
  const { view } = useEpisodeOrders(isSeries ? meta : undefined);
  const next = meta && isSeries ? upNext(meta, progress ?? [], view) : undefined;
  const movie = !isSeries ? progress?.find((p) => p.videoId === item.id) : undefined;
  const videoId = isSeries ? next?.video?.id : item.id;
  const resumeAt = isSeries
    ? next?.resumeAt
    : movie && movie.position > 30 && movie.position / movie.duration < watchedFraction()
      ? movie.position
      : undefined;

  let label = "Play";
  if (!isSeries) {
    if (resumeAt) label = `Resume · ${formatTime(resumeAt)}`;
  } else if (next?.video) {
    const code = episodeCode(next.video.season, next.video.episode);
    label = next.kind === "resume" ? `Resume ${code}` : next.kind === "next" || next.video.season !== 1 || next.video.episode !== 1 ? `Play ${code}` : "Play First Episode";
  }

  return { next, videoId, resumeAt, label };
}
