import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { useTitleVerdict, useViewingLimit } from "../../src/lib/catalog";
import { keys, useCatalog } from "../../src/lib/net";
import { setPrefs } from "../../src/lib/settings/prefs";
import type { MetaPreview } from "../../src/lib/types";
import { makeQueryClient, renderWithQuery } from "./helpers";
import { render } from "./render";

afterEach(() => setPrefs({ viewingLimit: 0, viewingHideUnrated: false }, { quiet: true }));

const items: MetaPreview[] = [
  { id: "tt0000021", type: "movie", name: "Paper Kites", certification: "PG" },
  { id: "tt0000022", type: "movie", name: "Night Ferry", certification: "R" },
  { id: "tt0000023", type: "movie", name: "Unrated Reel" },
];
const Row = () => <ul>{useCatalog("movie", "popular").data?.map((m) => <li key={m.id}>{m.name}</li>)}</ul>;
const Page = ({ item, settled }: { item?: MetaPreview; settled: boolean }) => {
  const { limit, hideUnrated } = useViewingLimit();
  return <p data-limit={limit ?? "none"} data-unrated={hideUnrated}>{useTitleVerdict(item, settled)}</p>;
};

test("viewing limit filters shelves (preserving cache) and gates title pages", async () => {
  const qc = makeQueryClient([[keys.catalog("movie", "popular"), items]]);
  qc.setDefaultOptions({ queries: { staleTime: Infinity, retry: false } });
  const a = await renderWithQuery(<Row />, { qc });
  const names = () => [...a.container.querySelectorAll("li")].map((li) => li.textContent);
  expect(names()).toEqual(["Paper Kites", "Night Ferry", "Unrated Reel"]);
  await act(async () => setPrefs({ viewingLimit: 12 }, { quiet: true }));
  expect(names()).toEqual(["Paper Kites", "Unrated Reel"]);
  await act(async () => setPrefs({ viewingHideUnrated: true }, { quiet: true }));
  expect(names()).toEqual(["Paper Kites"]);
  expect(qc.getQueryData<MetaPreview[]>(keys.catalog("movie", "popular"))).toHaveLength(3);
  await a.unmount();

  await act(async () => setPrefs({ viewingLimit: 0, viewingHideUnrated: false }, { quiet: true }));
  const b = await render(<Page item={items[1]} settled={false} />);
  const p = () => b.container.querySelector("p")!;
  expect([p().textContent, p().dataset.limit]).toEqual(["show", "none"]);
  await act(async () => setPrefs({ viewingHideUnrated: true }, { quiet: true }));
  expect(p().dataset.unrated).toBe("false");
  await act(async () => setPrefs({ viewingLimit: 16 }, { quiet: true }));
  expect(p().textContent).toBe("wait");
  await b.unmount();

  expect((await render(<Page item={items[1]} settled />)).container.querySelector("p")!.textContent).toBe("hide");
});
