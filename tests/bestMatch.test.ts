import { expect, test } from "bun:test";
import "./storageStub";
import {
  explainDifference, FACTOR_LABELS, NEUTRAL, NEW_EPISODE_DAYS, scoreOne, scoreSources, WEIGHTS,
  type Device, type Factor, type MatchContext, type SourceRecord,
} from "../src/lib/playback/bestMatch";
import { deviceCaps } from "../src/lib/playback/device";
import { autoPickOrder } from "../src/lib/playback/sources";
import { connectionMbps, recordFail, recordPlayedThrough, recordStart, recordThroughput, recordTry, resetSourceHistory, sourceRecord } from "../src/lib/playback/sourceHistory";
import type { RankedStream, StreamQuality } from "../src/lib/types";

const GB = 1e9, TWO_HOURS = 7200;
const source = (title: string, q: Partial<StreamQuality> = {}, addon = "Open Films"): RankedStream => ({
  stream: { url: `https://media.example.com/${encodeURIComponent(title)}.mkv`, title }, addon, label: title,
  quality: { resolution: 1080, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages: [], tags: [], ...q },
});
const device = (d: Partial<Device> = {}): Device => ({ screen: 1080, preferScreen: true, hdr: false, dolbyVision: null, hevc: null, av1: null, ...d });
const ctx = (c: Partial<MatchContext> = {}): MatchContext => ({ ...NEUTRAL, device: device(), runtimeSec: TWO_HOURS, now: 1e12, ...c });
const reasons = (r: RankedStream, c: MatchContext, list = [r]) => Object.fromEntries(scoreSources(list, c).get(r)!.reasons.map((x) => [x.reason, x.points]));
const top = (list: RankedStream[], c: MatchContext) => {
  const scores = scoreSources(list, c);
  return [...list].sort((a, b) => scores.get(b)!.score - scores.get(a)!.score)[0].label;
};

test("resolution, size neutrality, bitrate floors and connection headroom", () => {
  const uhd = source("Quiet.Orchard.2030.2160p.WEB-DL-NOTREAL", { resolution: 2160 });
  expect(reasons(uhd, ctx())).toEqual({ "4K on a 1080p screen": 40, "Bigger than this screen shows": WEIGHTS.overScreen, "Direct link": 10 });
  expect(reasons(uhd, ctx({ device: device({ screen: 2160 }) }))).toEqual({ "4K on a 4K screen": 40, "Direct link": 10 });
  expect(reasons(uhd, ctx({ device: device({ preferScreen: false }) }))).toEqual({ "4K": 40, "Direct link": 10 });
  expect(reasons(source("Quiet.Orchard.2030.WEB-NOTREAL", { resolution: undefined, direct: false }), ctx())).toEqual({ "Unknown resolution": 15 });

  const remux = source("Long.Voyage.2029.2160p.UHD.BluRay.Remux-MADEUP", { resolution: 2160, sizeBytes: 62 * GB });
  const web = source("Long.Voyage.2029.2160p.WEB-DL-MADEUP", { resolution: 2160, sizeBytes: 18 * GB });
  const c3h = ctx({ runtimeSec: 3 * 3600, device: device({ screen: 2160 }) });
  expect(Object.values(reasons(remux, c3h, [remux, web])).every((p) => p > 0)).toBe(true);
  expect(scoreSources([remux, web], c3h).get(remux)!.score).toBe(scoreSources([remux, web], c3h).get(web)!.score);
  expect(JSON.stringify(WEIGHTS)).not.toContain("40 GB");

  const files = [
    source("Paper.Moon.Bay.2031.1080p.WEBRip-SQUEEZE", { sizeBytes: 1.2 * GB }),
    source("Paper.Moon.Bay.2031.1080p.WEB-DL-PLAIN", { sizeBytes: 4 * GB }),
    source("Paper.Moon.Bay.2031.1080p.WEB-DL-OTHER", { sizeBytes: 5 * GB }),
    source("Paper.Moon.Bay.2031.1080p.BluRay-RICH", { sizeBytes: 12 * GB }),
  ];
  expect(reasons(files[0], ctx(), files)["1.3 Mbps is low for 1080p"]).toBe(WEIGHTS.bitrateLow);
  expect(reasons(files[3], ctx(), files)["13 Mbps, more detail than the other 1080p files' 5 Mbps"]).toBe(WEIGHTS.bitrateAboveOthers);
  const thin = source("Paper.Moon.Bay.2031.1080p.WEB-THIN", { sizeBytes: 2.4 * GB });
  const many = [...files.slice(1), thin, source("Paper.Moon.Bay.2031.1080p.WEB-DL-MORE", { sizeBytes: 6 * GB })];
  expect(reasons(thin, ctx(), many)["2.7 Mbps, under half the other 1080p files' 5.6 Mbps"]).toBe(WEIGHTS.bitrateBelowOthers);
  expect(Object.keys(reasons(files[0], ctx({ runtimeSec: null }), files))).toEqual(["1080p on a 1080p screen", "Direct link"]);

  const rich = source("Glass.Coast.2028.1080p.BluRay-RICH", { sizeBytes: 12 * GB });
  expect(reasons(rich, ctx({ connectionMbps: 10 }))["13 Mbps is more than this connection carries (10 Mbps)"]).toBe(WEIGHTS.connectionTooSlow);
  expect(reasons(rich, ctx({ connectionMbps: 20 }))["13 Mbps is close to this connection's 20 Mbps"]).toBe(WEIGHTS.connectionTight);
  expect(Object.keys(reasons(rich, ctx({ connectionMbps: 100 })))).toEqual(["1080p on a 1080p screen", "Direct link"]);

  const av1 = source("Quiet.Orchard.2030.2160p.WEB-DL.AV1-NOTREAL", { resolution: 2160, codec: "AV1", sizeBytes: 5.4 * GB });
  const h264 = source("Quiet.Orchard.2030.2160p.WEB-DL.H264-NOTREAL", { resolution: 2160, codec: "H.264", sizeBytes: 5.4 * GB });
  const cAv1 = ctx({ device: device({ screen: 2160, av1: true }) });
  expect(reasons(av1, cAv1)["6 Mbps is low for 4K"]).toBeUndefined();
  expect(reasons(h264, cAv1)["6 Mbps is low for 4K"]).toBe(WEIGHTS.bitrateLow);
  expect(top([h264, av1], cAv1)).toBe(av1.label);

  const vbrRemux = source("Long.Voyage.2029.2160p.BluRay.Remux-MADEUP", { resolution: 2160, tags: ["Remux"], sizeBytes: 40.5 * GB });
  expect(reasons(vbrRemux, ctx({ device: device({ screen: 2160 }), connectionMbps: 60 }))["45 Mbps (peaks ~68 Mbps) is more than this connection carries (60 Mbps)"]).toBe(WEIGHTS.connectionTooSlow);
});

