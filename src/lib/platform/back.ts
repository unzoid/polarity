import { exit, onBackButtonPress } from "@tauri-apps/api/app";
import { call, inShell, type Unlisten } from "./bridge";
import { os } from "./device";
import { onBackSwipe, swipeGoesBack, type BackSwipe } from "./backSwipe";

export const systemBack: "button" | "swipe" | null = !inShell ? null : os === "android" ? "button" : os === "ios" ? "swipe" : null;
export type BackDrag = { begin(): boolean; move(x: number, width: number): void; end(back: boolean, velocity?: number): void };
export type PredictiveBack = { phase: "begin" | "move" | "cancel" | "back"; progress: number };
export const PREDICTIVE_BACK_EVENT = "polar-back";

type Actions = { postMessage?: (message: string) => void };
type PredictiveBridge = { polarActions?: Actions; addEventListener: Window["addEventListener"]; removeEventListener: Window["removeEventListener"] };
type LeaveBridge = { polarActions?: Actions; polarDevice?: { leave?: () => void } };
type ImmersiveBridge = { polarActions?: Actions; polarDevice?: { immersive?: (on: boolean) => void; keepAwake?: (on: boolean) => void } };

export async function onSystemBack(handler: () => void, drag?: () => BackDrag | undefined): Promise<Unlisten> {
  if (systemBack === "swipe") return onBackSwipe(followSwipe(handler, drag));
  if (systemBack !== "button") return () => {};
  const listener = await onBackButtonPress(() => handler());
  const offPredictive = onPredictiveBack(followPredictive(handler, drag));
  return () => { offPredictive(); void listener.unregister(); };
}

let predictiveHearers = 0;

export function onPredictiveBack(handler: (step: PredictiveBack) => void, scope: PredictiveBridge = globalThis as unknown as PredictiveBridge): Unlisten {
  const actions = scope.polarActions;
  if (typeof actions?.postMessage !== "function") return () => {};
  const listener = (e: Event) => {
    const step = (e as CustomEvent<PredictiveBack>).detail;
    if (step && typeof step.phase === "string" && typeof step.progress === "number") handler(step);
  };
  scope.addEventListener(PREDICTIVE_BACK_EVENT, listener);
  if (predictiveHearers++ === 0) actions.postMessage("predictive-back:on");
  let gone = false;
  return () => {
    if (gone) return;
    gone = true;
    scope.removeEventListener(PREDICTIVE_BACK_EVENT, listener);
    if (--predictiveHearers === 0) actions.postMessage?.("predictive-back:off");
  };
}

function createDragFollower(handler: () => void, drag?: () => BackDrag | undefined) {
  let taken: BackDrag | undefined;
  return {
    begin(x: number, width: number) { const d = drag?.(); taken = d?.begin() ? d : undefined; taken?.move(x, width); },
    move: (x: number, width: number) => taken?.move(x, width),
    end(back: boolean, velocity?: number) { const was = taken; taken = undefined; if (was) was.end(back, velocity); else if (back) handler(); },
  };
}

export function followPredictive(
  handler: () => void, drag?: () => BackDrag | undefined, width: () => number = () => globalThis.innerWidth,
): (step: PredictiveBack) => void {
  const f = createDragFollower(handler, drag);
  let w = 0;
  return (step) => {
    if (step.phase === "begin") { w = width(); f.begin(step.progress * w, w); }
    else if (step.phase === "move") f.move(step.progress * w, w);
    else f.end(step.phase === "back");
  };
}

export function followSwipe(handler: () => void, drag?: () => BackDrag | undefined): (swipe: BackSwipe) => void {
  const f = createDragFollower(handler, drag);
  return (swipe) => {
    if (swipe.phase === "begin") f.begin(swipe.x, swipe.width);
    else if (swipe.phase === "move") f.move(swipe.x, swipe.width);
    else f.end(swipe.phase === "end" && swipeGoesBack(swipe), swipe.velocity);
  };
}

function postOrFallback(actions: Actions | undefined, msg: string, fallback?: () => void) {
  try { if (typeof actions?.postMessage === "function") actions.postMessage(msg); else fallback?.(); } catch {}
}

export function leaveApp(scope: LeaveBridge = globalThis as LeaveBridge, quit: () => Promise<void> = () => exit(0)): Promise<void> {
  if (typeof scope.polarActions?.postMessage === "function") { scope.polarActions.postMessage("leave"); return Promise.resolve(); }
  if (typeof scope.polarDevice?.leave === "function") { scope.polarDevice.leave(); return Promise.resolve(); }
  return quit();
}

export function keepScreenOn(on: boolean, scope: ImmersiveBridge = globalThis as ImmersiveBridge): void {
  if ((os === "ios" || os === "macos") && inShell) { void call<void>("player_keep_awake", { on }).catch(() => {}); return; }
  postOrFallback(scope.polarActions, on ? "awake:on" : "awake:off", () => scope.polarDevice?.keepAwake?.(on));
}

export const setImmersive = (on: boolean, scope: ImmersiveBridge = globalThis as ImmersiveBridge): void =>
  postOrFallback(scope.polarActions, on ? "immersive:on" : "immersive:off", () => scope.polarDevice?.immersive?.(on));
