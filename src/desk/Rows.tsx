import { useQuery } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { cardMenu } from "../components/CardMenu";
import { Img } from "../components/Img";
import { useIntent } from "../components/PosterCard";
import { DeskLandscapeCardView, SurfacePoster, SurfacePosterSkeletons, SurfaceRowHeader } from "../components/shared/browseHome";
import { ArtTitle } from "../components/title/Card";
import { Tip } from "../components/ui/Tooltip";
import { prefetchTitlePage, useEntryShown } from "../lib/anime";
import { api } from "../lib/api";
import { genreLabel, progressItem } from "../lib/catalog";
import { formatRemaining } from "../lib/format";
import { useT } from "../lib/i18n";
import { dismissUpNext, removeFromContinueWatching, useUpNextContinueWatching, type ContinueEntry } from "../lib/library";
import {
  CONTINUE_SORT_THRESHOLD,
  orderContinueItems,
  rememberDismissedContinue,
  setContinueSort,
  useContinuePrefs,
  type ContinueSort,
} from "../lib/library/continuePrefs";
import { keys } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { MetaPreview, Progress } from "../lib/types";
import { cardArtUrl, useNearViewport } from "../lib/ui";
import { IconChevronRight, IconPlay } from "../phone/icons";
import { ContinueUndoToast } from "./ContinueUndoToast";
import "./continueControls.css";

export const Poster = memo(function Poster({ item, entry, progress, eager }: { item: MetaPreview; entry?: Progress; progress?: number; eager?: boolean }) {
  return <SurfacePoster prefix="dk" item={item} entry={entry} progress={progress} eager={eager} />;
});

export function ProgressLine({ fraction }: { fraction: number }) {
  const clamped = Math.min(1, Math.max(0, fraction));
  return (
    <span className="dk-progress" aria-hidden>
      <i style={{ transform: `scaleX(${clamped.toFixed(4)})` }} />
    </span>
  );
}

