import { afterEach, expect, jest, spyOn, test } from "bun:test";
import { act } from "react";
import { OptionsOverlay } from "../../src/components/player/OptionsOverlay";
import { SkipButton, type ActiveSkip } from "../../src/components/player/SkipSegments";
import { usePlayerKeyboard } from "../../src/components/player/usePlayerKeyboard";
import { useSource } from "../../src/components/player/useSource";
import { api } from "../../src/lib/api";
import { warmLinks } from "../../src/lib/playback/readiness";
import { autoPickOrder, forgetPlayerSourceChoices, rememberBingeGroup } from "../../src/lib/playback/sources";
import type { RankedStream, Readiness, StreamsResult } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { click, render, stubTauriInvoke, tick } from "./render";

const makeStream = (url: string, opts?: { resolution?: number; bingeGroup?: string; addon?: string }): RankedStream => ({
  stream: { url, ...(opts?.bingeGroup ? { behaviorHints: { bingeGroup: opts.bingeGroup } } : {}) },
  addon: opts?.addon ?? "Example Add-on",
  quality: { resolution: opts?.resolution ?? 1080, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages: [], tags: [] },
  label: `${opts?.resolution ?? 1080}p`,
});

afterEach(() => {
  forgetPlayerSourceChoices();
  jest.useRealTimers();
});

test("useSource automatically falls over to candidate #2 when candidate #1 fails to resolve, and resolves HTTP URLs synchronously", async () => {
  const [brokenLocal, good] = ["/downloads/missing.mkv", "https://media.example.com/good.mkv"];
  const result: StreamsResult = { streams: [makeStream(brokenLocal, { resolution: 1080 }), makeStream(good, { resolution: 720 })], failed: [], asked: ["Example Add-on"], ids: ["tt0000010:1:1"] };
  const resolved: string[] = [];
  const restore = stubTauriInvoke(async (cmd, args) => {
    if (cmd === "streams") return result;
    if (cmd === "progress_for" || cmd === "downloads_list") return [];
    if (cmd === "resolve_stream") {
      const url = args.stream?.url ?? "";
      resolved.push(url);
      return url === brokenLocal ? { kind: "unsupported", reason: "Broken source" } : { kind: "url", url };
    }
    return null;
  });
  try {
    const noop = () => {};
    let state: ReturnType<typeof useSource>["state"] | undefined;
    const Probe = () => ((state = useSource("series", "tt0000010", "tt0000010:1:1", undefined, undefined, noop).state), null);
    await renderWithQuery(<Probe />);
    await tick(60);
    // Only the local file path invokes resolve_stream IPC; the non-local HTTP candidate resolves synchronously.
    expect(resolved).toEqual([brokenLocal]);
    expect(state).toMatchObject({ status: "ready", url: good });
  } finally {
    restore();
  }
});

test("autoPickOrder demotes known notReady links and prefers the active bingeGroup", async () => {
  const [deadUrl, otherUrl, bingeUrl] = ["https://media.example.com/dead-4k.mkv", "https://media.example.com/other-4k.mkv", "https://media.example.com/binge-1080.mkv"];
  const spy = spyOn(api, "streamReady").mockImplementation(async (url: string): Promise<Readiness> =>
    url === deadUrl ? { state: "notReady", reason: "Not ready at the source" } : { state: "ready", ms: 200 },
  );
  try {
    const [dead, other, binge] = [makeStream(deadUrl, { resolution: 2160 }), makeStream(otherUrl, { resolution: 2160, bingeGroup: "group-a" }), makeStream(bingeUrl, { resolution: 1080, bingeGroup: "group-b" })];
    const stop = warmLinks([dead, other, binge]);
    await new Promise((r) => setTimeout(r, 30));
    stop();

    const withoutBinge = autoPickOrder([dead, other, binge], undefined, "tt0000020");
    expect([withoutBinge[0]!.stream.url, withoutBinge.at(-1)!.stream.url]).toEqual([otherUrl, deadUrl]);

    rememberBingeGroup("tt0000020", "group-b");
    const withBinge = autoPickOrder([dead, other, binge], undefined, "tt0000020");
    expect([withBinge[0]!.stream.url, withBinge.at(-1)!.stream.url]).toEqual([bingeUrl, deadUrl]);
  } finally {
    spy.mockRestore();
  }
});

test("SkipButton Cancel cancels countdown without skipping; OptionsOverlay live has no frosted backdrop", async () => {
  const intro: ActiveSkip = { kind: "intro", label: "Skip Intro", span: { start: 10, end: 90 } };
  let [skipped, cancelled] = [0, 0];
  const a = await render(<SkipButton active={intro} onSkip={() => skipped++} onCancel={() => cancelled++} chromeVisible={false} countdown={5} />);
  const cancelBtn = a.container.querySelector<HTMLButtonElement>(".skip-cancel");
  expect(cancelBtn).not.toBeNull();
  await click(cancelBtn);
  expect([cancelled, skipped]).toEqual([1, 0]);

  const b = await render(
    <OptionsOverlay open live media={null} onClose={() => {}} columns={[{ title: "Audio", options: [{ id: "en", label: "English" }], value: "en", onSelect: () => {} }]} />,
  );
  expect(b.container.querySelector(".options-overlay")!.getAttribute("data-live")).toBe("true");
  expect(b.container.querySelector(".video-backdrop")).toBeNull();
  expect(b.container.querySelector(".options-shade")).toBeNull();
});

test("usePlayerKeyboard ignores key repeat on discrete toggles while allowing continuous seek/volume repeat", async () => {
  const fired: string[] = [];
  const Keys = () => (usePlayerKeyboard(true, (action) => (fired.push(action), true), () => {}), null);
  await render(<Keys />);
  await act(async () => {
    for (const [key, repeat] of [[" ", false], [" ", true], ["f", true], ["ArrowRight", true], ["ArrowUp", true]] as const)
      window.dispatchEvent(new KeyboardEvent("keydown", { key, repeat, cancelable: true }));
  });
  expect(fired).toEqual(["playPause", "seekForward", "volumeUp"]);
});
