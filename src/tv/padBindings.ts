import { storeLocal } from "../lib/errors";
import { t, type PlainKey } from "../lib/i18n";
import { createStore } from "../lib/store";

export type PadButton = "a" | "b" | "x" | "y" | "lb" | "rb" | "view" | "menu";
export const PAD_BUTTONS: PadButton[] = ["a", "b", "x", "y", "lb", "rb", "menu", "view"];

export type NavAction = "select" | "back" | "options" | "search" | "prevTab" | "nextTab" | "menu" | "none";
export type PlayerPadAction =
  | "playPause" | "back" | "tracks" | "episodes" | "sources" | "speed"
  | "skipOrNext" | "skip" | "nextEpisode" | "mute" | "fullscreen" | "fill" | "none";

const navAct = (id: NavAction, key: PlainKey): { id: NavAction; readonly label: string } => {
  const entry = { id } as { id: NavAction; label: string };
  Object.defineProperty(entry, "label", { enumerable: true, get: () => t(key) });
  return entry;
};

const playerAct = (id: PlayerPadAction, key: PlainKey): { id: PlayerPadAction; readonly label: string } => {
  const entry = { id } as { id: PlayerPadAction; label: string };
  Object.defineProperty(entry, "label", { enumerable: true, get: () => t(key) });
  return entry;
};

export const NAV_ACTIONS: { id: NavAction; readonly label: string }[] = [
  navAct("select", "nav.tv.hintSelect"),
  navAct("back", "nav.back"),
  navAct("options", "settings.controller.action.options"),
  navAct("search", "nav.search"),
  navAct("prevTab", "settings.controller.action.prevTab"),
  navAct("nextTab", "settings.controller.action.nextTab"),
  navAct("menu", "nav.tv.menu"),
  navAct("none", "settings.controller.action.none"),
];

export const PLAYER_ACTIONS: { id: PlayerPadAction; readonly label: string }[] = [
  playerAct("playPause", "settings.controls.keybind.playPause"),
  playerAct("back", "nav.back"),
  playerAct("tracks", "settings.controls.keybind.tracks"),
  playerAct("episodes", "detail.episodes"),
  playerAct("sources", "player.sources"),
  playerAct("speed", "player.speed"),
  playerAct("skipOrNext", "settings.controller.action.skipOrNext"),
  playerAct("skip", "settings.controls.keybind.skip"),
  playerAct("nextEpisode", "player.nextEpisode"),
  playerAct("mute", "player.mute"),
  playerAct("fullscreen", "player.fullscreen"),
  playerAct("fill", "settings.controller.action.cropAll"),
  playerAct("none", "settings.controller.action.none"),
];

export const REQUIRED = { nav: new Set<NavAction>(["select", "back"]), player: new Set<PlayerPadAction>(["back"]) };

export interface PadBindings { nav: Record<PadButton, NavAction>; player: Record<PadButton, PlayerPadAction>; }
export type Layout = keyof PadBindings;

export const DEFAULT_PAD_BINDINGS: PadBindings = {
  nav: { a: "select", b: "back", x: "options", y: "search", lb: "prevTab", rb: "nextTab", view: "menu", menu: "menu" },
  player: { a: "playPause", b: "back", x: "tracks", y: "episodes", lb: "sources", rb: "skipOrNext", view: "speed", menu: "playPause" },
};

const STORAGE = "polar.padBindings";
const NAV_IDS = new Set(NAV_ACTIONS.map((a) => a.id));
const PLAYER_IDS = new Set(PLAYER_ACTIONS.map((a) => a.id));

function load(): PadBindings {
  const out: PadBindings = { nav: { ...DEFAULT_PAD_BINDINGS.nav }, player: { ...DEFAULT_PAD_BINDINGS.player } };
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE) ?? "{}") as Partial<Record<Layout, Record<string, string>>>;
    for (const b of PAD_BUTTONS) {
      const n = saved.nav?.[b];
      if (n && NAV_IDS.has(n as NavAction)) out.nav[b] = n as NavAction;
      const p = saved.player?.[b];
      if (p && PLAYER_IDS.has(p as PlayerPadAction)) out.player[b] = p as PlayerPadAction;
    }
  } catch {}
  for (const layout of ["nav", "player"] as const) {
    const values = Object.values(out[layout]) as string[];
    if ([...REQUIRED[layout]].some((r) => !values.includes(r))) out[layout] = { ...DEFAULT_PAD_BINDINGS[layout] } as never;
  }
  return out;
}

const store = createStore(load());
const commit = (next: PadBindings) => { storeLocal(STORAGE, JSON.stringify(next)); store.set(next); };

export const getPadBindings = store.get;
export const usePadBindings = store.use;

const holder = (map: Record<PadButton, string>, button: PadButton, action: string) =>
  action === "none" ? undefined : PAD_BUTTONS.find((b) => b !== button && map[b] === action);

export function canBind<L extends Layout>(b: PadBindings, layout: L, button: PadButton, action: PadBindings[L][PadButton]) {
  const map = b[layout] as Record<PadButton, string>;
  const old = map[button];
  if (old === action || !(REQUIRED[layout] as Set<string>).has(old)) return true;
  return !!holder(map, button, old) || !!holder(map, button, action);
}

export function setPadBinding<L extends Layout>(layout: L, button: PadButton, action: PadBindings[L][PadButton]): PadButton | null {
  const cur = store.get();
  if (!canBind(cur, layout, button, action)) return null;
  const map = { ...cur[layout] } as Record<PadButton, string>;
  const old = map[button];
  if (old === action) return null;
  const other = holder(map, button, action);
  map[button] = action;
  if (other) map[other] = old;
  commit({ ...cur, [layout]: map });
  return other ?? null;
}

export const resetPadBindings = (layout?: Layout) =>
  commit(layout ? { ...store.get(), [layout]: { ...DEFAULT_PAD_BINDINGS[layout] } } : { nav: { ...DEFAULT_PAD_BINDINGS.nav }, player: { ...DEFAULT_PAD_BINDINGS.player } });

export const padBindingsCustomized = (b: PadBindings, layout: Layout) =>
  PAD_BUTTONS.some((k) => b[layout][k] !== DEFAULT_PAD_BINDINGS[layout][k]);

export function buttonFor<L extends Layout>(b: PadBindings, layout: L, ...actions: PadBindings[L][PadButton][]): PadButton | undefined {
  for (const a of actions) {
    const hit = PAD_BUTTONS.find((k) => b[layout][k] === a);
    if (hit) return hit;
  }
  return undefined;
}
