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
  const db = await supabaseDb();
  const all = migrations();
  const cut = opts.stopBefore ? all.findIndex((f) => f.includes(opts.stopBefore!)) : all.length;
  if (opts.stopBefore && cut < 0) throw new Error(`missing migration matching ${opts.stopBefore}`);
  for (const f of all.slice(0, cut)) await db.exec(sqlFile(`migrations/${f}`));
  if (opts.users?.length) await db.exec(`insert into auth.users(id) values ${opts.users.map((u) => `('${u}')`).join(",")}`);
  if (opts.profiles?.length) {
    const av = opts.profiles.some((p) => p[3]);
    const vals = opts.profiles.map(([id, u, n, a]) => `('${id}','${u}','${n}'${av ? `,'${a ?? "blue"}'` : ""})`).join(",");
    await db.exec(`insert into profiles(id, user_id, name${av ? ", avatar" : ""}) values ${vals}`);
  }
  if (opts.grantAll) await db.exec(`grant all on all tables in schema public to authenticated;`);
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
