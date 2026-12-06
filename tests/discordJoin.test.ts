import { expect, test } from "bun:test";
import {
  ASK_MS, askToJoin, createJoinDesk, isJoinToken, JOIN_TOKEN_MS, joinTopic,
  parseJoinMessage, PENDING_MAX, REFUSALS, SEEN_MS, type DeskRoom, type JoinDeps, type JoinMode,
} from "../src/lib/party/discordJoin";

function world() {
  const topics = new Map<string, Set<(m: Record<string, unknown>) => void>>();
  const sent: { topic: string; m: Record<string, unknown> }[] = [];
  const opened: string[] = [];
  let now = 0, ids = 0;
  let timers: { at: number; fn: () => void }[] = [];
  let pending = 0;
  let waiters: (() => void)[] = [];
  const finish = () => {
    if (--pending === 0 && waiters.length) {
      const list = waiters;
      waiters = [];
      for (const w of list) w();
    }
  };
  const track = <T>(p: Promise<T>): Promise<T> => {
    pending++;
    const done = () => queueMicrotask(finish);
    p.then(done, done);
    return p;
  };
  const schedule = (fn: () => void) => {
    pending++;
    queueMicrotask(() => {
      try { fn(); } finally { queueMicrotask(finish); }
    });
  };
  const subtle = new Proxy(crypto.subtle, {
    get(target, prop, receiver) {
      const value = Reflect.get(target, prop, receiver);
      return typeof value === "function" ? (...args: unknown[]) => track(value.apply(target, args)) : value;
    },
  });
  const deps: JoinDeps = {
    connect(topic, onMessage, onReady) {
      opened.push(topic);
      const set = topics.get(topic) ?? new Set();
      topics.set(topic, set);
      set.add(onMessage);
      schedule(onReady);
      return {
        send: (m) => {
          sent.push({ topic, m });
          const copy = JSON.parse(JSON.stringify(m));
          schedule(() => [...(topics.get(topic) ?? [])].forEach((h) => h(copy)));
        },
        close: () => void set.delete(onMessage),
      };
    },
    randomBytes: (n) => crypto.getRandomValues(new Uint8Array(n)),
    newId: () => `joiner-${String(++ids).padStart(4, "0")}`,
    after: (fn, ms) => { const t = { at: now + ms, fn }; timers.push(t); return () => void (timers = timers.filter((x) => x !== t)); },
    subtle,
  };
  const settle = async () => {
    for (;;) {
      while (pending > 0) await new Promise<void>((r) => waiters.push(r));
      for (let i = 0; i < 6 && pending === 0; i++) await Promise.resolve();
      if (pending === 0) return;
    }
  };
  const advance = async (ms: number) => {
    const end = now + ms;
    for (;;) {
      const next = timers.filter((t) => t.at <= end).sort((a, b) => a.at - b.at)[0];
      if (!next) break;
      timers = timers.filter((t) => t !== next);
      now = next.at;
      next.fn();
      await settle();
    }
    now = end;
  };
  return { deps, sent, opened, settle, advance, listeners: (topic: string) => topics.get(topic)?.size ?? 0 };
}

function join(...args: Parameters<typeof askToJoin>) {
  const ask = askToJoin(...args);
  return { done: ask.done.then((code) => ({ code }), (e: Error) => ({ error: e.message })), cancel: ask.cancel };
}

async function openDesk(mode: JoinMode = "ask") {
  const w = world();
  const room: DeskRoom = { code: "K7Q2ZP", locked: false };
  let m = mode;
  const desk = createJoinDesk(w.deps, () => room, () => m);
  await w.settle();
  return { w, desk, room, token: desk.token()!, setMode: (next: JoinMode) => (m = next) };
}

