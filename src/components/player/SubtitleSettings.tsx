import "../../styles/player.css";
import { t, useT } from "../../lib/i18n";
import { isMac } from "../../lib/platform";
import { OPEN_DYSLEXIC } from "../../lib/settings";
import { ChevronLeft, ChevronRight, Minus, Plus, Reset } from "../icons";
import { Switch } from "../ui/Switch";
import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { SubtitleStyle } from "../../lib/types";
import { isMpv, type MediaLike, type MpvMedia } from "./mpvMedia";
import { CUE_LINE_HEIGHT, cueFontSize, fontSizeForLine, MPV_SUB_DEFAULTS, mpvSubtitleBox, type MpvSubOptions, type OsdDimensions } from "./subtitleSize";
import { Dropdown } from "../Dropdown";
import { Chip } from "../ui/Chip";
import { dialogueOverrides, dialogueStyles, parseAssHeader, type DialogueLook } from "./assStyles";

export const DEFAULT_FONT = isMac ? "Helvetica Neue" : "Segoe UI Semibold";
const EARLIER_DEFAULT_FONTS = ["Segoe UI Semibold", "Helvetica Neue"];
export const FROM_SUBTITLES = "from-subtitles";

export const DEFAULT_SUBTITLE_STYLE: SubtitleStyle = {
  size: 100, raise: 0, color: "#FFFFFF", opacity: 100, outline: "thin", outlineColor: "#000000", background: 0, font: DEFAULT_FONT, fontFromSubtitles: true,
};

export const keepsReleaseFont = (style: SubtitleStyle) => style.fontFromSubtitles ?? (!style.font || EARLIER_DEFAULT_FONTS.includes(style.font));
export const complete = (style: SubtitleStyle): Required<SubtitleStyle> => {
  const fromSubtitles = keepsReleaseFont(style);
  return { ...DEFAULT_SUBTITLE_STYLE, ...style, font: fromSubtitles ? DEFAULT_FONT : style.font || DEFAULT_FONT, fontFromSubtitles: fromSubtitles } as Required<SubtitleStyle>;
};
export const isDefaultStyle = (style: SubtitleStyle) => JSON.stringify(complete(style)) === JSON.stringify(complete(DEFAULT_SUBTITLE_STYLE));

const OS_FONTS = isMac
  ? ["Arial", "Avenir Next", "Verdana", "Trebuchet MS", "Futura", "Georgia", "Times New Roman", "Menlo", "Comic Sans MS", "Impact"]
  : ["Arial", "Calibri", "Verdana", "Tahoma", "Trebuchet MS", "Bahnschrift", "Georgia", "Cambria", "Times New Roman", "Consolas", "Comic Sans MS", "Impact"];

export const FONTS = [
  { value: FROM_SUBTITLES, get label() { return t("player.subtitles.fromSubtitles"); } },
  { value: DEFAULT_FONT, label: isMac ? "Helvetica Neue" : "Segoe UI" },
  { value: OPEN_DYSLEXIC, label: "OpenDyslexic" },
  ...OS_FONTS.map((f) => ({ value: f, label: f })),
];

