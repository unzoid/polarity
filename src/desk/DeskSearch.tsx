import { memo, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { Img } from "../components/Img";
import { Tip } from "../components/ui/Tooltip";
import { animeItemName, animeItemToPreview } from "../lib/anime";
import {
  addRecentSearch,
  appendQueryToken,
  clearRecentSearches,
  clearSearchPivot,
  formatHitReasons,
  formatHitSubtitle,
  launchSimilarSearch,
  setSearchPhase,
  setSearchText,
  useBrowseFeatured,
  useFeatured,
  useRecentSearches,
  useSearchActivity,
  useSearchPivot,
  useSearchText,
  useUnifiedSearch,
  VIBE_PROMPTS,
  type UnifiedSearchEntry,
} from "../lib/catalog";
import { useSettings } from "../lib/net";
import { useNavigation } from "../lib/router";
import { usePrefs } from "../lib/settings";
import { accentSpectrum, resolveAccent } from "../lib/theme";
import type { AnimeItem, PersonHit } from "../lib/types";
import { IconSearch } from "../phone/icons";
import { initialsOf } from "../screens/Person";
import { BarActions } from "./Bar";
import type { Chrome } from "./Nav";
import { Poster, PosterSkeletons } from "./Rows";

type ResultScope = "all" | "series" | "movie" | "anime" | "people";

/**
 * Smart Search v2 page:
 * - Idle: recent searches, vibe prompts, and popular grid.
 * - Active: single Rust-authoritative `useUnifiedSearch` pipeline (instant Phase A local results
 *   with interactive removable Rust `signals`, 1-tap quick refiners, semantic "why it matched"
 *   micro-tags, actionable constraint relaxations, restored People strip, and a preserved
 *   "More Like <Title>" shelf on exact/fuzzy matches — with zero Phase B rank clobbering).
 */
export const DeskSearch = memo(function DeskSearch({ active, chrome }: { active: boolean; chrome: Chrome }) {
  const text = useSearchText();
  const pivot = useSearchPivot();
  const activity = useSearchActivity();
  const { data: settings } = useSettings();
  const accent = settings ? resolveAccent(settings) : "#5E5CE6";
  const spectrumStyle = useMemo(() => {
    const [sp1, sp2, sp3] = accentSpectrum(accent);
    return { "--sp-1": sp1, "--sp-2": sp2, "--sp-3": sp3 } as CSSProperties;
  }, [accent]);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (active) input.current?.focus({ preventScroll: true });
    else input.current?.blur();
  }, [active]);

  const search = useUnifiedSearch({ text, pivot, publishPhase: true });
  const phase = search.hasQuery ? activity.phase : "idle";
  const showDoneRing = phase === "settled" && activity.doneSeq > 0;

  useEffect(() => {
    if (!search.hasQuery) setSearchPhase("idle");
    return () => setSearchPhase("idle");
  }, [search.hasQuery]);

  const placeholder = pivot?.anchorTitle
    ? `Refine like ${pivot.anchorTitle}… (e.g. funnier, 90s, darker)`
    : "Titles, vibes, or describe a plot…";

  return (
    <div className="dk-page dk-search">
      <div
        className="dk-search-aurora"
        data-phase={phase !== "idle" ? phase : undefined}
        style={spectrumStyle}
        aria-hidden
      />
      {chrome === "tabs" && (
        <header className="dk-bar dk-search-bar" data-tauri-drag-region>
          <label className="dk-field" data-phase={phase !== "idle" ? phase : undefined} style={spectrumStyle}>
            {phase === "searching" && <span className="dk-search-beam" aria-hidden />}
            {showDoneRing && <span key={activity.doneSeq} className="dk-search-done-ring" aria-hidden />}
            <IconSearch size={22} />
            <input
              ref={input}
              type="search"
              aria-label="Search"
              enterKeyHint="search"
              autoComplete="off"
              spellCheck={false}
              placeholder={placeholder}
              value={text}
              onChange={(e) => setSearchText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && search.query) addRecentSearch(search.query);
                if (e.key === "Escape") {
                  e.preventDefault();
                  if (text) setSearchText("");
                  else if (pivot) clearSearchPivot();
                }
              }}
            />
            {(text || pivot) && (
              <button
                type="button"
                className="dk-field-clear"
                aria-label="Clear"
                onPointerDown={(e) => e.preventDefault()}
                onClick={() => {
                  setSearchText("");
                  clearSearchPivot();
                  input.current?.focus();
                }}
              >
                <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden>
                  <circle cx="9" cy="9" r="9" fill="currentColor" />
                  <path d="M6 6l6 6M12 6l-6 6" stroke="var(--dk-field)" strokeWidth="1.8" strokeLinecap="round" />
                </svg>
              </button>
            )}
          </label>
          <BarActions />
        </header>
      )}
      <div className="dk-scroll">
        {search.hasQuery ? (
          <div key="results" className="dk-search-view">
            <Results search={search} />
          </div>
        ) : (
          <div key="discover" className="dk-search-discover dk-search-view">
            <Recent />
            <VibePrompts />
            <Popular />
          </div>
        )}
      </div>
    </div>
  );
});

