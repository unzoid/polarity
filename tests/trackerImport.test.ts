import "./storageStub";
import { describe, expect, test } from "bun:test";
import { simklPreviewText, simklSummaryText } from "../src/components/settings/SimklImport";
import { planSimklImport, readSimklImport } from "../src/lib/simkl/simklImport";
import { planTraktImport, readTraktImport, watchedEpisodes, watchedFilm } from "../src/lib/trakt/traktImport";

describe("Simkl account import (#86)", () => {
  const T1 = "2026-03-02T00:00:00Z", T2 = "2026-03-03T00:00:00Z";
  const answers: Record<string, unknown> = {
    shows: {
      shows: [
        { status: "watching", show: { title: "Harbour Lights", ids: { simkl: 7, imdb: "tt0000002" } }, seasons: [{ number: 1, episodes: [{ number: 1, watched_at: T1 }, { number: 2 }] }] },
        { status: "plantowatch", added_to_watchlist_at: T2, show: { title: "The Lantern Keepers", ids: { simkl: 8, imdb: "tt0000003" } } },
        { status: "plantowatch", show: { title: "Unknown", ids: { simkl: 9 } } },
      ],
    },
    movies: { movies: [{ status: "completed", last_watched_at: T2, movie: { title: "Night Train", ids: { simkl: 1, imdb: "tt0000001" } } }, { status: "plantowatch", movie: { title: "Morning Ferry", ids: { simkl: 2, imdb: "tt0000004" } } }] },
    anime: { anime: [{ status: "completed", show: { title: "Paper Kites", ids: { simkl: 3, kitsu: 5 } }, seasons: [{ number: 1, episodes: [{ number: 3, watched_at: T1 }] }] }] },
  };

  test("reads shows/movies/anime, plans selected slices, handles empty account & UI copy", async () => {
    const got: string[] = [];
    const p = await readSimklImport("TOKEN", {
      get: async (path, query, caller) => (got.push(`${path}?${new URLSearchParams(query)}`), expect(caller.token).toBe("TOKEN"), answers[path.split("/").pop() ?? ""]),
    });
    expect(got).toEqual(["/sync/all-items/shows?extended=full&episode_watched_at=yes", "/sync/all-items/movies?extended=full&episode_watched_at=yes", "/sync/all-items/anime?extended=full&episode_watched_at=yes"]);
    expect(p.library).toEqual([{ id: "tt0000003", type: "series", name: "The Lantern Keepers", addedAt: Date.parse(T2) }, { id: "tt0000004", type: "movie", name: "Morning Ferry", addedAt: 0 }]);
    expect(p.progress.map((r) => r.videoId)).toEqual(["tt0000002:1:1", "tt0000001", "kitsu:5:3"]);
    expect([p.listed, p.watchedFilms, p.watchedEpisodes, p.unlinked]).toEqual([2, 1, 2, 1]);
    expect(planSimklImport(p, { library: false, watched: true })).toEqual({ library: [], progress: p.progress });
    expect(planSimklImport(p, { library: true, watched: false })).toEqual({ library: p.library, progress: [] });

    const empty = await readSimklImport("TOKEN", { get: async () => null });
    expect([empty.library, empty.progress, empty.unlinked]).toEqual([[], [], 0]);
    expect(simklPreviewText(empty)).toBe("Nothing on Plan to Watch. Nothing watched yet.");
    expect(simklPreviewText({ listed: 1, watchedFilms: 2, watchedEpisodes: 1, unlinked: 3 })).toBe("1 title on Plan to Watch. 2 films and 1 episode watched. 3 titles without an IMDb page or a Kitsu entry left out.");
    expect(simklSummaryText({ library: 1, progress: 1 })).toBe("Added 1 title to your library and 1 watched film or episode.");
  });
});

