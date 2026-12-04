import { afterEach, beforeEach, expect, test } from "bun:test";
import { act, useMemo, useState } from "react";
import { AccountContext, type Account } from "../../src/lib/account/AccountProvider";
import type { AccountUser, Authenticator } from "../../src/lib/account/backend";
import { accountSecurity, markSignedInByDevice, secondStepFor, tidyCode } from "../../src/lib/account/twoStep";
import { FAKE_EMAIL_CODE, FAKE_TWO_STEP_CODE, fakeAccount, resetFakeSecurity } from "../../src/lib/platform/fake/account";
import { AccountSecurityCard } from "../../src/components/settings/AccountSecurity";
import { useExpanded } from "../../src/components/settings/rows";
import { TwoStepScreen } from "../../src/screens/account/TwoStepScreen";
import { renderWithQuery } from "./helpers";
import { byText, click, tick, typeInput } from "./render";

let account: Account;
function App({ start }: { start: AccountUser | null }) {
  const [user, setUser] = useState<AccountUser | null>(start);
  const [twoStep, setTwoStep] = useState<Authenticator[] | null>(null);
  const security = useMemo(() => accountSecurity(fakeAccount, (u) => setUser(u)), []);
  account = {
    enabled: true, status: user ? "ready" : "signed-out", user, profiles: [], profile: null, twoStep, security,
    async verifyCode(email: string, code: string) {
      const u = await fakeAccount.auth.verifyCode(email, code);
      const second = await secondStepFor(fakeAccount, u);
      if (second) setTwoStep(second);
      else setUser(u);
    },
    async verifyTwoStep(id: string, code: string) {
      const u = await fakeAccount.twoStep.verify(id, tidyCode(code));
      setTwoStep(null);
      setUser(u);
    },
    async cancelTwoStep() {
      setTwoStep(null);
      await fakeAccount.auth.signOut();
    },
  } as unknown as Account;
  const expand = useExpanded();
  return (
    <AccountContext.Provider value={account}>
      {account.twoStep ? <TwoStepScreen /> : account.user ? <AccountSecurityCard expand={expand} /> : <p>Signed out</p>}
      {account.user && <p data-testid="who">Signed in as {account.user.email}</p>}
    </AccountContext.Provider>
  );
}

