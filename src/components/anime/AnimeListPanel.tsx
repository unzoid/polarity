import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { Anime } from "../../lib/anime";
import { useT, type TranslateFn } from "../../lib/i18n";
import {
  changeEntry, fitScore, LIST_STATUSES, listClient, liveLink, removeEntry, scoreScale, SignedOut,
  useListLink, useSeenEntry, type EntryChange, type ListEntry, type ListService, type ListStatus, type ScoreScale,
} from "../../lib/lists";
import { Check, ChevronDown, Minus, Plus, Trash } from "../icons";
import { buttonClass, IconButton } from "../ui/Button";
import { MenuItem, MenuPopup, MenuRoot, MenuSeparator, MenuTrigger } from "../ui/Menu";
import { TextField } from "../ui/TextField";

function listStatusLabel(t: TranslateFn, service: ListService, status: ListStatus): string {
  switch (status) {
    case "CURRENT": return t("anime.list.statusCurrent");
    case "PLANNING": return service === "mal" ? t("anime.list.statusPlanningMal") : t("anime.list.statusPlanning");
    case "COMPLETED": return t("anime.list.statusCompleted");
    case "PAUSED": return service === "mal" ? t("anime.list.statusPausedMal") : t("anime.list.statusPaused");
    case "DROPPED": return t("anime.list.statusDropped");
    case "REPEATING": return service === "mal" ? t("anime.list.statusRepeatingMal") : t("anime.list.statusRepeating");
  }
}

/** The anime's entries on each list service the profile has linked (AniList, MyAnimeList). */
export function AnimeListPanels({ anime }: { anime: Anime }) {
  const mal = anime.idMal;
  return (
    <>
      <AnimeListPanel service="anilist" mediaId={anime.id} anime={anime} />
      {mal != null && Number.isSafeInteger(mal) && mal > 0 && <AnimeListPanel service="mal" mediaId={mal} anime={anime} />}
    </>
  );
}

function AnimeListPanel({ service, mediaId, anime }: { service: ListService; mediaId: number; anime: Anime }) {
  const t = useT();
  const { space, link, state } = useListLink(service), client = listClient(service), qc = useQueryClient();
  const key = [service, "entry", space, link?.userId, mediaId];
  const fresh = useQuery({
    queryKey: key,
    queryFn: async ({ signal }) => {
      const live = await liveLink(service, space);
      if (!live) throw new SignedOut(client.name);
      return client.entryFor(live.userId, mediaId, { token: live.token, signal });
    },
    enabled: state === "linked", staleTime: 0, gcTime: 0,
    retry: (n, e) => !(e instanceof SignedOut) && n < 1, refetchOnWindowFocus: false,
  });
  const seen = useSeenEntry(service, mediaId);
  if (!link || state === "none" || state === undefined) return null;

  const title = <h2 className="t-title2 anime-section-title">{t("anime.list.yourService", { service: client.name })}</h2>;
  if (state !== "linked" || fresh.error instanceof SignedOut) return <>{title}<p className="anime-list-note t-caption">{t("anime.list.signedOutNote", { service: client.name })}</p></>;
  if (fresh.isPending && !seen) return <>{title}<p className="anime-list-note t-caption">{t("anime.list.reading")}</p></>;

  const entry: ListEntry | null = fresh.isSuccess ? fresh.data : (seen ?? null);
  const change = (c: EntryChange) => qc.setQueryData(key, changeEntry(service, space, mediaId, entry, c));
  const remove = () => { removeEntry(service, space, mediaId); qc.setQueryData(key, null); };
  const total = anime.episodes ?? null;

  return (
    <>
      {title}
      <section className="anime-list" aria-label={t("anime.list.entryAria", { service: client.name })}>
        <MenuRoot>
          <MenuTrigger className={buttonClass(entry ? "glass" : "primary")}>{entry ? listStatusLabel(t, service, entry.status) : t("anime.list.addToList")}<ChevronDown size={16} /></MenuTrigger>
          <MenuPopup aria-label={t("anime.list.statusAria", { service: client.name })} align="start">
            {LIST_STATUSES.map((s) => <MenuItem key={s} icon={<span className="menu-check">{entry?.status === s && <Check />}</span>} onClick={() => change({ status: s })}>{listStatusLabel(t, service, s)}</MenuItem>)}
            {entry && <><MenuSeparator /><MenuItem icon={<Trash size={15} />} onClick={remove}>{t("anime.list.removeFromList")}</MenuItem></>}
          </MenuPopup>
        </MenuRoot>
        {entry && (
          <>
            <div className="anime-list-field">
              <span className="t-caption">{t("detail.episodes")}</span>
              <div className="anime-list-stepper">
                <IconButton label={t("anime.list.oneFewerAria")} disabled={entry.progress <= 0} onClick={() => change({ progress: entry.progress - 1 })}><Minus size={16} /></IconButton>
                <span className="tabular">{entry.progress}{total ? ` / ${total}` : ""}</span>
                <IconButton label={t("anime.list.oneMoreAria")} disabled={total != null && total > 0 && entry.progress >= total} onClick={() => change({ progress: entry.progress + 1 })}><Plus size={16} /></IconButton>
              </div>
            </div>
            <Score id={`anime-list-score-${service}`} value={entry.score} scale={scoreScale(link.scoreFormat)} onChange={(score) => change({ score })} />
          </>
        )}
      </section>
      {service === "mal" && <p className="anime-list-note t-caption">{t("anime.list.malApiNote")}</p>}
      {fresh.isError && <p className="anime-list-note t-caption">{t("anime.list.offlineNote", { service: client.name })}</p>}
    </>
  );
}

function Score({ id, value, scale, onChange }: { id: string; value: number; scale: ScoreScale; onChange: (n: number) => void }) {
  const t = useT();
  const [typed, setTyped] = useState(value ? String(value) : "");
  useEffect(() => setTyped(value ? String(value) : ""), [value]);
  const { labels } = scale;
  if (labels) {
    return (
      <div className="anime-list-field">
        <span className="t-caption">{t("anime.scoreTitle")}</span>
        <MenuRoot>
          <MenuTrigger className={buttonClass("glass")}>{value ? labels[value - 1] : t("anime.list.notScored")}<ChevronDown size={16} /></MenuTrigger>
          <MenuPopup aria-label={t("anime.scoreTitle")} align="start">
            {[0, ...labels.map((_, i) => i + 1)].map((n) => <MenuItem key={n} icon={<span className="menu-check">{value === n && <Check />}</span>} onClick={() => onChange(n)}>{n ? labels[n - 1] : t("anime.list.notScored")}</MenuItem>)}
          </MenuPopup>
        </MenuRoot>
      </div>
    );
  }
  const commit = () => {
    const n = typed.trim() ? fitScore(Number(typed), scale) : 0;
    if (n === null || n === value) return setTyped(value ? String(value) : "");
    onChange(n);
  };
  return (
    <form className="anime-list-field" onSubmit={(e) => { e.preventDefault(); commit(); }}>
      <label className="t-caption" htmlFor={id}>{t("anime.scoreTitle")}</label>
      <div className="anime-list-stepper">
        <TextField id={id} className="anime-list-score" inputMode="decimal" placeholder="–" value={typed} onChange={setTyped} onBlur={commit} autoComplete="off" />
        <span className="t-caption tabular">/ {scale.max}</span>
      </div>
    </form>
  );
}
