import { describe, expect, test } from "bun:test";
import "./storageStub";
import { extractTitlePrefix, findWrongTitles, wantedTitleOf, type WantedTitle } from "../src/lib/playback/titleMatch";
import { NEUTRAL, scoreSources, WEIGHTS, type MatchContext } from "../src/lib/playback/bestMatch";
import { autoPickOrder } from "../src/lib/playback/sources";
import type { RankedStream, StreamQuality } from "../src/lib/types";

const stream = (
  filename: string,
  opts: { title?: string; description?: string; q?: Partial<StreamQuality>; addon?: string; otherEpisode?: boolean } = {},
): RankedStream => ({
  stream: {
    url: `https://media.example.com/${encodeURIComponent(filename)}`,
    title: opts.title, description: opts.description ?? filename,
    behaviorHints: filename ? { filename } : undefined,
  },
  addon: opts.addon ?? "Open Addon",
  quality: { resolution: 1080, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages: [], tags: [], ...opts.q },
  label: filename || opts.title || "stream",
  otherEpisode: opts.otherEpisode,
});

const seriesCtx = (wantedTitle: WantedTitle, extra: Partial<MatchContext> = {}): MatchContext => ({
  ...NEUTRAL,
  device: { screen: 1080, preferScreen: true, hdr: false, dolbyVision: false, hevc: true, av1: null },
  audioLanguage: "en", runtimeSec: 2600, wantedTitle, ...extra,
});

describe("extractTitlePrefix", () => {
  test.each([
    ["COBALT.S01E03 [1080p.WEB-DL.H265.EAC3-FT][ENG-Lektor PL].mkv", { isSeries: true }, "COBALT"],
    ["Silver.Harbor.S01E03.Glass.Bridge.1080p.WEB-DL.H.264-GROUP.mkv", { isSeries: true }, "Silver Harbor"],
    ["Silver Harbor (2010) - S01E03 - Glass Bridge (1080p AMZN WEB-DL x265).mkv", { isSeries: true }, "Silver Harbor"],
    ["Silver Harbor (2010) Season 1-7 S01-S07 (1080p AMZN WEB-DL x265)", { isSeries: true }, "Silver Harbor"],
    ["Silver Harbor: 1 Temporada (2010) : Dublado 720p", { isSeries: true }, "Silver Harbor"],
    ["Season 1/Silver Harbor - S01E03 - Glass Bridge (1080p).mkv", { isSeries: true }, "Silver Harbor"],
    ["[SubsGroup] Silver Harbor - 03 (1080p) [ABCDEF12].mkv", { isSeries: true }, "Silver Harbor"],
    ["📄 Silver.Harbor.US.S01E03.1080p.mkv", { isSeries: true }, "Silver Harbor"],
    ["S01E03.1080p.WEB-DL.mkv", { isSeries: true }, null],
    ["Velvet.Web.2024.1080p.WEB-DL.mkv", { wantedWords: new Set(["velvet", "web"]) }, "Velvet Web"],
    ["Harbor.Runner.2049.2017.2160p.BluRay.mkv", { wantedWords: new Set(["harbor", "runner", "2049"]) }, "Harbor Runner 2049"],
    ["1927.2029.1080p.BluRay.x264.mkv", { wantedWords: new Set(["1927"]) }, "1927"],
  ] as [string, Parameters<typeof extractTitlePrefix>[1], string | null][])("extracts %p", (input, opts, expected) => {
    expect(extractTitlePrefix(input, opts)).toBe(expected);
  });
});

