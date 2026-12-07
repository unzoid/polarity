import { call, on, type Unlisten } from "./bridge";
import { os } from "./device";

export type NotePermission = "granted" | "denied" | "prompt";
export interface NativeNote { id: string; title: string; body: string; payload: string }
export interface PlannedNote extends NativeNote { at: number }

interface AndroidNotes { permission(): string; request?(): void; show?(json: string): void; plan?(json: string): void; ready?(): void }
type AndroidBridge = { polarNotes?: AndroidNotes; polarActions?: { postMessage?: (message: string) => void } };

const android = os === "android" && typeof window !== "undefined" ? (window as AndroidBridge).polarNotes : undefined;
export const systemPlansNotes = os === "android" || os === "ios";

function androidAsk(ask: "request" | "show" | "plan" | "ready", json?: string): void {
  const actions = (window as AndroidBridge).polarActions;
  if (typeof actions?.postMessage === "function") actions.postMessage(json === undefined ? `notes:${ask}` : `notes:${ask}:${json}`);
  else if (json === undefined) android?.[ask as "request" | "ready"]?.();
  else android?.[ask as "show" | "plan"]?.(json);
}

const asPermission = (v: unknown): NotePermission => (v === "granted" || v === "denied" ? v : "prompt");

export const notePermission = async (): Promise<NotePermission> =>
  asPermission(android ? android.permission() : await call<string>("notifications_permission").catch(() => "denied"));

const NO_DIALOG_MS = 1500;
const MAX_PERMISSION_WAIT_MS = 60_000;

export function askAndroidNotePermission(
  permission: () => unknown,
  request: () => void,
  opts: {
    noDialogMs?: number;
    maxWaitMs?: number;
    doc?: Pick<Document, "visibilityState" | "addEventListener" | "removeEventListener">;
    win?: Pick<Window, "addEventListener" | "removeEventListener">;
  } = {},
): Promise<NotePermission> {
  const initial = asPermission(permission());
  if (initial !== "prompt") return Promise.resolve(initial);
  const doc = opts.doc ?? document;
  const win = opts.win ?? window;
  return new Promise((done) => {
    let settled = false;
    let sawHideOrBlur = false;
    let noDialogTimer: ReturnType<typeof setTimeout> | undefined;
    let maxTimer: ReturnType<typeof setTimeout> | undefined;
    const finish = (p: NotePermission) => {
      if (settled) return;
      settled = true;
      clearTimeout(noDialogTimer);
      clearTimeout(maxTimer);
      doc.removeEventListener("visibilitychange", onVisibility);
      win.removeEventListener("focus", onFocus);
      win.removeEventListener("blur", onBlur);
      done(p);
    };
    const onBlur = () => {
      sawHideOrBlur = true;
      clearTimeout(noDialogTimer);
    };
    const onVisibility = () => {
      if (doc.visibilityState !== "visible") {
        sawHideOrBlur = true;
        clearTimeout(noDialogTimer);
        return;
      }
      const p = asPermission(permission());
      if (p !== "prompt" || sawHideOrBlur) finish(p);
    };
    const onFocus = () => {
      const p = asPermission(permission());
      if (p !== "prompt" || sawHideOrBlur) finish(p);
    };
    doc.addEventListener("visibilitychange", onVisibility);
    win.addEventListener("focus", onFocus);
    win.addEventListener("blur", onBlur);
    noDialogTimer = setTimeout(() => {
      if (!sawHideOrBlur) finish(asPermission(permission()));
    }, opts.noDialogMs ?? NO_DIALOG_MS);
    maxTimer = setTimeout(() => finish(asPermission(permission())), opts.maxWaitMs ?? MAX_PERMISSION_WAIT_MS);
    request();
    const after = asPermission(permission());
    if (after !== "prompt") finish(after);
  });
}

export async function askNotePermission(): Promise<NotePermission> {
  if (android) {
    return askAndroidNotePermission(() => android.permission(), () => androidAsk("request"));
  }
  return asPermission(await call<string>("notifications_request").catch(() => "denied"));
}

export async function showNote(note: NativeNote): Promise<void> {
  if (android) return androidAsk("show", JSON.stringify(note));
  await call("notifications_show", { note });
}

export async function planNotes(notes: PlannedNote[]): Promise<void> {
  if (!systemPlansNotes) return;
  if (android) return androidAsk("plan", JSON.stringify(notes));
  await call("notifications_plan", { notes });
}

export function onNoteClick(handler: (payload: string) => void): Unlisten {
  let unlisten: Unlisten | undefined;
  let stopped = false;
  const dom = (e: Event) => {
    const payload = (e as CustomEvent<unknown>).detail;
    if (typeof payload === "string") handler(payload);
  };
  if (android) {
    window.addEventListener("polar-note", dom);
    androidAsk("ready");
  } else {
    on<string>("notification://click", (p) => typeof p === "string" && handler(p)).then((u) => (stopped ? u() : (unlisten = u)));
    call<string | null>("notifications_take_launch").then((p) => !stopped && typeof p === "string" && handler(p)).catch(() => undefined);
  }
  return () => { stopped = true; window.removeEventListener("polar-note", dom); unlisten?.(); };
}
