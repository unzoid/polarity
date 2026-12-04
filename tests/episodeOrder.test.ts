import "./storageStub";
import { describe, expect, test } from "bun:test";
import { firstInOrder, LEFTOVER_LABEL, nextInOrder, orderLabel, orderView, previousInOrder, shelfGroupOf, shelfGroups, type EpisodeOrder } from "../src/lib/library/episodeOrder";
import { readChosen, withChoice } from "../src/lib/library/episodeOrderChoice";
import { seasonsOf, upNext } from "../src/lib/library/episodes";
import type { Meta, Progress, Video } from "../src/lib/types";

const id = (s: number, e: number) => `tt0000001:${s}:${e}`;
const ep = (season: number, episode: number, released = "2020-01-01"): Video => ({ id: id(season, episode), title: `Made Up ${season}x${episode}`, season, episode, released });
const videos = [ep(0, 1), ep(1, 1), ep(1, 2), ep(2, 1), ep(2, 2, "2999-01-01")];
const meta = { id: "tt0000001", type: "series", name: "Made Up Show", videos } as Meta;
const order: EpisodeOrder = {
  id: "aa01", name: "Story Order", kind: "storyArc",
  groups: [
    { name: "Prologue", episodes: [id(0, 1)] },
    { name: "Arc One", episodes: [id(2, 1), id(1, 1), id(9, 9)] },
    { name: "Arc Two", episodes: [id(1, 1), id(2, 2)] },
    { name: "Gone", episodes: [id(8, 1)] },
  ],
};
const view = orderView(order, videos);
const ids = (list: (Video | undefined)[]) => list.map((v) => v?.id);
const progress = (videoId: string, position: number, updatedAt = 1): Progress => ({ metaId: "tt0000001", videoId, position, duration: 100, updatedAt }) as Progress;

describe("orderView, navigation, upNext, shelfGroups & choice persistence", () => {
  test("groups follow order without duplicates, preserve aired Video refs, and handle edge cases", () => {
    expect(view.groups.map((g) => [g.id, g.label, ids(g.videos)])).toEqual([
      [1, "Prologue", [id(0, 1)]], [2, "Arc One", [id(2, 1), id(1, 1)]], [3, "Arc Two", [id(2, 2)]], [4, LEFTOVER_LABEL, [id(1, 2)]],
    ]);
    expect(view.groups.at(-1)?.leftover).toBe(true);
    expect(ids(view.sequence)).toEqual([id(0, 1), id(2, 1), id(1, 1), id(2, 2), id(1, 2)]);
    expect([view.number.get(id(1, 1)), view.number.get(id(2, 1)), view.groupOf.get(id(1, 2))]).toEqual([2, 1, 4]);
    expect(view.sequence.find((v) => v.id === id(1, 1))).toBe(videos[1]);
    expect(orderView({ ...order, groups: [{ name: " ", episodes: videos.map((v) => v.id) }] }, videos).groups.map((g) => g.label)).toEqual(["Part 1"]);
    const none = orderView({ ...order, groups: [{ name: "X", episodes: [id(7, 7)] }] }, videos);
    expect(none.groups.map((g) => g.label)).toEqual([LEFTOVER_LABEL]);
    expect(none.sequence).toHaveLength(videos.length);
  });

  test("next/previous/first navigation and upNext follow order while skipping unreleased/leftovers", () => {
    expect([nextInOrder(view, id(0, 1))?.id, nextInOrder(view, id(2, 1))?.id, nextInOrder(view, id(1, 1)), nextInOrder(view, "tt0000001:5:5")])
      .toEqual([id(2, 1), id(1, 1), undefined, undefined]);
    expect([previousInOrder(view, id(1, 1))?.id, previousInOrder(view, id(0, 1)), previousInOrder(view, id(1, 2))])
      .toEqual([id(2, 1), undefined, undefined]);
    expect(firstInOrder(view)?.id).toBe(id(0, 1));

    expect([upNext(meta, [], view).video?.id, upNext(meta, []).video?.id]).toEqual([id(0, 1), id(1, 1)]);
    const done = [progress(id(2, 1), 100)];
    expect(upNext(meta, done, view)).toMatchObject({ kind: "next", video: { id: id(1, 1) } });
    expect(upNext(meta, done).kind).toBe("start");
    expect(upNext(meta, [progress(id(1, 1), 50)], view)).toMatchObject({ kind: "resume", resumeAt: 50, video: { id: id(1, 1) } });
  });

  test("shelfGroups, orderLabel, and remembered choice LRU", () => {
    expect(shelfGroups(videos, seasonsOf(meta)).map((g) => [g.id, g.videos.length])).toEqual([[1, 2], [2, 2], [0, 1]]);
    expect(shelfGroups(videos, seasonsOf(meta), view)).toBe(view.groups);
    expect([shelfGroupOf(videos[1], view), shelfGroupOf(videos[1])]).toEqual([2, 1]);
    expect([orderLabel({ name: "DVD Order", kind: "dvd" }), orderLabel({ name: "Collector's Set", kind: "dvd" }), orderLabel({ name: "", kind: "absolute" })])
      .toEqual(["DVD Order", "Collector's Set · DVD", "Absolute"]);
    expect(readChosen({ tt1: { order: "aa", at: 1 }, tt2: { order: 3 }, tt3: "x" })).toEqual({ tt1: { order: "aa", at: 1 } });
    expect(readChosen(null)).toEqual({});
    const chosen = withChoice(withChoice(withChoice({}, "tt1", "aa", 1, 2), "tt2", "bb", 2, 2), "tt3", "cc", 3, 2);
    expect(Object.keys(chosen).sort()).toEqual(["tt2", "tt3"]);
    expect(withChoice(chosen, "tt2", null, 4, 2)).toEqual({ tt3: { order: "cc", at: 3 } });
  });
});
