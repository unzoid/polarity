import { memo, useEffect, useMemo, useState, type CSSProperties } from "react";
import { avatarDef } from "../lib/account";
import { LruMap } from "../lib/lru";
import { GLASS_AVATARS } from "./glassAvatars";

/** Rendered SVGs by avatar id: cached in memory and localStorage so repeat launches skip DiceBear altogether. */
const STORAGE_PREFIX = "polar.avatar:v1:";
const cache = new LruMap<string, string>(128);
const inFlight = new Map<string, Promise<string>>();
const baseStyleCache = new Map<string, CSSProperties>();
let art: Promise<typeof import("./avatarArt")> | undefined;

function readCachedAvatar(key: string): string | undefined {
  const pre = GLASS_AVATARS[key];
  if (pre) return pre;
  const mem = cache.get(key);
  if (mem) return mem;
  try {
    const stored = typeof localStorage !== "undefined" ? localStorage.getItem(STORAGE_PREFIX + key) : null;
    if (stored && stored.startsWith("data:image/svg+xml")) {
      cache.set(key, stored);
      return stored;
    }
  } catch {
    // Storage unavailable or blocked.
  }
  return undefined;
}

function writeCachedAvatar(key: string, uri: string) {
  cache.set(key, uri);
  try {
    if (typeof localStorage !== "undefined") localStorage.setItem(STORAGE_PREFIX + key, uri);
  } catch {
    // Quota full or blocked: in-memory cache still holds it for this session.
  }
}

function tileStyle(from: string, to: string): CSSProperties {
  const key = `${from}|${to}`;
  let s = baseStyleCache.get(key);
  if (!s) {
    s = { "--avatar-from": from, "--avatar-to": to } as CSSProperties;
    baseStyleCache.set(key, s);
  }
  return s;
}

/** The art for `key`: at once when it's been drawn before, else once DiceBear's chunk has loaded. */
function useAvatarUri(key: string) {
  const syncUri = readCachedAvatar(key);
  const [asyncState, setAsyncState] = useState<{ key: string; uri: string } | undefined>();
  useEffect(() => {
    if (syncUri) return;
    let live = true;
    let job = inFlight.get(key);
    if (!job) {
      job = (art ??= import("./avatarArt")).then(({ avatarArt }) => avatarArt(key)).then((rendered) => {
        writeCachedAvatar(key, rendered);
        inFlight.delete(key);
        return rendered;
      });
      inFlight.set(key, job);
    }
    job.then(
      (rendered) => {
        if (live) setAsyncState({ key, uri: rendered });
      },
      // The chunk didn't load (offline, or the page is going away mid-load, which WebKit
      // reports as a failed import): the tile shows its colours only, and the next avatar tries again.
      () => {
        inFlight.delete(key);
        art = undefined;
      },
    );
    return () => {
      live = false;
    };
  }, [key, syncUri]);
  return syncUri ?? (asyncState?.key === key ? asyncState.uri : undefined);
}

/** A profile avatar: a colour tile with DiceBear art. Scales with its box. */
export const Avatar = memo(function Avatar({ id, className, style }: { id: string; className?: string; style?: CSSProperties }) {
  const a = avatarDef(id);
  const uri = useAvatarUri(a.id);
  const mergedStyle = useMemo(
    () => (style ? ({ ...style, "--avatar-from": a.from, "--avatar-to": a.to } as CSSProperties) : tileStyle(a.from, a.to)),
    [style, a.from, a.to],
  );
  return (
    <span className={className ? `avatar ${className}` : "avatar"} data-style={a.style} style={mergedStyle} aria-hidden>
      {uri && <img src={uri} alt="" decoding="async" draggable={false} />}
    </span>
  );
});
