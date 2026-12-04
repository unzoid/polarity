import { useQuery } from "@tanstack/react-query";
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AmbientWash } from "../components/AmbientWash";
import { ImdbBadge } from "../components/ImdbBadge";
import { TitleHeading } from "../components/title/TitleHeading";
import { kindFacts } from "../lib/format";
import { api } from "../lib/api";
import { isAnimePreview } from "../lib/anime";
import { keys } from "../lib/net";
import { cardArtUrl, detailBackdropUrl, markImageBroken, markImageLoaded, prefersReducedMotion, useArtGate } from "../lib/ui";
import type { MetaPreview } from "../lib/types";

/**
 * The stage: the top of a TV browse screen belongs to whichever title has
 * focus — its art bleeding in from the right, its logo, facts and synopsis on
 * the left — so the rails below can stay pure artwork.
 */
export interface StageEntry {
  item: MetaPreview;
  /** A line above the facts, e.g. where you are in a show. */
  kicker?: string;
  /** The art and logo aren't known yet (an anime's page art, #431): neither shows, nor the name for a moment (#343). */
  pending?: boolean;
}

const NOOP = () => {};
const StageSetter = createContext<((entry: StageEntry) => void) | null>(null);
export const useStage = () => useContext(StageSetter) ?? NOOP;
export const useHasStage = () => useContext(StageSetter) !== null;

const StageSeed = createContext<(entry: StageEntry, el: HTMLElement) => void>(() => {});
/**
 * Before anything on the page has focus (you arrived from the navbar, which
 * keeps it), the stage shows the page's first title rather than sitting dark.
 * Cards offer themselves as they mount; the one highest up the page wins.
 */
export const useStageSeed = () => useContext(StageSeed);

/** Focus can sweep across a shelf faster than art loads; the stage follows once it settles. */
const SETTLE_MS = 180;
/** Held D-pad/stick repeat (slow = 180 ms, held settle = 230 ms): wait until the hold stops before swapping art. */
const HELD_SETTLE_MS = 260;

export function StageProvider({ children, render }: { children: ReactNode; render: (entry: StageEntry | null) => ReactNode }) {
  const [entry, setEntry] = useState<StageEntry | null>(null);
  const timer = useRef<number>(undefined);
  const first = useRef(true);
  const seededEl = useRef<HTMLElement | null>(null);
  const show = useCallback((next: StageEntry) => {
    window.clearTimeout(timer.current);
    if (first.current) {
      first.current = false;
      return setEntry(next);
    }
    const delay = document.documentElement.hasAttribute("data-nav-held") ? HELD_SETTLE_MS : SETTLE_MS;
    timer.current = window.setTimeout(
      () =>
        setEntry((prev) =>
          prev && prev.item === next.item && prev.kicker === next.kicker && prev.pending === next.pending ? prev : next,
        ),
      delay,
    );
  }, []);
  const seed = useCallback((next: StageEntry, el: HTMLElement) => {
    if (!first.current) return; // something has had focus: it owns the stage now
    const current = seededEl.current;
    if (current && current !== el && current.isConnected && !(el.compareDocumentPosition(current) & Node.DOCUMENT_POSITION_FOLLOWING)) return;
    seededEl.current = el;
    setEntry(next);
  }, []);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <StageSetter.Provider value={show}>
      <StageSeed.Provider value={seed}>
        {render(entry)}
        {children}
      </StageSeed.Provider>
    </StageSetter.Provider>
  );
}

/** Type, genres, year and rating, as shown under a title. */
export function titleFacts(item: MetaPreview, extra: (string | undefined)[] = []): ReactNode[] {
  const score = Number(item.imdbRating);
  return [
    ...kindFacts(item),
    item.releaseInfo,
    ...extra,
    score > 0 ? <ImdbBadge key="imdb" value={score} /> : undefined,
  ].filter(Boolean);
}

export function Facts({ facts, className = "", children }: { facts: ReactNode[]; className?: string; children?: ReactNode }) {
  return (
    <p className={className ? `tv-facts ${className}` : "tv-facts"}>
      {facts.map((f, i) => (
        <span key={i}>{f}</span>
      ))}
      {children}
    </p>
  );
}

/**
 * The staged title, with what its card didn't carry filled in from its page: Continue Watching and
 * the Library's history only know the name and art. `loading` while that page is on its way.
 */
export function useStagedTitle(entry: StageEntry | null) {
  const item = entry?.item;
  const meta = useQuery({
    queryKey: keys.meta(item?.type ?? "movie", item?.id ?? ""),
    queryFn: () => api.meta(item!.type, item!.id),
    enabled: !!item && !item.description && !isAnimePreview(item.id),
    staleTime: 60 * 60_000,
  });
  const shown = useMemo(() => {
    if (!item) return null;
    const m = !item.description ? meta.data : undefined;
    return { ...m, ...Object.fromEntries(Object.entries(item).filter(([, v]) => v != null)) } as MetaPreview;
  }, [item, meta.data]);
  return { shown, loading: meta.isLoading };
}

