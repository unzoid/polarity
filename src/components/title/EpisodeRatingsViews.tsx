import { memo, useMemo, useRef, useState, type CSSProperties } from "react";
import { AnimatedSwap } from "../../desk/EpisodeTools";
import { useLocale, useT, type TranslateFn } from "../../lib/i18n";
import { formatDate, formatNumber } from "../../lib/i18n/format";
import { formatRating, timeline, trend, type RatingCell, type RatingGrid } from "../../lib/library";
import type { Video } from "../../lib/types";
import { Dropdown } from "../Dropdown";
import { Segmented } from "../Segmented";
import { Switch } from "../ui/Switch";
import { Tip } from "../ui/Tooltip";
import { RatingsLegend, RatingsTable } from "./EpisodeRatings";

type View = "grid" | "wrapped" | "timeline" | "list";
type Axis = "vertical" | "horizontal";

const VIEW_IDS: readonly View[] = ["grid", "wrapped", "timeline", "list"];
const VIEW_KEY = "polar.episodeRatingsView", AXIS_KEY = "polar.episodeRatingsAxis";
const readStored = <T extends string>(key: string, valid: (v: string | null) => v is T, fallback: T): T => {
  try { const v = localStorage.getItem(key); return valid(v) ? v : fallback; } catch { return fallback; }
};
const writeStored = (key: string, val: string) => { try { localStorage.setItem(key, val); } catch { /* ignore */ } };

const stepStyle = (step?: number) => (step === undefined ? undefined : ({ "--step-fill": `var(--rating-${step})` } as CSSProperties));
const shownRating = (c: RatingCell) => (c.rating === undefined ? "–" : formatRating(c.rating));
const episodeName = (c: RatingCell, t: TranslateFn) =>
  c.video.title
    ? t("detail.ratings.cellNameTitled", { season: c.video.season, episode: c.video.episode, title: c.video.title })
    : t("detail.ratings.cellName", { season: c.video.season, episode: c.video.episode });

/** Episode Ratings views: Grid, Wrapped, Timeline, and Episode List, sharing one legend. */
export function EpisodeRatingsViews({ grid, onOpen, tv = false }: { grid: RatingGrid; onOpen: (v: Video) => void; tv?: boolean }) {
  const t = useT();
  const views = useMemo<{ id: View; label: string }[]>(
    () => [
      { id: "grid", label: t("detail.ratings.viewGrid") },
      { id: "wrapped", label: t("detail.ratings.viewWrapped") },
      { id: "timeline", label: t("detail.ratings.viewTimeline") },
      { id: "list", label: t("detail.ratings.viewEpisodeList") },
    ],
    [t],
  );
  const [view, setView] = useState<View>(() => readStored(VIEW_KEY, (v): v is View => VIEW_IDS.includes(v as View), "grid"));
  const [axis, setAxis] = useState<Axis>(() => readStored(AXIS_KEY, (v): v is Axis => v === "horizontal" || v === "vertical", "vertical"));
  const [dir, setDir] = useState(1);
  const byKey = useRef(false);
  const pick = (v: View) => { setDir(VIEW_IDS.indexOf(v) >= VIEW_IDS.indexOf(view) ? 1 : -1); setView(v); writeStored(VIEW_KEY, v); };
  const pickAxis = (next: Axis) => { if (next !== axis) { setDir(next === "horizontal" ? 1 : -1); setAxis(next); writeStored(AXIS_KEY, next); } };

  return (
    <div className="ratings-views" data-view={view}>
      <div className="ratings-views-bar" onKeyDownCapture={() => (byKey.current = true)} onPointerDownCapture={() => (byKey.current = false)}>
        <Segmented label={t("detail.ratings.chart")} value={view} onChange={pick} options={views} tv={tv} />
        {view === "grid" && (
          <div className="ratings-axis" role="radiogroup" aria-label={t("detail.ratings.gridOrientation")}>
            {([
              ["vertical", t("detail.ratings.verticalTip"), t("detail.ratings.verticalLabel"), false],
              ["horizontal", t("detail.ratings.horizontalTip"), t("detail.ratings.horizontalLabel"), true],
            ] as const).map(([id, tip, label, horiz]) => (
              <Tip key={id} content={tip} side="top">
                <button type="button" role="radio" aria-checked={axis === id} aria-label={label} onClick={() => pickAxis(id)}>
                  <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden>
                    {[2, 6.4, 10.8].map((pos, i) => (
                      <rect key={i} x={horiz ? 2.5 : pos} y={horiz ? pos : 2.5} width={horiz ? 11 : 3.2} height={horiz ? 3.2 : 11} rx="1" fill="currentColor" opacity={i === 0 ? undefined : i === 1 ? 0.72 : 0.45} />
                    ))}
                  </svg>
                </button>
              </Tip>
            ))}
          </div>
        )}
      </div>
      <AnimatedSwap activeKey={view === "grid" ? `grid-${axis}` : view} dir={dir} slide={56} instant={byKey.current} frameClass="ratings-views-frame" innerClass="" panelClass="ratings-views-panel">
        {view === "grid" ? <RatingsTable grid={grid} dialog legend={false} horizontal={axis === "horizontal"} onOpen={onOpen} tv={tv} />
          : view === "wrapped" ? <Wrapped grid={grid} onOpen={onOpen} tv={tv} />
          : view === "timeline" ? <Timeline grid={grid} onOpen={onOpen} tv={tv} />
          : <EpisodeList grid={grid} onOpen={onOpen} tv={tv} />}
      </AnimatedSwap>
      <RatingsLegend />
    </div>
  );
}

