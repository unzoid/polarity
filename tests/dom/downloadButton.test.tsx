import { afterAll, afterEach, expect, test } from "bun:test";
import { DownloadButton } from "../../src/components/DownloadButton";
import { downloadedStream, type Download } from "../../src/lib/library";
import { queryClient } from "../../src/lib/net";
import { renderWithQuery } from "./helpers";
import { click, press, stubTauriInvoke, tick } from "./render";

const record = (state: Download["state"]): Download => ({
  id: "tt0000001:1:5", metaId: "tt0000001", type: "series", name: "The Lighthouse Keepers",
  season: 1, episode: 5, episodeTitle: "Low Tide", quality: "1080p", file: "/downloads/episode.mkv",
  received: 100, total: 100, state, addedAt: 0,
});

const calls: string[] = [];
const restoreInvoke = stubTauriInvoke(async (cmd) => (calls.push(cmd), cmd === "downloads_list" ? [] : null));
afterAll(() => restoreInvoke());
afterEach(() => void (calls.length = 0));

const mount = (d: Download) =>
  renderWithQuery(<DownloadButton item={{ id: d.metaId, type: d.type, name: d.name }} video={{ id: d.id, title: d.episodeTitle!, season: d.season!, episode: d.episode! }} />, {
    qc: queryClient,
    seed: [[["downloads"], [d]]],
  });

test("downloaded episode shows reveal/delete buttons (2-click delete, Escape cancels), downloading keeps menu (#25)", async () => {
  const { container, unmount } = await mount(record("done"));
  const buttons = [...container.querySelectorAll("button")];
  expect(buttons.map((b) => b.getAttribute("aria-label"))).toEqual(["Show Downloaded Episode in Folder", "Delete Downloaded Episode"]);
  expect(container.querySelector("[aria-haspopup]")).toBeNull();
  expect(document.body.textContent).not.toContain("Play Download");

  await click(buttons[0]);
  expect(calls).toEqual(["download_reveal"]);

  const del = container.querySelector<HTMLButtonElement>(".confirm-delete")!;
  await click(del);
  expect([del.hasAttribute("data-armed"), del.getAttribute("aria-label")]).toEqual([true, "Click again to delete the downloaded episode"]);
  del.focus();
  await press("Escape", del);
  expect(del.hasAttribute("data-armed")).toBe(false);

  await click(del);
  await click(del);
  await tick(300);
  expect(calls).toContain("download_remove");
  await unmount();

  const dl = await mount(record("downloading"));
  expect(dl.container.querySelectorAll("button")).toHaveLength(1);
  expect(dl.container.querySelector(".confirm-delete")).toBeNull();
});

test("a title's Play takes the finished download of that video; otherwise the add-ons as before", () => {
  const list = [record("done"), { ...record("downloading"), id: "tt0000001:1:6" }];
  expect(downloadedStream(list, "tt0000001:1:5")).toEqual({ url: "/downloads/episode.mkv", title: "1080p" });
  expect(downloadedStream(list, "tt0000001:1:6")).toBeUndefined();
  expect(downloadedStream(list, "tt0000001:1:7")).toBeUndefined();
  expect(downloadedStream(undefined, "tt0000001:1:5")).toBeUndefined();
});
