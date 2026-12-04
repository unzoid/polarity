import { expect, test } from "bun:test";
import { memoryKeychain } from "./helpers/stubs";
import { accountDatabase, connectionCode, databaseProblem, loadDevDatabase, parseConnectionCode, devDatabase, removeDevDatabase, saveDevDatabase } from "../src/lib/account/devDatabase";
import { buildLabel, channelOf } from "../src/lib/platform/build";
import { parseDevBuilds } from "../src/lib/updateFeed";

const db = { url: "https://abcdefghijklmnopqrst.supabase.co", key: "sb_publishable_xxx" };
const jwt = (payload: object) => `xxx.${btoa(JSON.stringify(payload)).replace(/=+$/, "")}.xxx`;

test("connection codes, validation, channel naming, and dev feed parsing", () => {
  const code = connectionCode(db);
  expect(code).toStartWith("polarity-db:");
  expect(parseConnectionCode(code)).toEqual(db);
  expect(parseConnectionCode(`  ${code.slice(0, 20)}\n${code.slice(20)}  `)).toEqual(db);
  for (const bad of ["polarity-db:abc", db.url, connectionCode({ ...db, key: "sb_secret_xxx" })]) expect(parseConnectionCode(bad)).toHaveProperty("problem");

  expect([databaseProblem(db), databaseProblem({ ...db, key: jwt({ role: "anon" }) })]).toEqual([null, null]);
  expect(databaseProblem({ ...db, key: "sb_secret_xxx" })).toMatch(/secret key/);
  expect(databaseProblem({ ...db, key: jwt({ role: "service_role" }) })).toMatch(/service role/);
  expect(databaseProblem({ ...db, key: "TOKEN" })).toMatch(/publishable/);
  for (const url of ["http://abcdefghijklmnopqrst.supabase.co", "https://db.example.com", "https://abcdefghijklmnopqrst.supabase.co/rest"]) {
    expect(databaseProblem({ ...db, url })).not.toBeNull();
  }

  expect([channelOf("dev"), channelOf("release"), channelOf(undefined), channelOf("nightly")]).toEqual(["dev", "release", "local", "local"]);
  expect([
    buildLabel("dev", "0.18.1-dev.57", "3f9c2a1"), buildLabel("dev", "0.18.1-dev.57", ""),
    buildLabel("local", "0.18.0", "3f9c2a1"), buildLabel("release", "0.18.0", "3f9c2a1"),
  ]).toEqual(["Dev build 3f9c2a1 (0.18.1-dev.57)", "Dev build 0.18.1-dev.57", "Local build 3f9c2a1", "0.18.0"]);

  expect(parseDevBuilds({
    version: "0.18.1-dev.57",
    builds: [
      { build: 55, version: "0.18.1-dev.55", commit: "abc55", date: "2026-11-06T10:00:00Z", title: "PR 55" },
      { build: 57, version: "0.18.1-dev.57", commit: "abc57", date: "2026-11-07T10:00:00Z", title: "PR 57" },
      { build: "56", version: "0.18.1-dev.56", commit: "abc56" }, { build: 54, version: "0.18.1-dev.54" }, null,
    ],
  }).map((b) => b.build)).toEqual([57, 55]);
  expect([parseDevBuilds({}), parseDevBuilds(null)]).toEqual([[], []]);
});

test("dev database loading and release isolation", async () => {
  const storage = memoryKeychain([["polar.devdb", connectionCode(db)]]);
  expect([await loadDevDatabase(storage, "release"), await loadDevDatabase(storage, "local"), await loadDevDatabase(storage, "dev"), devDatabase()])
    .toEqual([null, null, db, db]);
  expect([await loadDevDatabase(memoryKeychain(), "dev"), await loadDevDatabase(memoryKeychain([["polar.devdb", "polarity-db:broken"]]), "dev"), devDatabase()])
    .toEqual([null, null, null]);

  expect(await loadDevDatabase(storage, "release")).toBeNull();
  expect(devDatabase()).toBeNull();
  expect(await saveDevDatabase(connectionCode(db), storage)).toMatch(/Only dev builds/);
  await removeDevDatabase(storage);
  expect(storage.peek("polar.devdb")).toBe(connectionCode(db));

  const builtIn = { url: "https://db.example.com", key: "sb_publishable_xxx" };
  expect([
    accountDatabase("release", builtIn, db), accountDatabase("release", {}, db), accountDatabase("release", { url: builtIn.url }, db),
    accountDatabase("local", builtIn, db), accountDatabase("dev", builtIn, db), accountDatabase("dev", builtIn, null),
  ]).toEqual([builtIn, null, null, builtIn, db, null]);
});
