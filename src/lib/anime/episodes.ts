import type { Anime, AnimeCard } from "./anilist";
import { episodeMatcher, episodeTitle, orderedVideos, regularEpisodes, time, type AniZip, type AniZipEpisode } from "./anizip";
import { formatTime } from "../format";
import type { Progress, Video } from "../types";

/**
 * The anime page's playback model, without React: its episodes matched to
 * the app's videos, progress kept under the show's Kitsu id carried over to
 * its IMDb episodes, and which episode is up next. `useAnimePlayback`
 * (components/anime/useAnimePlayback.ts) feeds it the queries.
 */

export interface AnimeEpisode {
  /** The episode's number in this entry. */
  number: number;
  /** Counted from the start of the show (ani.zip's, from TVDB), when known. */
  absolute?: number;
  title?: string;
  image?: string;
  overview?: string;
  /** ISO date or date-time. */
  airDate?: string;
  runtime?: number;
  video?: Video;
  upcoming: boolean;
}

/**
 * Every regular episode of the entry, from ani.zip (or numbered from AniList
 * when ani.zip has none), plus the ones AniList has scheduled that ani.zip
 * doesn't list yet, each with its video when there's one to play.
 *
 * Every number is listed (#427): one ani.zip skips sits between its neighbours, each video goes to one
 * episode only (a double episode the catalog lists as one video, or a gap in the catalog, would otherwise
 * give the episodes after it a video already taken), and an episode that has aired with no video of its own
 * is asked for by the entry's Kitsu id (`kitsu:<id>:<n>`, as anime add-ons list it), when it has one.
 */
export function animeEpisodes({
  anime,
  zip,
  videos,
  imdb,
  titles,
  now = Date.now(),
  kitsu = zip?.mappings.kitsu_id,
}: {
  anime: AnimeCard | Anime;
  zip: AniZip | null | undefined;
  videos: Video[];
  /** The IMDb show the videos are from; absent when they're a Kitsu show's. */
  imdb?: string;
  titles: "romaji" | "english" | "native";
  now?: number;
  /** The entry's Kitsu id, for episodes the catalog doesn't have; ani.zip's when not given. */
  kitsu?: number;
}): AnimeEpisode[] {
  if (anime.format === "MOVIE") return [];
  // A Kitsu show's videos are numbered like the anime's; an IMDb one's are matched by air date.
  // ani.zip's numbers (TVDB's seasons) only apply to the show ani.zip links; another show is lined up by air date.
  const byImdb = episodeMatcher(zip, videos, imdb, now);
  let byEpNum: Map<number, Video> | undefined;
  if (!imdb && videos.length) {
    byEpNum = new Map<number, Video>();
    for (const v of videos) if (!byEpNum.has(v.episode)) byEpNum.set(v.episode, v);
  }
  const videoFor = (e: AniZipEpisode) => (!videos.length ? undefined : imdb ? byImdb(e) : byEpNum?.get(Number(e.episode)));
  const rawFromZip = regularEpisodes(zip).map((e: AniZipEpisode): AnimeEpisode => {
    const airDate = e.airDateUtc ?? e.airDate ?? e.airdate;
    return {
      number: Number(e.episode),
      ...(e.absoluteEpisodeNumber !== undefined && { absolute: e.absoluteEpisodeNumber }),
      title: episodeTitle(e, titles),
      image: e.image,
      overview: e.overview ?? e.summary,
      airDate,
      runtime: e.runtime ?? e.length,
      video: videoFor(e),
      upcoming: !!airDate && Date.parse(airDate) > now,
    };
  });
  // A number ani.zip skips, between two it has: listed, with nothing more than its number (O(N) linear build).
  const fromZip: AnimeEpisode[] = [];
  for (let i = 0; i < rawFromZip.length; i++) {
    if (i > 0) {
      const prev = rawFromZip[i - 1].number;
      const curr = rawFromZip[i].number;
      for (let n = prev + 1; n < curr; n++) fromZip.push({ number: n, upcoming: false, video: undefined });
    }
    fromZip.push(rawFromZip[i]);
  }
  const list = fromZip.length
    ? fromZip
    : Array.from({ length: anime.episodes ?? Math.max(0, (anime.nextAiringEpisode?.episode ?? 1) - 1) }, (_, i): AnimeEpisode => ({
        number: i + 1,
        upcoming: false,
        video: videoFor({ episode: String(i + 1) } as AniZipEpisode),
      }));
  // Episodes AniList has scheduled that ani.zip doesn't list yet.
  const scheduled = "airingSchedule" in anime ? anime.airingSchedule.nodes : [];
  const byNumber = new Map<number, AnimeEpisode>();
  for (const e of list) if (!byNumber.has(e.number)) byNumber.set(e.number, e);
  for (const s of scheduled) {
    const airDate = new Date(s.airingAt * 1000).toISOString();
    const upcoming = s.airingAt * 1000 > now;
    // Airing shows ani.zip hasn't caught up with: the aired ones still need
    // their video, or they'd be dropped from the shelf as unplayable.
    const video = upcoming ? undefined : videoFor({ episode: String(s.episode), airDateUtc: airDate } as AniZipEpisode);
    const existing = byNumber.get(s.episode);
    if (!existing) {
      const added: AnimeEpisode = { number: s.episode, airDate, upcoming, video };
      list.push(added);
      byNumber.set(s.episode, added);
    } else {
      if (upcoming) existing.upcoming = true;
      existing.airDate ??= airDate;
      existing.video ??= video;
    }
  }
  list.sort((a, b) => a.number - b.number);
  if (videos.length) oneVideoEach(list, videos);
  // Only once the catalog has answered: before that, nothing has a video yet.
  if (kitsu !== undefined && videos.length) {
    for (const e of list)
      if (!e.video && !e.upcoming)
        e.video = { id: `kitsu:${kitsu}:${e.number}`, title: e.title ?? `Episode ${e.number}`, season: 1, episode: e.number, released: e.airDate };
  }
  return list;
}