function Wrapped({ grid, onOpen, tv }: { grid: RatingGrid; onOpen: (v: Video) => void; tv: boolean }) {
  const t = useT();
  return (
    <div className="ratings-wrapped ratings-scroll" data-nav-scroll={tv ? "center" : undefined}>
      {grid.rows.map((row) => (
        <section key={row.season} aria-label={t("media.seasonNumber", { season: row.season })}>
          <h3 className="ratings-season-head">
            {t("media.seasonNumber", { season: row.season })}
            {row.average !== undefined && <span className="ratings-season-avg" data-step={row.averageStep} style={stepStyle(row.averageStep)}>{formatRating(row.average)}</span>}
          </h3>
          <div className="ratings-wrapped-tiles">
            {row.cells.map((cell, i) => cell.released ? (
              <button key={i} type="button" className="ratings-tile" data-step={cell.step} style={stepStyle(cell.step)} aria-label={cell.rating === undefined ? t("detail.ratings.cellNoRatingAria", { episode: episodeName(cell, t) }) : t("detail.ratings.cellRatedAria", { episode: episodeName(cell, t), rating: shownRating(cell) })} title={cell.video.title || undefined} onClick={() => onOpen(cell.video)}>
                <span className="ratings-tile-head" aria-hidden><span className="ratings-tile-ep">{t("detail.ratings.epShort", { episode: i + 1 })}</span>{cell.video.title && <span className="ratings-tile-title">{cell.video.title}</span>}</span>
                <span className="ratings-tile-num" aria-hidden>{shownRating(cell)}</span>
              </button>
            ) : null)}
          </div>
        </section>
      ))}
    </div>
  );
}

