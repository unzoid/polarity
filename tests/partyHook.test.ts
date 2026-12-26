import "./storageStub";
import { expect, test } from "bun:test";
import { GlobalWindow } from "happy-dom";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { usePartySync } from "../src/components/player/usePartySync";
import { getParty, leaveParty, partyAct, startParty } from "../src/lib/party/party";
import { MEDIA } from "./partySim";

test("one mounted player follows an episode change, publishes host metadata once and tracks each away transition once", async () => {
  const g = globalThis as { window?: unknown; IS_REACT_ACT_ENVIRONMENT?: boolean };
  const old = { window: g.window, act: g.IS_REACT_ACT_ENVIRONMENT };
  const win = new GlobalWindow();
  g.window = win;
  g.IS_REACT_ACT_ENVIRONMENT = true;
  const root = createRoot(win.document.createElement("div") as unknown as HTMLElement);
  function Player({ videoId, asleep, started, leaving }: { videoId: string; asleep: boolean; started: boolean; leaving: boolean }) {
    usePartySync({
      media: null, current: { ...MEDIA, videoId }, hint: { release: "Cut A" },
      started, asleep, buffering: false, leaving,
    });
    return null;
  }
  const render = (videoId: string, asleep = false, started = true, leaving = false) =>
    act(async () => root.render(createElement(Player, { videoId, asleep, started, leaving })));
  const self = () => getParty()!.members[0];
  try {
    startParty(MEDIA, 123, false, { name: "Host", avatar: "" });
    await render(MEDIA.videoId);
    expect(getParty()!.playback).toMatchObject({ v: 2, media: { hint: { release: "Cut A" } } });
    await render(MEDIA.videoId);
    expect(getParty()!.playback!.v).toBe(2);
    const seq = self().seq!;
    await render(MEDIA.videoId, true);
    expect(self()).toMatchObject({ seq: seq + 1, away: true, waiting: false });
    await render(MEDIA.videoId, false, false);
    expect(self()).toMatchObject({ seq: seq + 2, away: false, waiting: true });
    await render("second");
    expect(getParty()!.playback).toMatchObject({ media: { videoId: "second" }, paused: false });
    expect(getParty()!.playback!.position).toBeLessThan(1);
    await act(async () => { partyAct({ media: { ...MEDIA, videoId: "third" }, position: 15 }); });
    expect(getParty()!.playback!.media.videoId).toBe("third");
    await render("third");
    expect(getParty()!.playback!.position).toBeGreaterThanOrEqual(15);
    await render("leaving", false, true, true);
    expect(getParty()!.playback!.media.videoId).toBe("third");
    await act(async () => leaveParty());
    await render("mounted");
    await act(async () => { startParty(MEDIA, 123, false, { name: "Host", avatar: "" }); });
    expect(getParty()!.playback!.media.videoId).toBe("mounted");
  } finally {
    await act(async () => root.unmount());
    leaveParty();
    if (old.window === undefined) delete g.window; else g.window = old.window;
    if (old.act === undefined) delete g.IS_REACT_ACT_ENVIRONMENT; else g.IS_REACT_ACT_ENVIRONMENT = old.act;
    await win.happyDOM.close();
  }
});