const Recent = memo(function Recent() {
  const recent = useRecentSearches();
  if (!recent.length) return null;
  return (
    <section className="dk-recent">
      <h2 className="dk-row-title">
        <span className="dk-row-name">Recent Searches</span>
        <button type="button" className="dk-text-btn" onClick={clearRecentSearches}>
          Clear
        </button>
      </h2>
      <div className="dk-recent-list">
        {recent.slice(0, 8).map((q) => (
          <button
            key={q}
            type="button"
            className="dk-search-pill"
            onClick={() => {
              clearSearchPivot();
              setSearchText(q);
            }}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
              <circle cx="12" cy="12" r="9" />
              <path d="M12 7v5l3 2" />
            </svg>
            <span>{q}</span>
          </button>
        ))}
      </div>
    </section>
  );
});

const VibePrompts = memo(function VibePrompts() {
  const { animeEnabled } = usePrefs();
  const prompts = useMemo(
    () => (animeEnabled ? VIBE_PROMPTS : VIBE_PROMPTS.filter((p) => !p.includes("anime"))),
    [animeEnabled],
  );
  return (
    <section className="dk-vibe-prompts">
      <h2 className="dk-row-title">
        <span className="dk-row-name">Try Searching by Vibe</span>
      </h2>
      <div className="dk-recent-list">
        {prompts.map((prompt) => (
          <button
            key={prompt}
            type="button"
            className="dk-search-pill"
            onClick={() => {
              clearSearchPivot();
              setSearchText(prompt);
            }}
          >
            <span>{prompt}</span>
          </button>
        ))}
      </div>
    </section>
  );
});

const Popular = memo(function Popular() {
  const items = useBrowseFeatured(useFeatured().data);
  return (
    <section className="dk-grid-block">
      <h2 className="dk-row-title">
        <span className="dk-row-name">Popular</span>
      </h2>
      <div className="dk-grid">
        {items ? items.slice(0, 21).map((m) => <Poster key={`${m.type}:${m.id}`} item={m} />) : <PosterSkeletons count={14} />}
      </div>
    </section>
  );
});

