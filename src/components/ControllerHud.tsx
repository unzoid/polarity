import "../styles/ui/controller-hud.css";
import { useEffect, useId, useRef, useState, type CSSProperties, type RefObject } from "react";
import { createPortal } from "react-dom";
import type { GlassScene } from "@glass-sdk/liquid-glass";
import { GamepadTwoTone } from "./icons";
import { dismissNotice, useControllerNotice, type ControllerNotice, type PadBattery } from "../tv/gamepad";
import { noticeMs, PadGlyph } from "../tv/TvChrome";
import { setTvMode } from "../tv/tvMode";
import { usePrefs } from "../lib/settings";
import { useAppliedScheme } from "../lib/theme";
import { glassUsable, usePresence } from "../lib/ui";

/** How long the pill takes to leave: its fade (controller-hud.css, `.pad-hud[data-leaving]`). */
const HUD_OUT_MS = 520;
/** Longest the pill waits for its glass before coming in without it (the engine's first load). */
const GLASS_WAIT_MS = 160;


/**
 * A controller coming or going, on a computer: a glass pill at the top of the window with its name, whether it's
 * connected and, where the OS reports it, a ring with its charge. TV mode keeps its own toast (`ControllerToast`).
 * Offering TV mode, the pill says to press Menu, and a click on it switches over; otherwise a click puts it away.
 * It stays while the pointer is on it. Drawn over Settings and everything else (`--z-notice`).
 *
 * One pill for every notice: a controller that comes back while it shows, or while it leaves, changes what it says
 * in place instead of dropping in again.
 */
export function ControllerHud() {
  const live = useControllerNotice();
  const prefs = usePrefs();
  const liveOfferTv = live?.kind === "connected" && prefs.suggestTvMode;
  const show = !!live && (prefs.controllerAlerts || liveOfferTv);
  const { shown: notice, leaving } = usePresence(show ? live : null, HUD_OUT_MS);
  const offerTv = notice?.kind === "connected" && prefs.suggestTvMode;
  const [held, setHeld] = useState(false);

  useEffect(() => {
    if (!show || !live || held) return;
    const t = window.setTimeout(dismissNotice, noticeMs(live, false, liveOfferTv));
    return () => window.clearTimeout(t);
  }, [show, live, liveOfferTv, held]);
  useEffect(() => {
    if (!notice) setHeld(false);
  }, [notice]);

  if (!notice) return null;
  return createPortal(
    <div className="pad-hud-host" role="status">
      <Pill notice={notice} leaving={leaving} offerTv={offerTv} onHold={setHeld} />
    </div>,
    document.body,
  );
}

interface PillProps {
  notice: ControllerNotice;
  leaving: boolean;
  offerTv: boolean;
  /** The pointer came onto the pill (true) or left it. */
  onHold: (held: boolean) => void;
}

function Pill({ notice, leaving, offerTv, onHold }: PillProps) {
  const pill = useRef<HTMLButtonElement>(null);
  const ready = useWindowGlass(pill);
  // Drawn closed first, then opened a frame later, so it comes in by transition (and can turn back mid-way).
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!ready) return;
    let frame = requestAnimationFrame(() => (frame = requestAnimationFrame(() => setOpen(true))));
    return () => cancelAnimationFrame(frame);
  }, [ready]);
  const connected = notice.kind === "connected";
  const battery = connected ? notice.battery : null;
  const status = !connected ? (
    "Disconnected"
  ) : notice.awaitingPress ? (
    "Press any button to use it"
  ) : offerTv ? (
    <>
      Press <PadGlyph button="menu" /> for TV Mode
    </>
  ) : (
    "Connected"
  );

  return (
    <button
      ref={pill}
      type="button"
      className="pad-hud"
      data-kind={notice.kind}
      data-open={(open && !leaving) || undefined}
      data-leaving={leaving || undefined}
      title={offerTv ? "Open TV Mode" : "Dismiss"}
      tabIndex={-1}
      onClick={() => (offerTv ? setTvMode(true) : dismissNotice())}
      onPointerEnter={() => onHold(true)}
      onPointerLeave={() => onHold(false)}
    >
      <PadArt off={!connected} />
      <span className="pad-hud-text">
        <strong>{notice.name}</strong>
        <span className="pad-hud-status">{status}</span>
      </span>
      {battery ? <BatteryRing battery={battery} /> : <span className="pad-hud-end" aria-hidden />}
    </button>
  );
}

