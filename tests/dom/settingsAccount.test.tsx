import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { SettingsOverlay } from "../../src/components/SettingsOverlay";
import type { Account } from "../../src/lib/account/AccountProvider";
import { closeSettings, openSettings } from "../../src/lib/settings/overlay";
import { renderWithQuery } from "./helpers";
import { byText, click, tick, typeInput } from "./render";

const account = {
  enabled: true, status: "ready", user: { id: "u1", email: "ada@example.com" },
  profile: { id: "p1", name: "Wizard", avatar: "fox" }, profiles: [{ id: "p1", name: "Wizard", avatar: "fox" }],
  showSignIn: () => {}, signOut: async () => {},
} as unknown as Account;

afterEach(() => closeSettings());
const dialog = () => document.querySelector<HTMLElement>(".t3s")!;
const pageName = () => dialog().querySelector(".t3s-crumb-page")!.textContent;
const profileButton = () => byText(dialog().querySelector(".t3s-sidebar-foot")!, "button", "Wizard");
const reopen = async (page?: string) => {
  await act(async () => closeSettings());
  await tick(20);
  await act(async () => openSettings(page));
  await tick(20);
};

test("Settings sidebar omits Account; profile button opens Account, reopen remembers last non-Account page, and search finds Account (#340)", async () => {
  await renderWithQuery(<SettingsOverlay />, { account });
  await reopen();
  const sections = [...dialog().querySelectorAll(".t3s-groups .t3s-nav-item")].map((b) => b.textContent?.trim());
  expect(sections).toContain("Playback");
  expect(sections).not.toContain("Account");
  expect(profileButton().getAttribute("aria-current")).toBeNull();

  await click(profileButton());
  expect([pageName(), profileButton().getAttribute("aria-current"), profileButton().dataset.active]).toEqual(["Account", "page", "true"]);
  await click(byText(dialog(), ".t3s-groups .t3s-nav-item", "Appearance"));
  expect(profileButton().getAttribute("aria-current")).toBeNull();

  await reopen("account");
  expect(pageName()).toBe("Account");
  await reopen();
  expect(pageName()).toBe("Playback");
  await click(byText(dialog(), ".t3s-groups .t3s-nav-item", "Appearance"));
  await reopen();
  expect(pageName()).toBe("Appearance");
  await click(profileButton());
  await reopen();
  expect(pageName()).toBe("Playback");

  const field = dialog().querySelector<HTMLInputElement>(".t3s-search input")!;
  let found = false;
  for (const q of ["profile", "passphrase", "sign out", "account"]) {
    await typeInput(field, q);
    const hit = [...dialog().querySelectorAll<HTMLElement>(".t3s-result")].find((r) => r.querySelector(".t3s-result-page")?.textContent === "Account");
    if (!hit) continue;
    await click(hit);
    expect(pageName()).toBe("Account");
    found = true;
    break;
  }
  expect(found).toBe(true);
});
