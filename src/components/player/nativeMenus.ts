import type { NativeDialog } from "../../lib/platform";

export const speedLabel = (rate: number) => (rate === 1 ? "1x (Normal)" : `${rate}x`);

export const speedMenu = (speeds: number[], rate: number): Omit<NativeDialog, "anchor"> => ({
  kind: "menu",
  title: "Playback Speed",
  actions: speeds.map((r) => ({ id: String(r), label: speedLabel(r), style: "default", checked: r === rate })),
});

export function pickedSpeed(id: string | null): number | null {
  const r = id == null ? NaN : Number(id);
  return Number.isFinite(r) && r > 0 ? r : null;
}
