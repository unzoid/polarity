import { storeLocal } from "../errors";
import { useSyncExternalStore } from "react";
import { settingsChanged } from "./changes";
import { isRecord, strings, storedJson } from "../parse";
import { isMac, MOD } from "../platform/device";

/**
 * Keyboard shortcuts, rebindable in Settings → Controls. A binding is a combo
 * string like "k", "ArrowLeft", "Space" or "Ctrl+Shift+T"; each action has up
 * to two. Saved locally and synced with the profile (account/settingsSync.ts).
 *
 * A controller drives the same actions: gamepad.ts presses an action's first
 * key, so rebinding never strands a controller button.
 */
export type Action =
  | "playPause"
  | "seekBack"
  | "seekForward"
  | "frameBack"
  | "frameForward"
  | "volumeUp"
  | "volumeDown"
  | "mute"
  | "fullscreen"
  | "pinWindow"
  | "miniPlayer"
  | "fill"
  | "skip"
  | "nextEpisode"
  | "tracks"
  | "episodes"
  | "sources"
  | "speed"
  | "screenshot"
  | "toggleTv"
  | "search"
  | "openFile";

export type ActionGroup = "player" | "app";

export const ACTIONS: { id: Action; label: string; group: ActionGroup }[] = [
  { id: "playPause", label: "Play / pause", group: "player" },
  { id: "seekBack", label: "Skip back", group: "player" },
  { id: "seekForward", label: "Skip forward", group: "player" },
  { id: "frameBack", label: "Back one frame", group: "player" },
  { id: "frameForward", label: "Forward one frame", group: "player" },
  { id: "volumeUp", label: "Volume up", group: "player" },
  { id: "volumeDown", label: "Volume down", group: "player" },
  { id: "mute", label: "Mute", group: "player" },
  { id: "fullscreen", label: "Fullscreen", group: "player" },
  { id: "pinWindow", label: "Pin window on top", group: "player" },
  { id: "miniPlayer", label: "Picture in Picture", group: "player" },
  { id: "fill", label: "Crop mode", group: "player" },
  { id: "skip", label: "Skip intro / recap", group: "player" },
  { id: "nextEpisode", label: "Next episode", group: "player" },
  { id: "tracks", label: "Subtitles & audio", group: "player" },
  { id: "episodes", label: "Episodes", group: "player" },
  { id: "sources", label: "Sources", group: "player" },
  { id: "speed", label: "Playback speed", group: "player" },
  { id: "screenshot", label: "Save a screenshot", group: "player" },
  { id: "toggleTv", label: "Switch TV / desktop mode", group: "app" },
  { id: "search", label: "Search", group: "app" },
  { id: "openFile", label: "Open file", group: "app" },
];

export const GROUPS: { id: ActionGroup; label: string }[] = [
  { id: "player", label: "Player" },
  { id: "app", label: "App" },
];

export const DEFAULT_BINDINGS: Record<Action, string[]> = {
  playPause: ["Space", "k"],
  seekBack: ["ArrowLeft", "j"],
  seekForward: ["ArrowRight", "l"],
  frameBack: [","],
  frameForward: ["."],
  volumeUp: ["ArrowUp"],
  volumeDown: ["ArrowDown"],
  mute: ["m"],
  fullscreen: ["f"],
  pinWindow: ["p"],
  miniPlayer: ["i"],
  fill: ["z"],
  skip: ["s"],
  nextEpisode: ["n"],
  tracks: ["c"],
  episodes: ["e"],
  sources: ["o"],
  speed: ["r"],
  screenshot: [`${MOD}+s`],
  toggleTv: ["F10"],
  // Letters are stored lower-case (see comboOf); they're shown upper-case.
  search: ["/", `${MOD}+k`],
  openFile: [`${MOD}+o`],
};

/** Keys that keep their meaning everywhere and can't be bound: Back, and typing into fields. */
export const RESERVED = new Set(["Escape", "Tab", "Enter", "Backspace"]);
export const MAX_BINDINGS = 2;

const STORAGE = "polar.keybinds";

const load = (): Record<Action, string[]> => ({ ...DEFAULT_BINDINGS, ...readBindings(storedJson(localStorage, STORAGE)) });

/**
 * Stored and synced combos write this OS's shortcut modifier (Ctrl, or ⌘ on a Mac) as "Mod", so
 * Ctrl+K set on Windows arrives on a Mac as ⌘K and back (critique L5). Other modifiers stay as they are.
 */
export const toPortable = (combo: string, mod = MOD) => combo.split("+").map((k, i, all) => (i < all.length - 1 && k === mod ? "Mod" : k)).join("+");
export const fromPortable = (combo: string, mod = MOD) => combo.split("+").map((k, i, all) => (i < all.length - 1 && k === "Mod" ? mod : k)).join("+");

/** Stored or synced overrides: known actions only, each a list of combos (critique M9). */
export function readBindings(v: unknown): Partial<Record<Action, string[]>> {
  if (!isRecord(v)) return {};
  return Object.fromEntries(
    Object.entries(v)
      .filter(([a, c]) => a in DEFAULT_BINDINGS && Array.isArray(c))
      .map(([a, c]) => [a, strings(c).slice(0, MAX_BINDINGS).map((k) => fromPortable(k))]),
  );
}

