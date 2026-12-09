import { memo, useCallback, useMemo, useRef } from "react";
import { episodeCode, joinFacts } from "../lib/format";
import { useT } from "../lib/i18n";
import { removeContinueEntries, useUpNextContinueWatching, type ContinueEntry } from "../lib/library";
import type { Progress } from "../lib/types";
import { ContinueEditRow } from "./ContinueEditRow";
import { Play } from "./icons";
import { useContinueCardModel } from "./shared/browseHome";
import { ArtTitle, Card, ProgressBar } from "./title/Card";

export const ContinueRow = memo(function ContinueRow() {
  const entries = useUpNextContinueWatching();
  const items = useMemo(() => entries.map((e) => e.progress), [entries]);
  const byVideo = useMemo(() => new Map(entries.map((e) => [e.progress.videoId, e])), [entries]);
  const byVideoRef = useRef(byVideo);
  byVideoRef.current = byVideo;
  const order = useMemo(() => items.map((p) => p.videoId).join(" "), [items]);

  const remove = useCallback(
    (selected: Progress[]) => removeContinueEntries(selected.map((p) => byVideoRef.current.get(p.videoId) ?? { progress: p })),
    [],
  );
  const renderCard = useCallback((p: Progress) => <ContinueCard entry={byVideoRef.current.get(p.videoId) ?? { progress: p }} />, []);

  if (!entries.length) return null;
  // Edit picks several cards to remove at once (components/ContinueEditRow.tsx).
  return <ContinueEditRow items={items} order={order} remove={remove} card={renderCard} />;
});

const ContinueCard = memo(function ContinueCard({ entry: cw }: { entry: ContinueEntry }) {
  const t = useT();
  const { p, upNext, item, entry, meta, logo, artChain, artFallbacks, intent, open, resume, fraction, remaining, playLabel, menu } = useContinueCardModel(cw, "raw");
  const fallback = useMemo(() => <span className="card-fallback t-headline">{item.name}</span>, [item.name]);
  const actions = useMemo(
    () => (
      <button
        type="button"
        className="card-play"
        aria-label={playLabel}
        onClick={(e) => {
          e.stopPropagation();
          resume();
        }}
      >
        <Play size={20} fill="currentColor" />
      </button>
    ),
    [playLabel, resume],
  );
  const captionTitle = entry
    ? `${t("media.episodeNumber", { episode: entry.number })} · ${p.episodeTitle ?? item.name}`
    : p.season != null
      ? `${episodeCode(p.season, p.episode)} · ${p.episodeTitle ?? p.name}`
      : joinFacts([t("media.movie"), meta.data?.releaseInfo]);
  return (
    <Card
      shape="landscape"
      frameClass="card-frame-resume"
      art={artChain[0]}
      artFallbacks={artFallbacks}
      fallback={fallback}
      title={captionTitle}
      keepCaption
      onClick={open}
      actions={actions}
      {...intent}
      {...menu}
    >
      <ArtTitle name={item.name} logo={entry ? undefined : logo} pending={!entry && meta.isLoading} />
      <div className="card-resume">
        {upNext ? <span className="card-resume-upnext">{t("browse.continue.upNext")}</span> : <><ProgressBar fraction={fraction} />{remaining && <span className="card-resume-left tabular">{remaining}</span>}</>}
      </div>
    </Card>
  );
});
