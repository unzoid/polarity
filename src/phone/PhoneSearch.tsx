import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Img } from "../components/Img";
import { animeItemName, animeItemToPreview } from "../lib/anime";
import type { AnimeItem, PersonHit } from "../lib/types";
import {
  addRecentSearch,
  appendQueryToken,
  clearSearchPivot,
  formatHitReasons,
  formatHitSubtitle,
  genreLabel,
  launchSimilarSearch,
  setSearchText,
  useSearchPivot,
  useSearchText,
  useUnifiedSearch,
  VIBE_PROMPTS,
  type UnifiedSearchEntry,
} from "../lib/catalog";
import { useT } from "../lib/i18n";
import { useNavigation } from "../lib/router";
import { isSettingsOpen, openSettings, usePrefs } from "../lib/settings";
import { dismissDepth, onDismissDepth, prefersReducedMotion } from "../lib/ui";
import { initialsOf } from "../screens/Person";
import { SearchStart } from "../screens/Search";
import { IconBell, IconDownload, IconSearch, IconSettings } from "./icons";
import { Poster, PosterSkeletons, Row } from "./Rows";
import { notifications } from "./store";

/**
 * Phone Smart Search v2:
 * - Idle: recent searches, vibe prompts, and genres.
 * - Active: instant (< 5 ms) Phase A local semantic/fuzzy results via `useUnifiedSearch`,
 *   with removable Rust `signals` pills, 1-tap refiners, actionable `relaxations`, People row,
 *   semantic "why it matched" captions, and preserved "More Like <Title>" shelf.
 */
