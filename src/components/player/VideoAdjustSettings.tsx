import "./videoAdjust.css";
import { memo, useCallback, useEffect, useId, useMemo, useState, type CSSProperties } from "react";
import { useT, type TranslateFn } from "../../lib/i18n";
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
  type VideoAdjustPresetId,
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

function presetLabel(id: VideoAdjustPresetId, t: TranslateFn): string {
  switch (id) {
    case "neutral": return t("player.videoAdjust.presetNeutral");
    case "cinema": return t("player.videoAdjust.presetCinema");
    case "vivid": return t("player.videoAdjust.presetVivid");
    case "night": return t("player.videoAdjust.presetNight");
  }
}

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
  const t = useT();
  const idPrefix = useId();
  const sliders = useMemo<{ key: VideoAdjustKey; label: string }[]>(
    () => [
      { key: "brightness", label: t("player.videoAdjust.brightness") },
      { key: "contrast", label: t("player.videoAdjust.contrast") },
      { key: "saturation", label: t("player.videoAdjust.saturation") },
      { key: "gamma", label: t("player.videoAdjust.gamma") },
    ],
    [t],
  );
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
      <section className="va-section" aria-label={t("player.videoAdjust.presetsAria")}>
        <div className="va-section-head">
          <h3 className="va-section-title">{t("player.videoAdjust.presets")}</h3>
          {activePreset === null && <span className="va-custom-tag">{t("player.videoAdjust.custom")}</span>}
        </div>
        <div className="va-presets" role="radiogroup" aria-label={t("player.videoAdjust.presetsAria")}>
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
                {presetLabel(preset.id, t)}
              </button>
            );
          })}
        </div>
      </section>

      <section className="va-section" aria-label={t("player.videoAdjust.adjustmentsAria")}>
        <h3 className="va-section-title">{t("player.videoAdjust.adjustments")}</h3>
        <div className="va-sliders">
          {sliders.map(({ key, label }) => {
            const v = clamped[key];
            const inputId = `${idPrefix}-${key}`;
            const resetAria = t("player.videoAdjust.resetChannelAria", { channel: label.toLowerCase() });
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
                      title={t("player.videoAdjust.doubleClickReset")}
                      onDoubleClick={() => updateKey(key, 0)}
                    >
                      {formatAdjustValue(v)}
                    </span>
                    <button
                      type="button"
                      className="va-slider-reset"
                      disabled={v === 0}
                      aria-label={resetAria}
                      title={resetAria}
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
            <span className="va-remember-label">{t("player.videoAdjust.rememberAll")}</span>
            <span className="va-remember-hint">
              {remember ? t("player.videoAdjust.savedAcrossVideos") : t("player.videoAdjust.thisVideoOnly")}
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
          <span>{t("player.videoAdjust.resetAll")}</span>
        </button>
      </div>
    </div>
  );
});
