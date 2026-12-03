import { describe, expect, test } from "bun:test";
import "./storageStub";
import { extractTitlePrefix, findWrongTitles, wantedTitleOf, type WantedTitle } from "../src/lib/playback/titleMatch";
import { NEUTRAL, scoreSources, WEIGHTS, type MatchContext } from "../src/lib/playback/bestMatch";
import { autoPickOrder } from "../src/lib/playback/sources";
import type { RankedStream, StreamQuality } from "../src/lib/types";

// All titles and release names in these tests are invented.

function stream(
  filename: string,
  opts: { title?: string; description?: string; q?: Partial<StreamQuality>; addon?: string; otherEpisode?: boolean } = {},
): RankedStream {
  return {
    stream: {
      url: `https://media.example.com/${encodeURIComponent(filename)}`,
      title: opts.title,
      description: opts.description ?? filename,
      behaviorHints: filename ? { filename } : undefined,
    },
    addon: opts.addon ?? "Open Addon",
    quality: {
      resolution: 1080,
      hdr: false,
      dolbyVision: false,
      lowQualitySource: false,
      direct: true,
      languages: [],
      tags: [],
      ...opts.q,
    },
    label: filename || opts.title || "stream",
    otherEpisode: opts.otherEpisode,
  };
}

const seriesCtx = (wantedTitle: WantedTitle, extra: Partial<MatchContext> = {}): MatchContext => ({
  ...NEUTRAL,
  device: { screen: 1080, preferScreen: true, hdr: false, dolbyVision: false, hevc: true, av1: null },
  audioLanguage: "en",
  runtimeSec: 2600,
  wantedTitle,
  ...extra,
});

describe("extractTitlePrefix", () => {
  test("extracts titles cleanly across series, movie, pack, and anime formats", () => {
    expect(extractTitlePrefix("COBALT.S01E03 [1080p.WEB-DL.H265.EAC3-FT][ENG-Lektor PL].mkv", { isSeries: true })).toBe("COBALT");
    expect(extractTitlePrefix("Silver.Harbor.S01E03.Glass.Bridge.1080p.WEB-DL.H.264-GROUP.mkv", { isSeries: true })).toBe("Silver Harbor");
    expect(extractTitlePrefix("Silver Harbor (2010) - S01E03 - Glass Bridge (1080p AMZN WEB-DL x265).mkv", { isSeries: true })).toBe("Silver Harbor");
    expect(extractTitlePrefix("Silver Harbor (2010) Season 1-7 S01-S07 (1080p AMZN WEB-DL x265)", { isSeries: true })).toBe("Silver Harbor");
    expect(extractTitlePrefix("Silver Harbor: 1 Temporada (2010) : Dublado 720p", { isSeries: true })).toBe("Silver Harbor");
    expect(extractTitlePrefix("Season 1/Silver Harbor - S01E03 - Glass Bridge (1080p).mkv", { isSeries: true })).toBe("Silver Harbor");
    expect(extractTitlePrefix("[SubsGroup] Silver Harbor - 03 (1080p) [ABCDEF12].mkv", { isSeries: true })).toBe("Silver Harbor");
    expect(extractTitlePrefix("📄 Silver.Harbor.US.S01E03.1080p.mkv", { isSeries: true })).toBe("Silver Harbor");
    expect(extractTitlePrefix("S01E03.1080p.WEB-DL.mkv", { isSeries: true })).toBeNull();
  });

  test("does not cut inside wanted titles that contain years or technical words", () => {
    expect(extractTitlePrefix("Velvet.Web.2024.1080p.WEB-DL.mkv", { wantedWords: new Set(["velvet", "web"]) })).toBe("Velvet Web");
    expect(extractTitlePrefix("Harbor.Runner.2049.2017.2160p.BluRay.mkv", { wantedWords: new Set(["harbor", "runner", "2049"]) })).toBe(
      "Harbor Runner 2049",
    );
    expect(extractTitlePrefix("1927.2029.1080p.BluRay.x264.mkv", { wantedWords: new Set(["1927"]) })).toBe("1927");
  });
});

