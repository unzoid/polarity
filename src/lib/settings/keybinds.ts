import { storeLocal } from "../errors";
import { enBundle, t, type MessageBundle, type PlainKey } from "../i18n";
import { isRecord, strings, storedJson } from "../parse";
import { isMac, MOD } from "../platform/device";
import { createStore } from "../store";
import { settingsChanged } from "./changes";

export type ActionGroup = "player" | "app";

const ACTION_SPECS = [
  ["playPause", "settings.controls.keybind.playPause", "player", ["Space", "k"]],
  ["seekBack", "settings.controls.keybind.seekBack", "player", ["ArrowLeft", "j"]],
  ["seekForward", "settings.controls.keybind.seekForward", "player", ["ArrowRight", "l"]],
  ["frameBack", "settings.controls.keybind.frameBack", "player", [","]],
  ["frameForward", "settings.controls.keybind.frameForward", "player", ["."]],
  ["volumeUp", "settings.controls.keybind.volumeUp", "player", ["ArrowUp"]],
  ["volumeDown", "settings.controls.keybind.volumeDown", "player", ["ArrowDown"]],
  ["mute", "player.mute", "player", ["m"]],
  ["fullscreen", "player.fullscreen", "player", ["f"]],
  ["pinWindow", "settings.controls.keybind.pinWindow", "player", ["p"]],
  ["miniPlayer", "settings.controls.keybind.miniPlayer", "player", ["i"]],
  ["fill", "settings.controls.keybind.cropMode", "player", ["z"]],
  ["skip", "settings.controls.keybind.skip", "player", ["s"]],
  ["nextEpisode", "player.nextEpisode", "player", ["n"]],
  ["tracks", "settings.controls.keybind.tracks", "player", ["c"]],
  ["episodes", "detail.episodes", "player", ["e"]],
  ["sources", "player.sources", "player", ["o"]],
  ["speed", "player.speed", "player", ["r"]],
  ["screenshot", "settings.controls.keybind.screenshot", "player", [`${MOD}+s`]],
  ["toggleTv", "settings.controls.keybind.toggleTv", "app", ["F10"]],
  ["search", "nav.search", "app", ["/", `${MOD}+k`]],
  ["commandPalette", "settings.controls.keybind.commandPalette", "app", [`${MOD}+p`, isMac ? "Shift+Meta+k" : "Ctrl+Shift+k"]],
  ["openFile", "settings.controls.keybind.openFile", "app", [`${MOD}+o`]],
] as const;

export type Action = (typeof ACTION_SPECS)[number][0];

export const ACTIONS: { id: Action; readonly label: string; group: ActionGroup }[] = ACTION_SPECS.map(([id, labelKey, group]) => {
  const entry = { id, group } as { id: Action; label: string; group: ActionGroup };
  Object.defineProperty(entry, "label", { enumerable: true, get: () => t(labelKey as PlainKey) });
  return entry;
});

const ACTION_LABEL_KEYS = new Map<Action, PlainKey>(ACTION_SPECS.map(([id, key]) => [id, key as PlainKey]));

export function englishActionLabel(id: Action): string {
  const key = ACTION_LABEL_KEYS.get(id);
  if (!key) return id;
  const val = (enBundle as MessageBundle)[key];
  return typeof val === "string" ? val : t(key);
}

const GROUP_SPECS: readonly [ActionGroup, PlainKey][] = [
  ["player", "settings.controls.keybind.groupPlayer"],
  ["app", "settings.controls.keybind.groupApp"],
];

export const GROUPS: { id: ActionGroup; readonly label: string }[] = GROUP_SPECS.map(([id, labelKey]) => {
  const entry = { id } as { id: ActionGroup; label: string };
  Object.defineProperty(entry, "label", { enumerable: true, get: () => t(labelKey) });
  return entry;
});

export const DEFAULT_BINDINGS = Object.fromEntries(ACTION_SPECS.map(([id, , , keys]) => [id, [...keys]])) as Record<Action, string[]>;
export const RESERVED = new Set(["Escape", "Tab", "Enter", "Backspace"]);
export const MAX_BINDINGS = 2;

const STORAGE = "polar.keybinds";
const COMBO_MOD_ORDER = ["Ctrl", "Alt", "Shift", "Meta"] as const;
const PORTABLE_MOD_ORDER = ["Mod", "Ctrl", "Alt", "Shift", "Meta"] as const;

function splitCombo(combo: string): string[] {
  if (!combo) return [];
  if (combo === "+") return ["+"];
  if (combo.endsWith("++")) return [...combo.slice(0, -2).split("+").filter(Boolean), "+"];
  return combo.split("+");
}

