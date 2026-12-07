import { expect, test } from "bun:test";
import { PlayerStatus } from "../../src/components/player/PlayerStatus";
import type { StartStep } from "../../src/lib/playback";
import { setPrefs } from "../../src/lib/settings/prefs";
import { byText, click, render, tick } from "./render";

const steps: StartStep[] = [
  { at: 0, text: "Asking 2 add-ons for sources", tone: "info", stage: "sources" },
  { at: 400, text: "Open Films: 3 sources", tone: "ok", stage: "sources" },
  { at: 650, text: "Contacting cdn.example.com", tone: "info", stage: "server" },
  { at: 900, text: "302: sent on from cdn.example.com to edge.example.net (120 ms)", tone: "info", stage: "server" },
  { at: 1500, text: "edge.example.net answered 403 Forbidden", tone: "fail", stage: "server" },
  { at: 1600, text: "Not trying another source: the list is empty", tone: "warn" },
];
const noop = () => {};

test("while loading: concise default vs Detailed loading information (#469)", async () => {
  const a = await render(<PlayerStatus state={{ status: "searching" }} error={null} name="Sintel" steps={steps} backend="mpv" onSources={noop} />);
  expect(a.container.querySelector("[role=status]")!.textContent).toBe("Finding the best source");
  expect([a.container.querySelector(".player-steps"), a.container.querySelector(".player-status-where"), a.container.querySelectorAll("button").length]).toEqual([null, null, 0]);
  expect(a.container.textContent).not.toMatch(/\d\.\ds/);
  await a.rerender(<PlayerStatus state={{ status: "resolving" }} error={null} name="Sintel" steps={steps} backend="mpv" onSources={noop} />);
  expect(a.container.querySelectorAll("[role=status]").length).toBe(1);
  expect(a.container.querySelector("[role=status]")!.textContent).toBe("Connecting");
  await a.unmount();

  setPrefs({ loadingDetails: true });
  const detailed = await render(<PlayerStatus state={{ status: "searching" }} error={null} name="Sintel" steps={steps} backend="mpv" onSources={noop} />);
  try {
    const { container } = detailed;
    expect(container.querySelector("[role=status]")!.textContent).toBe("Finding the best source");
    const lines = container.querySelectorAll(".player-steps li");
    expect(lines.length).toBe(5);
    expect(lines[0].textContent).toContain("Open Films: 3 sources");
    expect(lines[0].textContent).toContain("0.4s");
    expect(lines[4].getAttribute("data-current")).toBe("true");
    expect(container.querySelectorAll("button").length).toBe(0);
  } finally {
    await detailed.unmount();
    setPrefs({ loadingDetails: false });
  }
});

test("failed: shows stage, toggles Show Steps, focuses Choose Another Source; Copy Details redacts or reports refusal", async () => {
  let picked = 0;
  const a = await render(<PlayerStatus state={{ status: "failed", reason: "The server refused the link (403)." }} error={null} name="Sintel" steps={steps} backend="mpv" onSources={() => picked++} />);
  expect(a.container.querySelector("[role=status]")!.textContent).toBe("The server refused the link (403).");
  expect(a.container.querySelector(".player-status-where")!.textContent).toBe("Failed at the source's server");
  const choose = byText(a.container, "button", "Choose Another Source");
  expect(document.activeElement).toBe(choose);
  expect(a.container.querySelector(".player-steps")).toBeNull();
  await click(byText(a.container, "button", "Show Steps"));
  expect(a.container.querySelectorAll(".player-steps li").length).toBe(steps.length);
  expect(byText(a.container, "button", "Hide Steps").getAttribute("aria-expanded")).toBe("true");
  await click(choose);
  expect(picked).toBe(1);
  await a.unmount();

  let copied = "";
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (text: string) => void (copied = text) } });
  const failed = [...steps, { at: 1700, text: "Stopped at https://edge.example.net/v/abc123/film.mkv?token=secret", tone: "fail" as const, stage: "player" as const }];
  const b = await render(<PlayerStatus state={{ status: "failed", reason: "No source played." }} error={null} name="Sintel" steps={failed} backend="mpv" onSources={noop} />);
  await click(byText(b.container, "button", "Copy Details"));
  await tick();
  expect(copied.split("\n")[0]).toMatch(/^Polarity dev · .+ · player: mpv$/);
  expect(copied).toContain("Result: No source played. (at the player)");
  expect(copied).toContain("✗ edge.example.net answered 403 Forbidden");
  expect(copied).not.toContain("token=secret");
  expect(copied).not.toContain("abc123");
  expect(byText(b.container, "button", "Copied")).toBeTruthy();
  await b.unmount();

  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: () => Promise.reject(new Error("denied")) } });
  const c = await render(<PlayerStatus state={{ status: "failed", reason: "x" }} error={null} steps={steps} backend="video" onSources={noop} />);
  await click(byText(c.container, "button", "Copy Details"));
  await tick();
  expect(byText(c.container, "button", "Couldn't copy")).toBeTruthy();
});

test("YouTube fallback (#201) and no-addons Try Again / Open Add-ons vs playback error (#375)", async () => {
  let opened = 0;
  const yt = await render(<PlayerStatus state={{ status: "searching" }} error="On Android, YouTube videos play in YouTube." name="YouTube video" steps={[]} backend="YouTube's embedded player" onYouTube={() => opened++} />);
  expect(yt.container.querySelector("[role=status]")!.textContent).toBe("On Android, YouTube videos play in YouTube.");
  const open = byText(yt.container, "button", "Open in YouTube");
  expect(document.activeElement).toBe(open);
  await click(open);
  expect(opened).toBe(1);
  await yt.unmount();

  let retried = 0;
  const pages: string[] = [];
  const a = await render(
    <PlayerStatus state={{ status: "failed", reason: "No sources found. Install a stream add-on in Settings.", settings: "addons" }} error={null} name="Sintel" steps={steps} backend="mpv" onSources={noop} onSettings={(p) => pages.push(p)} onRetry={() => retried++} />,
  );
  await click(byText(a.container, "button", "Try Again"));
  await click(byText(a.container, "button", "Open Add-ons"));
  expect([retried, pages]).toEqual([1, ["addons"]]);
  await a.unmount();

  let errRetried = 0;
  const b = await render(
    <PlayerStatus state={{ status: "ready", url: "https://media.example.com/film.mkv", stream: { url: "https://media.example.com/film.mkv" } }} error="The file couldn't be decoded." steps={steps} backend="mpv" onRetry={() => errRetried++} />,
  );
  await click(byText(b.container, "button", "Try Again"));
  expect(errRetried).toBe(1);
});
