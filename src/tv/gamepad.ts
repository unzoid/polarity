import { useSyncExternalStore } from "react";
import { call, on } from "../lib/platform";
import { type Action, getPrefs, keyEventFor, usePrefs } from "../lib/settings";
import { getPadBindings, type PadButton } from "./padBindings";
import { markHeldMove } from "./held";
import { isTvMode, setTvMode } from "./tvMode";

/**
 * Game controllers (Xbox, PlayStation, anything with the standard mapping)
 * drive the app by turning buttons into the keys the keyboard already uses:
 * D-pad / left stick → arrows, A → Enter, B → Esc. So every screen, the player
 * and its pickers included, works with a controller without knowing about one.
 *
 * Shell-only buttons (shoulders to switch tabs, Y for search, Menu) arrive as
 * a `polar:tv-action` event instead. Button names here are Xbox's; the
 * on-screen labels follow whichever controller is in use (see `usePadFamily`).
 */
export type TvAction = "search" | "prevTab" | "nextTab" | "menu";
export const TV_ACTION_EVENT = "polar:tv-action";
export type TvOskKey = "x" | "y";
export const TV_OSK_EVENT = "polar:tv-osk";

export type Button = "a" | "b" | "x" | "y" | "lb" | "rb" | "view" | "menu" | "up" | "down" | "left" | "right";

/** Whose labels the controller's buttons wear. Anything unrecognised gets Xbox's (the de facto standard). */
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

/** How far the stick tilts before it counts (Settings → Controller → Stick sensitivity). */
const STICK_DEADZONE = { low: 0.7, normal: 0.55, high: 0.35 } as const;

/**
 * Held directions repeat like a held key: a pause, then a steady stream that
 * speeds up after FAST_AFTER (Settings → Controller → Repeat speed).
 */
const REPEAT = {
  slow: { delay: 500, slow: 180, fast: 110 },
  normal: { delay: 380, slow: 130, fast: 70 },
  fast: { delay: 280, slow: 90, fast: 45 },
} as const;
const FAST_AFTER = 1200;

// --- Connected state ----------------------------------------------------------

let connected = false;
/** The controller last used, so mixing an Xbox and a PlayStation pad shows the one in your hands. */
let family: PadFamily = "xbox";
const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());
function setConnected(next: boolean, name = "") {
  if (next === connected) return;
  connected = next;
  if (next && notice?.kind === "connected" && notice.awaitingPress) {
    // The controller we said hello to is now in use.
    notice = { ...notice, awaitingPress: false };
  } else if (!native) {
    // Without native detection, the Gamepad API is all we know.
    announce(next ? "connected" : "disconnected", name || "Controller", false);
  }
  notify();
}

// --- Notices ------------------------------------------------------------------

/** "Xbox Controller connected" and friends, shown as a toast (see ControllerToast). */
export interface ControllerNotice {
  key: number;
  kind: "connected" | "disconnected";
  name: string;
  family: PadFamily;
  /** Seen by the OS, but the app can't use it until a button is pressed (a browser rule). */
  awaitingPress: boolean;
  /** Its charge, where the OS reports one (native detection only); null when wired or unknown. */
  battery: PadBattery | null;
  /** The OS's id for it (native detection), so a later reading of its charge finds the notice. */
  id?: number;
}
export interface PadBattery {
  /** 0–100. */
  level: number;
  charging: boolean;
}
let notice: ControllerNotice | null = null;
let noticeKey = 0;

function announce(kind: ControllerNotice["kind"], name: string, awaitingPress: boolean, pad?: NativePad) {
  notice = {
    key: ++noticeKey,
    kind,
    name: displayName(name),
    family: familyOf(name),
    awaitingPress,
    battery: kind === "connected" ? (pad?.battery ?? null) : null,
    id: pad?.id,
  };
  notify();
}

export function dismissNotice() {
  if (!notice) return;
  notice = null;
  notify();
}

export function useControllerNotice() {
  return useSyncExternalStore(subscribe, () => notice);
}

/** A readable name from what the OS or browser calls a controller. */
function displayName(raw: string) {
  const name = raw.replace(/\s*\(.*\)\s*$/, "").trim(); // "… (STANDARD GAMEPAD Vendor: …)"
  if (!name || /^xinput|^standard gamepad/i.test(name)) return "Controller";
  return name;
}

// --- Native detection ---------------------------------------------------------

/** A controller as the OS reports it (src-tauri/src/controllers.rs). */
interface NativePad {
  id: number;
  name: string;
  battery?: PadBattery | null;
}
/** Controllers the OS reports; null if that isn't available. */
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
          notify();
        }
      }),
      call<NativePad[] | null>("controllers_list"),
    ]);
    if (!list) return;
    native = list;
    // Already plugged in at launch: say so, since the browser won't until a button is pressed.
    if (list.length && !connected) {
      setFamily(familyOf(list[0].name));
      announce("connected", list[0].name, true, list[0]);
    }
  } catch {
    native = null;
  }
}

/** Whether the OS reports a controller, even one the app can't use yet. */
export function useControllerDetected() {
  return useSyncExternalStore(subscribe, () => connected || !!native?.length);
}
function setFamily(next: PadFamily) {
  if (next === family) return;
  family = next;
  notify();
}
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};

