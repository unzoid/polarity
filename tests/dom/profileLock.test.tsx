import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { AccountContext, type Account } from "../../src/lib/account/AccountProvider";
import type { Profile, ProfileLock } from "../../src/lib/account/backend";
import { hashPin } from "../../src/lib/account/pin";
import { triesOf } from "../../src/lib/account/pinTries";
import { endUnlocks, setActiveLock, setPinAsker, type PinAnswer, type PinRequest } from "../../src/lib/account/unlock";
import { useViewingLimit } from "../../src/lib/catalog/viewingLimit";
import { setPrefs } from "../../src/lib/settings/prefs";
import { PinFlow } from "../../src/components/profileLock/PinFlow";
import { ProfileLockRows } from "../../src/components/profileLock/ProfileLockRows";
import { ManageGate } from "../../src/components/profileLock/ManageGate";
import { LimitFromProfile } from "../../src/components/profileLock/LimitFromProfile";
import { ProfilesScreen } from "../../src/screens/account/ProfilesScreen";
import { byText, click, press, render, waitFor } from "./render";

const HASH = await hashPin("2468", { iterations: 1000 });
const p = (id: string, name: string, lock: Partial<ProfileLock> | null = {}): Profile =>
  ({ id, name, avatar: "fox", position: 0, ...(lock && { lock: { pin: null, viewingLimit: null, hideUnrated: false, ...lock } }) }) as Profile;
const parent = p("parent", "Dana", { pin: HASH });
const kid = p("kid", "Milo", { viewingLimit: 9 });

const withAccount = (actor: Profile | null, profiles: Profile[], node: React.ReactNode, calls: string[] = []) => {
  const setLock = async (id: string, patch: Partial<ProfileLock>) => void calls.push(`lock ${id} ${JSON.stringify(patch)}`);
  const acc = {
    profile: actor,
    profiles,
    lastProfileId: actor?.id ?? null,
    signOut: async () => {},
    chooseProfile: async (x: Profile) => void calls.push(`enter ${x.id}`),
    guardContext: () => ({ actor, profiles, reauth: null, setLock }),
    setProfileLock: setLock,
  } as unknown as Account;
  return render(<AccountContext.Provider value={acc}>{node}</AccountContext.Provider>);
};
const SET_PIN_ROW = "Profile LockAdd a 4-digit PIN to this profile";
const digits = async (root: ParentNode, pin: string) => { for (const d of pin) await click(byText(root, "button", d)); };

afterEach(() => {
  localStorage.removeItem("polar.pinTries");
  endUnlocks();
  setActiveLock(null);
  setPrefs({ viewingLimit: 0, viewingHideUnrated: false }, { quiet: true });
});

test("PIN prompt: wrong PIN clears, keyboard types right PIN, lockout stops keys, multiple parents pick whose PIN", async () => {
  const answers: PinAnswer[] = [];
  const a = await render(<PinFlow request={{ kind: "check", title: "Enter Dana's PIN", profiles: [parent] }} onDone={(x) => answers.push(x)} />);
  await digits(a.container, "1111");
  await waitFor(() => a.container.querySelector("[role=alert]")?.textContent === "That PIN isn't right.");
  expect(a.container.querySelector("[role=alert]")!.textContent).toBe("That PIN isn't right.");
  expect(a.container.querySelectorAll(".pin-dot[data-filled]")).toHaveLength(0);
  for (const d of "2468") await press(d, window);
  await waitFor(() => answers.length > 0);
  expect(answers).toEqual([{ profile: "parent", pin: "2468" }]);
  await a.unmount();

  const other = p("other", "Sam", { pin: HASH });
  answers.length = 0;
  const b = await render(<PinFlow request={{ kind: "check", title: "Enter a parent's PIN", profiles: [parent, other] }} onDone={(x) => answers.push(x)} />);
  expect(b.container.textContent).toContain("Whose PIN?");
  await click(byText(b.container, "button", "Sam"));
  await digits(b.container, "2468");
  await waitFor(() => answers.length > 0);
  expect(answers).toEqual([{ profile: "other", pin: "2468" }]);
  await b.unmount();

  const c = await render(<PinFlow request={{ kind: "check", title: "PIN", profiles: [parent] }} onDone={() => {}} />);
  for (let i = 0; i < 3; i++) {
    await digits(c.container, "0000");
    if (i < 2) {
      await waitFor(() => triesOf("parent").fails === i + 1 && !byText(c.container, "button", "5").hasAttribute("disabled"));
    } else {
      await waitFor(() => /Too many wrong PINs/.test(c.container.querySelector("[role=alert]")?.textContent ?? ""));
    }
  }
  expect(c.container.querySelector("[role=alert]")!.textContent).toMatch(/^Too many wrong PINs\. Try again in 30 seconds\.$/);
  expect(byText(c.container, "button", "5").hasAttribute("disabled")).toBe(true);
});

