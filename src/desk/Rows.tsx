import { memo, useRef, useState, type ReactNode } from "react";
import { cardMenu } from "../components/CardMenu";
import { Img } from "../components/Img";
import { useIntent } from "../components/PosterCard";
import { DeskLandscapeCardView, SurfacePoster, SurfacePosterSkeletons, SurfaceRowHeader, useContinueCardModel, useScrollEdges } from "../components/shared/browseHome";
import { ArtTitle } from "../components/title/Card";
import { Tip } from "../components/ui/Tooltip";
import { useEntryShown } from "../lib/anime";
import { useUpNextContinueWatching, type ContinueEntry } from "../lib/library";
import { useNavigation } from "../lib/router";
import type { MetaPreview, Progress } from "../lib/types";
import { cardArtUrl } from "../lib/ui";
import { IconChevronRight, IconPlay } from "../phone/icons";

export const Poster = memo(function Poster({ item, entry, progress }: { item: MetaPreview; entry?: Progress; progress?: number }) {
  return <SurfacePoster prefix="dk" item={item} entry={entry} progress={progress} />;
});

export function ProgressLine({ fraction }: { fraction: number }) {
  return <span className="dk-progress" aria-hidden><i style={{ width: `${Math.round(Math.min(1, Math.max(0, fraction)) * 100)}%` }} /></span>;
}

export const LandscapeCard = memo(function LandscapeCard({ item: stored, entry, kicker }: { item: MetaPreview; entry?: Progress; kicker?: string }) {
  const { item, opens } = useEntryShown(stored, entry?.videoId);
  const { navigate } = useNavigation();
  const intent = useIntent(opens === item.id ? item : { ...item, id: opens });
  const bg = cardArtUrl(item.background, "landscape");
  const poster = cardArtUrl(item.poster, "poster");
  const sub = kicker ?? [item.releaseInfo?.match(/\d{4}/)?.[0], item.genres?.[0]].filter(Boolean).join(" · ");
  return (
    <DeskLandscapeCardView
      name={item.name}
      bg={bg ?? poster}
      fallbacks={bg && poster ? [poster] : undefined}
      logo={item.logo}
      logos={item.logos}
      sub={sub}
      handlers={{ onClick: () => navigate({ name: "detail", type: item.type, id: opens, preview: opens === item.id ? item : undefined }), ...intent, ...cardMenu(stored, entry) }}
    />
  );
});

export function LandscapeSkeletons({ count = 5 }: { count?: number }) {
  return <>{Array.from({ length: count }, (_, i) => <span key={i} className="dk-lc dk-skeleton" aria-hidden />)}</>;
}

export function PosterSkeletons({ count = 8 }: { count?: number }) {
  return <SurfacePosterSkeletons prefix="dk" count={count} />;
}

export const Row = memo(function Row({ title, items, shape = "poster", className, onMore, count, action, children }: {
  title: ReactNode; items?: readonly MetaPreview[]; shape?: "poster" | "landscape"; className?: string; onMore?: () => void; count?: number; action?: ReactNode; children?: ReactNode;
}) {
  if (items && !items.length && !children) return null;
  const wide = shape === "landscape";
  return (
    <section className={[wide ? "dk-row dk-row-wide" : "dk-row", className].filter(Boolean).join(" ")}>
      <SurfaceRowHeader prefix="dk" title={title} count={count} onMore={onMore} action={action} />
      <Strip className={wide ? "dk-strip dk-strip-wide" : "dk-strip"} itemCount={items?.length}>
        {children ?? (items
          ? items.map((item) => (wide ? <LandscapeCard key={`${item.type}:${item.id}`} item={item} /> : <Poster key={`${item.type}:${item.id}`} item={item} />))
          : wide ? <LandscapeSkeletons /> : <PosterSkeletons />)}
      </Strip>
    </section>
  );
});

