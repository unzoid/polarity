import type { Priority } from "../net/limiter";

export class SplitBatch extends Error {}
export class TooComplex extends SplitBatch {}
export const isTooComplex = (message: string) => /complexity/i.test(message);
export const priorityLevel = (p: Priority) => (typeof p === "function" ? p() : p);
export const mediaBatchQuery = (ids: number[], fields: string) =>
  `query { ${ids.map((id) => `m${id}: Media(id: ${id}, type: ANIME) { ${fields.trim()} }`).join(" ")} }`;

export function createBatcher<T>({ max, wait, send }: { max: number; wait: number; send: (ids: number[], priority: Priority | undefined) => Promise<Map<number, T>> }) {
  type Waiter = { resolve: (v: T) => void; reject: (e: unknown) => void };
  type Group = { queue: Map<number, Waiter[]>; priorities: Priority[] };
  let groups = new Map<number | undefined, Group>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const most = (ps: Priority[]): Priority | undefined => (ps.length ? () => Math.min(...ps.map(priorityLevel)) : undefined);

  async function go(ids: number[], waiting: Map<number, Waiter[]>, priority: Priority | undefined): Promise<void> {
    let answers: Map<number, T>;
    try { answers = await send(ids, priority); } catch (e) {
      if (e instanceof SplitBatch && ids.length > 1) {
        const half = ids.length >> 1;
        await go(ids.slice(0, half), waiting, priority);
        await go(ids.slice(half), waiting, priority);
        return;
      }
      for (const id of ids) for (const w of waiting.get(id) ?? []) w.reject(e);
      return;
    }
    for (const id of ids) {
      const a = answers.get(id);
      for (const w of waiting.get(id) ?? []) a === undefined ? w.reject(new Error(`AniList has no anime ${id}`)) : w.resolve(a);
    }
  }

  function flush() {
    timer = undefined;
    const all = groups;
    groups = new Map();
    for (const { queue, priorities } of all.values()) {
      const ids = [...queue.keys()];
      for (let i = 0; i < ids.length; i += max) void go(ids.slice(i, i + max), queue, most(priorities));
    }
  }

  return {
    ask: (id: number, priority?: Priority) =>
      new Promise<T>((resolve, reject) => {
        let group = [...groups.values()].find((g) => g.queue.has(id));
        if (!group) {
          const key = priority === undefined ? undefined : priorityLevel(priority);
          group = groups.get(key) ?? { queue: new Map(), priorities: [] };
          groups.set(key, group);
        }
        const list = group.queue.get(id);
        list ? list.push({ resolve, reject }) : group.queue.set(id, [{ resolve, reject }]);
        if (priority !== undefined) group.priorities.push(priority);
        timer ??= setTimeout(flush, wait);
      }),
  };
}
