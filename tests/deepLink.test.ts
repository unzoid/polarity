import { expect, test } from "bun:test";
import { parseDeepLink, partyPage, tvSignInLink, watchPage } from "../src/lib/deepLink/deepLink";
import { titleRoute, type TitleLookups } from "../src/lib/deepLink/open";

const TOKEN = "AbCdEfGhIjKlMnOpQrSt-_AbCdEfGhIjKlMnOpQrSt-";
const together = (q: Record<string, string>) => `polarity://together?${new URLSearchParams(q)}`;

test("title, party, TMDB, anime, and dev-scheme deep links + web page links", () => {
  expect(parseDeepLink("polarity://title/series/tt0000000")).toEqual({ kind: "title", type: "series", id: "tt0000000" });
  expect(parseDeepLink("polarity://title/movie/kitsu%3A42")).toEqual({ kind: "title", type: "movie", id: "kitsu:42" });
  expect(parseDeepLink(`polarity://party/${TOKEN}`)).toEqual({ kind: "party", token: TOKEN });
  expect(parseDeepLink("polarity://title/movie/tmdb%3A603")).toEqual({ kind: "tmdb", type: "movie", id: 603 });
  expect(parseDeepLink("polarity://title/series/tmdb:1399")).toEqual({ kind: "tmdb", type: "series", id: 1399 });
  expect(parseDeepLink("polarity://anime/anilist/21")).toEqual({ kind: "anime", source: "anilist", id: 21 });
  expect(parseDeepLink("polarity://anime/mal/5114")).toEqual({ kind: "anime", source: "mal", id: 5114 });
  expect(parseDeepLink("polarity-dev://title/movie/tt0000000", "polarity-dev")).toEqual({ kind: "title", type: "movie", id: "tt0000000" });
  expect(parseDeepLink("polarity://title/movie/tt0000000", "polarity-dev")).toBeNull();
  expect(parseDeepLink("polarity-dev://title/movie/tt0000000")).toBeNull();
  expect(parseDeepLink("polarity-dev://together?u=https%3A%2F%2Fmedia.example.com%2Ffilm.mkv", "polarity-dev")).toMatchObject({ kind: "together" });

  for (const bad of [
    "polarity://title/series", "polarity://title/channel/tt0000000", "polarity://title/movie/tt0000000/extra",
    "polarity://title/movie/file:abc", "polarity://title/movie/%E0%A4%A", "polarity://title/movie/tt0000000?play=1",
    "polarity://play/movie/tt0000000", "polarityx://title/movie/tt0000000", "https://getpolar.app/watch/?type=movie&id=tt0000000",
    "polarity://party/K7Q2ZP", `polarity://party/${TOKEN}/x`, `polarity://party/${TOKEN}x`, "polarity://party/",
    "polarity://title/movie/tmdb:0", "polarity://title/movie/tmdb:12a", "polarity://title/movie/tmdb:12345678901",
    "polarity://title/anime/tmdb:1", "polarity://anime/kitsu/1", "polarity://anime/anilist/",
    "polarity://anime/anilist/01", "polarity://anime/mal/1/2", "polarity://anime/mal/1?x",
  ]) expect(parseDeepLink(bad)).toBeNull();

  expect(watchPage("series", "tt0000000")).toBe("https://getpolar.app/watch/?type=series&id=tt0000000");
  expect(watchPage("movie", "kitsu:42")).toBe("https://getpolar.app/watch/?type=movie&id=kitsu%3A42");
  expect([watchPage("movie", "file:abc"), watchPage("movie", "link:https://media.example.com/film.mkv"), watchPage("movie", "tmdb:603")]).toEqual([null, null, null]);
  expect(partyPage(TOKEN)).toBe(`https://getpolar.app/party/?t=${TOKEN}`);
});

