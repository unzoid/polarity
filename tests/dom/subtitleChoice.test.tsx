import { afterAll, afterEach, beforeEach, expect, test } from "bun:test";
import { act } from "react";
import { useTracks, type TrackPrefs } from "../../src/components/player/useTracks";
import { MpvMedia, type MpvTrack } from "../../src/components/player/mpvMedia";
import { resetTrackMemory, trackMemoryKey } from "../../src/lib/playback/trackMemory";
import { resetPrefs, setPrefs } from "../../src/lib/settings";
import { fakeMpv, renderWithQuery } from "./helpers";
import { stubTauriInvoke, tick } from "./render";

const ADDON_SUBS = [
  { id: "a1", url: "https://subs.example.com/a1.srt", lang: "eng", addon: "Subs One" },
  { id: "a2", url: "https://subs.example.com/a2.srt", lang: "eng", addon: "Subs One" },
  { id: "b1", url: "https://subs.example.org/b1.srt", lang: "fre", addon: "Subs Two" },
];
const restoreInvoke = stubTauriInvoke(async (cmd) => (cmd === "subtitles" ? ADDON_SUBS : null));
afterAll(() => restoreInvoke());

const storage = (() => {
  const items = new Map<string, string>();
  return { getItem: (k: string) => items.get(k) ?? null, setItem: (k: string, v: string) => void items.set(k, v), items };
})();
beforeEach(() => {
  storage.items.clear();
  resetTrackMemory(storage);
});
afterEach(() => {
  resetTrackMemory(undefined);
  resetPrefs();
});

const english = { audio: "en", subtitle: "en" };
async function play(mpv: MpvMedia, prefs: TrackPrefs, opts: { online?: boolean; type?: "movie" | "series"; id?: string; sourceKey?: string } = {}) {
  const out: { tracks?: ReturnType<typeof useTracks> } = {};
  function Probe() {
    out.tracks = useTracks(mpv, opts.type ?? "movie", opts.id ?? "tt0000001", prefs, () => {}, {}, opts.online ?? false, opts.sourceKey);
    return null;
  }
  const view = await renderWithQuery(<Probe />);
  await act(async () => void mpv.dispatchEvent(new Event("loadedmetadata")));
  if (opts.online) await tick(20);
  return { out, view };
}

test("every add-on subtitle is its own entry, named by its add-on", async () => {
  const { mpv } = fakeMpv([{ id: 1, type: "audio", lang: "jpn" }]);
  const { out } = await play(mpv, { audio: "", subtitle: "" }, { online: true });
  const addon = out.tracks!.subtitles.filter((s) => s.id.startsWith("ext:"));
  expect(addon.map((s) => [s.label, s.detail])).toEqual([["English", "Subs One · 1"], ["English", "Subs One · 2"], ["French", "Subs Two"]]);
  expect(new Set(addon.map((s) => s.id)).size).toBe(3);
});

test("the settings' language picks the full subtitle, or SDH when asked", async () => {
  const tracks: MpvTrack[] = [
    { id: 1, type: "audio", lang: "jpn" },
    { id: 1, type: "sub", lang: "eng", forced: true },
    { id: 2, type: "sub", lang: "eng", "hearing-impaired": true },
    { id: 3, type: "sub", lang: "eng" },
  ];
  const a = fakeMpv(tracks);
  await (await play(a.mpv, english)).view.unmount();
  expect(a.set.get("sid")).toBe(3);

  setPrefs({ preferSdh: true });
  const b = fakeMpv(tracks);
  await (await play(b.mpv, english)).view.unmount();
  expect(b.set.get("sid")).toBe(2);
});

test("speech already in the subtitle language shows only the forced subtitle", async () => {
  const tracks: MpvTrack[] = [
    { id: 1, type: "audio", lang: "eng" },
    { id: 1, type: "sub", lang: "eng" },
    { id: 2, type: "sub", lang: "eng", title: "Signs" },
  ];
  const a = fakeMpv(tracks);
  await (await play(a.mpv, { ...english, subtitleMode: "foreign" })).view.unmount();
  expect(a.set.get("sid")).toBe(2);

  const b = fakeMpv(tracks.slice(0, 2));
  await (await play(b.mpv, { ...english, subtitleMode: "foreign" })).view.unmount();
  expect(b.set.has("sid")).toBe(false);
});

test("the audio in the preferred language is the film's, not its description", async () => {
  const a = fakeMpv([
    { id: 1, type: "audio", lang: "eng", "visual-impaired": true },
    { id: 2, type: "audio", lang: "eng", title: "Commentary" },
    { id: 3, type: "audio", lang: "eng" },
  ]);
  await (await play(a.mpv, english)).view.unmount();
  expect(a.set.get("aid")).toBe(3);
});

