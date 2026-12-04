import { useMemo } from "react";
import { episodeCode, joinFacts } from "../lib/format";
import { removeContinueEntries, useUpNextContinueWatching, type ContinueEntry } from "../lib/library";
import { ContinueEditRow } from "./ContinueEditRow";
import { Play } from "./icons";
import { useContinueCardModel } from "./shared/browseHome";
import { ArtTitle, Card, ProgressBar } from "./title/Card";

export function ContinueRow() {
  const entries = useUpNextContinueWatching();
  const items = useMemo(() => entries.map((e) => e.progress), [entries]);
  const byVideo = useMemo(() => new Map(entries.map((e) => [e.progress.videoId, e])), [entries]);
  const order = useMemo(() => items.map((p) => p.videoId).join(" "), [items]);
  if (!entries.length) return null;
  return (
    <ContinueEditRow
      items={items}
      order={order}
      remove={(selected) => removeContinueEntries(selected.map((p) => byVideo.get(p.videoId) ?? { progress: p }))}
      card={(p) => <ContinueCard entry={byVideo.get(p.videoId) ?? { progress: p }} />}
    />
  );
}

function ContinueCard({ entry: cw }: { entry: ContinueEntry }) {
  const { p, upNext, item, entry, meta, logo, artChain, open, resume, fraction, remaining, playLabel, menu } = useContinueCardModel(cw, "raw");
  const captionTitle = entry
    ? `Episode ${entry.number} · ${p.episodeTitle ?? item.name}`
    : p.season != null
      ? `${episodeCode(p.season, p.episode)} · ${p.episodeTitle ?? p.name}`
      : joinFacts(["Movie", meta.data?.releaseInfo]);
  return (
    <Card
      shape="landscape"
      frameClass="card-frame-resume"
      art={artChain[0]}
      artFallbacks={artChain.slice(1)}
      fallback={<span className="card-fallback t-headline">{item.name}</span>}
      title={captionTitle}
      keepCaption
      onClick={open}
      actions={
        <button type="button" className="card-play" aria-label={playLabel} onClick={(e) => { e.stopPropagation(); resume(); }}>
          <Play size={20} fill="currentColor" />
        </button>
      }
      {...menu}
    >
      <ArtTitle name={item.name} logo={entry ? undefined : logo} pending={!entry && meta.isLoading} />
      <div className="card-resume">
        {upNext ? <span className="card-resume-upnext">Up Next</span> : <><ProgressBar fraction={fraction} />{remaining && <span className="card-resume-left tabular">{remaining}</span>}</>}
      </div>
    </Card>
  );
}
