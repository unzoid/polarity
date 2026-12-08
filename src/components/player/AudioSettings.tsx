import { useMemo } from "react";
import { useT } from "../../lib/i18n";
import { setPrefs, usePrefs, type DrcProfile } from "../../lib/settings";
import { Chips, Setting, Stepper } from "./SubtitleSettings";

export function AudioSettings({ delay, onDelay }: { delay: number; onDelay: (seconds: number) => void }) {
  const t = useT();
  const { dialogueBoost, volumeLeveling, drcProfile } = usePrefs();
  const onOff = useMemo(() => [{ value: 0, label: t("common.off") }, { value: 1, label: t("common.on") }], [t]);
  const drcProfiles = useMemo<{ value: DrcProfile; label: string }[]>(
    () => [
      { value: "pure", label: t("player.audio.drcPure") },
      { value: "livingRoom", label: t("player.audio.drcRoom") },
      { value: "lateNight", label: t("player.audio.drcNight") },
    ],
    [t],
  );
  return (
    <div className="sub-settings">
      <Setting label={t("player.audio.delay")} caption={delay === 0 ? undefined : delay > 0 ? t("player.timing.later") : t("player.timing.earlier")}>
        <div className="sub-delay-row">
          <Stepper value={delay} step={0.05} min={-10} max={10} format={(v) => `${v > 0 ? "+" : ""}${v.toFixed(2)}s`} onChange={onDelay} label={t("player.audio.delayAria")} />
          {delay !== 0 && <button type="button" className="sub-delay-zero" onClick={() => onDelay(0)} aria-label={t("player.audio.resetDelayAria")}>0s</button>}
        </div>
      </Setting>
      <Setting label={t("player.audio.boostDialogue")}><Chips value={dialogueBoost ? 1 : 0} options={onOff} onChange={(v) => setPrefs({ dialogueBoost: v === 1 })} /></Setting>
      <Setting label={t("player.audio.evenVolume")}><Chips value={volumeLeveling ? 1 : 0} options={onOff} onChange={(v) => setPrefs({ volumeLeveling: v === 1 })} /></Setting>
      <Setting label={t("player.audio.dynamicRange")}><Chips value={drcProfile} options={drcProfiles} onChange={(v) => setPrefs({ drcProfile: v })} /></Setting>
    </div>
  );
}
