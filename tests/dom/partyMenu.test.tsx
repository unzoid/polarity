import { afterEach, expect, test } from "bun:test";
import { QueryClientProvider } from "@tanstack/react-query";
import { PartyMenu } from "../../src/components/party/PartyMenu";
import { PartyHold } from "../../src/components/party/PartyUI";
import { getParty, leaveParty, startParty, useParty, type PartyMedia, type PartyState } from "../../src/lib/party";
import { linkMedia } from "../../src/lib/party/links";
import { DEFAULT_RULES } from "../../src/lib/party/messages";
import { queryClient } from "../../src/lib/net";
import { RouterProvider, useRouter, type Route } from "../../src/lib/router";
import { byText, click, press, render, tick } from "./render";

const MEDIA = { type: "series" as const, metaId: "tt0000156", videoId: "tt0000156:1:3", label: "S1:E3 · The Harbour Light" };
const Live = () => {
  const party = useParty();
  return party ? <PartyMenu party={party} /> : <p>Not in a party</p>;
};
const Where = () => <output>{JSON.stringify(useRouter().current)}</output>;
const at = (route: Route, node: React.ReactNode = <Live />) =>
  render(<QueryClientProvider client={queryClient}><RouterProvider initial={[route]}>{node}</RouterProvider></QueryClientProvider>);
const settingsPage = (root: ParentNode) => click(root.querySelector(".party-menu-settings"));
const switchFor = (root: ParentNode, label: string) => byText(root, ".party-switch-text > span:first-child", label).closest("label")!.querySelector("input")!;
const member = (id: string, name: string) => ({ id, name, avatar: "", joinedAt: Number(id.slice(1)), waiting: false });
const makeParty = (media: PartyMedia = MEDIA, over: Partial<PartyState> = {}): PartyState => ({
  code: "K7MPQ4", status: "live", me: "m2", hostId: "m1",
  members: [member("m1", "Ash"), member("m2", "Bea")],
  playback: { v: 2, by: "m1", media, paused: false, held: false, position: 60, lag: 0, at: performance.now() },
  notes: [], rules: { ...DEFAULT_RULES, v: 2 }, knocking: false, knockers: [], positions: {}, quiet: false, resync: 0,
  ...over,
});

afterEach(() => leaveParty());

test("away from room's video: shows current stream, Go to the Current Stream, code, and settings page; Back & Escape return", async () => {
  startParty(MEDIA, 754, true, { name: "Ash", avatar: "" });
  const { container } = await at({ name: "home" });
  const text = container.textContent!;
  for (const s of ["S1 E3 · The Harbour Light", "Paused · 12:34", "Host · Paused"]) expect(text).toContain(s);
  expect(byText(container, "button", "Go to the Current Stream")).toBeTruthy();
  expect(text).not.toContain("Sync Now");
  expect(container.querySelectorAll(".party-code > span")).toHaveLength(6);
  expect(text).not.toContain("Host controls");
  expect(container.querySelector(".party-menu-settings")!.textContent).toBe("Party Settings1 on");

  await settingsPage(container);
  expect(container.textContent).toContain("Host controls");
  expect(container.textContent).not.toContain("Go to the Current Stream");
  await click(byText(container, "button", "Watch Party"));
  expect(container.querySelector(".party-menu")!.getAttribute("data-page")).toBe("room");
  expect(document.activeElement).toBe(container.querySelector(".party-menu-settings"));
  await settingsPage(container);
  const e = await press("Escape", container.querySelector(".party-menu-back")!);
  expect(e.defaultPrevented).toBe(true);
  expect(container.querySelector(".party-menu")!.getAttribute("data-page")).toBe("room");
});

test("in the player on the room's video: Sync Now instead of going there", async () => {
  startParty(MEDIA, 0, false, { name: "Ash", avatar: "" });
  const { container } = await at({ name: "player", type: MEDIA.type, metaId: MEDIA.metaId, videoId: MEDIA.videoId });
  expect(byText(container, "button", "Sync Now")).toBeTruthy();
  expect(container.textContent).not.toContain("Go to the Current Stream");
});

test("host switches change room rules, mute is local, and End Party confirms once", async () => {
  startParty(MEDIA, 0, false, { name: "Ash", avatar: "" });
  const { container } = await at({ name: "home" });
  await settingsPage(container);
  for (const label of ["Lock party", "Only I control playback", "Wait for everyone", "Approve joins"]) await click(switchFor(container, label));
  expect(getParty()!.rules.stall).toBe(false);
  await click(switchFor(container, "Pause when someone is buffering"));
  expect(getParty()!.rules).toMatchObject({ locked: true, control: "host", wait: false, stall: true, approve: true, v: 6 });
  await click(switchFor(container, "Mute party sounds"));
  expect(getParty()!.quiet).toBe(true);

  await click(byText(container, "button", "End Party"));
  expect(getParty()).not.toBeNull();
  await click(byText(container, "button", "End for Everyone?"));
  expect(getParty()).toBeNull();
  expect(container.textContent).toContain("Not in a party");
});