/**
 * Each video to one episode (#427): where several were given the same one, the episode that aired closest
 * to it keeps it (then the one its number lines up with, then the first). Then an episode left without a
 * video, between two that have one with exactly room for it in the catalog's order, takes the one there.
 */
function oneVideoEach(list: AnimeEpisode[], videos: Video[]) {
  const gap = (e: AnimeEpisode) => {
    const d = Math.abs(time(e.airDate) - time(e.video!.released));
    return Number.isFinite(d) ? d : Infinity;
  };
  const holder = new Map<string, AnimeEpisode>();
  for (const e of list) {
    if (!e.video) continue;
    const was = holder.get(e.video.id);
    if (!was) {
      holder.set(e.video.id, e);
      continue;
    }
    const better = gap(e) < gap(was) || (gap(e) === gap(was) && e.video.episode === e.number && was.video!.episode !== was.number);
    const loser = better ? was : e;
    if (better) holder.set(e.video.id, e);
    loser.video = undefined;
  }
  const { ordered, index: at } = orderedVideos(videos);
  for (let i = 0; i < list.length; i++) {
    if (list[i].video || list[i].upcoming) continue;
    let j = i;
    while (j < list.length && !list[j].video && !list[j].upcoming) j++;
    const before = i > 0 ? list[i - 1].video : undefined;
    const after = j < list.length ? list[j].video : undefined;
    const from = before ? at.get(before.id) : undefined;
    const to = after ? at.get(after.id) : undefined;
    if (from !== undefined && to !== undefined && to - from - 1 === j - i)
      for (let k = i; k < j; k++) if (!holder.has(ordered[from + 1 + k - i].id)) list[k].video = ordered[from + 1 + k - i];
    i = j;
  }
}

/**
 * {@link animeEpisodes}, worked out once for the same answers: the page's top and its episode list each ask
 * for the same entry's episodes (the top two times, for Play and what follows), and a show with a thousand of
 * them took a while each time (#397). What's kept is the same array, so effects keyed on it run once. Answers
 * older than a minute are worked out again, for what has aired since.
 */
export function sharedAnimeEpisodes(args: Parameters<typeof animeEpisodes>[0]): AnimeEpisode[] {
  const { anime, zip, videos, imdb, titles, now = Date.now() } = args;
  let byEntry = shared.get(videos);
  if (!byEntry) shared.set(videos, (byEntry = new Map()));
  const key = `${anime.id}|${imdb ?? ""}|${titles}|${args.kitsu ?? ""}`;
  const kept = byEntry.get(key);
  if (kept && kept.anime === anime && kept.zip === zip && now - kept.at < 60_000) return kept.episodes;
  const episodes = animeEpisodes({ ...args, now });
  byEntry.set(key, { anime, zip, at: now, episodes });
  return episodes;
}
const shared = new WeakMap<Video[], Map<string, { anime: AnimeCard | Anime; zip: AniZip | null | undefined; at: number; episodes: AnimeEpisode[] }>>();

/**
 * Progress by video id. Episodes played under the show's Kitsu id before it
 * was linked to its IMDb page are the same episodes: the newer record wins.
 */
export function progressByVideo(
  progress: Progress[],
  { episodes, imdb, kitsu, isMovie }: { episodes: AnimeEpisode[]; imdb?: string; kitsu?: number; isMovie: boolean },
) {
  const m = new Map(progress.map((p) => [p.videoId, p]));
  const alias = (from: string, to: string) => {
    const p = m.get(from);
    const q = m.get(to);
    if (p && (!q || p.updatedAt > q.updatedAt)) m.set(to, p);
  };
  if (imdb && kitsu) {
    for (const e of episodes) if (e.video) alias(`kitsu:${kitsu}:${e.number}`, e.video.id);
    if (isMovie) alias(`kitsu:${kitsu}`, imdb);
  }
  return m;
}

export interface UpNext {
  ep?: AnimeEpisode;
  /** Seconds in, when it resumes. */
  resumeAt?: number;
  kind: "resume" | "next" | "start";
  /** Everything was watched: it starts over (a grouped page's Play goes on to the next part instead, #327). */
  finished?: boolean;
}

/** Past this many seconds an unfinished episode resumes; before it, it plays again from the top. */
const RESUME_FROM = 30;

/** Up next: carry on from the episode you touched last. `watched` is the fraction that counts as seen. */
export function upNext({
  episodes,
  byVideo,
  isMovie,
  metaId,
  watched,
}: {
  episodes: AnimeEpisode[];
  byVideo: Map<string, Progress>;
  isMovie: boolean;
  metaId?: string;
  watched: number;
}): UpNext {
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
      // Unfinished: resume it, or (barely started) play it again from the top.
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

/** The Play button's words for what `upNext` chose. */
export function upNextLabel(next: UpNext, isMovie: boolean) {
  if (isMovie) return next.resumeAt ? `Resume · ${formatTime(next.resumeAt)}` : "Play";
  const ep = next.ep;
  if (!ep) return "Play";
  if (next.kind === "resume") return `Resume Episode ${ep.number}`;
  if (next.kind === "next") return `Play Episode ${ep.number}`;
  return ep.number === 1 ? "Play First Episode" : `Play Episode ${ep.number}`;
}