export const PhoneSearch = memo(function PhoneSearch({ active, overlayOpen = false }: { active: boolean; overlayOpen?: boolean }) {
  const t = useT();
  const text = useSearchText();
  const pivot = useSearchPivot();
  const [focused, setFocused] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const { navigate } = useNavigation();
  const { animeEnabled } = usePrefs();

  const search = useUnifiedSearch({ text, pivot });

  const wasActiveRef = useRef(false);
  const pendingFocusTimer = useRef(0);
  const latestRef = useRef({ active, overlayOpen, text, pivot });
  latestRef.current = { active, overlayOpen, text, pivot };

  const cancelPendingFocus = useCallback(() => {
    if (pendingFocusTimer.current) {
      window.clearTimeout(pendingFocusTimer.current);
      pendingFocusTimer.current = 0;
    }
  }, []);

  useEffect(() => {
    const off = onDismissDepth(() => {
      if (dismissDepth() > 0) cancelPendingFocus();
    });
    return () => {
      off();
      cancelPendingFocus();
    };
  }, [cancelPendingFocus]);

  useEffect(() => {
    const justSwitchedToSearch = active && !wasActiveRef.current;
    wasActiveRef.current = active;

    if (!active || overlayOpen) {
      cancelPendingFocus();
      if (document.activeElement === input.current) input.current?.blur();
      return;
    }

    if (!justSwitchedToSearch) return;
    if (latestRef.current.text.trim() || latestRef.current.pivot) return;

    const tryFocus = () => {
      pendingFocusTimer.current = 0;
      const cur = latestRef.current;
      if (!cur.active || cur.overlayOpen || cur.text.trim() || cur.pivot) return;
      if (dismissDepth() > 0 || isSettingsOpen()) return;
      input.current?.focus({ preventScroll: true });
    };

    if (prefersReducedMotion()) {
      if (dismissDepth() === 0 && !isSettingsOpen()) {
        input.current?.focus({ preventScroll: true });
      } else {
        pendingFocusTimer.current = window.setTimeout(tryFocus, 0);
      }
      return cancelPendingFocus;
    }
    // Wait for PhoneApp's 240ms tab slide to land so the soft keyboard doesn't resize the viewport mid-slide.
    pendingFocusTimer.current = window.setTimeout(tryFocus, 250);
    return cancelPendingFocus;
  }, [active, overlayOpen, cancelPendingFocus]);

  // Dismiss keyboard on touch-scroll only while focused (zero touchmove work while browsing results).
  useEffect(() => {
    const el = scroller.current;
    if (!focused || !el) return;
    const onTouchMove = () => {
      if (document.activeElement === input.current) input.current?.blur();
    };
    el.addEventListener("touchmove", onTouchMove, { passive: true });
    return () => el.removeEventListener("touchmove", onTouchMove);
  }, [focused]);

  const blurOnPick = useCallback(() => {
    if (document.activeElement === input.current) input.current?.blur();
  }, []);

  const vibePrompts = useMemo(
    () => (animeEnabled ? VIBE_PROMPTS : VIBE_PROMPTS.filter((p) => !p.includes("anime"))),
    [animeEnabled],
  );

  const placeholder = pivot?.anchorTitle
    ? t("browse.search.placeholderRefineShort", { title: pivot.anchorTitle })
    : t("browse.search.placeholderVibe");

  return (
    <div className="ph-tab-page ph-search">
      <div className="ph-scroll" ref={scroller}>
        <header className="ph-search-head">
          <h1>{t("nav.search")}</h1>
          <div className="ph-head-actions">
            <button type="button" className="ph-icon-btn" aria-label={t("nav.downloads")} onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
              <IconDownload size={26} />
            </button>
            <button type="button" className="ph-icon-btn" aria-label={t("nav.notifications")} onClick={() => notifications.set(true)}>
              <IconBell size={26} />
            </button>
            <button type="button" className="ph-icon-btn" aria-label={t("nav.settings")} onClick={() => openSettings()}>
              <IconSettings size={26} />
            </button>
          </div>
        </header>
        <div className="ph-search-bar" data-focused={focused || undefined}>
          <label className="ph-search-field">
            <IconSearch size={22} />
            <input
              ref={input}
              type="search"
              aria-label={t("common.search")}
              enterKeyHint="search"
              autoComplete="off"
              autoCorrect="off"
              spellCheck={false}
              placeholder={placeholder}
              value={text}
              onChange={(e) => setSearchText(e.target.value)}
              onFocus={() => setFocused(true)}
              onBlur={() => setFocused(false)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  if (search.query) addRecentSearch(search.query);
                  input.current?.blur();
                }
              }}
            />
            {(text || pivot) && (
              <button
                type="button"
                className="ph-search-clear"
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
                  <path d="M6 6l6 6M12 6l-6 6" stroke="#2d2d2d" strokeWidth="1.8" strokeLinecap="round" />
                </svg>
              </button>
            )}
          </label>
          <button
            type="button"
            className="ph-search-cancel"
            data-shown={focused || undefined}
            tabIndex={focused ? 0 : -1}
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => {
              setSearchText("");
              clearSearchPivot();
              input.current?.blur();
            }}
          >
            {t("common.cancel")}
          </button>
        </div>
        {search.hasQuery ? (
          <ResultsList search={search} onPick={blurOnPick} />
        ) : (
          <div className="ph-search-start">
            <section className="ph-vibe-prompts">
              <h2 className="t-title2">{t("browse.search.tryByVibe")}</h2>
              <div className="ph-search-chips">
                {vibePrompts.map((prompt) => (
                  <button
                    key={prompt}
                    type="button"
                    className="ph-search-chip"
                    onClick={() => {
                      clearSearchPivot();
                      setSearchText(prompt);
                    }}
                  >
                    {prompt}
                  </button>
                ))}
              </div>
            </section>
            <SearchStart />
          </div>
        )}
      </div>
    </div>
  );
});

