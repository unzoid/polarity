import type { Anime, AnimeCard } from "./anilist";
import { airDateOf, episodeMatcher, episodeTitle, regularEpisodes, time, videoIndex, type AniZip, type AniZipEpisode } from "./anizip";
import { formatTime } from "../format";
import type { Progress, Video } from "../types";

export interface AnimeEpisode {
  number: number; absolute?: number; title?: string; image?: string; overview?: string;
  airDate?: string; runtime?: number; video?: Video; upcoming: boolean;
}
export interface UpNext { ep?: AnimeEpisode; resumeAt?: number; kind: "resume" | "next" | "start"; finished?: boolean }

export function animeEpisodes({ anime, zip, videos, imdb, titles, now = Date.now(), kitsu = zip?.mappings.kitsu_id, metaLoading = false }: {
  anime: AnimeCard | Anime; zip: AniZip | null | undefined; videos: Video[];
  imdb?: string; titles: "romaji" | "english" | "native"; now?: number; kitsu?: number; metaLoading?: boolean;
}): AnimeEpisode[] {
  if (anime.format === "MOVIE") return [];
  const byImdb = episodeMatcher(zip, videos, imdb, now);
  const byEpNum = !imdb && videos.length ? new Map<number, Video>() : undefined;
  if (byEpNum) for (const v of videos) if (v.season > 0 && !byEpNum.has(v.episode)) byEpNum.set(v.episode, v);
  const videoFor = (e: AniZipEpisode) => (!videos.length ? undefined : imdb ? byImdb(e) : byEpNum?.get(Number(e.episode)));
  const fromZip: AnimeEpisode[] = [];
  for (const e of regularEpisodes(zip)) {
    const number = Number(e.episode);
    const prev = fromZip.at(-1);
    if (prev) for (let n = prev.number + 1; n < number; n++) fromZip.push({ number: n, upcoming: false, video: undefined });
    const airDate = airDateOf(e);
    fromZip.push({
      number, ...(e.absoluteEpisodeNumber !== undefined && { absolute: e.absoluteEpisodeNumber }),
      title: episodeTitle(e, titles), image: e.image, overview: e.overview ?? e.summary, airDate,
      runtime: e.runtime ?? e.length, video: videoFor(e), upcoming: !!airDate && Date.parse(airDate) > now,
    });
  }

  const count = anime.episodes ?? Math.max(0, (anime.nextAiringEpisode?.episode ?? 1) - 1);
  const list = fromZip.length
    ? fromZip
    : Array.from({ length: count }, (_, i): AnimeEpisode => ({ number: i + 1, upcoming: false, video: videoFor({ episode: String(i + 1) } as AniZipEpisode) }));
  const byNumber = new Map<number, AnimeEpisode>();
  for (const e of list) if (!byNumber.has(e.number)) byNumber.set(e.number, e);

  for (const s of "airingSchedule" in anime ? anime.airingSchedule.nodes : []) {
    const [airDate, upcoming] = [new Date(s.airingAt * 1000).toISOString(), s.airingAt * 1000 > now];
    const video = upcoming ? undefined : videoFor({ episode: String(s.episode), airDateUtc: airDate } as AniZipEpisode);
    const existing = byNumber.get(s.episode);
    if (!existing) { const added: AnimeEpisode = { number: s.episode, airDate, upcoming, video }; list.push(added); byNumber.set(s.episode, added); }
    else { if (upcoming) existing.upcoming = true; existing.airDate ??= airDate; existing.video ??= video; }
  }
  list.sort((a, b) => a.number - b.number);
  if (videos.length) oneVideoEach(list, videos);
  if (kitsu !== undefined && !metaLoading)
    for (const e of list) if (!e.video && !e.upcoming) e.video = { id: `kitsu:${kitsu}:${e.number}`, title: e.title ?? `Episode ${e.number}`, season: 1, episode: e.number, released: e.airDate };
  return list;
}

