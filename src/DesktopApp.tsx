import { useEffect, useLayoutEffect, useMemo, useRef, type ComponentType, type CSSProperties } from "react";
import "./styles/screens.css";
import { NavBar } from "./components/NavBar";
import { usePlayerLayer } from "./components/PlayerLayer";
import { ShellNativeSwipe, ShellOverlays, ShellToasts, shellCardAttrs, useShellKeydown, useShellSystemBack } from "./components/shared/shell";
import { ErrorBoundary } from "./components/ui/ErrorBoundary";
import { focusSearch } from "./lib/catalog";
import { useSettings } from "./lib/net";
import { useRouter, type Entry, type Route } from "./lib/router";
import { cardGhostParts, cardOrigin, liveCard, pageDrag, playCardMotion, useFormFactor, usePageFocus, usePageMotion, watchCardTaps, watchInputModality, whenIdle } from "./lib/ui";
import { LazyDetail } from "./screens/lazyScreens";

export function DesktopApp({ Screen, Settings }: { Screen: ComponentType<{ route: Route }>; Settings: ComponentType }) {
  const { stack, kept, current, back, tab } = useRouter();
  const { playing, player, leaving } = usePlayerLayer(current);
  // The page under the player stays mounted so leaving playback is instant.
  const pages = useMemo(() => stack.filter((e) => e.route.name !== "player"), [stack]);
  const topPage = pages[pages.length - 1];
  const { data: settings } = useSettings();
  usePageFocus(playing || !topPage ? undefined : String(topPage.key));
  const phone = useFormFactor().form === "phone";
  const motion = usePageMotion(pages, !playing, phone);
  // Each section's page stays mounted when another is opened (router `kept`, hidden with `content-visibility: hidden`
  // and `inert`): switching back is instant and preserves scroll position, hero slide state, and Discover filters.
  // Kept in key order so a page never moves among the others (moving it would reset its scroll).
  const shown = useMemo(() => {
    const all = new Map<number, Entry>();
    for (const e of [...kept, ...pages, ...(motion?.leaving ? [motion.leaving] : [])]) all.set(e.key, e);
    return [...all.values()].sort((a, b) => a.key - b.key);
  }, [kept, pages, motion?.leaving]);
  // Both open AND close card transitions play immediately on commit (lib/ui/cardMotion.ts): the page directly
  // under a pushed title stays warm via data-under-top (content-visibility: visible), so Back and swipe-back
  // never stall re-laying out Home's shelves before moving.
  const main = useRef<HTMLElement>(null);
  const dragScrim = useRef<HTMLDivElement>(null);
  const underTop = pages.length > 1 ? pages[pages.length - 2] : undefined;
  const card = motion?.card;
  const cardKey = card && motion ? (motion.dir === 1 ? motion.enter : motion.leave) : undefined;
  useLayoutEffect(() => {
    if (cardKey === undefined || !card) return;
    const page = main.current?.querySelector<HTMLElement>(`:scope > .page[data-page-key="${cardKey}"]`);
    if (!page) return;
    const scrim = main.current?.querySelector<HTMLElement>(":scope > .card-scrim") ?? null;
    const open = page.dataset.card === "open";
    return playCardMotion({ page, scrim, card: open ? card : liveCard(card), open, width: window.innerWidth, height: window.innerHeight });
  }, [cardKey, card]);

  const turn = phone && motion?.tab ? motion : undefined;
  const barCopy = useRef<{ key: number; node: HTMLElement } | null>(null);
  if (turn && barCopy.current?.key !== turn.leave) {
    const node = main.current?.querySelector(":scope > .navbar")?.cloneNode(true);
    barCopy.current = node instanceof HTMLElement ? { key: turn.leave, node } : null;
  }
  useLayoutEffect(() => {
    const copy = barCopy.current;
    const page = turn && copy?.key === turn.leave ? main.current?.querySelector(`:scope > .page[data-page-key="${turn.leave}"]`) : null;
    if (!copy || !page) return;
    copy.node.classList.add("navbar-copy");
    copy.node.setAttribute("aria-hidden", "true");
    copy.node.inert = true;
    copy.node.querySelectorAll("[id]").forEach((e) => e.removeAttribute("id"));
    page.append(copy.node);
    return () => (copy.node.remove(), void (barCopy.current = null));
  }, [turn?.leave, turn?.enter]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(watchInputModality, []);
  useEffect(() => (phone ? watchCardTaps() : undefined), [phone]);
  useEffect(() => whenIdle(() => void LazyDetail.preload().catch(() => {}), 2500), []);

  useShellKeydown({ playing: !!playing, back, onSearch: focusSearch });

  const now = useRef({ pages, back });
  now.current = { pages, back };
  const drag = useMemo(
    () =>
      pageDrag(
        () => {
          const { pages: cur } = now.current;
          const at = (e: Entry | undefined) => e && main.current?.querySelector<HTMLElement>(`:scope > .page[data-page-key="${e.key}"]`);
          const top = at(cur[cur.length - 1]);
          const under = cur.length > 1 && at(cur[cur.length - 2]);
          return top && under ? { top, under, card: cardOrigin(cur[cur.length - 1].key), scrim: dragScrim.current } : null;
        },
        () => now.current.back(),
      ),
    [],
  );
  useShellSystemBack({ playing: !!playing, stack, tab, drag });

  return (
    <div className="app" {...shellCardAttrs(settings)} data-player-leaving={leaving}>
      <main className="main" ref={main} data-turn={(turn?.go && turn.dir) || undefined} style={turn ? ({ "--turn-dir": turn.dir } as CSSProperties) : undefined}>
        <ErrorBoundary where="top bar"><NavBar /></ErrorBoundary>
        {shown.map((entry) => (
          <section
            key={entry.key}
            className={entry.route.name === "detail" || entry.route.name === "anime-detail" ? "page page-pushed" : "page"}
            data-active={entry === topPage && !playing}
            data-motion={motion?.enter === entry.key ? "enter" : motion?.leave === entry.key ? "leave" : undefined}
            aria-hidden={(motion?.leave === entry.key && entry !== topPage) || undefined}
            data-card={motion?.card ? (motion.dir === 1 ? "open" : "close") : undefined}
            data-go={motion?.go || undefined}
            data-over={(motion && entry.key === (motion.leaving ? motion.leave : motion.enter)) || undefined}
            data-tab={motion?.tab || undefined}
            data-fade={(motion && !motion.card && !motion.tab && motion.dir === 0) || undefined}
            style={motion ? ({ "--page-dir": motion.dir } as CSSProperties) : undefined}
            data-under-player={(entry === topPage && !!player) || undefined}
            data-under-top={(phone && entry === underTop) || undefined}
            data-page-key={entry.key}
            inert={entry !== topPage || !!playing}
          >
            <ErrorBoundary where={`page ${entry.route.name}`}><Screen route={entry.route} /></ErrorBoundary>
            {motion?.card?.src && entry.key === (motion.dir === 1 ? motion.enter : motion.leave) && <CardGhost src={motion.card.src} img={motion.card.img} />}
          </section>
        ))}
        <div ref={dragScrim} className="drag-scrim" aria-hidden />
        {motion?.card && <div className="card-scrim" aria-hidden data-card={motion.dir === 1 ? "open" : "close"} data-go={motion.go || undefined} />}
        <ShellToasts playing={!!playing} controllerHud />
      </main>
      <ShellNativeSwipe active={!!playing || stack.length > 1} trackSettings />
      <div className="sheet-host" />
      <ShellOverlays playing={!!playing} player={player} playerLeaving={leaving} settings={<Settings />} />
    </div>
  );
}

function CardGhost({ src, img }: { src: string; img?: HTMLImageElement }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!box.current) return;
    const { panel, media } = cardGhostParts(src, img);
    box.current.replaceChildren(panel, media);
  }, [src, img]);
  return <div ref={box} className="card-ghost" aria-hidden />;
}
