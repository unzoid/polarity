import { createAvatar, type Style } from "@dicebear/core";
import { avatarDef, type AvatarStyle } from "../lib/account";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
const styles = new Map<AvatarStyle, Promise<Style<any>>>();

function loadStyle(style: AvatarStyle) {
  let pending = styles.get(style);
  if (!pending) {
    pending =
      style === "glass"
        ? import("@dicebear/glass")
        : style === "thumbs"
          ? import("@dicebear/thumbs")
          : import("@dicebear/notionists");
    styles.set(style, pending);
  }
  return pending.catch((err) => {
    styles.delete(style);
    throw err;
  });
}

/** Pace synchronous SVG synthesis to at most 2 avatars per animation frame so avatar pickers never stall input. */
const BATCH_PER_FRAME = 2;
const queue: (() => void)[] = [];
let scheduled = false;
let ranThisFrame = 0;

function flushBatch() {
  scheduled = false;
  ranThisFrame = 0;
  while (ranThisFrame < BATCH_PER_FRAME && queue.length > 0) {
    ranThisFrame++;
    queue.shift()!();
  }
  if (queue.length > 0 || ranThisFrame > 0) scheduleBatch();
}

function scheduleBatch() {
  if (scheduled) return;
  scheduled = true;
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(flushBatch);
  else setTimeout(flushBatch, 0);
}

function runPaced<T>(fn: () => T): Promise<T> {
  if (ranThisFrame < BATCH_PER_FRAME && queue.length === 0) {
    ranThisFrame++;
    scheduleBatch();
    try {
      return Promise.resolve(fn());
    } catch (err) {
      return Promise.reject(err);
    }
  }
  return new Promise<T>((resolve, reject) => {
    queue.push(() => {
      try {
        resolve(fn());
      } catch (err) {
        reject(err);
      }
    });
    scheduleBatch();
  });
}

/** An avatar's DiceBear art as a data URI. Each style is its own chunk so cold start only loads the style in use. */
export async function avatarArt(id: string) {
  const a = avatarDef(id);
  const mod = await loadStyle(a.style);
  return runPaced(() =>
    createAvatar(mod, {
      seed: a.seed,
      // The tile paints the background; the art sits on top of it.
      backgroundColor: ["transparent"],
      ...(a.style === "thumbs" ? { scale: 90, ...(a.ink ? { shapeColor: [a.ink] } : {}) } : {}),
    }).toDataUri(),
  );
}