const normalizeKey = (key: string) => (key === "+" ? "Plus" : key);

function normalizeMods(combo: string, order: readonly string[]): string {
  const parts = splitCombo(combo);
  if (parts.length === 0) return combo;
  const key = normalizeKey(parts.pop()!);
  if (parts.length > 1) {
    parts.sort((a, b) => {
      const ia = order.indexOf(a);
      const ib = order.indexOf(b);
      if (ia === -1 && ib === -1) return 0;
      if (ia === -1) return 1;
      if (ib === -1) return -1;
      return ia - ib;
    });
  }
  return [...parts, key].join("+");
}

const swapMod = (combo: string, from: string, to: string) => {
  const parts = splitCombo(combo);
  return parts.map((k, i) => (i < parts.length - 1 && k === from ? to : k)).join("+");
};

export const toPortable = (combo: string, mod = MOD) => normalizeMods(swapMod(combo, mod, "Mod"), PORTABLE_MOD_ORDER);
export const fromPortable = (combo: string, mod = MOD) => normalizeMods(swapMod(combo, "Mod", mod), COMBO_MOD_ORDER);

export function readBindings(v: unknown): Partial<Record<Action, string[]>> {
  if (!isRecord(v)) return {};
  return Object.fromEntries(
    Object.entries(v)
      .filter(([a, c]) => a in DEFAULT_BINDINGS && Array.isArray(c))
      .map(([a, c]) => [a, strings(c).slice(0, MAX_BINDINGS).map((k) => fromPortable(k))]),
  );
}

const store = createStore<Record<Action, string[]>>({ ...DEFAULT_BINDINGS, ...readBindings(storedJson(localStorage, STORAGE)) });
const actionGroupById = new Map<Action, ActionGroup>(ACTIONS.map((a) => [a.id, a.group]));
let comboIndex = new Map<string, Action[]>();

function rebuildComboIndex(bindings: Record<Action, string[]>) {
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
rebuildComboIndex(store.get());

export const bindingOverrides = (): Partial<Record<Action, string[]>> =>
  Object.fromEntries(
    Object.entries(store.get())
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
  if (sameBindings(store.get(), next)) return;
  store.set(next);
  rebuildComboIndex(next);
  storeLocal(STORAGE, JSON.stringify(bindingOverrides()));
  if (!quiet) settingsChanged();
}

export const applyBindingOverrides = (overrides: unknown) => commit({ ...DEFAULT_BINDINGS, ...readBindings(overrides) }, { quiet: true });
export const useBindings = store.use;

export function bind(action: Action, index: number, rawCombo: string): Action | null {
  const combo = normalizeMods(rawCombo, COMBO_MOD_ORDER);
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
  const key = e.key === " " ? "Space" : e.key === "+" ? "Plus" : e.key.length === 1 ? e.key.toLowerCase() : e.key;
  const chord = e.ctrlKey || e.altKey || e.metaKey;
  const named = e.key.length > 1 || e.key === " ";
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && (named || chord) && "Shift", e.metaKey && "Meta"];
  return [...mods.filter(Boolean), key].join("+");
}

export function actionFor(e: KeyboardEvent, group?: ActionGroup): Action | null {
  const combo = comboOf(e);
  if (!combo) return null;
  const matched = comboIndex.get(combo);
  if (!matched) return null;
  if (!group) return matched[0] ?? null;
  for (const id of matched) if (actionGroupById.get(id) === group) return id;
  return null;
}

export function keyEventFor(action: Action): KeyboardEventInit | null {
  const combo = store.get()[action][0];
  if (!combo) return null;
  const parts = splitCombo(combo), key = parts.pop()!;
  return {
    key: key === "Space" ? " " : key === "Plus" ? "+" : key,
    ctrlKey: parts.includes("Ctrl"), altKey: parts.includes("Alt"), shiftKey: parts.includes("Shift"), metaKey: parts.includes("Meta"),
  };
}

const KEY_LABELS: Record<string, string> = {
  ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", Plus: "+",
  ...(isMac ? { Meta: "⌘", Alt: "⌥", Shift: "⇧", Ctrl: "⌃" } : { Meta: "Win" }),
};

export const comboLabel = (combo: string): string[] =>
  splitCombo(combo).map((k) =>
    k === "Space" || k === " " ? t("settings.controls.keybind.space") : (KEY_LABELS[k] ?? (k.length === 1 ? k.toUpperCase() : k)),
  );
export const shortcutText = (action: Action) => {
  const combo = store.get()[action][0];
  return combo ? comboLabel(combo).join("+") : null;
};
export const withShortcut = (label: string, action: Action) => {
  const s = shortcutText(action);
  return s ? `${label} (${s})` : label;
};
