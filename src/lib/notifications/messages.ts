import { t } from "../i18n";
import type { Route } from "../router";
import type { Download } from "../library/downloads";
import type { News } from "./whatsNew";

export interface Note { id: string; title: string; body: string; route: Route }
export const MAX_SEPARATE = 3;

const code = (season: number, episode: number) =>
  season === 0
    ? t("social.notifications.specialEpisode", { episode })
    : t("social.notifications.seasonEpisodeShort", { season, episode });

function span(news: News) {
  const first = news.videos[0], last = news.videos[news.videos.length - 1];
  if (first === last) return code(first.season, first.episode);
  if (first.season === last.season && first.season !== 0) {
    return t("social.notifications.episodeSpanSameSeason", {
      start: code(first.season, first.episode),
      endEpisode: last.episode,
    });
  }
  return t("social.notifications.episodeSpanCrossSeason", {
    start: code(first.season, first.episode),
    end: code(last.season, last.episode),
  });
}

export function newsBody(news: News): string {
  const n = news.videos.length;
  if (news.kind === "season" && news.season != null) {
    const inSeason = news.videos.filter((v) => v.season === news.season).length;
    return inSeason > 1
      ? t("social.notifications.seasonOutWithCount", { season: news.season, count: inSeason })
      : t("social.notifications.seasonOut", { season: news.season });
  }
  if (n === 1) {
    const title = news.videos[0].title?.trim();
    return title && !/^episode \d+$/i.test(title)
      ? t("social.notifications.episodeOutWithTitle", { episode: span(news), title })
      : t("social.notifications.episodeOut", { episode: span(news) });
  }
  return t("social.notifications.newEpisodesSpan", { count: n, span: span(news) });
}

export function newsNotes(all: readonly News[]): Note[] {
  if (!all.length) return [];
  if (all.length > MAX_SEPARATE) {
    const names = all.map((n) => n.show.name);
    return [{
      id: "news:many",
      title: t("social.notifications.newEpisodesManyShows", { count: all.length }),
      body: t("social.notifications.showsAndMore", { first: names[0], second: names[1], count: all.length - 2 }),
      route: { name: "library" },
    }];
  }
  return all.map((news) => ({ id: `news:${news.show.id}`, title: news.show.name, body: newsBody(news), route: { name: "detail", type: news.show.type, id: news.show.id } }));
}

export function downloadNotes(before: readonly Download[], after: readonly Download[]): Note[] {
  const was = new Map(before.map((d) => [d.id, d.state]));
  const out: Note[] = [];
  for (const d of after) {
    if (was.get(d.id) !== "downloading" || (d.state !== "done" && d.state !== "failed")) continue;
    out.push({
      id: `download:${d.id}`,
      title: d.state === "done" ? t("social.notifications.downloadFinished") : t("social.notifications.downloadFailed"),
      body: d.season != null && d.episode != null ? `${d.name} · ${code(d.season, d.episode)}` : d.name,
      route: d.state === "done" ? { name: "detail", type: d.type, id: d.metaId } : { name: "library-collection", view: "downloads" },
    });
  }
  return out;
}
