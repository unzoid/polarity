import { memo, useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Img, type ImgProps } from "./Img";
import { api } from "../lib/api";
import { LruMap, LruSet } from "../lib/lru";
import {
  backdropLuminance,
  chooseLogo,
  clearShare,
  currentLogoScheme,
  imageBroken,
  imageLoaded,
  markImageBroken,
  markImageLoaded,
  measureInk,
  pageLuminance,
  scrimLevel,
  type Ink,
  type LogoLook,
  type LogoScheme,
  type LogoShape,
  type LogoSpot,
} from "../lib/ui";

type TitleLogoProps = ImgProps & {
  src?: string;
  /** All of the title's logos, the metadata language first (`MetaPreview.logos`); used only when it holds `src`. */
  logos?: string[];
  /** The picture behind the logo, and where the logo sits on it (`LOGO_SPOTS`). Without them the page is taken as dark. */
  backdrop?: string;
  spot?: LogoSpot;
};

const SCROLL_CONTAINER = ".scroll, .dk-scroll, .ph-scroll";

/**
 * A title treatment (logo) that stays readable on the picture behind it (#215). The logo's ink and the backdrop
 * where it sits (after the page's gradient) are measured off separate CORS requests, so the visible <img> never
 * waits for them; a host that sends no CORS headers is read through the app instead (#354). Then the first of
 * the title's logos that reads there is shown, or, when none does, the first drawn as a white silhouette (one
 * dark ink) or with a halo (`lib/ui/logoContrast.ts`). A picture that isn't shaped like a logo (a cover handed
 * over as one, #371) is never shown: the next is tried. Until that's measured
 * the logo keeps its place unseen. When no logo is left, or neither the logos nor the backdrop can be measured
 * (not even through the app), `onFail` is called so the caller shows the name. A picture that couldn't be
 * measured is named in the console by its host.
 */
export const TitleLogo = memo(function TitleLogo({ logos, backdrop, spot, onReady, ...props }: TitleLogoProps & { onReady?: () => void }) {
  const { src, onFail, onLoad } = props;
  const highPriority = !!spot || props.loading === "eager";
  const imgRef = useRef<HTMLImageElement>(null);
  // Defer low-priority card logo probes until near a scroll viewport; hero/detail logos and uncontained mounts probe immediately.
  const [inView, setInView] = useState(highPriority);
  useEffect(() => {
    if (highPriority || inView) return;
    const node = imgRef.current;
    const root = node?.closest(SCROLL_CONTAINER) ?? null;
    if (!node || !root || typeof IntersectionObserver === "undefined") {
      setInView(true);
      return;
    }
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setInView(true);
          io.disconnect();
        }
      },
      { root, rootMargin: "200px 200px" },
    );
    io.observe(node);
    return () => io.disconnect();
  }, [highPriority, inView]);

  const choice = useLogoChoice(src, logos, backdrop, spot, highPriority || inView, highPriority);
  const named = choice === "unsure" || choice === "none";
  const callbacks = useRef({ onFail, onLoad, onReady });
  callbacks.current = { onFail, onLoad, onReady };

  useEffect(() => {
    if (named) callbacks.current.onFail?.();
  }, [named]);

  // Ready once the chosen logo is measured and its picture is in: the page around it may show (useReadyTogether).
  const [, loadedOne] = useState(0);
  const chosenSrc = typeof choice === "object" ? choice.src : undefined;
  const ready = !!src && (named || (!!chosenSrc && (imageLoaded(chosenSrc) || imageBroken(chosenSrc))));
  useEffect(() => {
    if (ready) callbacks.current.onReady?.();
  }, [ready]);

  const handleLoad = useCallback((e: React.SyntheticEvent<HTMLImageElement>) => {
    loadedOne((n) => n + 1);
    callbacks.current.onLoad?.(e);
  }, []);

  if (named) return null;
  const look = choice?.look ?? "as-is";
  return (
    <Img
      {...props}
      ref={imgRef}
      src={chosenSrc ?? src}
      onLoad={handleLoad}
      data-logo-look={look === "as-is" ? undefined : look}
      data-logo-pending={choice ? undefined : ""}
    />
  );
});

const schemeListeners = new Set<() => void>();
let schemeObserver: MutationObserver | null = null;

