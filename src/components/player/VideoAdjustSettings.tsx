import "./videoAdjust.css";
import { memo, useCallback, useEffect, useId, useState, type CSSProperties } from "react";
import {
  clampVideoAdjust,
  clampVideoAdjustValue,
  DEFAULT_VIDEO_ADJUST,
  isNeutralVideoAdjust,
  loadStoredVideoAdjust,
  matchVideoAdjustPreset,
  saveStoredVideoAdjust,
  VIDEO_ADJUST_MAX,
  VIDEO_ADJUST_MIN,
  VIDEO_ADJUST_PRESETS,
  type VideoAdjust,
  type VideoAdjustKey,
} from "../../lib/playback/videoFilters";
import { Reset } from "../icons";
import { Switch } from "../ui/Switch";

export interface VideoAdjustSettingsProps {
  value: VideoAdjust;
  onChange: (next: VideoAdjust) => void;
  /** Controlled persistence toggle; when omitted, manages its own state synced with localStorage. */
  remember?: boolean;
  onRememberChange?: (remember: boolean) => void;
  /** Sync changes to localStorage when remember is active. Defaults to true when uncontrolled. */
  persist?: boolean;
  className?: string;
}

const SLIDERS: readonly { key: VideoAdjustKey; label: string }[] = [
  { key: "brightness", label: "Brightness" },
  { key: "contrast", label: "Contrast" },
  { key: "saturation", label: "Saturation" },
  { key: "gamma", label: "Gamma" },
];

const formatAdjustValue = (v: number) => (v > 0 ? `+${v}` : String(v));

function fillStyle(value: number): CSSProperties {
  const halfSpan = VIDEO_ADJUST_MAX - VIDEO_ADJUST_MIN;
  const pct = ((value - VIDEO_ADJUST_MIN) / halfSpan) * 100;
  const left = Math.min(50, pct);
  const width = Math.abs(pct - 50);
  return { left: `${left}%`, width: `${width}%` };
}

/**
 * Picture adjustment control panel for Polarity's video player:
 * preset pills (Neutral, Cinema, Vivid, Night), 4 fine sliders with center-zero rails and
 * tabular readouts, double-click/button per-channel reset, Reset all, and a Remember across videos toggle.
 */
export const VideoAdjustSettings = memo(function VideoAdjustSettings({
  value,
  onChange,
  remember: rememberProp,
  onRememberChange,
  persist,
  className,
}: VideoAdjustSettingsProps) {
  const idPrefix = useId();
  const controlledRemember = rememberProp !== undefined;
  const shouldPersist = persist ?? !controlledRemember;

  const [localRemember, setLocalRemember] = useState<boolean>(() =>
    controlledRemember ? rememberProp : loadStoredVideoAdjust().remember,
  );
  const remember = controlledRemember ? rememberProp : localRemember;

  const clamped = clampVideoAdjust(value);
  const neutral = isNeutralVideoAdjust(clamped);
  const activePreset = matchVideoAdjustPreset(clamped);

  useEffect(() => {
    if (!shouldPersist) return;
    if (remember) {
      saveStoredVideoAdjust(clamped, true);
    }
  }, [shouldPersist, remember, clamped.brightness, clamped.contrast, clamped.saturation, clamped.gamma]);

  const emitChange = useCallback(
    (next: VideoAdjust) => {
      const clean = clampVideoAdjust(next);
      onChange(clean);
      if (shouldPersist && remember) {
        saveStoredVideoAdjust(clean, true);
      }
    },
    [onChange, shouldPersist, remember],
  );

  const updateKey = useCallback(
    (key: VideoAdjustKey, raw: number) => {
      const v = clampVideoAdjustValue(raw);
      if (clamped[key] === v) return;
      emitChange({ ...clamped, [key]: v });
    },
    [clamped, emitChange],
  );

  const handleRememberToggle = useCallback(
    (checked: boolean) => {
      if (!controlledRemember) setLocalRemember(checked);
      if (shouldPersist) {
        saveStoredVideoAdjust(clamped, checked);
      }
      onRememberChange?.(checked);
    },
    [controlledRemember, shouldPersist, clamped, onRememberChange],
  );

  const handleResetAll = useCallback(() => {
    emitChange({ ...DEFAULT_VIDEO_ADJUST });
  }, [emitChange]);

  return (
    <div className={className ? `va-panel ${className}` : "va-panel"}>
      <section className="va-section" aria-label="Picture presets">
        <div className="va-section-head">
          <h3 className="va-section-title">Presets</h3>
          {activePreset === null && <span className="va-custom-tag">Custom</span>}
        </div>
        <div className="va-presets" role="radiogroup" aria-label="Picture presets">
          {VIDEO_ADJUST_PRESETS.map((preset) => {
            const selected = activePreset === preset.id;
            return (
              <button
                key={preset.id}
                type="button"
                role="radio"
                aria-checked={selected}
                className="va-preset"
                onClick={() => emitChange({ ...preset.values })}
              >
                {preset.label}
              </button>
            );
          })}
        </div>
      </section>

      <section className="va-section" aria-label="Picture adjustments">
        <h3 className="va-section-title">Adjustments</h3>
        <div className="va-sliders">
          {SLIDERS.map(({ key, label }) => {
            const v = clamped[key];
            const inputId = `${idPrefix}-${key}`;
            return (
              <div key={key} className="va-slider-row">
                <div className="va-slider-head">
                  <label htmlFor={inputId} className="va-slider-label">
                    {label}
                  </label>
                  <div className="va-slider-meta">
                    <span
                      className="va-slider-value tabular"
                      data-active={v !== 0 || undefined}
                      title="Double-click to reset"
                      onDoubleClick={() => updateKey(key, 0)}
                    >
                      {formatAdjustValue(v)}
                    </span>
                    <button
                      type="button"
                      className="va-slider-reset"
                      disabled={v === 0}
                      aria-label={`Reset ${label.toLowerCase()}`}
                      title={`Reset ${label.toLowerCase()}`}
                      onClick={() => updateKey(key, 0)}
                    >
                      <Reset size={12} />
                    </button>
                  </div>
                </div>
                <div className="va-slider-track-wrap">
                  <span className="va-slider-rail" aria-hidden>
                    <span className="va-slider-center-tick" />
                    <span className="va-slider-fill" style={fillStyle(v)} />
                  </span>
                  <input
                    id={inputId}
                    type="range"
                    className="va-slider-input"
                    min={VIDEO_ADJUST_MIN}
                    max={VIDEO_ADJUST_MAX}
                    step={1}
                    value={v}
                    aria-label={label}
                    aria-valuetext={formatAdjustValue(v)}
                    onChange={(e) => updateKey(key, Number(e.target.value))}
                    onDoubleClick={() => updateKey(key, 0)}
                  />
                </div>
              </div>
            );
          })}
        </div>
      </section>

      <div className="va-footer">
        <label className="va-remember-row">
          <span className="va-remember-text">
            <span className="va-remember-label">Remember for all videos</span>
            <span className="va-remember-hint">
              {remember ? "Saved across videos" : "This video only"}
            </span>
          </span>
          <Switch checked={remember} onChange={handleRememberToggle} />
        </label>

        <button
          type="button"
          className="va-reset-all"
          disabled={neutral}
          onClick={handleResetAll}
        >
          <Reset size={15} />
          <span>Reset all</span>
        </button>
      </div>
    </div>
  );
});
