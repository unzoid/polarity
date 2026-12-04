import { expect, test } from "bun:test";
import { checkLink, isLinkId, isStreamLink, LINK_MAX, linkId, linkLabel, linkMedia, youtubeId, youtubeLink, youtubeLinkProblem } from "../src/lib/party/links";
import { parseMessage, parseMedia } from "../src/lib/party/messages";
import { pushed, type Entry, type Route } from "../src/lib/router";

const FILM = "https://media.example.com/films/Open%20Film.mp4";
const YT = "abc-DEF_123";

test("checkLink, linkId, linkLabel, isStreamLink, and router stack for shared links (#136)", () => {
  expect(checkLink(`  ${FILM} `)).toEqual({ ok: true, url: FILM });
  expect(checkLink("http://media.example.com/live/index.m3u8")).toEqual({ ok: true, url: "http://media.example.com/live/index.m3u8" });
  for (const bad of [
    "", "   ", "media.example.com/film.mp4", "not a link", "file:///home/someone/film.mkv", "ftp://media.example.com/film.mkv",
    "javascript:alert(1)", "data:video/mp4;base64,AAAA", "https://user:secret@media.example.com/film.mkv",
    "https://user@media.example.com/film.mkv", `https://media.example.com/${"a".repeat(LINK_MAX)}`,
  ]) expect(checkLink(bad).ok).toBe(false);

  const id = linkId(FILM);
  expect(id).toBe(linkId(FILM));
  expect(id).not.toBe(linkId("https://media.example.com/films/Other.mp4"));
  expect([isLinkId(id), isLinkId("tt0000000")]).toEqual([true, false]);
  expect(id).toMatch(/^link:[0-9a-f]{16}$/);
  expect([linkLabel(FILM), linkLabel("https://media.example.com/")]).toEqual(["media.example.com · Open Film.mp4", "media.example.com"]);
  expect([isStreamLink("https://media.example.com/live/index.m3u8?t=1"), isStreamLink("https://media.example.com/film.mpd"), isStreamLink(FILM)]).toEqual([true, true, false]);

  const media = linkMedia(FILM);
  expect(media).toEqual({ type: "movie", metaId: id, videoId: id, url: FILM, label: "media.example.com · Open Film.mp4" });
  expect(parseMedia(media)).toEqual(media);
  const tl = { v: 2, by: "a", media, paused: false, held: false, position: 0, lag: 0 };
  expect(parseMessage({ t: "state", from: "a", tl })).toEqual({ t: "state", from: "a", tl });

  const sneaky = "https://user:pw@media.example.com/film.mp4", local = "file:///film.mkv";
  const { url: _, ...bare } = media;
  for (const bad of [
    { ...media, metaId: "tt0000000" }, { ...media, videoId: "tt0000000", metaId: "tt0000000" }, { ...media, url: "https://media.example.com/other.mp4" },
    { ...media, url: sneaky, metaId: linkId(sneaky), videoId: linkId(sneaky) }, { ...media, url: local, metaId: linkId(local), videoId: linkId(local) },
    { ...media, url: 5 }, bare,
  ]) expect(parseMedia(bad)).toBeUndefined();
  expect(parseMedia({ type: "movie", metaId: "tt0000000", videoId: "tt0000000" })).toEqual({ type: "movie", metaId: "tt0000000", videoId: "tt0000000" });

  const play: Route = { name: "player", type: "movie", metaId: media.metaId, videoId: media.videoId, stream: { url: FILM } };
  const stack: Entry[] = [{ key: 0, route: { name: "home" } }];
  expect(pushed(stack, play, () => 1).map((e) => e.route.name)).toEqual(["home", "player"]);
});

test("YouTube URL canonicalization, rejection, wire format, and Android policy (#201)", () => {
  expect(youtubeLink(YT)).toBe(`https://www.youtube.com/watch?v=${YT}`);
  for (const url of [
    `https://www.youtube.com/watch?v=${YT}`, `https://youtube.com/watch?v=${YT}&t=42s&list=xxx`,
    `https://m.youtube.com/watch?feature=share&v=${YT}`, `http://www.youtube.com/watch?v=${YT}`,
    `https://youtu.be/${YT}?si=xxx`, `https://www.youtube.com/shorts/${YT}`, `https://www.youtube.com/live/${YT}`,
    `https://www.youtube.com/embed/${YT}?autoplay=1`, `https://www.youtube-nocookie.com/embed/${YT}`, `https://WWW.YouTube.com/watch?v=${YT}`,
  ]) {
    expect(youtubeId(url)).toBe(YT);
    expect(checkLink(url)).toEqual({ ok: true, url: youtubeLink(YT) });
  }
  for (const url of [
    "https://www.youtube.com/", "https://www.youtube.com/@SomeChannel", "https://www.youtube.com/playlist?list=xxx",
    "https://www.youtube.com/results?search_query=open+film", "https://www.youtube.com/watch", "https://www.youtube.com/watch?v=short",
    "https://www.youtube.com/watch?v=abc-DEF_123x", "https://www.youtube.com/watch?v=abc%20DEF_12",
    `https://www.youtube.com/shorts/${YT}/extra`, `https://youtu.be/${YT}/extra`, `https://youtube.example.com/watch?v=${YT}`,
    `https://www.youtube.com.example.com/watch?v=${YT}`, `https://media.example.com/watch?v=${YT}`, `ftp://www.youtube.com/watch?v=${YT}`, "not a link",
  ]) expect(youtubeId(url)).toBeUndefined();
  expect(checkLink("https://www.youtube.com/@SomeChannel")).toEqual({ ok: true, url: "https://www.youtube.com/@SomeChannel" });

  const url = youtubeLink(YT), media = linkMedia(url), other = `https://youtu.be/${YT}`;
  expect(media).toEqual({ type: "movie", metaId: linkId(url), videoId: linkId(url), url, label: "YouTube video" });
  expect(parseMedia(media)).toEqual(media);
  expect(parseMedia({ type: "movie", metaId: linkId(other), videoId: linkId(other), url: other })).toBeUndefined();

  const yt = "https://www.youtube.com/watch?v=aaaaaaaaaaa";
  expect(youtubeLinkProblem(yt, "android")).toContain("Android");
  for (const o of ["windows", "macos", "linux", "ios"] as const) expect(youtubeLinkProblem(yt, o)).toBeUndefined();
  expect(youtubeLinkProblem("https://media.example.com/film.mkv", "android")).toBeUndefined();
});
