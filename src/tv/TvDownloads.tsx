import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type KeyboardEvent, type MouseEvent, type ReactNode } from "react";
import { Img } from "../components/Img";
import { StillPlaceholder } from "../components/StillPlaceholder";
import { TitleHeading } from "../components/title/TitleHeading";
import { Download as DownloadIcon, Info, Pause, Play, Trash, Watched } from "../components/icons";
import { EmptyState } from "../components/ui/EmptyState";
import { useBesideAnchor } from "../components/shared/cardMenu";
import { OverallProgressBar, activeHeading, downloadPreview, downloadStateLine, groupFacts, plural, seasonName, useDownloadsModel } from "../components/shared/downloads";
import { episodeCode, formatBytes } from "../lib/format";
import { DOWNLOAD_SORTS, bytesOnDisk, downloadFraction, pauseDownload, removeDownloads, resumeDownload, watchedIds, type Download, type DownloadFilter, type DownloadTitle } from "../lib/library";
import { useNavigation } from "../lib/router";
import { detailBackdropUrl } from "../lib/ui";
import { isMenuKey } from "./menuKey";
import { useBack, useFocusTrap } from "./shell";
import { playSound } from "./sounds";
import { focusWhenReady } from "./spatial";
import { TvBackdrop } from "./TvStage";

