import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { MenuCheckItem, MenuItem, MenuPopup, MenuRoot, MenuSeparator, MenuTrigger } from "../../ui/Menu";
import { Tip } from "../../ui/Tooltip";
import type { CastDevice } from "../../player/chromecast";
import { sleepLabel } from "../../../lib/playback/sleepTimer";
import { WATCH_LOG } from "../../../lib/playback/watchLog";
import { useT } from "../../../lib/i18n";
import { cropModeLabel, shortcutText, type CropMode } from "../../../lib/settings";

export function bindMediaEvents(target: EventTarget, events: readonly string[], fn: EventListener) {
  for (const e of events) target.addEventListener(e, fn);
  return () => { for (const e of events) target.removeEventListener(e, fn); };
}

export function usePagedOptions<T extends { id: string }>(options: T[], selectedId: string | undefined, active: boolean, initial = 32, step = 32) {
  const selectedIdx = selectedId !== undefined ? options.findIndex((o) => o.id === selectedId) : -1;
  const minVisible = Math.max(initial, selectedIdx >= 0 ? selectedIdx + 8 : 0);
  const [limit, setLimit] = useState(minVisible);
  const listRef = useRef<HTMLDivElement>(null), sentinelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setLimit((prev) => (prev < minVisible ? minVisible : options.length <= initial ? minVisible : prev));
  }, [minVisible, options.length, initial]);

  const shown = options.length > limit ? options.slice(0, limit) : options;
  const remaining = options.length - shown.length;

  useEffect(() => {
    const node = sentinelRef.current;
    if (!active || !node || remaining <= 0 || typeof IntersectionObserver === "undefined") return;
    const io = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) setLimit((n) => Math.min(options.length, n + step));
    }, { root: listRef.current, rootMargin: "220px 0px" });
    io.observe(node);
    return () => io.disconnect();
  }, [active, remaining, options.length, limit, step]);

  return { shown, remaining, listRef, sentinelRef, loadMore: () => setLimit((n) => Math.min(options.length, n + step)) };
}

export function PlayerMenuButton({
  label, tipSide, triggerClass, triggerDataPanel, pressed, activeDot, icon, open, onOpenChange, sideOffset, popupProps, children,
}: {
  label: string; tipSide: "top" | "bottom"; triggerClass: string; triggerDataPanel?: string; pressed?: boolean;
  activeDot?: boolean;
  icon: ReactNode; open?: boolean; onOpenChange: (o: boolean) => void; sideOffset: number;
  popupProps: { className: string; style?: CSSProperties; backdrop?: ReactNode }; children: ReactNode;
}) {
  const [innerOpen, setInnerOpen] = useState(false);
  const isOpen = open ?? innerOpen;
  return (
    <MenuRoot modal={false} open={open} onOpenChange={(o) => { setInnerOpen(o); onOpenChange(o); }}>
      <Tip content={label} side={tipSide} disabled={isOpen}>
        <MenuTrigger className={triggerClass} aria-label={label} aria-pressed={pressed} data-panel={triggerDataPanel} data-dot={activeDot ? "true" : undefined}>{icon}</MenuTrigger>
      </Tip>
      <MenuPopup sideOffset={sideOffset} align="end" collisionPadding={12} aria-label={label} {...popupProps}>{children}</MenuPopup>
    </MenuRoot>
  );
}

export function CastMenuItems({ chromecast }: { chromecast: { casting: CastDevice | null; devices: CastDevice[]; start: (d: CastDevice) => void; stop: () => void } }) {
  const t = useT();
  return (
    <>
      {chromecast.devices.map((d) => (
        <MenuCheckItem key={d.id} checked={chromecast.casting?.id === d.id} onCheckedChange={() => (chromecast.casting?.id === d.id ? chromecast.stop() : chromecast.start(d))}>
          {d.name}
        </MenuCheckItem>
      ))}
      {chromecast.casting && <MenuItem onClick={chromecast.stop}>{t("player.cast.stopCasting")}</MenuItem>}
    </>
  );
}

