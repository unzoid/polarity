import type { Bounds, WorkArea } from "../../lib/platform/window";

export type { Bounds, WorkArea };

export interface MiniHost {
  isFullscreen(): Promise<boolean>;
  setFullscreen(on: boolean): Promise<void>;
  isMaximized(): Promise<boolean>;
  maximize(): Promise<void>;
  unmaximize(): Promise<void>;
  bounds(): Promise<Bounds>;
  setBounds(b: Bounds): Promise<void>;
  workArea(): Promise<WorkArea | null>;
  setMinSize(size: { width: number; height: number } | null): Promise<void>;
  setAlwaysOnTop(on: boolean): Promise<void>;
}

export const APP_MIN = { width: 960, height: 600 };
export const MINI_MIN = { width: 320, height: 180 };
const MARGIN = 24;

export function miniBounds(area: WorkArea): Bounds {
  const s = area.scale || 1;
  const width = Math.round(Math.min(640, Math.max(360, area.width / s / 4)) * s);
  const height = Math.round((width * 9) / 16);
  const margin = Math.round(MARGIN * s);
  return { x: area.x + area.width - width - margin, y: area.y + area.height - height - margin, width, height };
}

export function createMiniWindow(host: MiniHost, onChange: (mini: boolean) => void) {
  let mini = false;
  let saved: { bounds: Bounds; maximized: boolean; fullscreen: boolean } | null = null;
  let queue = Promise.resolve();

  const restore = async () => {
    const was = saved;
    saved = null;
    await Promise.allSettled([host.setAlwaysOnTop(false), host.setMinSize(APP_MIN)]);
    if (!was) return;
    await host.setBounds(was.bounds).catch(() => {});
    if (was.maximized) await host.maximize().catch(() => {});
    if (was.fullscreen) await host.setFullscreen(true).catch(() => {});
  };

  const set = (next: () => boolean) => (queue = queue.then(async () => {
    const on = next();
    if (on === mini) return;
    if (!on) { await restore(); mini = false; return onChange(false); }
    try {
      const fullscreen = await host.isFullscreen();
      if (fullscreen) await host.setFullscreen(false);
      const maximized = await host.isMaximized();
      if (maximized) await host.unmaximize();
      saved = { bounds: await host.bounds(), maximized, fullscreen };
      const area = await host.workArea();
      if (!area) throw new Error("no screen");
      await host.setMinSize(MINI_MIN);
      await host.setBounds(miniBounds(area));
      await host.setAlwaysOnTop(true);
      mini = true;
    } catch {
      await restore();
      mini = false;
    }
    onChange(mini);
  }));

  return {
    get mini() { return mini; },
    enter: () => set(() => true),
    leave: () => set(() => false),
    toggle: () => set(() => !mini),
  };
}

export type MiniWindow = ReturnType<typeof createMiniWindow>;