describe("Trakt account import (#85)", () => {
  const film = (imdb: string | undefined, title = "Night Train") => ({ title, ids: { trakt: 1, ...(imdb ? { imdb } : {}) } });
  const watchlist = [
    { type: "movie", listed_at: "2026-01-02T00:00:00.000Z", movie: film("tt0000001") },
    { type: "show", listed_at: "2026-01-03T00:00:00.000Z", show: film("tt0000002", "Harbour Lights") },
    { type: "season", listed_at: "2026-01-01T00:00:00.000Z", season: { number: 2 }, show: film("tt0000002", "Harbour Lights") },
    { type: "movie", listed_at: "2026-01-04T00:00:00.000Z", movie: film(undefined) },
  ];
  const watchedMovies = [{ plays: 2, last_watched_at: "2026-02-01T00:00:00.000Z", movie: film("tt0000003", "Paper Moon Lane") }, { plays: 1, last_watched_at: "2026-02-02T00:00:00.000Z", movie: film(undefined) }];
  const watchedShows = [
    {
      plays: 3, last_watched_at: "2026-03-01T00:00:00.000Z", show: film("tt0000002", "Harbour Lights"),
      seasons: [{ number: 0, episodes: [{ number: 1, plays: 1, last_watched_at: "2026-02-20T00:00:00.000Z" }] }, { number: 1, episodes: [{ number: 1, plays: 1, last_watched_at: "2026-02-21T00:00:00.000Z" }, { number: 2, plays: 1 }, { number: 0 }] }],
    },
    { plays: 1, last_watched_at: "2026-03-01T00:00:00.000Z", show: film(undefined), seasons: [{ number: 1, episodes: [{ number: 1 }] }] },
  ];
  const account = (pages: unknown[][] = [watchlist]) => {
    const asked: string[] = [];
    const get = async (path: string, caller: { token?: string }) => {
      asked.push(`${caller.token} ${path}`);
      if (path.startsWith("/sync/watchlist")) return pages[Number(/page=(\d+)/.exec(path)![1]) - 1] ?? [];
      if (path === "/sync/watched/movies") return watchedMovies;
      if (path === "/sync/watched/shows") return watchedShows;
      throw new Error(path);
    };
    return { asked, deps: { get } };
  };

  test("reads paginated watchlist and watched items, plans selected slices, and tolerates odd shapes", async () => {
    const a1 = account();
    const p = await readTraktImport("TOKEN", a1.deps);
    expect(a1.asked).toEqual(["TOKEN /sync/watchlist?sort_by=added&sort_how=asc&page=1&limit=100", "TOKEN /sync/watched/movies", "TOKEN /sync/watched/shows"]);
    expect(p.library).toEqual([{ id: "tt0000001", type: "movie", name: "Night Train", addedAt: Date.parse("2026-01-02T00:00:00.000Z") }, { id: "tt0000002", type: "series", name: "Harbour Lights", addedAt: Date.parse("2026-01-01T00:00:00.000Z") }]);
    expect(p.progress.map((r) => [r.videoId, r.updatedAt])).toEqual([
      ["tt0000003", Date.parse("2026-02-01T00:00:00.000Z")], ["tt0000002:0:1", Date.parse("2026-02-20T00:00:00.000Z")],
      ["tt0000002:1:1", Date.parse("2026-02-21T00:00:00.000Z")], ["tt0000002:1:2", Date.parse("2026-03-01T00:00:00.000Z")],
    ]);
    expect(p).toMatchObject({ listedFilms: 1, listedShows: 1, watchedFilms: 1, watchedEpisodes: 3, unlinked: 3 });
    expect(planTraktImport(p, { library: true, watched: false })).toEqual({ library: p.library, progress: [] });
    expect(planTraktImport(p, { library: false, watched: true })).toEqual({ library: [], progress: p.progress });

    const full = Array.from({ length: 100 }, (_, i) => ({ type: "movie", listed_at: "2026-01-02T00:00:00.000Z", movie: film(`tt1${String(i).padStart(6, "0")}`) }));
    const a2 = account([full, watchlist.slice(0, 1)]);
    const p2 = await readTraktImport("TOKEN", a2.deps);
    expect([a2.asked.filter((a) => a.includes("/sync/watchlist")).length, p2.listedFilms]).toEqual([2, 101]);

    expect([watchedFilm({ movie: film("tt0000001") }), watchedFilm(null)]).toEqual([undefined, undefined]);
    expect(watchedEpisodes({ show: film("tt0000002"), seasons: "x" })).toEqual([]);
    expect(watchedEpisodes({ show: film("tt0000002"), seasons: [{ number: -1, episodes: [{ number: 1, last_watched_at: "2026-01-01T00:00:00.000Z" }] }] })).toEqual([]);
  });
});
