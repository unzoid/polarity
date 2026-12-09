import { memo, useMemo, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, Reset } from "../components/icons";
import {
  BACKGROUNDS, complete, fmtDelay, fmtPct, isDefaultStyle, OUTLINE_COLORS, OUTLINES, Stepper,
  SubtitleFontPicker, SubtitleResetButton, Swatches, TEXT_COLORS, type SubtitleControlsProps,
} from "../components/player/SubtitleSettings";
import { Switch } from "../components/ui/Switch";
import { Tip } from "../components/ui/Tooltip";
import { useT } from "../lib/i18n";
import { setPrefs, usePref, type DrcProfile } from "../lib/settings";
import { IconCheck } from "./DeskPlayerIcons";

const formatAudioDelay = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(2)}s`;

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
  const t = useT();
  const style = complete(saved);
  const timing = canPosition && onDelay && delay !== undefined;
  const formatRaise = (v: number) => (v === 0 ? t("common.default") : `+${v}%`);
  return (
    <div className="dk-pl-style">
      <div className="dk-pl-style-cols">
        {(timing || onStepLine || second) && (
          <Section title={t("player.subtitles.timing")}>
            {timing && (
              <Row label={t("player.audio.delay")} detail={delay === 0 ? t("player.timing.inSync") : delay > 0 ? t("player.subtitles.later") : t("player.subtitles.earlier")}>
                <Stepper value={delay} step={0.1} min={-30} max={30} format={fmtDelay} onChange={onDelay} label={t("player.audio.delay")} />
              </Row>
            )}
            {onStepLine && (
              <Row label={t("player.subtitles.matchLine")}>
                <div className="dk-pl-style-pair" role="group" aria-label={t("player.subtitles.matchLine")}>
                  <Tip content={t("player.subtitles.previousLine")} side="top"><button type="button" aria-label={t("player.subtitles.previousLine")} onClick={() => onStepLine(-1)}><ChevronLeft size={16} strokeWidth={2.4} /></button></Tip>
                  <Tip content={t("player.subtitles.nextLine")} side="top"><button type="button" aria-label={t("player.subtitles.nextLine")} onClick={() => onStepLine(1)}><ChevronRight size={16} strokeWidth={2.4} /></button></Tip>
                </div>
              </Row>
            )}
            {second && <label className="dk-pl-style-row"><RowText label={t("player.subtitles.secondSubtitle")} /><Switch checked={second.on} onChange={second.onChange} /></label>}
          </Section>
        )}
        <Section title={t("player.subtitles.text")}>
          <Row label={t("player.subtitles.font")}><SubtitleFontPicker style={saved} onChange={onChange} /></Row>
          <Row label={t("player.subtitles.size")}><Stepper value={style.size} step={10} min={50} max={200} format={fmtPct} onChange={(size) => onChange({ size })} label={t("player.subtitles.size")} /></Row>
          {canPosition && <Row label={t("player.subtitles.position")}><Stepper value={style.raise} step={2} min={0} max={40} format={formatRaise} onChange={(raise) => onChange({ raise })} label={t("player.subtitles.position")} /></Row>}
          <Row label={t("player.subtitles.opacity")}><Stepper value={style.opacity} step={10} min={20} max={100} format={fmtPct} onChange={(opacity) => onChange({ opacity })} label={t("player.subtitles.opacity")} /></Row>
          <Row label={t("player.subtitles.color")}><Swatches value={style.color} options={TEXT_COLORS} onChange={(color) => onChange({ color })} label={t("player.subtitles.textColorAria")} /></Row>
        </Section>
        <Section title={t("player.subtitles.outline")}>
          <Choices label={t("player.subtitles.outline")} value={style.outline} options={OUTLINES} onChange={(outline) => onChange({ outline })} />
          {style.outline !== "none" && <Row label={t("player.subtitles.color")}><Swatches value={style.outlineColor} options={OUTLINE_COLORS} onChange={(outlineColor) => onChange({ outlineColor })} label={t("player.subtitles.outlineColor")} /></Row>}
          <h3 className="dk-pl-style-title" data-follows>{t("player.subtitles.background")}</h3>
          <Choices label={t("player.subtitles.background")} value={style.background} options={BACKGROUNDS} onChange={(background) => onChange({ background })} />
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
  const t = useT();
  const dialogueBoost = usePref("dialogueBoost");
  const volumeLeveling = usePref("volumeLeveling");
  const drcProfile = usePref("drcProfile");
  const drcProfiles = useMemo<{ value: DrcProfile; label: string }[]>(
    () => [
      { value: "pure", label: t("player.audio.drcPureFull") },
      { value: "livingRoom", label: t("player.audio.drcRoomFull") },
      { value: "lateNight", label: t("player.audio.drcNightFull") },
    ],
    [t],
  );
  return (
    <div className="dk-pl-style">
      <div className="dk-pl-style-cols">
        <Section title={t("player.tracks.sound")}>
          <Row label={t("player.audio.delay")} detail={delay === 0 ? t("player.timing.inSync") : delay > 0 ? t("player.audio.soundLater") : t("player.audio.soundEarlier")}>
            <Stepper value={delay} step={0.05} min={-10} max={10} format={formatAudioDelay} onChange={onDelay} label={t("player.audio.delayAria")} />
          </Row>
          <label className="dk-pl-style-row"><RowText label={t("player.audio.boostDialogue")} /><Switch checked={dialogueBoost} onChange={(on) => setPrefs({ dialogueBoost: on })} /></label>
          <label className="dk-pl-style-row"><RowText label={t("player.audio.evenVolume")} /><Switch checked={volumeLeveling} onChange={(on) => setPrefs({ volumeLeveling: on })} /></label>
        </Section>
        <Section title={t("player.audio.dynamicRange")}>
          <Choices label={t("player.audio.dynamicRange")} value={drcProfile} options={drcProfiles} onChange={(v) => setPrefs({ drcProfile: v })} />
        </Section>
      </div>
      <button type="button" className="dk-pl-style-reset" disabled={delay === 0} onClick={() => onDelay(0)}><Reset size={15} strokeWidth={2.25} /> {t("player.audio.resetDelay")}</button>
    </div>
  );
});