function oneVideoEach(list: AnimeEpisode[], videos: Video[]) {
  const gap = (e: AnimeEpisode) => { const d = Math.abs(time(e.airDate) - time(e.video!.released)); return Number.isFinite(d) ? d : Infinity; };
  const holder = new Map<string, AnimeEpisode>();
  for (const e of list) {
    if (!e.video) continue;
    const was = holder.get(e.video.id);
    if (!was) { holder.set(e.video.id, e); continue; }
    const better = gap(e) < gap(was) || (gap(e) === gap(was) && e.video.episode === e.number && was.video!.episode !== was.number);
    (better ? was : e).video = undefined;
    if (better) holder.set(e.video.id, e);
  }
  const idx = videoIndex(videos);
  const [ordered, at] = [idx.ordered(), idx.idPos()];
  for (let i = 0; i < list.length; i++) {
    if (list[i].video || list[i].upcoming) continue;
    let j = i;
    while (j < list.length && !list[j].video && !list[j].upcoming) j++;
    const [from, to] = [i > 0 && list[i - 1].video ? at.get(list[i - 1].video!.id) : undefined, j < list.length && list[j].video ? at.get(list[j].video!.id) : undefined];
    if (from !== undefined && to !== undefined && to - from - 1 === j - i)
      for (let k = i; k < j; k++) if (!holder.has(ordered[from + 1 + k - i].id)) list[k].video = ordered[from + 1 + k - i];
    i = j;
  }
}

const shared = new WeakMap<Video[], Map<string, { anime: AnimeCard | Anime; zip: AniZip | null | undefined; at: number; episodes: AnimeEpisode[] }>>();

export function sharedAnimeEpisodes(args: Parameters<typeof animeEpisodes>[0]): AnimeEpisode[] {
  const { anime, zip, videos, imdb, titles, now = Date.now() } = args;
  let byEntry = shared.get(videos);
  if (!byEntry) shared.set(videos, (byEntry = new Map()));
  const key = `${anime.id}|${imdb ?? ""}|${titles}|${args.kitsu ?? ""}|${args.metaLoading ? 1 : 0}`;
  const kept = byEntry.get(key);
  if (kept && kept.anime === anime && kept.zip === zip && now - kept.at < 60_000) return kept.episodes;
  const episodes = animeEpisodes({ ...args, now });
  byEntry.set(key, { anime, zip, at: now, episodes });
  return episodes;
}

export function progressByVideo(progress: Progress[], { episodes, imdb, kitsu, isMovie }: { episodes: AnimeEpisode[]; imdb?: string; kitsu?: number; isMovie: boolean }) {
  const m = new Map(progress.map((p) => [p.videoId, p]));
  const alias = (from: string, to: string) => { const [p, q] = [m.get(from), m.get(to)]; if (p && (!q || p.updatedAt > q.updatedAt)) m.set(to, p); };
  if (imdb && kitsu) { for (const e of episodes) if (e.video) alias(`kitsu:${kitsu}:${e.number}`, e.video.id); if (isMovie) alias(`kitsu:${kitsu}`, imdb); }
  return m;
}

const RESUME_FROM = 30;
export function upNext({ episodes, byVideo, isMovie, metaId, watched }: { episodes: AnimeEpisode[]; byVideo: Map<string, Progress>; isMovie: boolean; metaId?: string; watched: number }): UpNext {
  const done = (p?: Progress) => !!p && p.duration > 0 && p.position / p.duration >= watched;
  if (isMovie) {
    const p = metaId ? byVideo.get(metaId) : undefined;
    const resumeAt = p && !done(p) && p.position > RESUME_FROM ? p.position : undefined;
    return { resumeAt, kind: resumeAt ? "resume" : "start", finished: (!!p && done(p)) || undefined };
  }
  let firstPlayable: AnimeEpisode | undefined;
  let touchedEp: AnimeEpisode | undefined;
  let touchedProg: Progress | undefined;
  for (let i = 0; i < episodes.length; i++) {
    const e = episodes[i];
    if (!e.video || e.upcoming) continue;
    if (!firstPlayable) firstPlayable = e;
    const p = byVideo.get(e.video.id);
    if (p && (!touchedProg || p.updatedAt > touchedProg.updatedAt)) {
      touchedEp = e;
      touchedProg = p;
    }
  }
  if (touchedEp && touchedProg) {
    if (!done(touchedProg)) {
      return touchedProg.position > RESUME_FROM ? { ep: touchedEp, resumeAt: touchedProg.position, kind: "resume" } : { ep: touchedEp, kind: "next" };
    }
    for (let i = 0; i < episodes.length; i++) {
      const e = episodes[i];
      if (e.video && !e.upcoming && e.number > touchedEp.number) return { ep: e, kind: "next" };
    }
    return { ep: firstPlayable, kind: "start", finished: true };
  }
  return { ep: firstPlayable, kind: "start" };
}

export function upNextLabel(next: UpNext, isMovie: boolean) {
  if (isMovie) return next.resumeAt ? `Resume · ${formatTime(next.resumeAt)}` : "Play";
  if (!next.ep) return "Play";
  if (next.kind === "resume") return `Resume Episode ${next.ep.number}`;
  return next.kind === "start" && next.ep.number === 1 ? "Play First Episode" : `Play Episode ${next.ep.number}`;
}
