import { memo, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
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
  genreLabel,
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
import { useT } from "../lib/i18n";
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
  const t = useT();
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
  const [ringSeq, setRingSeq] = useState(0);
  const seenDoneSeq = useRef(activity.doneSeq);
  useEffect(() => {
    if (phase === "settled" && activity.doneSeq > seenDoneSeq.current) {
      seenDoneSeq.current = activity.doneSeq;
      setRingSeq(activity.doneSeq);
    } else if (phase !== "settled") {
      seenDoneSeq.current = activity.doneSeq;
      setRingSeq(0);
    }
  }, [phase, activity.doneSeq]);

  useEffect(() => {
    if (!search.hasQuery) setSearchPhase("idle");
    return () => setSearchPhase("idle");
  }, [search.hasQuery]);

  const placeholder = pivot?.anchorTitle
    ? t("browse.search.placeholderRefineDesk", { title: pivot.anchorTitle })
    : t("browse.search.placeholderVibe");

  return (
    <div className="dk-page dk-search">
      <div className="dk-search-aurora" data-phase={phase !== "idle" ? phase : undefined} style={spectrumStyle} aria-hidden />
      {chrome === "tabs" && (
        <header className="dk-bar dk-search-bar" data-tauri-drag-region>
          <label className="dk-field" data-phase={phase !== "idle" ? phase : undefined} style={spectrumStyle}>
            <span className="dk-search-beam" aria-hidden />
            {ringSeq > 0 && <span key={ringSeq} className="dk-search-done-ring" onAnimationEnd={() => setRingSeq(0)} aria-hidden />}
            <IconSearch size={22} />
            <input
              ref={input}
              type="search"
              aria-label={t("common.search")}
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
                aria-label={t("common.clear")}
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

function PillSection({ className, title, action, items, icon }: { className: string; title: string; action?: ReactNode; items: readonly string[]; icon?: ReactNode }) {
  if (!items.length) return null;
  return (
    <section className={className}>
      <h2 className="dk-row-title">
        <span className="dk-row-name">{title}</span>
        {action}
      </h2>
      <div className="dk-recent-list">
        {items.map((q) => (
          <button
            key={q}
            type="button"
            className="dk-search-pill"
            onClick={() => {
              clearSearchPivot();
              setSearchText(q);
            }}
          >
            {icon}
            <span>{q}</span>
          </button>
        ))}
      </div>
    </section>
  );
}

const CLOCK_ICON = (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    <circle cx="12" cy="12" r="9" />
    <path d="M12 7v5l3 2" />
  </svg>
);

const Recent = memo(function Recent() {
  const t = useT();
  const recent = useRecentSearches();
  return (
    <PillSection
      className="dk-recent"
      title={t("browse.search.recentSearchesHeading")}
      items={recent.slice(0, 8)}
      icon={CLOCK_ICON}
      action={<button type="button" className="dk-text-btn" onClick={clearRecentSearches}>{t("common.clear")}</button>}
    />
  );
});

const VibePrompts = memo(function VibePrompts() {
  const t = useT();
  const { animeEnabled } = usePrefs();
  const prompts = useMemo(
    () => (animeEnabled ? VIBE_PROMPTS : VIBE_PROMPTS.filter((p) => !p.includes("anime"))),
    [animeEnabled],
  );
  return <PillSection className="dk-vibe-prompts" title={t("browse.search.tryByVibe")} items={prompts} />;
});

function GridBlock({
  title,
  action,
  busy,
  semantic,
  as: Tag = "div",
  children,
}: {
  title: string;
  action?: ReactNode;
  busy?: boolean;
  semantic?: boolean;
  as?: "div" | "section";
  children: ReactNode;
}) {
  return (
    <Tag className="dk-grid-block">
      <h2 className="dk-row-title">
        <span className="dk-row-name">{title}</span>
        {action}
      </h2>
      <div className={semantic ? "dk-grid dk-grid-semantic" : "dk-grid"} aria-busy={busy || undefined}>
        {children}
      </div>
    </Tag>
  );
}

const Popular = memo(function Popular() {
  const t = useT();
  const items = useBrowseFeatured(useFeatured().data);
  return (
    <GridBlock title={t("browse.popular")} as="section">
      {items ? items.slice(0, 21).map((m) => <Poster key={`${m.type}:${m.id}`} item={m} />) : <PosterSkeletons count={14} />}
    </GridBlock>
  );
});

const Results = memo(function Results({ search }: { search: ReturnType<typeof useUnifiedSearch> }) {
  const t = useT();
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
    applyDisambiguation,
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
    liveFetching,
    hasViewingLimit,
  } = search;

  const typoLine = correctedTitle && (
    <p className="dk-search-correction" role="status" aria-live="polite">
      <span>{t("browse.search.showingResultsFor")} </span>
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
        onClick={applyDisambiguation}
      >
        {disambiguation.label}
      </button>
    </p>
  );

  // Interactive Rust-authoritative signals bar + 1-tap contextual refiners.
  const hasPivotChipAlready = signals.some((s) => s.kind === "pivot");
  const showSignalsBar = signals.length > 0 || !!pivot || (isSemanticMode && quickRefiners.length > 0);
  const pivotLabel = pivot ? t("browse.search.likePivot", { title: pivot.anchorTitle ?? t("browse.titleFallback") }) : "";
  const signalsBar = showSignalsBar && (
    <div className="dk-search-signals" role="group" aria-label={t("browse.search.detectedIntentAndFilters")}>
      {pivot && !hasPivotChipAlready && (
        <Tip content={t("browse.search.removeSignal", { label: pivotLabel })} side="top">
          <button
            type="button"
            className="dk-search-pill dk-signal-pill"
            data-kind="pivot"
            onClick={() => clearSearchPivot()}
          >
            <span>{pivotLabel}</span>
            <span className="dk-signal-x" aria-hidden>×</span>
          </button>
        </Tip>
      )}
      {signals.map((sig) =>
        sig.removable ? (
          <Tip key={sig.id} content={t("browse.search.removeSignal", { label: sig.label })} side="top">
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
    <div className="dk-search-relax" role="group" aria-label={t("browse.search.broaden")}>
      <span className="dk-search-relax-label">{t("browse.search.broadenLabel")}</span>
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
          <p>{t("browse.search.notWorking")}</p>
          <button type="button" className="dk-btn dk-btn-glass" onClick={refetch}>
            {t("browse.search.tryAgain")}
          </button>
        </div>
      </>
    );
  }

  const totalCount = unifiedTop.length;
  const animeBusy = allowAnime && animeLoading;
  if (!ready || (!totalCount && !people.length && (liveFetching || animeBusy))) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <GridBlock title={t("browse.search.topResults")} busy>
          <PosterSkeletons count={14} />
        </GridBlock>
      </>
    );
  }

  if (!totalCount && !people.length && !animeBusy) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <div className="dk-state">
          <h2>{t("browse.search.noMatches", { query: query || pivot?.anchorTitle || "" })}</h2>
          <p>
            {relaxations.length
              ? t("browse.search.noMatchesRelaxDesk")
              : signals.length
                ? t("browse.search.noMatchesClickPill")
                : hasViewingLimit
                  ? t("browse.viewingLimitSearchHint")
                  : t("browse.search.noMatchesTryDifferent")}
          </p>
          {hasViewingLimit && (relaxations.length > 0 || signals.length > 0) && (
            <p>{t("browse.viewingLimitSearchHint")}</p>
          )}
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
    { id: "all", label: t("browse.all"), count: totalCount },
    ...(series.length ? [{ id: "series" as const, label: t("browse.shows"), count: series.length }] : []),
    ...(movies.length ? [{ id: "movie" as const, label: t("nav.movies"), count: movies.length }] : []),
    ...(allowAnime && (animeItems.length || animeLoading) ? [{ id: "anime" as const, label: t("nav.anime"), count: animeItems.length }] : []),
    ...(people.length ? [{ id: "people" as const, label: t("browse.search.people"), count: people.length }] : []),
  ];
  const activeScope = tabs.some((tab) => tab.id === scope) ? scope : "all";

  const exactAnchor =
    intent?.kind === "exactTitle"
      ? { id: intent.anchorId, title: intent.anchorTitle }
      : intent?.kind === "fuzzyTitle"
        ? { id: intent.anchorId, title: intent.correctedTitle }
        : null;

  const scopeTabs = tabs.length > 2 && (
    <div className="dk-search-scopes" role="tablist" aria-label={t("browse.search.filterResults")}>
      {tabs.map((tab) => (
        <button
          key={tab.id}
          type="button"
          role="tab"
          aria-selected={activeScope === tab.id}
          className="dk-search-scope"
          onClick={() => setScope(tab.id)}
        >
          <span>{tab.label}</span>
          {tab.count > 0 && <span className="dk-search-scope-n tabular">{tab.count}</span>}
        </button>
      ))}
    </div>
  );

  const primaryShowsPeopleFirst = activeScope === "all" && people.length > 0 && peopleLeads;

  return (
    <div onClickCapture={(e) => (e.target as HTMLElement).closest(".dk-poster, .dk-search-person") && query && addRecentSearch(query)}>
      {typoLine}
      {disambigLine}
      {signalsBar}
      {relaxBar}
      <div className="dk-search-results">
        {activeScope === "all" && (
          <>
            {primaryShowsPeopleFirst && <PeopleStrip people={people} action={scopeTabs} />}
            {unifiedTop.length > 0 && (
              <GridBlock
                title={pivot?.anchorTitle ? t("browse.search.similarTo", { title: pivot.anchorTitle }) : t("browse.search.topResults")}
                action={!primaryShowsPeopleFirst ? scopeTabs : undefined}
                busy={liveFetching}
                semantic={isSemanticMode}
              >
                {unifiedTop.map((entry, idx) => (
                  <SearchCard key={entry.kind === "anime" ? `anime:${entry.id}` : entry.id} entry={entry} semantic={isSemanticMode} eager={idx < 14} />
                ))}
              </GridBlock>
            )}
            {people.length > 0 && !peopleLeads && <PeopleStrip people={people} action={unifiedTop.length === 0 ? scopeTabs : undefined} />}
            {neighbors.length > 0 && neighborsTitle && (
              <GridBlock
                title={neighborsTitle}
                semantic
                action={
                  exactAnchor && (
                    <button
                      type="button"
                      className="dk-text-btn"
                      onClick={() => launchSimilarSearch(exactAnchor.id, exactAnchor.title)}
                    >
                      {t("browse.search.refineSimilar")}
                    </button>
                  )
                }
              >
                {neighbors.map((entry) => (
                  <SearchCard key={`nb:${entry.id}`} entry={entry} semantic />
                ))}
              </GridBlock>
            )}
          </>
        )}
        {activeScope === "series" && series.length > 0 && (
          <GridBlock title={t("browse.shows")} action={scopeTabs} semantic={isSemanticMode}>
            {series.map((entry, idx) => (
              <SearchCard key={entry.id} entry={entry} semantic={isSemanticMode} eager={idx < 14} />
            ))}
          </GridBlock>
        )}
        {activeScope === "movie" && movies.length > 0 && (
          <GridBlock title={t("nav.movies")} action={scopeTabs} semantic={isSemanticMode}>
            {movies.map((entry, idx) => (
              <SearchCard key={entry.id} entry={entry} semantic={isSemanticMode} eager={idx < 14} />
            ))}
          </GridBlock>
        )}
        {activeScope === "anime" && (
          <GridBlock title={t("nav.anime")} action={scopeTabs} semantic={isSemanticMode}>
            {animeItems.length ? (
              animeItems.map((entry, idx) => <SearchCard key={`anime:${entry.id}`} entry={entry} semantic={isSemanticMode} eager={idx < 14} />)
            ) : (
              <PosterSkeletons count={7} />
            )}
          </GridBlock>
        )}
        {activeScope === "people" && people.length > 0 && <PeopleStrip people={people} grid action={scopeTabs} />}
      </div>
    </div>
  );
});

const SearchCard = memo(function SearchCard({ entry, semantic, eager = false }: { entry: UnifiedSearchEntry; semantic: boolean; eager?: boolean }) {
  const t = useT();
  const poster =
    entry.kind === "anime" ? (
      <AnimePoster anime={entry.anime} eager={eager} />
    ) : (
      <Poster item={entry.item} eager={eager} />
    );

  if (!semantic) return poster;

  const sub = entry.hit
    ? formatHitSubtitle(entry.hit, entry.hydrated, t)
    : entry.kind === "anime"
      ? [entry.anime.year, entry.anime.genres?.[0] ? genreLabel(entry.anime.genres[0], t) : undefined].filter(Boolean).join(" · ")
      : [entry.item.releaseInfo?.match(/\d{4}/)?.[0], entry.item.imdbRating ? `★ ${entry.item.imdbRating}` : entry.item.genres?.[0] ? genreLabel(entry.item.genres[0], t) : undefined]
          .filter(Boolean)
          .join(" · ");
  const reasons = entry.hit ? formatHitReasons(entry.hit, 2) : [];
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

const PeopleStrip = memo(function PeopleStrip({ people, grid = false, action }: { people: PersonHit[]; grid?: boolean; action?: ReactNode }) {
  const t = useT();
  const { navigate } = useNavigation();
  return (
    <section className="dk-search-people-block">
      <h2 className="dk-row-title">
        <span className="dk-row-name">{t("browse.search.people")}</span>
        {action}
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

const AnimePoster = memo(function AnimePoster({ anime, eager = false }: { anime: AnimeItem; eager?: boolean }) {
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
          keepPreviousKey={anime.id}
          alt=""
          loading={eager ? "eager" : "lazy"}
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
