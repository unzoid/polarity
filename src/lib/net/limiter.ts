import { createListeners } from "../store";

export interface HostLimits { burst: number; perMinute: number; retries: number; defaultWait: number; maxWait: number }
export interface Clock { now(): number; sleep(ms: number, signal?: AbortSignal): Promise<void> }

export const realClock: Clock = {
  now: () => Date.now(),
  sleep: (ms, signal) =>
    new Promise((resolve, reject) => {
      if (signal?.aborted) return reject(signal.reason);
      const t = setTimeout(() => { signal?.removeEventListener("abort", abort); resolve(); }, ms);
      const abort = () => { clearTimeout(t); reject(signal!.reason); };
      signal?.addEventListener("abort", abort, { once: true });
    }),
};

export const PRIORITY = { page: 0, visible: 1, near: 2, background: 3 } as const;
export type Priority = number | (() => number);
export const BUSY_AFTER = 3000;

interface Waiter { priority: () => number; since: number; seq: number; go: () => void }

export class Limiter {
  private tokens: number;
  private at: number;
  private pausedUntil = 0;
  private perMs: number;
  private hostLimit?: number;
  private waiting: Waiter[] = [];
  private seq = 0;
  private running = false;
  private nap?: AbortController;
  private pauseNap?: AbortController;
  private listeners = createListeners();
  private clock: Clock;
  busy = false;

  constructor(readonly limits: HostLimits, clock: Clock = realClock) {
    this.clock = clock;
    this.tokens = limits.burst;
    this.at = clock.now();
    this.perMs = limits.perMinute / 60_000;
  }

  get reduced() { return this.hostLimit !== undefined && this.hostLimit < 60; }
  wake() { this.nap?.abort(); }
  subscribe(listener: () => void) { return this.listeners.subscribe(listener); }

  take(signal?: AbortSignal, priority: Priority = PRIORITY.visible): Promise<void> {
    if (signal?.aborted) return Promise.reject(signal.reason);
    return new Promise<void>((resolve, reject) => {
      const abort = () => {
        const idx = this.waiting.indexOf(waiter);
        if (idx >= 0) this.waiting.splice(idx, 1);
        reject(signal!.reason);
        this.wake();
      };
      const waiter: Waiter = {
        priority: typeof priority === "function" ? priority : () => priority,
        since: this.clock.now(),
        seq: this.seq++,
        go: () => { signal?.removeEventListener("abort", abort); resolve(); },
      };
      signal?.addEventListener("abort", abort, { once: true });
      this.waiting.push(waiter);
      this.wake();
      void this.run();
    });
  }

  private setBusy(busy: boolean) {
    if (busy === this.busy) return;
    this.busy = busy;
    this.listeners.emit();
  }

  private async run() {
    if (this.running) return;
    this.running = true;
    this.pauseNap?.abort();
    this.pauseNap = undefined;
    try {
      while (this.waiting.length) {
        const now = this.clock.now();
        if (now > this.at) {
          this.tokens = Math.min(this.limits.burst, this.tokens + (now - this.at) * this.perMs);
          this.at = now;
        }
        const ready = this.tokens >= this.limits.burst || !this.reduced;
        let oldest = Infinity;
        let hasUrgent = false;
        for (let i = 0; i < this.waiting.length; i++) {
          const w = this.waiting[i];
          if (w.priority() < PRIORITY.background) {
            hasUrgent = true;
            if (w.since < oldest) oldest = w.since;
          }
        }
        const paused = now < this.pausedUntil;
        this.setBusy(paused || now - oldest >= BUSY_AFTER);

        let wait: number;
        if (paused) {
          wait = this.pausedUntil - now;
        } else {
          const nextIdx = this.nextIndex(ready);
          if (nextIdx >= 0 && this.tokens >= 1) {
            this.tokens -= 1;
            const [next] = this.waiting.splice(nextIdx, 1);
            next.go();
            continue;
          }
          // No token yet, or only background work left while the host is degraded: until the bucket is full.
          wait = Math.ceil(((nextIdx >= 0 ? 1 : this.limits.burst) - this.tokens) / this.perMs);
        }
        if (!this.busy && hasUrgent) wait = Math.min(wait, oldest + BUSY_AFTER - now);
        this.nap = new AbortController();
        await this.clock.sleep(Math.max(1, wait), this.nap.signal).catch(() => {});
      }
    } finally {
      this.running = false;
      this.nap = undefined;
      this.setBusy(false);
    }
  }