const ResultsList = memo(function ResultsList({
  search,
  onPick,
}: {
  search: ReturnType<typeof useUnifiedSearch>;
  onPick: () => void;
}) {
  const t = useT();
  const { navigate } = useNavigation();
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

  const hasPivotChipAlready = signals.some((s) => s.kind === "pivot");
  const showSignalsBar = signals.length > 0 || !!pivot || (isSemanticMode && quickRefiners.length > 0);
  const signalsBar = showSignalsBar && (
    <div className="ph-search-chips ph-search-signals" role="group" aria-label={t("browse.search.detectedIntent")}>
      {pivot && !hasPivotChipAlready && (
        <button type="button" className="ph-search-chip" data-kind="pivot" onClick={() => clearSearchPivot()}>
          <span>{t("browse.search.likePivot", { title: pivot.anchorTitle ?? t("browse.titleFallback") })}</span>
          <span aria-hidden>×</span>
        </button>
      )}
      {signals.map((sig) =>
        sig.removable ? (
          <button
            key={sig.id}
            type="button"
            className="ph-search-chip"
            data-kind={sig.kind}
            onClick={() => dismissSignal(sig.id)}
          >
            <span>{sig.label}</span>
            <span aria-hidden>×</span>
          </button>
        ) : (
          <span key={sig.id} className="ph-search-chip" data-kind={sig.kind}>
            {sig.label}
          </span>
        ),
      )}
      {isSemanticMode &&
        quickRefiners.map((r) => (
          <button
            key={r.id}
            type="button"
            className="ph-search-chip ph-refiner-chip"
            onClick={() => setSearchText(appendQueryToken(query, r.append))}
          >
            {r.label}
          </button>
        ))}
    </div>
  );

  const typoLine = correctedTitle && (
    <p className="ph-search-correction" role="status">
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
    <p className="ph-search-correction" role="status">
      <button type="button" onClick={applyDisambiguation}>
        {disambiguation.label}
      </button>
    </p>
  );

  if (isError && !unifiedTop.length && !people.length) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <div className="ph-search-state">
          <p>{t("browse.search.notWorking")}</p>
          <button type="button" className="ph-btn ph-btn-glass" onClick={refetch}>
            {t("browse.search.tryAgain")}
          </button>
        </div>
      </>
    );
  }

  if (!ready || (!unifiedTop.length && !people.length && liveFetching)) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <div className="ph-rows ph-results" aria-busy>
          <Row title={t("browse.search.topResults")}>
            <PosterSkeletons />
          </Row>
        </div>
      </>
    );
  }

  const showingAnimeLoading = allowAnime && animeLoading && !isSemanticMode;
  const nothing = !unifiedTop.length && !people.length && !showingAnimeLoading && !liveFetching;
  if (nothing) {
    return (
      <>
        {typoLine}
        {signalsBar}
        <div className="ph-search-state">
          <h2>{t("browse.search.noMatches", { query: query || pivot?.anchorTitle || "" })}</h2>
          <p>
            {relaxations.length
              ? t("browse.search.noMatchesRelaxPhone")
              : hasViewingLimit
                ? t("browse.viewingLimitSearchHint")
                : t("browse.search.noMatchesTryPhone")}
          </p>
          {hasViewingLimit && relaxations.length > 0 && (
            <p>{t("browse.viewingLimitSearchHint")}</p>
          )}
          {relaxations.length > 0 && (
            <div className="ph-search-chips ph-search-chips-center">
              {relaxations.map((rel) => (
                <button
                  key={rel.dropSignalId}
                  type="button"
                  className="ph-search-chip"
                  data-kind="relax"
                  onClick={() => applyRelaxation(rel.dropSignalId)}
                >
                  {rel.label}
                </button>
              ))}
            </div>
          )}
        </div>
      </>
    );
  }

  const exactAnchor =
    intent?.kind === "exactTitle"
      ? { id: intent.anchorId, title: intent.anchorTitle }
      : intent?.kind === "fuzzyTitle"
        ? { id: intent.anchorId, title: intent.correctedTitle }
        : null;

  const peopleRow = people.length > 0 && (
    <Row title={t("browse.search.people")}>
      {people.slice(0, 12).map((p: PersonHit) => (
        <button
          key={p.id}
          type="button"
          className="ph-search-person"
          onClick={() => {
            onPick();
            if (query) addRecentSearch(query);
            navigate({ name: "person", id: p.id, title: p.name });
          }}
        >
          <span className="ph-search-person-photo">
            {p.photo ? <Img src={p.photo} alt="" loading="lazy" decoding="async" /> : <span aria-hidden>{initialsOf(p.name)}</span>}
          </span>
          <span className="ph-search-person-name">{p.name}</span>
          {p.knownFor && <span className="ph-search-person-role">{p.knownFor}</span>}
        </button>
      ))}
    </Row>
  );

  return (
    <div
      className="ph-rows ph-results"
      onClickCapture={(e) => {
        if ((e.target as HTMLElement).closest(".ph-poster")) {
          onPick();
          if (query) addRecentSearch(query);
        }
      }}
    >
      {typoLine}
      {disambigLine}
      {signalsBar}
      {relaxations.length > 0 && unifiedTop.length < 6 && (
        <div className="ph-search-chips ph-search-signals">
          {relaxations.map((rel) => (
            <button
              key={rel.dropSignalId}
              type="button"
              className="ph-search-chip"
              data-kind="relax"
              onClick={() => applyRelaxation(rel.dropSignalId)}
            >
              {rel.label}
            </button>
          ))}
        </div>
      )}
      {peopleLeads && peopleRow}
      {unifiedTop.length > 0 && (
        <Row title={pivot?.anchorTitle ? t("browse.search.similarTo", { title: pivot.anchorTitle }) : t("browse.search.topResults")}>
          {unifiedTop.slice(0, 18).map((entry) => (
            <PhoneSearchCard key={entry.kind === "anime" ? `anime:${entry.id}` : entry.id} entry={entry} semantic={isSemanticMode} />
          ))}
        </Row>
      )}
      {!peopleLeads && peopleRow}
      {series.length > 0 && !isSemanticMode && (
        <Row title={t("browse.shows")}>
          {series.map((entry) => (
            <PhoneSearchCard key={entry.id} entry={entry} semantic={false} />
          ))}
        </Row>
      )}
      {movies.length > 0 && !isSemanticMode && (
        <Row title={t("nav.movies")}>
          {movies.map((entry) => (
            <PhoneSearchCard key={entry.id} entry={entry} semantic={false} />
          ))}
        </Row>
      )}
      {allowAnime && (animeLoading || animeItems.length > 0) && !isSemanticMode && (
        <Row title={t("nav.anime")}>
          {animeItems.length ? animeItems.map((entry) => <PhoneSearchCard key={`anime:${entry.id}`} entry={entry} semantic={false} />) : <PosterSkeletons />}
        </Row>
      )}
      {neighbors.length > 0 && neighborsTitle && (
        <Row
          title={neighborsTitle}
          onMore={exactAnchor ? () => launchSimilarSearch(exactAnchor.id, exactAnchor.title) : undefined}
        >
          {neighbors.map((entry) => (
            <PhoneSearchCard key={`nb:${entry.id}`} entry={entry} semantic />
          ))}
        </Row>
      )}
    </div>
  );
});

