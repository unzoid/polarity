import { useState } from "react";
import { useT } from "../../lib/i18n";
import {
  BACKGROUNDS,
  complete,
  DEFAULT_FONT,
  DEFAULT_SUBTITLE_STYLE,
  FONTS,
  FROM_SUBTITLES,
  isDefaultStyle,
  keepsReleaseFont,
  OUTLINE_COLORS,
  OUTLINES,
  Stepper,
  subtitleCueVars,
  Swatches,
  TEXT_COLORS,
} from "../player/SubtitleSettings";
import { Reset } from "../icons";
import type { SubtitleStyle } from "../../lib/types";
import { FamilyPickerTray, MoreDots } from "./FamilyTray";
import { Card, RowText } from "./rows";

type Tray = "font" | "outline" | "background";

/**
 * Settings → Subtitles → Subtitle Style on a phone, in the phone settings' own rows: the sample on top, then a row
 * per setting. Font, outline and background open a picker tray as other choices do; size, position and opacity
 * step in place; the colours stay swatches.
 */
export function PhoneSubtitleStyle({
  style: saved,
  onChange,
  canPosition,
}: {
  style: SubtitleStyle;
  onChange: (patch: Partial<SubtitleStyle>) => void;
  canPosition: boolean;
}) {
  const t = useT();
  const [tray, setTray] = useState<Tray | null>(null);
  // Styles saved before a setting existed lack it.
  const style = complete(saved);
  const font = keepsReleaseFont(saved) ? FROM_SUBTITLES : style.font;
  const labelOf = <V,>(options: { value: V; label: string }[], value: V) => options.find((o) => o.value === value)?.label ?? String(value);
  const choice = (id: Tray, title: string, value: string) => (
    <button type="button" className="settings-row settings-row-button ft-choice-row" aria-haspopup="dialog" aria-expanded={tray === id} onClick={() => setTray(id)}>
      <RowText title={title} />
      <span className="ft-choice-right">
        <span className="ft-choice-value">{value}</span>
        <MoreDots size={16} className="ft-choice-dots" />
      </span>
    </button>
  );

  return (
    <>
      <div className="settings-sub-sample" data-setting="subtitleStyle" style={subtitleCueVars(saved)} aria-hidden>
        <span>{t("settings.subtitles.sampleText")}</span>
      </div>
      <Card title={t("settings.subtitles.textHeading")}>
        {choice("font", t("settings.subtitles.font"), labelOf(FONTS, font))}
        <div className="settings-row ft-inline-row">
          <RowText title={t("settings.subtitles.size")} />
          <Stepper value={style.size} step={10} min={50} max={200} format={(v) => `${v}%`} onChange={(size) => onChange({ size })} label={t("settings.subtitles.size")} />
        </div>
        {canPosition && (
          <div className="settings-row ft-inline-row">
            <RowText title={t("settings.subtitles.position")} />
            <Stepper value={style.raise} step={2} min={0} max={40} format={(v) => (v === 0 ? t("common.default") : `+${v}%`)} onChange={(raise) => onChange({ raise })} label={t("settings.subtitles.position")} />
          </div>
        )}
        <div className="settings-row ft-inline-row">
          <RowText title={t("settings.subtitles.opacity")} />
          <Stepper value={style.opacity} step={10} min={20} max={100} format={(v) => `${v}%`} onChange={(opacity) => onChange({ opacity })} label={t("settings.subtitles.opacity")} />
        </div>
        <div className="settings-row ft-inline-row">
          <RowText title={t("settings.subtitles.color")} />
          <Swatches value={style.color} options={TEXT_COLORS} onChange={(color) => onChange({ color })} label={t("settings.subtitles.color")} />
        </div>
      </Card>
      <Card title={t("settings.subtitles.edgeHeading")}>
        {choice("outline", t("settings.subtitles.outline"), labelOf(OUTLINES, style.outline))}
        {style.outline !== "none" && (
          <div className="settings-row ft-inline-row">
            <RowText title={t("settings.subtitles.outlineColor")} />
            <Swatches value={style.outlineColor} options={OUTLINE_COLORS} onChange={(outlineColor) => onChange({ outlineColor })} label={t("settings.subtitles.outlineColor")} />
          </div>
        )}
        {choice("background", t("settings.subtitles.background"), labelOf(BACKGROUNDS, style.background))}
      </Card>
      <Card>
        <button type="button" className="settings-row settings-row-button ft-reset-row" disabled={isDefaultStyle(saved)} onClick={() => onChange(DEFAULT_SUBTITLE_STYLE)}>
          <Reset size={20} className="settings-row-icon" />
          <RowText title={t("settings.subtitles.resetStyle")} />
        </button>
      </Card>

      <FamilyPickerTray
        open={tray === "font"}
        onClose={() => setTray(null)}
        title={t("settings.subtitles.font")}
        value={font}
        options={FONTS}
        onPick={(f) => onChange(f === FROM_SUBTITLES ? { font: DEFAULT_FONT, fontFromSubtitles: true } : { font: f, fontFromSubtitles: false })}
      />
      <FamilyPickerTray open={tray === "outline"} onClose={() => setTray(null)} title={t("settings.subtitles.outline")} value={style.outline} options={OUTLINES} onPick={(outline) => onChange({ outline })} />
      <FamilyPickerTray
        open={tray === "background"}
        onClose={() => setTray(null)}
        title={t("settings.subtitles.background")}
        value={style.background}
        options={BACKGROUNDS}
        onPick={(background) => onChange({ background })}
      />
    </>
  );
}
