/** Picks the account backend and exposes the account folder's public surface. */
import type { AccountBackend } from "./backend";
import { accountDatabase, devDatabase, loadDevDatabase } from "./devDatabase";
import { buildChannel } from "../platform/build";

const fakeAccount = (): AccountBackend | null | undefined =>
  (import.meta.env.DEV || import.meta.env.VITE_POLAR_FAKE_SHELL === "1") && "__polarFakeAccount" in globalThis
    ? ((globalThis as { __polarFakeAccount?: AccountBackend | null }).__polarFakeAccount ?? null)
    : undefined;

export let backend: AccountBackend | null = fakeAccount() ?? null;

export async function startAccountBackend() {
  const fake = fakeAccount();
  if (fake !== undefined) return void (backend = fake);
  if (buildChannel === "dev") await loadDevDatabase();
  const builtIn = { url: import.meta.env.VITE_SUPABASE_URL as string | undefined, key: import.meta.env.VITE_SUPABASE_PUBLISHABLE_KEY as string | undefined };
  // Keep `buildChannel === "dev"` inline so release builds tree-shake devDatabase (scripts/releaseBundle.ts).
  const db = accountDatabase(buildChannel, builtIn, buildChannel === "dev" ? devDatabase() : null);
  backend = db ? (await import("./supabase")).createSupabaseBackend(db.url, db.key) : null;
}

export * from "./backend";
export * from "./avatars";
export * from "./AccountProvider";
export * from "./sync";
export * from "./settingsSync";
export { SECRET_KEYS } from "./settingsDoc";
export { databaseHost, devDatabase, removeDevDatabase, saveDevDatabase } from "./devDatabase";
export * from "./spacePush";
export { linkHasKey } from "./keyedLink";
export { deviceLabel, formatTvCode, isTvCode, TV_CODE_LENGTH, type TvSignInRequest } from "./tvSignIn";
export { hasTvCode, offerTvCode, takeTvCode, useLinkedTvCode } from "./tvSignInLink";
export { groupSecret, isTwoStepCode, tidyCode, tidyEmail, TWO_STEP_CODE_LENGTH, type AccountSecurity } from "./twoStep";
export { dismissNotice, exposedNames, noticeDue, onFirstPlainSync } from "./secretsNotice";
