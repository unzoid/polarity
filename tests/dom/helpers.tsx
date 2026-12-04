import type { ReactNode } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MpvMedia, type MpvTrack } from "../../src/components/player/mpvMedia";
import { AccountContext, type Account } from "../../src/lib/account";
import type { AnimeCard } from "../../src/lib/anime";
import { RouterProvider } from "../../src/lib/router";
import { render } from "./render";

export const signedOutAccount = { status: "signed-out", profile: null, profiles: [], enabled: false } as unknown as Account;

export function makeQueryClient(seed?: readonly (readonly [readonly unknown[], unknown])[]) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  if (seed) for (const [k, v] of seed) qc.setQueryData(k, v);
  return qc;
}

export async function renderWithQuery(
  node: ReactNode,
  opts: { qc?: QueryClient; seed?: readonly (readonly [readonly unknown[], unknown])[]; account?: Account | "signed-out"; router?: boolean } = {},
) {
  const qc = opts.qc ?? makeQueryClient(opts.seed);
  if (opts.qc && opts.seed) for (const [k, v] of opts.seed) qc.setQueryData(k, v);
  const acc = opts.account === "signed-out" ? signedOutAccount : opts.account;
  const wrap = (n: ReactNode) => {
    let tree = opts.router ? <RouterProvider>{n}</RouterProvider> : n;
    if (acc) tree = <AccountContext.Provider value={acc}>{tree}</AccountContext.Provider>;
    return <QueryClientProvider client={qc}>{tree}</QueryClientProvider>;
  };
  const view = await render(wrap(node));
  return { ...view, qc, rerender: (next: ReactNode) => view.rerender(wrap(next)) };
}

/** Fake MpvMedia recording `set` and `command` calls and answering `get_property` from `props`. */
export function fakeMpv(tracks: MpvTrack[] = [], props: Record<string, unknown> = {}) {
  const set = new Map<string, unknown>();
  const calls: string[] = [];
  const commands: unknown[][] = [];
  const asked: string[] = [];
  const mpv = Object.setPrototypeOf(new EventTarget(), MpvMedia.prototype) as MpvMedia;
  mpv.tracks = tracks;
  mpv.aid = "auto";
  mpv.sid = "auto";
  mpv.set = async (name: string, value: unknown) => {
    calls.push(name);
    set.set(name, value);
  };
  mpv.command = async (...args: unknown[]) => {
    commands.push(args);
    if (args[0] === "get_property") {
      const name = String(args[1]);
      asked.push(name);
      if (!(name in props) || props[name] === null) throw new Error("unknown property");
      return props[name];
    }
    if (args[0] === "set") return set.set(String(args[1]), args[2]);
    return undefined;
  };
  return { mpv, set, calls, commands, asked };
}

/** Minimal AniList `AnimeCard` fixture with sensible defaults. */
export const animeEntry = (id: number, name: string, over: Record<string, unknown> = {}) =>
  ({
    id,
    type: "ANIME",
    format: "TV",
    title: { english: name, romaji: null, native: null },
    coverImage: { extraLarge: `https://art.example/cover/${id}.jpg`, large: null, color: null },
    bannerImage: `https://art.example/banner/${id}.jpg`,
    ...over,
  }) as unknown as AnimeCard;
