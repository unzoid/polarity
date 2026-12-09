import { memo, startTransition, Suspense, useCallback, useEffect, useMemo, useState, type CSSProperties } from "react";
import { ChipCaret, DeskSubPage, tintToStyle, useInfiniteSentinel } from "../components/shared/browseSection";
import { catalogKey, catalogLabelFor, catalogTitle, genreLabel } from "../lib/catalog";
import { useT } from "../lib/i18n";
import type { ContentType, MetaPreview } from "../lib/types";
import { lazyNamed, sizedArt } from "../lib/ui";
import { useArtTint } from "../phone/tint";
import { CATALOGS, useDiscover } from "../screens/Discover";
import { BarActions } from "./Bar";
import { Billboard } from "./DeskHome";
import type { Chrome } from "./Nav";
import { Poster, PosterSkeletons } from "./Rows";

const ListDialog = lazyNamed(() => import("./ListDialog"), "ListDialog");
const FEATURED = 5;
const INITIAL_GRID = 24;

/**
 * A section (Shows or Movies by a list, a genre, an add-on's list), laid out as Home is: Back and its name in the bar,
 * the list and genre as chips, its first titles in the wide card, then all of it as a grid, more as you near the end.
 */
export const DeskSection = memo(function DeskSection({ type, catalog, genre, addon, onBack, chrome }: { type: ContentType; catalog?: string; genre?: string; addon?: string; onBack: () => void; chrome: Chrome }) {
  const t = useT();
  const d = useDiscover({ type, catalog, genre, addon });
  const [choosing, setChoosing] = useState<"list" | "genre" | null>(null);
  const [everChose, setEverChose] = useState(false);
  if (choosing !== null && !everChose) setEverChose(true);

  const featured = useMemo(() => d.items.filter((m) => m.background).slice(0, FEATURED), [d.items]);
  const featuredIds = useMemo(() => new Set(featured.map((m) => m.id)), [featured]);
  const grid = useMemo(() => d.items.filter((m) => !featuredIds.has(m.id)), [d.items, featuredIds]);
  const [shown, setShown] = useState(0);
  const current = featured[Math.min(shown, featured.length - 1)];
  const tint = useArtTint(current ? sizedArt(current.background ?? current.poster, "w300") : undefined);
  const tintStyle = useMemo<CSSProperties | undefined>(() => tintToStyle(tint), [tint]);

  const listName = d.own ? catalogTitle(d.own) : d.catalogLabel;
  const kind = type === "movie" ? t("nav.movies") : t("browse.shows");
  const shownGenre = d.genre ? genreLabel(d.genre, t) : undefined;
  const title = shownGenre
    ? t("browse.discover.genreOfKind", { genre: shownGenre, kind })
    : listName !== kind && !listName.includes(kind)
      ? t("browse.discover.listOfKind", { list: listName, kind })
      : listName;
  const listOptions = useMemo(
    () => [
      ...CATALOGS.map((c) => ({ id: `polarity:${c.id}`, label: catalogLabelFor(c.id, t) })),
      ...d.lists.map((c) => ({ id: `addon:${catalogKey(c)}`, label: catalogTitle(c) })),
    ],
    [d.lists, t],
  );
  const genreOptions = useMemo(
    () => [
      ...(d.own?.genreRequired ? [] : [{ id: "", label: t("browse.allGenres") }]),
      ...d.genres.map((g) => ({ id: g, label: genreLabel(g, t) })),
    ],
    [d.own?.genreRequired, d.genres, t],
  );
  const rankCategory = shownGenre ?? listName;
  const kicker = useCallback((i: number) => t("browse.discover.rankIn", { rank: i + 1, category: rankCategory }), [rankCategory, t]);
  const end = useInfiniteSentinel(d.query.hasNextPage, d.query.isFetchingNextPage, d.query.fetchNextPage, "900px 0px");

  const chips = (
    <>
      <button type="button" className="dk-chip" aria-pressed={!!d.own || d.catalog !== "trending" || undefined} onClick={() => setChoosing("list")}>
        {listName}<ChipCaret />
      </button>
      {d.genres.length > 0 && (
        <button type="button" className="dk-chip" aria-pressed={!!d.genre || undefined} onClick={() => setChoosing("genre")}>
          {shownGenre ?? t("browse.allGenres")}<ChipCaret />
        </button>
      )}
    </>
  );

  const overlays = everChose && (
    <Suspense fallback={null}>
      <ListDialog
        open={choosing === "list"}
        label={t("browse.discover.list")}
        options={listOptions}
        value={d.own ? `addon:${catalogKey(d.own)}` : `polarity:${d.catalog}`}
        onPick={(raw) => {
          const id = String(raw);
          setChoosing(null);
          if (id.startsWith("addon:")) d.setList(id.slice(6));
          else {
            d.setList("");
            d.setCatalog(id.slice(9));
          }
        }}
        onClose={() => setChoosing(null)}
      />
      <ListDialog
        open={choosing === "genre"}
        label={t("browse.genreLabel")}
        options={genreOptions}
        value={d.genre ?? ""}
        onPick={(raw) => {
          const g = String(raw);
          setChoosing(null);
          d.setGenre(g || undefined);
        }}
        onClose={() => setChoosing(null)}
      />
    </Suspense>
  );

  return (
    <DeskSubPage chrome={chrome} title={title} tintStyle={tintStyle} onBack={onBack} barActions={<BarActions />} controls={chips} controlsAriaLabel={t("browse.filter")} overlays={overlays}>
      {featured.length > 0 ? (
        <Billboard key={`${d.own ? catalogKey(d.own) : d.catalog}:${d.genre ?? ""}`} items={featured} onShown={setShown} kicker={kicker} />
      ) : (
        d.query.isPending && <div className="dk-billboard dk-skeleton" aria-hidden />
      )}
      <SectionGrid items={grid} stale={d.query.isPlaceholderData} loading={d.query.isPending || d.query.isFetchingNextPage} />
      <div ref={end} aria-hidden />
      {d.empty && <p className="dk-note">{t("browse.discover.nothingHere")}</p>}
      {d.query.isError && <p className="dk-note">{t("browse.discover.listLoadFailed")}</p>}
    </DeskSubPage>
  );
});

/** Isolated memoized grid so 9s Billboard slide & tint ticks never reconcile hundreds of posters. */
const SectionGrid = memo(function SectionGrid({ items, stale, loading }: { items: readonly MetaPreview[]; stale: boolean; loading: boolean }) {
  const firstKey = items[0] ? `${items[0].type}:${items[0].id}` : "";
  const [expandedFor, setExpandedFor] = useState(firstKey);
  const expanded = expandedFor === firstKey || items.length <= INITIAL_GRID;
  useEffect(() => {
    if (expandedFor === firstKey) return;
    const raf = requestAnimationFrame(() => startTransition(() => setExpandedFor(firstKey)));
    return () => cancelAnimationFrame(raf);
  }, [firstKey, expandedFor]);
  const visible = expanded ? items : items.slice(0, INITIAL_GRID);
  return (
    <div className="dk-grid dk-section-grid" data-stale={stale || undefined}>
      {visible.map((m) => <Poster key={`${m.type}:${m.id}`} item={m} />)}
      {loading && <PosterSkeletons count={7} />}
    </div>
  );
});
