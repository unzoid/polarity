import { createContext, memo, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState, type FocusEvent, type ReactNode } from "react";
import { CardRating } from "../components/ImdbBadge";
import { Img } from "../components/Img";
import { LogoOrName, ProgressBar, useCardArt } from "../components/title/Card";
import { Skeleton } from "../components/ui/Skeleton";
import { isAnimePreview, useEntryShown } from "../lib/anime";
import { useBrowseShelf, useListable, type Shape, type Shelf } from "../lib/catalog";
import { episodeCode, formatRemaining } from "../lib/format";
import { useUpNextContinueWatching, type ContinueEntry } from "../lib/library";
import { prefetchMeta, preloadImage, useCatalog, useMeta, useRecommend } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { MetaPreview, Progress } from "../lib/types";
import { cardArtUrl, detailBackdropUrl, useArtGate, useCardIntent } from "../lib/ui";
import { refocusNear } from "./spatial";
import { isMenuKey, openCardMenu } from "./TvCardMenu";
import { Facts, StageProvider, TvStage, titleFacts, useHasStage, useStage, useStageSeed, useStagedTitle, type StageEntry } from "./TvStage";

const INTENT_MS = 450;
const ShelvesLayout = createContext(false);

export const TvCard = memo(function TvCard({
  item: stored, shape, artFallbacks, progress, kicker, chip, entry, watching, onOpen, localOnly, onFocusChange, staged, stagePending = false, logoPending = false,
}: {
  item: MetaPreview; shape: Shape; artFallbacks?: string[]; progress?: number; kicker?: string; chip?: string; entry?: Progress;
  watching?: string; onOpen?: () => void; localOnly?: boolean; onFocusChange?: (focused: boolean) => void; staged?: MetaPreview; stagePending?: boolean; logoPending?: boolean;
}) {
  const { navigate } = useNavigation();
  const { item, entry: shownEntry } = useEntryShown(stored, watching ?? entry?.videoId);
  const onStage = staged ?? item;
  const stage = useStage();
  const hasStage = useHasStage();
  const seedStage = useStageSeed();
  const shelves = useContext(ShelvesLayout);
  const look: Shape = shelves ? "poster" : shape;
  const [woke, setWoke] = useState(false);
  const el = useRef<HTMLButtonElement>(null);
  const intent = useCardIntent(() => (!localOnly && prefetchMeta(item.type, item.id), preloadImage(detailBackdropUrl(item.background))), INTENT_MS);

  useEffect(() => {
    if (el.current) seedStage({ item: onStage, kicker, pending: stagePending }, el.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [item.id, onStage.name, onStage.background, onStage.logo, stagePending]);

  const preferred = cardArtUrl(look === "poster" ? (item.poster ?? item.background) : (item.background ?? item.poster), look);
  const sizedFallbacks = useMemo(() => artFallbacks?.map((u) => cardArtUrl(u, look)).filter((u): u is string => !!u), [artFallbacks, look]);
  const { shown: art, onError: onArtError } = useCardArt(preferred);
  const gate = useArtGate(art, sizedFallbacks);
  const open = onOpen ?? (() => navigate(shownEntry ? { name: "anime-detail", id: shownEntry.anilist } : { name: "detail", type: item.type, id: item.id, preview: item }));

  return (
    <button
      ref={el}
      className="tv-card"
      data-shape={look}
      aria-label={item.name}
      onClick={open}
      onFocus={() => (shelves && setWoke(true), stage({ item: onStage, kicker, pending: stagePending }), onFocusChange?.(true), intent.onFocus())}
      onBlur={() => (intent.onBlur(), onFocusChange?.(false))}
      onKeyDown={(e) => !localOnly && isMenuKey(e) && (e.preventDefault(), openCardMenu({ item: stored, entry, anchor: e.currentTarget }))}
      onContextMenu={(e) => (e.preventDefault(), !localOnly && (e.currentTarget.focus({ preventScroll: true }), openCardMenu({ item: stored, entry, anchor: e.currentTarget })))}
    >
      <span className="tv-card-frame" {...gate}>
        {art ? <Img src={art} fallbacks={sizedFallbacks} alt="" className="tv-card-img" onFail={onArtError} /> : <span className="tv-card-fallback">{item.name}</span>}
        {look === "landscape" && art && (
          <>
            <span className="tv-card-scrim art-after" />
            <LogoOrName logo={item.logo} logos={item.logos} pending={logoPending} alt="" logoClass="tv-card-logo" name={<span className="tv-card-name art-after">{item.name}</span>} />
          </>
        )}
        {shelves && <WideArt item={item} awake={woke} localOnly={localOnly} />}
        {chip && <span className="tv-card-chip">{chip}</span>}
        {progress != null && <ProgressBar fraction={progress} />}
        {look === "poster" && <CardRating rating={item.imdbRating} placement="poster" />}
      </span>
      {look === "poster" && <CardRating rating={item.imdbRating} />}
      {!hasStage && look === "poster" && item.name && <span className="tv-card-caption" aria-hidden>{item.name}</span>}
    </button>
  );
});

function WideArt({ item, awake, localOnly }: { item: MetaPreview; awake: boolean; localOnly?: boolean }) {
  const meta = useMeta(item.type, item.id, awake && !item.logo && !localOnly && !isAnimePreview(item.id));
  const art = cardArtUrl(item.background ?? item.poster, "landscape");
  return (
    <span className="tv-card-wide" aria-hidden>
      {awake && art && <Img src={art} alt="" className="tv-card-img" />}
      <span className="tv-card-scrim" />
      {awake && <LogoOrName logo={item.logo ?? meta.data?.logo ?? undefined} logos={item.logos ?? meta.data?.logos} pending={meta.isLoading} alt="" logoClass="tv-card-logo" name={<span className="tv-card-name">{item.name}</span>} />}
    </span>
  );
}

export function TvRail({ title, note, children }: { title?: string; note?: string; children: ReactNode }) {
  const shelves = useContext(ShelvesLayout);
  const body = (
    <>
      {title && <h2 className="tv-rail-title">{title}{note && <span className="tv-rail-note"> · {note}</span>}</h2>}
      <div className="tv-rail-track" data-nav-rail>{children}</div>
    </>
  );
  return (
    <section className="tv-rail" data-nav-row data-nav-memory>
      {shelves ? <StageProvider render={(entry) => <TvShelfInfo entry={entry} />}>{body}</StageProvider> : body}
    </section>
  );
}

function TvShelfInfo({ entry }: { entry: StageEntry | null }) {
  const { shown } = useStagedTitle(entry);
  return (
    <div className="tv-shelf-info" aria-live="polite">
      {shown && (
        <div key={shown.id} className="tv-shelf-info-body">
          {entry?.kicker && <p className="tv-stage-kicker">{entry.kicker}</p>}
          <Facts facts={titleFacts(shown)} />
          {shown.description && <p className="tv-shelf-description">{shown.description}</p>}
        </div>
      )}
    </div>
  );
}

export function TvSkeletonRail({ title, shape, count = 8, note }: { title?: string; shape: Shape; count?: number; note?: string }) {
  const first = useRef<HTMLSpanElement>(null);
  const hasStage = useHasStage();
  const shelves = useContext(ShelvesLayout);
  useLayoutEffect(() => () => void (first.current && document.activeElement === first.current && refocusNear(first.current.getBoundingClientRect())), []);
  return (
    <TvRail title={title} note={note}>
      {Array.from({ length: count }, (_, i) => (
        <span
          key={i}
          ref={i === 0 ? first : undefined}
          className="tv-card tv-card-skeleton"
          data-shape={shape}
          tabIndex={i === 0 ? 0 : undefined}
          role={i === 0 ? "img" : undefined}
          aria-label={i === 0 ? "Loading" : undefined}
          aria-hidden={i > 0 || undefined}
          data-nav-loading={i === 0 || undefined}
        >
          <Skeleton as="span" className="tv-card-frame" />
          {i === 0 && !hasStage && !shelves && shape === "poster" && <span className="tv-card-caption" aria-hidden />}
        </span>
      ))}
    </TvRail>
  );
}

export function TvItemsRail({ title, items: given, shape, watching, saved }: { title: string; items?: MetaPreview[]; shape: Shape; watching?: ReadonlyMap<string, string>; saved?: boolean }) {
  const listed = useListable(given);
  const items = saved ? given : listed;
  if (!items) return <TvSkeletonRail title={title} shape={shape} />;
  if (!items.length) return null;
  return (
    <TvRail title={title}>
      {items.map((item) => <TvCard key={item.id} item={item} shape={shape} watching={watching?.get(item.id)} />)}
    </TvRail>
  );
}

const MIN_FRESH = 6;

export function TvShelfRail({ shelf, enabled, exclude }: { shelf: Shelf; enabled: boolean; exclude: Set<string> }) {
  const isCatalog = shelf.kind === "catalog";
  const catalog = useCatalog(shelf.type, isCatalog ? shelf.id : "", isCatalog ? shelf.genre : undefined, enabled && isCatalog);
  const recommended = useRecommend(shelf.type, isCatalog ? "" : shelf.seed, enabled && !isCatalog);
  const { data: found, isError } = isCatalog ? catalog : recommended;
  const data = useBrowseShelf(found, isCatalog ? { type: shelf.type, id: shelf.id, genre: shelf.genre } : undefined);
  const items = useMemo(() => {
    if (!data) return undefined;
    const fresh = data.filter((m) => !exclude.has(m.id));
    return fresh.length >= MIN_FRESH || shelf.kind === "because" ? fresh : data;
  }, [data, exclude, shelf.kind]);
  if (isError || (shelf.kind === "because" && items && items.length < 4)) return null;
  return <TvItemsRail title={shelf.title} items={items} shape={shelf.shape} />;
}

export function TvContinueRail() {
  const entries = useUpNextContinueWatching();
  if (!entries.length) return null;
  return <TvRail title="Continue Watching">{entries.map((cw) => <TvContinueCard key={cw.progress.videoId} cw={cw} />)}</TvRail>;
}

function TvContinueCard({ cw: { progress: p, upNext } }: { cw: ContinueEntry }) {
  const { navigate } = useNavigation();
  const plain = useMemo((): MetaPreview => ({ id: p.metaId, type: p.type, name: p.name, background: p.background, poster: p.poster }), [p]);
  const { entry } = useEntryShown(plain, p.videoId);
  const meta = useMeta(p.type, p.metaId, !entry);
  const stored = useMemo(() => (entry || !meta.data ? plain : { ...plain, logo: meta.data.logo ?? undefined, logos: meta.data.logos }), [plain, entry, meta.data]);
  const ep = entry ? `Episode ${entry.number}` : p.season != null ? episodeCode(p.season, p.episode) : null;
  const where = ep ? `${ep}${p.episodeTitle ? ` · ${p.episodeTitle}` : ""}` : null;
  return (
    <TvCard
      item={stored}
      logoPending={!entry && meta.isLoading}
      shape="landscape"
      progress={!upNext && p.duration ? p.position / p.duration : undefined}
      kicker={[upNext ? "Up Next" : null, where, upNext ? null : formatRemaining(p.position, p.duration)].filter(Boolean).join(" · ")}
      chip={[ep, upNext ? "Up Next" : formatRemaining(p.position, p.duration)].filter(Boolean).join(" · ")}
      entry={p}
      onOpen={() => navigate({ name: "player", type: p.type, metaId: p.metaId, videoId: p.videoId })}
    />
  );
}

const LOOKAHEAD = 3;
export interface RailRow { key: string; render: (near: boolean) => ReactNode }
const BrowseRow = memo(({ row, near }: { row: RailRow; near: boolean }) => row.render(near));

export function TvBrowse({ rows, layout = "stage" }: { rows: RailRow[]; layout?: "stage" | "shelves" }) {
  const [maxRow, setMaxRow] = useState(0);
  const onFocus = (e: FocusEvent<HTMLDivElement>) => {
    const idx = Number((e.target as HTMLElement).closest<HTMLElement>("[data-row]")?.dataset.row);
    if (!Number.isNaN(idx)) setMaxRow((m) => (idx > m ? idx : m));
  };
  const rails = (
    <div className="tv-rails" data-nav-scroll="start" onFocus={onFocus}>
      {rows.map((r, i) => <div key={r.key} data-row={i}><BrowseRow row={r} near={i <= maxRow + LOOKAHEAD} /></div>)}
    </div>
  );
  return (
    <div className="tv-browse" data-layout={layout}>
      {layout === "shelves" ? <ShelvesLayout.Provider value>{rails}</ShelvesLayout.Provider> : <StageProvider render={(entry) => <TvStage entry={entry} />}>{rails}</StageProvider>}
    </div>
  );
}
