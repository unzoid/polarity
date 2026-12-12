import { expect, test } from "bun:test";
import { lastUsedInfoValue, lastUsedLabel, lastUsedSource, savedDownload, savedSource } from "../src/lib/playback/savedSource";
import type { Progress, RankedStream, Stream } from "../src/lib/types";

const ranked = (stream: Stream, extra: Partial<RankedStream> = {}): RankedStream =>
  ({ addon: "Open Films", stream, quality: {}, label: "", ...extra }) as unknown as RankedStream;
const film = { url: "https://media.example.com/film.mkv" };
const other = { url: "https://media.example.com/other.mkv" };
const torrent = { infoHash: "A".repeat(40), fileIdx: 2 };
const want = { metaId: "tt0000001", videoId: "tt0000001:1:1" };
const progressOf = (patch: Partial<Progress> & Pick<Progress, "metaId" | "videoId">): Progress => ({
  type: "series",
  name: "Test Show",
  position: 120,
  duration: 2400,
  updatedAt: 1000,
  ...patch,
});

test("a saved source is gone on with only while the add-ons offer it for this episode (#394)", () => {
  const saved = { ...want, stream: film };
  const answer = [ranked(other), ranked({ ...film, title: "as offered now" })];
  expect(savedSource(saved, want, answer)?.stream.title).toBe("as offered now");
  // Not in this episode's answer: nothing to resume, the answer is ranked as for a first play.
  expect(savedSource(saved, want, [ranked(other)])).toBeUndefined();
  // A torrent by its hash (any case) and file.
  expect(savedSource({ ...want, stream: torrent }, want, [ranked({ infoHash: "a".repeat(40), fileIdx: 2 })])).toBeDefined();
  expect(savedSource({ ...want, stream: torrent }, want, [ranked({ infoHash: "a".repeat(40), fileIdx: 1 })])).toBeUndefined();
});

test("a source saved for another title or episode is never gone on with (#394)", () => {
  const answer = [ranked(film)];
  // Another title sharing the episode's video id (a wrong link): its progress isn't this one's.
  expect(savedSource({ metaId: "tt0000002", videoId: want.videoId, stream: film }, want, answer)).toBeUndefined();
  expect(savedSource({ metaId: want.metaId, videoId: "tt0000001:1:2", stream: film }, want, answer)).toBeUndefined();
  expect(savedSource(null, want, answer)).toBeUndefined();
  expect(savedSource({ ...want, stream: undefined }, want, answer)).toBeUndefined();
});

test("a saved source that turns out to be another episode or another title is never resumed", () => {
  const saved = { ...want, stream: film };
  const wrongEp = { ...ranked(film), otherEpisode: true };
  expect(savedSource(saved, want, [wrongEp])).toBeUndefined();
  const offered = ranked(film);
  const wrongTitles = new Map([[offered, "Wrong Show"]]);
  expect(savedSource(saved, want, [offered], wrongTitles)).toBeUndefined();
});

test("the episode's download it was last played from goes on without asking (#394)", () => {
  const file = { url: "file:///downloads/film.mkv" };
  expect(savedDownload({ ...want, stream: file }, want, file)).toBe(file);
  expect(savedDownload({ ...want, stream: film }, want, file)).toBeUndefined();
  expect(savedDownload({ ...want, stream: file }, want, undefined)).toBeUndefined();
});

test("lastUsedSource resolves exact stream for URL, torrent hash+fileIdx, ytId, and ignores ineligible rows", () => {
  const p = [progressOf({ ...want, stream: torrent })];
  const epWrong = ranked({ infoHash: "a".repeat(40), fileIdx: 2 }, { otherEpisode: true });
  const epRight = ranked({ infoHash: "a".repeat(40), fileIdx: 2 });
  expect(lastUsedSource(p, { type: "series", ...want }, [epWrong], (r) => !r.otherEpisode)).toBeUndefined();
  const hit = lastUsedSource(p, { type: "series", ...want }, [epWrong, epRight], (r) => !r.otherEpisode);
  expect(hit).toEqual({ key: `${"a".repeat(40)}#2`, kind: "exact" });
  expect(lastUsedLabel(hit!, want.videoId)).toBe("Last used");
  expect(lastUsedInfoValue(hit!, want.videoId)).toBe("Last used source for this video");
});

test("lastUsedSource resolves series season-pack infoHash and bingeGroup from most recent other episode", () => {
  const packHash = "b".repeat(40);
  const older = progressOf({
    metaId: "tt0000001",
    videoId: "tt0000001:1:1",
    season: 1,
    episode: 1,
    updatedAt: 100,
    stream: { url: "https://media.example.com/old.mkv", behaviorHints: { bingeGroup: "old-group" } },
  });
  const latest = progressOf({
    metaId: "tt0000001",
    videoId: "tt0000001:1:4",
    season: 1,
    episode: 4,
    updatedAt: 500,
    stream: { infoHash: packHash.toUpperCase(), fileIdx: 3, behaviorHints: { bingeGroup: "group-a" } },
  });

  // Season-pack torrent match (different fileIdx for next episode, same infoHash)
  const ep5Pack = ranked({ infoHash: packHash, fileIdx: 4 });
  const ep5Binge = ranked({ url: "https://media.example.com/ep5.mkv", behaviorHints: { bingeGroup: "group-a" } });
  const hitSameSeason = lastUsedSource(
    [older, latest],
    { type: "series", metaId: "tt0000001", videoId: "tt0000001:1:5" },
    [ep5Binge, ep5Pack],
    () => true,
  );
  expect(hitSameSeason?.kind).toBe("series");
  if (hitSameSeason?.kind === "series") {
    expect(hitSameSeason.via).toBe("infoHash");
    expect(hitSameSeason.key).toBe(`${packHash}#4`);
  }
  expect(lastUsedLabel(hitSameSeason!, "tt0000001:1:5")).toBe("Used on E4");
  expect(lastUsedInfoValue(hitSameSeason!, "tt0000001:1:5")).toBe("Same release as S1, E4");

  // Cross-season label includes season code
  expect(lastUsedLabel(hitSameSeason!, "tt0000001:2:1")).toBe("Used on S1, E4");

  // Binge group fallback when no season-pack infoHash matches; first in display order wins
  const ep5Binge2 = ranked({ url: "https://media.example.com/ep5-alt.mkv", behaviorHints: { bingeGroup: "group-a" } });
  const hitBinge = lastUsedSource(
    [older, latest],
    { type: "series", metaId: "tt0000001", videoId: "tt0000001:1:5" },
    [ranked(other), ep5Binge, ep5Binge2],
    () => true,
  );
  expect(hitBinge?.kind).toBe("series");
  if (hitBinge?.kind === "series") {
    expect(hitBinge.via).toBe("bingeGroup");
    expect(hitBinge.key).toBe("https://media.example.com/ep5.mkv");
  }
  expect(lastUsedInfoValue(hitBinge!, "tt0000001:1:5")).toBe("Same add-on series group as S1, E4");

  // Movies never do cross-episode series matching
  expect(
    lastUsedSource([latest], { type: "movie", metaId: "tt0000001", videoId: "tt0000001:1:5" }, [ep5Pack], () => true),
  ).toBeUndefined();
});
