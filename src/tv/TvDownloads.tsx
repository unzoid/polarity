import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { Img } from "../components/Img";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { TitleHeading } from "../components/title/TitleHeading";
import { Download as DownloadIcon, Info, Pause, Play, Trash, Watched } from "../components/icons";
import { EmptyState } from "../components/ui/EmptyState";
import { useBesideAnchor } from "../components/shared/cardMenu";
import { OverallProgressBar, activeHeading, downloadFilterLabel, downloadPreview, downloadSortLabel, downloadStateLine, groupFacts, seasonName, useDownloadsModel } from "../components/shared/downloads";
import { episodeCode, formatBytes } from "../lib/format";
import { useT } from "../lib/i18n";
import { DOWNLOAD_SORTS, bytesOnDisk, downloadFraction, pauseDownload, removeDownloads, resumeDownload, watchedIds, type Download, type DownloadFilter, type DownloadTitle } from "../lib/library";
import { useNavigation } from "../lib/router";
import { detailBackdropUrl } from "../lib/ui";
import { isMenuKey } from "./menuKey";
import { useBack, useFocusTrap } from "./shell";
import { playSound } from "./sounds";
import { focusWhenReady } from "./spatial";
import { TvBackdrop } from "./TvStage";

const TV_FILTER_VALUES: readonly DownloadFilter[] = ["all", "movie", "series"];
interface Told { art?: string; kicker: string; title: string; text?: string }
interface MenuAction { label: string; icon: ReactNode; onPick: () => void; confirm?: string }
interface MenuTarget { title: string; sub?: string; anchor: HTMLElement; actions: MenuAction[] }

const epCode = (d: Download) => (d.season != null && d.episode != null ? episodeCode(d.season, d.episode) : null);

interface ToldStore {
  get: () => Told | null;
  set: (next: Told | null) => void;
  subscribe: (fn: () => void) => () => void;
}

function createToldStore(): ToldStore {
  let value: Told | null = null;
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set: (next: Told | null) => {
      if (
        value === next ||
        (value && next && value.art === next.art && value.kicker === next.kicker && value.title === next.title && value.text === next.text)
      ) {
        return;
      }
      value = next;
      listeners.forEach((l) => l());
    },
    subscribe: (fn: () => void) => {
      listeners.add(fn);
      return () => {
        listeners.delete(fn);
      };
    },
  };
}

