import { storeLocal } from "../errors";
import { isRecord, strings, storedJson } from "../parse";
import { isMac, MOD } from "../platform/device";
import { createStore } from "../store";
import { settingsChanged } from "./changes";

export type ActionGroup = "player" | "app";

const ACTION_SPECS = [
  ["playPause", "Play / pause", "player", ["Space", "k"]], ["seekBack", "Skip back", "player", ["ArrowLeft", "j"]],
  ["seekForward", "Skip forward", "player", ["ArrowRight", "l"]], ["frameBack", "Back one frame", "player", [","]],
  ["frameForward", "Forward one frame", "player", ["."]], ["volumeUp", "Volume up", "player", ["ArrowUp"]],
  ["volumeDown", "Volume down", "player", ["ArrowDown"]], ["mute", "Mute", "player", ["m"]],
  ["fullscreen", "Fullscreen", "player", ["f"]], ["pinWindow", "Pin window on top", "player", ["p"]],
  ["miniPlayer", "Picture in Picture", "player", ["i"]], ["fill", "Crop mode", "player", ["z"]],
  ["skip", "Skip intro / recap", "player", ["s"]], ["nextEpisode", "Next episode", "player", ["n"]],
  ["tracks", "Subtitles & audio", "player", ["c"]], ["episodes", "Episodes", "player", ["e"]],
  ["sources", "Sources", "player", ["o"]], ["speed", "Playback speed", "player", ["r"]],
  ["screenshot", "Save a screenshot", "player", [`${MOD}+s`]], ["toggleTv", "Switch TV / desktop mode", "app", ["F10"]],
  ["search", "Search", "app", ["/", `${MOD}+k`]], ["openFile", "Open file", "app", [`${MOD}+o`]],
] as const;

export type Action = (typeof ACTION_SPECS)[number][0];
export const ACTIONS: { id: Action; label: string; group: ActionGroup }[] = ACTION_SPECS.map(([id, label, group]) => ({ id, label, group }));
export const GROUPS: { id: ActionGroup; label: string }[] = [{ id: "player", label: "Player" }, { id: "app", label: "App" }];
export const DEFAULT_BINDINGS = Object.fromEntries(ACTION_SPECS.map(([id, , , keys]) => [id, [...keys]])) as Record<Action, string[]>;
export const RESERVED = new Set(["Escape", "Tab", "Enter", "Backspace"]);
export const MAX_BINDINGS = 2;

const STORAGE = "polar.keybinds";
const swapMod = (combo: string, from: string, to: string) =>
  combo.split("+").map((k, i, all) => (i < all.length - 1 && k === from ? to : k)).join("+");

export const toPortable = (combo: string, mod = MOD) => swapMod(combo, mod, "Mod");
export const fromPortable = (combo: string, mod = MOD) => swapMod(combo, "Mod", mod);

export function readBindings(v: unknown): Partial<Record<Action, string[]>> {
  if (!isRecord(v)) return {};
  return Object.fromEntries(
    Object.entries(v)
      .filter(([a, c]) => a in DEFAULT_BINDINGS && Array.isArray(c))
      .map(([a, c]) => [a, strings(c).slice(0, MAX_BINDINGS).map((k) => fromPortable(k))]),
  );
}

const store = createStore<Record<Action, string[]>>({ ...DEFAULT_BINDINGS, ...readBindings(storedJson(localStorage, STORAGE)) });

export const bindingOverrides = (): Partial<Record<Action, string[]>> =>
  Object.fromEntries(
    Object.entries(store.get())
      .filter(([a, combos]) => combos.join() !== DEFAULT_BINDINGS[a as Action].join())
      .map(([a, combos]) => [a, combos.map((k) => toPortable(k))]),
  );

function commit(next: Record<Action, string[]>, { quiet = false } = {}) {
  store.set(next);
  storeLocal(STORAGE, JSON.stringify(bindingOverrides()));
  if (!quiet) settingsChanged();
}

export const applyBindingOverrides = (overrides: unknown) => commit({ ...DEFAULT_BINDINGS, ...readBindings(overrides) }, { quiet: true });
export const useBindings = store.use;

export function bind(action: Action, index: number, combo: string): Action | null {
  let stolenFrom: Action | null = null;
  const next = { ...store.get() };
  for (const a of Object.keys(next) as Action[]) {
    if (a !== action && next[a].includes(combo)) {
      next[a] = next[a].filter((c) => c !== combo);
      stolenFrom = a;
    }
  }
  const own = next[action].filter((c) => c !== combo);
  own.splice(Math.min(index, own.length), index < own.length ? 1 : 0, combo);
  next[action] = own.slice(0, MAX_BINDINGS);
  commit(next);
  return stolenFrom;
}

export const unbind = (action: Action, index: number) =>
  commit({ ...store.get(), [action]: store.get()[action].filter((_, i) => i !== index) });
export const resetBindings = (action?: Action) =>
  commit(action ? { ...store.get(), [action]: DEFAULT_BINDINGS[action] } : { ...DEFAULT_BINDINGS });

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "AltGraph", "CapsLock"]);

export function comboOf(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">): string | null {
  if (MODIFIER_KEYS.has(e.key)) return null;
  const key = e.key === " " ? "Space" : e.key.length === 1 ? e.key.toLowerCase() : e.key;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && key.length > 1 && "Shift", e.metaKey && "Meta"];
  return [...mods.filter(Boolean), key].join("+");
}

export function actionFor(e: KeyboardEvent, group?: ActionGroup): Action | null {
  const combo = comboOf(e);
  if (!combo) return null;
  const bindings = store.get();
  return ACTIONS.find((a) => (!group || a.group === group) && bindings[a.id].includes(combo))?.id ?? null;
}

export function keyEventFor(action: Action): KeyboardEventInit | null {
  const combo = store.get()[action][0];
  if (!combo) return null;
  const parts = combo.split("+"), key = parts.pop()!;
  return {
    key: key === "Space" ? " " : key,
    ctrlKey: parts.includes("Ctrl"), altKey: parts.includes("Alt"), shiftKey: parts.includes("Shift"), metaKey: parts.includes("Meta"),
  };
}

const KEY_LABELS: Record<string, string> = {
  ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", Space: "Space", " ": "Space",
  ...(isMac ? { Meta: "⌘", Alt: "⌥", Shift: "⇧", Ctrl: "⌃" } : { Meta: "Win" }),
};

export const comboLabel = (combo: string): string[] =>
  combo.split("+").map((k) => KEY_LABELS[k] ?? (k.length === 1 ? k.toUpperCase() : k));
export const shortcutText = (action: Action) => {
  const combo = store.get()[action][0];
  return combo ? comboLabel(combo).join("+") : null;
};
export const withShortcut = (label: string, action: Action) => {
  const s = shortcutText(action);
  return s ? `${label} (${s})` : label;
};