const Results = memo(function Results({ search }: { search: ReturnType<typeof useUnifiedSearch> }) {
  const [scope, setScope] = useState<ResultScope>("all");
  const resetKey = `${search.query}\0${search.pivot?.anchorId ?? ""}`;
  useEffect(() => {
    setScope((prev) => (prev === "all" ? prev : "all"));
  }, [resetKey]);

  const {
    query,
    intent,
    isSemanticMode,
    peopleLeads,
    ready,
    isError,
    refetch,
    signals,
    dismissSignal,
    relaxations,
    applyRelaxation,
    quickRefiners,
    correctedTitle,
    disambiguation,
    pivot,
    unifiedTop,
    movies,
    series,
    animeItems,
    people,
    neighbors,
    neighborsTitle,
    allowAnime,
    animeLoading,
  } = search;

  const typoLine = correctedTitle && (
    <p className="dk-search-correction" role="status" aria-live="polite">
      <span>Showing results for </span>
      <button
        type="button"
        onClick={() => {
          clearSearchPivot();
          setSearchText(correctedTitle);
        }}
      >
        {correctedTitle}
      </button>
    </p>
  );

  const disambigLine = disambiguation && (
    <p className="dk-search-disambig" role="status">
      <button
        type="button"
        className="dk-text-btn"
        onClick={() => {
          clearSearchPivot();
          setSearchText(disambiguation.query);
        }}
      >
        {disambiguation.label}
      </button>
    </p>
  );

  // Interactive Rust-authoritative signals bar + 1-tap contextual refiners.
  const hasPivotChipAlready = signals.some((s) => s.kind === "pivot");
  const showSignalsBar = signals.length > 0 || !!pivot || (isSemanticMode && quickRefiners.length > 0);
  const signalsBar = showSignalsBar && (
    <div className="dk-search-signals" role="group" aria-label="Detected search intent and filters">
      {pivot && !hasPivotChipAlready && (
        <Tip content={`Remove “Like: ${pivot.anchorTitle ?? "title"}”`} side="top">
          <button
            type="button"
            className="dk-search-pill dk-signal-pill"
            data-kind="pivot"
            onClick={() => clearSearchPivot()}
          >
            <span>Like: {pivot.anchorTitle ?? "Title"}</span>
            <span className="dk-signal-x" aria-hidden>×</span>
          </button>
        </Tip>
      )}
      {signals.map((sig) =>
        sig.removable ? (
          <Tip key={sig.id} content={`Remove “${sig.label}”`} side="top">
            <button
              type="button"
              className="dk-search-pill dk-signal-pill"
              data-kind={sig.kind}
              onClick={() => dismissSignal(sig.id)}
            >
              <span>{sig.label}</span>
              <span className="dk-signal-x" aria-hidden>×</span>
            </button>
          </Tip>
        ) : (
          <span key={sig.id} className="dk-search-pill dk-signal-pill" data-kind={sig.kind}>
            <span>{sig.label}</span>
          </span>
        ),
      )}
      {isSemanticMode &&
        quickRefiners.map((refiner) => (
          <button
            key={refiner.id}
            type="button"
            className="dk-search-pill dk-refiner-pill"
            onClick={() => setSearchText(appendQueryToken(query, refiner.append))}
          >
            <span>{refiner.label}</span>
          </button>
        ))}
    </div>
  );

  const relaxBar = relaxations.length > 0 && unifiedTop.length < 6 && (
    <div className="dk-search-relax" role="group" aria-label="Broaden search">
      <span className="dk-search-relax-label">Broaden search:</span>
      {relaxations.map((rel) => (
        <button
          key={rel.dropSignalId}
          type="button"
          className="dk-search-pill dk-relax-pill"
          onClick={() => applyRelaxation(rel.dropSignalId)}
        >
          <span>{rel.label}</span>
        </button>
      ))}
    </div>
  );

  if (isError && !unifiedTop.length && !people.length) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <div className="dk-state">
          <p>Search isn't working right now.</p>
          <button type="button" className="dk-btn dk-btn-glass" onClick={refetch}>
            Try Again
          </button>
        </div>
      </>
    );
  }

  if (!ready) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <div className="dk-grid-block">
          <h2 className="dk-row-title">
            <span className="dk-row-name">Top Results</span>
          </h2>
          <div className="dk-grid" aria-busy>
            <PosterSkeletons count={14} />
          </div>
        </div>
      </>
    );
  }

  const totalCount = unifiedTop.length;
  if (!totalCount && !people.length && !animeLoading) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <div className="dk-state">
          <h2>No matches for “{query || pivot?.anchorTitle}”</h2>
          <p>
            {relaxations.length
              ? "Try relaxing one of the constraints below:"
              : signals.length
                ? "Click × on a filter pill above to broaden your search."
                : "Try a different title, mood, or plot description."}
          </p>
          {relaxations.length > 0 && (
            <div className="dk-search-relax dk-search-relax-center">
              {relaxations.map((rel) => (
                <button
                  key={rel.dropSignalId}
                  type="button"
                  className="dk-search-pill dk-relax-pill"
                  onClick={() => applyRelaxation(rel.dropSignalId)}
                >
                  <span>{rel.label}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      </>
    );
  }

  const tabs: { id: ResultScope; label: string; count: number }[] = [
    { id: "all", label: "All", count: totalCount },
    ...(series.length ? [{ id: "series" as const, label: "Shows", count: series.length }] : []),
    ...(movies.length ? [{ id: "movie" as const, label: "Movies", count: movies.length }] : []),
    ...(allowAnime && (animeItems.length || animeLoading) ? [{ id: "anime" as const, label: "Anime", count: animeItems.length }] : []),
    ...(people.length ? [{ id: "people" as const, label: "People", count: people.length }] : []),
  ];
  const activeScope = tabs.some((t) => t.id === scope) ? scope : "all";

  const exactAnchor =
    intent?.kind === "exactTitle"
      ? { id: intent.anchorId, title: intent.anchorTitle }
      : intent?.kind === "fuzzyTitle"
        ? { id: intent.anchorId, title: intent.correctedTitle }
        : null;

  return (
    <div onClickCapture={(e) => (e.target as HTMLElement).closest(".dk-poster, .dk-search-person") && query && addRecentSearch(query)}>
      {typoLine}
      {disambigLine}
      {signalsBar}
      {relaxBar}
      {tabs.length > 2 && (
        <div className="dk-search-scopes" role="tablist" aria-label="Filter results">
          {tabs.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={activeScope === t.id}
              className="dk-search-scope"
              onClick={() => setScope(t.id)}
            >
              <span>{t.label}</span>
              {t.count > 0 && <span className="dk-search-scope-n tabular">{t.count}</span>}
            </button>
          ))}
        </div>
      )}
      <div key={activeScope} className="dk-search-view">
        {activeScope === "all" && (
          <>
            {people.length > 0 && peopleLeads && <PeopleStrip people={people} />}
            {unifiedTop.length > 0 && (
              <div className="dk-grid-block">
                <h2 className="dk-row-title">
                  <span className="dk-row-name">
                    {pivot?.anchorTitle ? `Similar to ${pivot.anchorTitle}` : "Top Results"}
                  </span>
                </h2>
                <div className={isSemanticMode ? "dk-grid dk-grid-semantic" : "dk-grid"}>
                  {unifiedTop.map((entry) => (
                    <SearchCard key={entry.kind === "anime" ? `anime:${entry.id}` : entry.id} entry={entry} semantic={isSemanticMode} />
                  ))}
                </div>
              </div>
            )}
            {people.length > 0 && !peopleLeads && <PeopleStrip people={people} />}
            {neighbors.length > 0 && neighborsTitle && (
              <div className="dk-grid-block">
                <h2 className="dk-row-title">
                  <span className="dk-row-name">{neighborsTitle}</span>
                  {exactAnchor && (
                    <button
                      type="button"
                      className="dk-text-btn"
                      onClick={() => launchSimilarSearch(exactAnchor.id, exactAnchor.title)}
                    >
                      Refine similar →
                    </button>
                  )}
                </h2>
                <div className="dk-grid dk-grid-semantic">
                  {neighbors.map((entry) => (
                    <SearchCard key={`nb:${entry.id}`} entry={entry} semantic />
                  ))}
                </div>
              </div>
            )}
          </>
        )}
        {activeScope === "series" && series.length > 0 && (
          <div className="dk-grid-block">
            <h2 className="dk-row-title">
              <span className="dk-row-name">Shows</span>
            </h2>
            <div className={isSemanticMode ? "dk-grid dk-grid-semantic" : "dk-grid"}>
              {series.map((entry) => (
                <SearchCard key={entry.id} entry={entry} semantic={isSemanticMode} />
              ))}
            </div>
          </div>
        )}
        {activeScope === "movie" && movies.length > 0 && (
          <div className="dk-grid-block">
            <h2 className="dk-row-title">
              <span className="dk-row-name">Movies</span>
            </h2>
            <div className={isSemanticMode ? "dk-grid dk-grid-semantic" : "dk-grid"}>
              {movies.map((entry) => (
                <SearchCard key={entry.id} entry={entry} semantic={isSemanticMode} />
              ))}
            </div>
          </div>
        )}
        {activeScope === "anime" && (
          <div className="dk-grid-block">
            <h2 className="dk-row-title">
              <span className="dk-row-name">Anime</span>
            </h2>
            <div className={isSemanticMode ? "dk-grid dk-grid-semantic" : "dk-grid"}>
              {animeItems.length ? (
                animeItems.map((entry) => <SearchCard key={`anime:${entry.id}`} entry={entry} semantic={isSemanticMode} />)
              ) : (
                <PosterSkeletons count={7} />
              )}
            </div>
          </div>
        )}
        {activeScope === "people" && people.length > 0 && <PeopleStrip people={people} grid />}
      </div>
    </div>
  );
});