const BACKDROP_SETTLE_MS = 200;
const BACKDROP_HELD_MS = 260;
export function TvDownloads() {
  const t = useT();
  const dl = useDownloadsModel({ allowActiveFilter: false, withSelection: false });
  const { navigate } = useNavigation();
  const toldStore = useRef<ToldStore>(undefined);
  if (!toldStore.current) toldStore.current = createToldStore();
  const setTold = useCallback((next: Told | null) => toldStore.current!.set(next), []);
  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [openKey, setOpenKey] = useState<string | null>(null);
  const opened = openKey ? dl.shownTitles.find((t) => t.key === openKey) : undefined;
  const body = useRef<HTMLDivElement>(null);
  const cancelFocus = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => cancelFocus.current?.(), []);

  const goTo = useCallback((t: Parameters<typeof downloadPreview>[0]) => navigate({ name: "detail", type: t.type, id: t.metaId, preview: downloadPreview(t) }), [navigate]);
  /** Delete, then keep focus on the page (the card that had it is gone). */
  const remove = useCallback((ids: string[]) => {
    playSound("back");
    void removeDownloads(ids).then(() => {
      cancelFocus.current?.();
      const raf = requestAnimationFrame(() => {
        cancelFocus.current = focusWhenReady(body.current);
      });
      cancelFocus.current = () => cancelAnimationFrame(raf);
    });
  }, []);

  useEffect(() => {
    if (openKey && dl.data && !opened) setOpenKey(null);
  }, [openKey, opened, dl.data]);

  const close = useCallback(() => {
    const key = openKey;
    setOpenKey(null);
    setTold(null);
    cancelFocus.current?.();
    const raf = requestAnimationFrame(() => {
      const card = body.current?.querySelector<HTMLElement>(`[data-dl-key="${CSS.escape(key ?? "")}"]`);
      if (card) card.focus({ preventScroll: false });
      else cancelFocus.current = focusWhenReady(body.current);
    });
    cancelFocus.current = () => cancelAnimationFrame(raf);
  }, [openKey, setTold]);

  if (dl.data?.length === 0) {
    return (
      <div className="tv-note">
        <h1 className="tv-heading">{t("library.downloads")}</h1>
        <EmptyState variant="tv">{t("library.dl.emptyBodyTv")}</EmptyState>
      </div>
    );
  }
  if (!dl.data) return null;

  const activeMenu = (d: Download, anchor: HTMLElement): MenuTarget => ({
    title: d.name,
    sub: epCode(d) ? `${epCode(d)}${d.episodeTitle ? ` · ${d.episodeTitle}` : ""}` : undefined,
    anchor,
    actions: [
      d.state === "downloading"
        ? { label: t("library.dl.pauseDownload"), icon: <Pause size={24} fill="currentColor" />, onPick: () => void pauseDownload(d.id) }
        : { label: d.state === "failed" ? t("library.dl.tryAgain") : t("library.dl.resumeDownload"), icon: <DownloadIcon size={24} />, onPick: () => void resumeDownload(d.id) },
      { label: d.type === "series" ? t("library.dl.tv.goToShow") : t("library.dl.tv.goToMovie"), icon: <Info size={24} />, onPick: () => goTo(d) },
      { label: t("library.dl.cancelDownload"), icon: <Trash size={24} />, confirm: t("library.dl.tv.pressAgainCancel"), onPick: () => remove([d.id]) },
    ],
  });

  const titleMenu = (title: DownloadTitle, anchor: HTMLElement): MenuTarget => {
    const ids = title.items.map((d) => d.id);
    const watchedHere = watchedIds(title.items, dl.watched);
    const series = title.type === "series";
    return {
      title: title.name,
      sub: [series ? t("library.dl.episodeCount", { count: title.items.length }) : t("library.dl.fileCount", { count: title.items.length }), formatBytes(title.bytes)].join(" · "),
      anchor,
      actions: series
        ? [
            { label: t("library.dl.tv.open"), icon: <Play size={24} fill="currentColor" />, onPick: () => setOpenKey(title.key) },
            { label: t("library.dl.tv.goToShow"), icon: <Info size={24} />, onPick: () => goTo(title) },
            ...(watchedHere.length && watchedHere.length < ids.length
              ? [{ label: t("library.dl.deleteWatchedCount", { count: watchedHere.length }), icon: <Trash size={24} />, confirm: t("library.dl.tv.pressAgainDelete"), onPick: () => remove(watchedHere) }]
              : []),
            { label: t("library.dl.deleteAll"), icon: <Trash size={24} />, confirm: t("library.dl.tv.pressAgainDeleteEpisodes", { count: ids.length }), onPick: () => remove(ids) },
          ]
        : [
            { label: t("detail.play"), icon: <Play size={24} fill="currentColor" />, onPick: () => title.items[0] && dl.play(title.items[0]) },
            { label: t("library.dl.tv.goToMovie"), icon: <Info size={24} />, onPick: () => goTo(title) },
            { label: t("library.dl.deleteDownload"), icon: <Trash size={24} />, confirm: t("library.dl.tv.pressAgainDelete"), onPick: () => remove(ids) },
          ],
    };
  };

  return (
    <div className="tv-dl" data-open={opened ? "" : undefined}>
      <DownloadsBackdrop store={toldStore.current} openedBg={opened?.background} />
      {opened ? (
        <ShowView key={opened.key} title={opened} watched={dl.watched} onBack={close} onPlay={dl.play} onDelete={remove} onTell={setTold} onMenu={setMenu} onGoTo={() => goTo(opened)} />
      ) : (
        <>
          <header className="tv-dl-head">
            <div>
              <h1 className="tv-heading">{t("library.downloads")}</h1>
              <p className="tv-dl-summary tabular">{dl.summaryLine}</p>
            </div>
            <div className="tv-dl-tools" data-nav-row>
              {TV_FILTER_VALUES.map((val) => (
                <button key={val} className="tv-dl-pill" aria-pressed={dl.filter === val} onClick={() => dl.update({ filter: val })}>{downloadFilterLabel(t, val)}</button>
              ))}
              <button
                className="tv-dl-pill tv-dl-sort"
                onClick={() => dl.update({ sort: DOWNLOAD_SORTS[(DOWNLOAD_SORTS.findIndex((s) => s.value === dl.view.sort) + 1) % DOWNLOAD_SORTS.length].value })}
              >
                <span>{t("library.dl.sortLabel")}</span> {downloadSortLabel(t, dl.view.sort)}
              </button>
            </div>
          </header>

          <div className="tv-dl-body" ref={body} data-nav-scroll="center" data-nav-memory>
            {dl.shownActive.length > 0 && (
              <section className="tv-dl-section" aria-label={t("library.dl.downloading")}>
                <div className="tv-dl-active-head">
                  <h2 className="tv-dl-section-title">{activeHeading(dl.shownActive, t)}</h2>
                  <OverallProgressBar list={dl.shownActive} className="tv-dl-bar" />
                </div>
                <div className="tv-dl-grid">
                  {dl.shownActive.map((d, i) => (
                    <Card
                      key={d.id}
                      dlKey={d.id}
                      art={d.thumbnail ?? d.background ?? d.poster}
                      fallbackBg={d.background}
                      fallbackPoster={d.poster}
                      name={d.name}
                      line={[epCode(d), downloadStateLine(d, t)].filter(Boolean).join(" · ")}
                      fraction={downloadFraction(d)}
                      state={d.state}
                      first={i === 0}
                      onFocus={() => setTold({ art: d.background, kicker: downloadStateLine(d, t), title: d.episodeTitle ? `${d.name} · ${d.episodeTitle}` : d.name, text: d.state === "failed" ? d.error : undefined })}
                      onPick={(el) => setMenu(activeMenu(d, el))}
                      onMenu={(el) => setMenu(activeMenu(d, el))}
                    />
                  ))}
                </div>
              </section>
            )}

            {dl.shownTitles.length > 0 && (
              <section className="tv-dl-section" aria-label={t("library.dl.downloaded")}>
                {dl.shownActive.length > 0 && <h2 className="tv-dl-section-title">{t("library.dl.downloaded")}</h2>}
                <div className="tv-dl-grid">
                  {dl.shownTitles.map((title, i) => {
                    const series = title.type === "series";
                    return (
                      <Card
                        key={title.key}
                        dlKey={title.key}
                        art={title.background}
                        fallbackPoster={title.poster}
                        name={title.name}
                        line={(series ? [t("library.dl.episodeCount", { count: title.items.length }), formatBytes(title.bytes)] : [title.items[0]?.quality, formatBytes(title.bytes)]).filter(Boolean).join(" · ")}
                        watched={!title.unwatched}
                        badge={series && title.unwatched ? t("library.dl.tv.newCount", { count: title.unwatched }) : undefined}
                        first={!dl.shownActive.length && i === 0}
                        onFocus={() =>
                          setTold({
                            art: title.background,
                            kicker: series
                              ? groupFacts(title.items.length, title.bytes, title.unwatched, t)
                              : [t("media.movie"), title.items[0]?.quality, formatBytes(title.bytes), title.unwatched ? null : t("library.watched")].filter(Boolean).join(" · "),
                            title: title.name,
                          })
                        }
                        onPick={() => (series ? (playSound("select"), setOpenKey(title.key)) : title.items[0] && dl.play(title.items[0]))}
                        onMenu={(el) => setMenu(titleMenu(title, el))}
                      />
                    );
                  })}
                </div>
              </section>
            )}

            {!dl.shownActive.length && !dl.shownTitles.length && (
              <p className="tv-dl-none">{dl.filter === "movie" ? t("library.dl.emptyMoviesTv") : dl.filter === "series" ? t("library.dl.emptyShowsTv") : t("library.dl.emptyAllTv")}</p>
            )}
          </div>

          <DownloadsFooter store={toldStore.current} />
        </>
      )}
      {menu && <OptionsMenu target={menu} onClose={() => setMenu(null)} />}
    </div>
  );
}

