import { expect, test } from "bun:test";
import "./storageStub";
import { describeRequest, looksSecret, MASK, maskText, maskUrl, sourceInfo, sourceInfoText } from "../src/lib/playback/sourceInfo";
import { NO_FILTER } from "../src/lib/playback/sources";
import { FACTOR_LABELS, NEUTRAL, scoreSources, WEIGHTS } from "../src/lib/playback/bestMatch";
import type { RankedStream } from "../src/lib/types";

const KEYS = {
  password: "Pw0rdXyz77", query: "Q1w2e3r4t5y6u7i8o9p0", shortQuery: "k3y",
  hexPath: "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6", afterWord: "abc123",
  base64Config: "eyJ0b2tlbiI6IkFCQ0RFRkcxMjM0NSJ9", jsonConfig: "%7B%22apiKey%22%3A%22K9xZz%22%7D",
  uuid: "123e4567-e89b-12d3-a456-426614174000", fragment: "Fr4gm3ntT0k3nValue99",
  jwt: "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r_wW1gFWFOEjXk",
  header: "Bearer HdrT0kenValue1234567", cookie: "session=C00kieValue9876",
  textKey: "TxtK3yValue", hint: "H1ntSecretValue2468",
};
const URL_CASES: [string, string][] = [
  [`https://user:${KEYS.password}@media.example.com/film.mkv`, `https://${MASK}@media.example.com/film.mkv`],
  [`https://media.example.com/film.mkv?apikey=${KEYS.query}&lang=en&t=${KEYS.shortQuery}`, `https://media.example.com/film.mkv?apikey=${MASK}&lang=${MASK}&t=${MASK}`],
  [`https://media.example.com/${KEYS.hexPath}/film.mkv`, `https://media.example.com/${MASK}/film.mkv`],
  [`https://media.example.com/token/${KEYS.afterWord}/film.mkv`, `https://media.example.com/token/${MASK}/film.mkv`],
  [`https://addon.example.org/${KEYS.base64Config}/stream/movie/tt0000000.json`, `https://addon.example.org/${MASK}/stream/movie/tt0000000.json`],
  [`https://addon.example.org/${KEYS.jsonConfig}/manifest.json`, `https://addon.example.org/${MASK}/manifest.json`],
  [`https://media.example.com/files/${KEYS.uuid}/film.mkv`, `https://media.example.com/files/${MASK}/film.mkv`],
  [`https://media.example.com/film.mkv#access_token=${KEYS.fragment}`, `https://media.example.com/film.mkv#${MASK}`],
  [`https://media.example.com/${KEYS.jwt}/film.mkv`, `https://media.example.com/${MASK}/film.mkv`],
];
const ALL_URLS = URL_CASES.map(([u]) => u);
const secretsIn = (text: string) =>
  Object.values(KEYS).flatMap((k) => [k, decodeURIComponent(k)]).filter((k) => text.includes(k) || (k.length >= 12 && text.includes(k.slice(0, 12))));

const stream = (patch: Partial<RankedStream> = {}): RankedStream => ({
  addon: "Open Films",
  stream: {
    url: ALL_URLS[4], externalUrl: ALL_URLS[0], name: "Open Films\n4K",
    title: "Some.Film.2024.2160p.WEB-DL.x265-GROUP",
    description: `Mirror: ${ALL_URLS[1]} apikey=${KEYS.textKey}`,
    behaviorHints: {
      filename: "Some.Film.2024.2160p.WEB-DL.x265-GROUP.mkv", videoSize: 14_200_000_000, bingeGroup: "open-films-4k",
      proxyHeaders: { request: { Authorization: KEYS.header, Cookie: KEYS.cookie, Referer: ALL_URLS[2] } },
      custom: KEYS.hint, nested: { token: KEYS.hint },
    },
  },
  quality: { resolution: 2160, hdr: true, dolbyVision: false, codec: "HEVC", sizeBytes: 14.2e9, lowQualitySource: false, direct: true, languages: ["en", "ja"], tags: ["HDR10"] },
  label: "4K · HDR · HEVC · 14.2 GB",
  requestId: "tt0000000:1:5",
  ...patch,
});
const rows = (r: RankedStream, ctx = {}) => new Map(sourceInfo(r, ctx).flatMap((s) => s.rows.map((x) => [x.label, x.value])));
const scoreTable = (r: RankedStream, ctx = {}) => {
  const t = sourceInfo(r, ctx).find((s) => s.title === "Best Match")!.table!;
  return { rows: new Map(t.rows.map(([f, input, points]) => [f, [input, points]])), total: t.total[2] };
};

test("URL, host, release name, and free-text masking preserves shape while hiding all secrets", () => {
  for (const [u, masked] of URL_CASES) {
    expect(maskUrl(u)).toBe(masked);
    expect(secretsIn(maskUrl(u))).toEqual([]);
  }
  expect(maskUrl("https://media.example.com/Some.Film.2024.2160p.WEB-DL.x265-GROUP.mkv")).toBe("https://media.example.com/Some.Film.2024.2160p.WEB-DL.x265-GROUP.mkv");
  expect(maskUrl("https://media.example.com/Pel%C3%ADcula%20Uno/S01E05.mkv")).toBe("https://media.example.com/Película Uno/S01E05.mkv");
  expect(looksSecret("Some_Film_2024_1080p_WEB")).toBe(false);
  expect(looksSecret("manifest.json")).toBe(false);
  expect(maskText("Some.Film.2024.1080p.WEB-DL.DDP5.1.H.264-GROUP")).toBe("Some.Film.2024.1080p.WEB-DL.DDP5.1.H.264-GROUP");
  expect(maskUrl("http://192.168.1.20:8096/Videos/1/stream")).toBe("http://a-device-on-your-network/Videos/1/stream");
  expect(maskUrl("http://127.0.0.1:11470/film.mkv")).toBe("http://this-computer/film.mkv");
  expect(maskUrl("file:///home/someone/film.mkv")).toBe(`file://~/${MASK}`);
  expect(maskUrl("not a link")).toBe(MASK);
  const text = maskText(`see ${ALL_URLS[1]} with apikey=${KEYS.textKey}, token: "${KEYS.textKey}" saved in /home/someone/x`);
  expect(secretsIn(text)).toEqual([]);
  expect(text).toContain("media.example.com/film.mkv");
  expect(text).not.toContain("someone");
});

