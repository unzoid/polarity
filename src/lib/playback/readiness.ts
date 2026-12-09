import { useEffect, useState } from "react";
import { api } from "../api";
import { t } from "../i18n";
import { ExclusivePriorityQueue, loadCoordinator, TIER, type ShedTier } from "../net/limiter";
import type { RankedStream, Readiness } from "../types";
import { requestHeaders } from "./headers";

export const READY_CHECKS = 4;
const KEEP_MS = 5 * 60_000;
const HTTP_RE = /^https?:\/\//i;

const known = new Map<string, { readiness: Readiness; at: number }>();
const asking = new Map<string, Promise<Readiness>>();
const wanting = new Map<string, number>();
const queue = new ExclusivePriorityQueue<string>(4);

const want = (url: string, by: number) => {
  const n = (wanting.get(url) ?? 0) + by;
  if (n > 0) wanting.set(url, n);
  else wanting.delete(url);
};
const hold = (urls: readonly string[]) => {
  urls.forEach((u) => want(u, 1));
  return () => urls.forEach((u) => want(u, -1));
};
const hostKey = (url: string) => { try { return new URL(url).host.toLowerCase(); } catch { return url; } };

export function knownReadiness(url: string, now = Date.now()): Readiness | undefined {
  const k = known.get(url);
  if (k && now - k.at < KEEP_MS) return k.readiness;
  known.delete(url);
  return undefined;
}

const metered = () => {
  const c = (navigator as { connection?: { saveData?: boolean; type?: string } }).connection;
  return c?.saveData === true || c?.type === "cellular";
};

export function checkReadiness(s: RankedStream, priority = 0, tier: ShedTier = TIER.bestEffort): Promise<Readiness> {
  const url = s.stream.url;
  if (!url || !HTTP_RE.test(url)) return Promise.resolve({ state: "unchecked" });
  const have = knownReadiness(url);
  if (have) return Promise.resolve(have);
  if (loadCoordinator.shouldShed(tier)) return Promise.resolve({ state: "unchecked" });
  const pending = asking.get(url);
  if (pending) return pending;
  const job = queue
    .run(hostKey(url), async (): Promise<Readiness> => {
      if (!wanting.has(url) || loadCoordinator.shouldShed(tier)) return { state: "unchecked" };
      const started = Date.now();
      const raw = await api.streamReady(url, requestHeaders(s.stream)).catch((): Readiness => ({ state: "unchecked" }));
      const readiness: Readiness = raw && typeof raw === "object" && "state" in raw ? raw : { state: "unchecked" };
      loadCoordinator.recordLatency(Date.now() - started);
      if (readiness.state !== "unchecked") known.set(url, { readiness, at: Date.now() });
      return readiness;
    }, priority)
    .finally(() => asking.delete(url));
  asking.set(url, job);
  return job;
}

export function warmLinks(streams: RankedStream[]): () => void {
  if (metered() || loadCoordinator.shouldShed(TIER.bestEffort)) return () => {};
  const release = hold(streams.map((s) => s.stream.url ?? "").filter((u) => HTTP_RE.test(u)));
  streams.forEach((s, i) => void checkReadiness(s, i));
  return release;
}

export async function firstReady(
  streams: RankedStream[],
  signal?: AbortSignal,
  tier: ShedTier = TIER.bestEffort,
): Promise<{ stream: RankedStream; readiness: Extract<Readiness, { state: "ready" }> } | null> {
  const candidates = streams.filter((s) => !!s.stream.url && HTTP_RE.test(s.stream.url));
  if (!candidates.length || signal?.aborted) return null;
  const release = hold(candidates.map((s) => s.stream.url!));

  return new Promise((resolve) => {
    let settled = false;
    let remaining = candidates.length;
    const finish = (result: { stream: RankedStream; readiness: Extract<Readiness, { state: "ready" }> } | null) => {
      if (settled) return;
      settled = true;
      signal?.removeEventListener("abort", onAbort);
      release();
      resolve(result);
    };
    const onAbort = () => finish(null);
    signal?.addEventListener("abort", onAbort, { once: true });
    candidates.forEach((s, idx) => {
      void checkReadiness(s, idx, tier).then((r) => {
        if (settled) return;
        if (r.state === "ready") finish({ stream: s, readiness: r });
        else if (--remaining <= 0) finish(null);
      });
    });
  });
}

const MAX_FOUND_MAP = 64;

export function useReadiness(streams: RankedStream[], enabled = true): ReadonlyMap<string, Readiness> {
  const urls = streams.map((s) => s.stream.url ?? "").filter(Boolean);
  const wanted = urls.join("\n");
  const [found, setFound] = useState<ReadonlyMap<string, Readiness>>(() => {
    const init = new Map<string, Readiness>();
    for (const u of urls) {
      const k = knownReadiness(u);
      if (k) init.set(u, k);
    }
    return init;
  });
  useEffect(() => {
    if (!enabled || !wanted || metered()) return;
    let open = true;
    const currentSet = new Set(urls);
    setFound((prev) => {
      const next = new Map<string, Readiness>();
      for (const [k, v] of prev) if (currentSet.has(k)) next.set(k, v);
      for (const u of urls) {
        if (!next.has(u)) {
          const cached = knownReadiness(u);
          if (cached) next.set(u, cached);
        }
      }
      if (next.size === prev.size) {
        let same = true;
        for (const [k, v] of next) if (prev.get(k) !== v) { same = false; break; }
        if (same) return prev;
      }
      return next;
    });
    const release = hold(urls.slice());
    streams.forEach((s, idx) => {
      const url = s.stream.url;
      if (!url) return;
      void checkReadiness(s, idx, TIER.degraded).then((r) => {
        if (!open || r.state === "unchecked") return;
        setFound((m) => {
          const next = new Map(m);
          next.set(url, r);
          if (next.size > MAX_FOUND_MAP) {
            const first = next.keys().next().value;
            if (first !== undefined) next.delete(first);
          }
          return next;
        });
      });
    });
    return () => { open = false; release(); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wanted, enabled]);
  return found;
}

export const startsIn = (ms: number) => t("player.sources.startsIn", { seconds: (Math.max(ms, 100) / 1000).toFixed(1) });

export function readinessNote(r: Readiness): { short: string; long: string } | undefined {
  if (r.state === "ready") {
    const seconds = (Math.max(r.ms, 100) / 1000).toFixed(1);
    return {
      short: t("player.sources.readyShort", { startsIn: startsIn(r.ms) }),
      long: t("player.sources.readyLong", { seconds }),
    };
  }
  if (r.state === "notReady") return { short: r.reason, long: r.reason };
  if (r.state === "slow") {
    return {
      short: t("player.sources.slowShort"),
      long: t("player.sources.slowLong", { seconds: Math.round(r.ms / 1000) }),
    };
  }
  return undefined;
}