describe("findWrongTitles and Best Match integration", () => {
  test("demotes a misindexed show and spinoffs even when they have higher raw Best Match points", () => {
    const wanted: WantedTitle = { names: ["Silver Harbor"], originalLanguage: "en", isSeries: true };
    const misindexed = stream("COBALT.S01E03 [1080p.WEB-DL.H265.EAC3-FT][ENG-Lektor PL].mkv", {
      addon: "Addon A",
      q: { resolution: 1080, codec: "HEVC", languages: ["en", "pl"], sizeBytes: 1.1e9 },
    });
    const spinoff4k = stream("Silver.Harbor.Dark.Tide.S01E03.2160p.MAX.WEB-DL.DV.HDR.H.265-GRP.mkv", {
      addon: "Addon A",
      q: { resolution: 2160, hdr: true, dolbyVision: true, codec: "HEVC", sizeBytes: 8.4e9 },
    });
    const spinoff1080 = stream("Silver.Harbor.The.Keepers.S01E03.1080p.WEB-DL.H.264-GRP.mkv", {
      addon: "Addon A",
      q: { resolution: 1080, codec: "H.264", sizeBytes: 3.0e9 },
    });
    const realUntagged = stream("Silver.Harbor.S01E03.Glass.Bridge.1080p.WEB-DL.H.264-GRP.mkv", {
      addon: "Addon B",
      q: { resolution: 1080, codec: "H.264", languages: [], sizeBytes: 1.7e9 },
    });
    const realPack = stream("Silver Harbor (2010) - S01E03 - Glass Bridge (1080p AMZN WEB-DL x265).mkv", {
      addon: "Addon B",
      q: { resolution: 1080, codec: "HEVC", languages: [], sizeBytes: 1.5e9 },
    });

    const list = [misindexed, spinoff4k, spinoff1080, realUntagged, realPack];
    const wrong = findWrongTitles(list, wanted);
    expect(wrong.get(misindexed)).toBe("COBALT");
    expect(wrong.get(spinoff4k)).toBe("Silver Harbor Dark Tide");
    expect(wrong.get(spinoff1080)).toBe("Silver Harbor The Keepers");
    expect(wrong.has(realUntagged)).toBe(false);
    expect(wrong.has(realPack)).toBe(false);

    // Best Match penalizes every wrong-title file by WEIGHTS.wrongTitle (-200).
    const c = seriesCtx(wanted);
    const scores = scoreSources(list, c);
    expect(scores.get(misindexed)!.factors.find((f) => f.factor === "wrongTitle")?.points).toBe(WEIGHTS.wrongTitle);
    expect(scores.get(misindexed)!.reasons.some((r) => r.reason === 'The file says "COBALT"')).toBe(true);

    // Auto-pick excludes misindexed shows and spinoffs entirely and picks a real Silver Harbor stream.
    const picked = autoPickOrder(list, undefined, "tt0000001", c);
    expect(picked).toEqual([realPack, realUntagged]);
  });

  test("accepts acronyms, punctuation differences, episode-title prefixes, bilingual rows, and untitled links", () => {
    const wanted: WantedTitle = {
      names: ["Paper & Ink", "A.R.C.H."],
      episodeTitle: "Glass Bridge",
      originalLanguage: "en",
      isSeries: true,
    };
    const streams = [
      stream("Paper.and.Ink.S01E03.1080p.mkv"),
      stream("PI.S01E03.1080p.mkv"),
      stream("ARCH.S01E03.1080p.mkv"),
      stream("Paper.and.Ink.Glass.Bridge.S01E03.1080p.mkv"),
      stream("Серебряная.гавань.S01E03.1080p.mkv", {
        description: "Серебряная гавань / Paper & Ink [S01] 1080p",
      }),
      stream("S01E03.1080p.WEB-DL.mkv"),
      stream("", { title: "1080p Direct" }),
    ];
    expect(findWrongTitles(streams, wanted).size).toBe(0);
  });

  test("uses originalTitle for localized metadata and keeps non-Latin localized filenames neutral", () => {
    const wanted = wantedTitleOf(
      {
        name: "Port d'Argent",
        type: "series",
        details: { originalLanguage: "en", originalTitle: "Silver Harbor" },
        videos: [{ id: "tt0000001:1:3", title: "Glass Bridge", season: 1, episode: 3 }],
      },
      "tt0000001:1:3",
    )!;
    const realEn = stream("Silver.Harbor.S01E03.1080p.mkv");
    const realRu = stream("Серебряная.гавань.S01E03.1080p.mkv");
    const bogus = stream("COBALT.S01E03.1080p.mkv");
    const wrong = findWrongTitles([realEn, realRu, bogus], wanted);
    expect(wrong.has(realEn)).toBe(false);
    expect(wrong.has(realRu)).toBe(false);
    expect(wrong.get(bogus)).toBe("COBALT");
  });

  test("consensus safety gate: flags nothing if no stream matches the metadata title", () => {
    const wanted: WantedTitle = { names: ["Unmapped Local Title"], originalLanguage: "ja", isSeries: true };
    const streams = [
      stream("[SubsGroup] Romaji Show - 03 (1080p).mkv"),
      stream("[OtherGroup] Romaji Show - 03 (1080p).mkv"),
    ];
    expect(findWrongTitles(streams, wanted).size).toBe(0);
  });

  test("non-English cluster safety gate keeps romaji anime fansubs while still catching a 1-off wrong show", () => {
    const wanted: WantedTitle = { names: ["Skyward Lantern"], originalLanguage: "ja", isSeries: true };
    const en1 = stream("Skyward.Lantern.S01E03.1080p.mkv");
    const en2 = stream("Skyward.Lantern.S01E03.720p.mkv");
    const romaji = [1, 2, 3, 4].map((i) => stream(`[Group${i}] Sora no Akari - 03 (1080p).mkv`));
    const bogus = stream("COBALT.S01E03.1080p.mkv");

    const wrong = findWrongTitles([en1, en2, ...romaji, bogus], wanted);
    for (const r of romaji) expect(wrong.has(r)).toBe(false);
    expect(wrong.get(bogus)).toBe("COBALT");
  });

  test("distinguishes numbered movie sequels in both directions", () => {
    const first = stream("Glass.Coast.2025.1080p.BluRay.mkv");
    const sequel = stream("Glass.Coast.2.2028.1080p.BluRay.mkv");

    expect(findWrongTitles([first, sequel], { names: ["Glass Coast"], originalLanguage: "en", isSeries: false }).get(sequel)).toBe(
      "Glass Coast 2",
    );
    expect(findWrongTitles([first, sequel], { names: ["Glass Coast 2"], originalLanguage: "en", isSeries: false }).get(first)).toBe(
      "Glass Coast",
    );
  });

  test("colon-subtitled titles accept main prefix or distinctive subtitle", () => {
    const wanted: WantedTitle = { names: ["Starlight: Beyond the Rim"], originalLanguage: "en", isSeries: true };
    const full = stream("Starlight.Beyond.the.Rim.S01E01.1080p.mkv");
    const prefix = stream("Starlight.S01E01.1080p.mkv");
    const sub = stream("Beyond.the.Rim.S01E01.1080p.mkv");
    const unrelated = stream("COBALT.S01E01.1080p.mkv");

    const wrong = findWrongTitles([full, prefix, sub, unrelated], wanted);
    expect(wrong.has(full)).toBe(false);
    expect(wrong.has(prefix)).toBe(false);
    expect(wrong.has(sub)).toBe(false);
    expect(wrong.get(unrelated)).toBe("COBALT");
  });
});
