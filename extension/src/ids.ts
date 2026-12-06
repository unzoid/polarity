// Pure URL/ID parsing and deep-link builders for the browser extension (#208).
export type ContentType = "movie" | "series";
export type Title = { db: "imdb"; type: ContentType; id: string } | { db: "tmdb"; type: ContentType; id: number } | { db: "anilist" | "mal"; id: number };

export const SITE = "https://getpolar.app";
export const LINK_MAX = 2048;

const IMDB_PATH = /^(?:\/[a-z]{2}(?:-[a-z]{2})?)?\/title\/(tt\d{1,10})\/?$/;
const IMDB_LINK_PATH = /^(?:\/[a-z]{2}(?:-[a-z]{2})?)?\/title\/(tt\d{1,10})(?:\/maindetails)?\/?$/;
const TMDB_PATH = /^\/(movie|tv)\/([1-9]\d{0,9})(?:-[^/]*)?\/?$/;
const ANIME_PATH = /^\/anime\/([1-9]\d{0,9})(?:\/[^/]+)?\/?$/;
const TRAKT_LISTS = new Set(["trending", "popular", "favorited", "recommended", "watched", "collected", "anticipated", "boxoffice", "streaming", "calendar", "new", "premieres"]);
const YOUTUBE_ID = /^[\w-]{11}$/;

const host = (u: URL) => u.hostname.replace(/^(www|m)\./, "");
const parse = (href: string): URL | null => {
  try {
    const u = new URL(href);
    return u.protocol === "https:" || u.protocol === "http:" ? u : null;
  } catch {
    return null;
  }
};

export const imdbType = (ogType: string | null | undefined): ContentType | null =>
  ogType === "video.movie" ? "movie" : ogType === "video.tv_show" ? "series" : null;

export function titleFromAddress(href: string, ogType?: string | null): Title | null {
  const u = parse(href);
  if (!u) return null;
  const path = u.pathname;
  const site = host(u);
  if (site === "imdb.com") {
    const m = IMDB_PATH.exec(path);
    const type = m && imdbType(ogType);
    return m && type ? { db: "imdb", type, id: m[1] } : null;
  }
  if (site === "themoviedb.org") {
    const m = TMDB_PATH.exec(path);
    return m ? { db: "tmdb", type: m[1] === "tv" ? "series" : "movie", id: Number(m[2]) } : null;
  }
  if (site === "anilist.co" || site === "myanimelist.net") {
    const m = ANIME_PATH.exec(path);
    return m ? { db: site === "anilist.co" ? "anilist" : "mal", id: Number(m[1]) } : null;
  }
  return null;
}

export function titleFromLinks(href: string, hrefs: readonly string[]): Title | null {
  const u = parse(href);
  if (!u) return null;
  const site = host(u);
  let type: ContentType | null = null;
  if (site === "trakt.tv" || site === "app.trakt.tv") {
    const m = /^\/(movies|shows)\/([^/]+)\/?$/.exec(u.pathname);
    if (!m || TRAKT_LISTS.has(m[2])) return null;
    type = m[1] === "shows" ? "series" : "movie";
  } else if (site === "letterboxd.com") {
    if (!/^\/film\/[^/]+\/?$/.exec(u.pathname)) return null;
  } else {
    return null;
  }
  let tmdb: { type: ContentType; id: number } | null = null;
  let imdb: string | null = null;
  for (const raw of hrefs) {
    const link = parse(raw);
    if (!link) continue;
    const h = host(link);
    if (!imdb && h === "imdb.com") imdb = IMDB_LINK_PATH.exec(link.pathname)?.[1] ?? null;
    if (!tmdb && h === "themoviedb.org") {
      const t = TMDB_PATH.exec(link.pathname);
      if (t) tmdb = { type: t[1] === "tv" ? "series" : "movie", id: Number(t[2]) };
    }
  }
  type ??= tmdb?.type ?? "movie";
  if (imdb) return { db: "imdb", type, id: imdb };
  return tmdb ? { db: "tmdb", type, id: tmdb.id } : null;
}

export function openPage(title: Title): string {
  const q =
    title.db === "imdb"
      ? { type: title.type, id: title.id }
      : title.db === "tmdb"
        ? { type: title.type, id: `tmdb:${title.id}` }
        : { type: "anime", id: `${title.db}:${title.id}` };
  return `${SITE}/watch/?${new URLSearchParams(q)}`;
}

export function youtubeVideo(href: string): string | null {
  const u = parse(href);
  if (!u) return null;
  const site = host(u);
  if (site === "youtu.be") {
    const id = u.pathname.slice(1);
    return YOUTUBE_ID.test(id) ? id : null;
  }
  if (site !== "youtube.com") return null;
  if (u.pathname === "/watch") {
    const v = u.searchParams.get("v") ?? "";
    return YOUTUBE_ID.test(v) ? v : null;
  }
  return /^\/(shorts|live)\/([\w-]{11})\/?$/.exec(u.pathname)?.[2] ?? null;
}

export const VIDEO_TYPES = ["mp4", "mkv", "webm", "m3u8", "mpd"] as const;
const VIDEO_PATH = new RegExp(`\\.(${VIDEO_TYPES.join("|")})$`, "i");
export const VIDEO_PATTERNS = VIDEO_TYPES.flatMap((t) => [t, t.toUpperCase()]).flatMap((t) => [`*://*/*.${t}`, `*://*/*.${t}?*`]);

export function isVideoAddress(href: string | undefined): href is string {
  if (!href || href.length > LINK_MAX) return false;
  const u = parse(href);
  return !!u && !u.username && !u.password && VIDEO_PATH.test(u.pathname);
}

export const pageName = (text: string | null | undefined): string =>
  (text ?? "").replace(/\s+/g, " ").replace(/[\p{Cc}\p{Cf}]/gu, "").replace(/ - YouTube$/, "").trim().slice(0, 200);

export function togetherPage(url: string, at = 0, name = ""): string {
  const t = Number.isFinite(at) ? Math.min(86400, Math.max(0, Math.floor(at))) : 0;
  const q = new URLSearchParams({ u: url, t: String(t) });
  const n = pageName(name);
  if (n) q.set("n", n);
  return `${SITE}/party/#${q}`;
}

export const youtubeLink = (id: string) => `https://www.youtube.com/watch?v=${id}`;