export const LandscapeCard = memo(function LandscapeCard({ item: stored, entry, kicker }: { item: MetaPreview; entry?: Progress; kicker?: string }) {
  const t = useT();
  const { item, opens } = useEntryShown(stored, entry?.videoId);
  const { navigate } = useNavigation();
  const intent = useIntent(opens === item.id ? item : { ...item, id: opens });
  const bg = cardArtUrl(item.background, "landscape");
  const poster = cardArtUrl(item.poster, "poster");
  const sub = kicker ?? [item.releaseInfo?.match(/\d{4}/)?.[0], item.genres?.[0] ? genreLabel(item.genres[0], t) : undefined].filter(Boolean).join(" · ");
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

const stripListeners = new WeakMap<Element, () => void>();
let sharedStripRo: ResizeObserver | null = null;
function observeStrip(el: Element, cb: () => void) {
  if (typeof ResizeObserver === "undefined") return () => {};
  if (!sharedStripRo) {
    sharedStripRo = new ResizeObserver((entries) => {
      for (const entry of entries) stripListeners.get(entry.target)?.();
    });
  }
  stripListeners.set(el, cb);
  sharedStripRo.observe(el);
  return () => {
    stripListeners.delete(el);
    sharedStripRo?.unobserve(el);
  };
}

/** The sideways strip, with its paging arrows shown only where there's more to go. */
export function Strip({ children, className = "dk-strip", itemCount }: { children: ReactNode; className?: string; itemCount?: number }) {
  const t = useT();
  const el = useRef<HTMLDivElement>(null);
  const [ends, setEnds] = useState({ start: true, end: true });
  const raf = useRef(0);
  const measure = useCallback(() => {
    const s = el.current;
    if (!s) return;
    const start = s.scrollLeft <= 2;
    const end = s.scrollLeft + s.clientWidth >= s.scrollWidth - 2;
    setEnds((e) => (e.start === start && e.end === end ? e : { start, end }));
  }, []);
  const scheduleMeasure = useCallback(() => {
    if (raf.current) return;
    raf.current = requestAnimationFrame(() => {
      raf.current = 0;
      measure();
    });
  }, [measure]);
  useEffect(() => {
    const s = el.current;
    if (!s) return;
    const stop = observeStrip(s, scheduleMeasure);
    return () => {
      cancelAnimationFrame(raf.current);
      stop();
    };
  }, [scheduleMeasure]);
  useEffect(() => {
    scheduleMeasure();
  }, [scheduleMeasure, itemCount]);
  const page = (dir: 1 | -1) => {
    const s = el.current;
    if (!s) return;
    s.scrollBy({ left: dir * (s.clientWidth - 120), behavior: "smooth" });
  };
  return (
    <div className="dk-strip-wrap">
      <div ref={el} className={className} onScroll={scheduleMeasure}>
        {children}
      </div>
      {!ends.start && (
        <button type="button" className="dk-pager dk-pager-back" aria-label={t("browse.scrollBack")} tabIndex={-1} onClick={(e) => { e.stopPropagation(); page(-1); }}>
          <IconChevronRight size={22} stroke={2.4} />
        </button>
      )}
      {!ends.end && (
        <button type="button" className="dk-pager" aria-label={t("browse.scrollOn")} tabIndex={-1} onClick={(e) => { e.stopPropagation(); page(1); }}>
          <IconChevronRight size={22} stroke={2.4} />
        </button>
      )}
    </div>
  );
}

function PinBadgeGlyph() {
  return (
    <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden>
      <path d="M16 4a1 1 0 0 1 1 1 1 1 0 0 1-.29.71L15 7.41v3.35l1.82.91A1.5 1.5 0 0 1 17.65 13v1a1 1 0 0 1-1 1H13v5.5a1 1 0 1 1-2 0V15H7.35a1 1 0 0 1-1-1v-1a1.5 1.5 0 0 1 .83-1.34L9 10.76V7.41L7.29 5.71A1 1 0 0 1 8 4h8Z" />
    </svg>
  );
}

export const ContinueRow = memo(function ContinueRow() {
  const t = useT();
  const entries = useUpNextContinueWatching();
  const prefs = useContinuePrefs();
  const sortOptions = useMemo<{ id: ContinueSort; label: string }[]>(
    () => [
      { id: "recent", label: t("browse.continue.sortRecent") },
      { id: "almost-done", label: t("browse.continue.sortAlmostDone") },
      { id: "alpha", label: t("browse.continue.sortAlpha") },
    ],
    [t],
  );
  const ordered = useMemo(
    () => orderContinueItems(entries, prefs.pinnedIds, prefs.sort),
    [entries, prefs.pinnedIds, prefs.sort],
  );
  const pinnedSet = useMemo(() => new Set(prefs.pinnedIds), [prefs.pinnedIds]);
  if (!ordered.length) return <ContinueUndoToast />;
  return (
    <>
      <ContinueUndoToast />
      <section className="dk-row dk-row-cw">
        <div className="dk-cw-head">
          <h2 className="dk-row-title"><span className="dk-row-name">{t("browse.continueWatching")}</span></h2>
          {entries.length >= CONTINUE_SORT_THRESHOLD && (
            <div className="dk-cw-sort" role="group" aria-label={t("browse.continue.sortLabel")}>
              {sortOptions.map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  className="dk-cw-sort-btn"
                  aria-pressed={prefs.sort === opt.id}
                  onClick={() => setContinueSort(opt.id)}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          )}
        </div>
        <Strip className="dk-strip dk-strip-cw" itemCount={ordered.length}>
          {ordered.map((e) => (
            <ContinueCard key={e.progress.videoId} entry={e} pinned={pinnedSet.has(e.progress.metaId)} />
          ))}
        </Strip>
      </section>
    </>
  );
});

const ContinueCard = memo(function ContinueCard({ entry: cw, pinned }: { entry: ContinueEntry; pinned: boolean }) {
  const t = useT();
  const { progress: p, upNext } = cw;
  const { navigate } = useNavigation();
  const [cardRef, near] = useNearViewport<HTMLDivElement>();
  const stored = useMemo(() => progressItem(p), [p]);
  const { item, entry, opens } = useEntryShown(stored, p.videoId);
  useEffect(() => {
    if (near) prefetchTitlePage(p.type, opens);
  }, [near, p.type, opens]);
  const meta = useQuery({ queryKey: keys.meta(p.type, p.metaId), queryFn: () => api.meta(p.type, p.metaId), staleTime: 60 * 60_000, enabled: near });
  const logo = meta.data?.logo;
  const artChain = useMemo(
    () =>
      [p.background, meta.data?.background, item.background, p.poster, meta.data?.poster]
        .filter((u, i, a): u is string => !!u && a.indexOf(u) === i)
        .map((u) => cardArtUrl(u, "landscape") ?? u),
    [p.background, meta.data?.background, item.background, p.poster, meta.data?.poster],
  );
  const open = () => navigate({ name: "detail", type: p.type, id: opens, preview: opens === item.id ? item : undefined });
  const resume = () => navigate({ name: "player", type: p.type, metaId: p.metaId, videoId: p.videoId });
  const fraction = p.duration ? Math.min(1, Math.max(0, p.position / p.duration)) : 0;
  const remaining = formatRemaining(p.position, p.duration);
  const playLabel = upNext ? t("browse.continue.playNextEpisodeOf", { title: item.name }) : t("browse.continue.resumeTitle", { title: item.name });
  const onRemoveContinue = useCallback(() => {
    if (upNext) {
      dismissUpNext([cw]);
      return;
    }
    rememberDismissedContinue(p);
    void removeFromContinueWatching([p]);
  }, [upNext, cw, p]);
  const menu = cardMenu(stored, p, { onRemoveContinue });
  const [failed, setFailed] = useState(false);
  const left = (remaining ?? "").replace(/\s+left$/i, "");
  const epLabel = entry ? t("media.episodeNumber", { episode: entry.number }) : p.season != null && p.episode != null ? t("media.seasonEpisode", { season: p.season, episode: p.episode }) : undefined;
  const footText = upNext ? (epLabel ? t("browse.continue.upNextEpisode", { episode: epLabel }) : t("browse.continue.upNext")) : [epLabel, left].filter(Boolean).join(" · ");
  return (
    <div ref={cardRef} className="dk-cw scheme-dark" data-origin="12" data-pinned={pinned || undefined} {...menu}>
      <button type="button" className="dk-cw-art" aria-label={t("browse.continue.aboutTitle", { title: item.name })} onClick={open}>
        {!failed && artChain.length > 0 ? (
          <Img className="dk-cw-img" src={artChain[0]} fallbacks={artChain.slice(1)} alt="" loading="lazy" decoding="async" draggable={false} onFail={() => setFailed(true)} />
        ) : (
          <span className="dk-cw-fallback">{item.name}</span>
        )}
        <div className="dk-cw-shade" aria-hidden />
        <div className="dk-cw-brand" aria-hidden><ArtTitle name={item.name} logo={entry ? undefined : logo} pending={!entry && meta.isLoading} /></div>
        <div className="dk-cw-foot" aria-hidden>
          {!upNext && p.duration > 0 && (
            <span className="dk-cw-track">
              <i style={{ transform: `scaleX(${fraction.toFixed(4)})` }} />
            </span>
          )}
          {footText && <span className="dk-cw-label tabular">{footText}</span>}
        </div>
      </button>
      {pinned && (
        <span className="dk-cw-pin-badge" title={t("browse.continue.pinned")} role="img" aria-label={t("browse.continue.pinned")}>
          <PinBadgeGlyph />
        </span>
      )}
      <span className="dk-cw-play">
        <Tip content={upNext ? t("browse.continue.playNextEpisode") : t("detail.resume")} side="top">
          <button type="button" className="dk-cw-play-btn" aria-label={playLabel} onClick={resume}><IconPlay size={22} /></button>
        </Tip>
      </span>
      <div className="dk-cw-tools">
        <Tip content={t("detail.more")} side="top">
          <button
            type="button"
            className="dk-cw-tool"
            aria-label={t("browse.continue.moreForTitle", { title: item.name })}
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
