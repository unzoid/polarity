import { useSyncExternalStore } from "react";
import { call, on } from "../lib/platform";
import { type Action, getPrefs, keyEventFor, usePrefs } from "../lib/settings";
import { createListeners } from "../lib/store";
import { markHeldMove } from "./held";
import { getPadBindings, type PadButton } from "./padBindings";
import { isTvMode, setTvMode } from "./tvMode";

export type TvAction = "search" | "prevTab" | "nextTab" | "menu";
export const TV_ACTION_EVENT = "polar:tv-action";
export type TvOskKey = "x" | "y";
export const TV_OSK_EVENT = "polar:tv-osk";
export type Button = "a" | "b" | "x" | "y" | "lb" | "rb" | "view" | "menu" | "up" | "down" | "left" | "right";
export type PadFamily = "xbox" | "playstation" | "nintendo";

function familyOf(pad: Gamepad | string): PadFamily {
  const id = (typeof pad === "string" ? pad : pad.id).toLowerCase();
  if (/054c|dualsense|dualshock|playstation|^wireless controller/.test(id)) return "playstation";
  if (/057e|nintendo|pro controller|joy-con/.test(id)) return "nintendo";
  return "xbox";
}

const BUTTONS: Partial<Record<number, Button>> = { 0: "a", 1: "b", 2: "x", 3: "y", 4: "lb", 5: "rb", 8: "view", 9: "menu", 12: "up", 13: "down", 14: "left", 15: "right" };
const DIRECTIONS = new Set<Button>(["up", "down", "left", "right"]);
const STICK_DEADZONE = { low: 0.7, normal: 0.55, high: 0.35 } as const;
const REPEAT = { slow: { delay: 500, slow: 180, fast: 110 }, normal: { delay: 380, slow: 130, fast: 70 }, fast: { delay: 280, slow: 90, fast: 45 } } as const;
const FAST_AFTER = 1200;

let connected = false;
let family: PadFamily = "xbox";
const listeners = createListeners();

function setConnected(next: boolean, name = "") {
  if (next === connected) return;
  connected = next;
  if (next && notice?.kind === "connected" && notice.awaitingPress) notice = { ...notice, awaitingPress: false };
  else if (!native) announce(next ? "connected" : "disconnected", name || "Controller", false);
  listeners.emit();
}

export interface ControllerNotice { key: number; kind: "connected" | "disconnected"; name: string; family: PadFamily; awaitingPress: boolean; battery: PadBattery | null; id?: number }
export interface PadBattery { level: number; charging: boolean }
let notice: ControllerNotice | null = null;
let noticeKey = 0;

function displayName(raw: string) {
  const name = raw.replace(/\s*\(.*\)\s*$/, "").trim();
  return !name || /^xinput|^standard gamepad/i.test(name) ? "Controller" : name;
}

function announce(kind: ControllerNotice["kind"], name: string, awaitingPress: boolean, pad?: NativePad) {
  notice = { key: ++noticeKey, kind, name: displayName(name), family: familyOf(name), awaitingPress, battery: kind === "connected" ? (pad?.battery ?? null) : null, id: pad?.id };
  listeners.emit();
}

export const dismissNotice = () => notice && ((notice = null), listeners.emit());
export const useControllerNotice = () => useSyncExternalStore(listeners.subscribe, () => notice);
export const useControllerDetected = () => useSyncExternalStore(listeners.subscribe, () => connected || !!native?.length);
export const useGamepadConnected = () => useSyncExternalStore(listeners.subscribe, () => connected);
export function usePadFamily() {
  const pick = usePrefs().padLabels;
  const inUse = useSyncExternalStore(listeners.subscribe, () => family);
  return pick === "auto" ? inUse : pick;
}

const setFamily = (next: PadFamily) => next !== family && ((family = next), listeners.emit());

interface NativePad { id: number; name: string; battery?: PadBattery | null }
let native: NativePad[] | null = null;

async function watchNative() {
  try {
    await on<NativePad>("controller-connected", (payload) => {
      native = [...(native ?? []).filter((c) => c.id !== payload.id), payload];
      setFamily(familyOf(payload.name));
      announce("connected", payload.name, !connected, payload);
      start();
    });
    await on<NativePad>("controller-disconnected", (payload) => {
      native = (native ?? []).filter((c) => c.id !== payload.id);
      announce("disconnected", payload.name, false, payload);
      start();
    });
    await on<{ id: number; battery: PadBattery | null }>("controller-battery", ({ id, battery }) => {
      native = (native ?? []).map((c) => (c.id === id ? { ...c, battery } : c));
      if (notice?.kind === "connected" && notice.id === id) ((notice = { ...notice, battery }), listeners.emit());
    });
    const list = await call<NativePad[] | null>("controllers_list");
    if (!list) return;
    native = list;
    if (list.length && !connected) (setFamily(familyOf(list[0].name)), announce("connected", list[0].name, true, list[0]));
  } catch {
    native = null;
  }
}

