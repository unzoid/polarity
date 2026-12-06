// In-memory PGlite with enough of Supabase for migrations: roles/grants, auth.users/auth.uid(),
// realtime.messages/topic/send (recorded in realtime.sent), RLS via `as(db, user)` and `SERVICE`.
import { PGlite } from "@electric-sql/pglite";
import { readFileSync, readdirSync } from "fs";
import { join } from "path";

export const SUPABASE = join(import.meta.dir, "../../supabase");
export const sqlFile = (path: string) => readFileSync(join(SUPABASE, path), "utf8");
export const migrations = () => readdirSync(join(SUPABASE, "migrations")).filter((f) => f.endsWith(".sql")).sort();
export type Db = PGlite;
export const SERVICE = "service_role";

const SNAPSHOT_BEFORE = ["compact_storage", "anime_link_removals", "friends_on_by_default", "profile_pin_and_limit"];

interface SharedPool {
  db: PGlite;
  proxy: PGlite;
  all: string[];
  snapshots: Map<number, Blob | File>;
  grantedAll: boolean;
}

let sharedPool: Promise<SharedPool> | null = null;

function borrowedProxy(db: PGlite): PGlite {
  return new Proxy(db, {
    get(target, prop) {
      if (prop === "close") return async () => {};
      const val = Reflect.get(target, prop, target);
      return typeof val === "function" ? val.bind(target) : val;
    },
  });
}

async function initSharedPool(): Promise<SharedPool> {
  const db = await supabaseDb();
  const all = migrations();
  const cuts = new Set<number>([0]);
  for (const name of SNAPSHOT_BEFORE) {
    const idx = all.findIndex((f) => f.includes(name));
    if (idx >= 0) cuts.add(idx);
  }
  const snapshots = new Map<number, Blob | File>();
  for (let i = 0; i < all.length; i++) {
    if (cuts.has(i)) snapshots.set(i, await db.dumpDataDir("none"));
    await db.exec(sqlFile(`migrations/${all[i]}`));
  }
  return { db, proxy: borrowedProxy(db), all, snapshots, grantedAll: false };
}

function getSharedPool(): Promise<SharedPool> {
  return (sharedPool ??= initSharedPool().catch((e) => {
    sharedPool = null;
    throw e;
  }));
}

async function resetSharedDb(pool: SharedPool, wantGrantAll: boolean) {
  const { db } = pool;
  await db.exec(`
    reset role;
    set session_replication_role = default;
    select set_config('request.jwt.claim.sub', '', false), set_config('realtime.topic', '', false);
    do $$ begin
      if to_regprocedure('public.polar_every_episode()') is not null then
        drop function public.polar_every_episode();
        drop trigger if exists progress_sync on public.progress;
        create trigger progress_sync before insert or update on public.progress
          for each row execute function public.progress_newest();
      end if;
    end $$;
    truncate auth.users, realtime.sent, realtime.messages,
      public.tv_sign_in, public.tv_sign_in_tries, public.friend_tries, public.friend_presence,
      public.friend_chosen, public.friend_settings, public.friendships, public.profiles,
      public.playlists, public.profile_settings, public.anime_links, public.library, public.progress
      restart identity cascade;
  `);
  if (pool.grantedAll && !wantGrantAll) {
    await db.exec(`revoke all on public.tv_sign_in, public.tv_sign_in_tries, public.friend_tries, public.friend_presence from authenticated;`);
    pool.grantedAll = false;
  } else if (!pool.grantedAll && wantGrantAll) {
    await db.exec(`grant all on all tables in schema public to authenticated;`);
    pool.grantedAll = true;
  }
}

export const TEST_IDS = {
  A: "00000000-0000-0000-0000-00000000000a",
  B: "00000000-0000-0000-0000-00000000000b",
  C: "00000000-0000-0000-0000-00000000000c",
  PA: "00000000-0000-0000-0000-0000000000a1",
  PA2: "00000000-0000-0000-0000-0000000000a2",
  PA3: "00000000-0000-0000-0000-0000000000a3",
  PA4: "00000000-0000-0000-0000-0000000000a4",
  PB: "00000000-0000-0000-0000-0000000000b1",
  PC: "00000000-0000-0000-0000-0000000000c1",
  T: 1_762_000_000_000,
} as const;

export type SeedProfile = readonly [id: string, user: string, name: string, avatar?: string];
export const FRIEND_PROFILES: readonly SeedProfile[] = [
  [TEST_IDS.PA, TEST_IDS.A, "Ada", "blue"],
  [TEST_IDS.PB, TEST_IDS.B, "Bo", "green"],
  [TEST_IDS.PC, TEST_IDS.C, "Cy", "red"],
];

