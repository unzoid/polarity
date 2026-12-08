import "../../styles/family-settings-phone.css";
import { AnimatePresence, animate, motion } from "motion/react";
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useT } from "../../lib/i18n";
import { prefersReducedMotion, project, rubberband, springs, useDismiss } from "../../lib/ui";
import { maskStyle, useAppleCorners } from "../../lib/ui/cornerSmoothing";
import { Check, ChevronLeft, Close, Reset } from "../icons";

export function sampleVelocity(d: { last: number; lastT: number; v: number }, pos: number) {
  const now = performance.now();
  const dt = now - d.lastT;
  if (dt > 0) {
    const inst = ((pos - d.last) / dt) * 1000;
    d.v = d.v === 0 ? inst : inst * 0.6 + d.v * 0.4;
    d.last = pos;
    d.lastT = now;
  }
}

export function SmoothStroke({ corners, inset, stroke, width = 1 }: {
  corners: { active: boolean; width: number; height: number; strokePath: (inset: number) => string };
  inset: number; stroke: string; width?: number;
}) {
  if (!corners.active) return null;
  return (
    <svg className="ft-smooth-stroke" width={corners.width} height={corners.height} viewBox={`0 0 ${corners.width} ${corners.height}`} aria-hidden>
      <path d={corners.strokePath(inset)} fill="none" stroke={stroke} strokeWidth={width} />
    </svg>
  );
}

export function FamilyHeaderGlyph({ kind }: { kind: "back" | "close" }) {
  return kind === "back" ? (
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <path d="M15 5l-7 7 7 7" />
    </svg>
  ) : (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" aria-hidden>
      <path d="M6 6l12 12M18 6L6 18" />
    </svg>
  );
}

export function FamilyWarningIcon({ size = 34, className }: { size?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.1" strokeLinecap="round" strokeLinejoin="round" aria-hidden className={className}>
      <path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0Z" />
      <path d="M12 9v4" />
      <circle cx="12" cy="17" r="0.7" fill="currentColor" stroke="none" />
    </svg>
  );
}

export function MoreDots({ size = 16, className }: { size?: number; className?: string }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden className={className}>
      <circle cx="12" cy="5.5" r="1.75" />
      <circle cx="12" cy="12" r="1.75" />
      <circle cx="12" cy="18.5" r="1.75" />
    </svg>
  );
}

const NATIVE_SUPERELLIPSE =
  typeof CSS !== "undefined" && typeof CSS.supports === "function" && CSS.supports("corner-shape", "superellipse(1.5)");

const TRAY_SPRING = { type: "spring" as const, bounce: 0, duration: 0.28 };
const TRAY_EXIT = { duration: 0.16, ease: [0.23, 1, 0.32, 1] as const };

interface FamilyTrayProps {
  open: boolean;
  onClose: () => void;
  title: string;
  heroIcon?: ReactNode;
  stepKey?: string;
  direction?: "forward" | "back";
  onBack?: () => void;
  children: ReactNode;
}

/** Lazy shell so closed FamilyTrays allocate zero ResizeObservers, visualViewport listeners, or portals. */
export function FamilyTray(props: FamilyTrayProps) {
  const [rendered, setRendered] = useState(props.open);
  const openRef = useRef(props.open);
  openRef.current = props.open;
  if (props.open && !rendered) setRendered(true);
  if (!rendered) return null;
  return <FamilyTrayInner {...props} onExitComplete={() => !openRef.current && setRendered(false)} />;
}

