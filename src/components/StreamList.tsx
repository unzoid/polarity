import { useCallback, useState } from "react";
import { useT } from "../lib/i18n";
import { useNavigation } from "../lib/router";
import { openSettings, type PageId } from "../lib/settings";
import type { ContentType, RankedStream } from "../lib/types";
import { SourceFilterBar } from "./SourceFilters";
import { TvSourceMenu } from "./SourceInfo";
import { sourcesEmptyInfo, StreamResultsBody, streamKey, useSourcesController } from "./shared/sources";
import { Button } from "./ui/Button";
import { Skeleton } from "./ui/Skeleton";

export { streamKey };

export function StreamList({ type, metaId, videoId, currentKey, onPick, tv = false }: { type: ContentType; metaId?: string; videoId: string; currentKey?: string; onPick: (s: RankedStream) => void; tv?: boolean }) {
  const t = useT();
  const { tab } = useNavigation();
  const showSettings = (page: PageId) => (tv ? tab({ name: "settings", page }) : openSettings(page));
  const ctrl = useSourcesController({ type, metaId, videoId, onPick, tv, includeBest: true });
  const { data, isLoading, f } = ctrl;
  const [menu, setMenu] = useState<{ s: RankedStream; anchor: HTMLElement } | null>(null);
  const openMenu = useCallback((s: RankedStream, anchor: HTMLElement) => setMenu({ s, anchor }), []);

  if (isLoading) {
    return (
      <div className="stream-list" aria-busy="true" aria-label={t("player.sources.loadingAria")}>
        {[0, 1, 2, 3, 4].map((i) => (
          <div key={i} className="stream-skeleton-row" data-featured={i === 0 || undefined} aria-hidden>
            <Skeleton className="stream-skeleton-lead" />
            <div className="stream-skeleton-text">
              <div className="stream-skeleton-main">
                <Skeleton shape="line" width={i === 0 ? "5.5rem" : "4.5rem"} height="0.95rem" />
                <Skeleton className="stream-skeleton-badge" />
                {i < 2 && <Skeleton className="stream-skeleton-badge" />}
              </div>
              <Skeleton shape="line" width={i % 2 === 0 ? "62%" : "48%"} height="0.75rem" />
            </div>
            <Skeleton shape="line" width="3.25rem" height="0.85rem" />
          </div>
        ))}
      </div>
    );
  }

  const empty = sourcesEmptyInfo(ctrl, tv, 18, showSettings);
  if (empty) {
    return (
      <div className="stream-empty">
        <p className="t-body muted">{empty.message}</p>
        <div className="stream-empty-actions">
          {empty.actions.map((a) => (
            <Button key={a.label} variant={a.muted ? "plain" : "glass"} onClick={a.onClick}>
              {a.icon}
              {a.label}
            </Button>
          ))}
        </div>
      </div>
    );
  }
  if (!data) return null;

  return (
    <div className="stream-list">
      <SourceFilterBar f={f} tv={tv} />
      <StreamResultsBody
        ctrl={ctrl}
        variant="list"
        currentKey={currentKey}
        onMenu={tv ? openMenu : undefined}
        kickerClass="stream-group-label t-micro faint"
        footerClass="stream-footer"
        statusClass="stream-status t-caption"
        noteClass="stream-failed t-caption faint"
        emptyNoMatch={
          <div className="stream-empty">
            <p className="t-body muted">{t("player.sources.noFilterMatches")}</p>
            <Button variant="glass" onClick={f.clear}>{t("player.sources.clearFilters")}</Button>
          </div>
        }
        renderMore={(remaining, loadMore) => <Button variant="plain" size="sm" onClick={loadMore}>{t("player.sources.showMoreLeft", { count: remaining })}</Button>}
      />
      {menu && (
        <TvSourceMenu
          anchor={menu.anchor}
          onClose={() => (setMenu(null), menu.anchor.focus({ preventScroll: true }))}
          onInfo={() => (setMenu(null), ctrl.showInfo(menu.s, menu.anchor))}
          onPlay={() => (setMenu(null), onPick(menu.s))}
        />
      )}
      {ctrl.info.panel}
    </div>
  );
}

