// Stands in for the accounts while pictures are made, with a few invented people in a watch party. The app only talks
// to it in a debug build that is told of it (`POLARITY_ACCOUNTS`), and nothing leaves this computer.
import type { ServerWebSocket } from "bun";

const DAY = "2026-12-01T12:00:00.000Z";
const VIEWERS = [["v1", "Ada", "milo"], ["v2", "Bo", "noor"], ["v3", "Charlie", "aurora"], ["v4", "Dee", "pip"]];
const GUESTS = [["bo", "Bo", "noor"], ["charlie", "Charlie", "aurora"], ["dee", "Dee", "pip"]];
const CHAT = [["bo", "Okay, popcorn is ready"], ["charlie", "Look at his face"], ["dee", "He's going to regret the apple"]];

interface Joined {
  topic: string;
  key: string;
  isGone: boolean;
}

export function serveAccounts() {
  const tables: Record<string, Map<string, Record<string, unknown>>> = {
    profiles: new Map(VIEWERS.map(([id, name, avatar]) => [id, { id, name, avatar, pin_hash: null, viewing_limit: null, synced_at: DAY, created_at: DAY }])),
  };
  const session = {
    access_token: `x.${Buffer.from('{"aal":"aal1"}').toString("base64url")}.x`, refresh_token: "again", expires_in: 3600,
    user: { id: "user", email: "viewer@example.com" },
  };

  function answer(method: string, url: URL, body: unknown): unknown {
    const { pathname, searchParams } = url;
    if (pathname === "/auth/v1/verify" || pathname === "/auth/v1/token") return session;
    if (pathname === "/auth/v1/user") return { ...session.user, factors: [] };
    if (pathname === "/auth/v1/passkeys" || pathname.includes("/rpc/friend_")) return [];
    if (pathname.startsWith("/auth/")) return {};
    if (pathname.endsWith("polar_every_episode")) return true;
    const table = pathname.replace("/rest/v1/", "");
    const rows = (tables[table] ??= new Map());
    const wanted = (searchParams.get("id") ?? searchParams.get("profile_id") ?? "").replace("eq.", "");
    const own = [...rows].filter(([, row]) => !wanted || row.id === wanted || row.profile_id === wanted);
    if (method === "DELETE") for (const [key] of own) rows.delete(key);
    if (method === "PATCH") for (const [, row] of own) Object.assign(row, body);
    if (method === "POST") for (const row of [body].flat() as Record<string, unknown>[]) rows.set([row.profile_id, row.id, row.meta_id].join(" "), { ...row, synced_at: DAY });
    return own.map(([, row]) => row);
  }

  const say = (socket: ServerWebSocket<Joined>, event: string, payload: unknown, more = {}) =>
    socket.send(JSON.stringify({ topic: socket.data.topic, event, payload, ref: null, ...more }));
  const cast = (socket: ServerWebSocket<Joined>, payload: unknown) => say(socket, "broadcast", { type: "broadcast", event: "m", payload });

  async function come(socket: ServerWebSocket<Joined>) {
    if (socket.data.topic.includes(":invites:")) return;
    await Bun.sleep(400);
    const joins = Object.fromEntries(GUESTS.map(([id, name, avatar], i) => [id, { metas: [{ id, name, avatar, joinedAt: 1000 + i, waiting: false, seq: 1, phx_ref: id }] }]));
    say(socket, "presence_diff", { joins, leaves: {} });
    await Bun.sleep(900);
    for (const [i, [from, text]] of CHAT.entries()) {
      if (socket.data.isGone) return;
      cast(socket, { t: "chat", from, id: `c${i}`, text });
      await Bun.sleep(150);
    }
  }

  const server = Bun.serve<Joined>({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(request, server) {
      const url = new URL(request.url);
      if (url.pathname.startsWith("/realtime")) return server.upgrade(request, { data: { topic: "", key: "", isGone: false } }) ? undefined : new Response(null, { status: 400 });
      return Response.json(answer(request.method, url, await request.json().catch(() => ({}))));
    },
    websocket: {
      close: (socket) => void (socket.data.isGone = true),
      message(socket, text) {
        const { topic, event, payload, ref, join_ref } = JSON.parse(String(text));
        if (event === "phx_join") {
          Object.assign(socket.data, { topic, key: payload.config.presence.key });
          say(socket, "phx_reply", { status: "ok", response: {} }, { ref, join_ref });
          say(socket, "presence_state", {});
          void come(socket);
        } else if (event === "presence") {
          say(socket, "presence_diff", { joins: { [socket.data.key]: { metas: [{ ...payload.payload, phx_ref: "me" }] } }, leaves: {} });
        } else if (event === "broadcast") cast(socket, payload.payload);
      },
    },
  });
  return { url: `http://127.0.0.1:${server.port}`, stop: () => server.stop(true) };
}
