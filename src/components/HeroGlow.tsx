import { memo, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { LruMap } from "../lib/lru";
import { glowColor, glowScrim, glowSpotlight, type Rgb } from "../lib/ui";
import { usePageOnTop } from "./BackdropTrailer";
import { loadReadable, pixelsOf } from "./TitleLogo";

const STORAGE_KEY = "polar.heroGlow:v1";
const MAX_STORED = 128;

/** Each picture's colour, measured once: null when it can't be read. */
const colours = new LruMap<string, Promise<Rgb | null>>(256);
const resolvedColours = new Map<string, Rgb>();
let hydrated = false;
let saveTimer: number | undefined;

function rememberColour(key: string, value: Rgb) {
  resolvedColours.delete(key);
  if (resolvedColours.size >= MAX_STORED) {
    const oldest = resolvedColours.keys().next().value;
    if (oldest !== undefined) resolvedColours.delete(oldest);
  }
  resolvedColours.set(key, value);
}

function hydrateColours() {
  if (hydrated) return;
  hydrated = true;
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(STORAGE_KEY) : null;
    if (!raw) return;
    const entries = JSON.parse(raw) as [string, Rgb][];
    if (!Array.isArray(entries)) return;
    for (const [k, v] of entries) {
      if (typeof k === "string" && Array.isArray(v) && v.length === 3) rememberColour(k, v as Rgb);
    }
  } catch {
    // Storage unavailable or malformed.
  }
}

function scheduleSaveColours() {
  if (saveTimer !== undefined || typeof window === "undefined") return;
  saveTimer = window.setTimeout(() => {
    saveTimer = undefined;
    try {
      if (typeof localStorage === "undefined") return;
      const entries = [...resolvedColours.entries()].slice(-MAX_STORED);
      localStorage.setItem(STORAGE_KEY, JSON.stringify(entries));
    } catch {
      // Quota full or storage blocked.
    }
  }, 500);
}

/** Glows showing on the page on top (Home's and the Anime tab's can both be mounted). */
let lighting = 0;

/** Pixels across the part measured: plenty for a colour. */
const SAMPLE_W = 24;
/**
 * The part of a backdrop a phone's featured card shows (cards.css): the middle third or so across, all the way
 * down. The colour comes from what's seen, not from the sides the card crops away.
 */
const SHOWN = { x0: 0.32, y0: 0, x1: 0.68, y1: 1, scrim: 0 };
/** Elsewhere the card shows the whole backdrop. */
const WHOLE = { x0: 0, y0: 0, x1: 1, y1: 1, scrim: 0 };

/** What the card shows of the backdrop: a phone's middle third, or (elsewhere) the whole of it. */
export type GlowArea = "middle" | "whole";

function measure(src: string, area: GlowArea): Promise<Rgb | null> {
  hydrateColours();
  const key = `${area} ${src}`;
  const sync = resolvedColours.get(key);
  if (sync) return Promise.resolve(sync);
  let c = colours.get(key);
  if (!c) {
    c = loadReadable(src)
      .then((img) => {
        const px = img && pixelsOf(img, SAMPLE_W, area === "middle" ? SHOWN : WHOLE);
        const rgb = px ? glowColor(px, SAMPLE_W) : null;
        if (rgb) {
          rememberColour(key, rgb);
          scheduleSaveColours();
        }
        return rgb;
      })
      .catch(() => null);
    colours.set(key, c);
  }
  return c;
}

/**
 * Home behind its featured title, as Netflix's: the page takes a dark shade of the art's colour (`glowColor`),
 * strongest at the top and fading evenly down the window into the page, on a phone and elsewhere alike. The colour
 * changes with the title, eased (cards.css); the next title's is measured ahead, so it's ready when the card turns.
 * Until a colour is known, nothing shows.
 */
export const HeroGlow = memo(function HeroGlow({
  src,
  next,
  area = "whole",
  onColor,
}: {
  src?: string;
  next?: string;
  area?: GlowArea;
  onColor?: (scrim: Rgb) => void;
}) {
  hydrateColours();
  const syncColour = src ? (resolvedColours.get(`${area} ${src}`) ?? null) : null;
  const [colour, setColour] = useState<Rgb | null>(syncColour);
  const ref = useRef<HTMLDivElement>(null);
  const onTop = usePageOnTop(ref);
  const onColorRef = useRef(onColor);
  onColorRef.current = onColor;
  const shownColour = syncColour ?? colour;
  // While it shows on the page on top, the top bar leaves its dark shade off (shell.css): it would dim the glow.
  const lit = !!shownColour && onTop;
  useEffect(() => {
    if (!lit) return;
    lighting++;
    document.documentElement.dataset.heroGlow = "";
    return () => {
      if (--lighting === 0) delete document.documentElement.dataset.heroGlow;
    };
  }, [lit]);
  useEffect(() => {
    if (!src) return;
    const cached = resolvedColours.get(`${area} ${src}`);
    if (cached) {
      setColour(cached);
      onColorRef.current?.(glowScrim(cached));
      if (next) void measure(next, area);
      return;
    }
    let live = true;
    void measure(src, area).then((c) => {
      if (!live || !c) return;
      setColour(c);
      onColorRef.current?.(glowScrim(c));
    });
    if (next) void measure(next, area);
    return () => {
      live = false;
    };
  }, [src, next, area]);
  const style = useMemo(() => {
    if (!shownColour) return undefined;
    const hi = glowSpotlight(shownColour);
    return { "--glow": `rgb(${shownColour.join(" ")})`, "--glow-hi": `rgb(${hi.join(" ")})` } as CSSProperties;
  }, [shownColour]);
  return <div ref={ref} className="hero-glow" aria-hidden data-shown={!!shownColour} style={style} />;
});
