import { useRef, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { useT } from "../../lib/i18n";

const INSET = 16;

export function useStepSlider(speeds: number[], value: number, onChange: (v: number) => void, inset = 0) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  const at = Math.max(0, speeds.indexOf(value));
  const last = speeds.length - 1;
  const frac = last ? at / last : 0;

  const pick = (clientX: number) => {
    const r = ref.current?.getBoundingClientRect();
    if (!r || r.width <= inset * 2) return;
    const i = Math.round(Math.max(0, Math.min(1, (clientX - r.left - inset) / (r.width - inset * 2))) * last);
    if (speeds[i] !== value) onChange(speeds[i]);
  };
  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || (e.pointerType === "touch" && !e.isPrimary)) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    e.currentTarget.dataset.drag = "";
    pick(e.clientX);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) pick(e.clientX);
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    if (e.currentTarget.hasPointerCapture(e.pointerId)) delete e.currentTarget.dataset.drag;
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const to =
      e.key === "ArrowLeft" || e.key === "ArrowDown" ? at - 1
      : e.key === "ArrowRight" || e.key === "ArrowUp" ? at + 1
      : e.key === "Home" ? 0
      : e.key === "End" ? last : null;
    if (to === null) return;
    e.preventDefault();
    e.stopPropagation();
    const i = Math.max(0, Math.min(last, to));
    if (i !== at) onChange(speeds[i]);
  };
  const sliderProps = {
    ref,
    role: "slider" as const,
    tabIndex: 0,
    "aria-label": t("player.speed"),
    "aria-valuemin": speeds[0],
    "aria-valuemax": speeds[last],
    "aria-valuenow": value,
    onPointerDown,
    onPointerMove,
    onPointerUp,
    onPointerCancel: onPointerUp,
    onKeyDown,
  };
  return { ref, at, last, frac, sliderProps };
}

export function SpeedLine({ speeds, value, onChange, label }: { speeds: number[]; value: number; onChange: (v: number) => void; label: (v: number) => string }) {
  const { at, last, frac, sliderProps } = useStepSlider(speeds, value, onChange, INSET);
  const left = (i: number) => `calc(${INSET}px + (100% - ${INSET * 2}px) * ${last ? i / last : 0})`;

  return (
    <div className="speed-line-wrap" style={{ "--speed-inset": `${INSET}px` } as CSSProperties}>
      <div className="speed-line-labels" aria-hidden>
        {speeds.map((s, i) => (
          <button key={s} tabIndex={-1} data-on={i === at || undefined} style={{ left: left(i) }} onClick={() => s !== value && onChange(s)}>{s}x</button>
        ))}
      </div>
      <div {...sliderProps} className="speed-line" aria-valuetext={label(value)}>
        {speeds.map((s, i) => <i key={s} className="speed-line-stop" style={{ left: left(i) }} />)}
        <span className="speed-line-fill" style={{ width: `calc(${INSET * 2}px + (100% - ${INSET * 2}px) * ${frac})` }} aria-hidden />
        <span className="speed-line-rider" style={{ transform: `translateX(${frac * 100}%)` }} aria-hidden><span className="speed-line-knob" /></span>
      </div>
    </div>
  );
}
