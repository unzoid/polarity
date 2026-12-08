import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { copySetup, SECRET_KEYS, setupSources, setupSourcesReady, useAccount } from "../../lib/account";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { useAddons, useSettings } from "../../lib/net";
import { usePrefs } from "../../lib/settings";
import { ActionRow, Card } from "./rows";

export function CopySetup() {
  const t = useT();
  const account = useAccount();
  const { shareSetup } = usePrefs();
  const { data: settings } = useSettings();
  const { data: addons } = useAddons();
  const { data: bundled } = useQuery({ queryKey: ["addons", "bundled"], queryFn: () => api.bundledAddons().catch(() => [] as string[]), staleTime: Infinity });
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [failed, setFailed] = useState(0);
  const profile = account.profile;
  const others = account.profiles.map((p) => p.id);
  const { data: readable } = useQuery({ queryKey: ["setup-sources", profile?.id, others], queryFn: () => setupSourcesReady(profile!.id, others), enabled: !!profile, staleTime: Infinity });

  if (!profile || shareSetup === "device" || !settings || !addons || !bundled || !readable) return null;
  const own = settings as unknown as Record<string, unknown>;
  const empty = !SECRET_KEYS.some((k) => own[k]) && addons.every((a) => bundled.includes(a.manifestUrl));
  const sources = setupSources(profile.id, others);
  if (!empty || !sources.length) return null;
  const name = (id: string) => account.profiles.find((p) => p.id === id)?.name ?? t("account.guestMode");

  const copy = async (from: string) => {
    setBusy(from);
    setError(null);
    try { setFailed((await copySetup(from)).length); } catch (e) { setError(errorMessage(e)); } finally { setBusy(null); }
  };

  return (
    <Card title={t("settings.account.copySetup.title")} footer={t("settings.account.copySetup.caption")}>
      {sources.map((s) => (
        <ActionRow
          key={s.id}
          data-setting="copySetup"
          title={s.id === "local" ? t("settings.account.copySetup.fromGuest") : t("settings.account.copySetup.fromProfile", { name: name(s.id) })}
          caption={[s.addons && t("settings.import.count.addon", { count: s.addons }), s.keys && t("settings.import.count.apiKey", { count: s.keys })].filter(Boolean).join(" · ")}
          label={t("common.copy")}
          disabled={!!busy}
          pending={busy === s.id}
          pendingLabel={t("settings.account.copySetup.copying")}
          onClick={() => void copy(s.id)}
        />
      ))}
      {error && <p className="settings-error">{error}</p>}
      {failed > 0 && <p className="settings-error">{t("settings.account.copySetup.failedAddons", { count: failed })}</p>}
    </Card>
  );
}