test("HDR, Dolby Vision, HDR10+, hardware decode, viewing distance and preferences", () => {
  const hdr = source("Ember.Field.2032.2160p.WEB-DL.HDR-NOTREAL", { resolution: 2160, hdr: true });
  expect(reasons(hdr, ctx({ device: device({ screen: 2160, hdr: true }) }))["HDR on an HDR screen"]).toBe(WEIGHTS.hdr);
  expect(Object.keys(reasons(hdr, ctx({ device: device({ screen: 2160, hdr: false }) }))).some((k) => k.includes("HDR"))).toBe(false);
  const dvOnly = source("Ember.Field.2032.2160p.WEB-DL.DV-NOTREAL", { resolution: 2160, dolbyVision: true });
  expect(reasons(dvOnly, ctx({ device: device({ dolbyVision: false }) }))["Dolby Vision only, which this device can't show"]).toBe(WEIGHTS.dolbyVisionUnsupported);
  expect(reasons(dvOnly, ctx({ device: device({ hdr: true, dolbyVision: true }) }))["Dolby Vision on an HDR screen"]).toBe(WEIGHTS.dolbyVision);
  const both = source("Ember.Field.2032.2160p.WEB-DL.DV.HDR-NOTREAL", { resolution: 2160, dolbyVision: true, hdr: true });
  expect(Object.values(reasons(both, ctx({ device: device({ dolbyVision: false }) }))).every((p) => p > 0 || p === WEIGHTS.overScreen)).toBe(true);

  const hevc = source("Salt.Line.2030.1080p.WEB-DL.HEVC-NOTREAL", { codec: "HEVC" });
  const av1 = source("Salt.Line.2030.2160p.WEB-DL.AV1-NOTREAL", { codec: "AV1", resolution: 2160 });
  expect(reasons(hevc, ctx({ device: device({ hevc: true }) }))["HEVC, decoded by this device's hardware"]).toBe(WEIGHTS.efficientCodec);
  expect(reasons(hevc, ctx({ device: device({ hevc: false }) }))["HEVC without hardware decoding here"]).toBe(WEIGHTS.softwareDecode);
  expect(reasons(av1, ctx({ device: device({ av1: false }) }))["AV1 without hardware decoding here"]).toBe(WEIGHTS.softwareDecode * 2);
  expect(Object.keys(reasons(hevc, ctx()))).toEqual(["1080p on a 1080p screen", "Direct link"]);

  const ita = source("Night.Ferry.2029.1080p.WEB-DL.ITA-MADEUP", { languages: ["it"] });
  const multi = source("Night.Ferry.2029.1080p.WEB-DL.MULTi-MADEUP", { languages: ["multi"] });
  expect(reasons(ita, ctx({ audioLanguage: "it" }))["Audio in Italian, your language"]).toBe(WEIGHTS.audioLanguage);
  expect(reasons(multi, ctx({ audioLanguage: "it" }))["Multi-audio, may have your language"]).toBe(WEIGHTS.audioMulti);
  const t = reasons(source("Night.Ferry.2029.1080p.BluRay.Remux.Atmos-MADEUP", { tags: ["Remux", "Atmos"] }), ctx({ preferredTags: ["remux", "atmos", "dv"] }));
  expect([t["Remux, which you prefer"], t["Atmos, which you prefer"], t["Dolby Vision, which you prefer"]]).toEqual([3, 3, undefined]);
  const groups = ["First Crew", "second-crew", "Third", "Fourth", "Fifth"];
  const g = (name: string) => scoreOne(source(`[${name}] Night Ferry - 01`, { source: name }), ctx({ preferredGroups: groups })).reasons.find((x) => x.reason.includes("group"))?.points;
  expect(["FIRST-CREW", "Second Crew", "Third", "Fourth", "Fifth", "Nobody"].map(g)).toEqual([12, 9, 6, 3, 3, undefined]);

  const dub = source("Paper.Moon.Road.2031.2160p.WEB-DL.RUS-MADEUP", { languages: ["ru"], resolution: 2160 });
  const eng = source("Paper.Moon.Road.2031.1080p.WEB-DL-MADEUP", { languages: ["en"] });
  const plain = source("Paper.Moon.Road.2031.1080p.BluRay-MADEUP");
  const cOwn = ctx({ audioLanguage: "", ownLanguage: { code: "en", from: "title" } });
  expect(reasons(dub, cOwn)["Audio in Russian, not English"]).toBe(WEIGHTS.audioOtherLanguage);
  expect(reasons(eng, cOwn)["Audio in English, the title's own"]).toBe(WEIGHTS.audioLanguage);
  expect(top([dub, eng, plain], cOwn)).toBe(eng.label);
  expect(top([dub, plain], cOwn)).toBe(plain.label);
  expect(reasons(eng, ctx({ ownLanguage: { code: "en", from: "device" } }))["Audio in English, this device's language"]).toBe(WEIGHTS.audioLanguage);
  expect(top([dub, eng], ctx({ audioLanguage: "ru", ownLanguage: { code: "en", from: "title" } }))).toBe(dub.label);

  const itaC = source("Low.Tide.2031.1080p.WEB-DL.ITA-MADEUP", { languages: ["it"], sizeBytes: 5 * GB });
  const remuxC = source("Low.Tide.2031.1080p.BluRay.Remux-MADEUP", { languages: ["en"], tags: ["Remux"], sizeBytes: 25 * GB });
  const neither = source("Low.Tide.2031.1080p.WEB-DL-MADEUP", { languages: ["en"], sizeBytes: 5 * GB });
  expect(top([neither, remuxC, itaC], ctx({ audioLanguage: "it", preferredTags: ["remux"] }))).toBe(itaC.label);
  expect(top([neither, itaC, remuxC], ctx({ preferredTags: ["remux"] }))).toBe(remuxC.label);

  const starved4k = source("Starved.2030.2160p.H264-NOTREAL", { resolution: 2160, codec: "H.264", sizeBytes: 7.65 * GB });
  const clean1080 = source("Clean.2030.1080p.BluRay.H264-NOTREAL", { resolution: 1080, codec: "H.264", sizeBytes: 12.6 * GB });
  expect(top([starved4k, clean1080], ctx({ device: device({ screen: 2160, form: "tv" }) }))).toBe(clean1080.label);
  const uhd = source("Harbor.2030.2160p.WEB-NOTREAL", { resolution: 2160 });
  const resPts = (form: Device["form"]) => scoreOne(uhd, ctx({ device: device({ screen: 2160, form }) })).factors.find((f) => f.factor === "resolution")!.points;
  expect(resPts("phone")).toBeLessThan(resPts("desktop"));
  const av1_1080 = source("Salt.2030.1080p.AV1-NOTREAL", { resolution: 1080, codec: "AV1" });
  expect(reasons(av1_1080, ctx({ device: device({ av1: false, form: "desktop" }) }))["AV1 without hardware decoding here"]).toBe(-2);
  expect(reasons(av1_1080, ctx({ device: device({ av1: false, form: "phone" }) }))["AV1 without hardware decoding here"]).toBe(WEIGHTS.softwareDecode);
  const hdr10 = source("Glow.2030.2160p.HDR-NOTREAL", { resolution: 2160, hdr: true });
  const hdr10p = source("Glow.2030.2160p.HDR10+-NOTREAL", { resolution: 2160, hdr: true, hdr10Plus: true });
  const dvHdr10p = source("Glow.2030.2160p.DV.HDR10+-NOTREAL", { resolution: 2160, dolbyVision: true, hdr: false, hdr10Plus: true });
  expect(top([hdr10, hdr10p], ctx({ device: device({ screen: 2160, hdr: true }) }))).toBe(hdr10p.label);
  expect(reasons(dvHdr10p, ctx({ device: device({ dolbyVision: false }) }))["Dolby Vision only, which this device can't show"]).toBeUndefined();
});

