// Signing in a TV by its QR code (#133).
import { expect, test } from "bun:test";
import { act } from "react";
import { SettingsOverlay } from "../../src/components/SettingsOverlay";
import type { TvSignInRequest, TvWaitResult } from "../../src/lib/account";
import { AccountContext, type Account } from "../../src/lib/account/AccountProvider";
import { offerTvCode, takeTvCode } from "../../src/lib/account/tvSignInLink";
import { tvSignInLink } from "../../src/lib/deepLink/deepLink";
import { closeSettings, openSettings } from "../../src/lib/settings/overlay";
import { AuthScreen } from "../../src/screens/account/AuthScreen";
import { QR_QUIET, qrModules } from "../../src/screens/account/TvSignInQr";
import { renderWithQuery } from "./helpers";
import { byText, click, render, tick, waitFor } from "./render";

test("the code screen shows a QR code for the code it shows, and a new code redraws it", async () => {
  const codes = ["HJKMNPQR", "23456789"];
  const ends: ((end: TvWaitResult) => void)[] = [];
  const account = {
    enabled: true, status: "signed-out", canCancelSignIn: true, cancelSignIn: () => {}, continueAsGuest: () => {},
    tvSignIn: {
      start: async (): Promise<TvSignInRequest> => ({ code: codes.shift()!, poll: "xxx", expiresAt: Date.now() + 600_000 }),
      wait: () => new Promise<TvWaitResult>((r) => ends.push(r)),
    },
  } as unknown as Account;
  const { container } = await render(<AccountContext.Provider value={account}><AuthScreen /></AccountContext.Provider>);
  await click(byText(container, "button", "Sign In with Another Device"));
  const shown = () => container.querySelector(".auth-device-code")?.textContent ?? "";
  const qr = () => container.querySelector<SVGElement>(".auth-device-qr svg");
  await waitFor(() => shown() === "HJKM-NPQR" && !!qr(), 100, 30);

  const check = (code: string, as: string) => {
    const svg = qr()!;
    const modules = qrModules(tvSignInLink(code));
    expect(svg.getAttribute("role")).toBe("img");
    expect(svg.getAttribute("aria-label")).toContain(as);
    expect(svg.dataset.link).toBe(tvSignInLink(code));
    expect(svg.getAttribute("viewBox")).toBe(`0 0 ${modules.length} ${modules.length}`);
    expect(svg.querySelector("rect")!.getAttribute("fill")).toBe("#fff");
    expect(svg.querySelector("path")!.getAttribute("d")!.match(/M/g)!.length).toBe(modules.flat().filter(Boolean).length);
  };
  check("HJKMNPQR", "HJKM-NPQR");
  expect(container.textContent).toContain("Settings → Account → Sign in a TV");

  await act(async () => ends[0]("expired"));
  await waitFor(() => !qr(), 100, 30);
  await click(byText(document.body, "button", "Get a New Code"));
  await waitFor(() => shown() === "2345-6789" && !!qr(), 100, 30);
  check("23456789", "2345-6789");
});

test("a QR code's modules: a quiet zone all round and the three finder patterns inside it", () => {
  const modules = qrModules(tvSignInLink("HJKMNPQR"));
  const n = modules.length;
  expect((n - QR_QUIET * 2 - 17) % 4).toBe(0);
  expect(modules.every((row) => row.length === n)).toBe(true);
  for (let i = 0; i < n; i++)
    for (let q = 0; q < QR_QUIET; q++)
      expect(modules[q][i] || modules[n - 1 - q][i] || modules[i][q] || modules[i][n - 1 - q]).toBe(false);
  for (const [top, left] of [[QR_QUIET, QR_QUIET], [QR_QUIET, n - QR_QUIET - 7], [n - QR_QUIET - 7, QR_QUIET]])
    for (let y = 0; y < 7; y++)
      for (let x = 0; x < 7; x++)
        expect(modules[top + y][left + x]).toBe(y === 0 || y === 6 || x === 0 || x === 6 || (y >= 2 && y <= 4 && x >= 2 && x <= 4));
  expect(qrModules(tvSignInLink("23456789"))).not.toEqual(modules);
});

test("a code from a link opens on the question; nothing is answered until the person does", async () => {
  takeTvCode();
  const [answered, looked]: [unknown[], string[]] = [[], []];
  const account = {
    enabled: true, status: "ready", user: { id: "u1", email: "ada@example.com" },
    profile: { id: "p1", name: "Wizard", avatar: "fox" }, profiles: [{ id: "p1", name: "Wizard", avatar: "fox" }],
    showSignIn: () => {}, signOut: async () => {},
    tvSignIn: { look: async (c: string) => (looked.push(c), "Android TV"), answer: async (c: string, ok: boolean) => void answered.push([c, ok]) },
  } as unknown as Account;
  try {
    await renderWithQuery(<SettingsOverlay />, { account });
    offerTvCode("HJKMNPQR");
    await act(async () => openSettings("account"));
    await waitFor(() => document.body.textContent?.includes("Sign in on Android TV?"), 100, 30);
    expect([looked, answered]).toEqual([["HJKMNPQR"], []]);
    await click(byText(document.body, "button", "Approve"));
    await tick(30);
    expect(answered).toEqual([["HJKMNPQR", true]]);
  } finally {
    closeSettings();
  }
});