function EpisodeList({ grid, onOpen, tv }: { grid: RatingGrid; onOpen: (v: Video) => void; tv: boolean }) {
  const t = useT();
  const { locale } = useLocale();
  const [season, setSeason] = useState(grid.rows[0]?.season ?? 1);
  const row = grid.rows.find((r) => r.season === season) ?? grid.rows[0];
  return (
    <div className="ratings-list">
      <div className="ratings-list-head">
        <Dropdown label={t("detail.season")} size={tv ? "large" : "default"} value={String(row.season)} onChange={(v) => setSeason(Number(v))} options={grid.rows.map((r) => ({ value: String(r.season), label: t("media.seasonNumber", { season: r.season }) }))} />
        {row.average !== undefined && <span className="ratings-list-avg t-callout">{t("detail.ratings.seasonAverage")}<span className="ratings-season-avg" data-step={row.averageStep} style={stepStyle(row.averageStep)}>{formatRating(row.average)}</span></span>}
      </div>
      <ol className="ratings-list-rows ratings-scroll" data-nav-scroll={tv ? "center" : undefined}>
        {row.cells.map((cell, i) => (
          <li key={i}>
            <button type="button" className="ratings-list-row" disabled={!cell.released} onClick={() => onOpen(cell.video)}>
              <span className="ratings-list-badge" data-step={cell.step} style={stepStyle(cell.step)}>{cell.released ? shownRating(cell) : "·"}</span>
              <span className="ratings-list-text">
                <span className="ratings-list-title">{cell.video.title || t("media.episodeNumber", { episode: cell.video.episode })}</span>
                <span className="ratings-list-sub tabular">{t("media.episodeNumber", { episode: i + 1 })}{cell.released ? ` · ${formatDate(cell.video.released, undefined, locale)}` : ` · ${t("detail.ratings.notOutYet")}`}</span>
              </span>
              {cell.votes ? (
                <span className="ratings-list-votes tabular">
                  {cell.votes >= 1000
                    ? t("detail.ratings.votesCompact", { votes: formatNumber(cell.votes, { notation: "compact", maximumFractionDigits: 1 }, locale) })
                    : t("detail.ratings.votes", { count: cell.votes })}
                </span>
              ) : <span />}
            </button>
          </li>
        ))}
      </ol>
    </div>
  );
}

const W = 880, H = 320, PAD = { left: 36, right: 14, top: 22, bottom: 30 }, LABEL_GAP = 34;
type Point = { x: number; rating: number; step: number; label: string; video?: Video };

/** Monotone cubic curve (Fritsch–Carlson) that never overshoots points. */
export function smoothPath(xs: readonly number[], ys: readonly number[]): string {
  const n = xs.length;
  if (n === 0) return "";
  if (n < 3) return xs.map((x, i) => `${i ? "L" : "M"}${x.toFixed(1)},${ys[i].toFixed(1)}`).join("");
  const d = xs.slice(1).map((x, i) => (ys[i + 1] - ys[i]) / (x - xs[i]));
  const m = xs.map((_, i) => (i === 0 ? d[0] : i === n - 1 ? d[n - 2] : d[i - 1] * d[i] <= 0 ? 0 : (d[i - 1] + d[i]) / 2));
  for (let i = 0; i < n - 1; i++) {
    if (d[i] === 0) { m[i] = m[i + 1] = 0; continue; }
    const a = m[i] / d[i], b = m[i + 1] / d[i], s = a * a + b * b;
    if (s > 9) { const t = 3 / Math.sqrt(s); m[i] = t * a * d[i]; m[i + 1] = t * b * d[i]; }
  }
  let path = `M${xs[0].toFixed(1)},${ys[0].toFixed(1)}`;
  for (let i = 0; i < n - 1; i++) {
    const h = (xs[i + 1] - xs[i]) / 3;
    path += `C${(xs[i] + h).toFixed(1)},${(ys[i] + m[i] * h).toFixed(1)} ${(xs[i + 1] - h).toFixed(1)},${(ys[i + 1] - m[i + 1] * h).toFixed(1)} ${xs[i + 1].toFixed(1)},${ys[i + 1].toFixed(1)}`;
  }
  return path;
}

export function spacedLabels(centres: readonly number[], gap = LABEL_GAP): boolean[] {
  let last = -Infinity;
  return centres.map((c) => (c - last < gap ? false : ((last = c), true)));
}

