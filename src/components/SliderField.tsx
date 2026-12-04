import { Slider } from "@base-ui/react/slider";
import { createContext, useContext, useEffect, useState, type ComponentType } from "react";

export type SliderTrackProps = { label: string; value: number; min: number; max: number; step: number; onValueChange: (value: number) => void; onValueCommit: (value: number) => void };
const SliderOverride = createContext<ComponentType<SliderTrackProps> | null>(null);
export const SliderProvider = SliderOverride.Provider;

export function SliderField({ label, value, min, max, step = 1, unit, zero, onChange }: { label: string; value: number; min: number; max: number; step?: number; unit?: string; zero?: string; onChange: (n: number) => void }) {
  const decimals = step < 1 ? (String(step).split(".")[1]?.length ?? 1) : 0;
  const clamp = (n: number) => Math.min(max, Math.max(min, Number(n.toFixed(decimals))));
  const show = (n: number) => (n === 0 && zero ? "" : String(Number(n.toFixed(decimals))));
  const [live, setLive] = useState(value);
  const [text, setText] = useState(show(value));
  const Track = useContext(SliderOverride);

  useEffect(() => {
    setLive(value);
    setText(show(value));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [value]);

  const setBoth = (n: number) => {
    setLive(n);
    setText(show(n));
  };
  const commit = (n: number) => n !== value && onChange(n);
  const commitText = () => {
    const raw = text.trim().replace(",", ".");
    const n = raw === "" && zero ? 0 : Number(raw);
    if (!Number.isFinite(n)) return setText(show(value));
    const next = clamp(n);
    setBoth(next);
    commit(next);
  };

  return (
    <div className="slider-field">
      {Track ? (
        <Track label={label} value={live} min={min} max={max} step={step} onValueChange={setBoth} onValueCommit={commit} />
      ) : (
        <Slider.Root className="slider-field-slider" value={live} min={min} max={max} step={step} onValueChange={(v) => setBoth(v as number)} onValueCommitted={(v) => commit(v as number)}>
          <Slider.Control className="srcf-slider-control">
            <Slider.Track className="srcf-slider-track">
              <Slider.Indicator className="srcf-slider-fill" />
              <Slider.Thumb className="srcf-slider-thumb" getAriaLabel={() => label} />
            </Slider.Track>
          </Slider.Control>
        </Slider.Root>
      )}
      <label className="slider-field-box" data-zero={live === 0 && !!zero}>
        <input
          type="text"
          inputMode="decimal"
          value={text}
          placeholder={zero}
          aria-label={label}
          onChange={(e) => setText(e.target.value)}
          onBlur={commitText}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            if (e.key === "Escape") {
              e.stopPropagation();
              setText(show(value));
              e.currentTarget.blur();
            }
            if (e.key === "ArrowUp" || e.key === "ArrowDown") {
              e.preventDefault();
              setBoth(clamp((Number(text.replace(",", ".")) || 0) + (e.key === "ArrowUp" ? step : -step)));
            }
          }}
        />
        {unit && !(live === 0 && zero) && <span className="slider-field-unit">{unit}</span>}
      </label>
    </div>
  );
}
