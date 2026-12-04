import { ORIGINAL_LANGUAGE, PREFERRED_LANGUAGES, languageName } from "./languages";

export const CAPTIONS_OFF = "off";
export const CAPTIONS_NOTE =
  "Captions come in the language you pick where the video has it; otherwise YouTube's player picks one. YouTube doesn't let an app see which languages a video has or change its audio and caption style, so those stay in its own settings, which a remote can't reach. Picking reloads YouTube's player where it is.";
export const SPEED_PARTY_NOTE = "A watch party plays at 1x for everyone.";
export const SPEED_ONE_NOTE = "YouTube's player only plays this video at normal speed.";

export function captionChoices(preferred?: string): { id: string; label: string }[] {
  const codes = [...new Set([...(preferred && preferred !== ORIGINAL_LANGUAGE ? [preferred] : []), ...PREFERRED_LANGUAGES])];
  return [{ id: CAPTIONS_OFF, label: "Off" }, ...codes.map((c) => ({ id: c, label: languageName(c) ?? c }))];
}

export const speedChoices = (available: readonly number[], fallback: readonly number[]): readonly number[] =>
  available.length ? available : fallback;
