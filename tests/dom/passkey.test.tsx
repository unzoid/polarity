import { afterEach, beforeEach, expect, test } from "bun:test";
import { act, useMemo, useState } from "react";
import { AccountContext, type Account } from "../../src/lib/account/AccountProvider";
import type { AccountUser } from "../../src/lib/account/backend";
import { accountSecurity } from "../../src/lib/account/twoStep";
import { fakeAccount, resetFakeSecurity, setFakePasskeysSupported } from "../../src/lib/platform/fake/account";
import { AccountSecurityCard } from "../../src/components/settings/AccountSecurity";
import { useExpanded } from "../../src/components/settings/rows";
import { AuthScreen } from "../../src/screens/account/AuthScreen";
import { renderWithQuery } from "./helpers";
import { byText, click, tick, typeInput } from "./render";

let account: Account;
function App() {
  const [user, setUser] = useState<AccountUser | null>(null);
  const [promptUser, setPromptUser] = useState<AccountUser | null>(null);
  const security = useMemo(() => accountSecurity(fakeAccount, (u) => setUser(u)), []);
  account = {
    enabled: true, status: user ? "ready" : "signed-out", user, profiles: [], profile: null,
    canCancelSignIn: false, twoStep: null, passkeysSupported: fakeAccount.passkeys.supported(), passkeyPrompt: !!promptUser, security,
    sendCode: (email: string) => fakeAccount.auth.sendCode(email),
    async verifyCode(email: string, code: string) {
      const u = await fakeAccount.auth.verifyCode(email, code);
      if (fakeAccount.passkeys.supported() && (await fakeAccount.passkeys.list()).length === 0) return setPromptUser(u);
      setUser(u);
    },
    signInWithPasskey: async () => setUser(await fakeAccount.passkeys.signIn()),
    addPasskey: async () => {
      const u = promptUser!;
      await fakeAccount.passkeys.register("Mac");
      setPromptUser(null);
      setUser(u);
    },
    skipPasskeySetup: async () => {
      const u = promptUser!;
      setPromptUser(null);
      setUser(u);
    },
    continueAsGuest() {},
    cancelSignIn() {},
    resume: async () => {},
    signOut: async () => {
      await fakeAccount.auth.signOut();
      setUser(null);
    },
  } as unknown as Account;
  const expand = useExpanded();
  return (
    <AccountContext.Provider value={account}>
      {account.user ? <><p data-testid="who">Signed in as {account.user.email}</p><AccountSecurityCard expand={expand} /></> : <AuthScreen />}
    </AccountContext.Provider>
  );
}

const mount = () => renderWithQuery(<App />);
async function until<T>(check: () => T | null | undefined | false, what: string): Promise<T> {
  for (let i = 0; i < 60; i++) {
    const v = check();
    if (v) return v;
    await tick(30);
  }
  throw new Error(`never: ${what}`);
}
const text = () => document.body.textContent ?? "";

beforeEach(() => resetFakeSecurity());
afterEach(() => resetFakeSecurity());

test("signing in without a passkey prompts Setup Passkey; adding registers it and lets passkey sign-in work", async () => {
  await mount();
  await typeInput(document.querySelector<HTMLInputElement>('input[aria-label="Email address"]')!, "robin@example.com");
  await click(await until(() => [...document.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Continue"), "Continue button"));
  await typeInput(await until(() => document.querySelector<HTMLInputElement>('input[aria-label="Verification code"]'), "Verification code field"), "123456");

  await until(() => [...document.querySelectorAll("h1")].find((h) => h.textContent?.trim() === "Setup Passkey"), "Setup Passkey heading");
  for (const s of ["Login Faster", "Enhanced Security", "Multi-Device Support"]) expect(text()).toContain(s);
  expect(account.user).toBeNull();

  await click(byText(document.body, "button", "Add Passkey"));
  await until(() => document.querySelector("[data-testid=who]")?.textContent === "Signed in as robin@example.com", "signed in");
  expect((await fakeAccount.passkeys.list()).length).toBe(1);

  const passkeysRow = await until(() => [...document.querySelectorAll<HTMLElement>(".settings-row-button")].find((b) => b.textContent?.includes("1 saved")), "Passkeys row");
  await click(passkeysRow);
  await tick(30);
  expect(text()).toContain("Mac");

  await act(() => account.signOut());
  await click(await until(() => [...document.querySelectorAll("button")].find((b) => b.textContent?.includes("Sign In with Passkey")), "Sign In with Passkey"));
  await until(() => document.querySelector("[data-testid=who]")?.textContent === "Signed in as robin@example.com", "signed in via passkey");
});

test("Skip for now dismisses Setup Passkey; unsupported device skips it completely", async () => {
  const a = await mount();
  await act(() => account.verifyCode("robin@example.com", "123456"));
  await until(() => [...document.querySelectorAll("h1")].find((h) => h.textContent?.trim() === "Setup Passkey"), "Setup Passkey heading");
  await click(byText(document.body, "button", "Skip for now"));
  await until(() => document.querySelector("[data-testid=who]")?.textContent === "Signed in as robin@example.com", "signed in after skip");
  expect((await fakeAccount.passkeys.list()).length).toBe(0);
  await a.unmount();

  resetFakeSecurity();
  setFakePasskeysSupported(false);
  await mount();
  expect([...document.querySelectorAll("button")].some((b) => b.textContent?.includes("Sign In with Passkey"))).toBe(false);
  await act(() => account.verifyCode("robin@example.com", "123456"));
  await tick(30);
  expect(document.querySelector("[data-testid=who]")?.textContent).toBe("Signed in as robin@example.com");
});
