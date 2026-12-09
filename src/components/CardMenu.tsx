import ArrowTopRightOnSquareIcon from "@heroicons/react/24/outline/ArrowTopRightOnSquareIcon";
import ArrowUturnLeftIcon from "@heroicons/react/24/outline/ArrowUturnLeftIcon";
import BarsArrowDownIcon from "@heroicons/react/24/outline/BarsArrowDownIcon";
import BarsArrowUpIcon from "@heroicons/react/24/outline/BarsArrowUpIcon";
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
import { memo, useEffect, useMemo, useRef, type ComponentType, type MouseEvent as ReactMouseEvent, type SVGProps } from "react";
import "../styles/ui/card-menu.css";
import { api } from "../lib/api";
import { launchSimilarSearch } from "../lib/catalog";
import { useT } from "../lib/i18n";
import { trailerFor } from "../lib/playback";
import { useNavigation, useRouter } from "../lib/router";
import { createStore } from "../lib/store";
import type { MetaPreview, Progress } from "../lib/types";
import { sizedArt } from "../lib/ui";
import { imdbUrl } from "./RatingRing";
import { openTrailer } from "./Trailer";
import { useCardMenuActions, type CardActionIcon, type CardMenuChoice } from "./shared/cardMenu";
import { PlaylistChecklist } from "./title/PlaylistChecklist";
import { MenuItem, MenuPopup, MenuRoot, MenuSub } from "./ui/Menu";

interface Target {
  item: MetaPreview;
  entry?: Progress;
  episode?: boolean;
  onRemoveContinue?: () => void;
  onMarkUpToHere?: () => void;
  markUpToLabel?: string;
  open?: () => void;
  linked?: boolean;
  x: number;
  y: number;
  key: number;
}

const targetStore = createStore<Target | null>(null);
let opened = 0;

/** Reserves a monotonic token for async callers (e.g. AnimeCard) so stale resolutions cannot overwrite newer menus or fire after teardown. */
export const claimCardMenuToken = () => ++opened;
export const isCardMenuTokenCurrent = (token: number) => token === opened;
export const cancelCardMenu = () => {
  opened++;
  targetStore.set(null);
};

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

export interface CardMenuOptions {
  episode?: boolean;
  onRemoveContinue?: () => void;
  onMarkUpToHere?: () => void;
  markUpToLabel?: string;
}

/** Spread on a card: `<button {...cardMenu(item)}>`. */
export const cardMenu = (item: MetaPreview, entry?: Progress, { episode = false, onRemoveContinue, onMarkUpToHere, markUpToLabel }: CardMenuOptions = {}) => ({
  onContextMenu: (e: ReactMouseEvent<HTMLElement>) => {
    e.preventDefault();
    e.stopPropagation();
    targetStore.set({ item, entry, episode, onRemoveContinue, onMarkUpToHere, markUpToLabel, ...menuPoint(e), key: ++opened });
  },
});

/** Referentially stable `{ onContextMenu }` prop for memoized cards (`useCardMenu(item, entry)`). */
export function useCardMenu(
  item: MetaPreview,
  entry?: Progress,
  opts?: CardMenuOptions,
) {
  const latest = useRef({ item, entry, opts });
  latest.current = { item, entry, opts };
  return useMemo(
    () => ({
      onContextMenu: (e: ReactMouseEvent<HTMLElement>) => {
        e.preventDefault();
        e.stopPropagation();
        const { item: it, entry: en, opts: o } = latest.current;
        targetStore.set({
          item: it,
          entry: en,
          episode: o?.episode ?? false,
          onRemoveContinue: o?.onRemoveContinue,
          onMarkUpToHere: o?.onMarkUpToHere,
          markUpToLabel: o?.markUpToLabel,
          ...menuPoint(e),
          key: ++opened,
        });
      },
    }),
    [],
  );
}

export const CardMenuHost = memo(function CardMenuHost() {
  const target = targetStore.use();
  useEffect(() => () => cancelCardMenu(), []);
  if (!target) return null;
  return target.linked === false ? <UnlinkedMenu key={target.key} target={target} /> : <OpenMenu key={target.key} target={target} />;
});

function PinIcon(props: SVGProps<SVGSVGElement>) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeLinecap="round" strokeLinejoin="round" {...props}>
      <path d="M12 17v5" />
      <path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z" />
    </svg>
  );
}

