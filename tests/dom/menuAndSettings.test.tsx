import { expect, test } from "bun:test";
import { useState } from "react";
import { SettingRow } from "../../src/components/settings/SettingRow";
import { MenuCheckItem, MenuItem, MenuPopup, MenuRoot, MenuTrigger } from "../../src/components/ui/Menu";
import { getPrefs } from "../../src/lib/settings/prefs";
import { dismissDepth } from "../../src/lib/ui/dismiss";
import { renderWithQuery } from "./helpers";
import { byText, click, press, render, tick } from "./render";

function TitleMenu({ onPick }: { onPick: (what: string) => void }) {
  const [watched, setWatched] = useState(false);
  return (
    <MenuRoot>
      <MenuTrigger>More</MenuTrigger>
      <MenuPopup aria-label="Title actions">
        <MenuItem onClick={() => onPick("library")}>Add to Library</MenuItem>
        <MenuItem disabled onClick={() => onPick("download")}>Download</MenuItem>
        <MenuCheckItem checked={watched} onCheckedChange={setWatched}>Watched</MenuCheckItem>
      </MenuPopup>
    </MenuRoot>
  );
}

test("Menu opens, handles disabled/check/action items, and Escape closes without leaking to app", async () => {
  const picked: string[] = [];
  const { container } = await render(<TitleMenu onPick={(w) => picked.push(w)} />);
  await click(byText(container, "button", "More"));
  await tick(20);
  const menu = document.querySelector("[role=menu]")!;
  expect([menu.getAttribute("aria-label"), menu.className]).toEqual(["Title actions", "menu menu-compact"]);
  const items = [...menu.querySelectorAll<HTMLElement>("[role^=menuitem]")];
  expect(items.map((i) => i.textContent)).toEqual(["Add to Library", "Download", "Watched"]);

  await click(items[1]);
  expect(picked).toEqual([]);
  await click(items[2]);
  await tick(20);
  expect(document.querySelector("[role=menuitemcheckbox]")!.getAttribute("aria-checked")).toBe("true");
  await click(document.querySelector("[role=menuitem]"));
  await tick(20);
  expect([picked, document.querySelector("[role=menu]")]).toEqual([["library"], null]);

  await click(byText(container, "button", "More"));
  await tick(20);
  let reachedApp = 0;
  const app = (e: KeyboardEvent) => e.key === "Escape" && !e.defaultPrevented && reachedApp++;
  window.addEventListener("keydown", app);
  try {
    await press("Escape", document.activeElement ?? document.querySelector("[role=menu]")!);
    await tick(20);
  } finally {
    window.removeEventListener("keydown", app);
  }
  expect([document.querySelector("[role=menu]"), dismissDepth(), reachedApp]).toEqual([null, 0, 0]);
});

test("SettingRow: a schema toggle draws its title and caption, and switching it stores the pref", async () => {
  const changed: unknown[] = [];
  const { container } = await renderWithQuery(<SettingRow id="swipeGestures" onChanged={(v) => changed.push(v)} />);
  const row = container.querySelector("[data-setting=swipeGestures]")!;
  expect(row.querySelector(".settings-row-title")!.textContent).toBe("Swipe gestures in the player");
  expect(row.querySelector(".settings-row-caption")!.textContent).toBe("Left for brightness, right for volume");
  const input = row.querySelector<HTMLInputElement>("input[role=switch]")!;
  expect(input.checked).toBe(true);
  await click(row);
  expect([input.checked, getPrefs().swipeGestures, changed]).toEqual([false, false, [false]]);
});