test("watch-together and TV sign-in links validate inputs strictly", () => {
  expect(parseDeepLink(together({ u: "https://media.example.com/film.mp4", t: "75", n: "A film" }))).toEqual({
    kind: "together", url: "https://media.example.com/film.mp4", at: 75, name: "A film",
  });
  expect(parseDeepLink(together({ u: "https://youtu.be/AbCdEfGhIjK" }))).toEqual({ kind: "together", url: "https://www.youtube.com/watch?v=AbCdEfGhIjK", at: 0 });
  const odd = parseDeepLink(together({ u: "https://media.example.com/a.webm", t: "999999", n: `  Two\nlines\u202e${"x".repeat(400)}` }));
  expect(odd).toMatchObject({ at: 86400 });
  expect(odd?.kind === "together" && odd.name).toBe(`Two lines${"x".repeat(191)}`);

  for (const q of [
    { u: "javascript:alert(1)" }, { u: "file:///home/film.mp4" }, { u: "https://user:pass@media.example.com/film.mp4" },
    { u: `https://media.example.com/${"a".repeat(2100)}.mp4` }, { u: "https://media.example.com/film.mp4", t: "-5" },
    { u: "https://media.example.com/film.mp4", t: "1.5" }, { u: "https://media.example.com/film.mp4", play: "1" }, { t: "5" },
  ]) expect(parseDeepLink(together(q))).toBeNull();
  expect(parseDeepLink("polarity://together?u=https%3A%2F%2Fmedia.example.com%2Fa.mp4&u=https%3A%2F%2Fmedia.example.com%2Fb.mp4")).toBeNull();
  expect(parseDeepLink("polarity://together/https%3A%2F%2Fmedia.example.com%2Fa.mp4")).toBeNull();

  expect(tvSignInLink("HJKMNPQR")).toBe("polarity://tv-sign-in/HJKMNPQR");
  expect(tvSignInLink("hjkm-npqr")).toBe("polarity://tv-sign-in/HJKMNPQR");
  expect(parseDeepLink(tvSignInLink("HJKM-NPQR"))).toEqual({ kind: "tv-sign-in", code: "HJKMNPQR" });
  expect(parseDeepLink(tvSignInLink("23456789", "polarity-dev"), "polarity-dev")).toEqual({ kind: "tv-sign-in", code: "23456789" });
  for (const bad of [
    "polarity://tv-sign-in/", "polarity://tv-sign-in/HJKMNPQ", "polarity://tv-sign-in/HJKMNPQRS",
    "polarity://tv-sign-in/HJKMNPQ0", "polarity://tv-sign-in/hjkmnpqr", "polarity://tv-sign-in/HJKM-NPQR",
    "polarity://tv-sign-in/%48JKMNPQR", "polarity://tv-sign-in/HJKMNPQR/", "polarity://tv-sign-in/HJKMNPQR/approve",
    "polarity://tv-sign-in/HJKMNPQR?approve=1", "polarity://tv-sign-in/HJKMNPQR#x", "polarity://tv-sign-in?c=HJKMNPQR",
    "polarity://tv-sign-in", "polarity-dev://tv-sign-in/HJKMNPQR", "https://getpolar.app/tv-sign-in/HJKMNPQR",
  ]) expect(parseDeepLink(bad)).toBeNull();
});

test("titleRoute resolves direct, TMDB, and MAL lookups and reports errors", async () => {
  const asked: string[] = [];
  const lookups: TitleLookups = {
    imdbForTmdb: async (type, id) => (asked.push(`tmdb ${type} ${id}`), id === 603 ? "tt0000603" : null),
    anilistForMal: async (id) => (asked.push(`mal ${id}`), id === 5114 ? 5114001 : null),
  };
  expect(await titleRoute({ kind: "title", type: "series", id: "kitsu:42" }, lookups)).toEqual({ name: "detail", type: "series", id: "kitsu:42" });
  expect(await titleRoute({ kind: "tmdb", type: "movie", id: 603 }, lookups)).toEqual({ name: "detail", type: "movie", id: "tt0000603" });
  expect(await titleRoute({ kind: "anime", source: "anilist", id: 21 }, lookups)).toEqual({ name: "anime-detail", id: 21 });
  expect(await titleRoute({ kind: "anime", source: "mal", id: 5114 }, lookups)).toEqual({ name: "anime-detail", id: 5114001 });
  expect(asked).toEqual(["tmdb movie 603", "mal 5114"]);
  expect(await titleRoute({ kind: "tmdb", type: "series", id: 1 }, lookups)).toContain("TMDB key");
  expect(await titleRoute({ kind: "anime", source: "mal", id: 1 }, lookups)).toContain("AniList doesn't know");
  const down: TitleLookups = { imdbForTmdb: () => Promise.reject(new Error("offline")), anilistForMal: () => Promise.reject(new Error("offline")) };
  expect(await titleRoute({ kind: "tmdb", type: "movie", id: 603 }, down)).toContain("couldn't reach TMDB");
  expect(await titleRoute({ kind: "anime", source: "mal", id: 5114 }, down)).toContain("couldn't reach AniList");
});
