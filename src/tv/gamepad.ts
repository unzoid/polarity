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

const familyCache = new Map<string, PadFamily>();

/**
 * Tell the maker from the id the browser reports, e.g. "DualSense Wireless
 * Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)" — Sony is USB
 * vendor 054c, Nintendo 057e. Cached per id string to avoid regex work every frame.
 */
function familyOf(pad: Gamepad | string): PadFamily {
  const raw = typeof pad === "string" ? pad : pad.id;
  const cached = familyCache.get(raw);
  if (cached) return cached;
  const id = raw.toLowerCase();
  const next: PadFamily = /054c|dualsense|dualshock|playstation|^wireless controller/.test(id)
    ? "playstation"
    : /057e|nintendo|pro controller|joy-con/.test(id)
      ? "nintendo"
      : "xbox";
  if (familyCache.size < 64) familyCache.set(raw, next);
  return next;
}

/** Standard Gamepad mapping (w3.org/TR/gamepad/#remapping), packed into a 12-bit mask for zero-alloc polling. */
const BUTTON_NAMES: readonly Button[] = ["a", "b", "x", "y", "lb", "rb", "view", "menu", "up", "down", "left", "right"];
const INDEX_TO_BIT = [0, 1, 2, 3, 4, 5, -1, -1, 6, 7, -1, -1, 8, 9, 10, 11] as const;
const BIT_UP = 8;
const BIT_DOWN = 9;
const BIT_LEFT = 10;
const BIT_RIGHT = 11;
const DIR_MASK = (1 << BIT_UP) | (1 << BIT_DOWN) | (1 << BIT_LEFT) | (1 << BIT_RIGHT);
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
    const [, , , list] = await Promise.all([
      on<NativePad>("controller-connected", (payload) => {
        native = [...(native ?? []).filter((c) => c.id !== payload.id), payload];
        setFamily(familyOf(payload.name));
        announce("connected", payload.name, !connected, payload);
        start(); // it may be usable already
      }),
      on<NativePad>("controller-disconnected", (payload) => {
        native = (native ?? []).filter((c) => c.id !== payload.id);
        announce("disconnected", payload.name, false, payload);
        start();
      }),
      // The OS often has a wireless controller's charge only a moment after it connects.
      on<{ id: number; battery: PadBattery | null }>("controller-battery", ({ id, battery }) => {
        native = (native ?? []).map((c) => (c.id === id ? { ...c, battery } : c));
        if (notice?.kind === "connected" && notice.id === id) {
          notice = { ...notice, battery };
          listeners.emit();
        }
      }),
      call<NativePad[] | null>("controllers_list"),
    ]);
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
let playerLayers: HTMLCollectionOf<Element> | null = null;
function playerActive() {
  if (typeof document === "undefined") return false;
  if (!playerLayers) playerLayers = document.getElementsByClassName("player-layer");
  for (let i = 0; i < playerLayers.length; i++) {
    if (playerLayers[i].getAttribute("data-leaving") !== "true") return true;
  }
  return false;
}
const tvAction = (action: TvAction) => window.dispatchEvent(new CustomEvent(TV_ACTION_EVENT, { detail: action }));

/** The last button pressed, so Settings can light up its row as you press it (isolated from connection/glyph listeners). */
let lastPress: { button: Button; at: number } | null = null;
const lastPressListeners = createListeners();
export const useLastPadPress = () => useSyncExternalStore(lastPressListeners.subscribe, () => lastPress);