test("a token is 16 random bytes and a key's fingerprint, and its channel is named after a hash, not the token", async () => {
  const w = world();
  const desk = createJoinDesk(w.deps, () => ({ code: "K7Q2ZP", locked: false }), () => "ask");
  expect(desk.token()).toBeNull();
  await w.settle();
  const token = desk.token()!;
  expect(isJoinToken(token)).toBe(true);
  expect(w.opened).toEqual([`join-${await joinTopic(crypto.subtle, token)}`]);
  expect(w.opened[0]).not.toContain(token);
  expect(w.opened[0]).toMatch(/^join-[0-9a-f]{32}$/);
});

test("Anyone who sees it: the joiner gets the code, sealed so others on the channel can't read it", async () => {
  const { w, desk, token } = await openDesk("anyone");
  const progress: string[] = [];
  const ask = join(w.deps, token, "Moa", (p) => progress.push(p));
  await w.settle();
  expect(await ask.done).toEqual({ code: "K7Q2ZP" });
  expect(progress).toEqual(["asking", "waiting"]);
  expect(JSON.stringify(w.sent)).not.toContain("K7Q2ZP");
  expect(desk.requests()).toEqual([]);
});

test("Ask me: the member sees the request and only an allowed one gets in", async () => {
  const { w, desk, token } = await openDesk("ask");
  const first = join(w.deps, token, "Moa\u202e\u0000 ");
  const second = join(w.deps, token, "x".repeat(200));
  await w.settle();
  const requests = desk.requests();
  expect(requests.map((r) => r.name)).toEqual(["Moa", "x".repeat(40)]);
  desk.answer(requests[0].id, true);
  desk.answer(requests[1].id, false);
  await w.settle();
  expect(await first.done).toEqual({ code: "K7Q2ZP" });
  expect(await second.done).toEqual({ error: REFUSALS.declined });
  expect(desk.requests()).toEqual([]);
});

test("an unanswered request is declined after a while, on both sides", async () => {
  const { w, desk, token } = await openDesk("ask");
  const ask = join(w.deps, token, "Moa");
  await w.settle();
  expect(desk.requests()).toHaveLength(1);
  await w.advance(ASK_MS);
  expect(desk.requests()).toEqual([]);
  expect(await ask.done).toEqual({ error: REFUSALS.declined });
});

test("a locked room turns joiners away, also one allowed after it locked", async () => {
  const { w, desk, room, token } = await openDesk("ask");
  const waiting = join(w.deps, token, "Moa");
  await w.settle();
  room.locked = true;
  const late = join(w.deps, token, "Sam");
  desk.answer(desk.requests()[0].id, true);
  await w.settle();
  expect(await waiting.done).toEqual({ error: REFUSALS.locked });
  expect(await late.done).toEqual({ error: REFUSALS.locked });
});

test("Nobody, or out of the party: no code for anyone", async () => {
  const { w, room, token, setMode } = await openDesk("anyone");
  setMode("nobody");
  const a = join(w.deps, token, "Moa");
  await w.settle();
  expect(await a.done).toEqual({ error: REFUSALS.closed });
  setMode("anyone");
  room.code = null;
  const b = join(w.deps, token, "Sam");
  await w.settle();
  expect(await b.done).toEqual({ error: REFUSALS.closed });
});

test("too many waiting requests: the rest are told the host is busy", async () => {
  const { w, desk, token } = await openDesk("ask");
  const asks = Array.from({ length: PENDING_MAX + 1 }, (_, i) => join(w.deps, token, `Guest ${i}`));
  await w.settle();
  expect(desk.requests()).toHaveLength(PENDING_MAX);
  expect(await asks[PENDING_MAX].done).toEqual({ error: REFUSALS.busy });
});

test("tokens change: the previous one still works for a while, older ones don't", async () => {
  const { w, desk, token: first } = await openDesk("anyone");
  await w.advance(JOIN_TOKEN_MS);
  const second = desk.token()!;
  expect(second).not.toBe(first);
  expect(await join(w.deps, first, "Moa").done).toEqual({ code: "K7Q2ZP" });
  await w.advance(JOIN_TOKEN_MS);
  const old = join(w.deps, first, "Sam");
  await w.settle();
  await w.advance(SEEN_MS);
  expect(await old.done).toEqual({ error: REFUSALS.expired });
  expect(await join(w.deps, second, "Kai").done).toEqual({ code: "K7Q2ZP" });
});