test("copied text contains no secrets and formats Best Match table cleanly (#274)", () => {
  const r = stream();
  const text = sourceInfoText(sourceInfo(r, { filter: NO_FILTER, sort: "best" }));
  expect(secretsIn(text)).toEqual([]);
  expect(text).toContain("Request header Authorization: " + MASK);
  expect(text).toContain("Request header Cookie: " + MASK);
  expect(text).toContain("filename: Some.Film.2024.2160p.WEB-DL.x265-GROUP.mkv");
  expect(text).toContain("nested: { token }");

  const scored = sourceInfoText(sourceInfo(r, { match: scoreSources([r, stream()], NEUTRAL).get(r) }));
  const lines = scored.split("\n");
  const head = lines.indexOf("Best Match");
  expect(lines[head + 1]).toMatch(/^  Factor +This source +Points$/);
  expect(lines.slice(head + 2, head + 2 + Object.keys(WEIGHTS).length).map((l) => l.trim().split(/\s{2,}/)[0])).toEqual(Object.values(FACTOR_LABELS));
  expect(scored).toMatch(/\n  Total +\d+\n  Rank: 1st of 2/);
});

test("panel rows describe source metadata, Best Match factors, preferred group, and winner comparison", () => {
  const r = stream();
  const device = { screen: 1080, preferScreen: true, hdr: false, dolbyVision: null, hevc: true, av1: null };
  const match = scoreSources([r], { ...NEUTRAL, device }).get(r);
  const m = rows(r, { filter: { ...NO_FILTER, res: "1080", lang: "ja" }, sort: "best", match });
  expect(m.get("Add-on")).toBe("Open Films");
  expect(m.get("Asked by")).toBe("IMDb tt0000000, season 1, episode 5 (tt0000000:1:5)");
  expect(m.get("Resolution")).toBe("4K (2160p)");
  expect(m.get("Audio languages")).toBe("English, Japanese");
  expect(m.get("Rank")).toBe("1st of 1");
  expect(m.get("Hidden by")).toBe("Resolution");
  expect(m.get("videoSize")).toBe("14.2 GB (14200000000 bytes)");
  const s = scoreTable(r, { match });
  expect(s.rows.get("Resolution")).toEqual(["4K on a 1080p screen", "+40"]);
  expect(s.rows.get("Bigger than the screen")).toEqual(["Bigger than this screen shows", "−8"]);
  expect(s.rows.get("Hardware decoding")).toEqual(["HEVC, decoded by this device's hardware", "+1"]);
  expect(s.rows.get("HDR")).toEqual(["n/a", "0"]);
  expect(s.total).toBe("43");

  const grp = stream({ quality: { ...r.quality, source: "GROUP" } });
  const grpMatch = scoreSources([grp], { ...NEUTRAL, preferredGroups: ["group"] }).get(grp);
  expect(rows(grp, { sort: "sizeDesc", match: grpMatch }).get("List sorted by")).toBe("Largest File");
  const gs = scoreTable(grp, { match: grpMatch });
  expect(gs.rows.get("Preferred release group")).toEqual(["GROUP, a release group you prefer", "+12"]);
  expect(gs.total).toBe("62");

  const lower = stream({ quality: { ...r.quality, resolution: 720, hdr: false } });
  const scores = scoreSources([r, lower], NEUTRAL);
  expect(rows(lower, { match: scores.get(lower), best: scores.get(r) }).get("Why #1 beat this")).toContain("Resolution (−18)");
});

test("playing report, request ids, and torrent hash/file rows", () => {
  const playing = sourceInfo(stream(), {
    playing: {
      container: "matroska", videoCodec: "hevc", width: 3840, height: 1600, fps: 23.976, videoBitrate: 18_400_000,
      tracks: [{ type: "audio", lang: "ja", codec: "opus", channels: 2, selected: true }, { type: "sub", lang: "en", title: "Signs", codec: "ass" }],
    },
  }).find((s) => s.title === "What the Player Reports")!;
  expect(playing.rows.map((x) => `${x.label}: ${x.value}`)).toEqual([
    "Container: matroska", "Video codec: hevc", "Resolution: 3840×1600", "Frame rate: 23.976 fps",
    "Video bitrate: 18400 kb/s", "Audio track: Japanese · opus · 2 ch · playing", "Subtitle track: English · Signs · ass",
  ]);
  expect(describeRequest("kitsu:12:5")).toBe("Kitsu 12, episode 5");
  expect(describeRequest("tt0000000")).toBe("IMDb tt0000000");
  const tm = rows(stream({ stream: { infoHash: "0123456789abcdef0123456789abcdef01234567", fileIdx: 2, name: "Open Films" } }));
  expect(tm.get("Info hash")).toBe("0123456789abcdef0123456789abcdef01234567");
  expect(tm.get("File index")).toBe("2");
});
