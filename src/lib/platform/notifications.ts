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

export async function askNotePermission(): Promise<NotePermission> {
  if (android) {
    androidAsk("request");
    return new Promise((done) => {
      const look = () => {
        const p = asPermission(android.permission());
        if (p !== "prompt" || document.visibilityState === "visible") {
          document.removeEventListener("visibilitychange", look);
          window.removeEventListener("focus", look);
          done(p);
        }
      };
      setTimeout(() => { document.addEventListener("visibilitychange", look); window.addEventListener("focus", look); }, 300);
    });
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
