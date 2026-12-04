import { afterAll, afterEach, expect, test } from "bun:test";
import { act } from "react";
import { LinkConfirm } from "../../src/components/party/LinkConfirm";
import { LinkForm } from "../../src/components/party/PartyUI";
import { TogetherOffer } from "../../src/components/party/TogetherOffer";
import { usePlayerKeyboard } from "../../src/components/player/usePlayerKeyboard";
import { dismissTogether, getParty, getPartySurface, leaveParty, linkId, offerTogether } from "../../src/lib/party";
import { byText, click, press, render, stubTauriInvoke, tick, typeInput } from "./render";

const FILM = "https://media.example.com/films/open-film.mp4";
const SAM = { name: "Sam", avatar: "a1" };
const checked: string[] = [];
const restoreInvoke = stubTauriInvoke(async (cmd, args: { url: string }) => {
  if (cmd !== "stream_ready") return null;
  checked.push(args.url);
  return args.url.endsWith(".html") ? { state: "notReady", reason: "Answered with a page, not a video" } : { state: "ready", ms: 40 };
});
afterAll(() => restoreInvoke());
afterEach(() => {
  checked.length = 0;
  leaveParty();
  dismissTogether();
});

async function typeLink(container: HTMLElement, text: string) {
  await typeInput(container.querySelector<HTMLInputElement>("input[aria-label='Video link']")!, text);
  await click(byText(container, "button", "Watch"));
  await tick(20);
}

test("LinkConfirm shows full link and sender, handles Escape/Play, and keeps Space off player keys", async () => {
  const played: string[] = [];
  const a = await render(<LinkConfirm url={FILM} from="Robin" onPlay={() => played.push("play")} onLater={() => played.push("later")} />);
  expect(document.body.textContent).toContain("Robin put on a link");
  expect(document.querySelector("[data-testid='party-link-url']")!.textContent).toBe(FILM);
  await press("Escape");
  await click(byText(document.body, "button", "Play"));
  expect(played).toEqual(["later", "play"]);
  await a.unmount();

  const actions: string[] = [];
  const PlayerKeys = () => (usePlayerKeyboard(true, (actName) => (actions.push(actName), true), () => {}), null);
  await render(<><PlayerKeys /><LinkConfirm url={FILM} onPlay={() => {}} onLater={() => {}} /></>);
  expect(document.body.textContent).toContain("The party put on a link");
  await press(" ", byText(document.body, "button", "Play"));
  expect(actions).toEqual([]);
  await press(" ", document.body);
  expect(actions).toEqual(["playPause"]);
});

test("LinkForm rejects non-https/html pages, starts party on video or YouTube link (#201)", async () => {
  let done = 0;
  const a = await render(<LinkForm me={SAM} onDone={() => done++} />);
  await typeLink(a.container, "media.example.com/film.mp4");
  expect(a.container.textContent).toContain("Links start with https://");
  expect(checked).toEqual([]);

  await typeLink(a.container, "https://media.example.com/watch.html");
  expect(a.container.textContent).toContain("That page isn't a video Polarity can play");
  expect(getParty()).toBeNull();
  expect(done).toBe(0);

  await typeLink(a.container, FILM);
  expect(checked.at(-1)).toBe(FILM);
  expect(getParty()?.playback?.media).toMatchObject({ videoId: linkId(FILM), url: FILM });
  expect(done).toBe(1);
  await a.unmount();

  checked.length = 0;
  leaveParty();
  const b = await render(<LinkForm me={SAM} />);
  const yt = "https://www.youtube.com/watch?v=abc-DEF_123";
  await typeLink(b.container, "https://youtu.be/abc-DEF_123?si=xxx");
  expect(checked).toEqual([]);
  expect(getParty()?.playback?.media).toMatchObject({ videoId: linkId(yt), url: yt, label: "YouTube video" });
});

test("TogetherOffer prompts before starting, ignores second offer, handles errors/signed-out, and updates active party (#208)", async () => {
  const a = await render(<TogetherOffer />);
  await act(async () => offerTogether({ url: FILM, at: 75, name: "An open film" }, SAM));
  expect(document.body.textContent).toContain("Watch together?");
  expect(document.querySelector("[data-testid='party-link-url']")!.textContent).toBe(FILM);
  expect(document.querySelector("[data-testid='party-together-name']")!.textContent).toBe("“An open film”");
  expect(document.body.textContent).toContain("It starts at 1:15");
  expect([getPartySurface(), getParty(), checked]).toEqual(["together", null, []]);

  await press("Escape");
  expect(document.body.textContent).not.toContain("Watch together?");
  expect(getParty()).toBeNull();

  await act(async () => offerTogether({ url: FILM, at: 75 }, SAM));
  await act(async () => offerTogether({ url: "https://media.example.com/other.mp4", at: 0 }, SAM));
  expect(document.querySelector("[data-testid='party-link-url']")!.textContent).toBe(FILM);
  await click(byText(document.body, "button", "Watch Together"));
  await tick(20);
  expect(checked).toEqual([FILM]);
  expect(getParty()?.playback).toMatchObject({ media: { videoId: linkId(FILM), url: FILM }, position: 75, paused: false });
  expect(document.body.textContent).not.toContain("Watch together?");
  expect(getPartySurface()).toBeNull();
  leaveParty();

  await act(async () => offerTogether({ url: "https://media.example.com/watch.html", at: 0 }, SAM));
  await click(byText(document.body, "button", "Watch Together"));
  await tick(20);
  expect(document.querySelector("[role='alert']")!.textContent).toContain("That page isn't a video Polarity can play");
  expect(getParty()).toBeNull();
  await click(byText(document.body, "button", "OK"));
  expect(document.body.textContent).not.toContain("Couldn't watch together");

  await act(async () => offerTogether({ url: FILM, at: 0 }, null));
  expect(document.body.textContent).toContain("Sign in to Polarity to watch together.");
  expect([...document.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["OK"]);
  await a.unmount();

  dismissTogether();
  const { container } = await render(<><LinkForm me={SAM} /><TogetherOffer /></>);
  await typeLink(container, FILM);
  await act(async () => offerTogether({ url: "https://www.youtube.com/watch?v=abc-DEF_123", at: 30 }, SAM));
  expect(document.body.textContent).toContain("put this on for everyone in your party");
  await click(byText(document.body, "button", "Watch Together"));
  await tick(20);
  expect(getParty()?.playback?.media.url).toBe("https://www.youtube.com/watch?v=abc-DEF_123");
});
