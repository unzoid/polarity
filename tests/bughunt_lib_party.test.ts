import "./storageStub";
import { describe, expect, test } from "bun:test";
import type { AccountBackend, PartyHandlers, PartyPresence } from "../src/lib/account/backend";
import { startAccountBackend } from "../src/lib/account";
import {
  askToJoin, createJoinDesk, JOIN_TOKEN_MS,
  type DeskRoom, type JoinDeps, type JoinMode,
} from "../src/lib/party/discordJoin";
import { createPartyRoom } from "../src/lib/party/room";
import { getParty, joinParty, leaveParty } from "../src/lib/party/party";
import { watchLink } from "../src/lib/party/together";
import { Hub, Sim } from "./partySim";

const FILM = { type: "movie" as const, metaId: "tt0000099", videoId: "tt0000099" };
const ALICE = { name: "Alice", avatar: "fox" };
const BOB = { name: "Bob", avatar: "owl" };
const CHARLIE = { name: "Charlie", avatar: "cat" };

function setupHub() {
  const sim = new Sim();
  const hub = new Hub(sim);
  let seq = 0;
  const makeRoom = () => {
    const id = `peer-${++seq}`;
    const room = createPartyRoom({
      party: () => hub.party,
      clock: sim,
      newId: () => id,
      randomBytes: (n) => new Uint8Array(n).fill(seq),
    });
    return { id, room };
  };
  return { sim, hub, makeRoom };
}

describe("LIB-1: Watch Party rules sender authorization", () => {
  test("forged rules broadcast from a non-host naming itself as host cannot hijack hostship or kick the host", () => {
    const { sim, hub, makeRoom } = setupHub();
    const host = makeRoom();
    const attacker = makeRoom();

    const code = host.room.startParty(FILM, 10, false, ALICE);
    sim.run(200);
    const joinP = attacker.room.joinParty(code, BOB);
    sim.run(250);
    expect(host.room.getParty()?.hostId).toBe(host.id);
    expect(attacker.room.getParty()?.hostId).toBe(host.id);
    expect(attacker.room.getParty()?.knocking).toBe(false);

    // Connect a raw peer and broadcast a forged rules payload claiming from = attacker.id, host = attacker.id, out = [host.id].
    const fakeConn = hub.party.connect(
      code,
      { id: "raw-injector", name: "Raw", avatar: "rat", joinedAt: sim.now(), waiting: false },
      { onMessage: () => {}, onPresence: () => {}, onStatus: () => {} },
    );
    sim.run(100);

    const curV = host.room.getParty()!.rules.v;
    fakeConn.send({
      t: "rules",
      from: attacker.id,
      rules: {
        v: curV + 1,
        host: attacker.id,
        locked: true,
        control: "host",
        wait: true,
        stall: false,
        approve: false,
        out: [host.id],
      },
    });
    sim.run(300);

    expect(host.room.getParty()).not.toBeNull();
    expect(host.room.getParty()?.hostId).toBe(host.id);
    expect(host.room.getParty()?.rules.v).toBe(curV);
    expect(host.room.getParty()?.rules.locked).toBe(false);
    expect(attacker.room.getParty()?.hostId).toBe(host.id);
    expect(attacker.room.getParty()?.rules.v).toBe(curV);

    fakeConn.close();
    host.room.leaveParty();
    attacker.room.leaveParty();
    void joinP;
  });
});

