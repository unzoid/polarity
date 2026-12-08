import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { AccountFullToast } from "../AccountFullToast";
import { CardMenuHost } from "../CardMenu";
import { ControllerHud } from "../ControllerHud";
import { HiddenTitleToast } from "../HiddenTitleToast";
import { Img } from "../Img";
import { LockedKeysToast } from "../LockedKeysToast";
import { OpenFilesHost } from "../OpenFiles";
import { PlayerLayer } from "../PlayerLayer";
import { SecretsSyncToast } from "../SecretsSyncToast";
import { StoreProblemToast } from "../StoreProblemToast";
import { TrailerHost } from "../Trailer";
import { ErrorBoundary } from "../ui/ErrorBoundary";
import { UpdateToast, WhatsNewSheet } from "../Updates";
import { SeriesPickToast } from "../anime/SeriesPickToast";
import { useCalendar } from "../../lib/catalog";
import { t, useLocale, useT, type PlainKey } from "../../lib/i18n";
import { formatRelativeTime } from "../../lib/i18n/format";
import { leaveApp } from "../../lib/platform";
import { rootTab, useNavigation, type Entry, type Route, type TabRoute } from "../../lib/router";
import { actionFor, isSettingsOpen } from "../../lib/settings";
import type { Settings } from "../../lib/types";
import { cardArtUrl, dismissDepth, pressEscape, systemBackAction, useSystemBack, type pageDrag } from "../../lib/ui";
import { OPEN_MS, OPEN_OMEGA, reduced, samples } from "../../phone/motion";
import { takeOrigin, type Origin } from "../../phone/origin";

export type OverlayRun<K extends "dialog" | "sheet"> = { key: number; kind: K; entries: Entry[] } | { key: number; kind: "page"; entries: [Entry] };
export type ShownRun<K extends "dialog" | "sheet"> = OverlayRun<K> & { leaving?: boolean };

const isTitle = (e: Entry) => e.route.name === "detail" || e.route.name === "anime-detail";

export function useEverMounted(active: boolean) {
  const [ever, setEver] = useState(active);
  if (active && !ever) setEver(true);
  return ever;
}

export function useShellKeydown({
  playing,
  back,
  escapeSkip,
  onSearch,
}: {
  playing: boolean;
  back: () => void;
  escapeSkip?: (target: Element | null) => boolean;
  onSearch?: () => void;
}) {
  const ref = useRef({ back, escapeSkip, onSearch });
  ref.current = { back, escapeSkip, onSearch };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (playing || isSettingsOpen()) return;
      const t = e.target instanceof Element ? e.target : null;
      const typing = t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement;
      if (e.key === "Escape" && !e.defaultPrevented && !typing && !ref.current.escapeSkip?.(t)) ref.current.back();
      if (ref.current.onSearch && !e.defaultPrevented && actionFor(e, "app") === "search" && (!typing || e.ctrlKey || e.metaKey || e.altKey)) {
        e.preventDefault();
        ref.current.onSearch();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [playing]);
}