const menuProps = (onMenu: (el: HTMLElement) => void) => ({
  onKeyDown: (e: KeyboardEvent<HTMLElement>) => isMenuKey(e) && (e.preventDefault(), e.stopPropagation(), playSound("select"), onMenu(e.currentTarget)),
  onContextMenu: (e: MouseEvent<HTMLElement>) => (e.preventDefault(), onMenu(e.currentTarget)),
});

const Card = memo(function Card({
  dlKey,
  art,
  fallbackBg,
  fallbackPoster,
  name,
  line,
  watched,
  badge,
  fraction,
  state,
  first,
  onFocus,
  onPick,
  onMenu,
}: {
  dlKey: string;
  art?: string;
  fallbackBg?: string;
  fallbackPoster?: string;
  name: string;
  line: string;
  watched?: boolean;
  badge?: string;
  fraction?: number;
  state?: Download["state"];
  first: boolean;
  onFocus: () => void;
  onPick: (el: HTMLElement) => void;
  onMenu: (el: HTMLElement) => void;
}) {
  const t = useT();
  const fallbacks = useMemo(
    () => [fallbackBg, fallbackPoster].filter((f): f is string => !!f),
    [fallbackBg, fallbackPoster],
  );
  return (
    <button className="tv-dl-card" data-dl-key={dlKey} data-state={state} data-nav-default={first || undefined} aria-label={watched ? t("library.dl.tv.cardWatchedAria", { name, line }) : t("library.dl.tv.cardAria", { name, line })} onFocus={onFocus} onClick={(e) => onPick(e.currentTarget)} {...menuProps(onMenu)}>
      <span className="tv-dl-card-art">
        <Img src={art} fallbacks={fallbacks} alt="" />
        {!art && !fallbacks.length && <StillPlaceholder />}
        {badge && <span className="tv-dl-badge">{badge}</span>}
        {watched && <span className="tv-dl-watched" aria-label={t("library.watched")}><Watched size={20} /></span>}
        {fraction != null && <span className="tv-dl-progress" aria-hidden><span style={{ transform: `scaleX(${fraction})` }} /></span>}
      </span>
      <span className="tv-dl-card-name">{name}</span>
      <span className="tv-dl-card-line tabular">{line}</span>
    </button>
  );
});

