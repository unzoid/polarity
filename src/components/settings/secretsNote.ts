import { secretsState, useAccount, useSecretsLocked } from "../../lib/account";
import type { Os } from "../../lib/platform";
import { openSettings } from "../../lib/settings";
import type { SecretsPlace } from "../../lib/types";

const KEYCHAIN: Record<Os, string> = {
  macos: "the macOS Keychain", windows: "Windows Credential Manager", linux: "your desktop's keyring", android: "the system's keystore", ios: "the iOS Keychain",
};

export function deviceStoreText(place: SecretsPlace, os: Os): string {
  const phone = os === "android" || os === "ios";
  if (place === "keychain") return `Your API keys and add-on links are in ${KEYCHAIN[os]}, encrypted by the system and unlocked by your sign-in to this ${phone ? "device" : "computer"}. The rest of Polarity's data is in its data file (polarity.json).`;
  if (place === "unreadable") return `Polarity couldn't open ${KEYCHAIN[os]} when it started, so the keys and add-on links kept there aren't loaded; restart Polarity once it's unlocked. Ones you enter meanwhile are kept in Polarity's data file (polarity.json) until then.`;
  return phone
    ? "Your API keys and add-on links are in Polarity's data file, in storage only Polarity can read on this device."
    : `Your API keys and add-on links are in Polarity's data file (polarity.json, in the app's data folder), readable by programs running under your user account: Polarity couldn't use ${KEYCHAIN[os]} on this system.`;
}

const NOTES = {
  plain: "Your API keys and add-ons sync to your account. They're protected by your sign-in, but stored readable on the server; set a passphrase in Settings → Account to encrypt them so only your devices can read them.",
  sealed: "Your API keys and add-ons sync to your account, encrypted with your passphrase: only your devices can read them.",
  locked: "Your account's API keys and add-ons are encrypted with a passphrase this device doesn't have yet. Type it in Settings → Account to use them here; until then, what you enter stays on this device.",
} as const;

export function useSecretsNote(): string | undefined {
  const account = useAccount();
  useSecretsLocked(account.profile?.id);
  return account.status === "ready" && account.profile ? NOTES[secretsState(account.profile.id)] : undefined;
}

let whereAsked = false;
export function showWhereStored() { whereAsked = true; openSettings("account"); }
export function takeWhereStored(): boolean { const asked = whereAsked; whereAsked = false; return asked; }
