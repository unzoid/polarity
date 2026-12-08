import "./pickForMe.css";
import { useQueryClient } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Img } from "../components/Img";
import { ChevronDown, Shuffle, Star } from "../components/icons";
import { useT } from "../lib/i18n";
import { factsOf, usePlaylists, useTitleFacts, watchedFraction, yearOf } from "../lib/library";
import {
  closePickForMe,
  createPickDeck,
  DEFAULT_PICK_FILTERS,
  filterPickCandidates,
  parseRuntimeMinutes,
  PICK_LENGTH_OPTIONS,
  resolvePickPool,
  usePickForMeState,
  watchedIdSet,
  type PickCandidate,
  type PickDeck,
  type PickFilters,
  type PickSource,
  type PickType,
} from "../lib/library/picker";
import { keys, useLibrary, useWatchHistory } from "../lib/net";
import { useNavigation } from "../lib/router";
import { isSettingsOpen } from "../lib/settings";
import type { Meta, MetaPreview } from "../lib/types";
import { sizedArt, useLayer } from "../lib/ui";
import { IconClose, IconTrailer } from "../phone/icons";

const SOURCE_VALUES: readonly PickSource[] = ["unwatched", "saved", "playlist"];
const TYPE_VALUES: readonly PickType[] = ["all", "movie", "series"];

interface DeckView {
  pick: PickCandidate | null;
  position: number;
  size: number;
  cycle: number;
  skips: number;
  transitionTick: number;
}

function snapshotDeck(deck: PickDeck<PickCandidate>, transitionTick: number): DeckView {
  return {
    pick: deck.current(),
    position: deck.position(),
    size: deck.size,
    cycle: deck.cycle(),
    skips: deck.skips(),
    transitionTick,
  };
}

export interface PickForMeDialogProps {
  /** Optional deterministic RNG for tests. */
  rng?: () => number;
}

/**
 * Refined monochrome "Pick For Me" modal dialog that helps users pick a title
 * from their own Unwatched list, My List, or Playlists in seconds without repeats.
 */
export const PickForMeDialog = memo(function PickForMeDialog({ rng }: PickForMeDialogProps = {}) {
  const { open, preset, session } = usePickForMeState();
  if (!open) return null;
  return <PickForMeContent preset={preset} session={session} rng={rng} />;
});