function UnpinIcon(props: SVGProps<SVGSVGElement>) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeLinecap="round" strokeLinejoin="round" {...props}>
      <path d="M12 17v5" />
      <path d="M15 9.34V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H7.89" />
      <path d="M2 2l20 20" />
      <path d="M9 9v1.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h11" />
    </svg>
  );
}

const ICONS: Record<CardActionIcon, ComponentType<SVGProps<SVGSVGElement>>> = {
  play: PlayIcon, info: InformationCircleIcon, trailer: FilmIcon, watched: CheckCircleIcon,
  reset: ArrowUturnLeftIcon, close: XMarkIcon, plus: PlusIcon, minus: MinusCircleIcon,
  check: CheckIcon, playlist: QueueListIcon, hidden: EyeSlashIcon, shown: EyeIcon,
  external: ArrowTopRightOnSquareIcon, similar: SparklesIcon,
  playNext: BarsArrowUpIcon, queueAdd: BarsArrowDownIcon, queueRemove: MinusCircleIcon,
  pin: PinIcon, unpin: UnpinIcon,
};

const iconOf = (k: CardActionIcon) => { const Icon = ICONS[k]; return <Icon aria-hidden strokeWidth={1.6} />; };
const pointAnchor = (x: number, y: number) => ({ getBoundingClientRect: () => DOMRect.fromRect({ x, y, width: 0, height: 0 }) });
type Choices = { detail?: string; groups: CardMenuChoice[][]; settled: boolean };

function UnlinkedMenu({ target }: { target: Target }) {
  const t = useT();
  const { navigate } = useNavigation();
  const choices: Choices = {
    groups: [[{
      id: "open",
      label: target.item.type === "series" ? t("browse.menu.goToShow") : t("browse.menu.goToMovie"),
      icon: "info",
      symbol: "info.circle",
      run: target.open ?? (() => navigate({ name: "detail", type: target.item.type, id: target.item.id, preview: target.item })),
    }]],
    settled: true,
  };
  return <WebMenu target={target} choices={choices} />;
}

function OpenMenu({ target }: { target: Target }) {
  const t = useT();
  const { item } = target;
  const { tab } = useRouter();
  const imdb = imdbUrl(item.id);
  const choices = useCardMenuActions({
    item,
    entry: target.entry,
    episode: target.episode,
    open: target.open,
    onRemoveContinue: target.onRemoveContinue,
    onMarkUpToHere: target.onMarkUpToHere,
    markUpToLabel: target.markUpToLabel,
    extraPlay: (a) => [
      {
        id: "similar",
        label: t("browse.menu.findSimilar"),
        icon: "similar",
        symbol: "sparkles",
        run: () => {
          launchSimilarSearch(item.id, item.name);
          tab({ name: "search" });
        },
      },
      ...(a.trailerYtId || item.id.startsWith("tt")
        ? [{ id: "trailer", label: t("browse.menu.playTrailer"), icon: "trailer" as const, symbol: "film", run: () => openTrailer(trailerFor(item.name, item.id, a)) }]
        : []),
    ],
    extraGroup: () => !imdb ? [] : [
      { id: "imdb", label: t("browse.menu.openOnImdb"), icon: "external", run: () => void api.openExternal(imdb) },
      ...(item.type === "movie" ? [{ id: "letterboxd", label: t("browse.menu.openOnLetterboxd"), icon: "external" as const, run: () => void api.openExternal(letterboxdUrl(item.id)) }] : []),
    ],
  });
  return <WebMenu target={target} choices={choices} />;
}

function WebMenu({ target, choices }: { target: Target; choices: Choices }) {
  const t = useT();
  const { item, x, y } = target;
  const year = item.releaseInfo?.match(/\d{4}/)?.[0];
  const kind = item.type === "series" ? t("browse.show") : item.type === "movie" ? t("media.movie") : undefined;
  const detail = choices.detail ?? ([year, kind].filter(Boolean).join(" · ") || undefined);
  const poster = sizedArt(item.poster, "w185");
  return (
    <MenuRoot open modal={false} onOpenChange={(open) => !open && targetStore.set(null)}>
      <MenuPopup anchor={pointAnchor(x, y)} side="bottom" align="start" sideOffset={4} collisionPadding={12} className="fam-menu" aria-label={t("browse.menu.optionsForTitle", { title: item.name })}>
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

export const letterboxdUrl = (imdbId: string) => `https://letterboxd.com/imdb/${imdbId}/`;
