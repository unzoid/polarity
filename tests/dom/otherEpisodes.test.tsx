import { expect, test } from "bun:test";
import { act } from "react";
import { autoPickOrder, useSourceFilters, type SourceFilters } from "../../src/lib/playback/sources";
import type { RankedStream } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";

const source = (name: string, other = false, resolution = 1080, filename?: string): RankedStream => ({
  stream: { url: `https://media.example.com/${name}.mkv`, ...(filename ? { behaviorHints: { filename } } : {}) },
  addon: "Addon",
  quality: { resolution, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages: [], tags: [] },
  label: name,
  requestId: other ? "kitsu:12:5" : "tt0000001:1:5",
  fileEpisode: other ? "Episode 6" : "S01E05",
  otherEpisode: other,
});

const streams = [source("next-episode", true, 2160), source("right"), source("right-720", false, 720), source("previous-episode", true, 2160)];

test("#225: autoplay skips other episodes and source filters demote them after filtered matches", async () => {
  expect(autoPickOrder(streams).map((r) => r.label)).toEqual(["right", "right-720"]);
  expect(autoPickOrder(streams.filter((r) => r.otherEpisode))).toEqual([]);

  let f!: SourceFilters;
  const Probe = () => ((f = useSourceFilters(streams, undefined)), null);
  await renderWithQuery(<Probe />);
  expect(f.view.map(({ r }) => r.label)).toEqual(["right", "right-720", "next-episode", "previous-episode"]);
  expect([f.matched, f.otherEpisodes]).toEqual([2, 2]);
  await act(async () => f.set({ res: "1080" }));
  expect(f.view.map(({ r }) => r.label)).toEqual(["right", "right-720", "next-episode", "previous-episode"]);
  expect([f.matched, f.otherEpisodes]).toEqual([1, 2]);
});

test("source lists demote misindexed files of another title after valid sources and expose wrongTitle", async () => {
  const misindexed = source("wrong-show", false, 2160, "COBALT.S01E05.2160p.WEB-DL.mkv");
  const valid = source("right-show", false, 1080, "Silver.Harbor.S01E05.1080p.WEB-DL.mkv");
  let f!: SourceFilters;
  const Probe = () => ((f = useSourceFilters([misindexed, valid], undefined, undefined, null, null, "en", { names: ["Silver Harbor"], originalLanguage: "en", isSeries: true })), null);
  await renderWithQuery(<Probe />);
  expect(f.view.map(({ r }) => r.label)).toEqual(["right-show", "wrong-show"]);
  expect([f.matched, f.otherEpisodes, f.wrongTitle(misindexed), f.wrongTitle(valid)]).toEqual([1, 1, "COBALT", undefined]);
});