export function Strip({ children, className = "dk-strip", itemCount }: { children: ReactNode; className?: string; itemCount?: number }) {
  const el = useRef<HTMLDivElement>(null);
  const { edges, onScroll } = useScrollEdges(el, 2, true, itemCount);
  const page = (dir: 1 | -1) => el.current?.scrollBy({ left: dir * (el.current.clientWidth - 120), behavior: "smooth" });
  return (
    <div className="dk-strip-wrap">
      <div ref={el} className={className} onScroll={onScroll}>{children}</div>
      {!edges.start && (
        <button type="button" className="dk-pager dk-pager-back" aria-label="Scroll back" tabIndex={-1} onClick={(e) => { e.stopPropagation(); page(-1); }}>
          <IconChevronRight size={22} stroke={2.4} />
        </button>
      )}
      {!edges.end && (
        <button type="button" className="dk-pager" aria-label="Scroll on" tabIndex={-1} onClick={(e) => { e.stopPropagation(); page(1); }}>
          <IconChevronRight size={22} stroke={2.4} />
        </button>
      )}
    </div>
  );
}

export const ContinueRow = memo(function ContinueRow() {
  const entries = useUpNextContinueWatching();
  if (!entries.length) return null;
  return (
    <section className="dk-row dk-row-cw">
      <h2 className="dk-row-title"><span className="dk-row-name">Continue Watching</span></h2>
      <Strip className="dk-strip dk-strip-cw">{entries.map((e) => <ContinueCard key={e.progress.videoId} entry={e} />)}</Strip>
    </section>
  );
});

const ContinueCard = memo(function ContinueCard({ entry: cw }: { entry: ContinueEntry }) {
  const { p, upNext, item, entry, meta, logo, artChain, open, resume, fraction, remaining, playLabel, menu } = useContinueCardModel(cw, "landscape");
  const [failed, setFailed] = useState(false);
  const left = (remaining ?? "").replace(/\s+left$/i, "");
  const epLabel = entry ? `Episode ${entry.number}` : p.season != null && p.episode != null ? `S${p.season}, E${p.episode}` : undefined;
  const footText = upNext ? (epLabel ? `Up Next · ${epLabel}` : "Up Next") : [epLabel, left].filter(Boolean).join(" · ");
  return (
    <div className="dk-cw scheme-dark" data-origin="12" {...menu}>
      <button type="button" className="dk-cw-art" aria-label={`About ${item.name}`} onClick={open}>
        {!failed && artChain.length > 0 ? (
          <Img className="dk-cw-img" src={artChain[0]} fallbacks={artChain.slice(1)} alt="" loading="lazy" decoding="async" draggable={false} onFail={() => setFailed(true)} />
        ) : (
          <span className="dk-cw-fallback">{item.name}</span>
        )}
        <div className="dk-cw-shade" aria-hidden />
        <div className="dk-cw-brand" aria-hidden><ArtTitle name={item.name} logo={entry ? undefined : logo} pending={!entry && meta.isLoading} /></div>
        <div className="dk-cw-foot" aria-hidden>
          {!upNext && p.duration > 0 && <span className="dk-cw-track"><i style={{ width: `${Math.round(fraction * 100)}%` }} /></span>}
          {footText && <span className="dk-cw-label tabular">{footText}</span>}
        </div>
      </button>
      <span className="dk-cw-play">
        <Tip content={upNext ? "Play next episode" : "Resume"} side="top">
          <button type="button" className="dk-cw-play-btn" aria-label={playLabel} onClick={resume}><IconPlay size={22} /></button>
        </Tip>
      </span>
      <div className="dk-cw-tools">
        <Tip content="More" side="top">
          <button
            type="button"
            className="dk-cw-tool"
            aria-label={`More for ${item.name}`}
            onClick={(e) => {
              e.stopPropagation();
              const r = e.currentTarget.getBoundingClientRect();
              e.currentTarget.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left, clientY: r.bottom + 4 }));
            }}
          >
            <svg width="16" height="16" viewBox="0 0 24 24" aria-hidden>
              <circle cx="5" cy="12" r="2" fill="currentColor" /><circle cx="12" cy="12" r="2" fill="currentColor" /><circle cx="19" cy="12" r="2" fill="currentColor" />
            </svg>
          </button>
        </Tip>
      </div>
    </div>
  );
});
