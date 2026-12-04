import { memo, useEffect, useMemo, useState, type CSSProperties, type ReactNode } from "react";
import { EdgeBlur } from "./EdgeBlur";
import { LruMap } from "../lib/lru";
import { useFormFactor } from "../lib/ui";
import { artFocusX, focusPosition } from "../lib/ui";
import { loadReadable, pixelsOf } from "./TitleLogo";
import { nativeArtFocus, nativeArtFocusAvailable } from "../lib/platform";

type FocusResult = { focus: number; aspect: number };

const STORAGE_KEY = "polar.artFocus:v1";
const MAX_STORED = 200;

/** Each picture's subject (artFocusX) and shape, measured once: null when it can't be read. */
const found = new LruMap<string, Promise<FocusResult | null>>(256);
const resolvedFocus = new Map<string, FocusResult>();
let hydrated = false;
let saveTimer: number | undefined;

function rememberFocus(key: string, value: FocusResult) {
  resolvedFocus.delete(key);
  if (resolvedFocus.size >= MAX_STORED) {
    const oldest = resolvedFocus.keys().next().value;
    if (oldest !== undefined) resolvedFocus.delete(oldest);
  }
  resolvedFocus.set(key, value);
}

function hydrateFocus() {
  if (hydrated) return;
  hydrated = true;
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(STORAGE_KEY) : null;
    if (!raw) return;
    const entries = JSON.parse(raw) as [string, FocusResult][];
    if (!Array.isArray(entries)) return;
    for (const [k, v] of entries) {
      if (typeof k === "string" && v && typeof v.focus === "number" && typeof v.aspect === "number") {
        rememberFocus(k, v);
      }
    }
  } catch {
    // Storage unavailable or malformed.
  }
}

function scheduleSaveFocus() {
  if (saveTimer !== undefined || typeof window === "undefined") return;
  saveTimer = window.setTimeout(() => {
    saveTimer = undefined;
    try {
      if (typeof localStorage === "undefined") return;
      const entries = [...resolvedFocus.entries()].slice(-MAX_STORED);
      localStorage.setItem(STORAGE_KEY, JSON.stringify(entries));
    } catch {
      // Quota full or storage blocked.
    }
  }, 500);
}

const SAMPLE_W = 48;
/** The picture the system is asked about: wide enough for a face in a crowd to be found. */
const ASK_W = 480;

let askCanvas: HTMLCanvasElement | null = null;
let askCtx: CanvasRenderingContext2D | null = null;

/** `img` as a small JPEG data URL (encoded off-thread via toBlob when available); null when tainted. */
async function small(img: HTMLImageElement): Promise<string | null> {
  try {
    const h = Math.max(1, Math.round((img.naturalHeight / img.naturalWidth) * ASK_W));
    if (!askCanvas) {
      askCanvas = document.createElement("canvas");
      askCtx = askCanvas.getContext("2d");
    }
    if (!askCtx) return null;
    if (askCanvas.width !== ASK_W || askCanvas.height !== h) {
      askCanvas.width = ASK_W;
      askCanvas.height = h;
    } else {
      askCtx.clearRect(0, 0, ASK_W, h);
    }
    askCtx.drawImage(img, 0, 0, ASK_W, h);
    if (typeof askCanvas.toBlob === "function" && typeof FileReader !== "undefined") {
      const blob = await new Promise<Blob | null>((resolve) => askCanvas!.toBlob(resolve, "image/jpeg", 0.8));
      if (!blob) return null;
      return await new Promise<string | null>((resolve) => {
        const reader = new FileReader();
        reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : null);
        reader.onerror = () => resolve(null);
        reader.readAsDataURL(blob);
      });
    }
    return askCanvas.toDataURL("image/jpeg", 0.8);
  } catch {
    askCanvas = null;
    askCtx = null;
    return null;
  }
}

