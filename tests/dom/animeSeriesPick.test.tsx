import { afterEach, expect, jest, test } from "bun:test";
import { act } from "react";
import { AnimeSeriesPick } from "../../src/components/anime/AnimeSeriesPick";
import { SeriesPickToast } from "../../src/components/anime/SeriesPickToast";
import { keys } from "../../src/lib/net";
import { animeEntry, renderWithQuery } from "./helpers";
import { advanceTimers, click, flushMicrotasks } from "./render";

afterEach(() => jest.useRealTimers());

const show = animeEntry(900101, "", { title: { english: null, romaji: "Hoshikuzu Ryokou-dan", native: null }, coverImage: { extraLarge: null, large: null, color: null } });
const found = {
  series: [
    { id: "tt0000901", type: "series", name: "Stardust Wanderers", releaseInfo: "2026-", description: "A crew drifts between stars." },
    { id: "kitsu:5", type: "series", name: "Hoshikuzu Ryokou-dan" },
  ],
  movies: [{ id: "tt0000902", type: "movie", name: "Stardust Wanderers: The Film", releaseInfo: "2027" }],
};

async function open(current?: string, stored = false) {
  const view = await renderWithQuery(<><AnimeSeriesPick anime={show} isMovie={false} current={current} /><SeriesPickToast /></>, {
    seed: [
      [keys.search("Hoshikuzu Ryokou-dan"), found],
      [keys.anime.imdb(show.id), null],
      [keys.animeLinks, stored ? [{ canonical: current, anilist: show.id, kitsu: 5, updatedAt: 1 }] : []],
    ],
  });
  const trigger = view.container.querySelector("button")!;
  await click(trigger);
  await flushMicrotasks();
  return { ...view, trigger };
}

test("unlinked anime offers IMDb series only, stores pick, and invalidates lookup (#189)", async () => {
  const { qc, trigger } = await open();
  expect(trigger.textContent).toBe("Choose the series");
  const panel = document.querySelector(".anime-pick")!;
  expect(panel.querySelector("input")!.value).toBe("Hoshikuzu Ryokou-dan");
  const items = [...panel.querySelectorAll(".anime-pick-item")];
  expect(items.map((i) => i.querySelector(".anime-pick-name")!.textContent)).toEqual(["Stardust Wanderers"]);
  await click(items[0]);
  await flushMicrotasks();
  expect(qc.getQueryState(keys.anime.imdb(show.id))?.isInvalidated).toBe(true);
  expect(document.querySelector(".anime-pick")).toBeNull();
});

test("linked show marks current choice; pick toast Undo restores previous link (#335)", async () => {
  jest.useFakeTimers();
  const linked = await open("tt0000901");
  expect(linked.trigger.textContent).toBe("Wrong series?");
  expect(document.querySelector(".anime-pick-item")!.getAttribute("aria-current")).toBe("true");
  await linked.unmount();

  const { qc } = await open();
  expect(document.querySelector(".anime-pick-automatic")).toBeNull();
  await click(document.querySelector(".anime-pick-item")!);
  await flushMicrotasks();
  const notice = document.querySelector('[data-kind="series-pick"]')!;
  expect(notice.textContent).toContain("Plays from Stardust Wanderers now");
  await act(async () => qc.setQueryData(keys.anime.imdb(show.id), { id: "tt0000901", by: "stored" }));
  await click([...notice.querySelectorAll("button")].find((b) => b.textContent === "Undo")!);
  await flushMicrotasks();
  expect(qc.getQueryState(keys.anime.imdb(show.id))?.isInvalidated).toBe(true);
  await advanceTimers(300);
  expect(document.querySelector('[data-kind="series-pick"]')).toBeNull();
});

test('with a stored link, "Use Polarity\'s match" comes first and takes it back (#335)', async () => {
  const { qc } = await open("tt0000901", true);
  const list = document.querySelector(".anime-pick")!;
  const automatic = list.querySelector(".anime-pick-automatic")!;
  expect(automatic.textContent).toBe("Use Polarity's match");
  expect(automatic.compareDocumentPosition(list.querySelector("input")!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await click(automatic);
  await flushMicrotasks();
  expect(document.querySelector(".anime-pick")).toBeNull();
  expect(qc.getQueryState(keys.anime.imdb(show.id))?.isInvalidated).toBe(true);
  expect(document.querySelector('[data-kind="series-pick"]')!.textContent).toContain("Back to Polarity's match");
});