/** Whether a controller is connected (it shows once a button has been pressed — a browser rule). */
export function useGamepadConnected() {
  return useSyncExternalStore(subscribe, () => connected);
}

/** Which kind of controller's labels to show: the one in use, unless Settings picks one. */
export function usePadFamily() {
  const pick = usePrefs().padLabels;
  const inUse = useSyncExternalStore(subscribe, () => family);
  return pick === "auto" ? inUse : pick;
}

// --- Dispatch -----------------------------------------------------------------

const ARROW: Record<"up" | "down" | "left" | "right", string> = {
  up: "ArrowUp",
  down: "ArrowDown",
  left: "ArrowLeft",
  right: "ArrowRight",
};

function focused(): HTMLElement {
  const el = document.activeElement;
  return el instanceof HTMLElement ? el : document.body;
}

function key(name: string, target: HTMLElement = focused()) {
  return target.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true }));
}

/** Select: Enter on the focused control; if nothing claims it, press it. */
function activate() {
  const el = focused();
  if (el === document.body) return;
  if (key("Enter", el) && !el.matches("input:not([type=checkbox]):not([type=radio]), textarea")) el.click();
}

function act(action: Action) {
  const init = keyEventFor(action);
  if (init) focused().dispatchEvent(new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true }));
}

const PLAYER_DIRECTIONS: Record<"left" | "right", Action> = {
  left: "seekBack",
  right: "seekForward",
};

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
const lastPressListeners = new Set<() => void>();
const subscribeLastPress = (l: () => void) => {
  lastPressListeners.add(l);
  return () => lastPressListeners.delete(l);
};
export const useLastPadPress = () => useSyncExternalStore(subscribeLastPress, () => lastPress);

/** What a button does is up to Settings → Controls & TV → Controller (padBindings.ts). */
function press(button: Button) {
  if (lastPressListeners.size > 0) {
    lastPress = { button, at: performance.now() };
    lastPressListeners.forEach((l) => l());
  }
  const bindings = getPadBindings();
  const direction = DIRECTIONS.has(button) ? (button as keyof typeof ARROW) : null;
  const pad = direction ? null : (button as PadButton);

  // Outside TV mode the controller does one thing: Menu switches to TV mode.
  if (!isTvMode()) {
    if (pad && bindings.nav[pad] === "menu") setTvMode(true);
    return;
  }

  if (playerActive()) {
    const el = focused();
    // A picker over the picture: the old player's pickers, the desk player's sheets, an open menu (the top bar's More).
    const inPicker = !!el.closest(".options-overlay, .next-up, .skip-button, .player-status, .dk-pl-sheet-layer, [role=menu], [role=listbox]");
    // A control in the shown player chrome (the top bar's icons, the bar's actions, the transport): Select presses it.
    // Not the timeline, which a click would seek; nothing once the chrome has hidden.
    const onControl =
      !inPicker &&
      !!el.closest('.player:not([data-chrome="false"]) :is(.dk-pl-top, .dk-pl-bottom, .dk-pl-center)') &&
      el.matches("button, a[href], [role=button]");
    if (direction) {
      // In a picker the D-pad moves around it; otherwise left and right seek. Up and down stay arrows:
      // the volume is the system's in TV mode (its own keys and level display).
      if (inPicker || !(direction in PLAYER_DIRECTIONS)) return void key(ARROW[direction]);
      return act(PLAYER_DIRECTIONS[direction as keyof typeof PLAYER_DIRECTIONS]);
    }
    // In a picker, Select and Back work as they do everywhere else.
    if ((inPicker || onControl) && bindings.nav[pad!] === "select") return activate();
    // Player buttons press whatever key their action is bound to (Settings → Controls).
    switch (bindings.player[pad!]) {
      case "back":
        return void key("Escape");
      case "skipOrNext":
        // Skip the intro / recap while it plays (its button up or hidden with the controls); otherwise the next episode.
        return act(!document.querySelector(".next-up") && document.querySelector('.skip-button[data-segment="true"]') ? "skip" : "nextEpisode");
      case "none":
        return;
      default:
        return act(bindings.player[pad!] as Action);
    }
  }

  if (direction) return void key(ARROW[direction]);
  // Inside the on-screen keyboard, Y inserts a space and X deletes, matching its button glyphs.
  if ((pad === "x" || pad === "y") && focused().closest(".tv-osk")) {
    window.dispatchEvent(new CustomEvent<TvOskKey>(TV_OSK_EVENT, { detail: pad }));
    return;
  }
  switch (bindings.nav[pad!]) {
    case "select":
      return activate();
    case "back":
      return void key("Escape");
    case "options":
      // Options for what's focused (a title's menu), as the keyboard's Menu key.
      return void key("ContextMenu");
    case "search":
      return tvAction("search");
    case "prevTab":
      return tvAction("prevTab");
    case "nextTab":
      return tvAction("nextTab");
    case "menu":
      return tvAction("menu");
  }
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

/** Start listening for controllers. Polls only while one is connected. */
export function installGamepad() {
  if (!("getGamepads" in navigator)) return;
  if (!installed) {
    installed = true;
    window.addEventListener("gamepadconnected", start);
    window.addEventListener("gamepaddisconnected", start); // poll once more to update `connected`
    // Coming back to the window: a controller may have woken while we were away.
    window.addEventListener("focus", start);
    void watchNative();
  }
  start();
}
