import { call, inShell } from "./bridge";
import { os } from "./device";

export const nativeDialogsAvailable = os === "ios" && inShell;
export type Anchor = { x: number; y: number; width: number; height: number };
export type DialogAction = {
  id: string;
  label: string;
  style: "default" | "cancel" | "destructive";
  checked?: boolean;
  group?: number;
  symbol?: string;
  children?: DialogAction[];
};
export type NativeDialog = { kind: "alert" | "sheet" | "menu"; title?: string; message?: string; actions: DialogAction[]; anchor?: Anchor };

export const showNativeDialog = (dialog: NativeDialog) => call<string | null>("native_dialog", { dialog });
export const shareNatively = (share: { text: string; url?: string; anchor?: Anchor }) => call<void>("native_share", { share });
export function anchorOf(el: Element | null | undefined): Anchor | undefined {
  if (!el) return undefined;
  const r = el.getBoundingClientRect();
  return { x: r.x, y: r.y, width: r.width, height: r.height };
}
