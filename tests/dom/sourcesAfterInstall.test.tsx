import { afterAll, afterEach, expect, test } from "bun:test";
import { act } from "react";
import { useSource } from "../../src/components/player/useSource";
import { keys } from "../../src/lib/net";
import type { StreamsResult } from "../../src/lib/types";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { stubTauriInvoke, tick } from "./render";

// #375 + progress lookup failure: useSource retries after add-on install and still plays when progress lookup throws.
const film = "https://media.example.com/film.mkv";
const none: StreamsResult = { streams: [], failed: [], asked: [], ids: ["tt0000001:1:1"] };
const one: StreamsResult = {
  streams: [{ stream: { url: film }, addon: "Example Add-on", quality: { resolution: 1080, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages: [], tags: [] }, label: "1080p" }],
  failed: [],
  asked: ["Example Add-on"],
  ids: ["tt0000001:1:1"],
};

let answer: StreamsResult = none;
let failProgress = false;
let asked = 0;

const restoreInvoke = stubTauriInvoke(async (cmd, args) => {
  if (cmd === "streams") return (++asked, answer);
  if (cmd === "progress_for") {
    if (failProgress) throw new Error("progress lookup failed");
    return [];
  }
  if (cmd === "resolve_stream") return { kind: "url", url: args.stream!.url };
  return null;
});
afterAll(() => restoreInvoke());
afterEach(() => {
  answer = none;
  failProgress = false;
  asked = 0;
});

const noLog = () => {};
async function play(qc = makeQueryClient()) {
  const out: { source?: ReturnType<typeof useSource> } = {};
  function Probe() {
    out.source = useSource("series", "tt0000001", "tt0000001:1:1", undefined, undefined, noLog);
    return null;
  }
  const view = await renderWithQuery(<Probe />, { qc });
  await tick(30);
  return { out, qc, unmount: view.unmount };
}

test("when the saved position can't be read the source still plays", async () => {
  answer = one;
  failProgress = true;
  const { out } = await play();
  expect(out.source!.state.status).not.toBe("searching");
  expect(out.source!.state).toMatchObject({ status: "ready", url: film });
  expect(asked).toBe(1);
});

test("with no add-ons the episode finds nothing, and once one is installed the same episode asks again and plays (#375)", async () => {
  const first = await play();
  expect(first.out.source!.state).toEqual({ status: "failed", reason: "No sources found. Install a stream add-on in Settings.", settings: "addons" });
  await first.unmount();
  expect(asked).toBe(1);

  answer = one;
  await act(async () => void first.qc.invalidateQueries({ queryKey: keys.streamsAll }));
  const again = await play(first.qc);
  expect(asked).toBe(2);
  expect(again.out.source!.state).toMatchObject({ status: "ready", url: film });
});

test("an answer with no sources isn't kept: the next play asks again even with nothing invalidated", async () => {
  const first = await play();
  expect(first.out.source!.state.status).toBe("failed");
  await first.unmount();
  answer = one;
  const again = await play(first.qc);
  expect(asked).toBe(2);
  expect(again.out.source!.state).toMatchObject({ status: "ready", url: film });
});

test("Try Again on the error screen asks the add-ons again and plays what they find now", async () => {
  const { out } = await play();
  expect(out.source!.state.status).toBe("failed");
  answer = one;
  await act(async () => out.source!.retry());
  await tick(30);
  expect(asked).toBe(2);
  expect(out.source!.state).toMatchObject({ status: "ready", url: film });
});