export function MoreMenuItems({
  showPin, pinned, onTogglePin, showCrop, crop, onCycleCrop, showSleep, sleepLeft, onSleep,
  showParty, partyMembers, onParty, showMini, mini, onToggleMini,
  canShoot, shotSaved, onScreenshot, onRevealScreenshot,
  canHandOff, otherPlayers, onHandOff, watchLog, onCopyWatchLog,
  showBookmarks, bookmarksMeta, onBookmarks,
  showChapters, chaptersCount, onChapters,
  showPicture, pictureModified, onPicture,
  showStats, statsOpen, onToggleStats,
  showShortcuts, onShortcuts,
}: {
  showPin?: boolean; pinned: boolean; onTogglePin: () => void;
  showCrop?: boolean; crop?: CropMode; onCycleCrop?: () => void;
  showSleep?: boolean; sleepLeft: number | null; onSleep: () => void;
  showParty?: boolean; partyMembers?: number; onParty?: () => void;
  showMini?: boolean; mini?: boolean; onToggleMini?: () => void;
  canShoot: boolean; shotSaved: boolean; onScreenshot: () => void; onRevealScreenshot: () => void;
  canHandOff: boolean; otherPlayers: { id: string; name: string }[]; onHandOff: (p: { id: string; name: string }) => void;
  watchLog: boolean; onCopyWatchLog: () => void;
  showBookmarks?: boolean; bookmarksMeta?: string; onBookmarks?: () => void;
  showChapters?: boolean; chaptersCount?: number; onChapters?: () => void;
  showPicture?: boolean; pictureModified?: boolean; onPicture?: () => void;
  showStats?: boolean; statsOpen?: boolean; onToggleStats?: () => void;
  showShortcuts?: boolean; onShortcuts?: () => void;
}) {
  const t = useT();
  const hasTools = Boolean((showBookmarks && onBookmarks) || (showChapters && onChapters) || (showPicture && onPicture));
  const hasActions = Boolean(
    showPin ||
      (showCrop && crop && onCycleCrop) ||
      showSleep ||
      (showParty && onParty) ||
      (showMini && onToggleMini) ||
      canShoot ||
      (canHandOff && otherPlayers.length > 0),
  );
  const hasInfo = Boolean((showStats && onToggleStats) || (showShortcuts && onShortcuts) || (WATCH_LOG && watchLog));
  return (
    <>
      {showBookmarks && onBookmarks && (
        <MenuItem onClick={onBookmarks} meta={bookmarksMeta ?? "B"}>
          {t("player.menu.bookmarksAbLoop")}
        </MenuItem>
      )}
      {showChapters && onChapters && (
        <MenuItem onClick={onChapters} meta={chaptersCount ? `${chaptersCount}` : undefined}>
          {t("player.chapters.title")}
        </MenuItem>
      )}
      {showPicture && onPicture && (
        <MenuItem onClick={onPicture} meta={pictureModified ? t("player.menu.adjusted") : undefined}>
          {t("player.menu.pictureAdjustments")}
        </MenuItem>
      )}
      {hasTools && (hasActions || hasInfo) && <MenuSeparator />}
      {showPin && <MenuCheckItem checked={pinned} onCheckedChange={onTogglePin} meta={shortcutText("pinWindow")}>{t("player.shortcuts.pinWindow")}</MenuCheckItem>}
      {showCrop && crop && onCycleCrop && <MenuCheckItem checked={crop !== "fit"} onCheckedChange={onCycleCrop} meta={shortcutText("fill")}>{t("player.menu.cropValue", { mode: cropModeLabel(crop) })}</MenuCheckItem>}
      {showSleep && <MenuItem onClick={onSleep} meta={sleepLeft != null ? sleepLabel(sleepLeft) : undefined}>{t("player.menu.sleepTimer")}</MenuItem>}
      {showParty && onParty && <MenuItem onClick={onParty} meta={partyMembers ? `${partyMembers}` : undefined}>{t("social.watchParty")}</MenuItem>}
      {showMini && onToggleMini && <MenuCheckItem checked={!!mini} onCheckedChange={onToggleMini} meta={shortcutText("miniPlayer")}>{t("player.shortcuts.pictureInPicture")}</MenuCheckItem>}
      {canShoot && <MenuItem onClick={onScreenshot} meta={shortcutText("screenshot")}>{t("player.menu.saveScreenshot")}</MenuItem>}
      {canShoot && shotSaved && <MenuItem onClick={onRevealScreenshot}>{t("player.menu.showLastScreenshot")}</MenuItem>}
      {canHandOff && otherPlayers.map((pl) => <MenuItem key={pl.id} onClick={() => onHandOff(pl)}>{t("player.menu.playInExternal", { name: pl.name })}</MenuItem>)}
      {hasActions && hasInfo && <MenuSeparator />}
      {showStats && onToggleStats && (
        <MenuCheckItem checked={!!statsOpen} onCheckedChange={onToggleStats} meta="Shift+I">
          {t("player.menu.playbackInfo")}
        </MenuCheckItem>
      )}
      {showShortcuts && onShortcuts && (
        <MenuItem onClick={onShortcuts} meta="?">
          {t("player.shortcuts.title")}
        </MenuItem>
      )}
      {WATCH_LOG && watchLog && <MenuItem onClick={onCopyWatchLog}>Copy Watch Log</MenuItem>}
    </>
  );
}
