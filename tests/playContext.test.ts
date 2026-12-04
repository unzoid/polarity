import { describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import { playContextStore } from "../src/lib/anime/playContext";

describe("playContext", () => {
  test("persists IMDb, Kitsu, MAL, AniList, and episode counts across restarts (#83, #84)", () => {
    const disk = memoryStorage();
    const s = playContextStore(disk);
    s.remember("tt0000102", { mal: 21, kitsu: 12 }, [["tt0000102:2:5", 66]]);
    s.remember("tt0000104", { mal: 51, kitsu: 61, anilist: 71, count: 2 }, [["tt0000104:1:1", 1], ["tt0000104:1:2", 2]]);
    s.remember("tt0000104", { kitsu: 62, anilist: 72 }, [["tt0000104:2:1", 1]]);
    s.remember("tt0000105", { mal: 1 }, [["tt0000105:1:1", 1]]);
    s.remember("tt0000107", { kitsu: 3 }, [["tt0000107:1:1", 1]]);
    s.remember("kitsu:7442", { mal: 16498, kitsu: 7442 }, [["kitsu:7442:1", 1], ["kitsu:7442:2", 2]]);
    s.remember("tt1", { kitsu: 5 }, []);

    const again = playContextStore(disk);
    expect(again.episode("tt0000102:2:5")).toEqual({ mal: 21, kitsu: 12, episode: 66 });
    expect(again.altIds("tt0000102:2:5")).toEqual(["kitsu:12:66"]);
    expect([again.episode("tt0000102:2:6"), again.altIds("tt0000102:2:6")]).toEqual([undefined, undefined]);
    expect(again.listEpisode("tt0000104:1:2")).toEqual({ anilist: 71, mal: 51, episode: 2, total: 2 });
    expect(again.listEpisode("tt0000104:2:1")).toEqual({ anilist: 72, episode: 1, total: null });
    expect(again.episode("tt0000104:1:2")).toEqual({ mal: 51, kitsu: 61, episode: 2 });
    expect(again.listEpisode("tt0000105:1:1")).toEqual({ mal: 1, episode: 1, total: null });
    expect([again.listEpisode("tt0000107:1:1"), again.listEpisode("tt0000104:3:1")]).toEqual([undefined, undefined]);
    expect(again.episode("kitsu:7442:2")).toEqual({ mal: 16498, kitsu: 7442, episode: 2 });
    expect(again.episode("kitsu:7442:30")).toEqual({ mal: 16498, kitsu: 7442, episode: 30 });
    expect(again.altIds("kitsu:7442:2")).toBeUndefined();
    expect(again.altIds("tt1")).toEqual(["kitsu:5"]);
  });

  test("#225 & #422: per-entry Kitsu numbering, season names, collision dropping, and legacy records", () => {
    const disk = memoryStorage();
    const s = playContextStore(disk);
    s.remember("tt0000103", { mal: 31, kitsu: 41, count: 3 }, [["tt0000103:1:1", 1, 1], ["tt0000103:1:2", 2, 2], ["tt0000103:1:3", 3, 3]]);
    s.remember("tt0000103", { mal: 32, kitsu: 42, count: 3 }, [["tt0000103:1:4", 1, 4], ["tt0000103:1:5", 2, 5], ["tt0000103:1:6", 3, 6]]);
    s.remember("tt0000108", { kitsu: 81, anilist: 91, names: ["Made Up Show"] }, [["tt0000108:1:6", 6, 6]]);
    s.remember("tt0000108", { kitsu: 82, anilist: 92, names: ["Made Up Show: The Second Arc", "Made Up Show 2nd Season"] }, [["tt0000108:2:6", 6, 176]]);
    const again = playContextStore(disk);
    expect(again.altIds("tt0000103:1:2")).toEqual(["kitsu:41:2"]);
    expect(again.altIds("tt0000103:1:5")).toEqual(["kitsu:42:2"]);
    expect(again.episode("tt0000103:1:2")).toEqual({ mal: 31, kitsu: 41, episode: 2 });
    expect(again.absolute("tt0000103:1:5")).toBe(5);
    again.remember("tt0000103", { mal: 32, kitsu: 42, count: 3 }, [["tt0000103:1:4", 1, 4]]);
    expect([again.altIds("tt0000103:1:5"), again.altIds("tt0000103:1:1")]).toEqual([undefined, ["kitsu:41:1"]]);
    expect(again.seasonNames("tt0000108:1:6")).toBeUndefined();
    expect(again.seasonNames("tt0000108:2:6")).toEqual(["Made Up Show: The Second Arc", "Made Up Show 2nd Season"]);
    again.remember("tt0000108", { kitsu: 82, anilist: 92 }, [["tt0000108:2:6", 6, 176]]);
    expect(again.seasonNames("tt0000108:2:6")).toBeUndefined();

    const s2 = playContextStore(memoryStorage());
    s2.remember("tt0000104", { kitsu: 51, count: 12 }, [["tt0000104:2:1", 13], ["tt0000104:1:5", 5], ["tt0000104:1:6", 5], ["tt0000104:1:7", 7], ["tt0000104:1:7", 8], ["tt0000104:1:9", 9]]);
    expect(["tt0000104:2:1", "tt0000104:1:5", "tt0000104:1:6", "tt0000104:1:7"].map((v) => s2.altIds(v))).toEqual([undefined, undefined, undefined, undefined]);
    expect(s2.altIds("tt0000104:1:9")).toEqual(["kitsu:51:9"]);

    const legacy = memoryStorage([["polar.animePlayContext.v1", JSON.stringify({ tt0000105: { mal: 61, kitsu: 71, eps: { "tt0000105:2:5": 17 }, filler: [17], at: 1 } })]]);
    const ls = playContextStore(legacy);
    expect(ls.altIds("tt0000105:2:5")).toBeUndefined();
    expect(ls.episode("tt0000105:2:5")).toEqual({ mal: 61, kitsu: undefined, episode: 17 });
    expect(ls.isFiller("tt0000105:2:5")).toBe(true);
    ls.remember("tt0000105", { mal: 62, kitsu: 72, count: 12 }, [["tt0000105:2:5", 5]]);
    expect(ls.altIds("tt0000105:2:5")).toEqual(["kitsu:72:5"]);
    expect(ls.isFiller("tt0000105:2:5")).toBe(false);
  });

  test("filler flags, LRU eviction at 300 entries, and damaged storage fallback", () => {
    const disk = memoryStorage();
    const s = playContextStore(disk);
    s.filler("tt9", ["tt9:1:2", "tt9:1:3", "tt9:1:4"], ["tt9:1:3", "tt9:1:2", "tt9:1:3"]);
    s.remember("tt9", { mal: 1 }, [["tt9:1:2", 2], ["tt9:1:3", 3], ["tt9:1:4", 4]]);
    s.filler("tt9", ["tt9:2:1"], ["tt9:2:1"]);
    const again = playContextStore(disk);
    expect([again.isFiller("tt9:1:2"), again.isFiller("tt9:2:1"), again.isFiller("tt9:1:4"), again.isFiller("tt8:1:2")]).toEqual([true, true, false, false]);
    again.filler("tt9", ["tt9:1:2", "tt9:1:3", "tt9:1:4"], []);
    expect([again.isFiller("tt9:1:2"), again.isFiller("tt9:2:1")]).toEqual([false, true]);

    const cap = memoryStorage();
    let t = 0;
    const cs = playContextStore(cap, () => ++t);
    for (let i = 0; i < 310; i++) cs.remember(`kitsu:${i}`, { mal: i }, []);
    const saved = JSON.parse(cap.m.values().next().value!) as Record<string, unknown>;
    expect(Object.keys(saved).length).toBe(300);
    expect(saved["kitsu:0"]).toBeUndefined();
    expect(saved["kitsu:309"]).toBeDefined();

    const bad = memoryStorage([["polar.animePlayContext.v1", "{not json"]]);
    expect(playContextStore(bad).episode("tt1:1:1")).toBeUndefined();
    expect(playContextStore(undefined).isFiller("tt1:1:1")).toBe(false);
  });
});