function PickForMeContent({
  preset,
  session,
  rng,
}: {
  preset: Partial<PickFilters> | null;
  session: number;
  rng?: () => number;
}) {
  const t = useT();
  const rootRef = useRef<HTMLDivElement>(null);
  const pickAnotherRef = useRef<HTMLButtonElement>(null);
  const qc = useQueryClient();
  const { navigate, tab } = useNavigation();
  const { data: saved = [] } = useLibrary();
  const { data: history = [] } = useWatchHistory();
  const playlists = usePlaylists();

  const [filters, setFilters] = useState<PickFilters>(() => ({
    ...DEFAULT_PICK_FILTERS,
    ...preset,
  }));

  const initialSession = useRef(session);
  useEffect(() => {
    if (initialSession.current === session) return;
    initialSession.current = session;
    setFilters({ ...DEFAULT_PICK_FILTERS, ...preset });
  }, [preset, session]);

  useLayer(rootRef, true, closePickForMe);

  // Keep playlist selection valid when Playlist source is active.
  const activePlaylistId = useMemo(() => {
    if (filters.source !== "playlist" || !playlists.length) return undefined;
    if (filters.playlistId && playlists.some((p) => p.id === filters.playlistId)) {
      return filters.playlistId;
    }
    return playlists[0].id;
  }, [filters.source, filters.playlistId, playlists]);

  const effectiveFilters = useMemo<PickFilters>(
    () => (filters.source === "playlist" ? { ...filters, playlistId: activePlaylistId } : filters),
    [filters, activePlaylistId],
  );

  const rawPool = useMemo(
    () =>
      resolvePickPool({
        source: effectiveFilters.source,
        playlistId: effectiveFilters.playlistId,
        saved,
        playlists,
      }),
    [effectiveFilters.source, effectiveFilters.playlistId, saved, playlists],
  );

  const factRefs = useMemo(
    () => rawPool.map((c) => ({ id: c.id, type: c.type })),
    [rawPool],
  );
  const loadedFacts = useTitleFacts(factRefs, true);
  const facts = useMemo(() => {
    const merged = new Map(loadedFacts);
    for (let i = 0; i < rawPool.length; i++) {
      const item = rawPool[i];
      const cached = qc.getQueryData<Meta>(keys.meta(item.type, item.id));
      if (!cached) continue;
      const existing = merged.get(item.id);
      if (!existing || existing.year === undefined || (item.type === "series" && existing.lastEpisode === undefined)) {
        const derived = factsOf(cached);
        merged.set(
          item.id,
          existing ? { ...existing, ...derived, genres: derived.genres.length ? derived.genres : existing.genres } : derived,
        );
      }
    }
    return merged;
  }, [loadedFacts, rawPool, qc]);

  const watchedIds = useMemo(() => watchedIdSet(history, watchedFraction(), facts), [history, facts]);

  const runtimesById = useMemo(() => {
    const out = new Map<string, number>();
    for (let i = 0; i < rawPool.length; i++) {
      const item = rawPool[i];
      const cached = qc.getQueryData<Meta>(keys.meta(item.type, item.id));
      const mins = parseRuntimeMinutes(cached?.runtime) ?? loadedFacts.get(item.id)?.runtimeMinutes;
      if (mins !== undefined) out.set(item.id, mins);
    }
    for (let i = 0; i < history.length; i++) {
      const p = history[i];
      if (p.type === "movie" && p.duration > 0 && !out.has(p.metaId)) {
        const mins = Math.round(p.duration / 60);
        if (mins > 0) out.set(p.metaId, mins);
      }
    }
    return out;
  }, [rawPool, history, qc, loadedFacts]);

  const candidates = useMemo(
    () => filterPickCandidates(rawPool, effectiveFilters, watchedIds, runtimesById),
    [rawPool, effectiveFilters, watchedIds, runtimesById],
  );

  const poolKey = useMemo(
    () =>
      `${effectiveFilters.source}|${effectiveFilters.playlistId ?? ""}|${effectiveFilters.type}|${effectiveFilters.maxMinutes ?? ""}|${candidates.map((c) => c.id).join("\0")}`,
    [effectiveFilters, candidates],
  );

  const buildDeck = useCallback(() => {
    const maxMins = effectiveFilters.maxMinutes ?? null;
    const weightOf = maxMins
      ? (item: PickCandidate) => {
          const mins = runtimesById.get(item.id);
          return mins !== undefined && mins <= maxMins ? 2.4 : 1;
        }
      : undefined;
    return createPickDeck(candidates, rng ?? Math.random, weightOf);
  }, [candidates, effectiveFilters.maxMinutes, rng, runtimesById]);

  const deckRef = useRef<PickDeck<PickCandidate> | null>(null);
  if (!deckRef.current) {
    deckRef.current = buildDeck();
  }
  const [view, setView] = useState<DeckView>(() => snapshotDeck(deckRef.current!, 0));
  const lastPoolKey = useRef(poolKey);

  useEffect(() => {
    if (lastPoolKey.current === poolKey) return;
    lastPoolKey.current = poolKey;
    const nextDeck = buildDeck();
    deckRef.current = nextDeck;
    const nextSnap = snapshotDeck(nextDeck, 0);
    setView((prev) => ({ ...nextSnap, transitionTick: prev.transitionTick + 1 }));
  }, [poolKey, buildDeck]);

  const pickAnother = useCallback(() => {
    const deck = deckRef.current;
    if (!deck || deck.size <= 1) return;
    deck.next();
    const nextSnap = snapshotDeck(deck, 0);
    setView((prev) => ({ ...nextSnap, transitionTick: prev.transitionTick + 1 }));
  }, []);

  const currentPick = view.pick;
  const cachedMeta = currentPick ? qc.getQueryData<Meta>(keys.meta(currentPick.type, currentPick.id)) : undefined;
  const currentFacts = currentPick ? facts.get(currentPick.id) : undefined;
  const displayYear = currentFacts?.year ?? currentPick?.year ?? yearOf(cachedMeta?.releaseInfo ?? currentPick?.releaseInfo);
  const displayRating =
    currentFacts?.rating ??
    currentPick?.rating ??
    (cachedMeta?.imdbRating ? Number.parseFloat(cachedMeta.imdbRating) : undefined);
  const displayScore =
    typeof displayRating === "number" && Number.isFinite(displayRating) && displayRating > 0
      ? displayRating.toFixed(1)
      : undefined;
  const rawMinutes = currentPick ? runtimesById.get(currentPick.id) : undefined;
  const displayRuntime = useMemo(() => {
    if (typeof rawMinutes !== "number" || !Number.isFinite(rawMinutes) || rawMinutes <= 0) return undefined;
    const rounded = Math.round(rawMinutes);
    const hours = Math.floor(rounded / 60);
    const minutes = rounded % 60;
    if (!hours) return t("library.pick.runtimeMinutes", { minutes });
    return minutes ? t("library.pick.runtimeHoursMinutes", { hours, minutes }) : t("library.pick.runtimeHours", { hours });
  }, [rawMinutes, t]);
  const displayGenres = (currentFacts?.genres?.length ? currentFacts.genres : cachedMeta?.genres)?.slice(0, 3);
  const posterUrl = sizedArt(currentPick?.poster ?? cachedMeta?.poster, "w342");
  const [posterFailed, setPosterFailed] = useState(false);

  useEffect(() => {
    setPosterFailed(false);
  }, [currentPick?.id, posterUrl]);

  const handleOpenTitle = useCallback(() => {
    if (!currentPick) return;
    const preview: MetaPreview = {
      id: currentPick.id,
      type: currentPick.type,
      name: currentPick.name,
      poster: currentPick.poster ?? cachedMeta?.poster,
      background: currentPick.background ?? cachedMeta?.background,
      releaseInfo: cachedMeta?.releaseInfo ?? (displayYear ? String(displayYear) : currentPick.releaseInfo),
      imdbRating: cachedMeta?.imdbRating ?? displayScore ?? currentPick.imdbRating,
      genres: displayGenres,
    };
    closePickForMe();
    navigate({ name: "detail", type: currentPick.type, id: currentPick.id, preview });
  }, [currentPick, cachedMeta, displayYear, displayScore, displayGenres, navigate]);

  const handleResetFilters = useCallback(() => {
    const hasUnwatched = saved.some((item) => !watchedIds.has(item.id));
    setFilters({
      source: hasUnwatched ? "unwatched" : "saved",
      type: "all",
      maxMinutes: null,
    });
  }, [saved, watchedIds]);

  const handleBrowseHome = useCallback(() => {
    closePickForMe();
    tab({ name: "home" });
  }, [tab]);

  // Keyboard shortcuts while open: Space / R cycles to next pick.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.metaKey || e.ctrlKey || e.altKey || isSettingsOpen()) return;
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target?.isContentEditable) return;
      const layers = document.querySelectorAll("[data-layer]");
      const topLayer = layers[layers.length - 1];
      if (topLayer && rootRef.current && !topLayer.contains(rootRef.current)) return;
      const openDialog = document.querySelector(".t3s, .dk-cmd-panel, .shud-dialog, .party-dialog, .party-link-confirm");
      if (openDialog && rootRef.current && !openDialog.contains(rootRef.current)) return;

      const isR = e.key === "r" || e.key === "R";
      const isSpace = e.key === " " || e.code === "Space";
      if (!isR && !isSpace) return;

      if (isSpace) {
        // Let Space activate focused buttons other than Pick Another itself.
        const focusedButton = target?.closest("button");
        if (focusedButton && focusedButton !== pickAnotherRef.current) return;
      }

      if (view.size <= 1) return;
      e.preventDefault();
      e.stopPropagation();
      pickAnother();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [pickAnother, view.size]);

  const canReset =
    saved.length > 0 &&
    (effectiveFilters.type !== "all" ||
      effectiveFilters.maxMinutes != null ||
      effectiveFilters.source !== "saved");

  const emptyCopy = useMemo(() => {
    if (effectiveFilters.source === "playlist" && playlists.length === 0) {
      return {
        title: t("library.pick.emptyNoPlaylistsTitle"),
        desc: t("library.pick.emptyNoPlaylistsDesc"),
      };
    }
    if (saved.length === 0 && effectiveFilters.source !== "playlist") {
      return {
        title: t("library.pick.emptyListTitle"),
        desc: t("library.pick.emptyListDesc"),
      };
    }
    if (effectiveFilters.source === "unwatched" && effectiveFilters.type === "all" && !effectiveFilters.maxMinutes) {
      return {
        title: t("library.pick.emptyAllWatchedTitle"),
        desc: t("library.pick.emptyAllWatchedDesc"),
      };
    }
    return {
      title: t("library.pick.emptyNoMatchTitle"),
      desc: t("library.pick.emptyNoMatchDesc"),
    };
  }, [effectiveFilters, playlists.length, saved.length, t]);

  const sourceLabel = (s: PickSource) =>
    s === "unwatched" ? t("library.pick.sourceUnwatched") : s === "saved" ? t("library.pick.sourceSaved") : t("library.pick.sourcePlaylist");
  const typeLabel = (ty: PickType) =>
    ty === "all" ? t("library.pick.typeAll") : ty === "movie" ? t("library.pick.typeMovies") : t("library.pick.typeShows");
  const lengthLabel = (val: number | null) =>
    val === null ? t("library.pick.lengthAny") : val === 120 ? t("library.pick.lengthUnder2h") : t("library.pick.lengthShort");

  const dialog = (
    <div
      className="dk-pick-layer"
      data-layer
    >
      <div
        className="dk-pick-scrim"
        data-testid="pick-for-me-scrim"
        onClick={closePickForMe}
        aria-hidden
      />
      <div
        ref={rootRef}
        className="dk-pick-dlg"
        role="dialog"
        aria-modal="true"
        aria-labelledby="dk-pick-title"
        data-slot="dialog-content"
        tabIndex={-1}
      >
        <header className="dk-pick-head">
          <div className="dk-pick-head-text">
            <h2 id="dk-pick-title" className="dk-pick-title">{t("library.pick.title")}</h2>
            <p className="dk-pick-subtitle">{t("library.pick.subtitle")}</p>
          </div>
          <button
            type="button"
            className="dk-pick-close"
            aria-label={t("common.close")}
            onClick={closePickForMe}
          >
            <IconClose size={18} stroke={2.1} />
          </button>
        </header>

        <div className="dk-pick-filters">
          <div className="dk-pick-filter-row">
            <div className="dk-pick-seg" role="radiogroup" aria-label={t("library.pick.sourceAria")}>
              {SOURCE_VALUES.map((val) => (
                <button
                  key={val}
                  type="button"
                  role="radio"
                  aria-checked={effectiveFilters.source === val}
                  className="dk-pick-pill"
                  onClick={() =>
                    setFilters((prev) => ({
                      ...prev,
                      source: val,
                      playlistId:
                        val === "playlist"
                          ? prev.playlistId ?? playlists[0]?.id
                          : prev.playlistId,
                    }))
                  }
                >
                  {sourceLabel(val)}
                </button>
              ))}
            </div>

            <div className="dk-pick-seg" role="radiogroup" aria-label={t("library.pick.typeAria")}>
              {TYPE_VALUES.map((val) => (
                <button
                  key={val}
                  type="button"
                  role="radio"
                  aria-checked={effectiveFilters.type === val}
                  className="dk-pick-pill"
                  onClick={() => setFilters((prev) => ({ ...prev, type: val }))}
                >
                  {typeLabel(val)}
                </button>
              ))}
            </div>
          </div>

          <div className="dk-pick-filter-row">
            <div className="dk-pick-seg" role="radiogroup" aria-label={t("library.pick.lengthAria")}>
              {PICK_LENGTH_OPTIONS.map((opt) => (
                <button
                  key={String(opt.value)}
                  type="button"
                  role="radio"
                  aria-checked={(effectiveFilters.maxMinutes ?? null) === opt.value}
                  className="dk-pick-pill"
                  onClick={() => setFilters((prev) => ({ ...prev, maxMinutes: opt.value }))}
                >
                  {lengthLabel(opt.value)}
                </button>
              ))}
            </div>

            {effectiveFilters.source === "playlist" && playlists.length > 0 && (
              <div className="dk-pick-select-wrap">
                <select
                  className="dk-pick-select"
                  aria-label={t("library.pick.playlistAria")}
                  value={activePlaylistId ?? ""}
                  onChange={(e) =>
                    setFilters((prev) => ({ ...prev, playlistId: e.target.value }))
                  }
                >
                  {playlists.map((pl) => (
                    <option key={pl.id} value={pl.id}>
                      {pl.name} ({pl.items.length})
                    </option>
                  ))}
                </select>
                <ChevronDown size={14} className="dk-pick-select-caret" />
              </div>
            )}
          </div>
        </div>

        <div className="dk-pick-card">
          {currentPick ? (
            <div
              key={`${currentPick.id}-${view.transitionTick}`}
              className="dk-pick-card-stage"
            >
              <div className="dk-pick-poster">
                {posterUrl && !posterFailed ? (
                  <Img
                    src={posterUrl}
                    alt=""
                    className="dk-pick-poster-img"
                    onFail={() => setPosterFailed(true)}
                  />
                ) : (
                  <div className="dk-pick-poster-fallback" aria-hidden>
                    <IconTrailer size={28} stroke={1.5} />
                    <span>{currentPick.name}</span>
                  </div>
                )}
              </div>

              <div className="dk-pick-body">
                <div className="dk-pick-meta-top">
                  <span className="dk-pick-counter tabular" data-testid="pick-counter">
                    {t("library.pick.counter", { position: view.position, total: view.size })}
                  </span>
                </div>

                <h3 className="dk-pick-name" data-testid="pick-title">
                  {currentPick.name}
                </h3>

                <div className="dk-pick-facts">
                  <span className="dk-pick-badge">
                    {currentPick.type === "movie" ? t("media.movie") : t("library.pick.show")}
                  </span>
                  {displayYear && <span className="tabular">{displayYear}</span>}
                  {displayRuntime && <span className="tabular">{displayRuntime}</span>}
                  {displayScore && (
                    <span className="dk-pick-score tabular" aria-label={t("library.pick.imdbAria", { score: displayScore })}>
                      <Star size={13} />
                      {displayScore}
                    </span>
                  )}
                </div>

                {displayGenres && displayGenres.length > 0 && (
                  <p className="dk-pick-genres">{displayGenres.join(" · ")}</p>
                )}

                <div className="dk-pick-actions">
                  <button
                    type="button"
                    className="dk-pick-btn dk-pick-btn-primary"
                    onClick={handleOpenTitle}
                  >
                    {t("library.pick.openTitle")}
                  </button>
                  <button
                    ref={pickAnotherRef}
                    type="button"
                    className="dk-pick-btn dk-pick-btn-secondary"
                    disabled={view.size <= 1}
                    onClick={pickAnother}
                  >
                    <Shuffle size={15} />
                    <span>{t("library.pick.pickAnother")}</span>
                    <kbd className="dk-pick-kbd" aria-hidden>{t("library.pick.spaceKey")}</kbd>
                  </button>
                </div>
              </div>
            </div>
          ) : (
            <div className="dk-pick-empty" role="status">
              <h3 className="dk-pick-empty-title">{emptyCopy.title}</h3>
              <p className="dk-pick-empty-desc">{emptyCopy.desc}</p>
              <div className="dk-pick-empty-actions">
                {canReset && (
                  <button
                    type="button"
                    className="dk-pick-btn dk-pick-btn-primary"
                    onClick={handleResetFilters}
                  >
                    {t("library.pick.resetFilters")}
                  </button>
                )}
                <button
                  type="button"
                  className={`dk-pick-btn ${canReset ? "dk-pick-btn-secondary" : "dk-pick-btn-primary"}`}
                  onClick={handleBrowseHome}
                >
                  {t("library.pick.browseHome")}
                </button>
              </div>
            </div>
          )}
        </div>

        {currentPick && (
          <footer className="dk-pick-foot">
            <div className="dk-pick-foot-left">
              <button
                type="button"
                className="dk-pick-skip-btn"
                disabled={view.size <= 1}
                onClick={pickAnother}
              >
                {t("library.pick.skipForNow")}
              </button>
              {view.skips > 0 && (
                <span className="tabular" data-testid="pick-skips">
                  {t("library.pick.skippedCount", { count: view.skips })}
                  {view.cycle > 0 ? ` · ${t("library.pick.passNumber", { pass: view.cycle + 1 })}` : ""}
                </span>
              )}
            </div>
            <div className="dk-pick-hints" aria-hidden>
              <span>{t("library.pick.hintNext")}</span>
              <span>{t("library.pick.hintClose")}</span>
            </div>
          </footer>
        )}
      </div>
    </div>
  );

  return createPortal(dialog, document.body);
}