export async function supabaseDb() {
  const db = new PGlite();
  await db.exec(`create role anon; create role authenticated; create role service_role bypassrls; create schema auth;
create table auth.users (id uuid primary key, email text, created_at timestamptz not null default now());
create function auth.uid() returns uuid language sql stable as $$ select nullif(current_setting('request.jwt.claim.sub', true), '')::uuid $$;
grant usage on schema auth to authenticated; grant execute on function auth.uid() to authenticated;
create schema realtime; create table realtime.messages (extension text);
create function realtime.topic() returns text language sql stable as $$ select coalesce(current_setting('realtime.topic', true), '') $$;
create table realtime.sent (payload jsonb, event text, topic text, private boolean);
create function realtime.send(payload jsonb, event text, topic text, private boolean default true) returns void
  language sql as $$ insert into realtime.sent values (payload, event, topic, private) $$;
grant usage on schema realtime to authenticated;
alter default privileges in schema public grant execute on functions to anon, authenticated;
alter default privileges in schema public grant all on tables to anon, authenticated;`);
  return db;
}

export const as = (db: Db, user: string | null) =>
  db.exec(
    user === SERVICE
      ? `reset role; select set_config('request.jwt.claim.sub', '', false); set role service_role;`
      : user
        ? `reset role; select set_config('request.jwt.claim.sub', '${user}', false); set role authenticated;`
        : `reset role`,
  );

export const execAs = async (db: Db, user: string | null, sql: string, thenUser?: string | null) => {
  await as(db, user);
  await db.exec(sql);
  if (thenUser !== undefined) await as(db, thenUser);
};

export const refusal = async (db: Db, sql: string) => {
  try {
    await db.exec(sql);
    return "";
  } catch (e) {
    return (e as Error).message;
  }
};

export const fails = async (db: Db, sql: string) => (await refusal(db, sql)) !== "";
export const one = async <T>(db: Db, expr: string) => (await db.query<{ v: T }>(`select ${expr} as v`)).rows[0].v;
export const countOf = async (db: Db, fromWhere: string) => Number(await one<string>(db, `(select count(*) from ${fromWhere})::text`));
export const hex = (b: Uint8Array) => "\\x" + Buffer.from(b).toString("hex");

export async function migratedDb(
  opts: { users?: readonly string[]; profiles?: readonly SeedProfile[]; stopBefore?: string; grantAll?: boolean; asUser?: string | null } = {},
) {
  const pool = await getSharedPool();
  const { all } = pool;
  let db: PGlite;
  let cut: number;

  if (opts.stopBefore) {
    cut = all.findIndex((f) => f.includes(opts.stopBefore!));
    if (cut < 0) throw new Error(`missing migration matching ${opts.stopBefore}`);
    let baseCut = 0;
    for (const snapCut of pool.snapshots.keys()) {
      if (snapCut <= cut && snapCut > baseCut) baseCut = snapCut;
    }
    db = new PGlite({ loadDataDir: pool.snapshots.get(baseCut) });
    await db.waitReady;
    for (const f of all.slice(baseCut, cut)) await db.exec(sqlFile(`migrations/${f}`));
    if (opts.grantAll) await db.exec(`grant all on all tables in schema public to authenticated;`);
  } else {
    cut = all.length;
    await resetSharedDb(pool, !!opts.grantAll);
    db = pool.proxy;
  }

  if (opts.users?.length) await db.exec(`insert into auth.users(id) values ${opts.users.map((u) => `('${u}')`).join(",")}`);
  if (opts.profiles?.length) {
    const av = opts.profiles.some((p) => p[3]);
    const vals = opts.profiles.map(([id, u, n, a]) => `('${id}','${u}','${n}'${av ? `,'${a ?? "blue"}'` : ""})`).join(",");
    await db.exec(`insert into profiles(id, user_id, name${av ? ", avatar" : ""}) values ${vals}`);
  }
  if (opts.asUser !== undefined) await as(db, opts.asUser);
  return {
    db,
    rest: all.slice(cut),
    finish: async (afterAs?: string | null) => {
      await as(db, null);
      for (const f of all.slice(cut)) await db.exec(sqlFile(`migrations/${f}`));
      if (afterAs !== undefined) await as(db, afterAs);
    },
  };
}

export const friendsOps = (db: Db) => ({
  code: async (u: string, p: string) => (await as(db, u), one<string>(db, `friend_on('${p}')`)),
  request: async (u: string, p: string, c: string) => (await as(db, u), one<string>(db, `friend_request('${p}', '${c}')`)),
  list: async (u: string, p: string) => {
    await as(db, u);
    return (await db.query<{ id: string; name: string; state: string; incoming: boolean }>(`select id, name, state, incoming from friend_list('${p}')`)).rows;
  },
  allowed: async (u: string, topic: string, track: boolean) => {
    await execAs(db, u, `select set_config('realtime.topic', '${topic}', false)`);
    return one<boolean>(db, `friend_topic_allowed(realtime.topic(), ${track})`);
  },
});
