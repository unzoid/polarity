import { useEffect, useRef, useState } from "react";
import { SourcePicker, useSourcePicker } from "../components/title/SourcePicker";
import { episodeCode } from "../lib/format";
import { watchedFraction } from "../lib/library";
import { useMeta, useProgress } from "../lib/net";
import { isResumable, usePlayTarget } from "../lib/playback";
import { useNavigation } from "../lib/router";
import type { MetaPreview } from "../lib/types";

/**
 * Plays `item` (its next episode, or where it was left) once what to play is known, with the sources sheet when one
 * has to be picked; mounted by a Play that was pressed, so a list of titles doesn't look every one of them up first.
 * `onDone` once it's started and no sheet is up.
 */
export function PlayNow({ item, onDone }: { item: MetaPreview; onDone: () => void }) {
  const isSeries = item.type === "series";
  const { data: meta, isPending: metaPending, isError: metaError } = useMeta(item.type, item.id);
  const { data: progress, isPending: progressPending } = useProgress(item.id);
  const picker = useSourcePicker();
  const { navigate } = useNavigation();
  const { next, videoId } = usePlayTarget(item, meta);
  const startedRef = useRef(false);
  const [started, setStarted] = useState(false);

  useEffect(() => {
    if (startedRef.current) return;
    if (isSeries && (metaError || (!metaPending && !videoId))) {
      startedRef.current = true;
      navigate({ name: "detail", type: item.type, id: item.id, preview: item });
      onDone();
      return;
    }
    if (progressPending || (isSeries && metaPending) || !videoId) return;
    startedRef.current = true;
    setStarted(true);
    const watched = progress?.find((p) => p.videoId === videoId);
    picker.play({
      type: item.type,
      metaId: item.id,
      videoId,
      resumable: isResumable(watched, watchedFraction()),
      subtitle: isSeries && next?.video ? episodeCode(next.video.season, next.video.episode) : item.name,
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isSeries, metaError, metaPending, progressPending, videoId]);

  useEffect(() => {
    if (!started || picker.open) return;
    const t = window.setTimeout(onDone, 600);
    return () => window.clearTimeout(t);
  }, [started, picker.open, onDone]);

  return (
    <>
      <span className="ph-play-pending" hidden aria-hidden />
      <SourcePicker picker={picker} />
    </>
  );
}
