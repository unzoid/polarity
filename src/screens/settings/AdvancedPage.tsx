import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Reset } from "../../components/icons";
import { LetterboxdImport } from "../../components/settings/LetterboxdImport";
import { PolarityExport } from "../../components/settings/PolarityExport";
import { ActionRow, Card, ExpandRow, FormRow, PickRow, useExpanded, type Expandable } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { StremioImport } from "../../components/settings/StremioImport";
import { PhoneConfirmRow } from "../../components/shared/settingsShared";
import { Button } from "../../components/ui/Button";
import { databaseHost, devDatabase, removeDevDatabase, saveDevDatabase, useAccount } from "../../lib/account";
import { api } from "../../lib/api";
import { errorMessage, warnFailed } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { keys } from "../../lib/net";
import { appUpdates, buildChannel, isDesktop, os } from "../../lib/platform";
import { lookaheadStatus } from "../../lib/playback";
import { cropsBars, resetPrefs, usePref } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";

export function AdvancedPage() {
  const t = useT();
  const expand = useExpanded();
  const cropMode = usePref("cropMode");
  const mpvUserConfig = usePref("mpvUserConfig");
  const hdrOutput = usePref("hdrOutput");
  const autocrop = cropsBars(cropMode);
  const { data: hasMpv } = useQuery({ queryKey: keys.mpv, queryFn: api.mpvAvailable, staleTime: Infinity });
  const account = useAccount();
  return (
    <>
      <Card title={t("settings.advanced.videoHeading")} footer={hasMpv === false ? t("settings.advanced.needsMpv") : undefined}>
        <SettingRow id="hwdec" disabled={hasMpv === false} />
        {(os === "windows" || os === "macos") && <SettingRow id="hdrOutput" disabled={hasMpv === false} />}
        {(os === "windows" || os === "macos") && hdrOutput !== "sdr" && <SettingRow id="subtitleHdrPeak" disabled={hasMpv === false} />}
        <SettingRow id="deband" disabled={hasMpv === false} />
        <SettingRow id="frameRateMatch" disabled={hasMpv === false} />
        <SettingRow id="cropMode" omit={hasMpv === false ? ["bars"] : undefined} />
        <LookaheadRow hasMpv={hasMpv} />
        {os !== "macos" && os !== "ios" && <SettingRow id="autocropEveryFrame" disabled={hasMpv === false || !autocrop} />}
        <SettingRow id="buffer" />
        {isDesktop && <SettingRow id="mpvUserConfig" disabled={hasMpv === false} />}
        {isDesktop && mpvUserConfig && <ActionRow data-setting="mpvConfigFolder" title={t("settings.advanced.mpvConfigFolder")} label={t("settings.advanced.mpvOpenFolder")} onClick={() => void api.openMpvFolder().catch(warnFailed("mpv folder"))} />}
      </Card>
      {buildChannel === "dev" && <DatabaseCard />}
      {!account.profile && <><StremioImport /><LetterboxdImport /><PolarityExport /></>}
      <Card title={t("common.reset")}><ResetRow {...expand("reset")} /></Card>
    </>
  );
}

export function LookaheadRow({ hasMpv }: { hasMpv: boolean | undefined }) {
  const cropMode = usePref("cropMode");
  const autocropLookahead = usePref("autocropLookahead");
  const autocrop = cropsBars(cropMode);
  const on = hasMpv === true && autocrop && autocropLookahead;
  const [was, setWas] = useState(on);
  const [turns, setTurns] = useState(0);
  if (was !== on) {
    setWas(on);
    setTurns(turns + 1);
  }
  const { data: state = null } = useQuery({
    queryKey: [...keys.mpvLookahead, turns],
    queryFn: api.mpvLookahead,
    enabled: on,
    gcTime: 0,
    // Poll quickly for a brief startup window right after enabling, then slow down when active
    // and stop polling altogether when idle (no active player and reader reported null).
    refetchInterval: (q) => {
      if (q.state.data) return 3000;
      if (q.state.dataUpdateCount <= 3) return 500;
      return typeof document !== "undefined" && document.querySelector(".player") ? 3000 : false;
    },
  });
  return <SettingRow id="autocropLookahead" status={on ? lookaheadStatus(state) : null} disabled={hasMpv === false || !autocrop} />;
}