const TimelineStaticBackdrop = memo(function TimelineStaticBackdrop({
  seasons, ticks, centres, shown, step, plotH, sy, trendPath, trendAreaPath, linePath,
}: {
  seasons: { season: number; from: number; to: number }[]; ticks: number[]; centres: number[]; shown: boolean[];
  step: number; plotH: number; sy: (r: number) => number; trendPath: string; trendAreaPath: string; linePath: string;
}) {
  const t = useT();
  return (
    <>
      <defs>
        <linearGradient id="ratings-trend-fill" x1="0" x2="0" y1="0" y2="1">
          <stop offset="0%" className="ratings-timeline-fill-top" />
          <stop offset="100%" className="ratings-timeline-fill-bottom" />
        </linearGradient>
      </defs>
      {seasons.map((s, i) => (i % 2 ? <rect key={s.season} className="ratings-timeline-band" x={PAD.left + s.from * step} y={PAD.top} width={(s.to - s.from + 1) * step} height={plotH} rx={6} /> : null))}
      {ticks.map((tick) => <g key={tick}><line className="ratings-timeline-grid" x1={PAD.left} x2={W - PAD.right} y1={sy(tick)} y2={sy(tick)} /><text className="ratings-timeline-axis" x={PAD.left - 8} y={sy(tick)} dy="0.32em" textAnchor="end">{tick.toFixed(1)}</text></g>)}
      {seasons.map((s, i) => (shown[i] ? <text key={s.season} className="ratings-timeline-axis" x={centres[i]} y={H - 10} textAnchor="middle">{t("detail.ratings.seasonShort", { season: s.season })}</text> : null))}
      {trendAreaPath && <path className="ratings-timeline-area" d={trendAreaPath} />}
      <path className="ratings-timeline-line" d={linePath} />
      {trendPath && <path className="ratings-timeline-trendline" d={trendPath} />}
    </>
  );
});
function Timeline({ grid, onOpen, tv }: { grid: RatingGrid; onOpen: (v: Video) => void; tv: boolean }) {
  const t = useT();
  const [by, setBy] = useState<"episodes" | "seasons">("episodes"), [showTrend, setShowTrend] = useState(true), [hover, setHover] = useState<number | null>(null);
  const line = useMemo(() => timeline(grid), [grid]);
  const points: Point[] = useMemo(() => (
    by === "seasons"
      ? grid.rows.flatMap((row) => (row.average === undefined || row.averageStep === undefined ? [] : [{ x: 0, rating: row.average, step: row.averageStep, label: t("detail.ratings.seasonAverageTip", { season: row.season, rating: formatRating(row.average) }) }])).map((p, i) => ({ ...p, x: i }))
      : line.points.map((p) => {
          const v = grid.rows[p.row].cells[p.col].video;
          const code = v.title
            ? t("detail.ratings.cellCodeTitled", { season: v.season, episode: v.episode, title: v.title })
            : t("detail.ratings.cellCode", { season: v.season, episode: v.episode });
          return { x: p.x, rating: p.rating, step: p.step, video: v, label: `${code} · ★ ${formatRating(p.rating)}` };
        })
  ), [by, grid, line, t]);

  const chart = useMemo(() => {
    if (!points.length) return null;
    const low = Math.max(0, Math.floor(Math.min(...points.map((p) => p.rating)) - 0.4));
    const plotW = W - PAD.left - PAD.right;
    const plotH = H - PAD.top - PAD.bottom;
    const step = plotW / points.length;
    const sx = (x: number) => PAD.left + (x + 0.5) * step;
    const sy = (r: number) => PAD.top + ((10 - r) / (10 - low)) * plotH;
    const xs = points.map((_, i) => sx(i));
    const ys = points.map((p) => sy(p.rating));
    const ticks = Array.from({ length: 10 - low + 1 }, (_, i) => low + i);
    const seasons =
      by === "episodes" ? line.seasons : grid.rows.filter((r) => r.average !== undefined).map((r, i) => ({ season: r.season, from: i, to: i }));
    const centres = seasons.map((s) => PAD.left + ((s.from + s.to + 1) / 2) * step);
    const shown = spacedLabels(centres);
    const radius = by === "seasons" ? 6 : points.length > 150 ? 3.5 : 4.5;
    const trendYs = by === "episodes" && showTrend && points.length > 4 ? trend(points.map((p) => p.rating)).map(sy) : null;
    const trendPath = trendYs ? smoothPath(xs, trendYs) : "";
    const trendAreaPath = trendPath ? `${trendPath}L${xs[xs.length - 1].toFixed(1)},${PAD.top + plotH}L${xs[0].toFixed(1)},${PAD.top + plotH}Z` : "";
    const linePath = smoothPath(xs, ys);
    return { plotH, step, sy, xs, ys, ticks, seasons, centres, shown, radius, trendPath, trendAreaPath, linePath };
  }, [points, by, grid, line, showTrend]);

  if (!chart) return <p className="ratings-empty t-callout faint">{t("detail.ratings.emptyChart")}</p>;

  const { plotH, step, sy, xs, ys, ticks, seasons, centres, shown, radius, trendPath, trendAreaPath, linePath } = chart;
  const hovered = hover === null ? null : points[hover];

  return (
    <div className="ratings-timeline">
      <div className="ratings-timeline-bar">
        <Segmented label={t("detail.ratings.points")} value={by} onChange={(v) => { setBy(v); setHover(null); }} options={[{ id: "episodes", label: t("detail.episodes") }, { id: "seasons", label: t("detail.seasons") }]} tv={tv} />
        {by === "episodes" && <label className="ratings-timeline-trend t-callout">{t("detail.ratings.trendline")}<Switch checked={showTrend} onChange={setShowTrend} /></label>}
      </div>
      <div
        className="ratings-timeline-plot"
        tabIndex={tv ? 0 : undefined} role={tv ? "slider" : undefined} aria-label={tv ? t("detail.ratings.episode") : undefined}
        aria-valuemin={tv ? 1 : undefined} aria-valuemax={tv ? points.length : undefined}
        aria-valuenow={tv ? (hover ?? 0) + 1 : undefined} aria-valuetext={tv && hovered ? hovered.label : undefined}
        onFocus={tv ? () => setHover((h) => h ?? 0) : undefined} onBlur={tv ? () => setHover(null) : undefined}
        onKeyDown={tv ? (e) => {
          const d = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
          if (d) { e.preventDefault(); setHover((h) => Math.max(0, Math.min(points.length - 1, (h ?? 0) + d))); }
          else if ((e.key === "Enter" || e.key === " ") && hovered?.video) { e.preventDefault(); onOpen(hovered.video); }
        } : undefined}
      >
        <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={by === "episodes" ? t("detail.ratings.chartAriaEpisodes") : t("detail.ratings.chartAriaSeasons")} onPointerLeave={() => setHover(null)}>
          <TimelineStaticBackdrop seasons={seasons} ticks={ticks} centres={centres} shown={shown} step={step} plotH={plotH} sy={sy} trendPath={trendPath} trendAreaPath={trendAreaPath} linePath={linePath} />
          {points.map((p, i) => (
            <g key={i} className="ratings-timeline-dot" onPointerEnter={() => setHover(i)} onClick={() => p.video && onOpen(p.video)}>
              <circle cx={xs[i]} cy={ys[i]} r={Math.max(9, step / 2)} fill="transparent" />
              <circle cx={xs[i]} cy={ys[i]} r={hover === i ? radius + 2 : radius} style={{ fill: `var(--rating-${p.step})` }} className="ratings-timeline-mark" />
              {by === "seasons" && <text className="ratings-timeline-value" x={xs[i]} y={ys[i] - 12} textAnchor="middle">{formatRating(p.rating)}</text>}
            </g>
          ))}
        </svg>
        {hovered && (
          <div className="ratings-timeline-tip" style={{ left: `${(xs[hovered.x] / W) * 100}%`, top: `${(ys[hovered.x] / H) * 100}%` }} data-flip={xs[hovered.x] > W * 0.7 || undefined} data-below={ys[hovered.x] < H * 0.2 || undefined}>
            {hovered.label}
          </div>
        )}
      </div>
    </div>
  );
}
