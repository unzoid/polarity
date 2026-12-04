import { afterAll, expect, test } from "bun:test";
import { act } from "react";
import { LetterboxdImport } from "../../src/components/settings/LetterboxdImport";
import type { LibraryItem, MetaPreview, Progress } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, stubTauriInvoke, tick } from "./render";

const WATCHED = `Date,Name,Year,Letterboxd URI\n2024-03-01,The Lantern Keepers,2001,https://boxd.example.com/a1\n2024-03-02,Twin Harbours,1999,https://boxd.example.com/a2\n`;
const WATCHLIST = `Date,Name,Year,Letterboxd URI\n2023-12-24,Paper Moons,1953,https://boxd.example.com/w1\n`;
const RATINGS = `Date,Name,Year,Letterboxd URI,Rating\n2024-03-01,The Lantern Keepers,2001,https://boxd.example.com/a1,4\n`;
const CATALOG: MetaPreview[] = [
  { id: "tt0000001", type: "movie", name: "The Lantern Keepers", releaseInfo: "2001" },
  { id: "tt0000002", type: "movie", name: "Twin Harbours", releaseInfo: "1999" },
  { id: "tt0000003", type: "movie", name: "Twin Harbours", releaseInfo: "1999" },
  { id: "tt0000004", type: "movie", name: "Paper Moons", releaseInfo: "1953" },
];

const imported: { library: LibraryItem[]; progress: Progress[] }[] = [];
const restoreInvoke = stubTauriInvoke(async (cmd, args) => {
  if (cmd === "search_movies") {
    const q = String(args.query).toLowerCase();
    return CATALOG.filter((m) => m.name.toLowerCase().includes(q) && (args.year == null || m.releaseInfo === String(args.year)));
  }
  if (cmd === "library_import") {
    imported.push(args);
    return { library: args.library.length, progress: args.progress.length };
  }
  return null;
});
afterAll(() => restoreInvoke());

test("Letterboxd import: films found by title and year are imported, ambiguous ones left to pick, ratings skipped (#87)", async () => {
  const { container } = await renderWithQuery(<LetterboxdImport />);
  const input = container.querySelector<HTMLInputElement>("input[type=file]")!;
  Object.defineProperty(input, "files", {
    value: [new File([WATCHED], "watched.csv", { type: "text/csv" }), new File([WATCHLIST], "watchlist.csv"), new File([RATINGS], "ratings.csv")],
    configurable: true,
  });
  await act(async () => void input.dispatchEvent(new Event("change", { bubbles: true })));
  await tick(30);

  expect(byText(container, ".settings-row-title", "Watchlist").nextElementSibling?.textContent).toBe("1 film, added to your library");
  expect(byText(container, ".settings-row-title", "Watched").nextElementSibling?.textContent).toBe("2 films, marked watched");
  expect(container.textContent).toContain("Ratings aren't imported");
  await click(byText(container, ".settings-row-title", "Find and import 3 films").parentElement!.parentElement!.querySelector("button"));
  await tick(30);

  expect(imported).toHaveLength(1);
  expect([imported[0].library.map((i) => i.id), imported[0].progress.map((p) => p.metaId)]).toEqual([["tt0000004"], ["tt0000001"]]);
  expect(container.textContent).toContain("Found 2 films: added 1 film to your library and marked 1 film watched. 1 film to pick below.");

  const row = byText(container, ".settings-row-title", "Twin Harbours (1999)").closest(".settings-pick")!;
  const choices = [...row.querySelectorAll(".settings-pick-choices button")];
  expect(choices.map((b) => b.textContent)).toEqual(["Twin Harbours (1999)", "Twin Harbours (1999)"]);
  await click(choices[1]);
  await tick(30);
  expect(imported[1].progress.map((p) => p.metaId)).toEqual(["tt0000003"]);
  expect(container.querySelector(".settings-pick")).toBeNull();
  expect(container.textContent).toContain("marked 2 films watched");
});