const fontVars = (font: string) => ({ "--sub-font": `"${font.replace(/["\\]/g, "")}"`, "--sub-weight": font === DEFAULT_FONT ? 600 : 400 });
export const TEXT_COLORS = [
  { value: "#FFFFFF", get label() { return t("player.subtitles.colorWhite"); } },
  { value: "#FFE45C", get label() { return t("player.subtitles.colorYellow"); } },
  { value: "#6BE3FF", get label() { return t("player.subtitles.colorCyan"); } },
  { value: "#7CF29A", get label() { return t("player.subtitles.colorGreen"); } },
  { value: "#FF8AD8", get label() { return t("player.subtitles.colorPink"); } },
];
export const OUTLINE_COLORS = [
  { value: "#000000", get label() { return t("player.subtitles.colorBlack"); } },
  { value: "#4A4A4A", get label() { return t("player.subtitles.colorGrey"); } },
  { value: "#FFFFFF", get label() { return t("player.subtitles.colorWhite"); } },
];
export const OUTLINES: { value: SubtitleStyle["outline"]; label: string }[] = [
  { value: "none", get label() { return t("common.none"); } },
  { value: "thin", get label() { return t("player.subtitles.outlineThin"); } },
  { value: "medium", get label() { return t("player.subtitles.outlineMedium"); } },
  { value: "thick", get label() { return t("player.subtitles.outlineThick"); } },
];
export const BACKGROUNDS = [
  { value: 0, get label() { return t("common.none"); } },
  { value: 40, get label() { return t("player.subtitles.backgroundLight"); } },
  { value: 75, get label() { return t("player.subtitles.backgroundDark"); } },
];
const OUTLINE_PX: Record<SubtitleStyle["outline"], number> = { none: 0, thin: 1.6, medium: 2.6, thick: 3.8 };

const alphaHex = (percent: number) => Math.round((Math.max(0, Math.min(100, percent)) / 100) * 255).toString(16).padStart(2, "0").toUpperCase();
const mpvColor = (hex: string, opacity = 100) => `#${alphaHex(opacity)}${hex.replace("#", "")}`;
const shadowOffset = (style: Required<SubtitleStyle>) => (style.outline === "none" && !style.background ? 0 : 1);
const hexToRgb = (hex: string, opacity: number) => {
  const n = parseInt(hex.replace("#", ""), 16);
  return `rgb(${(n >> 16) & 255} ${(n >> 8) & 255} ${n & 255} / ${opacity / 100})`;
};

const assGiven = new WeakMap<MpvMedia, { override: string; overrides: string }>();
const assRuns = new WeakMap<MpvMedia, number>();
export const forgetAssOverride = (mpv: MpvMedia) => assGiven.delete(mpv);

function giveAss(mpv: MpvMedia, override: string, overrides: string) {
  const given = assGiven.get(mpv);
  assGiven.set(mpv, { override, overrides });
  if (given?.overrides !== overrides) void mpv.set("sub-ass-style-overrides", overrides);
  if (given?.override !== override) void mpv.set("sub-ass-override", override);
}

export function dialogueLook(saved: SubtitleStyle): DialogueLook {
  const style = complete(saved), d = DEFAULT_SUBTITLE_STYLE as Required<SubtitleStyle>, faded = style.opacity !== d.opacity;
  return {
    font: style.fontFromSubtitles ? undefined : style.font,
    text: style.color !== d.color || faded ? { color: style.color, opacity: style.opacity } : undefined,
    outline: style.outline !== d.outline || style.outlineColor !== d.outlineColor || faded ? { width: OUTLINE_PX[style.outline], color: style.outlineColor, opacity: style.opacity } : undefined,
    box: style.background || undefined,
  };
}

async function restyleAss(mpv: MpvMedia, saved: SubtitleStyle) {
  const run = (assRuns.get(mpv) ?? 0) + 1;
  assRuns.set(mpv, run);
  const extradata = await mpv.command("get_property", "sub-ass-extradata").catch(() => null);
  if (assRuns.get(mpv) !== run) return;
  const header = typeof extradata === "string" && extradata.trim() ? parseAssHeader(extradata) : null;
  const look = dialogueLook(saved);
  if (!header && look.font) giveAss(mpv, "force", "");
  else giveAss(mpv, "scale", dialogueOverrides(header ?? parseAssHeader(""), look).join(","));
}

