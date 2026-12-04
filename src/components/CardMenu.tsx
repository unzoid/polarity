import ArrowTopRightOnSquareIcon from "@heroicons/react/24/outline/ArrowTopRightOnSquareIcon";
import ArrowUturnLeftIcon from "@heroicons/react/24/outline/ArrowUturnLeftIcon";
import CheckCircleIcon from "@heroicons/react/24/outline/CheckCircleIcon";
import CheckIcon from "@heroicons/react/24/outline/CheckIcon";
import EyeIcon from "@heroicons/react/24/outline/EyeIcon";
import EyeSlashIcon from "@heroicons/react/24/outline/EyeSlashIcon";
import FilmIcon from "@heroicons/react/24/outline/FilmIcon";
import InformationCircleIcon from "@heroicons/react/24/outline/InformationCircleIcon";
import MinusCircleIcon from "@heroicons/react/24/outline/MinusCircleIcon";
import PlayIcon from "@heroicons/react/24/outline/PlayIcon";
import PlusIcon from "@heroicons/react/24/outline/PlusIcon";
import QueueListIcon from "@heroicons/react/24/outline/QueueListIcon";
import SparklesIcon from "@heroicons/react/24/outline/SparklesIcon";
import XMarkIcon from "@heroicons/react/24/outline/XMarkIcon";
import { memo, useEffect, useMemo, useRef, useState, type ComponentType, type MouseEvent as ReactMouseEvent, type SVGProps } from "react";
import "../styles/ui/card-menu.css";
import { api } from "../lib/api";
import { launchSimilarSearch } from "../lib/catalog";
import { warnFailed } from "../lib/errors";
import { nativeDialogsAvailable, showNativeDialog, type DialogAction } from "../lib/platform";
import { trailerFor } from "../lib/playback";
import { useNavigation, useRouter } from "../lib/router";
import { createStore } from "../lib/store";
import type { MetaPreview, Progress } from "../lib/types";
import { sizedArt } from "../lib/ui";
import { imdbUrl } from "./RatingRing";
import { openTrailer } from "./Trailer";
import { useCardMenuActions, type CardActionIcon, type CardMenuChoice } from "./shared/cardMenu";
import { PlaylistChecklist, usePlaylistChecklist } from "./title/PlaylistChecklist";
import { MenuItem, MenuPopup, MenuRoot, MenuSub } from "./ui/Menu";

interface Target {
  item: MetaPreview;
  entry?: Progress;
  episode?: boolean;
  onRemoveContinue?: () => void;
  open?: () => void;
  linked?: boolean;
  x: number;
  y: number;
  key: number;
}

const targetStore = createStore<Target | null>(null);
let opened = 0;

export function menuPoint(e: ReactMouseEvent<HTMLElement>) {
  let { clientX: x, clientY: y } = e;
  if (!x && !y) {
    const r = e.currentTarget.getBoundingClientRect();
    x = r.left + Math.min(32, r.width / 2);
    y = r.top + Math.min(32, r.height / 2);
  }
  return { x, y };
}

export const openCardMenu = (item: MetaPreview, at: { x: number; y: number }, open?: () => void, { linked = true } = {}) =>
  targetStore.set({ item, open, linked, ...at, key: ++opened });

/** Spread on a card: `<button {...cardMenu(item)}>`. */
export const cardMenu = (item: MetaPreview, entry?: Progress, { episode = false, onRemoveContinue }: { episode?: boolean; onRemoveContinue?: () => void } = {}) => ({
  onContextMenu: (e: ReactMouseEvent<HTMLElement>) => {
    e.preventDefault();
    e.stopPropagation();
    targetStore.set({ item, entry, episode, onRemoveContinue, ...menuPoint(e), key: ++opened });
  },
});

