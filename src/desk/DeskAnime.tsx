import "../styles/anime.css";
import { memo, Suspense, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { Star } from "../components/icons";
import { Img } from "../components/Img";
import {
  AnimeMatureCover, airingTimeLabel, animeFormatLabel, animeGenreLabel, animeItemFacts,
  shortCountdown, useAnimeCardData, useAnimeHub, useOpenAnimeItem,
  type AnimeCardShape, type AnimeShelfSpec,
} from "../components/shared/browseAnime";
import { DeskLandscapeCardView, HeroBrand, HeroSlideArt } from "../components/shared/browseHome";
import { ChipCaret, tintToStyle } from "../components/shared/browseSection";
import { ANIME_GENRES, animeItemName, animeItemToPreview, untilAiring, useAnimeGenreShelf } from "../lib/anime";
import { joinFacts } from "../lib/format";
import { useLocale, useT } from "../lib/i18n";
import { useNavigation } from "../lib/router";
import { usePref } from "../lib/settings";
import type { AnimeItem } from "../lib/types";
import { dismissDepth, lazyNamed, prefersReducedMotion, sizedArt, useNearViewport, useOffscreenMark } from "../lib/ui";
import { IconPlay } from "../phone/icons";
import { useArtTint } from "../phone/tint";
import { TopBar } from "./Bar";
import type { Chrome } from "./Nav";
import { LandscapeSkeletons, Row } from "./Rows";

export { useOpenAnimeItem };
const ListDialog = lazyNamed(() => import("./ListDialog"), "ListDialog");
const ADVANCE_MS = 9000;
const BILLBOARD_BLOCKERS = ".dk-layer, .dk-pushed, .player-layer, .t3s, .ph-sources-overlay, .ph-play-pending, .dk-cmd-panel, .dk-pick-dlg, .dk-list";

export const DeskAnime = memo(function DeskAnime({ chrome }: { chrome: Chrome }) {
  const t = useT();
  const scroller = useRef<HTMLDivElement>(null), hub = useAnimeHub("desk"), animeTitles = usePref("animeTitles"), { navigate } = useNavigation();
  const [shown, setShown] = useState(0), [choosingGenre, setChoosingGenre] = useState(false), [everChoseGenre, setEverChoseGenre] = useState(false);
  if (choosingGenre && !everChoseGenre) setEverChoseGenre(true);
  const currentHero = hub.heroSlides[Math.min(shown, Math.max(0, hub.heroSlides.length - 1))];
  const tint = useArtTint(currentHero ? sizedArt(currentHero.background ?? currentHero.poster, "w300") : undefined);
  const tintStyle = useMemo<CSSProperties | undefined>(() => tintToStyle(tint), [tint]);
  const genreOptions = useMemo(() => ANIME_GENRES.map((g) => ({ id: g, label: animeGenreLabel(t, g) })), [t]);

  if (hub.isError && !hub.data) {
    return (
      <div className="dk-page dk-home dk-anime">
        {chrome === "tabs" && <TopBar logo title={t("anime.title")} scroller={scroller} />}
        <div className="dk-scroll" ref={scroller}>
          <div className="dk-state">
            <h2>{t("anime.loadErrorTitle")}</h2><p>{t("anime.loadErrorBody")}</p>
            <button type="button" className="dk-btn dk-btn-glass" onClick={() => void hub.refetch()}>{t("anime.tryAgain")}</button>
          </div>
        </div>
      </div>
    );
  }
  const navButtons = (
    <>
      <button type="button" className={chrome === "nav" ? "dk-chip dk-head-genres" : "dk-chip"} onClick={() => setChoosingGenre(true)}>{t("browse.genres")}<ChipCaret /></button>
      <button type="button" className="dk-chip" onClick={() => navigate({ name: "anime-schedule" })}>{t("anime.schedule")}</button>
      <button type="button" className="dk-chip" onClick={() => navigate({ name: "anime-browse" })}>{t("anime.browseAllButton")}</button>
    </>
  );
  return (
    <div className="dk-page dk-home dk-anime">
      {chrome === "tabs" && <TopBar logo title={t("anime.title")} scroller={scroller} tint={tintStyle} />}
      <div className="dk-scroll" ref={scroller}>
        <div className="dk-tint" style={tintStyle} aria-hidden />
        {chrome === "nav" ? <div className="dk-head"><h1 className="dk-head-name">{t("anime.title")}</h1>{navButtons}</div> : <nav className="dk-chips" aria-label={t("anime.browseAria")}>{navButtons}</nav>}
        {hub.hasHero && (hub.heroSlides.length ? <AnimeBillboard slides={hub.heroSlides} titlePref={animeTitles} onShown={setShown} /> : !hub.data ? <div className="dk-billboard dk-skeleton" aria-hidden /> : null)}
        <DeskAnimeShelves on={hub.on} showToday={hub.showToday} todayData={hub.today.data} todayAt={hub.todayAt} showGenres={hub.showGenres} />
      </div>
      {everChoseGenre && (
        <Suspense fallback={null}>
          <ListDialog open={choosingGenre} label={t("browse.genres")} options={genreOptions} onPick={(g) => { setChoosingGenre(false); navigate({ name: "anime-browse", genre: String(g) }); }} onClose={() => setChoosingGenre(false)} />
        </Suspense>
      )}
    </div>
  );
});

const DeskAnimeShelves = memo(function DeskAnimeShelves({ on, showToday, todayData, todayAt, showGenres }: {
  on: AnimeShelfSpec[]; showToday: boolean; todayData?: AnimeItem[]; todayAt: number; showGenres: boolean;
}) {
  const t = useT();
  const { navigate } = useNavigation();
  const todayRow = showToday && (
    <Row key="today" title={t("anime.airingToday")} className="dk-row-air" onMore={() => navigate({ name: "anime-schedule" })}>
      {todayData ? todayData.map((item) => <DeskAiringCard key={item.id} item={item} />) : Array.from({ length: 5 }, (_, i) => <span key={i} className="dk-air dk-air-sk dk-skeleton" aria-hidden />)}
    </Row>
  );
  return (
    <div className="dk-rows">
      {on.map((s, i) => [i === todayAt && todayRow, <DeskAnimeShelf key={s.id} title={s.title} shape={s.shape} items={s.items} label={s.label} onMore={() => navigate(s.to)} />])}
      {todayAt === on.length && todayRow}
      {showGenres && ANIME_GENRES.slice(0, 8).map((g, i) => <DeskAnimeGenreShelf key={g} genre={g} shape={i % 2 === 0 ? "landscape" : "poster"} />)}
    </div>
  );
});

const AnimeBillboard = memo(function AnimeBillboard({
  slides,
  titlePref,
  onShown,
}: {
  slides: AnimeItem[];
  titlePref: "romaji" | "english" | "native";
  onShown: (i: number) => void;
}) {
  const cardRef = useRef<HTMLDivElement>(null);
  const [{ index, prev }, setState] = useState({ index: 0, prev: -1 });
  const go = useCallback((step: 1 | -1) => setState((s) => ({ index: (s.index + step + slides.length) % slides.length, prev: s.index })), [slides.length]);
  useEffect(() => onShown(index), [index, onShown]);

  const hovered = useRef(false);
  useEffect(() => {
    if (slides.length < 2 || prefersReducedMotion()) return;
    const el = cardRef.current;
    let visible = true;
    let timer = 0;
    const stop = () => {
      if (timer) {
        window.clearInterval(timer);
        timer = 0;
      }
    };
    const start = () => {
      if (timer || document.hidden || !visible) return;
      timer = window.setInterval(() => {
        const page = cardRef.current?.closest<HTMLElement>(".dk-tab-page");
        const free =
          !hovered.current &&
          !document.hidden &&
          page?.dataset.active === "true" &&
          dismissDepth() === 0 &&
          !document.querySelector(BILLBOARD_BLOCKERS);
        if (free) go(1);
      }, ADVANCE_MS);
    };
    const onVis = () => (document.hidden ? stop() : start());
    const io =
      el && typeof IntersectionObserver !== "undefined"
        ? new IntersectionObserver(([e]) => {
            visible = !!e?.isIntersecting;
            if (visible) start();
            else stop();
          })
        : null;
    if (el && io) io.observe(el);
    document.addEventListener("visibilitychange", onVis);
    start();
    return () => {
      stop();
      io?.disconnect();
      document.removeEventListener("visibilitychange", onVis);
    };
  }, [slides.length, go]);

  const t = useT();
  const slide = slides[Math.min(index, slides.length - 1)];
  const prevSlide = prev >= 0 ? slides[prev] : undefined;
  const { navigate } = useNavigation();
  const animeCardCountdown = usePref("animeCardCountdown");
  const name = animeItemName(slide, titlePref);
  const open = () => navigate({ name: "detail", type: slide.type, id: slide.id, preview: animeItemToPreview(slide, titlePref), season: slide.seasonHint });
  const airing = animeCardCountdown ? slide.airing : undefined;
  const airingText = airing
    ? (airing.episode
      ? t("anime.sched.episodeInCountdown", { episode: airing.episode, time: shortCountdown(untilAiring(airing.airingAt), t) })
      : t("anime.sched.inCountdown", { time: shortCountdown(untilAiring(airing.airingAt), t) }))
    : undefined;
  const line = joinFacts([
    slide.seasonLabel,
    animeFormatLabel(t, slide.format),
    ...(slide.genres ?? []).slice(0, 2).map((g) => animeGenreLabel(t, g)),
    slide.year,
    airingText,
  ]);

  return (
    <div
      ref={cardRef}
      className="dk-billboard scheme-dark"
      data-origin="12"
      role="button"
      tabIndex={0}
      aria-label={name}
      aria-roledescription="carousel"
      onClick={(e) => e.currentTarget.contains(e.target as Node) && open()}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter") open();
        if (e.key === "ArrowRight") go(1);
        if (e.key === "ArrowLeft") go(-1);
      }}
      onPointerEnter={() => { hovered.current = true; }}
      onPointerLeave={() => { hovered.current = false; }}
    >
      <div className="dk-bb-window">
        <HeroSlideArt className="dk-bb-art" key={`${index}:${slide.id}`} item={slide} entering={prev >= 0} />
        {prevSlide && <HeroSlideArt className="dk-bb-art" key={`${prev}:${prevSlide.id}`} item={prevSlide} under />}
      </div>
      <div className="dk-bb-shade" aria-hidden />
      <div className="dk-bb-body" key={slide.id}>
        <HeroBrand logo={slide.logo} name={name} logoClass="dk-bb-logo" nameClass="dk-bb-name" />
        {line && <p className="dk-bb-line tabular">{line}</p>}
        {slide.description && <p className="dk-bb-desc">{slide.description}</p>}
        <div className="dk-bb-actions">
          <button type="button" className="dk-btn dk-btn-white" onClick={(e) => { e.stopPropagation(); open(); }}><IconPlay size={22} />{t("anime.watchNow")}</button>
        </div>
      </div>
    </div>
  );
});

