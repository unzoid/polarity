import { useQuery } from "@tanstack/react-query";
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AmbientWash } from "../components/AmbientWash";
import { ImdbBadge } from "../components/ImdbBadge";
import { TitleHeading } from "../components/title/TitleHeading";
import { isAnimePreview } from "../lib/anime";
import { api } from "../lib/api";
import { kindFacts } from "../lib/format";
import { keys } from "../lib/net";
import type { MetaPreview } from "../lib/types";
import { detailBackdropUrl, markImageBroken, markImageLoaded, useArtGate } from "../lib/ui";

export interface StageEntry { item: MetaPreview; kicker?: string; pending?: boolean }

const NOOP = () => {};
const StageSetter = createContext<((entry: StageEntry) => void) | null>(null);
export const useStage = () => useContext(StageSetter) ?? NOOP;
export const useHasStage = () => useContext(StageSetter) !== null;
const StageSeed = createContext<(entry: StageEntry, el: HTMLElement) => void>(NOOP);
export const useStageSeed = () => useContext(StageSeed);

const SETTLE_MS = 160;

export function StageProvider({ children, render }: { children: ReactNode; render: (entry: StageEntry | null) => ReactNode }) {
  const [entry, setEntry] = useState<StageEntry | null>(null);
  const timer = useRef<number>(undefined);
  const first = useRef(true);
  const seededEl = useRef<HTMLElement | null>(null);
  const show = useCallback((next: StageEntry) => {
    window.clearTimeout(timer.current);
    if (first.current) return ((first.current = false), setEntry(next));
    timer.current = window.setTimeout(() => setEntry(next), SETTLE_MS);
  }, []);
  const seed = useCallback((next: StageEntry, el: HTMLElement) => {
    if (!first.current) return;
    const current = seededEl.current;
    if (current && current !== el && current.isConnected && !(el.compareDocumentPosition(current) & Node.DOCUMENT_POSITION_FOLLOWING)) return;
    seededEl.current = el;
    setEntry(next);
  }, []);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <StageSetter.Provider value={show}>
      <StageSeed.Provider value={seed}>{render(entry)}{children}</StageSeed.Provider>
    </StageSetter.Provider>
  );
}

export function titleFacts(item: MetaPreview, extra: (string | undefined)[] = []): ReactNode[] {
  const score = Number(item.imdbRating);
  return [...kindFacts(item), item.releaseInfo, ...extra, score > 0 ? <ImdbBadge key="imdb" value={score} /> : undefined].filter(Boolean);
}

export const Facts = ({ facts, className = "", children }: { facts: ReactNode[]; className?: string; children?: ReactNode }) => (
  <p className={className ? `tv-facts ${className}` : "tv-facts"}>{facts.map((f, i) => <span key={i}>{f}</span>)}{children}</p>
);

export function useStagedTitle(entry: StageEntry | null) {
  const item = entry?.item;
  const meta = useQuery({
    queryKey: keys.meta(item?.type ?? "movie", item?.id ?? ""),
    queryFn: () => api.meta(item!.type, item!.id),
    enabled: !!item && !item.description && !isAnimePreview(item.id),
    staleTime: 60 * 60_000,
  });
  const shown = useMemo(
    () => (item ? ({ ...(!item.description ? meta.data : undefined), ...Object.fromEntries(Object.entries(item).filter(([, v]) => v != null)) } as MetaPreview) : null),
    [item, meta.data],
  );
  return { shown, loading: meta.isLoading };
}

export function TvStage({ entry }: { entry: StageEntry | null }) {
  const { shown, loading } = useStagedTitle(entry);
  const bg = detailBackdropUrl(shown?.background, false);
  const gate = useArtGate(bg);
  return (
    <div className="tv-stage">
      <TvAmbient src={bg} />
      <TvBackdrop src={bg} className="tv-stage-art" />
      {shown && (
        <div key={shown.id} className="tv-stage-info" aria-live="polite" {...gate}>
          <TitleHeading name={shown.name} logo={shown.logo} logos={shown.logos} backdrop={bg} look="tv-stage" pending={loading || !!entry?.pending} />
          {entry?.kicker && <p className="tv-stage-kicker art-after">{entry.kicker}</p>}
          <Facts facts={titleFacts(shown)} className="art-after" />
          {(shown.description || loading || entry?.pending) && (
            <p className="tv-stage-description art-after" data-loading={(!shown.description && (loading || !!entry?.pending)) || undefined}>{shown.description}</p>
          )}
        </div>
      )}
    </div>
  );
}

let layerId = 0;

export function TvBackdrop({ src, className = "", children }: { src?: string; className?: string; children?: ReactNode }) {
  const [layers, setLayers] = useState<{ id: number; src: string; ready: boolean }[]>([]);
  useEffect(() => {
    if (src) setLayers((ls) => (ls.at(-1)?.src === src ? ls : [...ls.slice(-2), { id: ++layerId, src, ready: false }]));
  }, [src]);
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
          onLoad={() => (markImageLoaded(l.src), setLayers((ls) => ls.map((x) => (x.id === l.id ? { ...x, ready: true } : x))))}
          onError={() => (markImageBroken(l.src), setLayers((ls) => ls.filter((x) => x.id !== l.id)))}
          onTransitionEnd={(e) => e.propertyName === "opacity" && l.ready && setLayers((ls) => { const i = ls.findIndex((x) => x.id === l.id); return i > 0 ? ls.slice(i) : ls; })}
        />
      ))}
      {children}
    </div>
  );
}

function TvAmbient({ src }: { src?: string }) {
  const [recent, setRecent] = useState<string[]>([]);
  useEffect(() => {
    if (src) setRecent((r) => [...r.filter((s) => s !== src), src].slice(-3));
  }, [src]);
  return <div className="tv-ambient" aria-hidden>{recent.map((s) => <AmbientWash key={s} src={s} current={s === src} />)}</div>;
}
