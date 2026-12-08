import "../styles/screens.css";
import { memo, useCallback, useEffect, useMemo, useRef } from "react";
import { cardMenu } from "../components/CardMenu";
import { Img } from "../components/Img";
import { EmptyScene } from "../components/ui/EmptyScene";
import { EmptyState } from "../components/ui/EmptyState";
import { Skeleton } from "../components/ui/Skeleton";
import { byDay, isEntryAired, useCalendar, type CalendarEntry } from "../lib/catalog";
import { ownEpisodeName } from "../lib/format";
import { useLocale, useT, type TranslateFn } from "../lib/i18n";
import { formatDate } from "../lib/i18n/format";
import { episodeEntry } from "../lib/library";
import { useNavigation } from "../lib/router";
import { cardArtUrl } from "../lib/ui";

const DAY_MS = 86_400_000;
const WEEKDAY_OPTS: Intl.DateTimeFormatOptions = { weekday: "long" };
const MONTH_DAY_OPTS: Intl.DateTimeFormatOptions = { day: "numeric", month: "long" };

function localMidnight(ms: number): number {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

function localizedDayLabel(day: number, t: TranslateFn, locale: string) {
  const diff = Math.round((day - localMidnight(Date.now())) / DAY_MS);
  const name =
    diff === 0
      ? t("library.calendar.today")
      : diff === 1
        ? t("library.calendar.tomorrow")
        : diff === -1
          ? t("library.calendar.yesterday")
          : formatDate(day, WEEKDAY_OPTS, locale);
  return { name, date: formatDate(day, MONTH_DAY_OPTS, locale), past: diff < 0, today: diff === 0 };
}

export function Calendar() {
  const t = useT();
  const { locale } = useLocale();
  const { entries, loading, showCount } = useCalendar();
  const days = useMemo(() => byDay(entries), [entries]);
  const labels = useMemo(() => days.map((d) => localizedDayLabel(d.day, t, locale)), [days, t, locale]);
  const nowMs = useMemo(() => Date.now(), [days]);
  const todayIndex = labels.findIndex((l) => l.today);
  const firstUpcoming = labels.findIndex((l) => !l.past);
  const targetIndex = todayIndex >= 0 ? todayIndex : firstUpcoming > 0 ? firstUpcoming : -1;
  const scrollerRef = useRef<HTMLDivElement>(null);
  const targetRef = useRef<HTMLElement>(null);
  const didAutoScroll = useRef(false);

  useEffect(() => {
    if (didAutoScroll.current || loading || targetIndex <= 0 || !scrollerRef.current || !targetRef.current) return;
    didAutoScroll.current = true;
    const top = Math.max(0, targetRef.current.offsetTop - 88);
    if (top > 0) scrollerRef.current.scrollTo({ top, behavior: "auto" });
  }, [loading, targetIndex]);

  return (
    <div className="scroll" ref={scrollerRef}>
      <header className="screen-header">
        <div>
          <h1 className="t-title1">{t("nav.calendar")}</h1>
          <p className="calendar-sub t-callout muted">{t("library.calendar.subtitle")}</p>
        </div>
      </header>
      {showCount === 0 && !loading && (
        <EmptyScene art="calendar" title={t("library.calendar.emptyNoShowsTitle")}>{t("library.calendar.emptyNoShowsBody")}</EmptyScene>
      )}
      {showCount > 0 && !loading && !days.length && (
        <EmptyState className="calendar-empty">{t("library.calendar.emptyNoEpisodes")}</EmptyState>
      )}
      {loading && !days.length && (
        <div className="calendar">
          {[0, 1, 2].map((i) => (
            <div key={i} className="calendar-day">
              <Skeleton shape="line" width={120} />
              <div className="calendar-items"><Skeleton className="calendar-item" height={96} /></div>
            </div>
          ))}
        </div>
      )}
      <div className="calendar">
        {days.map((d, i) => {
          const label = labels[i];
          return (
            <section key={d.day} ref={i === targetIndex ? targetRef : undefined} className="calendar-day" data-past={label.past} data-today={label.today}>
              {i === firstUpcoming && i > 0 && !label.today && <div className="calendar-now t-micro">{t("library.calendar.comingUp")}</div>}
              <h2 className="calendar-date"><span className="calendar-date-name">{label.name}</span><span className="calendar-date-day">{label.date}</span></h2>
              <div className="calendar-items">{d.entries.map((e) => <CalendarItem key={e.video.id} entry={e} isAired={isEntryAired(e, nowMs)} />)}</div>
            </section>
          );
        })}
      </div>
    </div>
  );
}

const CalendarItem = memo(function CalendarItem({ entry: { show, video }, isAired }: { entry: CalendarEntry; isAired: boolean }) {
  const t = useT();
  const { navigate } = useNavigation();
  const onClick = useCallback(
    () => navigate({ name: "detail", type: "series", id: show.id, preview: show, episode: isAired ? video.id : undefined }),
    [navigate, show, isAired, video.id],
  );
  const menu = useMemo(() => cardMenu(show, episodeEntry(show, video), { episode: true }), [show, video]);
  const src = useMemo(() => (isAired ? cardArtUrl(video.thumbnail, "landscape") : undefined), [isAired, video.thumbnail]);
  const fallbacks = useMemo(
    () => [cardArtUrl(show.background, "landscape"), cardArtUrl(show.poster, "poster")],
    [show.background, show.poster],
  );
  const epTitle = useMemo(() => ownEpisodeName(video.title), [video.title]);
  return (
    <button type="button" className="calendar-item" onClick={onClick} {...menu}>
      <span className="calendar-art">
        <Img src={src} fallbacks={fallbacks} alt="" />
      </span>
      <span className="calendar-text">
        <span className="calendar-show">{show.name}</span>
        <span className="calendar-code tabular">{t("library.calendar.episodeCode", { season: video.season, episode: video.episode })}</span>
        {epTitle && <span className="calendar-ep-title">{epTitle}</span>}
      </span>
    </button>
  );
});
