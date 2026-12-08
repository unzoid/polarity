import { useState, type RefObject } from "react";
import { useAccount } from "../../lib/account";
import { useT } from "../../lib/i18n";
import { deletePlaylists, useDownloads, usePlaylists, useUpNextContinueWatching } from "../../lib/library";
import { useLibrary, useWatchHistory } from "../../lib/net";
import { useNavigation } from "../../lib/router";
import { cardArtUrl } from "../../lib/ui";
import { IconChevronRight, IconDownload } from "../../phone/icons";
import { Avatar } from "../Avatar";
import { Img } from "../Img";
import { TrashFlow, type Selection } from "../library/Trash";

export function useMyLibrary() {
  const account = useAccount();
  const me = account.status !== "guest" ? account.profile : null;
  const { navigate, tab } = useNavigation();
  const { data: saved } = useLibrary();
  const { data: history } = useWatchHistory();
  const playlists = usePlaylists();
  const watching = useUpNextContinueWatching();
  const [importing, setImporting] = useState(false);
  return { me, saved, history, playlists, watching, importing, setImporting, navigate, tab };
}

export function useDownloadsSummary() {
  const { data: downloads } = useDownloads();
  const all = downloads ?? [];
  const active = all.filter((d) => d.state === "downloading" || d.state === "paused");
  const finished = all.filter((d) => d.state === "done");
  const received = active.reduce((n, d) => n + d.received, 0);
  const total = active.reduce((n, d) => n + (d.total ?? 0), 0);
  const fraction = total ? Math.min(1, received / total) : 0;
  const bytes = finished.reduce((n, d) => n + (d.total ?? d.received), 0);
  return { all, active, first: active[0], fraction, total, done: finished.length, bytes };
}

export function DownloadsSummaryCard({ variant }: { variant: "desk" | "phone" }) {
  const t = useT();
  const { navigate } = useNavigation();
  const { active, first, fraction, total, done } = useDownloadsSummary();
  const isDesk = variant === "desk";
  if (!isDesk && !active.length) return null;
  const p = isDesk ? "dk" : "ph";
  const pct = Math.round(fraction * 100);
  const art = first && (first.poster || first.background) ? cardArtUrl(first.poster ?? first.background, "poster") : undefined;
  const activeTitle = first
    ? (active.length === 1
      ? t("library.downloadsCard.downloadingOne", { name: first.name })
      : t("library.downloadsCard.downloadingMany", { count: active.length }))
    : "";
  const pctLabel = total ? `${pct}%` : t("library.downloadsCard.starting");

  return (
    <button type="button" className={`${p}-my-dl`} onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
      {!isDesk || art ? (
        <span className={`${p}-my-dl-art`}>{art && <Img src={art} alt="" />}</span>
      ) : (
        <span className="dk-my-dl-glyph"><IconDownload size={26} /></span>
      )}
      <span className={`${p}-my-dl-text`}>
        <strong>{isDesk ? t("library.downloads") : activeTitle}</strong>
        {isDesk ? (
          first ? (
            <>
              <small>{activeTitle} · {pctLabel}</small>
              <span className="dk-my-dl-bar"><i style={{ width: `${pct}%` }} /></span>
            </>
          ) : (
            <small>{done ? t("library.downloadsCard.readyOffline", { count: done }) : t("library.downloadsCard.emptyHint")}</small>
          )
        ) : (
          <>
            <span className="ph-my-dl-bar"><i style={{ width: `${pct}%` }} /></span>
            <small>{pctLabel}</small>
          </>
        )}
      </span>
      <IconChevronRight size={isDesk ? 22 : 18} />
    </button>
  );
}

export function MyProfileButton({ prefix, me, onClick }: { prefix: "dk" | "ph"; me: { avatar?: string; name?: string } | null; onClick: () => void }) {
  const t = useT();
  const isDesk = prefix === "dk";
  const sz = isDesk ? 16 : 14;
  return (
    <button type="button" className={`${prefix}-my-profile`} aria-label={t("nav.profiles")} onClick={onClick}>
      <Avatar id={me?.avatar ?? "guest"} className={`${prefix}-my-avatar`} />
      <span className={isDesk ? "dk-bar-title" : "ph-head-name"}>{me?.name ?? t("account.guestMode")}</span>
      <svg width={sz} height={sz} viewBox="0 0 14 14" aria-hidden><path d="M2.5 4.8h9L7 9.8z" fill="currentColor" /></svg>
    </button>
  );
}

export function PlaylistTrashFlow({ selection, scope }: { selection: Selection; scope: RefObject<HTMLElement | null> }) {
  const t = useT();
  return (
    <TrashFlow
      selection={selection}
      scope={scope}
      verb="Delete"
      title={(n) => t("library.playlist.deleteTitle", { count: n })}
      body={(n) => t("library.playlist.deleteBody", { count: n })}
      note={t("library.playlist.deleteNote")}
      selectedLabel={(n) => t("library.select.playlistsSelected", { count: n })}
      emptyPrompt={t("library.select.selectPlaylists")}
      actionLabel={(n) => t("library.select.deletePlaylists", { count: n })}
      onDelete={deletePlaylists}
    />
  );
}