export function useOverlayRuns<K extends "dialog" | "sheet">(pages: Entry[], root: Entry, titleKind: K) {
  const prevRuns = useRef<OverlayRun<K>[]>([]);
  const prevRoot = useRef(root.key);

  const runs = useMemo(() => {
    const out: OverlayRun<K>[] = [];
    for (const e of pages.slice(1)) {
      const last = out[out.length - 1];
      if (isTitle(e) && last?.kind === titleKind) last.entries.push(e);
      else out.push(isTitle(e) ? { key: e.key, kind: titleKind, entries: [e] } : { key: e.key, kind: "page", entries: [e] });
    }
    if (prevRoot.current === root.key && prevRuns.current.length > 0) {
      const prevTitleRuns = prevRuns.current.filter((r) => r.kind === titleKind);
      const usedPrevKeys = new Set<number>();
      for (const r of out) {
        if (r.kind !== titleKind) continue;
        const exact = prevTitleRuns.find((p) => p.key === r.key && !usedPrevKeys.has(p.key));
        if (exact) {
          usedPrevKeys.add(exact.key);
          continue;
        }
        // Preserve stable run key when clampStack evicts the oldest entry of a contiguous title run.
        const entryKeys = new Set(r.entries.map((e) => e.key));
        const overlap = prevTitleRuns.find((p) => !usedPrevKeys.has(p.key) && p.entries.some((pe) => entryKeys.has(pe.key)));
        if (overlap) {
          r.key = overlap.key;
          usedPrevKeys.add(overlap.key);
        }
      }
    }
    return out;
  }, [pages, root.key, titleKind]);

  const origins = useRef(new Map<number, Origin | undefined>());
  for (const r of runs) if (r.kind === titleKind && !origins.current.has(r.key)) origins.current.set(r.key, takeOrigin());

  const [gone, setGone] = useState<{ root: number; runs: ShownRun<K>[] }>({ root: root.key, runs: [] });
  let nextGone = gone;
  if (prevRuns.current !== runs || prevRoot.current !== root.key) {
    const now = new Set(runs.map((r) => r.key));
    const sameRoot = prevRoot.current === root.key;
    const left = sameRoot ? prevRuns.current.filter((r) => !now.has(r.key)).map((r) => ({ ...r, leaving: true })) : [];
    prevRuns.current = runs;
    prevRoot.current = root.key;
    if (!sameRoot) {
      for (const k of origins.current.keys()) if (!now.has(k)) origins.current.delete(k);
    }
    if (left.length || !sameRoot) {
      nextGone = { root: root.key, runs: [...(sameRoot ? gone.runs : []), ...left] };
      setGone(nextGone);
    }
  }

  // Failsafe: ensure leaving runs always settle even if a child throws or its lazy chunk fails before calling onGone.
  const leavingTimers = useRef(new Map<number, number>());
  useEffect(() => {
    const activeLeaving = new Set(gone.runs.map((r) => r.key));
    for (const [key, timer] of leavingTimers.current) {
      if (!activeLeaving.has(key)) {
        window.clearTimeout(timer);
        leavingTimers.current.delete(key);
      }
    }
    for (const key of activeLeaving) {
      if (leavingTimers.current.has(key)) continue;
      const timer = window.setTimeout(() => {
        leavingTimers.current.delete(key);
        origins.current.delete(key);
        setGone((g) => ({ ...g, runs: g.runs.filter((r) => r.key !== key) }));
      }, 1000);
      leavingTimers.current.set(key, timer);
    }
  }, [gone.runs]);

  useEffect(
    () => () => {
      for (const timer of leavingTimers.current.values()) window.clearTimeout(timer);
      leavingTimers.current.clear();
    },
    [],
  );

  const leavingRuns = nextGone.root === root.key ? nextGone.runs.filter((g) => !runs.some((r) => r.key === g.key)) : [];
  const shown: ShownRun<K>[] = [...runs, ...leavingRuns].sort((a, b) => a.key - b.key);
  const finish = (key: number) => {
    origins.current.delete(key);
    setGone((g) => ({ ...g, runs: g.runs.filter((r) => r.key !== key) }));
  };

  return { runs, shown, origins, finish };
}

export function useKeptTabs(kept: Entry[], root: Entry) {
  return useMemo(() => [...new Map([...kept, root].map((e) => [e.key, e])).values()].sort((a, b) => a.key - b.key), [kept, root]);
}

export function useShellSystemBack({ playing, stack, tab, drag }: { playing: boolean; stack: Entry[]; tab: (r: TabRoute) => void; drag?: ReturnType<typeof pageDrag> }) {
  const open = () => playing || isSettingsOpen() || dismissDepth() > 0;
  useSystemBack(
    () => {
      const action = systemBackAction({ open: open(), pushed: stack.length - 1, atHome: rootTab(stack).name === "home", swipe: false });
      if (action === "escape") pressEscape();
      else if (action === "home") tab({ name: "home" });
      else if (action === "leave") void leaveApp();
    },
    () => (drag && !open() ? drag : undefined),
  );
}

export function shellCardAttrs(settings: Settings | undefined, includeDesktopCards = true) {
  return {
    ...(includeDesktopCards ? { "data-card-titles": settings?.showCardTitles ?? false, "data-card-details": settings?.showCardDetails ?? false } : {}),
    "data-card-ratings": settings?.showCardRatings ?? false,
    "data-rating-position": settings?.cardRatingPosition ?? "poster",
    "data-rating-colors": settings?.ratingColors ?? false,
  };
}

