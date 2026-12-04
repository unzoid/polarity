import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { catalogKey, catalogTitle } from "../lib/catalog";
import type { ContentType, MetaPreview } from "../lib/types";
import { useInfiniteSentinel } from "../lib/ui";
import { CATALOGS, useDiscover } from "../screens/Discover";
import { HeaderBg, useCollapse } from "./Header";
import { IconBack, IconChevronDown } from "./icons";
import { ListOverlay } from "./ListOverlay";
import { Carousel } from "./PhoneHome";
import { Poster } from "./Rows";
import { createTintSource } from "./tint";
import { TintLayers } from "./TintLayers";

/** How many of a section's first titles take turns in its card. */
const FEATURED = 5;

const SectionGrid = memo(function SectionGrid({
  grid,
  stale,
  loading,
}: {
  grid: MetaPreview[];
  stale: boolean;
  loading: boolean;
}) {
  return (
    <div className="ps-grid ph-sect-grid" data-stale={stale || undefined}>
      {grid.map((m) => (
        <Poster key={`${m.type}:${m.id}`} item={m} />
      ))}
      {loading && Array.from({ length: 6 }, (_, i) => <span key={`sk${i}`} className="ph-poster ph-skeleton" aria-hidden />)}
    </div>
  );
});

/**
 * A section (Shows or Movies by a catalog, a genre, an add-on's list), laid out as Home is: Back and the section's
 * name over the page, the list and genre as two centred pills, its first titles turning in a wide card, then all
 * of its titles three across, more as you near the end. The page takes the card's colour via `tintSource`, so 8s
 * carousel turns never re-render the infinite poster grid.
 */
export const PhoneSection = memo(function PhoneSection({
  type,
  catalog,
  genre,
  addon,
  onBack,
  active = true,
}: {
  type: ContentType;
  catalog?: string;
  genre?: string;
  addon?: string;
  onBack: () => void;
  active?: boolean;
}) {
  const d = useDiscover({ type, catalog, genre, addon });
  const scroller = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLElement>(null);
  const tintSource = useMemo(() => createTintSource(), []);
  useCollapse(scroller, head, 40);
  const [choosing, setChoosing] = useState<"list" | "genre" | null>(null);
  const [everList, setEverList] = useState(false);
  const [everGenre, setEverGenre] = useState(false);

  const featured = useMemo(() => d.items.filter((m) => m.background).slice(0, FEATURED), [d.items]);
  const featuredIds = useMemo(() => new Set(featured.map((m) => m.id)), [featured]);
  const grid = useMemo(() => d.items.filter((m) => !featuredIds.has(m.id)), [d.items, featuredIds]);

  useEffect(() => {
    if (!featured.length) tintSource.set(undefined);
  }, [featured.length, tintSource]);

  const listName = d.own ? catalogTitle(d.own) : d.catalogLabel;
  const kind = type === "movie" ? "Movies" : "Shows";
  const title = d.genre ? `${d.genre} ${kind}` : kind;
  const listOptions = useMemo(
    () => [
      ...CATALOGS.map((c) => ({ id: `polarity:${c.id}`, label: c.label })),
      ...d.lists.map((c) => ({ id: `addon:${catalogKey(c)}`, label: catalogTitle(c) })),
    ],
    [d.lists],
  );
  const genreOptions = useMemo(
    () => [...(d.own?.genreRequired ? [] : [{ id: "", label: "All Genres" }]), ...d.genres.map((g) => ({ id: g, label: g }))],
    [d.own?.genreRequired, d.genres],
  );
  const kicker = useCallback((i: number) => `#${i + 1} in ${d.genre ?? listName}`, [d.genre, listName]);
  const closeChooser = useCallback(() => setChoosing(null), []);
  const openList = useCallback(() => {
    setEverList(true);
    setChoosing("list");
  }, []);
  const openGenre = useCallback(() => {
    setEverGenre(true);
    setChoosing("genre");
  }, []);

  // The next page as the end of the grid comes near (pooled observer rooted at `.ph-scroll`).
  const end = useInfiniteSentinel<HTMLDivElement>(d.query, 800);

  return (
    <div className="ph-section">
      <header className="ph-sect-head" ref={head}>
        <HeaderBg tintSource={tintSource} />
        <button type="button" className="ph-round" aria-label="Back" onClick={onBack}>
          <IconBack size={24} stroke={2.2} />
        </button>
        <h1>{title}</h1>
        <span className="ph-round-spacer" aria-hidden />
      </header>
      <div className="ph-scroll" ref={scroller}>
        <TintLayers source={tintSource} />
        <div className="ph-sect-pills">
          <button type="button" className="ph-pill" data-set={d.own || d.catalog !== "trending" || undefined} onClick={openList}>
            {listName}
            <IconChevronDown size={14} />
          </button>
          {d.genres.length > 0 && (
            <button type="button" className="ph-pill" data-set={!!d.genre || undefined} onClick={openGenre}>
              {d.genre ?? "All Genres"}
              <IconChevronDown size={14} />
            </button>
          )}
        </div>
        {featured.length > 0 ? (
          <Carousel
            key={`${d.own ? catalogKey(d.own) : d.catalog}:${d.genre ?? ""}`}
            items={featured}
            tintSource={tintSource}
            active={active}
            wide
            kicker={kicker}
          />
        ) : (
          d.query.isPending && (
            <div className="ph-carousel" data-wide>
              <div className="ph-hero ph-skeleton" aria-hidden />
            </div>
          )
        )}
        <SectionGrid grid={grid} stale={d.query.isPlaceholderData} loading={d.query.isPending || d.query.isFetchingNextPage} />
        <div ref={end} aria-hidden />
        {d.empty && <p className="ph-sect-note">Nothing here right now.</p>}
        {d.query.isError && <p className="ph-sect-note">This list didn't load. Check your connection.</p>}
      </div>
      {everList && (
        <ListOverlay
          open={choosing === "list"}
          label="List"
          options={listOptions}
          value={d.own ? `addon:${catalogKey(d.own)}` : `polarity:${d.catalog}`}
          onPick={(id) => {
            setChoosing(null);
            if (id.startsWith("addon:")) d.setList(id.slice(6));
            else {
              d.setList("");
              d.setCatalog(id.slice(9));
            }
          }}
          onClose={closeChooser}
        />
      )}
      {everGenre && (
        <ListOverlay
          open={choosing === "genre"}
          label="Genre"
          options={genreOptions}
          value={d.genre ?? ""}
          onPick={(g) => {
            setChoosing(null);
            d.setGenre(g || undefined);
          }}
          onClose={closeChooser}
        />
      )}
    </div>
  );
});