const DeskAnimeShelf = memo(function DeskAnimeShelf({ title, shape, items, label, onMore }: { title: string; shape: AnimeCardShape; items?: AnimeItem[]; label?: (a: AnimeItem) => string | undefined; onMore: () => void }) {
  const animeCardTitles = usePref("animeCardTitles");
  if (items && !items.length) return null;
  return (
    <Row title={title} shape={shape} className={shape === "poster" && animeCardTitles ? "dk-row-acards" : undefined} onMore={onMore}>
      {items
        ? items.map((item) => (shape === "landscape" ? <DeskAnimeLandscapeCard key={item.id} item={item} kicker={label?.(item)} /> : <DeskAnimePosterCard key={item.id} item={item} kicker={label?.(item)} />))
        : shape === "landscape" ? <LandscapeSkeletons /> : Array.from({ length: 8 }, (_, i) => (
          <span key={i} className="dk-acard dk-acard-sk" aria-hidden>
            <span className="dk-poster dk-skeleton" />
            {animeCardTitles && <span className="dk-acard-cap"><span className="dk-acard-sk-line dk-skeleton" /><span className="dk-acard-sk-line dk-acard-sk-short dk-skeleton" /></span>}
          </span>
        ))}
    </Row>
  );
});

const DeskAnimeGenreShelf = memo(function DeskAnimeGenreShelf({ genre, shape }: { genre: string; shape: AnimeCardShape }) {
  const t = useT();
  const [ref, near] = useNearViewport<HTMLDivElement>(false);
  const { data } = useAnimeGenreShelf(genre, near);
  useOffscreenMark(ref, !data);
  const { navigate } = useNavigation();
  const onMore = useCallback(() => navigate({ name: "anime-browse", genre }), [navigate, genre]);
  return (
    <div ref={ref} className="dk-row-slot" data-shape={shape}>
      <DeskAnimeShelf title={animeGenreLabel(t, genre)} shape={shape} items={data} onMore={onMore} />
    </div>
  );
});

