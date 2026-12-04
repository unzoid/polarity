import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { AddonsPage } from "../../src/screens/settings/AddonsPage";
import { forgetSettings, type Account } from "../../src/lib/account";
import { api } from "../../src/lib/api";
import { keys } from "../../src/lib/net";
import type { InstalledAddon } from "../../src/lib/types";
import { renderWithQuery } from "./helpers";
import { byText, click, typeInput } from "./render";

// #195: a keyed add-on link warns before syncing readable unless a passphrase or guest mode is active.
const signedIn = { status: "ready", profile: { id: "p1", name: "Ada" }, profiles: [], enabled: true } as unknown as Account;
const keyed = "https://addon.example.com/a8Fk2LmQ9xZ3pR7tY1wB/manifest.json";
const plainLink = "https://addon.example.com/manifest.json";
const real = api.installAddon;
let installed: string[] = [];

afterEach(() => {
  api.installAddon = real;
  forgetSettings("p1");
});

async function page(account: Account) {
  installed = [];
  api.installAddon = async (url: string) => {
    installed.push(url);
    return { manifestUrl: url, manifest: { id: url, name: "Example", version: "1.0.0", resources: [], types: [] } } as unknown as InstalledAddon;
  };
  return renderWithQuery(<AddonsPage />, { seed: [[keys.addons, []]], account });
}

async function submit(container: HTMLElement, url: string) {
  const input = container.querySelector<HTMLInputElement>('input[placeholder="https://…/manifest.json"]')!;
  await typeInput(input, url);
  await act(async () => void input.form!.requestSubmit());
}

test("keyed link waits for Save Anyway, Cancel aborts, and Set a Passphrase seals first", async () => {
  const a = await page(signedIn);
  await submit(a.container, keyed);
  const warning = a.container.querySelector(".settings-key-warning");
  expect(warning?.textContent).toContain("This add-on link contains a key. It will be stored on your account unencrypted.");
  expect(warning?.textContent).toContain("Anyone with access to the account server could read it.");
  expect(installed).toEqual([]);
  await click(byText(a.container, "button", "Cancel"));
  expect([installed, a.container.querySelector(".settings-key-warning")]).toEqual([[], null]);

  await submit(a.container, keyed);
  await click(byText(a.container, "button", "Save Anyway"));
  expect([installed, a.container.querySelector(".settings-key-warning")]).toEqual([[keyed], null]);
  await a.unmount();

  const b = await page(signedIn);
  await submit(b.container, keyed);
  await click(byText(b.container, "button", "Set a Passphrase"));
  await typeInput(b.container.querySelector<HTMLInputElement>('input[aria-label="Passphrase"]')!, "correct horse");
  await click(byText(b.container, "button", "Set and Save"));
  expect(installed).toEqual([keyed]);
  expect(JSON.parse(localStorage.getItem("polar.sync.p1")!).lock).toMatchObject({ passphrase: "correct horse", pending: "set" });
});

test("no warning for a link without a key, with a passphrase, or as a guest", async () => {
  for (const [acc, url, prep] of [
    [signedIn, plainLink, () => {}],
    [signedIn, keyed, () => localStorage.setItem("polar.secretsPassphrase.p1", JSON.stringify({ passphrase: "correct horse" }))],
    [{ ...signedIn, status: "guest", profile: null } as unknown as Account, keyed, () => localStorage.clear()],
  ] as const) {
    prep();
    const { container, unmount } = await page(acc);
    await submit(container, url);
    expect([installed, container.querySelector(".settings-key-warning")]).toEqual([[url], null]);
    await unmount();
  }
});
