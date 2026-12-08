import { useAccount, useSecretsState } from "../../lib/account";
import { t, useT } from "../../lib/i18n";
import type { Os } from "../../lib/platform";
import { openSettings } from "../../lib/settings";
import type { SecretsPlace } from "../../lib/types";

const KEYCHAIN_KEYS = {
  macos: "settings.account.secrets.keychainMacos",
  windows: "settings.account.secrets.keychainWindows",
  linux: "settings.account.secrets.keychainLinux",
  android: "settings.account.secrets.keychainAndroid",
  ios: "settings.account.secrets.keychainIos",
} as const satisfies Record<Os, string>;

export function deviceStoreText(place: SecretsPlace, os: Os): string {
  const phone = os === "android" || os === "ios";
  const keychain = t(KEYCHAIN_KEYS[os]);
  if (place === "keychain") {
    return phone
      ? t("settings.account.secrets.deviceKeychainPhone", { keychain })
      : t("settings.account.secrets.deviceKeychainComputer", { keychain });
  }
  if (place === "unreadable") return t("settings.account.secrets.deviceUnreadable", { keychain });
  return phone
    ? t("settings.account.secrets.deviceFilePhone")
    : t("settings.account.secrets.deviceFileDesktop", { keychain });
}

const NOTE_KEYS = {
  plain: "settings.account.secrets.notePlain",
  sealed: "settings.account.secrets.noteSealed",
  locked: "settings.account.secrets.noteLocked",
} as const;

export function useSecretsNote(): string | undefined {
  const tr = useT();
  const account = useAccount();
  const state = useSecretsState(account.profile?.id);
  return account.status === "ready" && account.profile ? tr(NOTE_KEYS[state]) : undefined;
}

let whereAsked = false;
export function showWhereStored() { whereAsked = true; openSettings("account", { settingId: "secrets" }); }
export function takeWhereStored(): boolean { const asked = whereAsked; whereAsked = false; return asked; }
