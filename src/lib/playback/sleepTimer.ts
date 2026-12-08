import { t } from "../i18n";

export type SleepChoice = "off" | "15" | "30" | "45" | "60" | "90" | "episode";

export const SLEEP_CHOICES: { id: SleepChoice; label: string }[] = [
  { id: "off", label: "Off" }, { id: "15", label: "15 minutes" }, { id: "30", label: "30 minutes" },
  { id: "45", label: "45 minutes" }, { id: "60", label: "1 hour" }, { id: "90", label: "1 hour 30 minutes" },
  { id: "episode", label: "End of this episode" },
];

export function sleepChoiceLabel(id: SleepChoice, isSeries = true): string {
  switch (id) {
    case "off": return t("common.off");
    case "15": return t("player.sleep.minutes", { count: 15 });
    case "30": return t("player.sleep.minutes", { count: 30 });
    case "45": return t("player.sleep.minutes", { count: 45 });
    case "60": return t("player.sleep.oneHour");
    case "90": return t("player.sleep.oneHourThirty");
    case "episode": return isSeries ? t("player.sleep.endOfEpisode") : t("player.sleep.endOfVideo");
  }
}

export const FADE_MS = 30_000;
export const WARN_MS = 60_000;
export const EXTEND_MS = 15 * 60_000;

export type SleepTimer = { kind: "at"; deadline: number } | { kind: "episode" };

export const startSleep = (choice: SleepChoice, now: number): SleepTimer | null =>
  choice === "off" ? null : choice === "episode" ? { kind: "episode" } : { kind: "at", deadline: now + Number(choice) * 60_000 };

export const extendSleep = (timer: SleepTimer, now: number, left: number | null): SleepTimer => ({
  kind: "at",
  deadline: Math.max(timer.kind === "at" ? timer.deadline : now + Math.max(0, left ?? 0), now) + EXTEND_MS,
});

export function sleepLeft(timer: SleepTimer, now: number, mediaLeft?: number, rate = 1): number | null {
  if (timer.kind === "at") return timer.deadline - now;
  return mediaLeft == null || !Number.isFinite(mediaLeft) ? null : (Math.max(0, mediaLeft) * 1000) / (rate > 0 ? rate : 1);
}

export const sleepGain = (left: number | null): number => (left == null || left >= FADE_MS ? 1 : Math.max(0, left / FADE_MS));
export const sleepWarns = (left: number | null) => left != null && left > 0 && left <= WARN_MS;
export const sleepDone = (left: number | null) => left != null && left <= 0;

export function sleepLabel(left: number): string {
  const s = Math.max(0, Math.ceil(left / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}