test("history scoring, wrong episodes, CAMs and #422 premature disc releases", () => {
  const rec = (r: Partial<SourceRecord>): SourceRecord => ({ tries: 0, starts: 0, fails: 0, through: 0, startMs: 0, ...r });
  const now = 1e12;
  const history = (kind: "addon" | "group", name: string) =>
    kind === "addon" && name === "Shaky" ? rec({ tries: 3, fails: 2, starts: 1, startMs: 15_000, lastFail: now - 12 * 3_600_000 })
    : kind === "group" && name === "STEADY" ? rec({ tries: 4, starts: 4, through: 3, startMs: 8_000 })
    : kind === "addon" && name === "Slow" ? rec({ tries: 2, starts: 2, startMs: 30_000 }) : undefined;
  const shaky = reasons(source("Far.Shore.2030.1080p.WEB-DL-NOTREAL", {}, "Shaky"), ctx({ history, now }));
  expect([shaky["Add-on failed 2 of 3 times here"], shaky["Failed here 12 h ago"]]).toEqual([-8, -7.5]);
  expect(Object.keys(shaky).some((k) => k.includes("to start"))).toBe(false);
  expect(reasons(source("Far.Shore.2030.1080p.WEB-DL-STEADY", { source: "STEADY" }), ctx({ history, now }))["Release group played through 3 of 4 times here"]).toBe(3);
  expect(Object.keys(reasons(source("Far.Shore.2030.1080p.WEB-DL-NOTREAL", {}, "Shaky"), ctx({ history, now: now + 12 * 3_600_000 }))).some((k) => k.startsWith("Failed here"))).toBe(false);
  expect(reasons(source("Far.Shore.2030.1080p.WEB-DL-NOTREAL", {}, "Slow"), ctx({ history }))["Add-on takes 15 s to start here"]).toBe(WEIGHTS.slowStart);

  const other = { ...source("Harbor.Lights.S01E06.2160p.WEB-DL.HDR-NOTREAL", { resolution: 2160, hdr: true }), otherEpisode: true, fileEpisode: "S01E06" };
  const cam = source("Harbor.Lights.2031.HDCAM-NOTREAL", { lowQualitySource: true, resolution: 2160 });
  const right = source("Harbor.Lights.S01E05.480p.WEB-NOTREAL", { resolution: 480 });
  expect(reasons(other, ctx())["The file says S01E06"]).toBe(WEIGHTS.otherEpisode);
  expect(top([other, cam, right], ctx())).toBe(right.label);

  const day = 86_400_000;
  const disc = source("[Group] Harbor Lights - 06 [BDRip 1080p HEVC]", { tags: ["BluRay"], codec: "HEVC" });
  const web = source("[Group] Harbor Lights - 06 [WEB 720p]", { resolution: 720 });
  const aired = (days: number) => ctx({ aired: 1e12 - days * day });
  expect(reasons(disc, aired(1))["A disc release, but the episode aired 1 day ago"]).toBe(WEIGHTS.notOutYet);
  expect(reasons(disc, aired(-3))["A disc release, but the episode hasn't aired yet"]).toBe(WEIGHTS.notOutYet);
  expect(top([disc, web], aired(1))).toBe(web.label);
  expect(Object.keys(reasons(disc, aired(NEW_EPISODE_DAYS + 1)))).not.toContain("A disc release, but the episode aired 29 days ago");
  expect(top([disc, web], aired(NEW_EPISODE_DAYS + 1))).toBe(disc.label);
  expect(top([disc, web], ctx())).toBe(disc.label);
  expect(Object.keys(reasons(web, aired(1))).some((r) => r.startsWith("A disc release"))).toBe(false);
});

