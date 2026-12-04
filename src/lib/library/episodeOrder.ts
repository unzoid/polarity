import { isReleased, seasonLabel } from "../format";
import type { Video } from "../types";
import { adjacentVideo } from "./_shared";

export type EpisodeOrderKind = "original" | "absolute" | "dvd" | "digital" | "storyArc" | "production" | "tv" | "other";
export interface EpisodeOrderInfo { id: string; name: string; kind: EpisodeOrderKind; description?: string; episodeCount: number; groupCount: number; }
export interface EpisodeOrderGroup { name: string; episodes: string[]; }
export interface EpisodeOrder { id: string; name: string; kind: EpisodeOrderKind; groups: EpisodeOrderGroup[]; }
export interface OrderedGroup { id: number; label: string; videos: Video[]; leftover?: boolean; }
export interface OrderView { id: string; name: string; groups: OrderedGroup[]; sequence: Video[]; number: Map<string, number>; groupOf: Map<string, number>; }

export const LEFTOVER_LABEL = "Not in This Order";

const KIND_LABELS: Record<EpisodeOrderKind, string> = {
  original: "Original Air Date", absolute: "Absolute", dvd: "DVD", digital: "Digital",
  storyArc: "Story Arc", production: "Production", tv: "TV", other: "Other",
};

export function orderLabel(o: Pick<EpisodeOrderInfo, "name" | "kind">): string {
  const kind = KIND_LABELS[o.kind] ?? KIND_LABELS.other;
  const name = o.name.trim() || kind;
  return name.toLowerCase().includes(kind.toLowerCase()) || o.kind === "other" ? name : `${name} · ${kind}`;
}

export function orderView(order: EpisodeOrder, videos: Video[]): OrderView {
  const byId = new Map(videos.map((v) => [v.id, v]));
  const placed = new Set<string>();
  const groups: OrderedGroup[] = [];
  order.groups.forEach((g, i) => {
    const list = g.episodes.flatMap((id) => {
      const v = byId.get(id);
      if (!v || placed.has(id)) return [];
      placed.add(id);
      return [v];
    });
    if (list.length) groups.push({ id: groups.length + 1, label: g.name.trim() || `Part ${i + 1}`, videos: list });
  });
  const rest = videos.filter((v) => !placed.has(v.id));
  if (rest.length) groups.push({ id: groups.length + 1, label: LEFTOVER_LABEL, videos: rest, leftover: true });

  const number = new Map<string, number>();
  const groupOf = new Map<string, number>();
  for (const g of groups) {
    g.videos.forEach((v, i) => {
      number.set(v.id, i + 1);
      groupOf.set(v.id, g.id);
    });
  }
  return { id: order.id, name: order.name, groups, sequence: groups.flatMap((g) => g.videos), number, groupOf };
}

const leftoverGroupId = (view: OrderView) => {
  const last = view.groups[view.groups.length - 1];
  if (last?.leftover) return last.id;
  for (let i = 0; i < view.groups.length; i++) if (view.groups[i].leftover) return view.groups[i].id;
  return undefined;
};
const samePart = (view: OrderView) => {
  const leftoverId = leftoverGroupId(view);
  return (a: Video, b: Video) =>
    (leftoverId !== undefined && view.groupOf.get(a.id) === leftoverId) ===
    (leftoverId !== undefined && view.groupOf.get(b.id) === leftoverId);
};

export const nextInOrder = (view: OrderView, videoId: string) => adjacentVideo(view.sequence, videoId, 1, samePart(view));
export const previousInOrder = (view: OrderView, videoId: string) => adjacentVideo(view.sequence, videoId, -1, samePart(view));
export function firstInOrder(view: OrderView): Video | undefined {
  const leftoverId = leftoverGroupId(view);
  const seq = view.sequence;
  for (let i = 0; i < seq.length; i++) {
    const v = seq[i];
    if ((leftoverId === undefined || view.groupOf.get(v.id) !== leftoverId) && isReleased(v)) return v;
  }
  return seq[0];
}

export function shelfGroups(videos: Video[], seasons: number[], view?: OrderView): OrderedGroup[] {
  if (view) return view.groups;
  const bySeason = new Map<number, Video[]>();
  for (let i = 0; i < videos.length; i++) {
    const v = videos[i];
    let arr = bySeason.get(v.season);
    if (!arr) {
      arr = [];
      bySeason.set(v.season, arr);
    }
    arr.push(v);
  }
  return seasons.map((s) => ({ id: s, label: seasonLabel(s), videos: bySeason.get(s) ?? [] }));
}
export const shelfGroupOf = (v: Video, view?: OrderView): number | undefined => (view ? view.groupOf.get(v.id) : v.season);