test("new PIN: typed twice; a mismatch starts again", async () => {
  const answers: PinAnswer[] = [];
  const view = await render(<PinFlow request={{ kind: "new", title: "A PIN for Dana" }} onDone={(a) => answers.push(a)} />);
  await digits(view.container, "1357");
  expect(view.container.textContent).toContain("Enter it again.");
  await digits(view.container, "1358");
  expect(view.container.textContent).toContain("Those didn't match. Start again.");
  await digits(view.container, "1357");
  await digits(view.container, "1357");
  expect(answers).toEqual([{ pin: "1357" }]);
});

test("edit sheet: warns without parent PIN, hashes new PIN, and handles server without PINs", async () => {
  const other = p("other", "Sam");
  const a = await withAccount(other, [other, kid], <ProfileLockRows profile={kid} />);
  expect(byText(a.container, "button", SET_PIN_ROW)).toBeTruthy();
  for (const s of ["Viewing Restrictions", "Hide titles rated above 9", "Also hide titles without a rating", "Without a PIN on your own profile, anyone can switch away from this profile and change its limit."])
    expect(a.container.textContent).toContain(s);
  expect(byText(a.container, "button", "Set a PIN for Sam")).toBeTruthy();
  await a.unmount();

  const calls: string[] = [];
  const asked: PinRequest[] = [];
  const undo = setPinAsker(async (r) => (asked.push(r), { pin: "9753" }));
  try {
    const b = await withAccount(parent, [parent, kid], <ProfileLockRows profile={kid} />, calls);
    await click(byText(b.container, "button", SET_PIN_ROW));
    await waitFor(() => calls.length > 0);
    expect(asked.map((r) => r.kind)).toEqual(["new"]);
    expect(calls[0]).toStartWith("lock kid ");
    expect(calls[0]).toContain("pbkdf2-sha256$600000$");
    expect(calls[0]).not.toContain("9753");
    await b.unmount();
  } finally {
    undo();
  }

  const old = p("old", "Old", null);
  const c = await withAccount(old, [old], <ProfileLockRows profile={old} />);
  expect(c.container.textContent).toBe("A PIN and a viewing limit aren't available on this account server yet.");
});

test("restricted profile requires parent PIN for Manage Profiles, locked profile entry, and ManageGate", async () => {
  const asked: PinRequest[] = [];
  const calls: string[] = [];
  let answer: PinAnswer = null;
  const undo = setPinAsker(async (r) => (asked.push(r), answer));
  try {
    const a = await withAccount(kid, [parent, kid], <ProfilesScreen />, calls);
    await click(byText(a.container, "button", "Manage Profiles"));
    await waitFor(() => asked.length > 0);
    expect(asked[0]).toMatchObject({ kind: "check", title: "Enter Dana's PIN", profiles: [parent] });
    expect(a.container.querySelector("h1")!.textContent).toBe("Who's watching?");

    await click(a.container.querySelector('[aria-label="Dana"]'));
    await waitFor(() => asked.length > 1);
    expect(calls).toEqual([]);
    answer = { profile: "parent", pin: "2468" };
    await click(a.container.querySelector('[aria-label="Dana"]'));
    await waitFor(() => calls.length > 0);
    expect(calls).toEqual(["enter parent"]);
    await a.unmount();

    const b = await withAccount(kid, [parent, kid], <ManageGate><p>Account rows</p></ManageGate>);
    expect(b.container.textContent).not.toContain("Account rows");
    expect(b.container.textContent).toContain("This profile has a viewing limit");
    await click(byText(b.container, "button", "Unlock"));
    await waitFor(() => b.container.textContent?.includes("Account rows"));
    expect(b.container.textContent).toContain("Account rows");
  } finally {
    undo();
  }
});

test("the profile's own limit wins over the Browsing setting, which then reads 'Set in the profile'", async () => {
  const Limit = () => {
    const { limit, hideUnrated } = useViewingLimit();
    return <p data-unrated={hideUnrated}>{limit ?? "none"}</p>;
  };
  await act(async () => setPrefs({ viewingLimit: 16 }, { quiet: true }));
  const { container } = await render(<><Limit /><LimitFromProfile /></>);
  expect(container.querySelector("p")!.textContent).toBe("16");
  await act(async () => setActiveLock({ pin: null, viewingLimit: 9, hideUnrated: true }));
  expect(container.querySelector("p")!.textContent).toBe("9");
  expect(container.querySelector("p")!.dataset.unrated).toBe("true");
  expect(container.textContent).toContain("Set in the profile");
  await act(async () => setActiveLock(null));
  expect(container.querySelector("p")!.textContent).toBe("16");
});
