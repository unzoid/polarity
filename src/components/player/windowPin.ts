export interface PinWindow {
  setAlwaysOnTop(on: boolean): Promise<void>;
  setLocked(locked: boolean): Promise<void>;
  isFullscreen(): Promise<boolean>;
  setFullscreen(on: boolean): Promise<void>;
}

export function createWindowPin(w: PinWindow, onChange: (pinned: boolean) => void) {
  let pinned = false;
  let queue = Promise.resolve();
  const set = (next: () => boolean) => (queue = queue.then(async () => {
    const on = next();
    if (on === pinned) return;
    try {
      if (on && (await w.isFullscreen())) await w.setFullscreen(false);
      await w.setAlwaysOnTop(on);
      await w.setLocked(on);
      pinned = on;
    } catch {
      await Promise.allSettled([w.setAlwaysOnTop(false), w.setLocked(false)]);
      pinned = false;
    }
    onChange(pinned);
  }));
  return {
    get pinned() { return pinned; },
    pin: () => set(() => true),
    unpin: () => set(() => false),
    toggle: () => set(() => !pinned),
    setFullscreen: async (on: boolean) => { if (on) await set(() => false); await w.setFullscreen(on); },
  };
}

export type WindowPin = ReturnType<typeof createWindowPin>;