export function TvStage({ entry }: { entry: StageEntry | null }) {
  const { shown, loading } = useStagedTitle(entry);
  const bg = detailBackdropUrl(shown?.background, false);
  // AmbientWash only samples colour at tiny resolution — pass a card thumbnail instead of the full 1080p+ backdrop.
  const washSrc = cardArtUrl(shown?.background, "landscape");
  // The logo or name waits for the backdrop (#173).
  const gate = useArtGate(bg);

  return (
    <div className="tv-stage">
      <TvAmbient src={washSrc} />
      <TvBackdrop src={bg} className="tv-stage-art" />
      {shown && (
        <div key={shown.id} className="tv-stage-info" aria-live="polite" {...gate}>
          <TitleHeading name={shown.name} logo={shown.logo} logos={shown.logos} backdrop={bg} look="tv-stage" pending={loading || !!entry?.pending} />
          {entry?.kicker && <p className="tv-stage-kicker art-after">{entry.kicker}</p>}
          <Facts facts={titleFacts(shown)} className="art-after" />
          {(shown.description || loading || entry?.pending) && (
            <p className="tv-stage-description art-after" data-loading={(!shown.description && (loading || !!entry?.pending)) || undefined}>
              {shown.description}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

let layerId = 0;

/**
 * Full-bleed art that cross-fades between titles: each new image fades in over
 * the last one once decoded, and the older layers go only after it's fully in,
 * so there's never a flash of black between two pictures.
 */
const BACKDROP_PRUNE_MS = 700;

export function TvBackdrop({ src, className = "", children }: { src?: string; className?: string; children?: ReactNode }) {
  const [layers, setLayers] = useState<{ id: number; src: string; ready: boolean }[]>([]);
  useEffect(() => {
    if (!src) return;
    setLayers((ls) => (ls[ls.length - 1]?.src === src ? ls : [...ls.slice(-2), { id: ++layerId, src, ready: false }]));
  }, [src]);

  // Fallback prune for reduced-motion or cached instant paints where `onTransitionEnd` never fires.
  const top = layers[layers.length - 1];
  const topId = top?.id;
  const topReady = !!top?.ready;
  const count = layers.length;
  useEffect(() => {
    if (count <= 1 || !topReady || topId == null) return;
    if (prefersReducedMotion()) {
      setLayers((ls) => (ls.length > 1 ? ls.slice(-1) : ls));
      return;
    }
    const t = window.setTimeout(() => {
      setLayers((ls) => {
        const i = ls.findIndex((x) => x.id === topId);
        return i > 0 ? ls.slice(i) : ls;
      });
    }, BACKDROP_PRUNE_MS);
    return () => window.clearTimeout(t);
  }, [count, topId, topReady]);

  return (
    <div className={`tv-backdrop ${className}`} aria-hidden>
      {layers.map((l) => (
        <img
          key={l.id}
          src={l.src}
          alt=""
          decoding="async"
          draggable={false}
          data-ready={l.ready}
          onLoad={() => {
            markImageLoaded(l.src);
            setLayers((ls) => ls.map((x) => (x.id === l.id ? { ...x, ready: true } : x)));
          }}
          onError={() => {
            markImageBroken(l.src);
            setLayers((ls) => ls.filter((x) => x.id !== l.id));
          }}
          onTransitionEnd={(e) => {
            if (e.propertyName !== "opacity" || !l.ready) return;
            setLayers((ls) => {
              const i = ls.findIndex((x) => x.id === l.id);
              return i > 0 ? ls.slice(i) : ls;
            });
          }}
        />
      ))}
      {children}
    </div>
  );
}

const AMBIENT_PRUNE_MS = 900;

/** The whole screen takes on the art's colours (the desktop hero's wash, at TV scale). */
function TvAmbient({ src }: { src?: string }) {
  const [recent, setRecent] = useState<string[]>([]);
  useEffect(() => {
    if (!src) return;
    if (prefersReducedMotion()) {
      setRecent([src]);
      return;
    }
    setRecent((r) => [...r.filter((s) => s !== src), src].slice(-2));
  }, [src]);
  // Prune the outgoing wash after the 800 ms cross-fade so only 1 AmbientWash canvas stays live at rest.
  useEffect(() => {
    if (recent.length <= 1 || !src) return;
    const t = window.setTimeout(() => setRecent((r) => (r.length > 1 ? [src] : r)), AMBIENT_PRUNE_MS);
    return () => window.clearTimeout(t);
  }, [recent.length, src]);
  return (
    <div className="tv-ambient" aria-hidden>
      {recent.map((s) => (
        <AmbientWash key={s} src={s} current={s === src} />
      ))}
    </div>
  );
}
