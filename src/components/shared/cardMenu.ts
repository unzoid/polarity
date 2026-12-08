import { useLayoutEffect, useState, type RefObject } from "react";
import { useT } from "../../lib/i18n";
import { useTitleActions } from "../../lib/library";
import { togglePinContinue, useContinuePrefs } from "../../lib/library/continuePrefs";
import { addToQueue, playNext, queueItemFromCard, queueKeyOf, removeFromQueue, usePlayQueue } from "../../lib/playback/playQueue";
import { useNavigation } from "../../lib/router";
import type { MetaPreview, Progress } from "../../lib/types";

export type CardActionIcon =
  | "play" | "info" | "trailer" | "watched" | "reset" | "close"
  | "plus" | "minus" | "check" | "playlist" | "hidden" | "shown" | "external" | "similar"
  | "playNext" | "queueAdd" | "queueRemove" | "pin" | "unpin";

export interface CardMenuChoice {
  id: string;
  label: string;
  icon: CardActionIcon;
  symbol?: string;
  run?: () => void;
  disabled?: boolean;
  destructive?: boolean;
  playlists?: boolean;
}

export function useCardMenuActions({
  item, entry, episode = false, tv = false, open, onRemoveContinue, onMarkUpToHere, markUpToLabel, onOpenPlaylists, onNavigate, wrapAction, extraPlay, extraGroup,
}: {
  item: MetaPreview;
  entry?: Progress;
  episode?: boolean;
  tv?: boolean;
  open?: () => void;
  onRemoveContinue?: () => void;
  onMarkUpToHere?: () => void;
  markUpToLabel?: string;
  onOpenPlaylists?: () => void;
  onNavigate?: () => void;
  wrapAction?: (fn: () => void) => () => void;
  extraPlay?: (a: ReturnType<typeof useTitleActions>) => CardMenuChoice[];
  extraGroup?: () => CardMenuChoice[];
}) {
  const t = useT();
  const { navigate } = useNavigation();
  const a = useTitleActions(item, entry);
  const queue = usePlayQueue();
  const continuePrefs = useContinuePrefs();
  const wrap = wrapAction ?? ((fn: () => void) => fn);
  const queueCandidate = queueItemFromCard(item, entry);
  const queued = !tv ? queue.find((q) => queueKeyOf(q) === queueKeyOf(queueCandidate)) : undefined;

  const play: CardMenuChoice[] = [
    ...(!tv && entry ? [{
      id: "play", label: a.entryInProgress ? t("detail.resume") : t("detail.play"), icon: "play" as const, symbol: "play",
      run: () => navigate({ name: "player", type: entry.type, metaId: entry.metaId, videoId: entry.videoId }),
    }] : []),
    {
      id: "open", label: a.isSeries ? t("browse.menu.goToShow") : t("browse.menu.goToMovie"), icon: "info", symbol: "info.circle",
      run: open ?? (() => { onNavigate?.(); navigate({ name: "detail", type: item.type, id: item.id, preview: item }); }),
    },
    ...(extraPlay ? extraPlay(a) : []),
  ];

  const queueActions: CardMenuChoice[] = !tv
    ? [
        {
          id: "play-next",
          label: t("browse.menu.playNext"),
          icon: "playNext",
          symbol: "text.insert",
          run: wrap(() => void playNext(queueCandidate)),
        },
        queued
          ? {
              id: "queue-remove",
              label: t("browse.menu.removeFromQueue"),
              icon: "queueRemove",
              symbol: "minus.circle",
              destructive: true,
              run: wrap(() => void removeFromQueue(queued.uid)),
            }
          : {
              id: "queue-add",
              label: t("browse.menu.addToQueue"),
              icon: "queueAdd",
              symbol: "text.append",
              run: wrap(() => void addToQueue(queueCandidate)),
            },
      ]
    : [];

  const watched: CardMenuChoice[] = [];
  if (a.episodeUnwatched) watched.push({ id: "episode-watched", label: t("browse.menu.markEpisodeWatched", { episode: a.episodeLabel ?? "" }), icon: "watched", symbol: "checkmark.circle", run: wrap(a.markEpisodeWatched) });
  if (!tv && a.episodeWatched) watched.push({ id: "episode-unwatched", label: t("browse.menu.markEpisodeUnwatched", { episode: a.episodeLabel ?? "" }), icon: "reset", symbol: "arrow.uturn.backward.circle", run: wrap(a.markEpisodeUnwatched) });
  if (!tv && episode && onMarkUpToHere) {
    watched.push({
      id: "episode-watched-up-to",
      label: markUpToLabel ?? t("browse.menu.markUpToHereWatched"),
      icon: "watched",
      symbol: "checkmark.circle",
      run: wrap(onMarkUpToHere),
    });
  }
  watched.push({
    id: "watched",
    label: a.isSeries
      ? (a.allWatched ? t("browse.menu.markShowUnwatched") : t("browse.menu.markShowWatched"))
      : (a.allWatched ? t("browse.menu.markMovieUnwatched") : t("browse.menu.markMovieWatched")),
    icon: a.allWatched ? "reset" : "watched", symbol: a.allWatched ? "arrow.uturn.backward.circle" : "checkmark.circle",
    disabled: !a.canToggleWatched, run: wrap(a.toggleWatched),
  });
  const continueMetaId = entry?.metaId ?? item.id;
  const isContinueItem = !tv && !episode && (a.entryInProgress || !!onRemoveContinue);
  const pinned = isContinueItem && continuePrefs.pinnedIds.includes(continueMetaId);
  if (isContinueItem) {
    watched.push({
      id: "continue-pin",
      label: pinned ? t("browse.continue.unpin") : t("browse.continue.pinToFront"),
      icon: pinned ? "unpin" : "pin",
      symbol: pinned ? "pin.slash" : "pin",
      run: wrap(() => { togglePinContinue(continueMetaId); }),
    });
  }
  if (a.entryInProgress || (!tv && onRemoveContinue)) {
    watched.push({
      id: "reset-entry", label: episode ? t("browse.menu.resetEpisodeProgress", { episode: a.episodeLabel ?? "" }) : t("browse.menu.removeFromContinue"),
      icon: episode ? "reset" : "close", destructive: !episode,
      run: wrap(() => (onRemoveContinue ? onRemoveContinue() : a.resetEntry())),
    });
  }
  if (a.hasProgress && !a.allWatched) {
    watched.push({ id: "reset-all", label: !tv && a.isSeries ? t("browse.menu.resetShowProgress") : t("browse.menu.resetProgress"), icon: "reset", run: wrap(a.resetAll) });
  }

  const keep: CardMenuChoice[] = [
    { id: "library", label: a.inLibrary ? t("library.removeFromLibrary") : t("detail.addToLibrary"), icon: a.inLibrary ? "minus" : "plus", symbol: a.inLibrary ? "minus.circle" : "plus", destructive: a.inLibrary, run: wrap(a.toggleLibrary) },
    { id: "playlists", label: a.inPlaylist ? (tv ? t("browse.menu.editPlaylists") : t("library.playlists")) : t("browse.menu.addToPlaylist"), icon: a.inPlaylist ? "check" : "playlist", symbol: "text.badge.plus", playlists: !tv, run: onOpenPlaylists },
    { id: "hide", label: a.hidden ? t("browse.menu.unhideTitle") : t("browse.menu.hideTitle"), icon: a.hidden && !tv ? "shown" : "hidden", symbol: a.hidden ? "eye" : "eye.slash", run: wrap(a.toggleHidden) },
  ];

  const out = extraGroup?.() ?? [];
  return {
    detail: a.episodeLabel && entry ? `${a.episodeLabel}${entry.episodeTitle ? ` · ${entry.episodeTitle}` : ""}` : undefined,
    groups: [play, queueActions, watched, keep, out].filter((g) => g.length),
    settled: a.settled,
  };
}

