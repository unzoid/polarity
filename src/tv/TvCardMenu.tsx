import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check, Close, Hidden, Info, Minus, PlaylistIcon, Plus, Reset, Watched } from "../components/icons";
import { useBesideAnchor, useCardMenuActions, type CardActionIcon } from "../components/shared/cardMenu";
import { episodeCode } from "../lib/format";
import { useT } from "../lib/i18n";
import { createStore } from "../lib/store";
import type { MetaPreview, Progress } from "../lib/types";
import { usePresence } from "../lib/ui";
import { isMenuKey } from "./menuKey";
import { PanelLeaving, useBack, useFocusTrap } from "./shell";
import { playSound } from "./sounds";
import { NamePanel, PlaylistsPanel } from "./TvDetail";

interface Target { item: MetaPreview; entry?: Progress; anchor: HTMLElement; key: number; }

const targetStore = createStore<Target | null>(null);
let openRail: HTMLElement | null = null;
let openRails: HTMLElement | null = null;
let opened = 0;
let ignoreUntil = 0;

export function openCardMenu(target: Omit<Target, "key">) {
  if (targetStore.get() || performance.now() < ignoreUntil) return;
  // The card stays lifted while the menu is up, so you can see what it's for; mark rail/rails for O(1) CSS (no :has()).
  // Save the rail/rails refs so closeCardMenu still cleans them up even if a destructive action unmounts `anchor`.
  target.anchor.dataset.menuOpen = "true";
  openRail = target.anchor.closest<HTMLElement>(".tv-rail");
  openRails = target.anchor.closest<HTMLElement>(".tv-rails");
  openRail?.setAttribute("data-menu-rail", "true");
  openRails?.setAttribute("data-menu-rails", "true");
  targetStore.set({ ...target, key: ++opened });
  playSound("select");
}

function closeCardMenu({ restore = true } = {}) {
  const cur = targetStore.get();
  if (!cur) return;
  delete cur.anchor.dataset.menuOpen;
  openRail?.removeAttribute("data-menu-rail");
  openRails?.removeAttribute("data-menu-rails");
  openRail = null;
  openRails = null;
  targetStore.set(null);
  if (restore) {
    requestAnimationFrame(() => {
      if (cur.anchor.isConnected && !cur.anchor.closest("[inert]")) cur.anchor.focus({ preventScroll: true });
    });
  }
}

export const useCardMenuOpen = () => !!targetStore.use();
export { isMenuKey };

export function TvCardMenuHost() {
  const { shown: target, leaving } = usePresence(targetStore.use(), 160);
  useEffect(() => () => closeCardMenu({ restore: false }), []);
  if (!target) return null;
  return (
    <PanelLeaving.Provider value={leaving}>
      <Layers key={target.key} target={target} leaving={leaving} />
    </PanelLeaving.Provider>
  );
}

type Layer = { kind: "menu" } | { kind: "playlists" } | { kind: "name"; playlistId?: string };

function Layers({ target, leaving }: { target: Target; leaving: boolean }) {
  const [layers, setLayers] = useState<Layer[]>([{ kind: "menu" }]);
  const pop = () => (layers.length > 1 ? setLayers((ls) => ls.slice(0, -1)) : closeCardMenu());
  useBack(!leaving, pop);
  const top = layers[layers.length - 1];

  return (
    <div
      className="tv-card-menu-layer"
      data-dim={top.kind === "menu" || undefined}
      data-leaving={leaving || undefined}
      inert={leaving || undefined}
      onClick={(e) => e.target === e.currentTarget && closeCardMenu()}
      onContextMenu={(e) => { e.preventDefault(); if (e.target === e.currentTarget) closeCardMenu(); }}
    >
      {layers.map((layer, i) => {
        if (layer.kind === "menu") return <CardMenu key={i} target={target} onLayer={(l) => setLayers([l])} />;
        if (layer.kind === "playlists") {
          return (
            <PlaylistsPanel
              key={i}
              item={target.item}
              onRename={(playlistId) => setLayers((ls) => [...ls, { kind: "name", playlistId }])}
              onNew={() => setLayers((ls) => [...ls, { kind: "name" }])}
            />
          );
        }
        return <NamePanel key={i} item={target.item} playlistId={layer.playlistId} active={i === layers.length - 1 && !leaving} onDone={pop} />;
      })}
    </div>
  );
}

const TV_ICONS: Partial<Record<CardActionIcon, ReactNode>> = {
  info: <Info size={24} />, watched: <Watched size={24} />, reset: <Reset size={24} />,
  close: <Close size={24} />, minus: <Minus size={24} />, plus: <Plus size={24} />,
  check: <Check size={24} />, playlist: <PlaylistIcon size={24} />, hidden: <Hidden size={24} />,
};

function CardMenu({ target, onLayer }: { target: Target; onLayer: (l: Layer) => void }) {
  const t = useT();
  const { item, entry, anchor } = target;
  const { groups } = useCardMenuActions({
    item,
    entry,
    tv: true,
    onNavigate: () => closeCardMenu({ restore: false }),
    onOpenPlaylists: () => onLayer({ kind: "playlists" }),
    wrapAction: (fn) => () => { fn(); closeCardMenu(); },
  });

  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const place = useBesideAnchor(ref, anchor, ".tv-card-frame");
  let first = true;

  return (
    <div
      ref={ref}
      className="tv-card-menu"
      data-nav-scope
      data-side={place?.side}
      role="menu"
      aria-label={t("browse.menu.optionsForTitle", { title: item.name })}
      style={place ? { left: place.left, top: place.top } : { visibility: "hidden" }}
      onKeyDown={(e) => {
        if (!isMenuKey(e)) return;
        e.preventDefault();
        if (e.isTrusted) ignoreUntil = performance.now() + 800;
        playSound("back");
        closeCardMenu();
      }}
    >
      <div className="tv-card-menu-head">
        <strong>{item.name}</strong>
        {entry?.season != null && <span>{episodeCode(entry.season, entry.episode)}{entry.episodeTitle ? ` · ${entry.episodeTitle}` : ""}</span>}
      </div>
      {groups.map((group, g) => (
        <div key={g} className="tv-card-menu-group">
          {group.map((it) => {
            const isDefault = first && !it.disabled;
            if (isDefault) first = false;
            return (
              <button key={it.id} className="tv-card-menu-item" role="menuitem" disabled={it.disabled} data-nav-default={isDefault || undefined} onClick={() => it.run?.()}>
                <span>{it.label}</span>
                {TV_ICONS[it.icon]}
              </button>
            );
          })}
        </div>
      ))}
    </div>
  );
}
