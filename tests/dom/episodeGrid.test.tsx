import { expect, test } from "bun:test";
import { EpisodeGrid, EpisodeLayoutSwitch } from "../../src/desk/EpisodeGrid";
import type { EpisodeFlags } from "../../src/lib/anime";
import type { EpisodeLayout, Progress, Video } from "../../src/lib/types";
import { click, render } from "./render";

const sampleEpisodes = (count = 6): Video[] =>
  Array.from({ length: count }, (_, i) => ({ id: `tt0000001:1:${i + 1}`, season: 1, episode: i + 1, title: `Chapter ${i + 1}`, released: "2020-01-01T00:00:00.000Z" }));

test("EpisodeLayoutSwitch shows 2 options normally and adds Compact grid when allowGrid is true", async () => {
  const picked: EpisodeLayout[] = [];
  const { rerender } = await render(<EpisodeLayoutSwitch value="row" allowGrid={false} onChange={(next) => picked.push(next)} />);
  expect(document.querySelectorAll("[role='radio']").length).toBe(2);
  expect(document.querySelector("[aria-label='Compact grid']")).toBeNull();

  await rerender(<EpisodeLayoutSwitch value="row" allowGrid onChange={(next) => picked.push(next)} />);
  expect(document.querySelectorAll("[role='radio']").length).toBe(3);
  await click(document.querySelector<HTMLButtonElement>("[aria-label='Compact grid']")!);
  expect(picked).toEqual(["grid"]);
});

test("EpisodeGrid renders numbered tiles with up-next, watched, filler, filters, sort, and play callback", async () => {
  const episodes = sampleEpisodes(6);
  const progress = new Map<string, Progress>([
    ["tt0000001:1:1", { position: 1400, duration: 1440, watchedAt: 1 }],
    ["tt0000001:1:2", { position: 500, duration: 1440, watchedAt: 2 }],
  ]);
  const flags = new Map<number, EpisodeFlags>([[3, { filler: true, recap: false }], [4, { filler: false, recap: true }]]);
  const played: string[] = [];

  const { rerender } = await render(
    <EpisodeGrid episodes={episodes} totalCount={250} watchedTotal={1} progress={progress} upNextId="tt0000001:1:2" upNextNumber={2} flagFor={(v) => flags.get(v.episode)} onPlay={(v) => played.push(v.id)} />,
  );

  const tiles = () => [...document.querySelectorAll<HTMLButtonElement>(".dk-epg-tile")];
  expect(tiles().length).toBe(6);
  expect([tiles()[0]!.hasAttribute("data-watched"), tiles()[1]!.hasAttribute("data-up-next"), tiles()[1]!.hasAttribute("data-progress"), tiles()[2]!.hasAttribute("data-filler"), tiles()[2]!.querySelector(".dk-epg-tag"), tiles()[3]!.hasAttribute("data-recap"), tiles()[3]!.querySelector(".dk-epg-tag")?.textContent]).toEqual([true, true, true, true, null, true, "R"]);
  expect(document.querySelector(".dk-epg-legend")?.textContent).toContain("Watching");
  expect(document.querySelector(".dk-epg-legend")?.textContent).not.toContain("Up next");

  await click(tiles()[4]!);
  expect(played).toEqual(["tt0000001:1:5"]);

  await click(document.querySelector<HTMLButtonElement>("[aria-label='Hide filler episodes']")!);
  expect(tiles().length).toBe(5);
  expect(tiles().some((t) => t.hasAttribute("data-filler"))).toBe(false);

  await click(document.querySelector<HTMLButtonElement>("[aria-label='Hide watched episodes']")!);
  expect(tiles().length).toBe(4);

  await click(document.querySelector<HTMLButtonElement>("[aria-label='Sort descending']")!);
  expect(tiles()[0]!.textContent).toContain("6");

  await rerender(<EpisodeGrid episodes={episodes} totalCount={250} watchedTotal={1} progress={progress} upNextId="tt0000001:1:5" upNextNumber={5} onPlay={() => {}} />);
  expect(document.querySelector(".dk-epg-legend")?.textContent).toContain("Up next");
  expect(document.querySelector(".dk-epg-legend")?.textContent).not.toContain("Watching");
});
