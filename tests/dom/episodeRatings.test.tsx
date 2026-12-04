import { expect, test } from "bun:test";
import { act } from "react";
import { EpisodeRatings } from "../../src/components/title/EpisodeRatings";
import { EpisodeRatingsViews, smoothPath, spacedLabels } from "../../src/components/title/EpisodeRatingsViews";
import { ratingGrid } from "../../src/lib/library/episodeRatings";
import type { Video } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { click, press, render } from "./render";

const ep = (season: number, episode: number, rating?: string, released?: string): Video => ({
  id: `tt0000000:${season}:${episode}`, title: `Made-up Episode ${episode}`, season, episode, rating, released,
});
const show = [ep(1, 1, "7.1"), ep(1, 2, "8.0"), ep(1, 3, "9.2"), ep(2, 1, "6.4"), ep(2, 2), ep(2, 3, "8.8"), ep(2, 4, "8.1", "2999-01-01T00:00:00Z")];

test("table layout, averages, keyboard roving tabindex, and hiding when too few rated", async () => {
  const opened: string[] = [];
  const { container } = await renderWithQuery(<EpisodeRatings videos={show} onOpen={(v) => opened.push(v.id)} />);
  const table = container.querySelector("table")!;
  expect(container.querySelector("h2")?.textContent).toBe("Episode Ratings");
  expect([...table.querySelectorAll("thead th[scope=col]")].map((th) => th.textContent)).toEqual(["Episode", "S1Season 1", "S2Season 2"]);
  const rows = [...table.querySelectorAll("tbody tr")];
  expect(rows.map((r) => r.querySelector("th[scope=row]")?.textContent)).toEqual(["E1Episode 1", "E2Episode 2", "E3Episode 3", "E4Episode 4"]);
  const cells = (r: Element) => [...r.querySelectorAll("td")].map((td) => td.textContent);
  expect(cells(rows[0])).toEqual(["7.1", "6.4"]);
  expect(cells(rows[1])).toEqual(["8.0", "–"]);
  expect(cells(rows[3])).toEqual(["", "·Season 2, episode 4, Made-up Episode 4, not out yet"]);
  expect(cells(table.querySelector("tfoot tr")!)).toEqual(["8.1", "7.8"]);
  expect(table.querySelector("button[aria-label^='Season 2, episode 2, Made-up Episode 2, no rating']")).not.toBeNull();
  expect(rows[2].querySelectorAll("td")[0].getAttribute("data-step")).toBe("5");

  const stops = [...container.querySelectorAll<HTMLButtonElement>("button")].filter((b) => b.tabIndex === 0);
  expect(stops.length).toBe(1);
  await act(async () => stops[0].focus());
  for (const [key, want] of [["ArrowDown", "8.0"], ["End", "9.2"], ["ArrowRight", "8.8"], ["ArrowDown", "8.8"]]) {
    await press(key);
    expect(document.activeElement?.textContent).toBe(want);
  }
  expect((document.activeElement as HTMLButtonElement).tabIndex).toBe(0);
  await click(document.activeElement);
  expect(opened).toEqual(["tt0000000:2:3"]);

  const few = await renderWithQuery(<EpisodeRatings videos={[ep(1, 1, "8"), ep(1, 2, "8"), ep(1, 3)]} onOpen={() => {}} />);
  expect(few.container.innerHTML).toBe("");
});

test("dialog views (Wrapped, Episode List, Timeline) and TV remote timeline navigation", async () => {
  const grid = ratingGrid(show, (v) => v.released === undefined);
  const opened: string[] = [];
  const tv = await render(<EpisodeRatingsViews grid={grid} onOpen={(v) => opened.push(v.id)} tv />);
  await click([...tv.container.querySelectorAll<HTMLElement>("[role=radio]")].find((b) => b.textContent === "Timeline")!);
  const plot = tv.container.querySelector<HTMLElement>(".ratings-timeline-plot")!;
  expect(plot.tabIndex).toBe(0);
  await act(async () => plot.focus());
  expect(plot.getAttribute("aria-valuenow")).toBe("1");
  await press("ArrowRight", plot);
  await press("ArrowRight", plot);
  expect(plot.getAttribute("aria-valuenow")).toBe("3");
  expect(plot.getAttribute("aria-valuetext")).toContain("S1 E3");
  for (let i = 0; i < 5; i++) await press("ArrowLeft", plot);
  expect(plot.getAttribute("aria-valuenow")).toBe("1");
  await press("Enter", plot);
  expect(opened).toEqual(["tt0000000:1:1"]);
  await tv.unmount();

  opened.length = 0;
  const { container } = await render(<EpisodeRatingsViews grid={grid} onOpen={(v) => opened.push(v.id)} />);
  const pick = (name: string) => click([...container.querySelectorAll<HTMLElement>("[role=radio], button")].find((b) => b.textContent === name)!);
  await pick("Wrapped");
  expect(container.querySelectorAll(".ratings-tile").length).toBe(6);
  await click(container.querySelector(".ratings-tile"));
  expect(opened).toEqual(["tt0000000:1:1"]);
  await pick("Episode List");
  expect(container.querySelector(".ratings-list-head")?.textContent).toContain("Season 1");
  expect(container.querySelectorAll(".ratings-list-row").length).toBe(3);
  await pick("Timeline");
  expect(container.querySelectorAll(".ratings-timeline-mark").length).toBe(5);
  expect(container.querySelector(".ratings-timeline-trendline")).not.toBeNull();
});

test("timeline label spacing and non-overshooting smooth curve", () => {
  expect(spacedLabels([40, 120, 200, 210, 220, 240, 250, 290], 34)).toEqual([true, true, true, false, false, true, false, true]);
  const yValues = [...smoothPath([0, 10, 20, 30], [100, 40, 40, 100]).matchAll(/-?\d+(?:\.\d+)?/g)].map((m) => Number(m[0])).filter((_, i) => i % 2 === 1);
  expect(Math.min(...yValues)).toBeGreaterThanOrEqual(40);
  expect(Math.max(...yValues)).toBeLessThanOrEqual(100);
});