const SearchCard = memo(function SearchCard({ entry, semantic }: { entry: UnifiedSearchEntry; semantic: boolean }) {
  const poster =
    entry.kind === "anime" ? (
      <AnimePoster anime={entry.anime} />
    ) : (
      <Poster item={entry.item} />
    );

  if (!semantic || !entry.hit) return poster;

  const sub = formatHitSubtitle(entry.hit, entry.hydrated);
  const reasons = formatHitReasons(entry.hit, 2);
  const title = entry.kind === "anime" ? entry.anime.name : entry.item.name;

  return (
    <div className="dk-search-card">
      {poster}
      <div className="dk-search-meta">
        <span className="dk-search-meta-title">{title}</span>
        {sub && <span className="dk-search-meta-sub tabular">{sub}</span>}
        {reasons.length > 0 && (
          <span className="dk-search-meta-tags">{reasons.join(" · ")}</span>
        )}
      </div>
    </div>
  );
});

const PeopleStrip = memo(function PeopleStrip({ people, grid = false }: { people: PersonHit[]; grid?: boolean }) {
  const { navigate } = useNavigation();
  return (
    <section className="dk-search-people-block">
      <h2 className="dk-row-title">
        <span className="dk-row-name">People</span>
      </h2>
      <div className={grid ? "dk-search-people dk-search-people-grid" : "dk-search-people"}>
        {people.slice(0, grid ? 30 : 12).map((p) => (
          <button
            key={p.id}
            type="button"
            className="dk-search-person"
            onClick={() => navigate({ name: "person", id: p.id, title: p.name })}
          >
            <span className="dk-search-person-photo">
              {p.photo ? <Img src={p.photo} alt="" loading="lazy" decoding="async" /> : <span aria-hidden>{initialsOf(p.name)}</span>}
            </span>
            <span className="dk-search-person-name">{p.name}</span>
            {p.knownFor && <span className="dk-search-person-role">{p.knownFor}</span>}
          </button>
        ))}
      </div>
    </section>
  );
});

const AnimePoster = memo(function AnimePoster({ anime }: { anime: AnimeItem }) {
  const { navigate } = useNavigation();
  const { animeTitles } = usePrefs();
  const title = animeItemName(anime, animeTitles);
  const src = anime.poster ?? anime.background;
  const [failedSrc, setFailedSrc] = useState<string>();
  const failed = !!src && failedSrc === src;
  return (
    <button
      type="button"
      className="dk-poster scheme-dark"
      data-origin="4"
      aria-label={title}
      onClick={() =>
        navigate({
          name: "detail",
          type: anime.type,
          id: anime.id,
          preview: animeItemToPreview(anime, animeTitles),
          season: anime.seasonHint,
        })
      }
    >
      {!failed && src ? (
        <Img
          src={src}
          fallbacks={anime.poster && anime.background ? [anime.background] : undefined}
          alt=""
          loading="lazy"
          decoding="async"
          draggable={false}
          onFail={() => setFailedSrc(src)}
        />
      ) : (
        <span className="dk-poster-name">{title}</span>
      )}
    </button>
  );
});
