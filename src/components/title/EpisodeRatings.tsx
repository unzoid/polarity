import { Dialog } from "@base-ui/react/dialog";
import { useId, useMemo, useRef, useState, type FocusEvent, type KeyboardEvent } from "react";
import { useT } from "../../lib/i18n";
import { formatRating, imdbVotes, moveInGrid, RATING_STEPS, ratingGrid, showImdbId, showRatingGrid, stepRange, withImdbRatings, type GridMove, type RatingGrid } from "../../lib/library";
import { useImdbEpisodeRatings } from "../../lib/net";
import type { Video } from "../../lib/types";
import { EdgeBlur } from "../EdgeBlur";
import { Close } from "../icons";
import { iconButtonClass } from "../ui/Button";
import { createTooltipController, Tooltip, TooltipArrow, TooltipContent, TooltipTrigger } from "../ui/Tooltip";
import { EpisodeRatingsViews } from "./EpisodeRatingsViews";

const KEYS_VERTICAL: Record<string, GridMove> = { ArrowUp: "left", ArrowDown: "right", ArrowLeft: "up", ArrowRight: "down", Home: "home", End: "end" };
const KEYS_HORIZONTAL: Record<string, GridMove> = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Home: "home", End: "end" };
const LEGEND = RATING_STEPS.map((s, i) => ({ ...s, i })).reverse();
const STEP_LABEL_KEYS = [
  "detail.ratings.stepBad",
  "detail.ratings.stepPoor",
  "detail.ratings.stepMixed",
  "detail.ratings.stepGood",
  "detail.ratings.stepGreat",
  "detail.ratings.stepExcellent",
  "detail.ratings.stepMasterpiece",
] as const;

export function useEpisodeRatings(videos: readonly Video[]): RatingGrid | null {
  const { data: imdb } = useImdbEpisodeRatings(useMemo(() => showImdbId(videos), [videos]));
  return useMemo(() => {
    const grid = ratingGrid(withImdbRatings(videos, imdb), undefined, imdbVotes(imdb));
    return showRatingGrid(grid) ? grid : null;
  }, [videos, imdb]);
}

export function EpisodeRatings({ videos, onOpen, tv = false }: { videos: readonly Video[]; onOpen: (v: Video) => void; tv?: boolean }) {
  const grid = useEpisodeRatings(videos);
  return grid ? <RatingsTable grid={grid} onOpen={onOpen} tv={tv} /> : null;
}