const TV_FILTERS: { value: DownloadFilter; label: string }[] = [{ value: "all", label: "All" }, { value: "movie", label: "Movies" }, { value: "series", label: "Shows" }];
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
        <h1 className="tv-heading">Downloads</h1>
        <EmptyState variant="tv">Download a movie or an episode from its page, and it's here to watch without a connection.</EmptyState>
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
        ? { label: "Pause Download", icon: <Pause size={24} fill="currentColor" />, onPick: () => void pauseDownload(d.id) }
        : { label: d.state === "failed" ? "Try Again" : "Resume Download", icon: <DownloadIcon size={24} />, onPick: () => void resumeDownload(d.id) },
      { label: d.type === "series" ? "Go to Show" : "Go to Movie", icon: <Info size={24} />, onPick: () => goTo(d) },
      { label: "Cancel Download", icon: <Trash size={24} />, confirm: "Press Again to Cancel", onPick: () => remove([d.id]) },
    ],
  });

  const titleMenu = (t: DownloadTitle, anchor: HTMLElement): MenuTarget => {
    const ids = t.items.map((d) => d.id);
    const watchedHere = watchedIds(t.items, dl.watched);
    const series = t.type === "series";
    return {
      title: t.name,
      sub: [plural(t.items.length, series ? "episode" : "file"), formatBytes(t.bytes)].join(" · "),
      anchor,
      actions: series
        ? [
            { label: "Open", icon: <Play size={24} fill="currentColor" />, onPick: () => setOpenKey(t.key) },
            { label: "Go to Show", icon: <Info size={24} />, onPick: () => goTo(t) },
            ...(watchedHere.length && watchedHere.length < ids.length
              ? [{ label: `Delete Watched (${watchedHere.length})`, icon: <Trash size={24} />, confirm: "Press Again to Delete", onPick: () => remove(watchedHere) }]
              : []),
            { label: "Delete All", icon: <Trash size={24} />, confirm: `Press Again to Delete ${plural(ids.length, "Episode")}`, onPick: () => remove(ids) },
          ]
        : [
            { label: "Play", icon: <Play size={24} fill="currentColor" />, onPick: () => t.items[0] && dl.play(t.items[0]) },
            { label: "Go to Movie", icon: <Info size={24} />, onPick: () => goTo(t) },
            { label: "Delete Download", icon: <Trash size={24} />, confirm: "Press Again to Delete", onPick: () => remove(ids) },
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
              <h1 className="tv-heading">Downloads</h1>
              <p className="tv-dl-summary tabular">{dl.summaryLine}</p>
            </div>
            <div className="tv-dl-tools" data-nav-row>
              {TV_FILTERS.map((f) => (
                <button key={f.value} className="tv-dl-pill" aria-pressed={dl.filter === f.value} onClick={() => dl.update({ filter: f.value })}>{f.label}</button>
              ))}
              <button
                className="tv-dl-pill tv-dl-sort"
                onClick={() => dl.update({ sort: DOWNLOAD_SORTS[(DOWNLOAD_SORTS.findIndex((s) => s.value === dl.view.sort) + 1) % DOWNLOAD_SORTS.length].value })}
              >
                <span>Sort</span> {DOWNLOAD_SORTS.find((s) => s.value === dl.view.sort)?.label}
              </button>
            </div>
          </header>

          <div className="tv-dl-body" ref={body} data-nav-scroll="center" data-nav-memory>
            {dl.shownActive.length > 0 && (
              <section className="tv-dl-section" aria-label="Downloading">
                <div className="tv-dl-active-head">
                  <h2 className="tv-dl-section-title">{activeHeading(dl.shownActive)}</h2>
                  <OverallProgressBar list={dl.shownActive} className="tv-dl-bar" />
                </div>
                <div className="tv-dl-grid" data-nav-row>
                  {dl.shownActive.map((d, i) => (
                    <Card
                      key={d.id}
                      dlKey={d.id}
                      art={d.thumbnail ?? d.background ?? d.poster}
                      fallbackBg={d.background}
                      fallbackPoster={d.poster}
                      name={d.name}
                      line={[epCode(d), downloadStateLine(d)].filter(Boolean).join(" · ")}
                      fraction={downloadFraction(d)}
                      state={d.state}
                      first={i === 0}
                      onFocus={() => setTold({ art: d.background, kicker: downloadStateLine(d), title: d.episodeTitle ? `${d.name} · ${d.episodeTitle}` : d.name, text: d.state === "failed" ? d.error : undefined })}
                      onPick={(el) => setMenu(activeMenu(d, el))}
                      onMenu={(el) => setMenu(activeMenu(d, el))}
                    />
                  ))}
                </div>
              </section>
            )}

            {dl.shownTitles.length > 0 && (
              <section className="tv-dl-section" aria-label="Downloaded">
                {dl.shownActive.length > 0 && <h2 className="tv-dl-section-title">Downloaded</h2>}
                <div className="tv-dl-grid" data-nav-row>
                  {dl.shownTitles.map((t, i) => {
                    const series = t.type === "series";
                    return (
                      <Card
                        key={t.key}
                        dlKey={t.key}
                        art={t.background}
                        fallbackPoster={t.poster}
                        name={t.name}
                        line={(series ? [plural(t.items.length, "episode"), formatBytes(t.bytes)] : [t.items[0]?.quality, formatBytes(t.bytes)]).filter(Boolean).join(" · ")}
                        watched={!t.unwatched}
                        badge={series && t.unwatched ? `${t.unwatched} new` : undefined}
                        first={!dl.shownActive.length && i === 0}
                        onFocus={() =>
                          setTold({
                            art: t.background,
                            kicker: series
                              ? groupFacts(t.items.length, t.bytes, t.unwatched)
                              : ["Movie", t.items[0]?.quality, formatBytes(t.bytes), t.unwatched ? null : "Watched"].filter(Boolean).join(" · "),
                            title: t.name,
                          })
                        }
                        onPick={() => (series ? (playSound("select"), setOpenKey(t.key)) : t.items[0] && dl.play(t.items[0]))}
                        onMenu={(el) => setMenu(titleMenu(t, el))}
                      />
                    );
                  })}
                </div>
              </section>
            )}

            {!dl.shownActive.length && !dl.shownTitles.length && (
              <p className="tv-dl-none">{dl.filter === "movie" ? "No movies downloaded." : dl.filter === "series" ? "No shows downloaded." : "Nothing downloaded."}</p>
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
  const fallbacks = useMemo(
    () => [fallbackBg, fallbackPoster].filter((f): f is string => !!f),
    [fallbackBg, fallbackPoster],
  );
  return (
    <button className="tv-dl-card" data-dl-key={dlKey} data-state={state} data-nav-default={first || undefined} aria-label={`${name}, ${line}${watched ? ", watched" : ""}`} onFocus={onFocus} onClick={(e) => onPick(e.currentTarget)} {...menuProps(onMenu)}>
      <span className="tv-dl-card-art">
        <Img src={art} fallbacks={fallbacks} alt="" />
        {!art && !fallbacks.length && <StillPlaceholder />}
        {badge && <span className="tv-dl-badge">{badge}</span>}
        {watched && <span className="tv-dl-watched" aria-label="Watched"><Watched size={20} /></span>}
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
        <span className="tv-dl-detail-kicker">Movies and episodes saved on this device, to watch without a connection.</span>
      )}
    </footer>
  );
}

function ShowView({ title, watched, onBack, onPlay, onDelete, onTell, onMenu, onGoTo }: {
  title: DownloadTitle; watched: Set<string>; onBack: () => void; onPlay: (d: Download) => void;
  onDelete: (ids: string[]) => void; onTell: (t: Told | null) => void; onMenu: (m: MenuTarget) => void; onGoTo: () => void;
}) {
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
        <p className="tv-dl-summary tabular">{groupFacts(title.items.length, title.bytes, title.unwatched)}</p>
        <div className="tv-dl-show-actions" data-nav-row>
          {next && (
            <button className="tv-dl-pill tv-dl-play" data-nav-default onClick={() => onPlay(next)}>
              <Play size={20} fill="currentColor" />
              {epCode(next) ? `Play ${epCode(next)}` : "Play"}
            </button>
          )}
          {watchedHere.length > 0 && watchedHere.length < ids.length && <ConfirmPill label={`Delete Watched (${watchedHere.length})`} onConfirm={() => onDelete(watchedHere)} />}
          <ConfirmPill label="Delete All" onConfirm={() => onDelete(ids)} />
          <button className="tv-dl-pill" onClick={onGoTo}><Info size={20} />Go to Show</button>
        </div>
      </header>

      {seasons.length > 1 && (
        <div className="tv-dl-seasons" data-nav-row role="tablist" aria-label="Seasons">
          {seasons.map((s, i) => (
            <button key={s.key} className="tv-dl-pill" role="tab" aria-selected={i === season} onClick={() => setSeason(i)}>
              {seasonName(s.season)}
              <span className="tv-dl-pill-count tabular">{s.items.length}</span>
            </button>
          ))}
        </div>
      )}

      <ul className="tv-dl-eps" data-nav-scroll="center" data-nav-memory>
        {items.map((d) => {
          const seen = watched.has(d.id);
          const name = d.episodeTitle ?? (d.episode != null ? `Episode ${d.episode}` : d.name);
          const code = epCode(d);
          return (
            <li key={d.id}>
              <button
                className="tv-dl-ep"
                data-watched={seen || undefined}
                onFocus={() => onTell({ art: title.background, kicker: [code, d.quality, formatBytes(bytesOnDisk(d)), seen ? "Watched" : null].filter(Boolean).join(" · "), title: name })}
                onClick={() => onPlay(d)}
                {...menuProps((el) =>
                  onMenu({
                    title: title.name,
                    sub: [code, name].filter(Boolean).join(" · "),
                    anchor: el.querySelector<HTMLElement>(".tv-dl-ep-still") ?? el,
                    actions: [
                      { label: "Play", icon: <Play size={24} fill="currentColor" />, onPick: () => onPlay(d) },
                      { label: "Delete Episode", icon: <Trash size={24} />, confirm: "Press Again to Delete", onPick: () => onDelete([d.id]) },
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
                {seen && <span className="tv-dl-ep-watched"><Watched size={20} /> Watched</span>}
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

function ConfirmPill({ label, onConfirm }: { label: string; onConfirm: () => void }) {
  const [armed, setArmed] = useState(false);
  return (
    <button className="tv-dl-pill tv-dl-delete" data-armed={armed || undefined} onBlur={() => setArmed(false)} onClick={() => (armed ? onConfirm() : (playSound("select"), setArmed(true)))}>
      <Trash size={20} />
      {armed ? "Press Again to Delete" : label}
    </button>
  );
}

function OptionsMenu({ target, onClose }: { target: MenuTarget; onClose: () => void }) {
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
        aria-label={`${target.title} options`}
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