test("the second subtitle comes on in its language, from the file first", async () => {
  setPrefs({ secondSubtitles: true, secondSubtitleLanguage: "ja" });
  const a = fakeMpv([{ id: 1, type: "audio", lang: "jpn" }, { id: 1, type: "sub", lang: "eng" }, { id: 2, type: "sub", lang: "jpn" }]);
  const { out } = await play(a.mpv, english);
  expect(a.set.get("sid")).toBe(1);
  expect(a.set.get("secondary-sid")).toBe(2);
  await act(async () => void (await out.tracks!.selectSecond("off")));
  expect(a.set.get("secondary-sid")).toBe("no");
});

test("an add-on's second subtitle is added without replacing the first", async () => {
  setPrefs({ secondSubtitles: true, secondSubtitleLanguage: "fr" });
  const a = fakeMpv([{ id: 1, type: "audio", lang: "jpn" }, { id: 1, type: "sub", lang: "eng" }]);
  a.mpv.command = async (...args: unknown[]) => {
    a.commands.push(args);
    if (args[0] === "sub-add") {
      a.mpv.tracks = [...a.mpv.tracks, { id: 2, type: "sub", lang: "fre", external: true, "external-filename": String(args[1]) }];
      a.mpv.dispatchEvent(new Event("tracks"));
    }
  };
  await play(a.mpv, english, { online: true });
  await tick(20);
  expect(a.commands).toContainEqual(["sub-add", "https://subs.example.org/b1.srt", "auto", "French", "fr"]);
  expect(a.set.get("sid")).toBe(1);
  expect(a.set.get("secondary-sid")).toBe(2);
});

// #418: per-source track memory
const ep = "tt0000001:1:1";
const film = { url: "https://media.example.com/film.mkv" };
const firstTracks: MpvTrack[] = [
  { id: 1, type: "audio", lang: "eng", codec: "aac", "demux-channel-count": 6 },
  { id: 2, type: "audio", lang: "jpn", codec: "aac", "demux-channel-count": 2 },
  { id: 1, type: "sub", lang: "eng", codec: "subrip" },
  { id: 2, type: "sub", lang: "eng", title: "Signs", codec: "ass" },
];
const renumberedTracks: MpvTrack[] = [
  { id: 1, type: "audio", lang: "jpn", codec: "aac", "demux-channel-count": 2 },
  { id: 2, type: "audio", lang: "eng", codec: "aac", "demux-channel-count": 6 },
  { id: 1, type: "sub", lang: "eng", title: "Signs", codec: "ass" },
  { id: 2, type: "sub", lang: "eng", codec: "subrip" },
];

test("tracks picked for a source are chosen again when it plays again, over the language settings (#418)", async () => {
  const key = trackMemoryKey(ep, film);
  const a = fakeMpv(firstTracks);
  const one = await play(a.mpv, english, { type: "series", id: ep, sourceKey: key });
  expect(a.set.get("aid")).toBe(1);
  expect(a.set.get("sid")).toBe(1);
  await act(async () => {
    one.out.tracks!.selectAudio("2");
    await one.out.tracks!.selectSubtitle("emb:2");
  });
  await one.view.unmount();

  resetTrackMemory(storage);
  const b = fakeMpv(renumberedTracks);
  await (await play(b.mpv, english, { type: "series", id: ep, sourceKey: key })).view.unmount();
  expect(b.set.get("aid")).toBe(1);
  expect(b.set.get("sid")).toBe(1);

  const c = fakeMpv(renumberedTracks);
  await (await play(c.mpv, english, { type: "series", id: ep, sourceKey: trackMemoryKey(ep, { url: "https://media.example.com/other.mkv" }) })).view.unmount();
  expect(c.set.get("aid")).toBe(2);
  expect(c.set.get("sid")).toBe(2);
});

test("subtitles turned off for a source stay off for it (#418)", async () => {
  const key = trackMemoryKey(ep, film);
  const a = fakeMpv(firstTracks);
  const one = await play(a.mpv, english, { type: "series", id: ep, sourceKey: key });
  await act(async () => one.out.tracks!.selectSubtitle("off"));
  await one.view.unmount();
  const b = fakeMpv(firstTracks);
  await (await play(b.mpv, english, { type: "series", id: ep, sourceKey: key })).view.unmount();
  expect(b.set.get("sid")).toBe("no");
});