export function RatingsTable({ grid, onOpen, tv = false, dialog = false, legend = true, horizontal = false }: { grid: RatingGrid; onOpen: (v: Video) => void; tv?: boolean; dialog?: boolean; legend?: boolean; horizontal?: boolean }) {
  const t = useT();
  const heading = useId(), box = useRef<HTMLDivElement>(null);
  const first = useMemo(() => {
    for (let r = 0; r < grid.rows.length; r++) {
      const c = grid.rows[r].cells.findIndex((cell) => cell.released);
      if (c >= 0) return [r, c] as [number, number];
    }
    return null;
  }, [grid]);
  const activeCellRef = useRef<HTMLElement | null>(null);
  const firstRow = first?.[0] ?? -1;
  const firstCol = first?.[1] ?? -1;
  const [cellTip] = useState(() => createTooltipController<string>());

  const cellAt = (r: number, c: number) => box.current?.querySelector<HTMLElement>(`[data-r="${r}"][data-c="${c}"]`) ?? null;
  const moveRovingTab = (nextEl: HTMLElement | null) => {
    if (tv || !nextEl) return;
    const prev = activeCellRef.current ?? box.current?.querySelector<HTMLElement>('.episode-ratings-cell[tabindex="0"]') ?? null;
    if (prev && prev !== nextEl) prev.tabIndex = -1;
    nextEl.tabIndex = 0;
    activeCellRef.current = nextEl;
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const move = (horizontal ? KEYS_HORIZONTAL : KEYS_VERTICAL)[e.key];
    const from = (e.target as HTMLElement).closest<HTMLElement>("[data-r]");
    if (tv || !move || !from) return;
    e.preventDefault();
    const next = moveInGrid(grid, Number(from.dataset.r), Number(from.dataset.c), move);
    if (!next) return;
    const target = cellAt(...next);
    moveRovingTab(target);
    target?.focus({ preventScroll: true });
  };
  const onFocus = (e: FocusEvent<HTMLDivElement>) => {
    const el = e.target as HTMLElement;
    if (!el.dataset.r) return;
    moveRovingTab(el);
    el.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  };

  const shownCols = horizontal ? grid.columns + 1 : grid.rows.length, shownRows = horizontal ? grid.rows.length : grid.columns;
  const density = shownCols <= 8 && shownRows <= 14 ? "large" : shownCols <= 14 ? "medium" : "compact";
  const srHeader = (short: string, full: string) => <><span aria-hidden>{short}</span><span className="episode-ratings-sr">{full}</span></>;
  const avgCell = (row: RatingGrid["rows"][number], extraCls?: string, key?: number) => (
    <td key={key} className={extraCls ? `episode-ratings-average ${extraCls}` : "episode-ratings-average"} data-step={row.averageStep}>
      <span className="episode-ratings-avg">{row.average === undefined ? "–" : formatRating(row.average)}</span>
    </td>
  );

  const renderCell = (r: number, c: number, key: number) => {
    const cell = grid.rows[r].cells[c];
    if (!cell) return <td key={key} className="episode-ratings-empty" />;
    const v = cell.video, shown = cell.rating === undefined ? "–" : formatRating(cell.rating);
    const title = v.title
      ? t("detail.ratings.cellNameTitled", { season: v.season, episode: v.episode, title: v.title })
      : t("detail.ratings.cellName", { season: v.season, episode: v.episode });
    const code = v.title
      ? t("detail.ratings.cellCodeTitled", { season: v.season, episode: v.episode, title: v.title })
      : t("detail.ratings.cellCode", { season: v.season, episode: v.episode });
    const tipText = cell.released
      ? `${code} · ${cell.rating === undefined ? t("detail.ratings.noRating") : `★ ${shown}`}`
      : `${code} · ${t("detail.ratings.notOutYet")}`;
    return (
      <td key={key} data-step={cell.step}>
        {cell.released ? (
          <TooltipTrigger
            controller={cellTip} payload={tipText}
            render={<button type="button" className="episode-ratings-cell" data-r={r} data-c={c} tabIndex={tv || (r === firstRow && c === firstCol) ? 0 : -1} data-nav-default={(tv && r === firstRow && c === firstCol) || undefined} aria-label={cell.rating === undefined ? t("detail.ratings.cellNoRatingAria", { episode: title }) : t("detail.ratings.cellRatedAria", { episode: title, rating: shown })} onClick={() => onOpen(v)} />}
          >{shown}</TooltipTrigger>
        ) : (
          <TooltipTrigger controller={cellTip} payload={tipText} render={<span className="episode-ratings-cell" data-upcoming />}>
            <span aria-hidden>·</span><span className="episode-ratings-sr">{t("detail.ratings.cellNotOutAria", { episode: title })}</span>
          </TooltipTrigger>
        )}
      </td>
    );
  };

  return (
    <section className="episode-ratings" data-variant={tv ? "tv" : dialog ? "dialog" : undefined} data-axis={horizontal ? "horizontal" : "vertical"} data-density={density} aria-labelledby={dialog ? undefined : heading} aria-label={dialog ? t("detail.ratings.title") : undefined}>
      {!dialog && <h2 className={tv ? "tv-heading" : "t-title2"} id={heading}>{t("detail.ratings.title")}</h2>}
      {legend && <RatingsLegend />}
      <div className="episode-ratings-box" ref={box} onKeyDown={onKeyDown} onFocus={onFocus}>
        {!tv && (
          <Tooltip controller={cellTip} delay={220} type="description">
            <TooltipContent<string> className="ui-tip ui-tip-multi" side="top" sideOffset={7} collisionPadding={10} arrowPadding={8}>
              {({ payload }) => payload ? <><TooltipArrow className="ui-tip-arrow" /><span className="ui-tip-text">{payload}</span></> : null}
            </TooltipContent>
          </Tooltip>
        )}
        <table className="episode-ratings-table tabular">
          {horizontal ? (
            <>
              <thead><tr>
                <th scope="col" className="episode-ratings-corner"><span className="episode-ratings-sr">{t("detail.season")}</span></th>
                {Array.from({ length: grid.columns }, (_, c) => <th key={c} scope="col">{srHeader(t("detail.ratings.epShort", { episode: c + 1 }), t("media.episodeNumber", { episode: c + 1 }))}</th>)}
                <th scope="col" className="episode-ratings-avg-head">{srHeader(t("detail.ratings.avgShort"), t("detail.ratings.seasonAverage"))}</th>
              </tr></thead>
              <tbody>{grid.rows.map((row, r) => (
                <tr key={row.season}>
                  <th scope="row" className="episode-ratings-episode">{srHeader(t("detail.ratings.seasonShort", { season: row.season }), t("media.seasonNumber", { season: row.season }))}</th>
                  {Array.from({ length: grid.columns }, (_, c) => renderCell(r, c, c))}
                  {avgCell(row, "episode-ratings-average-col")}
                </tr>
              ))}</tbody>
            </>
          ) : (
            <>
              <thead><tr>
                <th scope="col" className="episode-ratings-corner"><span className="episode-ratings-sr">{t("detail.ratings.episode")}</span></th>
                {grid.rows.map((row) => <th key={row.season} scope="col">{srHeader(t("detail.ratings.seasonShort", { season: row.season }), t("media.seasonNumber", { season: row.season }))}</th>)}
              </tr></thead>
              <tbody>{Array.from({ length: grid.columns }, (_, c) => (
                <tr key={c}>
                  <th scope="row" className="episode-ratings-episode">{srHeader(t("detail.ratings.epShort", { episode: c + 1 }), t("media.episodeNumber", { episode: c + 1 }))}</th>
                  {grid.rows.map((row, r) => renderCell(r, c, row.season))}
                </tr>
              ))}</tbody>
              <tfoot><tr>
                <th scope="row" className="episode-ratings-episode">{srHeader(t("detail.ratings.avgShort"), t("detail.ratings.seasonAverage"))}</th>
                {grid.rows.map((row) => avgCell(row, undefined, row.season))}
              </tr></tfoot>
            </>
          )}
        </table>
      </div>
    </section>
  );
}