/** Referentially stable `{ onContextMenu }` prop for memoized cards (`useCardMenu(item, entry)`). */
export function useCardMenu(
  item: MetaPreview,
  entry?: Progress,
  opts?: { episode?: boolean; onRemoveContinue?: () => void },
) {
  const latest = useRef({ item, entry, opts });
  latest.current = { item, entry, opts };
  return useMemo(
    () => ({
      onContextMenu: (e: ReactMouseEvent<HTMLElement>) => {
        e.preventDefault();
        e.stopPropagation();
        const { item: it, entry: en, opts: o } = latest.current;
        targetStore.set({ item: it, entry: en, episode: o?.episode ?? false, onRemoveContinue: o?.onRemoveContinue, ...menuPoint(e), key: ++opened });
      },
    }),
    [],
  );
}

export const CardMenuHost = memo(function CardMenuHost() {
  const target = targetStore.use();
  if (!target) return null;
  return target.linked === false ? <UnlinkedMenu key={target.key} target={target} /> : <OpenMenu key={target.key} target={target} />;
});

const ICONS: Record<CardActionIcon, ComponentType<SVGProps<SVGSVGElement>>> = {
  play: PlayIcon, info: InformationCircleIcon, trailer: FilmIcon, watched: CheckCircleIcon,
  reset: ArrowUturnLeftIcon, close: XMarkIcon, plus: PlusIcon, minus: MinusCircleIcon,
  check: CheckIcon, playlist: QueueListIcon, hidden: EyeSlashIcon, shown: EyeIcon,
  external: ArrowTopRightOnSquareIcon, similar: SparklesIcon,
};

const iconOf = (k: CardActionIcon) => { const Icon = ICONS[k]; return <Icon aria-hidden strokeWidth={1.6} />; };
const pointAnchor = (x: number, y: number) => ({ getBoundingClientRect: () => DOMRect.fromRect({ x, y, width: 0, height: 0 }) });
type Choices = { detail?: string; groups: CardMenuChoice[][]; settled: boolean };

function UnlinkedMenu({ target }: { target: Target }) {
  const { navigate } = useNavigation();
  const choices: Choices = {
    groups: [[{
      id: "open",
      label: target.item.type === "series" ? "Go to Show" : "Go to Movie",
      icon: "info",
      symbol: "info.circle",
      run: target.open ?? (() => navigate({ name: "detail", type: target.item.type, id: target.item.id, preview: target.item })),
    }]],
    settled: true,
  };
  return nativeDialogsAvailable ? <NativeMenu target={target} choices={choices} /> : <WebMenu target={target} choices={choices} />;
}

function OpenMenu({ target }: { target: Target }) {
  const { item } = target;
  const { tab } = useRouter();
  const imdb = imdbUrl(item.id);
  const choices = useCardMenuActions({
    item,
    entry: target.entry,
    episode: target.episode,
    open: target.open,
    onRemoveContinue: target.onRemoveContinue,
    extraPlay: (a) => [
      {
        id: "similar",
        label: "Find Similar",
        icon: "similar",
        symbol: "sparkles",
        run: () => {
          launchSimilarSearch(item.id, item.name);
          tab({ name: "search" });
        },
      },
      ...(a.trailerYtId || item.id.startsWith("tt")
        ? [{ id: "trailer", label: "Play Trailer", icon: "trailer" as const, symbol: "film", run: () => openTrailer(trailerFor(item.name, item.id, a)) }]
        : []),
    ],
    extraGroup: () => !imdb ? [] : [
      { id: "imdb", label: "Open on IMDb", icon: "external", run: () => void api.openExternal(imdb) },
      ...(item.type === "movie" ? [{ id: "letterboxd", label: "Open on Letterboxd", icon: "external" as const, run: () => void api.openExternal(letterboxdUrl(item.id)) }] : []),
    ],
  });
  return nativeDialogsAvailable ? <NativeMenu target={target} choices={choices} /> : <WebMenu target={target} choices={choices} />;
}