const ARROW: Record<"up" | "down" | "left" | "right", string> = { up: "ArrowUp", down: "ArrowDown", left: "ArrowLeft", right: "ArrowRight" };
const focused = (): HTMLElement => (document.activeElement instanceof HTMLElement ? document.activeElement : document.body);
const key = (name: string, target: HTMLElement = focused()) => target.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true }));
const activate = () => {
  const el = focused();
  if (el !== document.body && key("Enter", el) && !el.matches("input:not([type=checkbox]):not([type=radio]), textarea")) el.click();
};
const act = (action: Action) => {
  const init = keyEventFor(action);
  if (init) focused().dispatchEvent(new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true }));
};

const PLAYER_DIRECTIONS: Record<"left" | "right", Action> = { left: "seekBack", right: "seekForward" };
const playerActive = () => !!document.querySelector('.player-layer:not([data-leaving="true"])');
const tvAction = (action: TvAction) => window.dispatchEvent(new CustomEvent(TV_ACTION_EVENT, { detail: action }));

let lastPress: { button: Button; at: number } | null = null;
export const useLastPadPress = () => useSyncExternalStore(listeners.subscribe, () => lastPress);

function press(button: Button) {
  lastPress = { button, at: performance.now() };
  listeners.emit();
  const bindings = getPadBindings();
  const direction = DIRECTIONS.has(button) ? (button as keyof typeof ARROW) : null;
  const pad = direction ? null : (button as PadButton);
  if (!isTvMode()) return void (pad && bindings.nav[pad] === "menu" && setTvMode(true));

  if (playerActive()) {
    const el = focused();
    const inPicker = !!el.closest(".options-overlay, .next-up, .skip-button, .player-status, .dk-pl-sheet-layer, [role=menu], [role=listbox]");
    const onControl = !inPicker && !!el.closest('.player:not([data-chrome="false"]) :is(.dk-pl-top, .dk-pl-bottom, .dk-pl-center)') && el.matches("button, a[href], [role=button]");
    if (direction) return inPicker || !(direction in PLAYER_DIRECTIONS) ? void key(ARROW[direction]) : act(PLAYER_DIRECTIONS[direction as keyof typeof PLAYER_DIRECTIONS]);
    if ((inPicker || onControl) && bindings.nav[pad!] === "select") return activate();
    const bound = bindings.player[pad!];
    if (bound === "back") return void key("Escape");
    if (bound === "skipOrNext") return act(!document.querySelector(".next-up") && document.querySelector('.skip-button[data-segment="true"]') ? "skip" : "nextEpisode");
    if (bound !== "none") act(bound as Action);
    return;
  }

  if (direction) return void key(ARROW[direction]);
  if ((pad === "x" || pad === "y") && focused().closest(".tv-osk")) return void window.dispatchEvent(new CustomEvent<TvOskKey>(TV_OSK_EVENT, { detail: pad }));
  const nav = bindings.nav[pad!];
  if (nav === "select") return activate();
  if (nav === "back") return void key("Escape");
  if (nav === "options") return void key("ContextMenu");
  if (nav === "search" || nav === "prevTab" || nav === "nextTab" || nav === "menu") tvAction(nav);
}

const held = new Map<Button, { since: number; next: number }>();
let frame = 0;

function pressedButtons(): Set<Button> {
  const { padStick, padStickSensitivity } = getPrefs();
  const deadzone = STICK_DEADZONE[padStickSensitivity] ?? STICK_DEADZONE.normal;
  const down = new Set<Button>();
  for (const pad of navigator.getGamepads?.() ?? []) {
    if (!pad?.connected) continue;
    const before = down.size;
    pad.buttons.forEach((b, i) => BUTTONS[i] && b.pressed && down.add(BUTTONS[i]!));
    const [x = 0, y = 0] = pad.axes;
    if (padStick && Math.max(Math.abs(x), Math.abs(y)) > deadzone) down.add(Math.abs(x) > Math.abs(y) ? (x < 0 ? "left" : "right") : y < 0 ? "up" : "down");
    if (down.size > before) setFamily(familyOf(pad));
  }
  return down;
}

function poll(now: number) {
  frame = 0;
  const pads = [...(navigator.getGamepads?.() ?? [])].filter((p): p is Gamepad => !!p?.connected);
  if (pads.length && !connected) setFamily(familyOf(pads[0]));
  setConnected(pads.length > 0, pads[0]?.id);
  if (!pads.length || !document.hasFocus()) return void held.clear();
  const down = pressedButtons(), repeat = REPEAT[getPrefs().padRepeat] ?? REPEAT.normal;
  for (const b of down) {
    const h = held.get(b);
    if (!h) (held.set(b, { since: now, next: now + repeat.delay }), press(b));
    else if (DIRECTIONS.has(b) && now >= h.next) ((h.next = now + (now - h.since > FAST_AFTER ? repeat.fast : repeat.slow)), markHeldMove(), press(b));
  }
  for (const b of held.keys()) if (!down.has(b)) held.delete(b);
  frame = requestAnimationFrame(poll);
}

const start = () => !frame && (frame = requestAnimationFrame(poll));

export function installGamepad() {
  if (!("getGamepads" in navigator)) return;
  ["gamepadconnected", "gamepaddisconnected", "focus"].forEach((ev) => window.addEventListener(ev, start));
  start();
  void watchNative();
}