export const RatingsLegend = () => {
  const t = useT();
  return (
    <ul className="episode-ratings-legend" aria-label={t("detail.ratings.colourByRating")}>
      {LEGEND.map((s) => {
        const label = STEP_LABEL_KEYS[s.i] ? t(STEP_LABEL_KEYS[s.i]) : s.label;
        const next = RATING_STEPS[s.i + 1];
        const range = s.min === 0 && next ? t("detail.ratings.stepUnder", { max: String(next.min) }) : stepRange(s.i);
        return <li key={s.min} data-step={s.i}><span className="episode-ratings-swatch" aria-hidden />{label}<span className="episode-ratings-range tabular">{range}</span></li>;
      })}
    </ul>
  );
};

export function EpisodeRatingsDialog({ grid, title, open, onClose, onOpen }: { grid: RatingGrid; title: string; open: boolean; onClose: () => void; onOpen: (v: Video) => void }) {
  const t = useT();
  const card = useRef<HTMLDivElement>(null);
  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && onClose()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ratings-dialog-scrim"><EdgeBlur edge="bottom" layers={6} step={4} /></Dialog.Backdrop>
        <Dialog.Popup className="ratings-dialog" initialFocus={card} ref={card}>
          <Dialog.Title className="episode-ratings-sr">{t("detail.ratings.dialogTitle", { title })}</Dialog.Title>
          <Dialog.Close className={iconButtonClass("plain", "ratings-dialog-close")} aria-label={t("common.close")}><Close size={16} /></Dialog.Close>
          <EpisodeRatingsViews grid={grid} onOpen={(v) => { onClose(); onOpen(v); }} />
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