export function applySubtitleStyleToMpv(mpv: MpvMedia, saved: SubtitleStyle, delay: number, lift = 0) {
  const style = complete(saved);
  const codec = mpv.playing("sub")?.codec;
  if (codec === "ass" || codec === "ssa") void restyleAss(mpv, style);
  else { assRuns.set(mpv, (assRuns.get(mpv) ?? 0) + 1); giveAss(mpv, "scale", ""); }
  const subPos = lift > 0 ? 100 - Math.min(60, style.raise + lift) : 100 - style.raise;
  const props: [string, unknown][] = [
    ["sub-font", style.font], ["sub-scale", style.size / 100], ["sub-pos", subPos],
    ["sub-color", mpvColor(style.color, style.opacity)], ["sub-border-size", OUTLINE_PX[style.outline]],
    ["sub-border-color", mpvColor(style.outlineColor, style.opacity)], ["sub-shadow-offset", shadowOffset(style)],
    ["sub-back-color", mpvColor("#000000", style.background)], ["sub-delay", delay],
  ];
  for (const [k, v] of props) void mpv.set(k, v);
  const box = style.background > 0;
  void mpv.command("set", "sub-border-style", box ? "background-box" : "outline-and-shadow").catch(() => box && mpv.set("sub-border-style", "opaque-box"));
}

export function subtitleCueVars(saved: SubtitleStyle): CSSProperties {
  const style = complete(saved), edge = hexToRgb(style.outlineColor, style.opacity), w = OUTLINE_PX[style.outline];
  return {
    "--sub-scale": style.size / 100,
    "--sub-color": hexToRgb(style.color, style.opacity),
    "--sub-shadow": w === 0 ? "0 2px 3px rgb(0 0 0 / 0.6)" : [`0 0 ${w * 2}px ${edge}`, `0 0 ${w}px ${edge}`, `0 1px 2px ${edge}`].join(", "),
    "--sub-bg": `rgb(0 0 0 / ${style.background / 100})`,
    ...fontVars(style.font),
  } as CSSProperties;
}

export interface SubtitleControlsProps {
  style: SubtitleStyle;
  onChange: (patch: Partial<SubtitleStyle>) => void;
  delay?: number;
  onDelay?: (seconds: number) => void;
  onStepLine?: (by: 1 | -1) => void;
  second?: { on: boolean; onChange: (on: boolean) => void };
  canPosition: boolean;
}