function DatabaseCard() {
  const db = devDatabase();
  const [code, setCode] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [changed, setChanged] = useState<"connected" | "removed" | null>(null);
  const run = async (step: () => Promise<string | null | void>, done: "connected" | "removed") => {
    setBusy(true);
    try { const why = await step(); setProblem(why || null); if (!why) setChanged(done); } catch (e) { setProblem(errorMessage(e)); } finally { setBusy(false); }
  };
  return (
    <Card title="Database" footer="Dev builds have no database built in, so they work signed out. Someone on the team can share a connection code privately; it's kept in this device's keychain.">
      <PickRow title={db ? "Connected to" : "Not connected"} caption={db ? "Sign-in, profiles and sync use this database" : "Signed out only: nothing leaves this device"}>
        {db && <span className="settings-row-value">{databaseHost(db)}</span>}
      </PickRow>
      {changed && !isDesktop ? (
        <PickRow title={changed === "connected" ? "Connection saved" : "Connection removed"} caption="Close Polarity and open it again to switch">{null}</PickRow>
      ) : changed ? (
        <ActionRow title={changed === "connected" ? "Connection saved" : "Connection removed"} caption="Polarity switches when it starts again" label="Restart Now" variant="primary" onClick={() => void appUpdates.relaunch()} />
      ) : (
        <>
          <FormRow title={db ? "Replace connection" : "Connect database"} emptyValue={db ? "Replace" : "Paste code"} type="password" placeholder="Paste a connection code" aria-label="Connection code" autoComplete="off" value={code} onChange={(v) => (setCode(v), setProblem(null))} submit={db ? "Replace" : "Connect"} pending={busy} error={problem} onSubmit={(v) => void run(() => saveDevDatabase(v), "connected")} />
          {db && <ActionRow title="Remove the connection" label="Remove" variant="danger" disabled={busy} onClick={() => void run(removeDevDatabase, "removed")} />}
        </>
      )}
    </Card>
  );
}

function ResetRow(props: Expandable) {
  const t = useT();
  const qc = useQueryClient();
  const phone = useFormFactor().form === "phone";
  const [confirmOpen, setConfirmOpen] = useState(false);
  const reset = useMutation({
    mutationFn: api.resetSettings,
    onSuccess: (saved) => {
      qc.setQueryData(keys.settings, saved);
      resetPrefs();
      for (const k of [keys.streamsAll, keys.continue, keys.history]) qc.invalidateQueries({ queryKey: k });
      if (phone) setConfirmOpen(false);
      else props.onToggle();
    },
  });
  const title = t("settings.resetAll");
  const desc = t("settings.advanced.resetDesc");
  return phone ? (
    <PhoneConfirmRow data-setting="resetSettings" title={title} open={confirmOpen} onOpenChange={setConfirmOpen} trayTitle={title} description={desc} confirmLabel={reset.isPending ? t("settings.shell.restoreHolding") : t("settings.advanced.resetBtn")} pending={reset.isPending} error={reset.isError ? errorMessage(reset.error) : null} onConfirm={() => reset.mutate()} />
  ) : (
    <ExpandRow data-setting="resetSettings" icon={Reset} title={title} {...props}>
      <p className="settings-expand-text">{desc}</p>
      <div className="settings-expand-actions"><Button variant="danger" disabled={reset.isPending} onClick={() => reset.mutate()}><Reset size={15} /> {t("settings.advanced.resetBtn")}</Button></div>
      {reset.isError && <p className="settings-error">{errorMessage(reset.error)}</p>}
    </ExpandRow>
  );
}
