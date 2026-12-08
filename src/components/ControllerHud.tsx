import "../styles/ui/controller-hud.css";
import type { GlassScene } from "@glass-sdk/liquid-glass";
import { useEffect, useId, useRef, useState, type CSSProperties, type RefObject } from "react";
import { createPortal } from "react-dom";
import { useT } from "../lib/i18n";
import { usePrefs } from "../lib/settings";
import { useAppliedScheme } from "../lib/theme";
import { glassUsable, usePresence } from "../lib/ui";
import { dismissNotice, useControllerNotice, type ControllerNotice, type PadBattery } from "../tv/gamepad";
import { buttonFor, usePadBindings } from "../tv/padBindings";
import { noticeMs, PadGlyph } from "../tv/TvChrome";
import { setTvMode } from "../tv/tvMode";
import { GamepadTwoTone } from "./icons";

const HUD_OUT_MS = 520;
const GLASS_WAIT_MS = 160;
const BOLT = "M6.3 0.6 1.4 8.6h3.5l-1 6.8 5-8.1H5.4z";
const BOLT_AT = "translate(20 3.5) scale(0.5) translate(-5.2 -8)";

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
  useEffect(() => { if (!notice) setHeld(false); }, [notice]);

  if (!notice) return null;
  return createPortal(
    <div className="pad-hud-host" role="status"><Pill notice={notice} leaving={leaving} offerTv={offerTv} onHold={setHeld} /></div>,
    document.body,
  );
}

function Pill({ notice, leaving, offerTv, onHold }: { notice: ControllerNotice; leaving: boolean; offerTv: boolean; onHold: (held: boolean) => void }) {
  const t = useT();
  const pill = useRef<HTMLButtonElement>(null);
  const ready = useWindowGlass(pill);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!ready) return;
    let frame = requestAnimationFrame(() => (frame = requestAnimationFrame(() => setOpen(true))));
    return () => cancelAnimationFrame(frame);
  }, [ready]);

  const menuButton = buttonFor(usePadBindings(), "nav", "menu");
  const connected = notice.kind === "connected";
  const battery = connected ? notice.battery : null;
  const [tvBefore, tvAfter = ""] = t("common.controller.pressForTvMode", { button: "\u0000" }).split("\u0000");
  const status = !connected
    ? t("common.controller.disconnected")
    : notice.awaitingPress
      ? t("common.controller.pressAnyButton")
      : offerTv && menuButton
        ? <>{tvBefore}<PadGlyph button={menuButton} />{tvAfter}</>
        : t("common.controller.connected");

  return (
    <button
      ref={pill} type="button" className="pad-hud" data-kind={notice.kind}
      data-open={(open && !leaving) || undefined} data-leaving={leaving || undefined}
      title={offerTv ? t("common.controller.openTvMode") : t("common.dismiss")} tabIndex={-1}
      onClick={() => { dismissNotice(); if (offerTv) setTvMode(true); }}
      onPointerEnter={() => onHold(true)} onPointerLeave={() => onHold(false)}
    >
      <GamepadTwoTone className="pad-hud-art" data-off={!connected || undefined} size="30px" />
      <span className="pad-hud-text"><strong>{notice.name}</strong><span className="pad-hud-status">{status}</span></span>
      {battery ? <BatteryRing battery={battery} /> : <span className="pad-hud-end" aria-hidden />}
    </button>
  );
}

function useWindowGlass(pill: RefObject<HTMLElement | null>) {
  const appearance = useAppliedScheme();
  const [ready, setReady] = useState(() => !glassUsable());
  useEffect(() => {
    const el = pill.current;
    if (!el || !glassUsable()) return;
    let scene: GlassScene | null = null;
    let gone = false;
    const wait = window.setTimeout(() => setReady(true), GLASS_WAIT_MS);
    import("@glass-sdk/liquid-glass")
      .then(({ createGlassScene }) => { if (gone) return; scene = createGlassScene({ appearance }); scene.addSurface(el, { radius: "capsule", floating: true }); el.dataset.glass = ""; })
      .catch(() => {})
      .finally(() => !gone && setReady(true));
    return () => { gone = true; window.clearTimeout(wait); delete el.dataset.glass; scene?.destroy(); };
  }, [pill, appearance]);
  return ready;
}

function BatteryRing({ battery }: { battery: PadBattery }) {
  const t = useT();
  const level = Math.max(0, Math.min(100, Math.round(battery.level)));
  const low = level <= 20 && !battery.charging;
  const knockout = `pad-hud-knockout-${useId().replace(/[^\w-]/g, "")}`;
  return (
    <span className="pad-hud-battery" data-low={low || undefined} data-charging={battery.charging || undefined} role="img" aria-label={battery.charging ? t("common.controller.batteryCharging", { level }) : t("common.controller.batteryLevel", { level })} style={{ "--level": level / 100 } as CSSProperties}>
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
      <span className="pad-hud-level" aria-hidden>{level}</span>
    </span>
  );
}
