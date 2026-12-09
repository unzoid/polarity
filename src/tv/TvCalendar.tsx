import { memo, useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { Calendar, ChevronLeft, ChevronRight } from "../components/icons";
import { Img } from "../components/Img";
import { Spinner } from "../components/Spinner";
import { EmptyState } from "../components/ui/EmptyState";
import { byDay, monthWeeks, useCalendar, weekDays, weekStart, type CalendarEntry } from "../lib/catalog";
import { ownEpisodeName } from "../lib/format";
import { useLocale, useT } from "../lib/i18n";
import { formatDate } from "../lib/i18n/format";
import { useNavigation } from "../lib/router";
import { createStore, type Store } from "../lib/store";
import { useBack, useFocusTrap } from "./shell";
import { focusWhenReady } from "./spatial";

const DAY_NAME_OPTS: Intl.DateTimeFormatOptions = { weekday: "short" };
const DAY_NUM_OPTS: Intl.DateTimeFormatOptions = { day: "numeric" };
const MONTH_DAY_OPTS: Intl.DateTimeFormatOptions = { day: "numeric", month: "long" };
const LONG_DAY_OPTS: Intl.DateTimeFormatOptions = { weekday: "long", day: "numeric", month: "long" };
const MONTH_YEAR_OPTS: Intl.DateTimeFormatOptions = { month: "long", year: "numeric" };
const YEAR_ONLY_OPTS: Intl.DateTimeFormatOptions = { year: "numeric" };

const DAY_MS = 86_400_000;
const WEEK = 7 * DAY_MS;

function dayStatus(day: number) {
  const now = new Date();
  now.setHours(0, 0, 0, 0);
  const diff = Math.round((day - now.getTime()) / DAY_MS);
  return { past: diff < 0, today: diff === 0 };
}

function weekRange(days: number[], locale: string) {
  const a = new Date(days[0]), b = new Date(days[6]);
  const startStr = formatDate(a, a.getMonth() === b.getMonth() ? DAY_NUM_OPTS : MONTH_DAY_OPTS, locale);
  const endStr = formatDate(b, MONTH_DAY_OPTS, locale);
  const range = `${startStr} – ${endStr}`;
  return b.getFullYear() === new Date().getFullYear() ? range : `${range} ${formatDate(b, YEAR_ONLY_OPTS, locale)}`;
}

const aired = (v: { released?: string }) => !!v.released && Date.parse(v.released) <= Date.now();

export function TvCalendar() {
  const t = useT();
  const { locale } = useLocale();
  const { entries, loading, showCount } = useCalendar(true, true);
  const byDate = useMemo(() => new Map(byDay(entries).map((d) => [d.day, d.entries])), [entries]);
  const thisWeekStart = weekStart(Date.now());
  const [offset, setOffset] = useState(0);
  const start = weekStart(Date.now(), offset);
  const days = useMemo(() => weekDays(start), [start]);
  const focusStore = useRef<Store<CalendarEntry | null>>(undefined);
  if (!focusStore.current) focusStore.current = createStore<CalendarEntry | null>(null);
  const [picking, setPicking] = useState(false);
  const grid = useRef<HTMLDivElement>(null);
  const chooser = useRef<HTMLButtonElement>(null);
  const cancelFocus = useRef<(() => void) | undefined>(undefined);
  const { navigate } = useNavigation();

  useEffect(() => () => cancelFocus.current?.(), []);

  const openShow = useCallback(
    (show: CalendarEntry["show"]) => navigate({ name: "detail", type: "series", id: show.id, preview: show }),
    [navigate],
  );
  const onFocusEntry = useCallback((entry: CalendarEntry) => focusStore.current!.set(entry), []);

  const todayIndex = useMemo(() => days.findIndex((d) => dayStatus(d).today), [days]);
  const firstWithEpisodes = useMemo(() => days.findIndex((d) => byDate.has(d)), [days, byDate]);

  if (!loading && !entries.length) {
    return (
      <div className="tv-note">
        <h1 className="tv-heading">{t("nav.calendar")}</h1>
        <EmptyState variant="tv">{showCount === 0 ? t("library.calendar.emptyNoShowsBody") : t("library.calendar.emptyNoDates")}</EmptyState>
      </div>
    );
  }

  const show = (to: number, land: boolean) => {
    setOffset(Math.round((to - thisWeekStart) / WEEK));
    focusStore.current!.set(null);
    if (!land) return;
    cancelFocus.current?.();
    if (weekDays(to).some((d) => byDate.has(d))) {
      const raf = requestAnimationFrame(() => {
        cancelFocus.current = focusWhenReady(grid.current);
      });
      cancelFocus.current = () => cancelAnimationFrame(raf);
    } else {
      const raf = requestAnimationFrame(() => chooser.current?.focus());
      cancelFocus.current = () => cancelAnimationFrame(raf);
    }
  };
  const thisWeek = offset === 0;
  const empty = !loading && firstWithEpisodes < 0;
  const rangeLabel = weekRange(days, locale);

  return (
    <div className="tv-cal">
      <header className="tv-cal-head">
        <div>
          <h1 className="tv-heading">{t("nav.calendar")}</h1>
          <p className="tv-cal-range">
            {thisWeek ? t("library.calendar.thisWeek") : rangeLabel}
            {thisWeek && <span> · {rangeLabel}</span>}
            {loading && <Spinner size={13} label={t("common.loading")} />}
          </p>
        </div>
        <div className="tv-cal-pager">
          {!thisWeek && <button className="tv-cal-page" onClick={() => show(thisWeekStart, true)}>{t("library.calendar.thisWeekButton")}</button>}
          <button className="tv-cal-page tv-cal-icon" aria-label={t("library.calendar.previousWeek")} onClick={() => show(weekStart(start, -1), false)}><ChevronLeft size={19} /></button>
          <button className="tv-cal-page tv-cal-icon" aria-label={t("library.calendar.chooseWeek")} ref={chooser} onClick={() => setPicking(true)}><Calendar size={18} /></button>
          <button className="tv-cal-page tv-cal-icon" aria-label={t("library.calendar.nextWeek")} onClick={() => show(weekStart(start, 1), false)}><ChevronRight size={19} /></button>
        </div>
      </header>

      <CalendarGrid
        gridRef={grid}
        days={days}
        byDate={byDate}
        todayIndex={todayIndex}
        firstWithEpisodes={firstWithEpisodes}
        onFocusEntry={onFocusEntry}
        onOpenShow={openShow}
      />
      {empty && <p className="tv-cal-none">{t("library.calendar.emptyThisWeek")}</p>}

      <CalendarFooter store={focusStore.current} />

      {picking && <TvWeekPicker selected={start} hasEpisodes={(d) => byDate.has(d)} onClose={() => setPicking(false)} onPick={(week) => (setPicking(false), show(week, true))} />}
    </div>
  );
}

const CalendarGrid = memo(function CalendarGrid({
  gridRef,
  days,
  byDate,
  todayIndex,
  firstWithEpisodes,
  onFocusEntry,
  onOpenShow,
}: {
  gridRef: RefObject<HTMLDivElement | null>;
  days: number[];
  byDate: Map<number, CalendarEntry[]>;
  todayIndex: number;
  firstWithEpisodes: number;
  onFocusEntry: (entry: CalendarEntry) => void;
  onOpenShow: (show: CalendarEntry["show"]) => void;
}) {
  const t = useT();
  const { locale } = useLocale();
  return (
    <div className="tv-cal-grid" ref={gridRef} data-nav-scroll="center" data-nav-memory>
      {days.map((day, i) => {
        const status = dayStatus(day);
        const items = byDate.get(day) ?? [];
        const defaultCol = todayIndex >= 0 && byDate.has(days[todayIndex]) ? i === todayIndex : i === firstWithEpisodes;
        return (
          <section key={day} className="tv-cal-day" data-past={status.past} data-today={status.today} aria-label={formatDate(day, LONG_DAY_OPTS, locale)}>
            <h2 className="tv-cal-date">
              <span className="tv-cal-weekday">{status.today ? t("library.calendar.today") : formatDate(day, DAY_NAME_OPTS, locale)}</span>
              <span className="tv-cal-num tabular">{formatDate(day, DAY_NUM_OPTS, locale)}</span>
            </h2>
            <div className="tv-cal-items">
              {items.map((e, j) => {
                const epTitle = ownEpisodeName(e.video.title);
                return (
                  <button
                    key={e.video.id}
                    className="tv-cal-item"
                    // First focus: today's first episode (or the week's first, on another week).
                    data-nav-default={defaultCol && j === 0 ? "" : undefined}
                    onFocus={() => onFocusEntry(e)}
                    onClick={() => onOpenShow(e.show)}
                  >
                    <span className="tv-cal-art">
                      {/* An episode still to air has no still yet: the show's art instead. */}
                      <Img src={aired(e.video) ? e.video.thumbnail : undefined} fallbacks={[e.show.background, e.show.poster]} alt="" />
                      <span className="tv-cal-code tabular">
                        {t("library.calendar.episodeCode", { season: e.video.season, episode: e.video.episode })}
                      </span>
                    </span>
                    <span className="tv-cal-show">{e.show.name}</span>
                    {epTitle && <span className="tv-cal-title">{epTitle}</span>}
                  </button>
                );
              })}
            </div>
          </section>
        );
      })}
    </div>
  );
});

/** Isolated leaf footer: D-pad focus moves re-render only these 3 lines, never the 7-day grid. */
function CalendarFooter({ store }: { store: Store<CalendarEntry | null> }) {
  const t = useT();
  const { locale } = useLocale();
  const focused = store.use();
  const epTitle = focused ? ownEpisodeName(focused.video.title) : null;
  return (
    <footer className="tv-cal-detail" aria-live="polite">
      {focused ? (
        <>
          <span className="tv-cal-detail-kicker">
            {dayStatus(focused.day).past
              ? t("library.calendar.airedOn", { date: formatDate(focused.day, LONG_DAY_OPTS, locale), season: focused.video.season, episode: focused.video.episode })
              : t("library.calendar.airsOn", { date: formatDate(focused.day, LONG_DAY_OPTS, locale), season: focused.video.season, episode: focused.video.episode })}
          </span>
          <strong className="tv-cal-detail-title">
            {focused.show.name}
            {epTitle && <span> · {epTitle}</span>}
          </strong>
          {focused.video.overview && <p className="tv-cal-detail-text">{focused.video.overview}</p>}
        </>
      ) : (
        <span className="tv-cal-detail-kicker">{t("library.calendar.subtitle")}</span>
      )}
    </footer>
  );
}

function TvWeekPicker({ selected, hasEpisodes, onPick, onClose }: { selected: number; hasEpisodes: (day: number) => boolean; onPick: (weekStart: number) => void; onClose: () => void }) {
  const t = useT();
  const { locale } = useLocale();
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  useBack(true, onClose);
  const [month, setMonth] = useState(() => {
    const mid = new Date(weekDays(selected)[3]);
    return { year: mid.getFullYear(), month: mid.getMonth() };
  });
  const weeks = monthWeeks(month.year, month.month);
  const turn = (by: number) => {
    const d = new Date(month.year, month.month + by, 1);
    setMonth({ year: d.getFullYear(), month: d.getMonth() });
  };
  const current = weekStart(Date.now());
  return (
    <div className="tv-week-layer" onClick={(e) => e.target === e.currentTarget && onClose()}>
      <div className="tv-week" ref={ref} data-nav-scope role="dialog" aria-label={t("library.calendar.chooseWeek")}>
        <header className="tv-week-head">
          <button className="tv-week-turn" onClick={() => turn(-1)} aria-label={t("library.calendar.previousMonth")}><ChevronLeft size={19} /></button>
          <h2 className="tv-week-month">{formatDate(new Date(month.year, month.month, 1), MONTH_YEAR_OPTS, locale)}</h2>
          <button className="tv-week-turn" onClick={() => turn(1)} aria-label={t("library.calendar.nextMonth")}><ChevronRight size={19} /></button>
        </header>
        <div className="tv-week-names" aria-hidden>{weekDays(weeks[0]).map((d) => <span key={d}>{formatDate(d, DAY_NAME_OPTS, locale)}</span>)}</div>
        <div className="tv-week-rows">
          {weeks.map((w) => {
            const days = weekDays(w);
            return (
              <button key={w} className="tv-week-row" data-selected={w === selected || undefined} data-current={w === current || undefined} data-nav-default={w === selected || (!weeks.includes(selected) && w === weeks[0]) ? "" : undefined} aria-label={weekRange(days, locale)} onClick={() => onPick(w)}>
                {days.map((d) => {
                  const date = new Date(d);
                  return <span key={d} className="tv-week-day tabular" data-out={date.getMonth() !== month.month || undefined} data-today={dayStatus(d).today || undefined} data-episodes={hasEpisodes(d) || undefined}>{formatDate(d, DAY_NUM_OPTS, locale)}</span>;
                })}
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