function subscribeScheme(onChange: () => void) {
  if (typeof MutationObserver === "undefined" || typeof document === "undefined") return () => {};
  schemeListeners.add(onChange);
  if (!schemeObserver) {
    schemeObserver = new MutationObserver(() => {
      for (const listener of schemeListeners) listener();
    });
    schemeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-scheme"] });
  }
  return () => {
    schemeListeners.delete(onChange);
    if (schemeListeners.size === 0 && schemeObserver) {
      schemeObserver.disconnect();
      schemeObserver = null;
    }
  };
}

function useLogoScheme(): LogoScheme {
  return useSyncExternalStore(subscribeScheme, currentLogoScheme, (): LogoScheme => "dark");
}

/** The cache key of a logo's choice: its candidates, the active scheme (for `onPage` spots) and the spot on the backdrop. */
function choiceId(src: string, logos?: string[], backdrop?: string, spot?: LogoSpot, scheme: LogoScheme = currentLogoScheme()) {
  const candidates = logos?.includes(src) ? logos.slice(0, MAX_CANDIDATES) : [src];
  const level = spot ? scrimLevel(spot, scheme) : undefined;
  const lightPage = !!(spot?.onPage && scheme === "light");
  const behindKey = backdrop && spot ? `${backdrop} ${spot.x0} ${spot.y0} ${spot.x1} ${spot.y1} ${spot.scrim} ${level}` : lightPage ? "light" : "dark";
  return { candidates, lightPage, id: `${candidates.join(" ")}|${behindKey}` };
}

/**
 * Whether {@link TitleLogo} is done for these arguments: its choice is made and the chosen picture loaded (or
 * failed), or no logo will show (the name does). Synchronous, so a page whose logo is in already shows at once.
 */
export function logoReady(src: string, logos?: string[], backdrop?: string, spot?: LogoSpot) {
  hydrateChoices();
  const choice = choices.get(choiceId(src, logos, backdrop, spot).id);
  if (choice === undefined) return false;
  if (typeof choice === "string") return true;
  return imageLoaded(choice.src) || imageBroken(choice.src);
}

/**
 * {@link TitleLogo}'s choice for a screen that draws the logo itself (the player's loading screen, #391): the
 * logo to show and how, "none" or "unsure" when the name shows instead, undefined while it's being measured.
 */