const FILM = [
  source("Driftwood.Harbor.2031.2160p.UHD.BluRay.Remux.DV.HDR.HEVC.TrueHD.Atmos-INVENTED", { resolution: 2160, hdr: true, dolbyVision: true, codec: "HEVC", sizeBytes: 62 * GB, tags: ["Remux", "TrueHD", "Atmos"] }),
  source("Driftwood.Harbor.2031.2160p.WEB-DL.HDR.HEVC-PLACEHOLDER", { resolution: 2160, hdr: true, codec: "HEVC", sizeBytes: 16 * GB }),
  source("Driftwood.Harbor.2031.1080p.BluRay.x264-MADEUP", { codec: "H.264", sizeBytes: 12 * GB }),
  source("Driftwood.Harbor.2031.1080p.WEB-DL.HEVC-NOTREAL", { codec: "HEVC", sizeBytes: 4 * GB }),
  source("Driftwood.Harbor.2031.1080p.WEBRip.x265-TINY", { codec: "HEVC", sizeBytes: 1.2 * GB }),
  source("Driftwood.Harbor.2031.1080p.WEB-DL.H264-FICTION", { codec: "H.264", sizeBytes: 6 * GB }),
  source("Driftwood.Harbor.2031.720p.WEB.x264-SMALLFRY", { resolution: 720, codec: "H.264", sizeBytes: 1.5 * GB }),
];