test("a member sees no host controls or per-member actions; joiners waiting are the host's to answer", async () => {
  const party = makeParty(MEDIA, {
    members: [member("m1", "Ash"), member("m2", "Bea"), { ...member("m3", "Cy"), lost: true }],
    knockers: [{ ...member("m4", "Dee"), knock: true }],
  });
  const { container } = await at({ name: "home" }, <PartyMenu party={party} />);
  const text = container.textContent!;
  for (const absent of ["Host controls", "Let In", "Dee"]) expect(text).not.toContain(absent);
  expect(container.querySelector(".party-member-more")).toBeNull();
  expect(text).toContain("Host · Watching");
  expect(text).toContain("Disconnected");
  expect(byText(container, "button", "Leave Party")).toBeTruthy();
  expect(container.querySelector(".party-menu-settings")!.textContent).toBe("Party Settings");
  await settingsPage(container);
  expect(container.textContent).toContain("Mute party sounds");
  expect(container.textContent).not.toContain("Host controls");
  expect(container.textContent).not.toContain("End Party");
});

test("Copy Party Log copies this device's log, with nothing personal in it (#203)", async () => {
  let copied = "";
  Object.defineProperty(navigator, "clipboard", { value: { writeText: async (t: string) => void (copied = t) }, configurable: true });
  startParty(MEDIA, 754, true, { name: "Ash", avatar: "" });
  const code = getParty()!.code;
  const { container } = await at({ name: "home" });
  await settingsPage(container);
  await click(byText(container, "button", "Copy Party Log"));
  await tick();
  for (const s of ["Polarity watch party log", "started a party as", "v1 by"]) expect(copied).toContain(s);
  for (const secret of ["Ash", code, MEDIA.metaId, MEDIA.videoId, "Harbour"]) expect(copied).not.toContain(secret);
  expect(byText(container, "button", "Copied")).toBeTruthy();
});

test("held for someone buffering: says who it's waiting for when stall pause is on", async () => {
  startParty(MEDIA, 0, false, { name: "Ash", avatar: "" });
  const me = getParty()!;
  const sam = { ...me.members[0], id: "member-2", name: "Sam", buffering: true };
  const held = { ...me, members: [...me.members, sam], playback: { ...me.playback!, held: true } };
  const holdText = async (party: PartyState) => {
    const v = await at({ name: "home" }, <PartyHold party={party} videoId={MEDIA.videoId} />);
    const out = v.container.textContent ?? "";
    await v.unmount();
    return out;
  };
  expect(await holdText({ ...held, rules: { ...DEFAULT_RULES, stall: true } })).toContain("Waiting for Sam");
  const early = { ...held, members: [...me.members, { ...sam, buffering: false }], positions: { "member-2": { videoId: MEDIA.videoId, position: 60, paused: true, stalled: true, at: 0 } } };
  expect(await holdText({ ...early, rules: { ...DEFAULT_RULES, stall: true } })).toContain("Waiting for Sam");
  expect(await holdText({ ...held, rules: { ...DEFAULT_RULES, stall: false } })).not.toContain("Sam");
});

test.each([
  ["an episode", MEDIA, undefined],
  ["a link", linkMedia("https://media.example.com/film.mkv"), "https://media.example.com/film.mkv"],
  ["a YouTube link", linkMedia("https://www.youtube.com/watch?v=abcdefghijk"), "https://www.youtube.com/watch?v=abcdefghijk"],
] as const)("a guest out browsing goes back to the room's video, %s (#387)", async (_kind, media, stream) => {
  const { container } = await at({ name: "home" }, <><PartyMenu party={makeParty(media)} /><Where /></>);
  await click(byText(container, "button", "Go to the Current Stream"));
  if (stream) {
    expect(JSON.parse(container.querySelector("output")!.textContent!)).toMatchObject({ name: "home" });
    expect(container.querySelector("[data-testid=party-link-url]")?.textContent).toBe(stream);
    await click(byText(container, "button", "Play"));
  }
  const route = JSON.parse(container.querySelector("output")!.textContent!);
  expect(route).toMatchObject({ name: "player", type: media.type, metaId: media.metaId, videoId: media.videoId });
  expect(route.stream?.url).toBe(stream);
});
