import { useMemo, useSyncExternalStore } from "react";
import type { ContentType } from "../types";
import { SIMKL_CLIENT_ID, simklAppVersion, simklUrl } from "./api";
import { simklKindOf, simklRefOf, type SimklKind, type SimklStatus } from "./items";
import { useSimklLink } from "./linking";
import { onSimklItems, onSimklRatings, simklItems, simklRatings, type SimklItem } from "./pull";
import { rateSimkl, setSimklStatus } from "./simklSync";

const PATH = { movies: "movies", shows: "tv", anime: "anime" } as const;

export function simklPageUrl(item: { id: string; type: ContentType }, listed: SimklItem | undefined, appVersion: string, clientId = SIMKL_CLIENT_ID) {
  const ref = simklRefOf(item.id, item.type);
  if (!ref || ref.kind === "episode") return undefined;
  if (listed?.simkl && Number.isSafeInteger(listed.simkl) && listed.simkl > 0) return `https://simkl.com/${PATH[listed.kind]}/${listed.simkl}`;
  const query: Record<string, string> = "kitsu" in ref.ids ? { kitsu: String(ref.ids.kitsu), type: "anime" } : { imdb: ref.ids.imdb, type: ref.kind === "movie" ? "movie" : "show" };
  return simklUrl("/redirect", clientId, appVersion, { to: "simkl", ...query });
}

export interface SimklTitle {
  kind: SimklKind; status: SimklStatus | null; rating: number | null;
  setStatus: (status: SimklStatus | null) => void; rate: (rating: number | null) => void; pageUrl: () => Promise<string | undefined>;
}

export function useSimklTitle(item: { id: string; type: ContentType }): SimklTitle | undefined {
  const { space, state } = useSimklLink();
  const ref = simklRefOf(item.id, item.type);
  const active = state === "linked" && !!ref && ref.kind !== "episode";
  const listed = useSyncExternalStore(onSimklItems, () => (active ? simklItems(space)[item.id] : undefined));
  const rating = useSyncExternalStore(onSimklRatings, () => (active ? (simklRatings(space)?.[item.id] ?? null) : null));
  const kind = ref && ref.kind !== "episode" ? simklKindOf(ref) : undefined;
  const itemId = item.id;
  const itemType = item.type;

  return useMemo(() => {
    if (!active || !kind) return undefined;
    const target = { id: itemId, type: itemType };
    return {
      kind,
      status: listed?.status ?? null,
      rating,
      setStatus: (status) => void setSimklStatus(target, status),
      rate: (r) => void rateSimkl(target, r),
      pageUrl: async () => simklPageUrl(target, listed, await simklAppVersion()),
    };
  }, [active, kind, itemId, itemType, listed, rating]);
}