export const DeskAnimePosterCard = memo(function DeskAnimePosterCard({ item, kicker }: { item: AnimeItem; kicker?: string }) {
  const t = useT();
  const { prefs, name, score, airing, open, hidden, blur } = useAnimeCardData(item, "poster"), [failed, setFailed] = useState(false);
  if (hidden) return null;
  const secondary = kicker ?? item.seasonLabel ?? (airing
    ? (airing.episode
      ? t("anime.sched.epCountdown", { episode: airing.episode, time: shortCountdown(untilAiring(airing.airingAt), t) })
      : shortCountdown(untilAiring(airing.airingAt), t))
    : [item.year, item.genres?.[0] ? animeGenreLabel(t, item.genres[0]) : undefined].filter(Boolean).join(" · ") || animeItemFacts(item, t));
  return (
    <button type="button" className="dk-acard" aria-label={name} {...open}>
      <span className="dk-poster dk-acard-art scheme-dark" data-origin="4">
        {!failed && item.poster ? <Img src={item.poster} alt="" loading="lazy" decoding="async" draggable={false} onFail={() => setFailed(true)} /> : <span className="dk-poster-name">{name}</span>}
        {blur && <AnimeMatureCover />}
        {!prefs.animeCardTitles && score && <span className="dk-acard-score tabular" title={t("anime.scoreTitle")}><Star size={10} />{score}</span>}
      </span>
      {prefs.animeCardTitles && (
        <span className="dk-acard-cap">
          <span className="dk-acard-title">{name}</span>
          {(score || secondary) && (
            <span className="dk-acard-meta tabular">
              {score && <span className="dk-acard-meta-score"><Star size={10} />{score}</span>}
              {score && secondary && <span aria-hidden>·</span>}
              {secondary && <span className="dk-acard-meta-text">{secondary}</span>}
            </span>
          )}
        </span>
      )}
    </button>
  );
});