function WebMenu({ target, choices }: { target: Target; choices: Choices }) {
  const { item, x, y } = target;
  const year = item.releaseInfo?.match(/\d{4}/)?.[0];
  const kind = item.type === "series" ? "Show" : item.type === "movie" ? "Movie" : undefined;
  const detail = choices.detail ?? ([year, kind].filter(Boolean).join(" · ") || undefined);
  const poster = sizedArt(item.poster, "w185");
  return (
    <MenuRoot open modal={false} onOpenChange={(open) => !open && targetStore.set(null)}>
      <MenuPopup anchor={pointAnchor(x, y)} side="bottom" align="start" sideOffset={4} collisionPadding={12} className="fam-menu" aria-label={`${item.name} options`}>
        <div className="fam-menu-head">
          <span className="fam-menu-art" aria-hidden>{poster && <img src={poster} alt="" decoding="async" />}</span>
          <span className="fam-menu-name"><strong>{item.name}</strong>{detail && <span>{detail}</span>}</span>
        </div>
        {choices.groups.map((group) => (
          <div key={group[0].id} className="fam-menu-group" role="group">
            {group.map((c) => c.playlists ? (
              <MenuSub key={c.id} icon={iconOf(c.icon)} label={c.label} popupClassName="fam-menu fam-menu-sub">
                <PlaylistChecklist item={item} look="menu" />
              </MenuSub>
            ) : (
              <MenuItem key={c.id} icon={iconOf(c.icon)} disabled={c.disabled} onClick={() => c.run?.()}>
                {c.destructive ? <span className="fam-menu-danger">{c.label}</span> : c.label}
              </MenuItem>
            ))}
          </div>
        ))}
      </MenuPopup>
    </MenuRoot>
  );
}

const SETTLE_MS = 800;
let nativeShown = 0;
const NEW_PLAYLIST = "playlist:new";
const playlistId = (id: string) => `playlist:${id}`;

function NativeMenu({ target, choices }: { target: Target; choices: Choices }) {
  const playlists = usePlaylistChecklist(target.item);
  const latest = useRef({ choices, playlists });
  latest.current = { choices, playlists };
  const [waited, setWaited] = useState(false);
  useEffect(() => {
    const t = setTimeout(() => setWaited(true), SETTLE_MS);
    return () => clearTimeout(t);
  }, []);
  const ready = choices.settled || waited;

  useEffect(() => {
    if (!ready || nativeShown === target.key) return;
    nativeShown = target.key;
    const { choices: curChoices, playlists: curPlaylists } = latest.current;
    const offered = curChoices.groups.flat().filter((c) => !c.disabled);
    const children: DialogAction[] = [
      ...curPlaylists.rows.map((r) => ({ id: playlistId(r.id), label: r.name, style: "default", checked: r.has }) as const),
      ...(curPlaylists.full ? [] : [{ id: NEW_PLAYLIST, label: "New Playlist", style: "default" } as const]),
    ];
    const actions = curChoices.groups.flatMap((group, i) =>
      group.filter((c) => !c.disabled).map((c): DialogAction => ({
        id: c.id, label: c.label, style: c.destructive ? "destructive" : "default", group: i,
        ...(c.symbol ? { symbol: c.symbol } : {}), ...(c.playlists ? { children } : {}),
      })),
    );
    showNativeDialog({ kind: "menu", title: target.item.name, message: curChoices.detail, anchor: { x: target.x, y: target.y, width: 0, height: 0 }, actions })
      .then((picked) => {
        const { playlists: pl } = latest.current;
        if (picked === NEW_PLAYLIST) return void pl.create();
        const row = pl.rows.find((r) => playlistId(r.id) === picked);
        if (row) return pl.toggle(row);
        offered.find((c) => c.id === picked && !c.playlists)?.run?.();
      })
      .catch(warnFailed("card menu"))
      .finally(() => targetStore.set(null));
  }, [ready, target]);
  return null;
}

export const letterboxdUrl = (imdbId: string) => `https://letterboxd.com/imdb/${imdbId}/`;
