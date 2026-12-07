/**
 * Tracks whether a `<Player>` screen is actively mounted so background account/auth
 * events can defer destructive gate unmounts until playback exits.
 *
 * Reference-counted with a short release grace so episode/source switches that
 * unmount and immediately remount `<Player>` never flap to idle.
 */
const IDLE_GRACE_MS = 300;

let activeCount = 0;
let active = false;
let idleTimer: ReturnType<typeof setTimeout> | null = null;
const idleListeners = new Set<() => void>();

export function setPlaybackActive(on: boolean): void {
  if (on) {
    activeCount += 1;
    if (idleTimer !== null) {
      clearTimeout(idleTimer);
      idleTimer = null;
    }
    active = true;
    return;
  }
  if (activeCount > 0) activeCount -= 1;
  if (activeCount > 0 || !active || idleTimer !== null) return;
  idleTimer = setTimeout(() => {
    idleTimer = null;
    if (activeCount > 0) return;
    active = false;
    for (const fn of [...idleListeners]) {
      try {
        fn();
      } catch {
        /* isolate listener failures */
      }
    }
  }, IDLE_GRACE_MS);
}

export function isPlaybackActive(): boolean {
  return active;
}

export function onPlaybackIdle(fn: () => void): () => void {
  idleListeners.add(fn);
  return () => {
    idleListeners.delete(fn);
  };
}