function FamilyTrayInner({
  open,
  onClose,
  title,
  heroIcon,
  stepKey = "root",
  direction = "forward",
  onBack,
  children,
  onExitComplete,
}: FamilyTrayProps & { onExitComplete: () => void }) {
  useDismiss(open, onClose);
  const t = useT();
  const reduced = prefersReducedMotion();
  const trayRef = useRef<HTMLDivElement>(null);
  const measureRef = useRef<HTMLDivElement>(null);
  const backdropRef = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState<number | "auto">("auto");
  const [morphing, setMorphing] = useState(false);
  const [prevStepKey, setPrevStepKey] = useState(stepKey);
  if (prevStepKey !== stepKey) {
    setPrevStepKey(stepKey);
    if (!reduced && open) setMorphing(true);
  }
  useLayoutEffect(() => {
    if (!open) {
      setHeight("auto");
      setMorphing(false);
      return;
    }
    const el = measureRef.current;
    if (!el) return;
    let raf = 0;
    const sync = (h = el.offsetHeight) => {
      if (h > 0) setHeight((prev) => (prev === h ? prev : h));
    };
    sync();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(([entry]) => {
      const next = entry?.borderBoxSize?.[0]?.blockSize ?? el.offsetHeight;
      if (raf) cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        raf = 0;
        sync(next);
      });
    });
    ro.observe(el);
    return () => {
      if (raf) cancelAnimationFrame(raf);
      ro.disconnect();
    };
  }, [open, stepKey]);

  const corners = useAppleCorners(trayRef, 34, 60, open && !NATIVE_SUPERELLIPSE && !morphing);
  const drag = useTrayDragDown(onClose);
  const stepShift = reduced ? 0 : direction === "forward" ? 14 : -14;

  useEffect(() => {
    const vv = open && typeof window !== "undefined" ? window.visualViewport : null;
    if (!vv) return;
    const syncKb = () => {
      const el = backdropRef.current;
      if (!el) return;
      const kb = Math.max(0, Math.round(window.innerHeight - vv.height - vv.offsetTop));
      if (kb > 40) { el.style.setProperty("--ft-kb", `${kb}px`); el.dataset.kbOpen = ""; }
      else { el.style.removeProperty("--ft-kb"); delete el.dataset.kbOpen; }
    };
    syncKb();
    vv.addEventListener("resize", syncKb);
    vv.addEventListener("scroll", syncKb);
    return () => { vv.removeEventListener("resize", syncKb); vv.removeEventListener("scroll", syncKb); };
  }, [open]);

  if (typeof document === "undefined") return null;
  const ease = [0.23, 1, 0.32, 1] as const;

  return createPortal(
    <AnimatePresence onExitComplete={onExitComplete}>
      {open && (
        <motion.div ref={backdropRef} className="ft-backdrop" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} transition={{ duration: reduced ? 0.1 : 0.16, ease }} onClick={(e) => e.target === e.currentTarget && onClose()}>
          <motion.div className="ft-tray-wrap" initial={reduced ? { opacity: 0 } : { y: 40, scale: 0.97, opacity: 0 }} animate={{ y: 0, scale: 1, opacity: 1, transition: reduced ? { duration: 0.1 } : { ...TRAY_SPRING, opacity: { duration: 0.14 } } }} exit={reduced ? { opacity: 0 } : { y: 32, scale: 0.97, opacity: 0, transition: TRAY_EXIT }} {...drag}>
            <div ref={trayRef} className="ft-tray" role="dialog" aria-modal="true" aria-label={title} style={NATIVE_SUPERELLIPSE ? undefined : maskStyle(corners.mask)}>
              <motion.div className="ft-viewport" animate={{ height }} transition={reduced ? { duration: 0 } : TRAY_SPRING} onAnimationComplete={() => morphing && setMorphing(false)}>
                <div ref={measureRef} className="ft-measure">
                  <AnimatePresence mode="popLayout" initial={false} custom={stepShift}>
                    <motion.div key={stepKey} className="ft-step" custom={stepShift} initial={reduced ? { opacity: 0 } : { opacity: 0, x: stepShift, scale: 0.985 }} animate={{ opacity: 1, x: 0, scale: 1 }} exit={reduced ? { opacity: 0 } : { opacity: 0, x: -stepShift, scale: 0.985 }} transition={reduced ? { duration: 0.08 } : { duration: 0.2, ease }}>
                      <div className={heroIcon ? "ft-head ft-head-hero" : "ft-head"} data-ft-drag>
                        <div className="ft-head-left">
                          {onBack && <button type="button" className="ft-circle-btn" aria-label={t("common.back")} onClick={onBack}><ChevronLeft size={16} strokeWidth={2.5} /></button>}
                          {heroIcon ? <span className="ft-hero-glyph" aria-hidden>{heroIcon}</span> : <h3 className="ft-title">{title}</h3>}
                        </div>
                        <button type="button" className="ft-circle-btn" aria-label={t("common.close")} onClick={onClose}><Close size={15} strokeWidth={2.5} /></button>
                      </div>
                      {heroIcon && <h3 className="ft-title ft-title-hero">{title}</h3>}
                      {children}
                    </motion.div>
                  </AnimatePresence>
                </div>
              </motion.div>
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}

export function FamilyPickerTray<V extends string | number | boolean>({ open, onClose, title, value, options, onPick }: {
  open: boolean; onClose: () => void; title: string; value: V; options: { value: V; label: string }[]; onPick: (value: V) => void;
}) {
  const t = useT();
  return (
    <FamilyTray open={open} onClose={onClose} title={title} stepKey={title}>
      <div className="ft-picker-list" role="radiogroup" aria-label={title}>
        {options.map((opt) => (
          <button key={String(opt.value)} type="button" role="radio" aria-checked={opt.value === value} className={`ft-picker-opt${opt.value === value ? " is-selected" : ""}`} onClick={() => onPick(opt.value)}>
            <span className="ft-picker-label">{opt.label}</span>
            <span className="ft-picker-check" aria-hidden><Check size={13} strokeWidth={3.2} /></span>
          </button>
        ))}
      </div>
      <div className="ft-actions ft-picker-foot">
        <button type="button" className="ft-pill ft-pill-cta" onClick={onClose}>{t("common.done")}</button>
      </div>
    </FamilyTray>
  );
}

export function FamilyConfirmTray({ open, onClose, title, description, confirmLabel, cancelLabel, destructive = true, pending = false, error, onConfirm }: {
  open: boolean; onClose: () => void; title: string; description: string; confirmLabel: string; cancelLabel?: string; destructive?: boolean; pending?: boolean; error?: string | null; onConfirm: () => void;
}) {
  const t = useT();
  return (
    <FamilyTray open={open} onClose={onClose} title={title} heroIcon={destructive ? <FamilyWarningIcon size={36} className="ft-warn-ico" /> : undefined} stepKey={title}>
      <p className="ft-desc">{description}</p>
      {error && <p className="ft-desc ft-desc-error" role="alert">{error}</p>}
      <div className="ft-actions">
        <button type="button" className="ft-pill ft-pill-secondary" onClick={onClose}>{cancelLabel ?? t("common.cancel")}</button>
        <button type="button" className={`ft-pill ${destructive ? "ft-pill-destructive" : "ft-pill-cta"}`} disabled={pending} onClick={onConfirm}>{confirmLabel}</button>
      </div>
    </FamilyTray>
  );
}

export function FamilyHoldButton({ label, holdingLabel, onComplete }: { label: string; holdingLabel: string; onComplete: () => void }) {
  const [holding, setHolding] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const doneRef = useRef(onComplete);
  doneRef.current = onComplete;
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const start = () => {
    window.clearTimeout(timer.current);
    setHolding(true);
    timer.current = window.setTimeout(() => { setHolding(false); doneRef.current(); }, prefersReducedMotion() ? 250 : 1150);
  };
  const cancel = () => { window.clearTimeout(timer.current); setHolding(false); };
  return (
    <button type="button" className={`ft-pill ft-pill-danger${holding ? " is-holding" : ""}`} onPointerDown={(e) => e.button === 0 && start()} onPointerUp={cancel} onPointerLeave={cancel} onPointerCancel={cancel} onKeyDown={(e) => { if ((e.key === "Enter" || e.key === " ") && !e.repeat) { e.preventDefault(); start(); } }} onKeyUp={cancel}>
      <span>{label}</span>
      <span className="ft-hold-fill" aria-hidden><span>{holdingLabel}</span></span>
    </button>
  );
}

export function FamilyResetTray({ open, onClose, onConfirmReset }: { open: boolean; onClose: () => void; onConfirmReset: () => void }) {
  const t = useT();
  const [step, setStep] = useState<"intro" | "confirm" | "done">("intro");
  const [dir, setDir] = useState<"forward" | "back">("forward");
  useEffect(() => { if (!open) { setStep("intro"); setDir("forward"); } }, [open]);
  const go = (next: "intro" | "confirm" | "done", d: "forward" | "back") => { setDir(d); setStep(next); };
  const resetTitles = {
    intro: t("settings.shell.restoreShort"),
    confirm: t("settings.shell.restoreConfirmTitle"),
    done: t("settings.shell.resetDone"),
  } as const;
  return (
    <FamilyTray open={open} onClose={onClose} title={resetTitles[step]} stepKey={step} direction={dir} onBack={step === "confirm" ? () => go("intro", "back") : undefined}>
      {step === "intro" && (
        <>
          <div className="ft-hero-badge ft-hero-danger" aria-hidden><Reset size={22} strokeWidth={2.2} /></div>
          <p className="ft-desc">{t("settings.shell.restoreDesc")}</p>
          <div className="ft-actions">
            <button type="button" className="ft-pill ft-pill-secondary" onClick={onClose}>{t("common.cancel")}</button>
            <button type="button" className="ft-pill ft-pill-destructive" onClick={() => go("confirm", "forward")}>{t("common.continue")}</button>
          </div>
        </>
      )}
      {step === "confirm" && (
        <>
          <p className="ft-desc">{t("settings.shell.restoreHoldPrompt")}</p>
          <div className="ft-actions"><FamilyHoldButton label={t("settings.shell.restoreHoldReady")} holdingLabel={t("settings.shell.restoreHolding")} onComplete={() => { onConfirmReset(); go("done", "forward"); }} /></div>
        </>
      )}
      {step === "done" && (
        <>
          <div className="ft-done-row"><span className="ft-done-dot" aria-hidden><Check size={16} strokeWidth={3} /></span><span className="ft-done-text">{t("settings.shell.resetRestored")}</span></div>
          <div className="ft-actions"><button type="button" className="ft-pill ft-pill-cta" onClick={onClose}>{t("common.done")}</button></div>
        </>
      )}
    </FamilyTray>
  );
}

function useTrayDragDown(close: () => void) {
  const drag = useRef<{ id: number; startY: number; last: number; lastT: number; v: number; dy: number } | null>(null);
  const anim = useRef<ReturnType<typeof animate> | null>(null);
  const settle = (el: HTMLElement, target: number, velocity: number) => {
    anim.current?.stop();
    if (prefersReducedMotion()) { el.style.transform = target === 0 ? "" : `translateY(${target}px)`; return; }
    const ctrl = animate(el, { y: target }, { ...springs.sheet, velocity, onComplete: () => { if (anim.current === ctrl) anim.current = null; if (target === 0) el.style.transform = ""; } });
    anim.current = ctrl;
  };
  return {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      const t = e.target as HTMLElement;
      if (drag.current || e.button !== 0 || (e.pointerType === "touch" && !e.isPrimary) || !t.closest("[data-ft-drag]") || t.closest("button, input, a")) return;
      anim.current?.stop();
      anim.current = null;
      e.currentTarget.setPointerCapture(e.pointerId);
      drag.current = { id: e.pointerId, startY: e.clientY, last: e.clientY, lastT: performance.now(), v: 0, dy: 0 };
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      const d = drag.current;
      if (!d || e.pointerId !== d.id) return;
      sampleVelocity(d, e.clientY);
      const raw = e.clientY - d.startY;
      const h = e.currentTarget.offsetHeight || 280;
      d.dy = raw < 0 ? -rubberband(-raw, h, 0.22) : raw;
      e.currentTarget.style.transform = `translateY(${d.dy}px)`;
    },
    onPointerUp: (e: PointerEvent<HTMLElement>) => {
      const d = drag.current;
      if (!d || e.pointerId !== d.id) return;
      drag.current = null;
      const el = e.currentTarget;
      const h = el.offsetHeight || 280;
      const vy = performance.now() - d.lastT > 80 ? 0 : d.v;
      if (vy >= -120 && (d.dy > 85 || d.dy + project(vy, 0.992) > h * 0.36 || (d.dy > 20 && vy > 110))) { settle(el, h + 40, Math.max(0, vy)); close(); }
      else settle(el, 0, vy);
    },
    onPointerCancel: (e: PointerEvent<HTMLElement>) => {
      if (drag.current?.id !== e.pointerId) return;
      drag.current = null;
      settle(e.currentTarget, 0, 0);
    },
  };
}