describe("findWrongTitles and Best Match integration", () => {
  test("demotes misindexed shows and spinoffs in Best Match and autoPickOrder", () => {
    const wanted: WantedTitle = { names: ["Silver Harbor"], originalLanguage: "en", isSeries: true };
    const misindexed = stream("COBALT.S01E03 [1080p.WEB-DL.H265.EAC3-FT][ENG-Lektor PL].mkv", { addon: "Addon A", q: { codec: "HEVC", languages: ["en", "pl"], sizeBytes: 1.1e9 } });
    const spinoff4k = stream("Silver.Harbor.Dark.Tide.S01E03.2160p.MAX.WEB-DL.DV.HDR.H.265-GRP.mkv", { addon: "Addon A", q: { resolution: 2160, hdr: true, dolbyVision: true, codec: "HEVC", sizeBytes: 8.4e9 } });
    const spinoff1080 = stream("Silver.Harbor.The.Keepers.S01E03.1080p.WEB-DL.H.264-GRP.mkv", { addon: "Addon A", q: { codec: "H.264", sizeBytes: 3.0e9 } });
    const realUntagged = stream("Silver.Harbor.S01E03.Glass.Bridge.1080p.WEB-DL.H.264-GRP.mkv", { addon: "Addon B", q: { codec: "H.264", sizeBytes: 1.7e9 } });
    const realPack = stream("Silver Harbor (2010) - S01E03 - Glass Bridge (1080p AMZN WEB-DL x265).mkv", { addon: "Addon B", q: { codec: "HEVC", sizeBytes: 1.5e9 } });

    const list = [misindexed, spinoff4k, spinoff1080, realUntagged, realPack];
    const wrong = findWrongTitles(list, wanted);
    expect([wrong.get(misindexed), wrong.get(spinoff4k), wrong.get(spinoff1080)]).toEqual(["COBALT", "Silver Harbor Dark Tide", "Silver Harbor The Keepers"]);
    expect([wrong.has(realUntagged), wrong.has(realPack)]).toEqual([false, false]);

    const c = seriesCtx(wanted);
    const s = scoreSources(list, c).get(misindexed)!;
    expect(s.factors.find((f) => f.factor === "wrongTitle")?.points).toBe(WEIGHTS.wrongTitle);
    expect(s.reasons.some((r) => r.reason === 'The file says "COBALT"')).toBe(true);
    expect(autoPickOrder(list, undefined, "tt0000001", c)).toEqual([realPack, realUntagged]);
  });

  test("accepts acronyms, punctuation, episode prefixes, bilingual rows, localized originalTitle, and untitled links", () => {
    const wanted: WantedTitle = { names: ["Paper & Ink", "A.R.C.H."], episodeTitle: "Glass Bridge", originalLanguage: "en", isSeries: true };
    expect(findWrongTitles([
      stream("Paper.and.Ink.S01E03.1080p.mkv"), stream("PI.S01E03.1080p.mkv"), stream("ARCH.S01E03.1080p.mkv"),
      stream("Paper.and.Ink.Glass.Bridge.S01E03.1080p.mkv"),
      stream("Серебряная.гавань.S01E03.1080p.mkv", { description: "Серебряная гавань / Paper & Ink [S01] 1080p" }),
      stream("S01E03.1080p.WEB-DL.mkv"), stream("", { title: "1080p Direct" }),
    ], wanted).size).toBe(0);

    const loc = wantedTitleOf({
      name: "Port d'Argent", type: "series",
      details: { originalLanguage: "en", originalTitle: "Silver Harbor" },
      videos: [{ id: "tt0000001:1:3", title: "Glass Bridge", season: 1, episode: 3 }],
    }, "tt0000001:1:3")!;
    const realEn = stream("Silver.Harbor.S01E03.1080p.mkv"), realRu = stream("Серебряная.гавань.S01E03.1080p.mkv"), bogus = stream("COBALT.S01E03.1080p.mkv");
    const wrong = findWrongTitles([realEn, realRu, bogus], loc);
    expect([wrong.has(realEn), wrong.has(realRu), wrong.get(bogus)]).toEqual([false, false, "COBALT"]);
  });

  test("safety gates, numbered movie sequels, and colon-subtitled titles", () => {
    expect(findWrongTitles(
      [stream("[SubsGroup] Romaji Show - 03 (1080p).mkv"), stream("[OtherGroup] Romaji Show - 03 (1080p).mkv")],
      { names: ["Unmapped Local Title"], originalLanguage: "ja", isSeries: true },
    ).size).toBe(0);

    const romaji = [1, 2, 3, 4].map((i) => stream(`[Group${i}] Sora no Akari - 03 (1080p).mkv`));
    const bogus = stream("COBALT.S01E03.1080p.mkv");
    const animeWrong = findWrongTitles([stream("Skyward.Lantern.S01E03.1080p.mkv"), stream("Skyward.Lantern.S01E03.720p.mkv"), ...romaji, bogus], { names: ["Skyward Lantern"], originalLanguage: "ja", isSeries: true });
    for (const r of romaji) expect(animeWrong.has(r)).toBe(false);
    expect(animeWrong.get(bogus)).toBe("COBALT");

    const first = stream("Glass.Coast.2025.1080p.BluRay.mkv"), sequel = stream("Glass.Coast.2.2028.1080p.BluRay.mkv");
    expect(findWrongTitles([first, sequel], { names: ["Glass Coast"], originalLanguage: "en", isSeries: false }).get(sequel)).toBe("Glass Coast 2");
    expect(findWrongTitles([first, sequel], { names: ["Glass Coast 2"], originalLanguage: "en", isSeries: false }).get(first)).toBe("Glass Coast");

    const full = stream("Starlight.Beyond.the.Rim.S01E01.1080p.mkv"), prefix = stream("Starlight.S01E01.1080p.mkv"), sub = stream("Beyond.the.Rim.S01E01.1080p.mkv"), unrelated = stream("COBALT.S01E01.1080p.mkv");
    const colonWrong = findWrongTitles([full, prefix, sub, unrelated], { names: ["Starlight: Beyond the Rim"], originalLanguage: "en", isSeries: true });
    expect([colonWrong.has(full), colonWrong.has(prefix), colonWrong.has(sub), colonWrong.get(unrelated)]).toEqual([false, false, false, "COBALT"]);
  });
});
