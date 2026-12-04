import { Brightness } from "../icons";
import type { MediaLike } from "./mpvMedia";
import { LevelHud, useHoldLinger } from "./VolumeHud";

export function BrightnessHud({ level, held, media }: { level: number; held: boolean; media: MediaLike | null }) {
  const [visible] = useHoldLinger(held);
  return <LevelHud visible={visible} side="left" label={`Brightness ${Math.round(level * 100)}%`} fill={level} media={media} icon={<Brightness className="volume-hud-icon" data-covered={level > 0.2} size="1.5rem" />} />;
}