const PhoneSearchCard = memo(function PhoneSearchCard({
  entry,
  semantic,
}: {
  entry: UnifiedSearchEntry;
  semantic: boolean;
}) {
  const t = useT();
  const poster =
    entry.kind === "anime" ? <AnimePoster card={entry.anime} /> : <Poster item={entry.item} />;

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
    <div className="ph-search-card">
      {poster}
      <div className="ph-search-meta">
        <span className="ph-search-meta-title">{title}</span>
        {sub && <span className="ph-search-meta-sub">{sub}</span>}
        {reasons.length > 0 && <span className="ph-search-meta-tags">{reasons.join(" · ")}</span>}
      </div>
    </div>
  );
});

/** An anime result as a poster; opens directly in the unified title sheet. */
const AnimePoster = memo(function AnimePoster({ card }: { card: AnimeItem }) {
  const { navigate } = useNavigation();
  const { animeTitles } = usePrefs();
  const name = animeItemName(card, animeTitles);
  const onClick = useCallback(
    () => navigate({ name: "detail", type: card.type, id: card.id, preview: animeItemToPreview(card, animeTitles), season: card.seasonHint }),
    [navigate, card, animeTitles],
  );
  return (
    <button type="button" className="ph-poster" data-origin="4" aria-label={name} onClick={onClick}>
      {card.poster ? <Img src={card.poster} alt="" loading="lazy" decoding="async" /> : <span className="ph-poster-name">{name}</span>}
    </button>
  );
});