export function ShellToasts({ playing, controllerHud = false }: { playing: boolean; controllerHud?: boolean }) {
  return (
    <ErrorBoundary where="toasts" quiet>
      {controllerHud && <ControllerHud />}
      <div className="toast-stack">
        <SeriesPickToast />
        <HiddenTitleToast tv={false} />
        <UpdateToast hidden={playing} />
      </div>
    </ErrorBoundary>
  );
}

export function ShellNoticeToasts({ tv = false }: { tv?: boolean }) {
  return (
    <>
      <StoreProblemToast tv={tv} />
      <AccountFullToast tv={tv} />
      <SecretsSyncToast tv={tv} />
      <LockedKeysToast tv={tv} />
    </>
  );
}

export function ShellOverlays({ playing, player, playerLeaving, settings }: { playing: boolean; player: Extract<Route, { name: "player" }> | null; playerLeaving: boolean; settings?: ReactNode }) {
  return (
    <>
      <ErrorBoundary where="what's new" quiet><WhatsNewSheet /></ErrorBoundary>
      <PlayerLayer player={player} leaving={playerLeaving} />
      {settings}
      <ErrorBoundary where="notices" quiet>
        <div className="toast-stack toast-stack-notice"><ShellNoticeToasts tv={false} /></div>
      </ErrorBoundary>
      <ErrorBoundary where="card menu" quiet>{!playing && <CardMenuHost />}</ErrorBoundary>
      <ErrorBoundary where="trailer" quiet><TrailerHost /></ErrorBoundary>
      <ErrorBoundary where="open files" quiet><OpenFilesHost /></ErrorBoundary>
    </>
  );
}

const EASE_OUT = "cubic-bezier(0.23, 1, 0.32, 1)";

export function usePushedPageMotion({
  el, leaving, onGone, underShift, skipClasses, overlay = false, navChrome = false, dimUnder = false,
}: {
  el: RefObject<HTMLElement | null>; leaving: boolean; onGone: () => void; underShift: number;
  skipClasses: string[]; overlay?: boolean; navChrome?: boolean; dimUnder?: boolean;
}) {
  const under = useRef<HTMLElement | null>(null);
  const clearUnder = (node: HTMLElement | null) => node?.getAnimations().forEach((a) => a.id === "under" && a.cancel());

  useLayoutEffect(() => {
    let below = el.current?.previousElementSibling as HTMLElement | null;
    while (below && skipClasses.some((c) => below!.classList.contains(c))) below = below.previousElementSibling as HTMLElement | null;
    under.current = below;
    const cleanup = () => clearUnder(below);
    if (reduced()) {
      if (dimUnder) el.current?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 140, easing: "ease-out" });
      return cleanup;
    }
    if (overlay) {
      el.current?.animate([{ opacity: 0, transform: "translateY(14px) scale(0.985)" }, { opacity: 1, transform: "translateY(0px) scale(1)" }], { duration: 240, easing: EASE_OUT });
      return cleanup;
    }
    if (navChrome) {
      el.current?.animate([{ opacity: 0, transform: "translateX(28px)" }, { opacity: 1, transform: "translateX(0px)" }], { duration: 250, easing: EASE_OUT });
      return cleanup;
    }
    const frames = samples(OPEN_OMEGA, OPEN_MS);
    el.current?.animate(frames.map(({ offset, p }) => ({ offset, transform: `translateX(${((1 - p) * 100).toFixed(3)}%)` })), { duration: OPEN_MS, easing: "linear" });
    below?.animate(
      frames.map(({ offset, p }) => ({ offset, translate: `${(-underShift * p).toFixed(3)}% 0`, ...(dimUnder ? { opacity: 1 - 0.4 * p } : {}) })),
      { duration: OPEN_MS, easing: "linear", fill: "forwards", id: "under" },
    );
    return cleanup;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useLayoutEffect(() => {
    if (!leaving) return;
    const below = under.current;
    const settle = () => (clearUnder(below), onGone());
    if (!el.current) return settle();
    if (reduced()) {
      if (!dimUnder) return settle();
      void el.current.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 140, easing: "ease-out", fill: "forwards" }).finished.finally(settle);
      return;
    }
    if (overlay) {
      void el.current.animate([{ opacity: 1, transform: "translateY(0px) scale(1)" }, { opacity: 0, transform: "translateY(12px) scale(0.985)" }], { duration: 200, easing: EASE_OUT, fill: "forwards" }).finished.finally(settle);
      return;
    }
    if (navChrome) {
      void el.current.animate([{ opacity: 1, transform: "translateX(0px)" }, { opacity: 0, transform: "translateX(28px)" }], { duration: 200, easing: EASE_OUT, fill: "forwards" }).finished.finally(settle);
      return;
    }
    const ease = { duration: 320, easing: "cubic-bezier(0.32, 0.72, 0, 1)", fill: "forwards" } as const;
    const a = el.current.animate([{ transform: "none" }, { transform: "translateX(100%)" }], ease);
    clearUnder(below);
    below?.animate([{ translate: `-${underShift}% 0`, ...(dimUnder ? { opacity: 0.6 } : {}) }, { translate: "0 0", ...(dimUnder ? { opacity: 1 } : {}) }], { ...ease, id: "under" });
    void a.finished.finally(settle);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving]);
}