describe("LIB-2: Watch Party knocking guest cannot auto-admit on state before rules", () => {
  test("state arriving before rules keeps guest knocking, ignores non-host admit, and honors refuse", async () => {
    const sim = new Sim();
    let guestHandlers!: PartyHandlers;
    const room = createPartyRoom({
      party: () => ({
        connect: (_code: string, _me: PartyPresence, handlers: PartyHandlers) => {
          guestHandlers = handlers;
          sim.after(() => handlers.onStatus("joined"), 10);
          return { send: () => {}, track: () => {}, reconnect: () => {}, close: () => {} };
        },
      }),
      clock: sim,
      chime: () => {},
      formatTime: (s) => String(s),
      newId: () => "guest-1",
      randomBytes: (n) => new Uint8Array(n).fill(1),
    });

    const joinPromise = room.joinParty("K7Q2ZP", BOB);
    sim.run(20);
    expect(room.getParty()?.knocking).toBe(true);
    expect(room.getParty()?.rules.v).toBe(0);

    guestHandlers.onPresence([
      { id: "host-1", name: "Alice", avatar: "fox", joinedAt: 100, waiting: false },
      { id: "guest-1", name: "Bob", avatar: "owl", joinedAt: 200, waiting: false, knock: true },
    ]);
    guestHandlers.onMessage({
      t: "state",
      from: "host-1",
      tl: { v: 1, by: "host-1", media: FILM, paused: false, held: false, position: 42, lag: 0 },
    });
    sim.run(50);

    expect(room.getParty()?.knocking).toBe(true);

    // Non-host forged admit must be rejected once hostId is known.
    guestHandlers.onPresence([
      { id: "host-1", name: "Alice", avatar: "fox", joinedAt: 100, waiting: false },
      { id: "other-1", name: "Mallory", avatar: "rat", joinedAt: 150, waiting: false },
      { id: "guest-1", name: "Bob", avatar: "owl", joinedAt: 200, waiting: false, knock: true },
    ]);
    guestHandlers.onMessage({ t: "admit", from: "other-1", to: "guest-1" });
    sim.run(50);
    expect(room.getParty()?.knocking).toBe(true);

    guestHandlers.onMessage({ t: "refuse", from: "host-1", to: "guest-1", why: "locked" });
    sim.run(50);
    await expect(joinPromise).rejects.toThrow();
    expect(room.getParty()).toBeNull();
  });
});

describe("LIB-23: Unlocking an approval-gated room must not auto-admit previously lock-refused knockers", () => {
  test("previously lock-refused knocker appears in knockers awaiting approval after unlock", () => {
    const sim = new Sim();
    let hostH!: PartyHandlers;
    const sentByHost: Record<string, unknown>[] = [];
    const hostRoom = createPartyRoom({
      party: () => ({
        connect: (_code: string, _me: PartyPresence, handlers: PartyHandlers) => {
          hostH = handlers;
          sim.after(() => handlers.onStatus("joined"), 10);
          return {
            send: (m: Record<string, unknown>) => void sentByHost.push(m),
            track: () => {},
            reconnect: () => {},
            close: () => {},
          };
        },
      }),
      clock: sim,
      newId: () => "host-1",
      randomBytes: (n) => new Uint8Array(n).fill(2),
    });

    hostRoom.startParty(FILM, 0, false, ALICE);
    sim.run(50);
    hostH.onPresence([{ id: "host-1", name: "Alice", avatar: "fox", joinedAt: 100, waiting: false }]);
    hostRoom.setRules({ locked: true, approve: true });
    sim.run(50);

    // Knocker arrives while locked -> host sends refuse: "locked".
    hostH.onPresence([
      { id: "host-1", name: "Alice", avatar: "fox", joinedAt: 100, waiting: false },
      { id: "knocker-1", name: "Charlie", avatar: "cat", joinedAt: 200, waiting: false, knock: true },
    ]);
    sim.run(50);
    expect(sentByHost.some((m) => m.t === "refuse" && m.to === "knocker-1" && m.why === "locked")).toBe(true);

    // Host unlocks room while keeping approve: true.
    sentByHost.length = 0;
    hostRoom.setRules({ locked: false });
    sim.run(3000);

    expect(sentByHost.some((m) => m.t === "admit" && m.to === "knocker-1")).toBe(false);
    expect(hostRoom.getParty()?.knockers.map((k) => k.id)).toContain("knocker-1");
    hostRoom.leaveParty();
  });
});

