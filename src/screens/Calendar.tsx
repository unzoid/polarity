import "../styles/screens.css";
import { memo, useCallback, useEffect, useMemo, useRef } from "react";
import { cardMenu } from "../components/CardMenu";
import { Img } from "../components/Img";
import { EmptyScene } from "../components/ui/EmptyScene";
import { EmptyState } from "../components/ui/EmptyState";
import { Skeleton } from "../components/ui/Skeleton";
import { byDay, dayLabel, useCalendar, type CalendarEntry } from "../lib/catalog";
import { ownEpisodeName } from "../lib/format";
import { episodeEntry } from "../lib/library";
import { useNavigation } from "../lib/router";
import { cardArtUrl } from "../lib/ui";

export function Calendar() {
  const { entries, loading, showCount } = useCalendar();
  const days = useMemo(() => byDay(entries), [entries]);
  const labels = useMemo(() => days.map((d) => dayLabel(d.day)), [days]);
  const todayMs = useMemo(() => todayMidnight(), [days]);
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
          <h1 className="t-title1">Calendar</h1>
          <p className="calendar-sub t-callout muted">New episodes of the shows in your library and the ones you watch.</p>
        </div>
      </header>
      {showCount === 0 && !loading && (
        <EmptyScene art="calendar" title="No shows to follow yet">Add shows to your library, or start watching one, and their new episodes show up here.</EmptyScene>
      )}
      {showCount > 0 && !loading && !days.length && (
        <EmptyState className="calendar-empty">Nothing aired in the last week, and nothing's scheduled yet for your shows.</EmptyState>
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
              {i === firstUpcoming && i > 0 && !label.today && <div className="calendar-now t-micro">Coming up</div>}
              <h2 className="calendar-date"><span className="calendar-date-name">{label.name}</span><span className="calendar-date-day">{label.date}</span></h2>
              <div className="calendar-items">{d.entries.map((e) => <CalendarItem key={e.video.id} entry={e} isAired={d.day <= todayMs} />)}</div>
            </section>
          );
        })}
      </div>
    </div>
  );
}

const todayMidnight = () => {
  const d = new Date();
  d.setHours(0, 0, 0, 0);
  return d.getTime();
};

const CalendarItem = memo(function CalendarItem({ entry: { show, video }, isAired }: { entry: CalendarEntry; isAired: boolean }) {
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
        <span className="calendar-code tabular">S{video.season} E{video.episode}</span>
        {epTitle && <span className="calendar-ep-title">{epTitle}</span>}
      </span>
    </button>
  );
});