test.each([
  ["SDR laptop on slow Wi-Fi", { device: device({ screen: 1080, hdr: false, dolbyVision: false, hevc: true }), connectionMbps: 8 }, "Driftwood.Harbor.2031.1080p.WEB-DL.HEVC-NOTREAL"],
  ["4K HDR TV on fast wired", { device: device({ screen: 2160, hdr: true, dolbyVision: true, hevc: true, av1: true }), connectionMbps: 300 }, "Driftwood.Harbor.2031.2160p.UHD.BluRay.Remux.DV.HDR.HEVC.TrueHD.Atmos-INVENTED"],
  ["phone without HEVC decoding", { device: device({ screen: 1080, hdr: false, dolbyVision: false, hevc: false, av1: false }), connectionMbps: 40 }, "Driftwood.Harbor.2031.1080p.BluRay.x264-MADEUP"],
] as const)("whole-list pick: %s", (_label, patch, expected) => {
  expect(top(FILM, ctx(patch))).toBe(expected);
});

test("autoplay order, deviceCaps, factor table, ties, explainDifference and sourceHistory EWMA", () => {
  const laptop = ctx({ device: device({ screen: 1080, hdr: false, dolbyVision: false, hevc: true }), connectionMbps: 8 });
  expect(autoPickOrder(FILM, undefined, undefined, laptop)[0].label).toBe("Driftwood.Harbor.2031.1080p.WEB-DL.HEVC-NOTREAL");

  const system = { hevc: true, av1: null, dolbyVision: false };
  expect(deviceCaps("mpv", false, system, true)).toEqual({ hdr: true, dolbyVision: true, hevc: false, av1: false });
  expect(deviceCaps("mpv", true, system, true)).toEqual({ hdr: true, dolbyVision: true, hevc: true, av1: null });
  expect(deviceCaps("html", true, system, false)).toEqual({ hdr: false, dolbyVision: false, hevc: true, av1: null });

  const cFull = ctx({
    device: device({ screen: 1080, hdr: true, dolbyVision: false, hevc: false, av1: true }), connectionMbps: 30,
    audioLanguage: "en", preferredTags: ["remux", "atmos", "dv", "hdr"], preferredGroups: ["INVENTED", "NOTREAL"],
    history: () => ({ tries: 4, starts: 4, fails: 2, through: 2, startMs: 60_000, lastFail: 1e12 - 3_600_000 }),
  });
  const list = [...FILM, source("Harbor.Lights.2031.HDCAM-NOTREAL", { lowQualitySource: true }), { ...source("Harbor.Lights.S01E06.WEB-NOTREAL"), otherEpisode: true }];
  const scores = scoreSources(list, cFull);
  for (const r of list) {
    const m = scores.get(r)!;
    expect(m.factors.map((f) => f.factor)).toEqual(Object.keys(WEIGHTS) as Factor[]);
    for (const f of m.factors) { expect(f.label).toBe(FACTOR_LABELS[f.factor]); expect(f.label?.length).toBeGreaterThan(0); if (f.input == null) expect(f.points).toBe(0); }
    expect(m.factors.reduce((n, f) => n + f.points, 0)).toBeCloseTo(m.score, 5);
    expect(m.factors.filter((f) => f.input).reduce((n, f) => n + f.input!.split("; ").length, 0)).toBe(m.reasons.length);
  }
  expect(new Set(Object.values(FACTOR_LABELS)).size).toBe(Object.keys(WEIGHTS).length);

  const a = source("Quiet.Orchard.2030.2160p.WEB-NOTREAL", { resolution: 2160 }), b = source("Quiet.Orchard.2030.1080p.WEB-NOTREAL"), b2 = source("Quiet.Orchard.2030.1080p.WEB-OTHER"), c7 = source("Quiet.Orchard.2030.720p.WEB-NOTREAL", { resolution: 720 });
  const ranked = scoreSources([c7, b, a, b2], ctx({ device: device({ screen: 2160 }) }));
  expect([a, b, b2, c7].map((r) => ranked.get(r)!.rank)).toEqual([{ position: 1, of: 4 }, { position: 2, of: 4 }, { position: 2, of: 4 }, { position: 4, of: 4 }]);
  expect(scoreOne(a).rank).toBeUndefined();

  const best = source("Best.2030.1080p.WEB-NOTREAL", { resolution: 1080, languages: ["en"] });
  const dub = source("Dub.2030.720p.WEB-NOTREAL", { resolution: 720, languages: ["ru"] });
  const dScores = scoreSources([best, dub], ctx({ audioLanguage: "en" }));
  expect(explainDifference(dScores.get(dub)!, dScores.get(best)!, 2).map((d) => d.factor)).toEqual(["audioOtherLanguage", "resolution"]);

  const kind = { addon: "Open Films", group: "MADEUP" };
  recordTry(kind, 1); recordStart(kind, 2500, 2); recordPlayedThrough(kind, 3); recordTry(kind, 4); recordFail(kind, 5);
  const want = { tries: 2, starts: 1, fails: 1, through: 1, startMs: 2500, lastFail: 5 };
  expect(sourceRecord("addon", "open films", 5)).toEqual(want);
  expect(sourceRecord("group", "MADEUP", 5)).toEqual(want);
  recordTry({}, 6); recordThroughput(20); recordThroughput(10);
  expect(connectionMbps()).toBe(17);
  resetSourceHistory(localStorage);
  expect(sourceRecord("addon", "Open Films", 5)).toEqual(want);
  expect(connectionMbps()).toBe(17);
  expect(localStorage.getItem("polar.sourceHistory")).not.toContain("http");

  localStorage.removeItem("polar.sourceHistory");
  resetSourceHistory(localStorage);
  const t0 = 1_700_000_000_000, outage = { addon: "TuesdayOutage" };
  for (let i = 0; i < 4; i++) { recordTry(outage, t0 + i * 60_000); recordFail(outage, t0 + i * 60_000 + 1000, { offline: false }); }
  const during = sourceRecord("addon", "TuesdayOutage", t0 + 4 * 60_000)!;
  expect(during.recentFails).toBe(4);
  recordFail(outage, t0 + 5 * 60_000, { offline: true });
  recordFail(outage, t0 + 6 * 60_000, { offline: false, kind: "content" });
  expect(sourceRecord("addon", "TuesdayOutage", t0 + 4 * 60_000)!.fails).toBe(during.fails);
  const later = t0 + 21 * 86_400_000;
  recordTry(outage, later); recordStart(outage, 1500, later + 1000); recordPlayedThrough(outage, later + 2000);
  const healed = sourceRecord("addon", "TuesdayOutage", later + 2000)!;
  expect(healed.fails).toBeLessThan(0.6);
  expect(healed.recentFails).toBeUndefined();
});
