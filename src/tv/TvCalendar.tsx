import { memo, useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { Calendar, ChevronLeft, ChevronRight } from "../components/icons";
import { Img } from "../components/Img";
import { Spinner } from "../components/Spinner";
import { EmptyState } from "../components/ui/EmptyState";
import { byDay, dayLabel, monthWeeks, useCalendar, weekDays, weekStart, type CalendarEntry } from "../lib/catalog";
import { ownEpisodeName } from "../lib/format";
import { useNavigation } from "../lib/router";
import { createStore, type Store } from "../lib/store";
import { useBack, useFocusTrap } from "./shell";
import { focusWhenReady } from "./spatial";

const fmt = (opts: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(undefined, opts);
const dayName = fmt({ weekday: "short" }), dayNum = fmt({ day: "numeric" }), monthDay = fmt({ day: "numeric", month: "long" });
const longDay = fmt({ weekday: "long", day: "numeric", month: "long" }), monthYear = fmt({ month: "long", year: "numeric" }), yearOnly = fmt({ year: "numeric" });

function weekRange(days: number[]) {
  const a = new Date(days[0]), b = new Date(days[6]);
  const range = `${(a.getMonth() === b.getMonth() ? dayNum : monthDay).format(a)} – ${monthDay.format(b)}`;
  return b.getFullYear() === new Date().getFullYear() ? range : `${range} ${yearOnly.format(b)}`;
}

const WEEK = 7 * 86_400_000;
const aired = (v: { released?: string }) => !!v.released && Date.parse(v.released) <= Date.now();

export function TvCalendar() {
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

  const todayIndex = useMemo(() => days.findIndex((d) => dayLabel(d).today), [days]);
  const firstWithEpisodes = useMemo(() => days.findIndex((d) => byDate.has(d)), [days, byDate]);

  if (!loading && !entries.length) {
    return (
      <div className="tv-note">
        <h1 className="tv-heading">Calendar</h1>
        <EmptyState variant="tv">{showCount === 0 ? "Add shows to your library, or start watching one, and their new episodes show up here." : "None of your shows have air dates yet."}</EmptyState>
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

  return (
    <div className="tv-cal">
      <header className="tv-cal-head">
        <div>
          <h1 className="tv-heading">Calendar</h1>
          <p className="tv-cal-range">
            {thisWeek ? "This week" : weekRange(days)}
            {thisWeek && <span> · {weekRange(days)}</span>}
            {loading && <Spinner size={13} label="Loading" />}
          </p>
        </div>
        <div className="tv-cal-pager">
          {!thisWeek && <button className="tv-cal-page" onClick={() => show(thisWeekStart, true)}>This Week</button>}
          <button className="tv-cal-page tv-cal-icon" aria-label="Previous week" onClick={() => show(weekStart(start, -1), false)}><ChevronLeft size={19} /></button>
          <button className="tv-cal-page tv-cal-icon" aria-label="Choose a week" ref={chooser} onClick={() => setPicking(true)}><Calendar size={18} /></button>
          <button className="tv-cal-page tv-cal-icon" aria-label="Next week" onClick={() => show(weekStart(start, 1), false)}><ChevronRight size={19} /></button>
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
      {empty && <p className="tv-cal-none">No episodes of your shows this week.</p>}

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
  return (
    <div className="tv-cal-grid" ref={gridRef} data-nav-scroll="center" data-nav-memory>
      {days.map((day, i) => {
        const label = dayLabel(day);
        const items = byDate.get(day) ?? [];
        const defaultCol = todayIndex >= 0 && byDate.has(days[todayIndex]) ? i === todayIndex : i === firstWithEpisodes;
        return (
          <section key={day} className="tv-cal-day" data-past={label.past} data-today={label.today} aria-label={longDay.format(day)}>
            <h2 className="tv-cal-date">
              <span className="tv-cal-weekday">{label.today ? "Today" : dayName.format(day)}</span>
              <span className="tv-cal-num tabular">{dayNum.format(day)}</span>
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
                        S{e.video.season} E{e.video.episode}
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
  const focused = store.use();
  const epTitle = focused ? ownEpisodeName(focused.video.title) : null;
  return (
    <footer className="tv-cal-detail" aria-live="polite">
      {focused ? (
        <>
          <span className="tv-cal-detail-kicker">
            {dayLabel(focused.day).past ? "Aired" : "Airs"} {longDay.format(focused.day)} · S{focused.video.season} E{focused.video.episode}
          </span>
          <strong className="tv-cal-detail-title">
            {focused.show.name}
            {epTitle && <span> · {epTitle}</span>}
          </strong>
          {focused.video.overview && <p className="tv-cal-detail-text">{focused.video.overview}</p>}
        </>
      ) : (
        <span className="tv-cal-detail-kicker">New episodes of the shows in your library and the ones you watch.</span>
      )}
    </footer>
  );
}

function TvWeekPicker({ selected, hasEpisodes, onPick, onClose }: { selected: number; hasEpisodes: (day: number) => boolean; onPick: (weekStart: number) => void; onClose: () => void }) {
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
      <div className="tv-week" ref={ref} data-nav-scope role="dialog" aria-label="Choose a week">
        <header className="tv-week-head">
          <button className="tv-week-turn" onClick={() => turn(-1)} aria-label="Previous month"><ChevronLeft size={19} /></button>
          <h2 className="tv-week-month">{monthYear.format(new Date(month.year, month.month, 1))}</h2>
          <button className="tv-week-turn" onClick={() => turn(1)} aria-label="Next month"><ChevronRight size={19} /></button>
        </header>
        <div className="tv-week-names" aria-hidden>{weekDays(weeks[0]).map((d) => <span key={d}>{dayName.format(d)}</span>)}</div>
        <div className="tv-week-rows">
          {weeks.map((w) => {
            const days = weekDays(w);
            return (
              <button key={w} className="tv-week-row" data-selected={w === selected || undefined} data-current={w === current || undefined} data-nav-default={w === selected || (!weeks.includes(selected) && w === weeks[0]) ? "" : undefined} aria-label={weekRange(days)} onClick={() => onPick(w)}>
                {days.map((d) => {
                  const date = new Date(d);
                  return <span key={d} className="tv-week-day tabular" data-out={date.getMonth() !== month.month || undefined} data-today={dayLabel(d).today || undefined} data-episodes={hasEpisodes(d) || undefined}>{date.getDate()}</span>;
                })}
              </button>
            );
          })}
        </div>
      </div>
    </div>
  );
}
