import { memo, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, Reset } from "../components/icons";
import {
  BACKGROUNDS, complete, fmtDelay, fmtPct, isDefaultStyle, OUTLINE_COLORS, OUTLINES, Stepper,
  SubtitleFontPicker, SubtitleResetButton, Swatches, TEXT_COLORS, type SubtitleControlsProps,
} from "../components/player/SubtitleSettings";
import { Switch } from "../components/ui/Switch";
import { Tip } from "../components/ui/Tooltip";
import { setPrefs, usePref, type DrcProfile } from "../lib/settings";
import { IconCheck } from "./DeskPlayerIcons";

const formatRaise = (v: number) => (v === 0 ? "Default" : `+${v}%`);
const formatAudioDelay = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(2)}s`;

const DRC_PROFILES: { value: DrcProfile; label: string }[] = [
  { value: "pure", label: "Pure cinema" },
  { value: "livingRoom", label: "Living room" },
  { value: "lateNight", label: "Late night" },
];

const Section = ({ title, children }: { title: string; children: ReactNode }) => (
  <section className="dk-pl-style-col" aria-label={title}>
    <h3 className="dk-pl-style-title">{title}</h3>
    {children}
  </section>
);
const RowText = ({ label, detail }: { label: string; detail?: string }) => (
  <span className="dk-pl-style-text">
    <span className="dk-pl-style-label">{label}</span>
    {detail && <span className="dk-pl-style-detail">{detail}</span>}
  </span>
);
const Row = ({ label, detail, children }: { label: string; detail?: string; children: ReactNode }) => (
  <div className="dk-pl-style-row">
    <RowText label={label} detail={detail} />
    {children}
  </div>
);

function Choices<T extends string | number>({ label, value, options, onChange }: { label: string; value: T; options: { value: T; label: string }[]; onChange: (v: T) => void }) {
  return (
    <div role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button key={o.value} type="button" role="radio" aria-checked={o.value === value} className="dk-pl-track-row" onClick={() => onChange(o.value)}>
          <span className="dk-pl-track-check" aria-hidden>{o.value === value && <IconCheck size={18} stroke={2.2} />}</span>
          <span className="dk-pl-track-text"><span className="dk-pl-track-label">{o.label}</span></span>
        </button>
      ))}
    </div>
  );
}

/**
 * Subtitle Style in the desk player's Audio & Subtitles sheet, drawn in the sheet's own language: columns with a
 * heading each, plain rows of a label and its control, and the fixed choices (outline, background) as the same
 * check-mark lists as the track lists beside them. No wells or tiles; the subtitles on the picture are the preview.
 * The columns wrap to fit the window (deskPlayer.css, .dk-pl-style).
 */
export const DeskSubtitleStyle = memo(function DeskSubtitleStyle({ style: saved, onChange, delay, onDelay, onStepLine, second, canPosition }: SubtitleControlsProps) {
  const style = complete(saved);
  const timing = canPosition && onDelay && delay !== undefined;
  return (
    <div className="dk-pl-style">
      <div className="dk-pl-style-cols">
        {(timing || onStepLine || second) && (
          <Section title="Timing">
            {timing && (
              <Row label="Delay" detail={delay === 0 ? "In sync" : delay > 0 ? "Subtitles later" : "Subtitles earlier"}>
                <Stepper value={delay} step={0.1} min={-30} max={30} format={fmtDelay} onChange={onDelay} label="Delay" />
              </Row>
            )}
            {onStepLine && (
              <Row label="Match a line">
                <div className="dk-pl-style-pair" role="group" aria-label="Match a line">
                  <Tip content="Previous line" side="top"><button type="button" aria-label="Previous line" onClick={() => onStepLine(-1)}><ChevronLeft size={16} strokeWidth={2.4} /></button></Tip>
                  <Tip content="Next line" side="top"><button type="button" aria-label="Next line" onClick={() => onStepLine(1)}><ChevronRight size={16} strokeWidth={2.4} /></button></Tip>
                </div>
              </Row>
            )}
            {second && <label className="dk-pl-style-row"><RowText label="Second subtitle" /><Switch checked={second.on} onChange={second.onChange} /></label>}
          </Section>
        )}
        <Section title="Text">
          <Row label="Font"><SubtitleFontPicker style={saved} onChange={onChange} /></Row>
          <Row label="Size"><Stepper value={style.size} step={10} min={50} max={200} format={fmtPct} onChange={(size) => onChange({ size })} label="Size" /></Row>
          {canPosition && <Row label="Position"><Stepper value={style.raise} step={2} min={0} max={40} format={formatRaise} onChange={(raise) => onChange({ raise })} label="Position" /></Row>}
          <Row label="Opacity"><Stepper value={style.opacity} step={10} min={20} max={100} format={fmtPct} onChange={(opacity) => onChange({ opacity })} label="Opacity" /></Row>
          <Row label="Color"><Swatches value={style.color} options={TEXT_COLORS} onChange={(color) => onChange({ color })} label="Text color" /></Row>
        </Section>
        <Section title="Outline">
          <Choices label="Outline" value={style.outline} options={OUTLINES} onChange={(outline) => onChange({ outline })} />
          {style.outline !== "none" && <Row label="Color"><Swatches value={style.outlineColor} options={OUTLINE_COLORS} onChange={(outlineColor) => onChange({ outlineColor })} label="Outline color" /></Row>}
          <h3 className="dk-pl-style-title" data-follows>Background</h3>
          <Choices label="Background" value={style.background} options={BACKGROUNDS} onChange={(background) => onChange({ background })} />
        </Section>
      </div>
      <SubtitleResetButton className="dk-pl-style-reset" disabled={isDefaultStyle(saved) && !delay} onChange={onChange} onDelay={onDelay} />
    </div>
  );
});

/**
 * The Audio column's sound settings, in the same language as Subtitle Style beside it: headed columns of plain
 * rows, switches for the on/off options and a check-mark list for the dynamic range. The delay is this source's
 * (lib/playback/trackMemory.ts); the rest are this device's, as in Settings → Subtitles & Audio.
 */
export const DeskSoundSettings = memo(function DeskSoundSettings({ delay, onDelay }: { delay: number; onDelay: (seconds: number) => void }) {
  const dialogueBoost = usePref("dialogueBoost");
  const volumeLeveling = usePref("volumeLeveling");
  const drcProfile = usePref("drcProfile");
  return (
    <div className="dk-pl-style">
      <div className="dk-pl-style-cols">
        <Section title="Sound">
          <Row label="Delay" detail={delay === 0 ? "In sync" : delay > 0 ? "Sound later" : "Sound earlier"}>
            <Stepper value={delay} step={0.05} min={-10} max={10} format={formatAudioDelay} onChange={onDelay} label="Audio delay" />
          </Row>
          <label className="dk-pl-style-row"><RowText label="Boost dialogue" /><Switch checked={dialogueBoost} onChange={(on) => setPrefs({ dialogueBoost: on })} /></label>
          <label className="dk-pl-style-row"><RowText label="Even out volume" /><Switch checked={volumeLeveling} onChange={(on) => setPrefs({ volumeLeveling: on })} /></label>
        </Section>
        <Section title="Dynamic range">
          <Choices label="Dynamic range" value={drcProfile} options={DRC_PROFILES} onChange={(v) => setPrefs({ drcProfile: v })} />
        </Section>
      </div>
      <button type="button" className="dk-pl-style-reset" disabled={delay === 0} onClick={() => onDelay(0)}><Reset size={15} strokeWidth={2.25} /> Reset delay</button>
    </div>
  );
});