  /** Index of the waiter whose turn it is: most urgent first, then first come (-1 if none eligible). */
  private nextIndex(backgroundToo: boolean): number {
    let bestIdx = -1;
    let bestP = Infinity;
    let bestSeq = Infinity;
    for (let i = 0; i < this.waiting.length; i++) {
      const w = this.waiting[i];
      const p = w.priority();
      if (p >= PRIORITY.background && !backgroundToo) continue;
      if (p < bestP || (p === bestP && w.seq < bestSeq)) {
        bestIdx = i;
        bestP = p;
        bestSeq = w.seq;
      }
    }
    return bestIdx;
  }

  pause(ms: number) {
    if (!Number.isFinite(ms) || ms <= 0) return;
    this.pausedUntil = Math.max(this.pausedUntil, this.clock.now() + ms);
    this.tokens = 0;
    this.at = this.pausedUntil;
    this.setBusy(true);
    this.pauseNap?.abort();
    const ac = new AbortController();
    this.pauseNap = ac;
    void Promise.resolve().then(async () => {
      if (ac.signal.aborted || this.running || this.waiting.length > 0) return;
      const remain = this.pausedUntil - this.clock.now();
      if (remain > 0) await this.clock.sleep(remain, ac.signal).catch(() => {});
      if (ac.signal.aborted || this.running || this.waiting.length > 0) return;
      if (this.clock.now() >= this.pausedUntil) this.setBusy(false);
    }).finally(() => {
      if (this.pauseNap === ac) this.pauseNap = undefined;
    });
  }

  setLimit(perMinute: number) {
    if (!Number.isFinite(perMinute) || perMinute <= 0) return;
    this.hostLimit = perMinute;
    this.perMs = Math.max(1, perMinute - this.limits.burst) / 60_000;
  }
}

interface LimiterInternals {
  clock: Clock;
  tokens: number;
  at: number;
  pausedUntil: number;
  hostLimit?: number;
  perMs: number;
  pauseNap?: AbortController;
  setBusy: (busy: boolean) => void;
}

/** Test-only standalone hook (tree-shaken out of production bundles) to swap a Limiter's clock and reset bucket state. */
export function setLimiterClockForTests(limiter: Limiter, clock: Clock): () => void {
  const state = limiter as unknown as LimiterInternals;
  const prev = state.clock;
  const reset = (nextClock: Clock) => {
    state.pauseNap?.abort();
    state.pauseNap = undefined;
    state.clock = nextClock;
    state.tokens = limiter.limits.burst;
    state.at = nextClock.now();
    state.pausedUntil = 0;
    state.hostLimit = undefined;
    state.perMs = limiter.limits.perMinute / 60_000;
    state.setBusy(false);
    limiter.wake();
  };
  reset(clock);
  return () => reset(prev);
}

export function retryAfter(header: string | null, now: number): number | null {
  const s = header?.trim();
  if (!s) return null;
  if (/^\d+(\.\d+)?$/.test(s)) return Number(s) * 1000;
  const date = Date.parse(s);
  return Number.isNaN(date) ? null : Math.max(0, date - now);
}

export async function limitedFetch(
  limiter: Limiter,
  url: string,
  init: RequestInit = {},
  { fetch: doFetch = fetch, clock = realClock, priority }: { fetch?: typeof fetch; clock?: Clock; priority?: Priority } = {},
): Promise<Response> {
  const signal = init.signal ?? undefined;
  for (let attempt = 0; ; attempt++) {
    await limiter.take(signal, priority);
    const res = await doFetch(url, init);
    const limit = res.headers.get("X-RateLimit-Limit");
    if (limit) limiter.setLimit(Number(limit));
    if (res.status !== 429 || attempt >= limiter.limits.retries) return res;
    limiter.pause(Math.min(retryAfter(res.headers.get("Retry-After"), clock.now()) ?? limiter.limits.defaultWait, limiter.limits.maxWait));
  }
}

export const anilistLimiter = new Limiter({ burst: 10, perMinute: 20, retries: 1, defaultWait: 60_000, maxWait: 60_000 });
export const aniZipLimiter = new Limiter({ burst: 20, perMinute: 120, retries: 1, defaultWait: 5_000, maxWait: 30_000 });