test("a token nobody answers for, or one that isn't a token, says the link has expired", async () => {
  const w = world();
  const nobody = join(w.deps, "A".repeat(43), "Moa");
  await w.settle();
  await w.advance(SEEN_MS);
  expect(await nobody.done).toEqual({ error: REFUSALS.expired });
  expect(await join(w.deps, "K7Q2ZP", "Moa").done).toEqual({ error: REFUSALS.expired });
});

test("stopping the desk closes its channels and turns waiting joiners away", async () => {
  const { w, desk, token } = await openDesk("ask");
  const topic = w.opened[0];
  const ask = join(w.deps, token, "Moa");
  await w.settle();
  desk.stop();
  await w.settle();
  expect(await ask.done).toEqual({ error: REFUSALS.closed });
  expect(w.listeners(topic)).toBe(0);
  expect(desk.token()).toBeNull();
});

test("a joiner who cancels stops listening", async () => {
  const { w, token } = await openDesk("ask");
  const ask = join(w.deps, token, "Moa");
  await w.settle();
  ask.cancel();
  expect(await ask.done).toEqual({ error: "cancelled" });
  expect(w.listeners(w.opened[0])).toBe(1);
});

test("someone else with the token can't answer in the member's place; malformed messages are dropped", async () => {
  const { w, desk, token } = await openDesk("ask");
  const ask = join(w.deps, token, "Moa");
  await w.settle();
  const [{ id }] = desk.requests();
  const forger = await crypto.subtle.generateKey({ name: "ECDH", namedCurve: "P-256" }, true, ["deriveKey"]);
  const jwk = await crypto.subtle.exportKey("jwk", forger.publicKey);
  const ch = w.deps.connect(w.opened[0], () => {}, () => {});
  ch.send({ t: "ok", to: id, key: { x: jwk.x, y: jwk.y }, iv: "AAAAAAAAAAAAAAAA", box: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" });
  ch.send({ t: "no", to: "joiner-9999", why: "declined" });
  await w.settle();
  desk.answer(id, true);
  await w.settle();
  expect(await ask.done).toEqual({ code: "K7Q2ZP" });
  for (const bad of [{ t: "ask", id: "x", name: "a", key: {} }, { t: "no", to: "a", why: "because" }, { t: "ok", to: "a" }, { t: "hello" }, null]) {
    expect(parseJoinMessage(bad as Record<string, unknown>)).toBeNull();
  }
});

test("someone else with the token can't turn a joiner away or keep them waiting: refusals and 'seen' are sealed too", async () => {
  const { w, desk, token } = await openDesk("ask");
  const fakes: Record<string, unknown>[] = [];
  const forged = (id: string) => {
    const ch = w.deps.connect(w.opened[0], () => {}, () => {});
    fakes.push({ t: "no", to: id, why: "declined" }, { t: "seen", to: id });
    fakes.slice(-2).forEach((m) => ch.send(m));
  };
  const ask = join(w.deps, token, "Moa");
  await w.settle();
  const [{ id }] = desk.requests();
  forged(id);
  await w.settle();
  desk.answer(id, true);
  await w.settle();
  expect(await ask.done).toEqual({ code: "K7Q2ZP" });
  desk.stop();
  const late = join(w.deps, token, "Sam");
  await w.settle();
  forged("joiner-0002");
  await w.settle();
  await w.advance(SEEN_MS);
  expect(await late.done).toEqual({ error: REFUSALS.expired });
  const answers = w.sent.filter((s) => s.m.t !== "ask" && !fakes.includes(s.m));
  expect(answers.map((s) => s.m.t)).toEqual(["seen", "ok"]);
  for (const { m } of answers) expect(m).toMatchObject({ key: expect.any(Object), iv: expect.any(String), box: expect.any(String) });
});