const mount = (start: AccountUser | null) => renderWithQuery(<App start={start} />);
const field = (label: string) => {
  const el = document.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`);
  if (!el) throw new Error(`no field "${label}"`);
  return el;
};
async function submit(label: string, value: string, button: string) {
  const input = field(label);
  await typeInput(input, value);
  await click(byText(input.closest("form")!, "button", button));
  await tick(20);
}
const text = () => document.body.textContent ?? "";
const row = (title: string) => [...document.querySelectorAll<HTMLElement>(".settings-row-button")].find((b) => b.textContent?.includes(title))!;
const alerts = () => [...document.querySelectorAll(".settings-error, [role=alert]")].map((e) => e.textContent).join(" ");
const signedIn = () => fakeAccount.auth.current() as Promise<AccountUser>;
const addAuth = async () => {
  const s = await fakeAccount.twoStep.add();
  await fakeAccount.twoStep.confirmAdd(s.id, FAKE_TWO_STEP_CODE);
};

async function turnOn() {
  await click(row("Two-step sign-in"));
  await tick(20);
  expect(row("Two-step sign-in").textContent).toContain("Off");
  expect(text()).toContain("There are no recovery codes.");
  await click(byText(document.body, "button", "Turn On"));
  await tick(20);
}

beforeEach(() => resetFakeSecurity());
afterEach(() => resetFakeSecurity());

test("Turning two-step sign-in on: QR code and key, wrong code refused, right one turns it on", async () => {
  await mount({ ...(await signedIn()) });
  await turnOn();
  const qr = document.querySelector<HTMLImageElement>("img.settings-qr")!;
  expect(qr.getAttribute("src")!.startsWith("data:image/svg+xml")).toBe(true);
  expect(qr.getAttribute("alt")).toBe("QR code for your authenticator app");
  expect(text()).toContain("FAKE SECR ETXX XXXX");

  await submit("Code from the authenticator app", "000000", "Confirm");
  expect(alerts()).toContain("That code is wrong");
  expect(await fakeAccount.twoStep.list()).toEqual([]);

  await submit("Code from the authenticator app", FAKE_TWO_STEP_CODE, "Confirm");
  expect(text()).toContain("Two-step sign-in is on.");
  expect(row("Two-step sign-in").textContent).toContain("On");
  expect((await fakeAccount.twoStep.list()).length).toBe(1);
});

test("A backup authenticator asks for a code from the first one before its QR code", async () => {
  await mount({ ...(await signedIn()) });
  await turnOn();
  await submit("Code from the authenticator app", FAKE_TWO_STEP_CODE, "Confirm");
  await click(byText(document.body, "button", "Add a Backup Authenticator"));
  await tick(20);
  expect(document.querySelector("img.settings-qr")).toBeNull();
  await submit("Code from the authenticator app", "111111", "Continue");
  expect(alerts()).toContain("That code is wrong");
  await submit("Code from the authenticator app", FAKE_TWO_STEP_CODE, "Continue");
  expect(document.querySelector("img.settings-qr")).not.toBeNull();
  await submit("Code from the authenticator app", FAKE_TWO_STEP_CODE, "Confirm");
  expect(text()).toContain("Backup authenticator added.");
  expect((await fakeAccount.twoStep.list()).map((a) => a.name)).toEqual(["Authenticator 1", "Authenticator 2"]);
});

test("Turning it off asks for a code first; a wrong one leaves it on", async () => {
  await addAuth();
  await mount({ ...(await signedIn()) });
  await click(row("Two-step sign-in"));
  await tick(20);
  await click(byText(document.body, ".settings-expand-form button", "Turn Off"));
  await tick(20);
  await submit("Code from the authenticator app", "999999", "Turn Off");
  expect(alerts()).toContain("That code is wrong");
  expect((await fakeAccount.twoStep.list()).length).toBe(1);
  await submit("Code from the authenticator app", FAKE_TWO_STEP_CODE, "Turn Off");
  expect(text()).toContain("Two-step sign-in is off.");
  expect(row("Two-step sign-in").textContent).toContain("Off");
  expect(await fakeAccount.twoStep.list()).toEqual([]);
});

test("Signing in with two-step on: no user until authenticator code, wrong code, switch authenticator; back drops session", async () => {
  await addAuth();
  await addAuth();
  await fakeAccount.auth.signOut();
  const a = await mount(null);
  await act(() => account.verifyCode("robin@example.com", "123456"));
  await tick(20);
  expect(byText(document.body, "h1", "Two-Step Sign-In")).toBeTruthy();
  expect(account.user).toBeNull();
  expect(document.querySelector("[data-testid=who]")).toBeNull();
  expect(text()).toContain("Authenticator 1");

  await typeInput(field("Authenticator code"), "000000");
  await tick(20);
  expect(document.querySelector(".si-wrong")?.textContent).toContain("incorrect");
  expect(account.user).toBeNull();

  await click(byText(document.body, "button", "Use another authenticator"));
  await click(byText(document.body, "button", "Authenticator 2"));
  expect(text()).toContain("Authenticator 2");
  await typeInput(field("Authenticator code"), FAKE_TWO_STEP_CODE);
  await tick(20);
  expect(document.querySelector("[data-testid=who]")!.textContent).toBe("Signed in as robin@example.com");
  await a.unmount();

  await fakeAccount.auth.signOut();
  await mount(null);
  await act(() => account.verifyCode("robin@example.com", "123456"));
  await tick(20);
  await click(document.querySelector<HTMLElement>('button[aria-label="Back to sign in"]')!);
  await tick(20);
  expect(text()).toContain("Signed out");
  expect(await fakeAccount.auth.current()).toBeNull();
});

test("A device signed in by another device's approval asks for no authenticator code", async () => {
  await addAuth();
  const u = await fakeAccount.tvSignIn.finish("TOKEN");
  expect((await fakeAccount.twoStep.pending()).length).toBe(1);
  expect(await secondStepFor(fakeAccount, u)).not.toBeNull();
  markSignedInByDevice(u.id);
  expect(await secondStepFor(fakeAccount, u)).toBeNull();
});

test("Changing the email: validation, waiting for both codes, and persisting pending state across mounts", async () => {
  const a = await mount({ ...(await signedIn()) });
  await click(row("Email address"));
  await tick(20);
  expect(row("Email address").textContent).toContain("robin@example.com");

  for (const [addr, err] of [
    ["robin@example.com", "That's already your email address."],
    ["not an address", "Enter a valid email address."],
    ["taken@example.com", "already used by another account"],
  ]) {
    await submit("New email address", addr, "Change");
    expect(alerts()).toContain(err);
  }

  await submit("New email address", "New@Example.com", "Change");
  expect(text()).toContain("Check new@example.com to confirm");
  expect(row("Email address").textContent).toContain("Waiting for confirmation of new@example.com");
  expect(account.user!.email).toBe("robin@example.com");

  await submit("Code sent to new@example.com", "111111", "Confirm");
  expect(alerts()).toContain("That code is wrong or has expired.");
  await submit("Code sent to new@example.com", FAKE_EMAIL_CODE, "Confirm");
  expect(text()).toContain("Now enter the code sent to robin@example.com");
  expect(account.user!.email).toBe("robin@example.com");

  await submit("Code sent to robin@example.com", FAKE_EMAIL_CODE, "Confirm");
  expect(text()).toContain("Your email address is now new@example.com.");
  expect(account.user!.email).toBe("new@example.com");
  expect(row("Email address").textContent).toContain("new@example.com");
  expect(document.querySelector("[data-testid=who]")!.textContent).toBe("Signed in as new@example.com");
  await a.unmount();

  resetFakeSecurity();
  await fakeAccount.auth.changeEmail("later@example.com");
  await mount({ ...(await signedIn()) });
  expect(row("Email address").textContent).toContain("Waiting for confirmation of later@example.com");
  await click(row("Email address"));
  await tick(20);
  expect(field("Code sent to later@example.com")).toBeTruthy();
  await click(byText(document.body, "button", "Use Another Address"));
  expect(field("New email address")).toBeTruthy();
});
