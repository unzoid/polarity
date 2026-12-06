import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { useRef } from "react";
import type { MediaLike } from "../../src/components/player/mpvMedia";
import { useSimklScrobble } from "../../src/components/player/useSimklScrobble";
import { useTraktScrobble } from "../../src/components/player/useTraktScrobble";
import { setLimiterClockForTests } from "../../src/lib/net/limiter";
import { simklReads, simklWrites } from "../../src/lib/simkl/api";
import { setSimklLinkStorage, simklLinkName, type SimklLink } from "../../src/lib/simkl/link";
import { pendingSimklOps } from "../../src/lib/simkl/queue";
import { traktReads, traktWrites } from "../../src/lib/trakt/api";
import { setTraktLinkStorage, traktLinkName, type TraktLink } from "../../src/lib/trakt/link";
import { pendingTraktOps } from "../../src/lib/trakt/queue";
import { instantClock, jsonRes, memoryKeychain, render, settle, stubFetch, waitFor } from "./render";

// #85 & #86: the player tells a linked Trakt or Simkl account what plays.
type Asked = { path: string; body: { progress?: number } };

const SERVICES = [
  {
    name: "Simkl",
    origin: "https://api.simkl.com",
    linkKey: simklLinkName(null),
    link: { token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 6 * 86_400_000, account: 42, name: "Someone" } as SimklLink,
    setStorage: setSimklLinkStorage,
    pending: () => pendingSimklOps(null),
    useHook: useSimklScrobble,
    queuedRef: { kind: "episode", ids: { imdb: "tt0000002" }, season: 1, number: 1 },
    respond: (path: string, body: { progress?: number }) =>
      jsonRes({ action: path === "/scrobble/stop" ? ((body.progress ?? 0) >= 80 ? "scrobble" : "pause") : path.split("/").pop() }, 201),
    kitsuSupported: true,
  },
  {
    name: "Trakt",
    origin: "https://api.trakt.tv",
    linkKey: traktLinkName(null),
    link: { token: "TOKEN", refreshToken: "REFRESH", expiresAt: Date.now() + 6 * 86_400_000, slug: "someone", name: "Someone" } as TraktLink,
    setStorage: setTraktLinkStorage,
    pending: () => pendingTraktOps(null),
    useHook: useTraktScrobble,
    queuedRef: { kind: "episode", imdb: "tt0000002", season: 1, number: 1 },
    respond: () => jsonRes({}, 201),
    kitsuSupported: false,
  },
] as const;

describe.each(SERVICES)("$name scrobble", (svc) => {
  let restoreFetch: (() => void) | undefined;
  let restoreLimiters: (() => void)[] = [];
  let asked: Asked[] = [];
  let failStops = false;
  const media = { currentTime: 0, duration: 1000, ended: false } as unknown as MediaLike & { currentTime: number };

  function Player({ videoId, playing, enabled = true }: { videoId: string; playing: boolean; enabled?: boolean }) {
    const ref = useRef<MediaLike | null>(media);
    svc.useHook({ media: ref, videoId, type: "series", playing, enabled });
    return null;
  }

  const sent = (n: number) => waitFor(() => asked.length >= n, 400);

  beforeEach(() => {
    restoreLimiters = [simklReads, simklWrites, traktReads, traktWrites].map((l) => setLimiterClockForTests(l, instantClock()));
    const kc = memoryKeychain([[svc.linkKey, JSON.stringify(svc.link)]]);
    svc.setStorage(kc.storage);
    asked = [];
    failStops = false;
    restoreFetch = stubFetch(async (url, init) => {
      const u = new URL(url);
      if (u.origin !== svc.origin) throw new TypeError("network");
      const path = u.pathname;
      const body = JSON.parse(String(init.body ?? "{}"));
      asked.push({ path, body });
      if (failStops && (path === "/scrobble/stop" || path === "/sync/history")) throw new TypeError("network");
      return svc.respond(path, body);
    });
  });

  afterEach(() => {
    restoreFetch?.();
    while (restoreLimiters.length) restoreLimiters.pop()!();
    svc.setStorage(undefined);
    localStorage.clear();
  });

  test("start, pause and resume; stop on next episode is the old one's, counted watched", async () => {
    media.currentTime = 100;
    const view = await render(<Player videoId="tt0000002:1:1" playing={false} />);
    await settle();
    expect(asked).toEqual([]);
    await view.rerender(<Player videoId="tt0000002:1:1" playing />);
    await sent(1);
    media.currentTime = 500;
    await view.rerender(<Player videoId="tt0000002:1:1" playing={false} />);
    await sent(2);
    media.currentTime = 950;
    await view.rerender(<Player videoId="tt0000002:1:2" playing />);
    await sent(4);
    await settle();
    expect(asked.map((a) => [a.path, a.body.progress])).toEqual([
      ["/scrobble/start", 10],
      ["/scrobble/pause", 50],
      ["/scrobble/stop", 95],
      ["/scrobble/start", 95],
    ]);
    expect(asked[2].body).toMatchObject({ show: { ids: { imdb: "tt0000002" } }, episode: { season: 1, number: 1 } });
    expect(asked[3].body).toMatchObject({ episode: { season: 1, number: 2 } });
    expect(svc.pending()).toEqual([]);
    await view.unmount();
    await sent(5);
    expect(asked[4]).toMatchObject({ path: "/scrobble/stop", body: { episode: { number: 2 } } });
  });

  test("opened and closed unplayed sends nothing; files never do; Kitsu behaves per service", async () => {
    await (await render(<Player videoId="tt0000002:1:1" playing={false} />)).unmount();
    await (await render(<Player videoId="tt0000002:1:1" playing enabled={false} />)).unmount();
    if (!svc.kitsuSupported) {
      await (await render(<Player videoId="kitsu:5:1" playing />)).unmount();
      await settle();
      expect(asked).toEqual([]);
    } else {
      await settle();
      expect(asked).toEqual([]);
      media.currentTime = 10;
      const view = await render(<Player videoId="kitsu:5:7" playing />);
      await sent(1);
      expect(asked[0]).toEqual({ path: "/scrobble/start", body: { anime: { ids: { kitsu: 5 } }, episode: { number: 7 }, progress: 1 } });
      await view.unmount();
      await sent(2);
    }
  });

  test("a stop that can't go out leaves a watched episode in the history queue", async () => {
    failStops = true;
    media.currentTime = 10;
    const view = await render(<Player videoId="tt0000002:1:1" playing />);
    await sent(1);
    media.currentTime = 990;
    await view.unmount();
    await sent(2);
    await waitFor(() => svc.pending().length > 0, 300, 5);
    expect(svc.pending()).toMatchObject([{ list: "history", ref: svc.queuedRef }]);
  });
});