function press(button: Button) {
  if (lastPressListeners.size() > 0) {
    lastPress = { button, at: performance.now() };
    lastPressListeners.emit();
  }
  const bindings = getPadBindings();
  const direction = DIRECTIONS.has(button) ? (button as keyof typeof ARROW) : null;
  const pad = direction ? null : (button as PadButton);
  if (!isTvMode()) return void (pad && bindings.nav[pad] === "menu" && (dismissNotice(), setTvMode(true)));

  if (playerActive()) {
    const el = focused();
    const inPicker = !!el.closest(".options-overlay, .next-up, .skip-button, .player-status, .dk-pl-sheet-layer, .tv-source-info, [role=dialog], [role=menu], [role=listbox]");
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
  if ((pad === "x" || pad === "y") && focused().closest(".tv-osk, .tv-osk-keyboard")) return void window.dispatchEvent(new CustomEvent<TvOskKey>(TV_OSK_EVENT, { detail: pad }));
  const nav = bindings.nav[pad!];
  if (nav === "select") return activate();
  if (nav === "back") return void key("Escape");
  if (nav === "options") return void key("ContextMenu");
  if (nav === "search" || nav === "prevTab" || nav === "nextTab" || nav === "menu") tvAction(nav);
}

// --- Polling ------------------------------------------------------------------

/** Cap idle polling at ~60 Hz on 120–240 Hz displays; active holds & connect events run unthrottled. */
const IDLE_POLL_MS = 14;

let heldMask = 0;
const heldSince = new Float64Array(BUTTON_NAMES.length);
const heldNext = new Float64Array(BUTTON_NAMES.length);
let frame = 0;
let lastPoll = -Infinity;
let installed = false;

function poll(now: number) {
  frame = 0;
  // On high-refresh displays (120–240 Hz), skip redundant idle polls between 60 Hz ticks.
  if (connected && heldMask === 0 && now >= lastPoll && now - lastPoll < IDLE_POLL_MS) {
    frame = requestAnimationFrame(poll);
    return;
  }
  lastPoll = now;

  const raw = navigator.getGamepads?.();
  const count = raw?.length ?? 0;
  let firstPad: Gamepad | null = null;
  for (let i = 0; i < count; i++) {
    const p = raw![i];
    if (p?.connected) {
      firstPad = p;
      break;
    }
  }
  if (firstPad && !connected) setFamily(familyOf(firstPad));
  setConnected(firstPad !== null, firstPad?.id);
  if (!firstPad) {
    heldMask = 0;
    return;
  }
  // Only the focused window listens; the controller may be driving another app.
  // Stop scheduling RAF while unfocused; window `focus` event restarts polling.
  if (!document.hasFocus()) {
    heldMask = 0;
    return;
  }

  const prefs = getPrefs();
  const padStick = prefs.padStick;
  const deadzone = STICK_DEADZONE[prefs.padStickSensitivity] ?? STICK_DEADZONE.normal;
  let downMask = 0;

  for (let i = 0; i < count; i++) {
    const pad = raw![i];
    if (!pad?.connected) continue;
    let padMask = 0;
    const btns = pad.buttons;
    const maxBtn = Math.min(btns.length, INDEX_TO_BIT.length);
    for (let j = 0; j < maxBtn; j++) {
      const bit = INDEX_TO_BIT[j];
      if (bit >= 0 && btns[j]?.pressed) padMask |= 1 << bit;
    }
    if (padStick && pad.axes.length >= 2) {
      const x = pad.axes[0] || 0;
      const y = pad.axes[1] || 0;
      const ax = Math.abs(x);
      const ay = Math.abs(y);
      if ((ax > ay ? ax : ay) > deadzone) {
        if (ax > ay) padMask |= 1 << (x < 0 ? BIT_LEFT : BIT_RIGHT);
        else padMask |= 1 << (y < 0 ? BIT_UP : BIT_DOWN);
      }
    }
    if (padMask !== 0) {
      downMask |= padMask;
      setFamily(familyOf(pad));
    }
  }

  if (downMask !== 0) {
    const repeat = REPEAT[prefs.padRepeat] ?? REPEAT.normal;
    for (let bit = 0; bit < BUTTON_NAMES.length; bit++) {
      const flag = 1 << bit;
      if ((downMask & flag) === 0) continue;
      if ((heldMask & flag) === 0) {
        heldMask |= flag;
        heldSince[bit] = now;
        heldNext[bit] = now + repeat.delay;
        press(BUTTON_NAMES[bit]);
      } else if ((DIR_MASK & flag) !== 0 && now >= heldNext[bit]) {
        heldNext[bit] = now + (now - heldSince[bit] > FAST_AFTER ? repeat.fast : repeat.slow);
        markHeldMove();
        press(BUTTON_NAMES[bit]);
      }
    }
  }
  heldMask &= downMask;
  frame = requestAnimationFrame(poll);
}

function start() {
  lastPoll = -Infinity;
  if (!frame) frame = requestAnimationFrame(poll);
}

export function installGamepad() {
  if (!("getGamepads" in navigator)) return;
  if (!installed) {
    installed = true;
    ["gamepadconnected", "gamepaddisconnected", "focus"].forEach((ev) => window.addEventListener(ev, start));
    void watchNative();
  }
  start();
}
