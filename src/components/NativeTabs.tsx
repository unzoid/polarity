import { useEffect, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { nativeTabsAvailable, onNativeTab, setNativeTabs, type NativeTabsState } from "../lib/platform";
import { useRouter } from "../lib/router";
import { nativeTabsState, tabRoute, type NavLink } from "../lib/navTabs";
import { useSettingsOverlay } from "../lib/settings";
import { dismissDepth, onDismissDepth } from "../lib/ui";
import { warnFailed } from "../lib/errors";
import { useSettings } from "../lib/net";
import { resolveScheme, useSystemPrefersLight } from "../lib/theme";

/**
 * On iOS the sections are iOS's own tab bar (lib/platform/nativeTabs.ts), kept in step with the router both ways:
 * a tab picked there opens its section (picking the current one again goes back to its top, as on iOS), and Back,
 * deep links and watch parties move the bar with them. `links` are the sections alone, at most five on an iPhone
 * (lib/navTabs.ts): Search and the Calendar stay buttons in the top bar. The web-drawn tabs hide (shell.css).
 * Elsewhere nothing.
 */
function nativeTabsKey(state: NativeTabsState): string {
  let out = `${state.selected ?? ""}|${state.hidden ? 1 : 0}|${state.covered ? 1 : 0}|${state.scheme ?? ""}`;
  for (let i = 0; i < state.tabs.length; i++) {
    const t = state.tabs[i];
    out += `|${t.id}:${t.title}:${t.icon}`;
  }
  return out;
}

/**
 * Bridge component for `NavBar` and shells: on non-iOS platforms (`nativeTabsAvailable === false`), returns
 * `null` immediately with zero hook subscriptions and zero per-render work.
 */
export function NativeTabsBridge({ links, sheetOpen = false }: { links: NavLink[]; sheetOpen?: boolean }) {
  if (!nativeTabsAvailable) return null;
  return <NativeTabsInner links={links} sheetOpen={sheetOpen} />;
}

function NativeTabsInner({ links, sheetOpen }: { links: NavLink[]; sheetOpen: boolean }) {
  useNativeTabs(links, sheetOpen);
  return null;
}

export function useNativeTabs(links: NavLink[], sheetOpen = false) {
  const { stack, tab } = useRouter();
  // `sheetOpen`: the phone shell's title sheet, which covers the bar as Settings does.
  const overlayOpen = useSettingsOverlay().open;
  const settingsOpen = overlayOpen || sheetOpen;
  const layers = useSyncExternalStore(onDismissDepth, dismissDepth);
  // Only a title sheet alone fades the bar (NativeTabsState.covered); Settings and other layers still hide it, since
  // their trays sit on the bottom safe area, which a faded bar would still take.
  const fade = sheetOpen && !overlayOpen && layers === 0;
  // Drawn in the app's scheme: on a light page iOS's dark bar stood out (it would follow the system's otherwise).
  const { data: settings } = useSettings();
  const prefersLight = useSystemPrefersLight();

  // Skip state assembly and serialization completely on non-iOS platforms.
  const state = nativeTabsAvailable
    ? { ...nativeTabsState(links, stack, settingsOpen || layers > 0, fade), scheme: resolveScheme(settings?.colorScheme, prefersLight) }
    : null;
  const key = state ? nativeTabsKey(state) : "";

  const latest = useRef({ links, tab, state });
  latest.current = { links, tab, state };

  useEffect(() => {
    if (!nativeTabsAvailable) return;
    const root = document.documentElement;
    root.dataset.nativeTabs = "true";
    let unlisten: (() => void) | undefined;
    let gone = false;
    void onNativeTab((id) => {
      const route = tabRoute(latest.current.links, id);
      if (route) latest.current.tab(route);
    }).then((u) => (gone ? u() : (unlisten = u)));
    // Leaving this shell takes the bar away with it.
    return () => {
      gone = true;
      unlisten?.();
      delete root.dataset.nativeTabs;
      setNativeTabs({ tabs: [], selected: null, hidden: true }).catch(warnFailed("native tab bar"));
    };
  }, []);

  useEffect(() => {
    const next = latest.current.state;
    if (nativeTabsAvailable && next) setNativeTabs(next).catch(warnFailed("native tab bar"));
  }, [key]);

  const playing = nativeTabsAvailable && stack[stack.length - 1].route.name === "player";
  useHeldTabBarInset(nativeTabsAvailable && !playing && !fade && (settingsOpen || layers > 0));
}

/** How long the bar takes to come back, and a little to spare, before the held tab bar inset is let go again. */
const BAR_BACK_MS = 700;

/**
 * While a sheet covers the screen, iOS's tab bar hides, and with it goes the part of the bottom safe area it took.
 * Hold only `--tabbar-h` (used by underlying tab pages' bottom scroll padding) rather than `--safe-bottom`, so
 * `--safe-bottom` stays live `env(safe-area-inset-bottom)` for overlays, floating trays, and the video player.
 */
function useHeldTabBarInset(covered: boolean) {
  useLayoutEffect(() => {
    if (!covered) return;
    const root = document.documentElement;
    if (root.dataset.fakeNativeBar !== undefined) return;
    if (!root.style.getPropertyValue("--tabbar-h")) {
      const probe = document.createElement("div");
      probe.style.cssText = "position:fixed;visibility:hidden;padding-bottom:env(safe-area-inset-bottom,0px)";
      document.body.append(probe);
      root.style.setProperty("--tabbar-h", getComputedStyle(probe).paddingBottom);
      probe.remove();
    }
    clearTimeout(letGo);
    return () => {
      letGo = window.setTimeout(() => root.style.removeProperty("--tabbar-h"), BAR_BACK_MS);
    };
  }, [covered]);
}
let letGo = 0;