/** Debounced backdrop subscriber: ignores intermediate cards during held D-pad sweeps. */
function DownloadsBackdrop({ store, openedBg }: { store: ToldStore; openedBg?: string }) {
  const told = useSyncExternalStore(store.subscribe, store.get, store.get);
  const rawArt = openedBg ?? told?.art ?? undefined;
  const [settledArt, setSettledArt] = useState(rawArt);
  const firstRef = useRef(true);
  useEffect(() => {
    if (openedBg || firstRef.current) {
      firstRef.current = false;
      setSettledArt(rawArt);
      return;
    }
    const delay = document.documentElement.hasAttribute("data-nav-held") ? BACKDROP_HELD_MS : BACKDROP_SETTLE_MS;
    const t = window.setTimeout(() => setSettledArt(rawArt), delay);
    return () => window.clearTimeout(t);
  }, [rawArt, openedBg]);
  const backdrop = detailBackdropUrl(settledArt, false);
  return <TvBackdrop src={backdrop} className="tv-dl-art" />;
}

/** What's focused, told along the bottom (isolated leaf so focus moves never re-render the downloads grid). */
function DownloadsFooter({ store }: { store: ToldStore }) {
  const t = useT();
  const told = useSyncExternalStore(store.subscribe, store.get, store.get);
  return (
    <footer className="tv-dl-detail" aria-live="polite">
      {told ? (
        <>
          <span className="tv-dl-detail-kicker tabular">{told.kicker}</span>
          <strong className="tv-dl-detail-title">{told.title}</strong>
          {told.text && <p className="tv-dl-detail-text">{told.text}</p>}
        </>
      ) : (
        <span className="tv-dl-detail-kicker">{t("library.dl.tv.footerHint")}</span>
      )}
    </footer>
  );
}

