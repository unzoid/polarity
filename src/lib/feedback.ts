import { formFactor, isTvDevice, os, type FormFactor, type Os } from "./platform";

const ISSUES = "https://github.com/unzoid/polarity/issues/new";
export const FEEDBACK_EMAIL = "support@getpolar.app";
export type FeedbackKind = "bug" | "playback" | "look" | "idea";

export const FEEDBACK_KINDS: { id: FeedbackKind; label: string }[] = [
  { id: "bug", label: "Something doesn't work" },
  { id: "playback", label: "Playback or a source doesn't work" },
  { id: "look", label: "Looks or feels off" },
  { id: "idea", label: "Idea or feature request" },
];

export interface FeedbackContext { os: Os; form: FormFactor; tvDevice: boolean; tvMode: boolean; version?: string }

export function feedbackContext(version?: string): FeedbackContext {
  const tvMode = typeof document !== "undefined" && document.documentElement.dataset.tv === "true";
  return { os, form: formFactor().form, tvDevice: isTvDevice, tvMode, version };
}

const SYSTEMS: Record<Os, string | undefined> = {
  windows: "Windows", macos: "macOS", linux: "Linux", android: "Android phone or tablet", ios: undefined,
};
const systemChoice = ({ os, tvDevice }: FeedbackContext) => (tvDevice ? "Android TV / Google TV / Fire TV" : SYSTEMS[os]);
const interfaceChoice = ({ tvMode, form }: FeedbackContext) => (tvMode ? "TV mode" : form === "desktop" ? "Desktop" : "Phone");
const deviceChoice = ({ tvMode, tvDevice, form }: FeedbackContext) =>
  tvMode || tvDevice ? "TV" : form === "desktop" ? "Desktop (Windows, macOS, Linux)" : "Phone or tablet";

export function feedbackUrl(kind: FeedbackKind, ctx: FeedbackContext): string {
  const q = new URLSearchParams();
  const set = (k: string, v: string | undefined) => v && q.set(k, v);
  const templates: Record<FeedbackKind, [string, Record<string, string | undefined>]> = {
    bug: ["1-bug.yml", { platform: systemChoice(ctx), mode: interfaceChoice(ctx), version: ctx.version }],
    playback: ["2-playback.yml", { platform: systemChoice(ctx), version: ctx.version }],
    look: ["5-look-and-feel.yml", { mode: interfaceChoice(ctx) }],
    idea: ["6-feature.yml", { platform: deviceChoice(ctx) }],
  };
  const [template, fields] = templates[kind];
  q.set("template", template);
  for (const [k, v] of Object.entries(fields)) set(k, v);
  return `${ISSUES}?${q}`;
}
