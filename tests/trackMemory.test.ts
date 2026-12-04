import { beforeEach, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import { MAX, forgetTracks, matchTrack, recallTracks, rememberTracks, rememberedSources, resetTrackMemory, trackMemoryKey } from "../src/lib/playback/trackMemory";

let storage = memoryStorage();
beforeEach(() => { storage = memoryStorage(); resetTrackMemory(storage); });

const ep = "tt0000001:1:1";
const film = { url: "https://media.example.com/film.mkv?token=TOKEN" };
const other = { url: "https://media.example.com/other.mkv" };

test("per-source track memory, redaction, LRU cap, forgetting, and corruption recovery (#418)", () => {
  const key = trackMemoryKey(ep, film);
  rememberTracks(key, ep, { audio: { id: "2", lang: "jpn", codec: "aac", channels: 2 } });
  rememberTracks(key, ep, { subtitle: { off: true } });
  rememberTracks(key, ep, { delay: -0.5 });
  rememberTracks(key, ep, { audioDelay: 0.25 });
  resetTrackMemory(storage);
  expect(recallTracks(trackMemoryKey(ep, film))).toEqual({ audio: { id: "2", lang: "jpn", codec: "aac", channels: 2, title: undefined }, subtitle: { off: true }, delay: -0.5, audioDelay: 0.25 });
  expect([recallTracks(trackMemoryKey(ep, other)), recallTracks(trackMemoryKey("tt0000001:1:2", film))]).toEqual([undefined, undefined]);

  const torrent = trackMemoryKey(ep, { infoHash: "A".repeat(40), fileIdx: 1 });
  expect(torrent).toBe(trackMemoryKey(ep, { infoHash: "a".repeat(40), fileIdx: 1 }));
  expect(torrent).not.toBe(trackMemoryKey(ep, { infoHash: "a".repeat(40), fileIdx: 2 }));

  rememberTracks(key, ep, { subtitle: { addon: { lang: "en", id: "h4sh" } } });
  const raw = [...storage.m.values()].join("");
  for (const secret of ["example.com", "TOKEN", "tt0000001"]) expect(raw).not.toContain(secret);

  rememberTracks(trackMemoryKey("tt0000002", film), "tt0000002", { delay: 2 });
  forgetTracks([ep]);
  expect([recallTracks(key), recallTracks(trackMemoryKey("tt0000002", film))?.delay]).toEqual([undefined, 2]);
  forgetTracks();
  expect(rememberedSources()).toBe(0);

  for (let i = 0; i <= MAX; i++) rememberTracks(trackMemoryKey(ep, { url: `https://media.example.com/${i}.mkv` }), ep, { delay: i }, 1000 + i);
  expect(rememberedSources()).toBe(MAX);
  resetTrackMemory(storage);
  expect([rememberedSources(), recallTracks(trackMemoryKey(ep, { url: "https://media.example.com/0.mkv" })), recallTracks(trackMemoryKey(ep, { url: `https://media.example.com/${MAX}.mkv` }))?.delay]).toEqual([MAX, undefined, MAX]);

  storage.setItem("polar.sourceTracks", JSON.stringify({ [key!]: { video: "v", used: 1, delay: 1, audio: 7, subtitle: { addon: {} } }, bad: 3 }));
  resetTrackMemory(storage);
  expect([recallTracks(key), rememberedSources()]).toEqual([{ delay: 1, audio: undefined, subtitle: undefined }, 1]);
});

test("matchTrack handles identical IDs, renumbered tracks, and missing language (#418)", () => {
  const want = { id: "2", lang: "jpn", title: "Main", codec: "aac", channels: 2 };
  expect(matchTrack(want, [{ id: "1", lang: "eng", codec: "aac", channels: 6 }, { id: "2", lang: "jpn", title: "Main", codec: "aac", channels: 2 }])?.id).toBe("2");
  expect(matchTrack(want, [{ id: "1", lang: "jpn", title: "Commentary", codec: "aac", channels: 2 }, { id: "2", lang: "eng", codec: "aac", channels: 6 }, { id: "3", lang: "ja", title: "Main", codec: "aac", channels: 2 }])?.id).toBe("3");
  expect(matchTrack(want, [{ id: "2", lang: "eng", codec: "aac" }])).toBeUndefined();
});