export function useLogoChoice(
  src: string | undefined,
  logos?: string[],
  backdrop?: string,
  spot?: LogoSpot,
  enabled = true,
  priority = true,
): Choice | undefined {
  hydrateChoices();
  const scheme = useLogoScheme();
  const { candidates, lightPage, id } = src ? choiceId(src, logos, backdrop, spot, scheme) : { candidates: [] as string[], lightPage: false, id: "" };
  // The choice lives in the module's cache, so a new title never shows the last one's for a frame.
  const choice = id ? choices.get(id) : undefined;
  const [, setMeasured] = useState(0);
  useEffect(() => {
    if (!enabled || !candidates.length || choices.has(id)) return;
    let live = true;
    void measureChoice(id, candidates, lightPage, backdrop, spot, scheme, priority).then(() => {
      if (live) setMeasured((n) => n + 1);
    });
    return () => {
      live = false;
    };
    // `candidates` and `spot` are new each render; `id` says when they (or `scheme` for onPage spots) change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, enabled, priority]);
  return candidates.length ? choice : undefined;
}

/**
 * Makes {@link TitleLogo}'s choice ahead of it, for a logo on a dark page with no spot (a title's art), and loads the
 * chosen picture: the pointer resting on a poster, so the title opening from it has its logo with its art.
 */
export function warmLogo(src: string | undefined, logos?: string[]) {
  if (!src) return;
  hydrateChoices();
  const { candidates, lightPage, id } = choiceId(src, logos);
  const done = choices.get(id);
  void (done !== undefined ? Promise.resolve(done) : measureChoice(id, candidates, lightPage, undefined, undefined, currentLogoScheme(), true)).then((c) => {
    if (typeof c === "object") preloadChosen(c.src);
  });
}

const preloadedChosen = new LruSet<string>(300);
function preloadChosen(src: string) {
  if (preloadedChosen.has(src) || imageLoaded(src) || imageBroken(src)) return;
  preloadedChosen.add(src);
  const img = new Image();
  img.decoding = "async";
  img.onload = () => markImageLoaded(src);
  img.onerror = () => markImageBroken(src);
  img.src = src;
}

/** Concurrency cap for background card probes so mounting a shelf of 20 landscape cards doesn't flood network/canvas. */
const MAX_CARD_PROBES = 4;
let activeCardProbes = 0;
const cardProbeQueue: (() => void)[] = [];

function runWithProbeBudget<T>(priority: boolean, fn: () => Promise<T>): Promise<T> {
  if (priority) return fn();
  if (activeCardProbes < MAX_CARD_PROBES) {
    activeCardProbes++;
    return fn().finally(releaseCardProbe);
  }
  return new Promise<T>((resolve, reject) => {
    cardProbeQueue.push(() => {
      activeCardProbes++;
      fn().then(resolve, reject).finally(releaseCardProbe);
    });
  });
}

function releaseCardProbe() {
  activeCardProbes = Math.max(0, activeCardProbes - 1);
  const next = cardProbeQueue.shift();
  if (next) next();
}

/** Measures a choice once at a time per id (a warm-up and the logo on screen share it) and keeps it in the cache. */
function measureChoice(
  id: string,
  candidates: string[],
  lightPage: boolean,
  backdrop?: string,
  spot?: LogoSpot,
  scheme: LogoScheme = currentLogoScheme(),
  priority = true,
): Promise<Choice> {
  hydrateChoices();
  const running = measuring.get(id);
  if (running) return running;
  const gen = generation;
  const p = runWithProbeBudget(priority, async () => {
    if (gen !== generation) return "unsure" as Choice;
    const behind = backdrop && spot ? measureBackdrop(backdrop, spot, scheme) : Promise.resolve(pageLuminance(spot, scheme));
    const [lum, first] = await Promise.all([behind, measureLogo(candidates[0])]);
    if (gen !== generation) return "unsure" as Choice;
    if (candidates.length === 1) return chooseLogo(candidates, [first.ink], lum, [first.shape], lightPage);
    // Fast-path: when the primary logo already reads cleanly as-is on the measured backdrop, skip downloading & scanning fallback logos 1..5.
    if (lum !== null) {
      const fast = chooseLogo([candidates[0]], [first.ink], lum, [first.shape], lightPage);
      if (typeof fast === "object" && fast.look === "as-is") return fast;
    }
    const rest = await Promise.all(candidates.slice(1).map(measureLogo));
    if (gen !== generation) return "unsure" as Choice;
    const measured = [first, ...rest];
    return chooseLogo(
      candidates,
      measured.map((m) => m.ink),
      lum,
      measured.map((m) => m.shape),
      lightPage,
    );
  })
    // Whatever goes wrong measuring, the name shows rather than an error escaping.
    .catch((): Choice => "unsure")
    .then((c) => {
      if (gen === generation) {
        choices.set(id, c);
        measuring.delete(id);
        if (c !== "unsure") {
          rememberPersistedChoice(id, c);
          scheduleSaveChoices();
        }
      }
      return c;
    });
  measuring.set(id, p);
  return p;
}

/** The logo to show and how, "none" when no candidate is shaped like a logo, or "unsure" when nothing could be measured. */
export type Choice = { src: string; look: LogoLook } | "unsure" | "none";

/** More logos than this aren't measured (each is a request). */
const MAX_CANDIDATES = 6;

const STORAGE_KEY = "polar.logoChoices:v1";
const MAX_PERSISTED = 240;
const MAX = 300;
const choices = new LruMap<string, Choice>(MAX);
const persistedChoices = new Map<string, Choice>();
const measuring = new Map<string, Promise<Choice>>();
const logos = new LruMap<string, Promise<MeasuredLogo>>(MAX);
const behinds = new LruMap<string, Promise<number | null>>(MAX);
const readables = new LruMap<string, Promise<HTMLImageElement | null>>(MAX);
const pendingLoads = new Set<() => void>();
let generation = 0;
let hydrated = false;
let saveTimer: number | undefined;

function rememberPersistedChoice(key: string, value: Choice) {
  persistedChoices.delete(key);
  if (persistedChoices.size >= MAX_PERSISTED) {
    const oldest = persistedChoices.keys().next().value;
    if (oldest !== undefined) persistedChoices.delete(oldest);
  }
  persistedChoices.set(key, value);
}

function hydrateChoices() {
  if (hydrated) return;
  hydrated = true;
  try {
    const raw = typeof localStorage !== "undefined" ? localStorage.getItem(STORAGE_KEY) : null;
    if (!raw) return;
    const entries = JSON.parse(raw) as [string, Choice][];
    if (!Array.isArray(entries)) return;
    for (const [k, v] of entries) {
      if (typeof k === "string" && (v === "none" || (v && typeof v === "object" && typeof v.src === "string" && typeof v.look === "string"))) {
        choices.set(k, v);
        rememberPersistedChoice(k, v);
      }
    }
  } catch {
    // Storage unavailable or malformed.
  }
}

function scheduleSaveChoices() {
  if (saveTimer !== undefined || typeof window === "undefined") return;
  saveTimer = window.setTimeout(() => {
    saveTimer = undefined;
    try {
      if (typeof localStorage === "undefined") return;
      const entries = [...persistedChoices.entries()].slice(-MAX_PERSISTED);
      localStorage.setItem(STORAGE_KEY, JSON.stringify(entries));
    } catch {
      // Quota full or blocked.
    }
  }, 500);
}

/** Cancels in-flight logo probes and clears module caches between DOM tests so timers don't leak across tests. */
export function resetTitleLogoForTests() {
  generation++;
  if (saveTimer !== undefined) {
    window.clearTimeout(saveTimer);
    saveTimer = undefined;
  }
  hydrated = false;
  activeCardProbes = 0;
  cardProbeQueue.length = 0;
  for (const cancel of Array.from(pendingLoads)) cancel();
  pendingLoads.clear();
  choices.clear();
  persistedChoices.clear();
  measuring.clear();
  logos.clear();
  behinds.clear();
  readables.clear();
  preloadedChosen.clear();
  pixelCanvas = null;
  pixelCtx = null;
}

/** How long a picture may take to load for measuring before it counts as not loading. */
const LOAD_TIMEOUT = 8000;

/**
 * Loads a picture for measuring, so its pixels can be read: by a CORS request, or when the host refuses that
 * (no CORS headers), through the app (#354). Null when neither gets it. Shared across HeroGlow, TitleLogo,
 * DetailArt and AmbientWash so one backdrop isn't fetched and decoded multiple times concurrently.
 */
export function loadReadable(src: string): Promise<HTMLImageElement | null> {
  const key = toneUrl(src);
  let pending = readables.get(key);
  if (!pending) {
    const gen = generation;
    pending = (async () => {
      const direct = await load(src);
      if (gen !== generation) return null;
      return direct ?? (await loadThroughApp(src));
    })().then((img) => {
      if (gen === generation && !img) readables.delete(key);
      return img;
    });
    readables.set(key, pending);
  }
  return pending;
}

/**
 * The picture's bytes fetched by the app, which CORS doesn't apply to, and loaded from memory; null when that
 * fails in any way (no app, no bytes, an answer that isn't bytes), never an error.
 */
async function loadThroughApp(src: string): Promise<HTMLImageElement | null> {
  try {
    const bytes: unknown = await api.pictureBytes(toneUrl(src));
    if (!(bytes instanceof ArrayBuffer) && !ArrayBuffer.isView(bytes)) return null;
    const url = URL.createObjectURL(new Blob([bytes as BlobPart]));
    try {
      return await load(url, true);
    } finally {
      URL.revokeObjectURL(url);
    }
  } catch {
    return null;
  }
}

/** Says in the console that a picture couldn't be measured, by its host alone (the rest may name the title). */
function noteUnmeasured(what: string, src: string) {
  let host = "";
  try {
    host = new URL(src).hostname;
  } catch {
    // Not a link: no host to name.
  }
  console.warn(`TitleLogo: couldn't measure the ${what} from ${host || "an unknown host"}; it's drawn without the contrast check`);
}

/**
 * Loads a picture; null when it doesn't load (with CORS, also when the host refuses it). `plain` loads it
 * without CORS, as shown: a remote picture's pixels then can't be read, but its size can.
 */
function load(src: string, plain = false): Promise<HTMLImageElement | null> {
  return new Promise((resolve) => {
    const img = new Image();
    let settled = false;
    const finish = (value: HTMLImageElement | null) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      pendingLoads.delete(cancel);
      img.onload = null;
      img.onerror = null;
      resolve(value);
    };
    const cancel = () => finish(null);
    const timer = setTimeout(cancel, LOAD_TIMEOUT);
    pendingLoads.add(cancel);
    if (!plain) img.crossOrigin = "anonymous";
    img.decoding = "async";
    img.onload = () => finish(img);
    img.onerror = () => finish(null);
    img.src = plain ? src : toneUrl(src);
  });
}

let pixelCanvas: HTMLCanvasElement | null = null;
let pixelCtx: CanvasRenderingContext2D | null = null;

/** Draws `img` (or the part of it in `spot`) `w` px wide and reads its pixels; null when the canvas is tainted. */
export function pixelsOf(img: HTMLImageElement, w: number, spot?: LogoSpot) {
  try {
    const sx = spot ? spot.x0 * img.naturalWidth : 0;
    const sy = spot ? spot.y0 * img.naturalHeight : 0;
    const sw = spot ? (spot.x1 - spot.x0) * img.naturalWidth : img.naturalWidth;
    const sh = spot ? (spot.y1 - spot.y0) * img.naturalHeight : img.naturalHeight;
    const h = Math.max(1, Math.round((sh / sw) * w)) || 32;
    if (!pixelCanvas) {
      pixelCanvas = document.createElement("canvas");
      pixelCtx = pixelCanvas.getContext("2d", { willReadFrequently: true });
    }
    if (!pixelCtx) return null;
    if (pixelCanvas.width !== w || pixelCanvas.height !== h) {
      pixelCanvas.width = w;
      pixelCanvas.height = h;
    } else {
      pixelCtx.clearRect?.(0, 0, w, h);
    }
    pixelCtx.drawImage(img, sx, sy, sw, sh, 0, 0, w, h);
    return pixelCtx.getImageData(0, 0, w, h).data;
  } catch {
    // A tainted canvas stays permanently unreadable: drop it so later clean pictures start fresh.
    pixelCanvas = null;
    pixelCtx = null;
    return null;
  }
}

/** A logo's ink and shape; each null when it can't be measured. */
interface MeasuredLogo {
  ink: Ink | null;
  shape: LogoShape | null;
}

/**
 * A logo's ink and shape, measured once per picture. A host that refuses answers the same every time; when
 * even the app can't read it, the picture is loaded as shown, for its size alone.
 */
function measureLogo(src: string) {
  let measured = logos.get(src);
  // Wide enough that thin bright detail (a ring, small letters, an outline) survives the downscale (#11).
  if (!measured) {
    const gen = generation;
    measured = loadReadable(src).then(async (img) => {
      if (gen !== generation) return { ink: null, shape: null };
      const px = img && pixelsOf(img, 128);
      if (!px) noteUnmeasured("logo", src);
      const sized = img ?? (await load(src, true));
      if (gen !== generation) return { ink: null, shape: null };
      const shape = sized && sized.naturalWidth ? { width: sized.naturalWidth, height: sized.naturalHeight, clear: px ? clearShare(px) : null } : null;
      return { ink: px ? measureInk(px) : null, shape };
    }).catch(() => ({ ink: null, shape: null }));
    logos.set(src, measured);
  }
  return measured;
}

/** The luminance behind the logo, measured once per backdrop, spot and scheme; null when it can't be. */
function measureBackdrop(src: string, spot: LogoSpot, scheme: LogoScheme = currentLogoScheme()) {
  const level = scrimLevel(spot, scheme);
  const key = `${src} ${spot.x0} ${spot.y0} ${spot.x1} ${spot.y1} ${spot.scrim} ${level}`;
  let lum = behinds.get(key);
  if (!lum) {
    const gen = generation;
    lum = loadReadable(src).then((img) => {
      if (gen !== generation) return null;
      const px = img && pixelsOf(img, 48, spot);
      if (!px) noteUnmeasured("backdrop", src);
      return px ? backdropLuminance(px, spot.scrim, level) : null;
    }).catch(() => null);
    behinds.set(key, lum);
  }
  return lum;
}

/**
 * Where to fetch a picture for measuring (test report 1, item 24). metahub's `images.` host redirects to
 * `live.` without allowing CORS, so it goes to `live.` directly. And the URL differs from the visible
 * picture's: TMDB allows CORS only to requests that carry an Origin and doesn't say it varies by it, so a
 * cached answer to the plain <img> would fail this request. TMDB's are fetched small (185 px wide is plenty).
 */
export function toneUrl(src: string): string {
  try {
    const u = new URL(src);
    if (u.protocol !== "http:" && u.protocol !== "https:") return src;
    if (u.hostname === "images.metahub.space") u.hostname = "live.metahub.space";
    if (u.hostname === "image.tmdb.org") u.pathname = u.pathname.replace(/^\/t\/p\/[^/]+\//, "/t/p/w185/");
    u.searchParams.set("tone", "1");
    return u.toString();
  } catch {
    return src;
  }
}
