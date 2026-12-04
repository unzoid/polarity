import { useQuery } from "@tanstack/react-query";
import { useMemo, useSyncExternalStore } from "react";
import { api } from "../api";
import { isRecord } from "../parse";
import { createStoredState } from "../store";
import type { Meta } from "../types";
import { orderView, type EpisodeOrderInfo, type OrderView } from "./episodeOrder";

export const KEEP = 300;
type Chosen = Record<string, { order: string; at: number }>;

export const readChosen = (v: unknown): Chosen =>
  isRecord(v)
    ? Object.fromEntries(
        Object.entries(v).flatMap(([id, e]) =>
          isRecord(e) && typeof e.order === "string" && typeof e.at === "number" ? [[id, { order: e.order, at: e.at }]] : [],
        ),
      )
    : {};

export function withChoice(chosen: Chosen, metaId: string, order: string | null, at: number, keep = KEEP): Chosen {
  const { [metaId]: _, ...next } = chosen;
  if (order) next[metaId] = { order, at };
  const ids = Object.keys(next);
  return ids.length <= keep ? next : Object.fromEntries(ids.sort((a, b) => next[b].at - next[a].at).slice(0, keep).map((id) => [id, next[id]]));
}

const store = createStoredState<Chosen>("polar.episodeOrders", { parse: readChosen, fallback: () => ({}) });

export const chosenOrder = (metaId: string): string | null => store.get()[metaId]?.order ?? null;
export const chooseOrder = (metaId: string, order: string | null) => void store.set((prev) => withChoice(prev, metaId, order, Date.now()));
export const useChosenOrder = (metaId: string) => useSyncExternalStore(store.subscribe, () => chosenOrder(metaId));

export interface EpisodeOrders { orders: EpisodeOrderInfo[]; chosen: string | null; choose: (order: string | null) => void; view?: OrderView; }

export function useEpisodeOrders(meta?: Meta): EpisodeOrders {
  const metaId = meta?.id ?? "";
  const picked = useChosenOrder(metaId);
  const enabled = !!meta && meta.type === "series" && meta.id.startsWith("tt") && meta.videos.length > 0;
  const staleTime = 6 * 60 * 60_000;
  const { data: orders } = useQuery({ queryKey: ["episode-orders", metaId], queryFn: () => api.episodeOrders(metaId), enabled, staleTime });
  const chosen = picked && orders?.some((o) => o.id === picked) ? picked : null;
  const { data: order } = useQuery({ queryKey: ["episode-order", metaId, chosen], queryFn: () => api.episodeOrder(metaId, chosen!), enabled: enabled && !!chosen, staleTime });
  const videos = meta?.videos;
  const view = useMemo(() => (chosen && order?.id === chosen && videos ? orderView(order, videos) : undefined), [chosen, order, videos]);
  return { orders: enabled ? (orders ?? []) : [], chosen, choose: (o) => chooseOrder(metaId, o), view };
}