const EDGE = 24;
const GAP = 28;

export function useBesideAnchor(ref: RefObject<HTMLDivElement | null>, anchor: HTMLElement, frameSelector?: string) {
  const [place, setPlace] = useState<{ left: number; top: number; side: "left" | "right" } | null>(null);
  useLayoutEffect(() => {
    const menu = ref.current;
    const layer = menu?.parentElement;
    if (!menu || !layer) return;
    const measure = () => {
      const box = layer.getBoundingClientRect();
      const card = ((frameSelector && anchor.querySelector(frameSelector)) || anchor).getBoundingClientRect();
      const w = menu.offsetWidth;
      const h = menu.offsetHeight;
      const right = card.right - box.left + GAP;
      const side = right + w <= box.width - EDGE ? "right" : "left";
      const left = side === "right" ? right : card.left - box.left - GAP - w;
      const next = {
        left: Math.max(EDGE, Math.min(left, box.width - w - EDGE)),
        top: Math.max(EDGE, Math.min(card.top - box.top, box.height - h - EDGE)),
        side: side as "left" | "right",
      };
      setPlace((prev) => (prev && prev.left === next.left && prev.top === next.top && prev.side === next.side ? prev : next));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(menu);
    return () => ro.disconnect();
  }, [ref, anchor, frameSelector]);
  return place;
}