export function concurrency(limit: number) {
  let running = 0;
  let head = 0;
  const waiting: (() => void)[] = [];
  return async <T>(task: () => Promise<T>): Promise<T> => {
    if (running >= limit) await new Promise<void>((go) => waiting.push(go));
    running++;
    try {
      return await task();
    } finally {
      running--;
      if (head < waiting.length) {
        const next = waiting[head++];
        if (head > 32 && head * 2 >= waiting.length) {
          waiting.splice(0, head);
          head = 0;
        }
        next();
      } else if (head > 0) {
        waiting.length = 0;
        head = 0;
      }
    }
  };
}

export const TIER = { critical: 0, degraded: 1, bestEffort: 2, bulk: 3 } as const;
export type ShedTier = (typeof TIER)[keyof typeof TIER];

export class LoadCoordinator {
  private criticalActive = 0;
  private latencies: number[] = [];
  private listeners = createListeners();

  enterCritical(): () => void {
    this.criticalActive++;
    this.listeners.emit();
    let released = false;
    return () => {
      if (released) return;
      released = true;
      this.criticalActive = Math.max(0, this.criticalActive - 1);
      this.listeners.emit();
    };
  }

  get critical() { return this.criticalActive > 0; }
  get degraded() { return this.slowRatio() > 0.4; }
  subscribe(listener: () => void) { return this.listeners.subscribe(listener); }
  reset() { this.criticalActive = 0; this.latencies = []; this.listeners.emit(); }

  recordLatency(ms: number) {
    if (!Number.isFinite(ms) || ms < 0) return;
    this.latencies.push(ms);
    if (this.latencies.length > 20) this.latencies.shift();
  }

  slowRatio(): number {
    if (this.latencies.length < 5) return 0;
    return this.latencies.filter((ms) => ms > 2000).length / this.latencies.length;
  }

  shouldShed(tier: ShedTier): boolean {
    if (tier <= TIER.critical) return false;
    return tier >= TIER.bestEffort ? this.critical || this.degraded : this.critical && this.slowRatio() > 0.75;
  }
}

export const loadCoordinator = new LoadCoordinator();

interface ExclusiveEntry<K> { key: K; priority: number; seq: number; start: () => void }

export class ExclusivePriorityQueue<K = string> {
  private running = 0;
  private activeKeys = new Set<K>();
  private queue: ExclusiveEntry<K>[] = [];
  private seq = 0;

  constructor(private readonly limit: number) {}
  get activeCount() { return this.running; }
  get pendingCount() { return this.queue.length; }

  run<T>(key: K, task: () => Promise<T>, priority = 0, signal?: AbortSignal): Promise<T> {
    if (signal?.aborted) return Promise.reject(signal.reason);
    return new Promise<T>((resolve, reject) => {
      const execute = () => {
        signal?.removeEventListener("abort", onAbort);
        this.running++;
        this.activeKeys.add(key);
        Promise.resolve().then(task).then(resolve, reject).finally(() => {
          this.running--;
          this.activeKeys.delete(key);
          this.pump();
        });
      };
      const entry: ExclusiveEntry<K> = { key, priority, seq: this.seq++, start: execute };
      const onAbort = () => {
        const idx = this.queue.indexOf(entry);
        if (idx >= 0) this.queue.splice(idx, 1);
        reject(signal!.reason);
      };
      if (this.running < this.limit && !this.activeKeys.has(key)) return execute();
      signal?.addEventListener("abort", onAbort, { once: true });
      // Insert into priority+seq order (common case appends at tail in O(1)).
      let pos = this.queue.length;
      while (pos > 0) {
        const prev = this.queue[pos - 1];
        if (prev.priority < entry.priority || (prev.priority === entry.priority && prev.seq <= entry.seq)) break;
        pos--;
      }
      if (pos === this.queue.length) this.queue.push(entry);
      else this.queue.splice(pos, 0, entry);
    });
  }

  private pump() {
    while (this.running < this.limit) {
      const idx = this.queue.findIndex((e) => !this.activeKeys.has(e.key));
      if (idx < 0) return;
      this.queue.splice(idx, 1)[0].start();
    }
  }
}