describe("LIB-24: Discord join desk rotation retains pending channels and reconnects on close", () => {
  function joinWorld() {
    const topics = new Map<string, Set<(m: Record<string, unknown>) => void>>();
    const closers = new Map<string, (() => void)[]>();
    const openTopics: string[] = [];
    let now = 0, ids = 0, pending = 0;
    let timers: { at: number; fn: () => void }[] = [];
    let waiters: (() => void)[] = [];
    const finish = () => {
      if (--pending === 0 && waiters.length) {
        const list = waiters;
        waiters = [];
        list.forEach((w) => w());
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
      connect(topic, onMessage, onReady, onClose) {
        openTopics.push(topic);
        const set = topics.get(topic) ?? new Set();
        topics.set(topic, set);
        set.add(onMessage);
        if (onClose) {
          const list = closers.get(topic) ?? [];
          list.push(onClose);
          closers.set(topic, list);
        }
        schedule(onReady);
        return {
          send: (m) => {
            const copy = JSON.parse(JSON.stringify(m));
            schedule(() => [...(topics.get(topic) ?? [])].forEach((h) => h(copy)));
          },
          close: () => void set.delete(onMessage),
        };
      },
      randomBytes: (n) => crypto.getRandomValues(new Uint8Array(n)),
      newId: () => `joiner-${String(++ids).padStart(4, "0")}`,
      after: (fn, ms) => {
        const t = { at: now + ms, fn };
        timers.push(t);
        return () => void (timers = timers.filter((x) => x !== t));
      },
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
        timers = timers.filter((x) => x !== next);
        now = next.at;
        next.fn();
        await settle();
      }
      now = end;
    };
    return { deps, openTopics, closers, settle, advance };
  }

  test("rotating tokens while a join request is pending keeps the old channel alive until answered", async () => {
    const w = joinWorld();
    const room: DeskRoom = { code: "K7Q2ZP", locked: false };
    const mode: JoinMode = "ask";
    const desk = createJoinDesk(w.deps, () => room, () => mode);
    await w.settle();
    const firstToken = desk.token()!;

    // First rotation at 10m keeps channel 0 as previous; advance to 19m50s (10s before second rotation retires channel 0).
    await w.advance(JOIN_TOKEN_MS);
    await w.advance(JOIN_TOKEN_MS - 10_000);
    const ask = askToJoin(w.deps, firstToken, "Charlie");
    await w.settle();
    expect(desk.requests()).toHaveLength(1);
    const reqId = desk.requests()[0]!.id;

    // Advance 15s -> triggers second rotation while reqId is still well within ASK_MS (2m).
    await w.advance(15_000);
    expect(desk.requests().map((r) => r.id)).toContain(reqId);

    // Host accepts after rotation -> joiner still receives the room code.
    desk.answer(reqId, true);
    await w.settle();
    expect(await ask.done).toBe("K7Q2ZP");
    desk.stop();
  });

  test("a closed request channel settles immediately while waiting for the host", async () => {
    const w = joinWorld();
    const desk = createJoinDesk(w.deps, () => ({ code: "K7Q2ZP", locked: false }), () => "ask");
    await w.settle();
    const ask = askToJoin(w.deps, desk.token()!, "Guest");
    await w.settle();
    const result = ask.done.catch((err) => err);
    w.closers.get(w.openTopics[0])!.at(-1)!();
    await w.settle();
    expect(await result).toBeInstanceOf(Error);
    desk.stop();
  });

  test("server-closed join channel clears dead token and reconnects with a fresh token", async () => {
    const w = joinWorld();
    const desk = createJoinDesk(w.deps, () => ({ code: "K7Q2ZP", locked: false }), () => "ask");
    await w.settle();
    const firstToken = desk.token()!;
    const firstTopic = w.openTopics[0]!;
    expect(firstToken).toBeTruthy();

    w.closers.get(firstTopic)?.forEach((fn) => fn());
    await w.settle();
    expect(desk.token()).toBeNull();

    await w.advance(3_000);
    expect(desk.token()).toBeTruthy();
    expect(desk.token()).not.toBe(firstToken);
    desk.stop();
  });

  test.each(["ask", "anyone"] as const)(
    "rotating while reply('seen') is awaiting subtle.encrypt does not prematurely close the retiring channel (%s mode)",
    async (joinMode) => {
      const w = joinWorld();
      let holdSeenEncrypt = false;
      let releaseSeenEncrypt!: () => void;
      const seenPaused = new Promise<void>((r) => (releaseSeenEncrypt = r));
      let sawSeenEncrypt = false;
      const baseSubtle = w.deps.subtle;
      const hookedDeps: JoinDeps = {
        ...w.deps,
        subtle: new Proxy(baseSubtle, {
          get(target, prop, receiver) {
            if (prop === "encrypt") {
              return async (...args: unknown[]) => {
                const plain = new TextDecoder().decode(args[2] as Uint8Array);
                if (holdSeenEncrypt && plain === "seen") {
                  holdSeenEncrypt = false;
                  sawSeenEncrypt = true;
                  await seenPaused;
                }
                return Reflect.apply(target.encrypt, target, args);
              };
            }
            const value = Reflect.get(target, prop, receiver);
            return typeof value === "function" ? (...args: unknown[]) => value.apply(target, args) : value;
          },
        }),
      };

      const desk = createJoinDesk(hookedDeps, () => ({ code: "K7Q2ZP", locked: false }), () => joinMode);
      await w.settle();
      const firstToken = desk.token()!;

      // First rotation keeps channel 0 in previous slot; advance to 2s before second rotation retires channel 0 (well under SEEN_MS=10s).
      await w.advance(JOIN_TOKEN_MS);
      await w.advance(JOIN_TOKEN_MS - 2_000);

      // Pause inside reply("seen")'s subtle.encrypt, then trigger rotation before "seen" finishes!
      holdSeenEncrypt = true;
      const ask = askToJoin(hookedDeps, firstToken, "Charlie");
      for (let i = 0; i < 40 && !sawSeenEncrypt; i++) await Bun.sleep(1);
      expect(sawSeenEncrypt).toBe(true);

      // Fire second rotation (3s < SEEN_MS=10s) while reply("seen") is in flight (before pending.push / letIn).
      const advanceP = w.advance(3_000);
      await Bun.sleep(5);
      releaseSeenEncrypt();
      await advanceP;
      await w.settle();

      if (joinMode === "ask") {
        expect(desk.requests()).toHaveLength(1);
        desk.answer(desk.requests()[0]!.id, true);
        await w.settle();
      }
      expect(await ask.done).toBe("K7Q2ZP");
      desk.stop();
    },
  );
});

