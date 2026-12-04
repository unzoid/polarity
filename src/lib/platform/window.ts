import { getCurrentWebview } from "@tauri-apps/api/webview";
import { LogicalSize, PhysicalPosition, PhysicalSize } from "@tauri-apps/api/dpi";
import { currentMonitor, getCurrentWindow } from "@tauri-apps/api/window";
import { call, type Unlisten } from "./bridge";
import { isDesktop, os } from "./device";

export type Bounds = { x: number; y: number; width: number; height: number };
export type WorkArea = Bounds & { scale: number };
export type FileDrag = { type: "enter"; paths: string[] } | { type: "leave" } | { type: "drop" };

export interface AppWindow {
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  close(): Promise<void>;
  isMinimized(): Promise<boolean>;
  isFullscreen(): Promise<boolean>;
  setFullscreen(on: boolean): Promise<void>;
  setSystemBarsHidden(hidden: boolean): Promise<void>;
  onFocusChanged(handler: (focused: boolean) => void): Promise<Unlisten>;
  onResized(handler: () => void): Promise<Unlisten>;
  setZoom(scale: number): Promise<void>;
  canPin(): Promise<boolean>;
  setAlwaysOnTop(on: boolean): Promise<void>;
  setLocked(locked: boolean): Promise<void>;
  isMaximized(): Promise<boolean>;
  maximize(): Promise<void>;
  unmaximize(): Promise<void>;
  bounds(): Promise<Bounds>;
  setBounds(b: Bounds): Promise<void>;
  workArea(): Promise<WorkArea | null>;
  setMinSize(size: { width: number; height: number } | null): Promise<void>;
  setDecorations(on: boolean): Promise<void>;
}

const win = () => getCurrentWindow();

export const appWindow: AppWindow = {
  minimize: () => win().minimize(),
  toggleMaximize: () => win().toggleMaximize(),
  close: () => win().close(),
  isMinimized: () => win().isMinimized(),
  isFullscreen: () => (isDesktop ? win().isFullscreen() : Promise.resolve(false)),
  setFullscreen: (on) => (isDesktop ? win().setFullscreen(on) : Promise.resolve()),
  setSystemBarsHidden: (hidden) => (os === "ios" ? call<void>("player_system_bars", { hidden }) : Promise.resolve()),
  onFocusChanged: (handler) => win().onFocusChanged(({ payload }) => handler(payload)),
  onResized: (handler) => win().onResized(() => handler()),
  setZoom: (scale) => getCurrentWebview().setZoom(scale),
  canPin: () => (isDesktop ? call<boolean>("window_can_pin").catch(() => false) : Promise.resolve(false)),
  setAlwaysOnTop: (on) => win().setAlwaysOnTop(on),
  setLocked: async (locked) => {
    const w = win();
    await Promise.all([w.setResizable(!locked), w.setMinimizable(!locked), w.setMaximizable(!locked)]);
  },
  isMaximized: () => win().isMaximized(),
  maximize: () => win().maximize(),
  unmaximize: () => win().unmaximize(),
  bounds: async () => {
    const [pos, size] = await Promise.all([win().outerPosition(), win().innerSize()]);
    return { x: pos.x, y: pos.y, width: size.width, height: size.height };
  },
  setBounds: async (b) => {
    await win().setSize(new PhysicalSize(b.width, b.height));
    await win().setPosition(new PhysicalPosition(b.x, b.y));
  },
  workArea: async () => {
    const m = await currentMonitor();
    if (!m) return null;
    const { position: p, size: s } = m.workArea;
    return { x: p.x, y: p.y, width: s.width, height: s.height, scale: m.scaleFactor };
  },
  setMinSize: (size) => win().setMinSize(size ? new LogicalSize(size.width, size.height) : null),
  setDecorations: (on) => (isDesktop && os === "windows" ? win().setDecorations(on) : Promise.resolve()),
};

export const onFileDrag = (handler: (e: FileDrag) => void): Promise<Unlisten> =>
  getCurrentWebview().onDragDropEvent(({ payload: p }) => {
    if (p.type === "enter") handler({ type: "enter", paths: p.paths });
    else if (p.type === "leave" || p.type === "drop") handler({ type: p.type });
  });