let bindings = load();
const listeners = new Set<() => void>();
const actionGroupById = new Map<Action, ActionGroup>(ACTIONS.map((a) => [a.id, a.group]));
let comboIndex = new Map<string, Action[]>();

function rebuildComboIndex() {
  const next = new Map<string, Action[]>();
  for (const a of ACTIONS) {
    for (const combo of bindings[a.id]) {
      let list = next.get(combo);
      if (!list) next.set(combo, (list = []));
      list.push(a.id);
    }
  }
  comboIndex = next;
}
rebuildComboIndex();

/** Only what differs from the defaults is stored (and synced), so new defaults reach everyone else. */
export const bindingOverrides = (): Partial<Record<Action, string[]>> =>
  Object.fromEntries(
    Object.entries(bindings)
      .filter(([a, combos]) => combos.join() !== DEFAULT_BINDINGS[a as Action].join())
      .map(([a, combos]) => [a, combos.map((k) => toPortable(k))]),
  );

function sameBindings(a: Record<Action, string[]>, b: Record<Action, string[]>): boolean {
  for (const { id } of ACTIONS) {
    const ca = a[id];
    const cb = b[id];
    if (ca.length !== cb.length) return false;
    for (let i = 0; i < ca.length; i++) if (ca[i] !== cb[i]) return false;
  }
  return true;
}

function commit(next: Record<Action, string[]>, { quiet = false } = {}) {
  if (sameBindings(bindings, next)) return;
  bindings = next;
  rebuildComboIndex();
  storeLocal(STORAGE, JSON.stringify(bindingOverrides()));
  listeners.forEach((l) => l());
  if (!quiet) settingsChanged();
}

/** Replace every binding with the defaults plus `overrides` (a synced profile's). */
export function applyBindingOverrides(overrides: unknown) {
  commit({ ...DEFAULT_BINDINGS, ...readBindings(overrides) }, { quiet: true });
}

function subscribeBindings(l: () => void) {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

const getBindings = () => bindings;

export function useBindings() {
  return useSyncExternalStore(subscribeBindings, getBindings);
}

/**
 * Bind `combo` to `action` in slot `index` (append if past the end). A combo
 * belongs to one action at a time; it's taken off any other action, which is
 * returned so the UI can say so.
 */
export function bind(action: Action, index: number, combo: string): Action | null {
  let stolenFrom: Action | null = null;
  const next = { ...bindings };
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

export function unbind(action: Action, index: number) {
  commit({ ...bindings, [action]: bindings[action].filter((_, i) => i !== index) });
}

export function resetBindings(action?: Action) {
  commit(action ? { ...bindings, [action]: DEFAULT_BINDINGS[action] } : { ...DEFAULT_BINDINGS });
}

const MODIFIER_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "AltGraph", "CapsLock"]);

/**
 * The combo a key press makes, or null for a lone modifier. Shift only counts
 * with named keys: for characters it's already in the key ("?" not "Shift+/").
 */
export function comboOf(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">): string | null {
  if (MODIFIER_KEYS.has(e.key)) return null;
  const key = e.key === " " ? "Space" : e.key.length === 1 ? e.key.toLowerCase() : e.key;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && key.length > 1 && "Shift", e.metaKey && "Meta"];
  return [...mods.filter(Boolean), key].join("+");
}

/** The action a key press triggers, among `group`'s (all groups if omitted). */
export function actionFor(e: KeyboardEvent, group?: ActionGroup): Action | null {
  const combo = comboOf(e);
  if (!combo) return null;
  const matched = comboIndex.get(combo);
  if (!matched) return null;
  if (!group) return matched[0] ?? null;
  for (const id of matched) {
    if (actionGroupById.get(id) === group) return id;
  }
  return null;
}

/** A synthetic key press for `action`'s first binding (how the controller triggers it). */
export function keyEventFor(action: Action): KeyboardEventInit | null {
  const combo = bindings[action][0];
  if (!combo) return null;
  const parts = combo.split("+");
  const key = parts.pop()!;
  return {
    key: key === "Space" ? " " : key,
    ctrlKey: parts.includes("Ctrl"),
    altKey: parts.includes("Alt"),
    shiftKey: parts.includes("Shift"),
    metaKey: parts.includes("Meta"),
  };
}

const KEY_LABELS: Record<string, string> = {
  ArrowLeft: "←",
  ArrowRight: "→",
  ArrowUp: "↑",
  ArrowDown: "↓",
  Space: "Space",
  " ": "Space",
  ...(isMac ? { Meta: "⌘", Alt: "⌥", Shift: "⇧", Ctrl: "⌃" } : { Meta: "Win" }),
};

/** "Ctrl+Shift+T" → ["Ctrl", "Shift", "T"], keys as people read them (⌘ ⌥ ⇧ on a Mac). */
export function comboLabel(combo: string): string[] {
  return combo.split("+").map((k) => KEY_LABELS[k] ?? (k.length === 1 ? k.toUpperCase() : k));
}

/** The first shortcut for `action`, written out ("F10"), for menus and tooltips. */
export const shortcutText = (action: Action) => {
  const combo = bindings[action][0];
  return combo ? comboLabel(combo).join("+") : null;
};

/** A tooltip with its shortcut: "Mute (M)". */
export const withShortcut = (label: string, action: Action) => {
  const s = shortcutText(action);
  return s ? `${label} (${s})` : label;
};
