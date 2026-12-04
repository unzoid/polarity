import { setPrefs, usePrefs, type DrcProfile } from "../../lib/settings";
import { Chips, Setting, Stepper } from "./SubtitleSettings";

const ON_OFF = [{ value: 0, label: "Off" }, { value: 1, label: "On" }];
const DRC_PROFILES: { value: DrcProfile; label: string }[] = [
  { value: "pure", label: "Pure" }, { value: "livingRoom", label: "Room" }, { value: "lateNight", label: "Night" },
];

export function AudioSettings({ delay, onDelay }: { delay: number; onDelay: (seconds: number) => void }) {
  const { dialogueBoost, volumeLeveling, drcProfile } = usePrefs();
  return (
    <div className="sub-settings">
      <Setting label="Delay" caption={delay === 0 ? undefined : delay > 0 ? "Later" : "Earlier"}>
        <div className="sub-delay-row">
          <Stepper value={delay} step={0.05} min={-10} max={10} format={(v) => `${v > 0 ? "+" : ""}${v.toFixed(2)}s`} onChange={onDelay} label="Audio delay" />
          {delay !== 0 && <button type="button" className="sub-delay-zero" onClick={() => onDelay(0)} aria-label="Reset audio delay">0s</button>}
        </div>
      </Setting>
      <Setting label="Boost dialogue"><Chips value={dialogueBoost ? 1 : 0} options={ON_OFF} onChange={(v) => setPrefs({ dialogueBoost: v === 1 })} /></Setting>
      <Setting label="Even out volume"><Chips value={volumeLeveling ? 1 : 0} options={ON_OFF} onChange={(v) => setPrefs({ volumeLeveling: v === 1 })} /></Setting>
      <Setting label="Dynamic range"><Chips value={drcProfile} options={DRC_PROFILES} onChange={(v) => setPrefs({ drcProfile: v })} /></Setting>
    </div>
  );
}