function measure(src: string): Promise<FocusResult | null> {
  hydrateFocus();
  const cached = resolvedFocus.get(src);
  if (cached) return Promise.resolve(cached);
  let f = found.get(src);
  if (!f) {
    f = loadReadable(src)
      .then(async (img) => {
        if (!img || !img.naturalWidth) return null;
        const aspect = img.naturalWidth / img.naturalHeight;
        // iOS finds the faces (or what draws the eye); elsewhere, and when it finds nothing, the busy part of the picture.
        const picture = nativeArtFocusAvailable ? await small(img) : null;
        const asked = picture ? await nativeArtFocus(picture) : null;
        if (asked !== null) return { focus: asked, aspect };
        const px = pixelsOf(img, SAMPLE_W);
        return px ? { focus: artFocusX(px, SAMPLE_W), aspect } : null;
      })
      .then((res) => {
        if (res) {
          rememberFocus(src, res);
          scheduleSaveFocus();
        }
        return res;
      })
      .catch(() => null);
    found.set(src, f);
  }
  return f;
}

function computeFocusX(m: FocusResult): number {
  const boxAspect = window.innerWidth / Math.min(window.innerHeight * 0.64, window.innerWidth * 1.5);
  return focusPosition(m.focus, boxAspect / m.aspect);
}

/**
 * A phone's title page shows a strip of a wide backdrop (detail.css, `--art-h` tall): this puts the strip on the
 * picture's subject rather than its middle, which often cuts the subject in half. `--art-x` for the art's
 * `object-position`, while `on`; the middle until the picture is measured, or when it can't be.
 */
export function useArtFocus(src: string | undefined, on: boolean): { style?: CSSProperties; placing: boolean } {
  hydrateFocus();
  const syncHit = src && on ? resolvedFocus.get(src) : undefined;
  // `at`: the picture the place was worked out for, so a new picture reads as still placing from its first render.
  const [placed, setPlaced] = useState<{ at: string; x: number | null } | undefined>(() =>
    syncHit && src ? { at: src, x: computeFocusX(syncHit) } : undefined,
  );
  useEffect(() => {
    if (!src || !on) return;
    const known = resolvedFocus.get(src);
    if (known) {
      setPlaced((prev) => (prev?.at === src ? prev : { at: src, x: computeFocusX(known) }));
      return;
    }
    let live = true;
    void measure(src).then((m) => {
      if (!live) return;
      // The art box: the screen's width, `--art-h` (min(64svh, 150vw)) tall.
      setPlaced({ at: src, x: m ? computeFocusX(m) : null });
    });
    return () => {
      live = false;
    };
  }, [src, on]);
  const x = syncHit ? computeFocusX(syncHit) : placed && placed.at === src ? placed.x : null;
  const style = useMemo(
    () => (x === null ? undefined : ({ "--art-x": `${Math.round(x * 100)}%` } as CSSProperties)),
    [x],
  );
  return {
    style,
    placing: !!src && on && !syncHit && placed?.at !== src,
  };
}

/**
 * A title page's art box (`.detail-bg`), its art placed on `src`'s subject on a phone (useArtFocus). While that's
 * being worked out it's marked `data-placing`, and the page's entrance waits for it (pageMotion.ts), so the art
 * doesn't shift sideways once the page is already in.
 */
/**
 * The progressive blur at the bottom of a title page's art when it scrolls with the page (`.detail-bg-fade`).
 * Uses 5 layers on desktop and 4 on phones to keep scroll compositing smooth without banding.
 */
export const DetailFade = memo(function DetailFade() {
  const phone = useFormFactor().form === "phone";
  return phone ? (
    <EdgeBlur className="detail-bg-fade" edge="bottom" layers={4} step={5.5} strength={1} />
  ) : (
    <EdgeBlur className="detail-bg-fade" edge="bottom" layers={5} step={2.1} curve={1.55} />
  );
});

export const DetailArt = memo(function DetailArt({ src, children }: { src: string | undefined; children: ReactNode }) {
  const { style, placing } = useArtFocus(src, useFormFactor().form === "phone");
  return (
    <div className="detail-bg" aria-hidden style={style} data-placing={placing || undefined}>
      {children}
    </div>
  );
});