describe("LIB-25: watchLink surfaces host-control error when partyAct returns false", () => {
  test("non-host sharing a link in a host-only party receives an explicit error, and knocking guests are blocked", async () => {
    const g = globalThis as { __polarFakeAccount?: AccountBackend | null; window?: unknown };
    const prevFake = g.__polarFakeAccount;
    const prevWin = g.window;
    const prevEnv = process.env.VITE_POLAR_FAKE_SHELL;
    process.env.VITE_POLAR_FAKE_SHELL = "1";
    g.window = {
      setTimeout: globalThis.setTimeout.bind(globalThis),
      clearTimeout: globalThis.clearTimeout.bind(globalThis),
      setInterval: globalThis.setInterval.bind(globalThis),
      clearInterval: globalThis.clearInterval.bind(globalThis),
    };

    let clientHandlers!: PartyHandlers;
    let clientId = "";
    const mockBackend = {
      party: {
        connect: (_code: string, me: PartyPresence, handlers: PartyHandlers) => {
          clientId = me.id;
          clientHandlers = handlers;
          queueMicrotask(() => handlers.onStatus("joined"));
          return { send: () => {}, track: () => {}, reconnect: () => {}, close: () => {} };
        },
      },
    } as unknown as AccountBackend;
    g.__polarFakeAccount = mockBackend;
    await startAccountBackend();

    try {
      const joinP = joinParty("K7Q2ZP", CHARLIE);
      await Bun.sleep(10);
      expect(getParty()?.knocking).toBe(true);

      // While knocking, watchLink must refuse cleanly.
      const knockErr = await watchLink("https://www.youtube.com/watch?v=abc-DEF_123", CHARLIE);
      expect(knockErr).toBe("You're joining a watch party. Try again once you're in.");

      // Admit guest into a host-only room.
      clientHandlers.onPresence([
        { id: "host-a", name: "Alice", avatar: "fox", joinedAt: 100, waiting: false },
        { id: clientId, name: "Charlie", avatar: "cat", joinedAt: 200, waiting: false, knock: true },
      ]);
      clientHandlers.onMessage({
        t: "rules",
        from: "host-a",
        rules: { v: 1, host: "host-a", locked: false, control: "host", wait: true, stall: false, approve: false, out: [] },
      });
      clientHandlers.onMessage({ t: "admit", from: "host-a", to: clientId });
      clientHandlers.onMessage({
        t: "state",
        from: "host-a",
        tl: { v: 1, by: "host-a", media: FILM, paused: false, held: false, position: 0, lag: 0 },
      });
      await joinP;
      expect(getParty()?.knocking).toBe(false);
      expect(getParty()?.hostId).toBe("host-a");

      // Non-host trying to watch a link in a host-only party must get the host-control error.
      const err = await watchLink("https://www.youtube.com/watch?v=abc-DEF_123", CHARLIE);
      expect(err).toBe("Only the host controls playback in this party.");
    } finally {
      leaveParty();
      g.__polarFakeAccount = null;
      await startAccountBackend();
      if (prevFake === undefined) delete g.__polarFakeAccount;
      else g.__polarFakeAccount = prevFake;
      if (prevWin === undefined) delete g.window;
      else g.window = prevWin;
      if (prevEnv === undefined) delete process.env.VITE_POLAR_FAKE_SHELL;
      else process.env.VITE_POLAR_FAKE_SHELL = prevEnv;
    }
  });
});