const DeskAnimeLandscapeCard = memo(function DeskAnimeLandscapeCard({ item, kicker }: { item: AnimeItem; kicker?: string }) {
  const t = useT();
  const { name, score, airing, open, art, artFallbacks, hidden, blur } = useAnimeCardData(item, "landscape");
  if (hidden) return null;
  const sub = [
    item.seasonLabel,
    score ? `★ ${score}` : undefined,
    kicker ?? (airing ? t("anime.sched.inCountdown", { time: shortCountdown(untilAiring(airing.airingAt), t) }) : item.year),
    item.genres?.[0] ? animeGenreLabel(t, item.genres[0]) : undefined,
  ].filter(Boolean).join(" · ");
  return <DeskLandscapeCardView name={name} bg={art} fallbacks={artFallbacks} logo={item.logo} logos={item.logos} sub={sub} overlay={blur && <AnimeMatureCover />} handlers={open} />;
});

const DeskAiringCard = memo(function DeskAiringCard({ item }: { item: AnimeItem }) {
  const t = useT();
  const { locale } = useLocale();
  const { name, score, open, hidden, blur } = useAnimeCardData(item, "poster"), [failed, setFailed] = useState(false);
  if (hidden) return null;
  const delta = item.airing ? untilAiring(item.airing.airingAt) : 0, badge = airingTimeLabel(item, t, locale);
  const sub = [animeFormatLabel(t, item.format), ...(item.genres ?? []).slice(0, 2).map((g) => animeGenreLabel(t, g))].filter(Boolean).join(" · ");
  return (
    <button type="button" className="dk-air" aria-label={`${name} — ${badge}`} {...open}>
      <span className="dk-air-thumb scheme-dark" data-origin="7">
        {!failed && item.poster ? <Img src={item.poster} alt="" loading="lazy" decoding="async" draggable={false} onFail={() => setFailed(true)} /> : <span className="dk-air-thumb-fallback">{name.slice(0, 2)}</span>}
        {blur && <AnimeMatureCover />}
      </span>
      <span className="dk-air-body">
        <span className="dk-air-top tabular"><span className="dk-air-time" data-soon={(delta > 0 && delta <= 6 * 3600) || undefined}>{badge}</span>{score && <span className="dk-air-score"><Star size={10} />{score}</span>}</span>
        <span className="dk-air-title">{name}</span>
        {sub && <span className="dk-air-sub">{sub}</span>}
      </span>
    </button>
  );
});