/**
 * Makes `pill` Liquid Glass refracting the whole window, for as long as it's on screen: a scene over the page is
 * made when the pill shows and dropped when it goes, so the page is only captured while there's glass to draw.
 * True once the glass is set up (or given up on), for the pill to come in with it.
 */
function useWindowGlass(pill: RefObject<HTMLElement | null>) {
  const appearance = useAppliedScheme();
  // Without glass (no WebGL2, or only a software one: lib/ui/glass.ts) the pill keeps its frosted CSS look.
  const [ready, setReady] = useState(() => !glassUsable());
  useEffect(() => {
    const el = pill.current;
    if (!el || !glassUsable()) return;
    let scene: GlassScene | null = null;
    let gone = false;
    const wait = window.setTimeout(() => setReady(true), GLASS_WAIT_MS);
    import("@glass-sdk/liquid-glass")
      .then(({ createGlassScene }) => {
        if (gone) return;
        scene = createGlassScene({ appearance });
        scene.addSurface(el, { radius: "capsule", floating: true });
        el.dataset.glass = "";
      })
      .catch(() => {}) // the frosted CSS pill stays
      .finally(() => !gone && setReady(true));
    return () => {
      gone = true;
      window.clearTimeout(wait);
      delete el.dataset.glass;
      scene?.destroy();
    };
  }, [pill, appearance]);
  return ready;
}

/** The app's controller in two tones, as Apple draws the symbols in its notices; dimmed once it's gone. */
function PadArt({ off }: { off: boolean }) {
  return <GamepadTwoTone className="pad-hud-art" data-off={off || undefined} size="30px" />;
}

/** The charging bolt, and where it sits: centred on the ring's line at the top (the ring is r 16.5 in a 40 box). */
const BOLT = "M6.3 0.6 1.4 8.6h3.5l-1 6.8 5-8.1H5.4z";
const BOLT_AT = "translate(20 3.5) scale(0.5) translate(-5.2 -8)";

/**
 * The charge as a ring with the percentage in it, moving to a new reading. Red when low and not charging. Charging,
 * a bolt sits at the top of the ring with a thin gap cut around it, as in Apple's Batteries widget (controller-hud.css).
 */
function BatteryRing({ battery }: { battery: PadBattery }) {
  const level = Math.max(0, Math.min(100, Math.round(battery.level)));
  const low = level <= 20 && !battery.charging;
  const knockout = `pad-hud-knockout-${useId().replace(/[^\w-]/g, "")}`;
  return (
    <span
      className="pad-hud-battery"
      data-low={low || undefined}
      data-charging={battery.charging || undefined}
      role="img"
      aria-label={`Battery ${level}%${battery.charging ? ", charging" : ""}`}
      style={{ "--level": level / 100 } as CSSProperties}
    >
      <svg viewBox="0 0 40 40" aria-hidden>
        {battery.charging && (
          <mask id={knockout} maskUnits="userSpaceOnUse" x="-4" y="-4" width="48" height="48">
            <rect x="-4" y="-4" width="48" height="48" fill="#fff" />
            <path className="pad-hud-knockout" d={BOLT} transform={BOLT_AT} />
          </mask>
        )}
        <g mask={battery.charging ? `url(#${knockout})` : undefined}>
          <g transform="rotate(-90 20 20)">
            <circle className="pad-hud-track" cx="20" cy="20" r="16.5" pathLength={100} />
            <circle className="pad-hud-fill" cx="20" cy="20" r="16.5" pathLength={100} />
          </g>
        </g>
        {battery.charging && <path className="pad-hud-bolt" d={BOLT} transform={BOLT_AT} />}
      </svg>
      <span className="pad-hud-level" aria-hidden>
        {level}
      </span>
    </span>
  );
}