function ShowView({ title, watched, onBack, onPlay, onDelete, onTell, onMenu, onGoTo }: {
  title: DownloadTitle; watched: Set<string>; onBack: () => void; onPlay: (d: Download) => void;
  onDelete: (ids: string[]) => void; onTell: (t: Told | null) => void; onMenu: (m: MenuTarget) => void; onGoTo: () => void;
}) {
  const t = useT();
  useBack(true, onBack);
  const root = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => focusWhenReady(root.current), []);
  const next = title.items.find((d) => !watched.has(d.id)) ?? title.items[0];
  const seasons = title.seasons;
  const [season, setSeason] = useState(() => (seasons.length ? Math.max(0, seasons.findIndex((s) => s.items.some((d) => d.id === next?.id))) : 0));
  const items = seasons.length ? (seasons[Math.min(season, seasons.length - 1)]?.items ?? []) : title.items;
  const ids = title.items.map((d) => d.id);
  const watchedHere = watchedIds(title.items, watched);

  return (
    <div className="tv-dl-show" ref={root}>
      <header className="tv-dl-show-head">
        <TitleHeading name={title.name} logo={title.logo} backdrop={detailBackdropUrl(title.background, false)} look="tv-stage" />
        <p className="tv-dl-summary tabular">{groupFacts(title.items.length, title.bytes, title.unwatched, t)}</p>
        <div className="tv-dl-show-actions" data-nav-row>
          {next && (
            <button className="tv-dl-pill tv-dl-play" data-nav-default onClick={() => onPlay(next)}>
              <Play size={20} fill="currentColor" />
              {epCode(next) ? t("library.dl.tv.playCode", { code: epCode(next)! }) : t("detail.play")}
            </button>
          )}
          {watchedHere.length > 0 && watchedHere.length < ids.length && <ConfirmPill label={t("library.dl.deleteWatchedCount", { count: watchedHere.length })} onConfirm={() => onDelete(watchedHere)} />}
          <ConfirmPill label={t("library.dl.deleteAll")} onConfirm={() => onDelete(ids)} />
          <button className="tv-dl-pill" onClick={onGoTo}><Info size={20} />{t("library.dl.tv.goToShow")}</button>
        </div>
      </header>

      {seasons.length > 1 && (
        <div className="tv-dl-seasons" data-nav-row role="tablist" aria-label={t("library.dl.tv.seasonsAria")}>
          {seasons.map((s, i) => (
            <button key={s.key} className="tv-dl-pill" role="tab" aria-selected={i === season} onClick={() => setSeason(i)}>
              {seasonName(s.season, t)}
              <span className="tv-dl-pill-count tabular">{s.items.length}</span>
            </button>
          ))}
        </div>
      )}

      <ul className="tv-dl-eps" data-nav-scroll="center" data-nav-memory>
        {items.map((d) => {
          const seen = watched.has(d.id);
          const name = d.episodeTitle ?? (d.episode != null ? t("media.episodeNumber", { episode: d.episode }) : d.name);
          const code = epCode(d);
          return (
            <li key={d.id}>
              <button
                className="tv-dl-ep"
                data-watched={seen || undefined}
                onFocus={() => onTell({ art: title.background, kicker: [code, d.quality, formatBytes(bytesOnDisk(d)), seen ? t("library.watched") : null].filter(Boolean).join(" · "), title: name })}
                onClick={() => onPlay(d)}
                {...menuProps((el) =>
                  onMenu({
                    title: title.name,
                    sub: [code, name].filter(Boolean).join(" · "),
                    anchor: el.querySelector<HTMLElement>(".tv-dl-ep-still") ?? el,
                    actions: [
                      { label: t("detail.play"), icon: <Play size={24} fill="currentColor" />, onPick: () => onPlay(d) },
                      { label: t("library.dl.deleteEpisode"), icon: <Trash size={24} />, confirm: t("library.dl.tv.pressAgainDelete"), onPick: () => onDelete([d.id]) },
                    ],
                  }),
                )}
              >
                <span className="tv-dl-ep-still">
                  <Img src={d.thumbnail} fallbacks={[d.background, title.background].filter((f): f is string => !!f)} alt="" />
                  <span className="tv-dl-ep-play" aria-hidden><Play size={22} fill="currentColor" /></span>
                </span>
                <span className="tv-dl-ep-text">
                  {code && <span className="tv-dl-ep-code tabular">{code}</span>}
                  <strong className="tv-dl-ep-name">{name}</strong>
                  <span className="tv-dl-ep-line tabular">{[d.quality, formatBytes(bytesOnDisk(d))].filter(Boolean).join(" · ")}</span>
                </span>
                {seen && <span className="tv-dl-ep-watched"><Watched size={20} /> {t("library.watched")}</span>}
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function ConfirmPill({ label, onConfirm }: { label: string; onConfirm: () => void }) {
  const t = useT();
  const [armed, setArmed] = useState(false);
  return (
    <button className="tv-dl-pill tv-dl-delete" data-armed={armed || undefined} onBlur={() => setArmed(false)} onClick={() => (armed ? onConfirm() : (playSound("select"), setArmed(true)))}>
      <Trash size={20} />
      {armed ? t("library.dl.tv.pressAgainDelete") : label}
    </button>
  );
}

function OptionsMenu({ target, onClose }: { target: MenuTarget; onClose: () => void }) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  useBack(true, onClose);
  const [armed, setArmed] = useState<string | null>(null);
  const place = useBesideAnchor(ref, target.anchor);

  return (
    <div className="tv-card-menu-layer" data-dim onClick={(e) => e.target === e.currentTarget && onClose()} onContextMenu={(e) => (e.preventDefault(), e.target === e.currentTarget && onClose())}>
      <div
        ref={ref}
        className="tv-card-menu"
        data-nav-scope
        role="menu"
        aria-label={t("library.dl.tv.optionsAria", { title: target.title })}
        style={place ? { left: place.left, top: place.top } : { visibility: "hidden" }}
        onKeyDown={(e) => isMenuKey(e) && (e.preventDefault(), playSound("back"), onClose())}
      >
        <div className="tv-card-menu-head">
          <strong>{target.title}</strong>
          {target.sub && <span>{target.sub}</span>}
        </div>
        <div className="tv-card-menu-group">
          {target.actions.map((a, i) => {
            const isArmed = armed === a.label;
            return (
              <button
                key={a.label}
                className="tv-card-menu-item"
                role="menuitem"
                data-armed={isArmed || undefined}
                data-nav-default={i === 0 || undefined}
                onBlur={() => isArmed && setArmed(null)}
                onClick={() => (a.confirm && !isArmed ? (playSound("select"), setArmed(a.label)) : (onClose(), a.onPick()))}
              >
                <span>{isArmed ? a.confirm : a.label}</span>
                {a.icon}
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