const STATIC_TITLE_KEYS: Record<string, PlainKey> = {
  playlist: "nav.route.playlist",
  calendar: "nav.calendar",
  anime: "nav.anime",
  "anime-schedule": "anime.schedule",
  settings: "nav.settings",
  home: "nav.home",
  search: "nav.search",
};
const COLLECTION_TITLE_KEYS: Record<"saved" | "watched" | "playlists" | "downloads", PlainKey> = {
  saved: "nav.route.myList",
  watched: "nav.route.watched",
  playlists: "library.playlists",
  downloads: "nav.downloads",
};

export function routeTitle(route: Route, libraryLabel = t("nav.library")): string {
  if (route.name === "discover") return route.genre ?? (route.type === "movie" ? t("nav.movies") : t("nav.shows"));
  if (route.name === "library-collection") return t(COLLECTION_TITLE_KEYS[route.view]);
  if (route.name === "person") return route.title ?? "";
  if (route.name === "anime-browse") return route.title ?? t("nav.route.browse");
  if (route.name === "library") return libraryLabel;
  const key = STATIC_TITLE_KEYS[route.name];
  return key ? t(key) : "";
}

const DAY_MS = 86_400_000;

export function RecentEpisodesList({ prefix, listClass, loadingNode, emptyNode, onPick }: {
  prefix: "dk-notes" | "ph-notes"; listClass: string; loadingNode: ReactNode; emptyNode: ReactNode; onPick: () => void;
}) {
  const tr = useT();
  const { locale } = useLocale();
  const { entries, loading } = useCalendar(true);
  const { navigate } = useNavigation();
  const today = new Date().setHours(0, 0, 0, 0);
  const recent = useMemo(() => entries.filter((e) => e.day <= today).sort((a, b) => b.day - a.day), [entries, today]);
  if (loading && !recent.length) return <>{loadingNode}</>;
  if (!recent.length) return <>{emptyNode}</>;
  return (
    <ul className={listClass}>
      {recent.map(({ show, video, day }) => {
        const ago = Math.round((today - day) / DAY_MS);
        const epCode = video.season != null && video.episode != null ? tr("media.seasonEpisode", { season: video.season, episode: video.episode }) : "";
        return (
          <li key={video.id}>
            <button type="button" onClick={() => (onPick(), navigate({ name: "detail", type: "series", id: show.id, episode: video.id }))}>
              <span className={`${prefix}-still`}>
                <Img src={cardArtUrl(video.thumbnail ?? show.background, "landscape")} fallbacks={[cardArtUrl(show.background, "landscape")]} alt="" loading="lazy" />
              </span>
              <span className={`${prefix}-text`}>
                <strong>{tr("nav.notif.newEpisode")}</strong>
                <span>{show.name}: {epCode}{video.title?.trim() ? ` · ${video.title.trim()}` : ""}</span>
                <small>{formatRelativeTime(-ago, "day", locale)}</small>
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}
