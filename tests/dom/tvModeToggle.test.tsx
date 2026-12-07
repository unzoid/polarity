import { afterEach, beforeEach, expect, test } from "bun:test";
import { act } from "react";
import { App } from "../../src/App";
import { ErrorBoundary } from "../../src/components/ui/ErrorBoundary";
import type { Account } from "../../src/lib/account";
import { keys } from "../../src/lib/net";
import { isSettingsOpen, openSettings, closeSettings } from "../../src/lib/settings";
import { isTvMode, setTvMode } from "../../src/tv/tvMode";
import { renderWithQuery } from "./helpers";
import { settle, unmountRendered } from "./render";

const guestAccount = {
  enabled: false,
  status: "guest",
  user: null,
  profile: null,
  profiles: [],
  profilesView: "pick",
  signOutBlocked: null,
  showSignIn: () => {},
  signOut: async () => {},
} as unknown as Account;

let prevInternals: unknown;
let prevEventInternals: unknown;

beforeEach(() => {
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __TAURI_EVENT_PLUGIN_INTERNALS__?: unknown };
  prevInternals = w.__TAURI_INTERNALS__;
  prevEventInternals = w.__TAURI_EVENT_PLUGIN_INTERNALS__;
  w.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback: () => 0,
    unregisterCallback: () => {},
    invoke: async (cmd: string) => {
      if (cmd === "plugin:window|is_fullscreen" || cmd === "plugin:window|is_minimized") return false;
      if (cmd === "list_addons" || cmd === "library" || cmd === "watch_history" || cmd === "continue_watching" || cmd === "downloads_list" || cmd === "playlists_list") return [];
      if (cmd === "settings") return { colorScheme: "light", startPage: "home", showCalendar: false };
      return null;
    },
  };
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
});

afterEach(async () => {
  closeSettings();
  setTvMode(false);
  await unmountRendered();
  const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __TAURI_EVENT_PLUGIN_INTERNALS__?: unknown };
  if (prevInternals === undefined) delete w.__TAURI_INTERNALS__;
  else w.__TAURI_INTERNALS__ = prevInternals;
  if (prevEventInternals === undefined) delete w.__TAURI_EVENT_PLUGIN_INTERNALS__;
  else w.__TAURI_EVENT_PLUGIN_INTERNALS__ = prevEventInternals;
});

test("toggling TV mode on and off in App preserves hook order without tripping ErrorBoundary and closes Settings", async () => {
  await renderWithQuery(
    <ErrorBoundary where="app">
      <App />
    </ErrorBoundary>,
    {
      account: guestAccount,
      seed: [[keys.settings, { colorScheme: "light", startPage: "home", showCalendar: false }]],
    },
  );

  await settle(() => !!document.querySelector(".dk.app"));
  expect(isTvMode()).toBe(false);
  expect(document.documentElement.dataset.scheme).toBe("light");

  // Opening Settings then entering TV mode closes Settings and switches cleanly to dark TV mode.
  await act(async () => openSettings("controls"));
  expect(isSettingsOpen()).toBe(true);

  await act(async () => setTvMode(true));
  await settle(() => !!document.querySelector(".app.tv"));
  expect(document.body.textContent).not.toContain("Something went wrong here.");
  expect(document.documentElement.dataset.tv).toBe("true");
  expect(document.documentElement.dataset.scheme).toBe("dark");
  expect(isSettingsOpen()).toBe(false);

  // Returning to Desktop mode restores light scheme without crashing or reopening Settings.
  await act(async () => setTvMode(false));
  await settle(() => !!document.querySelector(".dk.app"));
  expect(document.body.textContent).not.toContain("Something went wrong here.");
  expect(document.documentElement.dataset.tv).toBeUndefined();
  expect(document.documentElement.dataset.scheme).toBe("light");
  expect(isSettingsOpen()).toBe(false);
});
