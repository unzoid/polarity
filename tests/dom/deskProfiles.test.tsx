import { afterEach, beforeEach, expect, test } from "bun:test";
import { act } from "react";
import { ProfileButton, Profiles } from "../../src/desk/Profiles";
import { startAccountBackend, type Account, type AccountBackend } from "../../src/lib/account";
import { friends, setFriendsOpen } from "../../src/lib/friends";
import { closePartySurface, setJoinPartyOpen } from "../../src/lib/party";
import { renderWithQuery } from "./helpers";
import { byText, click, press, settle } from "./render";

const me = { id: "p1", name: "Wizard", avatar: "fox" };
const other = { id: "p2", name: "Alex", avatar: "cat" };
const account = {
  enabled: true,
  status: "ready",
  user: { id: "u1", email: "ada@example.com" },
  profile: me,
  profiles: [me, other],
  chooseProfile: async () => {},
  switchProfile: () => {},
  showSignIn: () => {},
  signOut: async () => {},
} as unknown as Account;

let currentCode = "3ZJDDX5L";
let newCodeCalls = 0;

const fakeBackend = {
  friends: {
    settings: async () => ({ code: currentCode, showOnline: true, showWatching: true, allowJoin: true }),
    on: async () => ({ code: currentCode, showOnline: true, showWatching: true, allowJoin: true }),
    defaultOn: async () => ({ code: currentCode, showOnline: true, showWatching: true, allowJoin: true }),
    off: async () => {},
    resetCode: async () => {
      newCodeCalls += 1;
      currentCode = "NEW1CODE";
      return currentCode;
    },
    setPrivacy: async () => {},
    list: async () => [{ id: "f1", name: "Lalo", avatar: "dog", state: "accepted" as const, incoming: false }],
    request: async () => "sent" as const,
    respond: async () => {},
    remove: async () => {},
    block: async () => {},
    unblock: async () => {},
    invite: async () => {},
    connect: () => ({ track: () => {}, follow: () => {}, close: () => {} }),
  },
} as unknown as AccountBackend;

let prevFakeShell: string | undefined;

beforeEach(async () => {
  currentCode = "3ZJDDX5L";
  newCodeCalls = 0;
  prevFakeShell = process.env.VITE_POLAR_FAKE_SHELL;
  process.env.VITE_POLAR_FAKE_SHELL = "1";
  (globalThis as { __polarFakeAccount?: AccountBackend | null }).__polarFakeAccount = fakeBackend;
  await startAccountBackend();
  await act(async () => {
    friends.start(me.id);
  });
  await settle(() => friends.get().checked);
});

afterEach(async () => {
  await act(async () => {
    setFriendsOpen(false);
    setJoinPartyOpen(false);
    closePartySurface("friends");
    closePartySurface("join");
    friends.start(null);
  });
  (globalThis as { __polarFakeAccount?: AccountBackend | null }).__polarFakeAccount = null;
  await startAccountBackend();
  delete (globalThis as { __polarFakeAccount?: AccountBackend | null }).__polarFakeAccount;
  if (prevFakeShell === undefined) delete process.env.VITE_POLAR_FAKE_SHELL;
  else process.env.VITE_POLAR_FAKE_SHELL = prevFakeShell;
});

const pop = () => document.querySelector<HTMLElement>(".dk-profiles");
const viewOf = () => pop()?.querySelector<HTMLElement>(".dk-profiles-view")?.dataset.view;

test("Join Watch Party and Friends open inside Desk Profiles instead of legacy ProfileMenu, and Back/Escape return to the Desk list", async () => {
  await renderWithQuery(
    <>
      <ProfileButton />
      <Profiles />
    </>,
    { account, router: true },
  );

  // No hidden legacy ProfileMenu is mounted at all.
  expect(document.querySelector(".dk-profile-legacy")).toBeNull();
  expect(document.querySelector(".navbar-profile")).toBeNull();

  const btn = document.querySelector<HTMLButtonElement>(".dk-profile-btn")!;
  await click(btn);
  await settle(() => !!pop());
  expect(viewOf()).toBe("list");
  expect(document.querySelector(".profile-pop")).toBeNull();
  expect(btn.getAttribute("aria-expanded")).toBe("true");

  // Join Watch Party pushes in-place inside .dk-profiles.
  await click(byText(pop()!, "button", "Join Watch Party"));
  await settle(() => viewOf() === "join" && !!pop()?.querySelector('input[aria-label="Party code"]'));
  expect(document.querySelector(".profile-pop")).toBeNull();
  expect(pop()!.querySelector(".dk-profiles-subtitle")?.textContent).toBe("Join a Watch Party");
  expect(pop()!.querySelector('input[aria-label="Video link"]')).not.toBeNull();
  expect(btn.getAttribute("aria-expanded")).toBe("true");

  // Back returns to the new Desk profile menu (not the old ProfileMenu).
  await click(pop()!.querySelector('button[aria-label="Back"]'));
  await settle(() => viewOf() === "list");
  expect(document.querySelector(".profile-pop")).toBeNull();
  expect(byText(pop()!, "button", "App Settings")).toBeTruthy();
  expect(byText(pop()!, "button", "Manage Profiles")).toBeTruthy();

  // Friends pushes in-place inside .dk-profiles and shows the friend code + list.
  await click(byText(pop()!, "button", "Friends"));
  await settle(() => viewOf() === "friends" && !!pop()?.querySelector(".friends-code"));
  expect(document.querySelector(".profile-pop")).toBeNull();
  expect(pop()!.querySelector(".dk-profiles-subtitle")?.textContent).toBe("Friends");
  expect(pop()!.textContent).toContain("3ZJD-DX5L");
  expect(pop()!.textContent).toContain("Lalo");

  // Friend code options menu runs inside .dk-profiles without dismissing the popover.
  const optsBtn = pop()!.querySelector<HTMLButtonElement>('button[aria-label="Friend code options"]')!;
  await click(optsBtn);
  await settle(() => !!document.querySelector(".menu"));
  await click(byText(document.querySelector(".menu")!, ".menu-item", "New Code (the old one stops working)"));
  await settle(() => newCodeCalls === 1 && pop()?.textContent?.includes("NEW1-CODE"));
  expect(viewOf()).toBe("friends");

  // Escape in a sub-view returns to the Desk list; Escape on the list closes the popover.
  await press("Escape", pop()!);
  await settle(() => viewOf() === "list");
  expect(pop()).not.toBeNull();
  await press("Escape", pop()!);
  await settle(() => !pop());
  expect(btn.getAttribute("aria-expanded")).toBe("false");
});

test("external setFriendsOpen(true) opens Friends directly in Desk Profiles and Back reaches the Desk list", async () => {
  await renderWithQuery(
    <>
      <ProfileButton />
      <Profiles />
    </>,
    { account, router: true },
  );

  await act(async () => setFriendsOpen(true));
  await settle(() => viewOf() === "friends" && !!pop()?.querySelector(".friends-code"));
  expect(document.querySelector(".profile-pop")).toBeNull();

  await click(pop()!.querySelector('button[aria-label="Back"]'));
  await settle(() => viewOf() === "list");
  expect(byText(pop()!, "button", "App Settings")).toBeTruthy();

  await press("Escape", pop()!);
  await settle(() => !pop());
});