export const fmtDelay = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)}s`;
export const fmtPct = (v: number) => `${v}%`;

export function SubtitleFontPicker({ style, onChange }: { style: SubtitleStyle; onChange: (p: Partial<SubtitleStyle>) => void }) {
  const tr = useT();
  return (
    <Dropdown
      label={tr("player.subtitles.fontAria")}
      value={keepsReleaseFont(style) ? FROM_SUBTITLES : style.font || DEFAULT_FONT}
      options={FONTS}
      onChange={(font) => onChange(font === FROM_SUBTITLES ? { font: DEFAULT_FONT, fontFromSubtitles: true } : { font, fontFromSubtitles: false })}
    />
  );
}

export function SubtitleResetButton({ className, disabled, onChange, onDelay }: { className: string; disabled: boolean; onChange: (p: Partial<SubtitleStyle>) => void; onDelay?: (s: number) => void }) {
  const tr = useT();
  return (
    <button type="button" className={className} disabled={disabled} onClick={() => { onChange(DEFAULT_SUBTITLE_STYLE); onDelay?.(0); }}>
      <Reset size={15} strokeWidth={2.25} /> {tr("player.subtitles.resetDefault")}
    </button>
  );
}

export function SubtitleSettings(props: SubtitleControlsProps & { look?: "rows" | "studio" }) {
  const tr = useT();
  const { style, onChange, delay, onDelay, onStepLine, second, canPosition, look = "rows" } = props;
  const isDefault = isDefaultStyle(style) && !delay;
  if (look === "studio") return <SubtitleStudio {...props} isDefault={isDefault} />;
  const onOff = [{ value: 0, label: tr("common.off") }, { value: 1, label: tr("common.on") }];
  return (
    <div className="sub-settings">
      {canPosition && onDelay && delay !== undefined && (
        <Setting data-setting="subtitleDelay" label={tr("player.audio.delay")} caption={delay === 0 ? undefined : delay > 0 ? tr("player.timing.later") : tr("player.timing.earlier")}>
          <div className="sub-delay-row">
            <Stepper value={delay} step={0.1} min={-30} max={30} format={fmtDelay} onChange={onDelay} label={tr("player.audio.delay")} />
            {delay !== 0 && <button type="button" className="sub-delay-zero" onClick={() => onDelay(0)} aria-label={tr("player.subtitles.resetDelayAria")}>0s</button>}
          </div>
        </Setting>
      )}
      {onStepLine && (
        <Setting label={tr("player.subtitles.matchLine")}>
          <div className="source-chips">
            <Chip variant="choice" onClick={() => onStepLine(-1)}>{tr("player.subtitles.previousLineTitle")}</Chip>
            <Chip variant="choice" onClick={() => onStepLine(1)}>{tr("player.subtitles.nextLineTitle")}</Chip>
          </div>
        </Setting>
      )}
      {second && <Setting label={tr("player.subtitles.secondSubtitle")}><Chips value={second.on ? 1 : 0} options={onOff} onChange={(v) => second.onChange(v === 1)} /></Setting>}
      <Setting data-setting="subtitleFont" label={tr("player.subtitles.font")}><SubtitleFontPicker style={style} onChange={onChange} /></Setting>
      <Setting data-setting="subtitleSize" label={tr("player.subtitles.size")}><Stepper value={style.size} step={10} min={50} max={200} format={fmtPct} onChange={(size) => onChange({ size })} label={tr("player.subtitles.size")} /></Setting>
      {canPosition && <Setting data-setting="subtitlePosition" label={tr("player.subtitles.position")}><Stepper value={style.raise} step={2} min={0} max={40} format={(v) => (v === 0 ? tr("common.default") : `+${v}%`)} onChange={(raise) => onChange({ raise })} label={tr("player.subtitles.position")} /></Setting>}
      <Setting data-setting="subtitleColor" label={tr("player.subtitles.color")}><Swatches value={style.color} options={TEXT_COLORS} onChange={(color) => onChange({ color })} /></Setting>
      <Setting data-setting="subtitleOpacity" label={tr("player.subtitles.opacity")}><Stepper value={style.opacity} step={10} min={20} max={100} format={fmtPct} onChange={(opacity) => onChange({ opacity })} label={tr("player.subtitles.opacity")} /></Setting>
      <Setting data-setting="subtitleOutline" label={tr("player.subtitles.outline")}><Chips value={style.outline} options={OUTLINES} onChange={(outline) => onChange({ outline })} /></Setting>
      {style.outline !== "none" && <Setting label={tr("player.subtitles.outlineColor")}><Swatches value={style.outlineColor} options={OUTLINE_COLORS} onChange={(outlineColor) => onChange({ outlineColor })} /></Setting>}
      <Setting data-setting="subtitleBackground" label={tr("player.subtitles.background")}><Chips value={style.background} options={BACKGROUNDS} onChange={(background) => onChange({ background })} /></Setting>
      <SubtitleResetButton className="sub-reset" disabled={isDefault} onChange={onChange} onDelay={onDelay} />
    </div>
  );
}

function StudioTiles<T extends string | number>({ label, value, options, onSelect, sampleStyle, box }: {
  label: string; value: T; options: { value: T; label: string }[]; onSelect: (v: T) => void; sampleStyle: (v: T) => CSSProperties; box?: (v: T) => boolean;
}) {
  return (
    <div className="sub-tiles" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" role="radio" aria-checked={value === o.value} className="sub-tile" onClick={() => onSelect(o.value)}>
          <span className="sub-tile-scene" aria-hidden><span className="sub-tile-sample" data-box={box?.(o.value) || undefined} style={sampleStyle(o.value)}>Aa</span></span>
          <span className="sub-tile-label">{o.label}</span>
        </button>
      ))}
    </div>
  );
}

function SubtitleStudio({ style: saved, onChange, delay, onDelay, onStepLine, second, canPosition, isDefault }: SubtitleControlsProps & { isDefault: boolean }) {
  const tr = useT();
  const style = complete(saved);
  const sample = { ...fontVars(style.font), "--sample-color": hexToRgb(style.color, style.opacity), "--sample-edge": hexToRgb(style.outlineColor, style.opacity) } as CSSProperties;
  const timing = canPosition && onDelay && delay !== undefined;
  return (
    <div className="sub-settings sub-studio" style={sample}>
      {(timing || onStepLine || second) && (
        <section className="sub-group" aria-label={tr("player.subtitles.timing")}>
          <h3 className="sub-group-title">{tr("player.subtitles.timing")}</h3>
          {timing && (
            <div className="sub-line">
              <span className="sub-line-label">{tr("player.audio.delay")}<span className="sub-line-hint">{delay === 0 ? tr("player.timing.inSync") : delay > 0 ? tr("player.timing.later") : tr("player.timing.earlier")}</span></span>
              <Stepper value={delay} step={0.1} min={-30} max={30} format={fmtDelay} onChange={onDelay} label={tr("player.audio.delay")} />
            </div>
          )}
          {onStepLine && (
            <div className="sub-split" role="group" aria-label={tr("player.subtitles.matchLine")} title={tr("player.subtitles.matchLineTitle")}>
              <button type="button" onClick={() => onStepLine(-1)}><ChevronLeft size={16} strokeWidth={2.4} /> {tr("player.subtitles.previousLine")}</button>
              <button type="button" onClick={() => onStepLine(1)}>{tr("player.subtitles.nextLine")} <ChevronRight size={16} strokeWidth={2.4} /></button>
            </div>
          )}
          {second && <label className="sub-line sub-toggle"><span className="sub-line-label">{tr("player.subtitles.secondSubtitle")}</span><Switch checked={second.on} onChange={second.onChange} /></label>}
        </section>
      )}
      <section className="sub-group" aria-label={tr("player.subtitles.text")}>
        <h3 className="sub-group-title">{tr("player.subtitles.text")}</h3>
        <div className="sub-line"><span className="sub-line-label">{tr("player.subtitles.font")}</span><SubtitleFontPicker style={saved} onChange={onChange} /></div>
        <div className="sub-dials" data-count={canPosition ? 3 : 2}>
          <div className="sub-dial"><span className="sub-dial-label">{tr("player.subtitles.size")}</span><Stepper value={style.size} step={10} min={50} max={200} format={fmtPct} onChange={(size) => onChange({ size })} label={tr("player.subtitles.size")} /></div>
          {canPosition && <div className="sub-dial"><span className="sub-dial-label">{tr("player.subtitles.lift")}</span><Stepper value={style.raise} step={2} min={0} max={40} format={(v) => (v === 0 ? "0" : `+${v}%`)} onChange={(raise) => onChange({ raise })} label={tr("player.subtitles.position")} /></div>}
          <div className="sub-dial"><span className="sub-dial-label">{tr("player.subtitles.opacity")}</span><Stepper value={style.opacity} step={10} min={20} max={100} format={fmtPct} onChange={(opacity) => onChange({ opacity })} label={tr("player.subtitles.opacity")} /></div>
        </div>
        <div className="sub-line"><span className="sub-line-label">{tr("player.subtitles.color")}</span><Swatches value={style.color} options={TEXT_COLORS} onChange={(color) => onChange({ color })} /></div>
      </section>
      <section className="sub-group" aria-label={tr("player.subtitles.edge")}>
        <div className="sub-group-head">
          <h3 className="sub-group-title">{tr("player.subtitles.outline")}</h3>
          {style.outline !== "none" && <Swatches value={style.outlineColor} options={OUTLINE_COLORS} onChange={(outlineColor) => onChange({ outlineColor })} />}
        </div>
        <StudioTiles label={tr("player.subtitles.outline")} value={style.outline} options={OUTLINES} onSelect={(outline) => onChange({ outline })} sampleStyle={(v) => ({ "--sample-stroke": `${OUTLINE_PX[v] * 1.4}px` } as CSSProperties)} />
        <h3 className="sub-group-title">{tr("player.subtitles.background")}</h3>
        <StudioTiles label={tr("player.subtitles.background")} value={style.background} options={BACKGROUNDS} onSelect={(background) => onChange({ background })} box={(v) => v > 0} sampleStyle={(v) => ({ "--sample-stroke": `${OUTLINE_PX[style.outline] * 1.4}px`, "--sample-box": `rgb(0 0 0 / ${v / 100})` } as CSSProperties)} />
      </section>
      <SubtitleResetButton className="sub-reset" disabled={isDefault} onChange={onChange} onDelay={onDelay} />
    </div>
  );
}

export const Setting = ({ label, caption, "data-setting": dataSetting, children }: { label: string; caption?: string; "data-setting"?: string; children: ReactNode }) => (
  <div className="sub-setting" data-setting={dataSetting}>
    <span className="sub-setting-text"><span className="sub-setting-label">{label}</span>{caption && <span className="sub-setting-caption">{caption}</span>}</span>
    {children}
  </div>
);

export function Stepper({ value, step, min, max, format, onChange, label }: { value: number; step: number; min: number; max: number; format: (v: number) => string; onChange: (v: number) => void; label: string }) {
  const tr = useT();
  const clamp = (v: number) => Math.round(Math.max(min, Math.min(max, v)) * 100) / 100;
  const latest = useRef({ value, onChange });
  latest.current = { value, onChange };
  const holdDelay = useRef<number>(undefined);
  const holdTick = useRef<number>(undefined);
  const heldFired = useRef(false);
  const heldReset = useRef<number>(undefined);
  const stopHold = (resetHeld = false) => {
    window.clearTimeout(holdDelay.current);
    window.clearInterval(holdTick.current);
    holdDelay.current = holdTick.current = undefined;
    if (resetHeld) {
      window.clearTimeout(heldReset.current);
      heldReset.current = undefined;
      heldFired.current = false;
    } else if (heldFired.current) {
      window.clearTimeout(heldReset.current);
      heldReset.current = window.setTimeout(() => {
        heldReset.current = undefined;
        heldFired.current = false;
      }, 0);
    }
  };
  useEffect(() => () => stopHold(true), []);
  useEffect(() => {
    if (value <= min || value >= max) stopHold(true);
  }, [value, min, max]);
  const startHold = (dir: -1 | 1) => {
    stopHold(true);
    holdDelay.current = window.setTimeout(() => {
      heldFired.current = true;
      holdTick.current = window.setInterval(() => {
        const next = clamp(latest.current.value + dir * step);
        if (next === latest.current.value) return stopHold(true);
        latest.current.value = next;
        latest.current.onChange(next);
      }, 75);
    }, 350);
  };
  const btn = (dir: -1 | 1, disabled: boolean, ariaLabel: string, icon: ReactNode) => (
    <button
      type="button"
      aria-label={ariaLabel}
      disabled={disabled}
      onPointerDown={(e) => e.button === 0 && !disabled && startHold(dir)}
      onPointerUp={() => stopHold(false)}
      onPointerLeave={() => stopHold(true)}
      onPointerCancel={() => stopHold(true)}
      onClick={() => {
        if (heldFired.current) {
          window.clearTimeout(heldReset.current);
          heldReset.current = undefined;
          heldFired.current = false;
        } else onChange(clamp(value + dir * step));
      }}
    >
      {icon}
    </button>
  );
  return (
    <div className="sub-stepper" role="group" aria-label={label}>
      {btn(-1, value <= min, tr("player.stepper.lessAria", { label: label.toLowerCase() }), <Minus size={16} strokeWidth={2.5} />)}
      <span className="sub-stepper-value tabular" aria-live="polite">{format(value)}</span>
      {btn(1, value >= max, tr("player.stepper.moreAria", { label: label.toLowerCase() }), <Plus size={16} strokeWidth={2.5} />)}
    </div>
  );
}

export function Swatches({ value, options, onChange, label }: { value: string; options: { value: string; label: string }[]; onChange: (v: string) => void; label?: string }) {
  const tr = useT();
  const isCustom = !options.some((o) => o.value.toUpperCase() === value.toUpperCase());
  const [draft, setDraft] = useState<string | null>(null);
  const timer = useRef<number>(undefined);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  useEffect(() => {
    setDraft(null);
  }, [value]);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const shown = draft ?? value;
  const shownCustom = !options.some((o) => o.value.toUpperCase() === shown.toUpperCase());
  return (
    <div className="sub-swatches" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          role="radio"
          aria-checked={o.value.toUpperCase() === shown.toUpperCase()}
          aria-label={o.label}
          title={o.label}
          className="sub-swatch"
          style={{ "--swatch": o.value } as CSSProperties}
          onClick={() => {
            window.clearTimeout(timer.current);
            setDraft(null);
            onChange(o.value);
          }}
        />
      ))}
      <label className="sub-swatch sub-swatch-custom" data-custom={shownCustom} title={tr("player.subtitles.customColor")} style={shownCustom ? ({ "--swatch": shown } as CSSProperties) : undefined}>
        <input
          type="color"
          aria-label={tr("player.subtitles.customColor")}
          value={draft ? draft.toLowerCase() : isCustom ? value.toLowerCase() : "#ff7a59"}
          onChange={(e) => {
            const next = e.target.value.toUpperCase();
            setDraft(next);
            window.clearTimeout(timer.current);
            timer.current = window.setTimeout(() => onChangeRef.current(next), 120);
          }}
        />
      </label>
    </div>
  );
}

export const Chips = <T extends string | number>({ value, options, onChange }: { value: T; options: { value: T; label: string }[]; onChange: (v: T) => void }) => (
  <div className="source-chips" role="radiogroup">
    {options.map((o) => <Chip key={o.value} variant="choice" role="radio" aria-checked={o.value === value} pressed={o.value === value} onClick={() => onChange(o.value)}>{o.label}</Chip>)}
  </div>
);

const MPV_READ: [keyof MpvSubOptions, string][] = [
  ["fontSize", "sub-font-size"], ["marginX", "sub-margin-x"], ["marginY", "sub-margin-y"],
  ["scaleByWindow", "sub-scale-by-window"], ["scaleWithWindow", "sub-scale-with-window"], ["useMargins", "sub-use-margins"],
];
const isOsd = (v: unknown): v is OsdDimensions =>
  !!v && typeof v === "object" && ["w", "h", "mt", "mb", "ml", "mr"].every((k) => typeof (v as Record<string, unknown>)[k] === "number") && (v as OsdDimensions).h > 0;

const extents = new Map<string, number>();
function measureExtent(spec: string): number {
  const known = extents.get(spec);
  if (known) return known;
  const ctx = document.createElement("canvas").getContext?.("2d");
  if (!ctx) return 1;
  ctx.font = spec;
  const m = ctx.measureText("Hg");
  const extent = (m.fontBoundingBoxAscent + m.fontBoundingBoxDescent) / 100;
  if (!(extent > 0)) return 1;
  if (document.fonts?.check?.(spec) !== false) extents.set(spec, extent);
  return extent;
}

export function SubtitlePreview({ style: saved, media }: { style: SubtitleStyle; media: MediaLike | null }) {
  const tr = useT();
  const style = complete(saved);
  const mpv = isMpv(media) ? media : null;
  const [line, setLine] = useState("");
  const [osd, setOsd] = useState<OsdDimensions | null>(null);
  const [read, setRead] = useState<Partial<MpvSubOptions>>({});
  const [viewport, setViewport] = useState(() => ({ w: window.innerWidth, h: window.innerHeight }));
  const [releaseFont, setReleaseFont] = useState<string | null>(null);
  const font = releaseFont ?? style.font;
  const spec = `${font === DEFAULT_FONT ? 600 : 400} 100px "${font}", "Segoe UI", system-ui, sans-serif`;
  const [extent, setExtent] = useState(() => measureExtent(spec));

  useEffect(() => {
    const onResize = () => setViewport({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  useEffect(() => {
    let alive = true;
    setExtent(measureExtent(spec));
    void document.fonts?.load?.(spec).then(() => alive && setExtent(measureExtent(spec))).catch(() => {});
    return () => { alive = false; };
  }, [spec]);
  useEffect(() => {
    setRead({}); setOsd(null); setReleaseFont(null);
    if (!mpv) return;
    let alive = true, track: unknown;
    for (const [key, name] of MPV_READ) mpv.command("get_property", name).then((v) => alive && typeof v === typeof MPV_SUB_DEFAULTS[key] && setRead((r) => ({ ...r, [key]: v }))).catch(() => {});
    const poll = () => {
      mpv.command("get_property", "sub-text").then((t) => alive && setLine(typeof t === "string" ? t.trim() : "")).catch(() => alive && setLine(""));
      mpv.command("get_property", "osd-dimensions").then((d) => alive && isOsd(d) && setOsd((old) => (old && JSON.stringify(old) === JSON.stringify(d) ? old : d))).catch(() => {});
      if (!style.fontFromSubtitles) return;
      const sub = mpv.playing("sub");
      const id = sub && (sub.codec === "ass" || sub.codec === "ssa") ? sub.id : null;
      if (id === track) return;
      track = id;
      if (id === null) return setReleaseFont(null);
      mpv.command("get_property", "sub-ass-extradata").then((text) => alive && track === id && setReleaseFont((typeof text === "string" && dialogueStyles(parseAssHeader(text).styles)[0]?.font) || null)).catch(() => alive && setReleaseFont(null));
    };
    poll();
    const id = window.setInterval(poll, 500);
    window.addEventListener("resize", poll);
    return () => { alive = false; window.clearInterval(id); window.removeEventListener("resize", poll); };
  }, [mpv, style.fontFromSubtitles]);

  let box: { size: number; line: number; stroke: number; shadow: string; bottom: number; side: number; pad: number };
  if (mpv) {
    const win = osd ?? { w: viewport.w, h: viewport.h, mt: 0, mb: 0, ml: 0, mr: 0 };
    const b = mpvSubtitleBox(win, { ...MPV_SUB_DEFAULTS, ...read, scale: style.size / 100, borderSize: OUTLINE_PX[style.outline], shadowOffset: shadowOffset(style), pos: 100 - style.raise }, viewport.h / win.h);
    box = { size: fontSizeForLine(b.line, extent), line: b.line, stroke: b.border * 2, shadow: b.shadow ? `${b.shadow}px ${b.shadow}px 0 var(--scrim-2)` : "none", bottom: b.bottom, side: b.side, pad: b.border };
  } else {
    const size = cueFontSize(viewport.w, parseFloat(getComputedStyle(document.documentElement).fontSize) || 16, style.size / 100);
    box = { size, line: size * CUE_LINE_HEIGHT, stroke: 0, shadow: "var(--sub-shadow)", bottom: 0, side: 0, pad: 0 };
  }

  const vars = {
    ...(mpv ? {} : subtitleCueVars(saved)),
    "--sub-color": hexToRgb(style.color, style.opacity), "--sub-edge": hexToRgb(style.outlineColor, style.opacity),
    "--sub-bg": `rgb(0 0 0 / ${style.background / 100})`, "--sub-size": `${box.size}px`, "--sub-line": `${box.line}px`,
    "--sub-stroke": `${box.stroke}px`, "--sub-text-shadow": box.shadow, "--sub-bottom": `${box.bottom}px`, "--sub-side": `${box.side}px`, "--sub-pad": `${box.pad}px`,
    ...fontVars(font),
  } as CSSProperties;
  return <div className="sub-preview" style={vars} data-engine={mpv ? "mpv" : "built-in"} aria-hidden><p className="sub-preview-line"><span className="sub-preview-text">{line || tr("player.subtitles.sampleText")}</span></p></div>;
}
