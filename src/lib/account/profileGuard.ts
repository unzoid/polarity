/** Prompts and enforces profile PIN / account reauth guards before entering, managing, or editing locks. */
import { t } from "../i18n";
import type { Profile } from "./backend";
import type { ProfileLock } from "./profileLock";
import { hashPin, needsRehash } from "./pin";
import { hasPin, unlockToChangeLock, unlockToEnter, unlockToManage, type Unlock } from "./profileRules";
import { askPin, grantEnter, grantManage, manageGranted, takeEnterGrant, type Reauth } from "./unlock";

export interface GuardContext {
  actor: Profile | null; profiles: Profile[]; reauth: Reauth | null;
  setLock(id: string, patch: Partial<ProfileLock>): Promise<unknown>;
}

const named = (p: Profile) => p.name || t("profile.pin.thisProfile");

async function rehash(ctx: GuardContext, profileId: string, pin: string) {
  const p = ctx.profiles.find((x) => x.id === profileId);
  if (p?.lock?.pin && needsRehash(p.lock.pin)) await ctx.setLock(p.id, { pin: await hashPin(pin) }).catch(() => {});
}

async function askFor(unlock: Unlock, ctx: GuardContext, words: { title: string; text?: string }, forgot: boolean): Promise<string | "account" | null> {
  if (unlock.by === "none") return "none";
  if (unlock.by === "account") return ctx.reauth && (await askPin({ kind: "account", ...words, reauth: ctx.reauth })) === true ? "account" : null;
  const answer = await askPin({ kind: "check", ...words, profiles: unlock.profiles, forgot: (forgot && ctx.reauth) || undefined });
  if (answer === "account") return forgot && ctx.reauth ? "account" : null;
  if (answer && typeof answer === "object" && "profile" in answer) {
    if (!unlock.profiles.some((p) => p.id === answer.profile)) return null;
    void rehash(ctx, answer.profile, answer.pin);
    return answer.profile;
  }
  return null;
}

export async function guardEnter(target: Profile, ctx: GuardContext): Promise<boolean> {
  if (!hasPin(target) || takeEnterGrant(target.id)) return true;
  const got = await askFor(unlockToEnter(target), ctx, { title: t("profile.pin.enterNamed", { name: named(target) }) }, true);
  if (got === "account") await ctx.setLock(target.id, { pin: null });
  if (!got) return false;
  grantEnter(target.id);
  return true;
}

export async function guardManage(ctx: GuardContext): Promise<boolean> {
  const unlock = unlockToManage(ctx.actor, ctx.profiles);
  const actor = ctx.actor?.id ?? null;
  if (unlock.by === "none" || manageGranted(actor)) return true;
  const words = unlock.by === "pin"
    ? { title: unlock.profiles.length > 1 ? t("profile.pin.enterParent") : t("profile.pin.enterNamed", { name: named(unlock.profiles[0]) }), text: t("profile.pin.viewingLimitNote") }
    : { title: t("profile.pin.confirmAccountTitle"), text: t("profile.pin.confirmAccountText") };
  if (!(await askFor(unlock, ctx, words, false))) return false;
  grantManage(actor);
  return true;
}

export async function guardLockChange(target: Profile, ctx: GuardContext): Promise<boolean> {
  if (!(await guardManage(ctx))) return false;
  const got = await askFor(unlockToChangeLock(target), ctx, { title: t("profile.pin.enterCurrentNamed", { name: named(target) }) }, true);
  if (got === "account") await ctx.setLock(target.id, { pin: null });
  return !!got;
}

export async function setNewPin(target: Profile, ctx: GuardContext): Promise<boolean> {
  const answer = await askPin({ kind: "new", title: t("profile.pin.newTitle", { name: named(target) }), text: t("profile.pin.newText") });
  if (!answer || typeof answer !== "object" || !("pin" in answer)) return false;
  await ctx.setLock(target.id, { pin: await hashPin(answer.pin) });
  return true;
}
