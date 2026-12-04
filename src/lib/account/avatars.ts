/** Profile avatars rendered by DiceBear (components/Avatar.tsx); unknown ids fall back to AVATARS[0]. */
export type AvatarStyle = "glass" | "notionists" | "thumbs";
export type AvatarGroup = "abstract" | "people" | "friends";
export interface AvatarDef { id: string; style: AvatarStyle; seed: string; from: string; to: string; ink?: string; group: AvatarGroup; }

const grp = (style: AvatarStyle, group: AvatarGroup) =>
  <const Id extends string>(id: Id, from: string, to: string, ink?: string) =>
    ({ id, style, seed: id, from, to, ...(ink ? { ink } : {}), group });
const [abs, ppl, frd] = [grp("glass", "abstract"), grp("notionists", "people"), grp("thumbs", "friends")];

export const AVATARS = [
  abs("aurora", "#1d4ed8", "#22d3ee"), abs("ember", "#c2410c", "#facc15"), abs("lagoon", "#0f766e", "#5eead4"), abs("dusk", "#6d28d9", "#f472b6"),
  abs("moss", "#3f6212", "#a3e635"), abs("tide", "#1e3a8a", "#818cf8"), abs("coral", "#be123c", "#fb923c"), abs("graphite", "#27272a", "#a1a1aa"),
  ppl("ada", "#fde68a", "#fcd34d"), ppl("milo", "#bae6fd", "#7dd3fc"), ppl("noor", "#fbcfe8", "#f9a8d4"), ppl("kai", "#bbf7d0", "#86efac"),
  ppl("iris", "#ddd6fe", "#c4b5fd"), ppl("otto", "#fed7aa", "#fdba74"), ppl("luz", "#a5f3fc", "#67e8f9"), ppl("rex", "#e5e7eb", "#d1d5db"),
  frd("pip", "#f43f5e", "#fb7185", "9f1239"), frd("bo", "#0ea5e9", "#38bdf8", "0c4a6e"), frd("zuzu", "#10b981", "#34d399", "065f46"),
  frd("momo", "#8b5cf6", "#a78bfa", "4c1d95"), frd("tok", "#f59e0b", "#fbbf24", "92400e"), frd("fig", "#ec4899", "#f472b6", "831843"),
] as const satisfies readonly AvatarDef[];

export type AvatarId = (typeof AVATARS)[number]["id"];
export const AVATAR_GROUPS: { id: AvatarGroup; name: string }[] = [
  { id: "abstract", name: "Abstract" }, { id: "people", name: "People" }, { id: "friends", name: "Friends" },
];

const LEGACY: Record<string, AvatarId> = {
  blue: "aurora", amber: "ember", green: "lagoon", red: "coral", violet: "dusk",
  teal: "tide", pink: "noor", slate: "graphite", orange: "otto", lime: "moss",
  cat: "pip", bear: "bo", robot: "rex", alien: "momo", ghost: "iris",
  monster: "fig", fox: "kai", frog: "zuzu", panda: "milo", owl: "ada",
};

export const avatarDef = (id: string): AvatarDef => AVATARS.find((a) => a.id === (LEGACY[id] ?? id)) ?? AVATARS[0];
export const normalizeAvatar = (id: string): AvatarId => avatarDef(id).id as AvatarId;
export const nextAvatar = (taken: string[]): AvatarId => (AVATARS.find((a) => !taken.includes(a.id)) ?? AVATARS[taken.length % AVATARS.length]).id;
