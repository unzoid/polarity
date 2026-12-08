import { useMutation, useQuery } from "@tanstack/react-query";
import { Fragment, useEffect, useMemo, useState } from "react";
import { Avatar } from "../../components/Avatar";
import { FriendsSettings } from "../../components/friends/FriendsSettings";
import { Edit, Lock, Trash, Tv } from "../../components/icons";
import { guardAccountManage } from "../../components/profileLock/ManageGate";
import { AccountSecurityCard } from "../../components/settings/AccountSecurity";
import { CopySetup } from "../../components/settings/CopySetup";
import { useSecretsPlain } from "../../components/settings/KeyWarning";
import { LetterboxdImport } from "../../components/settings/LetterboxdImport";
import { PolarityExport } from "../../components/settings/PolarityExport";
import { ActionRow, Card, ExpandRow, FormRow, LinkRow, RowText, type Expandable } from "../../components/settings/rows";
import { deviceStoreText, takeWhereStored, useSecretsNote } from "../../components/settings/secretsNote";
import { SettingRow } from "../../components/settings/SettingRow";
import { StremioImport } from "../../components/settings/StremioImport";
import { Button } from "../../components/ui/Button";
import { TextField } from "../../components/ui/TextField";
import {
  dismissNotice, exposedNames, formatTvCode, isTvCode, noticeDue, removeSecretsPassphrase, resetSecrets, SECRET_KEYS,
  setSecretsPassphrase, settingsSyncError, sync, unlockSecrets, useAccount, useLinkedTvCode, useSecretsState, useSettingsSyncProblem,
} from "../../lib/account";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { keys, useAddons, useSettings } from "../../lib/net";
import { os } from "../../lib/platform";
import { useSettingsOverlay } from "../../lib/settings";

export function AccountPage() {
  const t = useT();
  const account = useAccount();
  const overlay = useSettingsOverlay();
  const [openRow, setOpenRow] = useState<string | null>(() => (takeWhereStored() || (overlay.open && overlay.settingId === "secrets") ? "secrets" : null));
  const expand = (id: string): Expandable => ({ open: openRow === id, onToggle: () => setOpenRow((o) => (o === id ? null : id)) });
  useEffect(() => {
    if (takeWhereStored() || (overlay.open && overlay.settingId === "secrets")) setOpenRow("secrets");
  }, [overlay]);
  const settingsProblem = useSettingsSyncProblem(account.profile?.id);

  if (account.status === "guest") {
    return (
      <Card>
        <ActionRow title={t("settings.account.notSignedInTitle")} caption={t("settings.account.notSignedInCaption")} label={t("nav.tv.signIn")} variant="primary" onClick={account.showSignIn} />
      </Card>
    );
  }

  return (
    <>
      {account.profile && (
        <ExposedNotice
          profileId={account.profile.id}
          onPassphrase={() => {
            const row = expand("secrets");
            if (!row.open) row.onToggle();
            else document.querySelector('[data-setting="secrets"]')?.scrollIntoView({ block: "nearest" });
          }}
        />
      )}
      <Card><ActionRow data-setting="email" title={t("account.email")} caption={account.user?.email} label={t("settings.account.signOutBtn")} onClick={() => void account.signOut()} /></Card>
      <AccountSecurityCard expand={expand} />
      <Card><TvSignInRow {...expand("tv")} /></Card>
      <Card data-setting="profiles" title={t("nav.profiles")}>
        {account.profiles.map((p) => (
          <div className="settings-row" key={p.id}>
            <Avatar id={p.avatar} style={{ width: 32, borderRadius: 7 }} />
            <RowText title={p.name} caption={p.id === account.profile?.id ? t("settings.account.currentProfile") : undefined} />
          </div>
        ))}
        <LinkRow data-setting="manageProfiles" icon={Edit} title={t("profile.manageProfiles")} onClick={() => account.switchProfile("manage")} />
      </Card>
      <Card title={t("settings.account.sync.heading")}>
        {account.profile && <SecretsRow profileId={account.profile.id} {...expand("secrets")} />}
        <SettingRow id="shareSetup" />
        {settingsProblem === "too_large" && <p className="settings-error">{t("settings.account.sync.tooLarge")}</p>}
        {settingsProblem === "not_set_up" && <p className="settings-error">{t("settings.account.sync.notSetUp")}</p>}
      </Card>
      <FriendsSettings />
      <CopySetup />
      <StremioImport />
      <LetterboxdImport />
      <PolarityExport />
      <Card title={t("settings.account.dangerZone")}><DeleteAccountRow {...expand("delete")} /></Card>
    </>
  );
}

function ExposedNotice({ profileId, onPassphrase }: { profileId: string; onPassphrase: () => void }) {
  const t = useT();
  const plain = useSecretsPlain();
  const { data: settings } = useSettings();
  const { data: addons } = useAddons();
  const [, setDismissed] = useState(0);
  const exposed = useMemo(() => {
    if (!plain || !settings || !addons) return null;
    return exposedNames(
      Object.fromEntries(SECRET_KEYS.map((k) => [k, (settings as unknown as Record<string, unknown>)[k]])),
      addons.map((a) => ({ id: a.manifest.id, url: a.manifestUrl })),
    );
  }, [plain, settings, addons]);
  if (!exposed || !noticeDue(profileId, exposed)) return null;
  const k = exposed.filter((n) => n.startsWith("key:")).length;
  const l = exposed.length - k;
  const apiPart = k ? (k === 1 ? t("settings.account.exposed.apiKeyOne") : t("settings.account.exposed.apiKeys", { count: k })) : "";
  const linkPart = l ? (l === 1 ? t("settings.account.exposed.addonLinkOne") : t("settings.account.exposed.addonLinks", { count: l })) : "";
  const what = apiPart && linkPart ? t("settings.account.exposed.bothJoin", { first: apiPart, second: linkPart }) : (apiPart || linkPart);
  const one = exposed.length === 1;
  return (
    <section className="settings-group">
      <h2 className="settings-group-title">{t("settings.account.exposed.title")}</h2>
      <div className="settings-key-warning" role="status" data-kind="notice">
        <p className="settings-expand-text">
          {one ? t("settings.account.exposed.bodyOne", { what }) : t("settings.account.exposed.bodyMany", { what })}
        </p>
        <div className="settings-expand-form">
          <Button variant="primary" onClick={onPassphrase}>{t("settings.account.exposed.setPassphrase")}</Button>
          <Button variant="plain" onClick={() => (dismissNotice(profileId, exposed), setDismissed((n) => n + 1))}>{t("settings.account.exposed.dismiss")}</Button>
        </div>
      </div>
    </section>
  );
}

function SecretsRow({ profileId, ...props }: Expandable & { profileId: string }) {
  const t = useT();
  const account = useAccount();
  const note = useSecretsNote();
  const { data: place } = useQuery({ queryKey: keys.secretsPlace, queryFn: api.secretsPlace, staleTime: Infinity });
  const [phrase, setPhrase] = useState("");
  const [confirming, setConfirming] = useState(false);
  const [tried, setTried] = useState(false);
  const [syncError, setSyncError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const state = useSecretsState(profileId);
  useEffect(() => { setPhrase(""); setConfirming(false); setTried(false); setSyncError(null); }, [profileId]);
  useEffect(() => { if (state !== "locked") setTried(false); }, [state]);
  useEffect(() => { if (props.open) document.querySelector('[data-setting="secrets"]')?.scrollIntoView({ block: "nearest" }); }, [props.open]);
  const change = async (fn: () => void) => {
    if (!(await guardAccountManage(account))) return;
    fn(); setPhrase(""); setConfirming(false); setSyncError(null); setBusy(true);
    try {
      await sync.flush();
      const err = settingsSyncError(profileId);
      if (err) setSyncError(errorMessage(err));
    } catch (e) {
      setSyncError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <ExpandRow data-setting="secrets" icon={Lock} title={t("settings.account.secrets.title")} caption={state === "locked" ? t("settings.account.secrets.lockedCaption") : t("settings.account.secrets.syncedCaption")} value={state === "plain" ? t("settings.account.secrets.notEncrypted") : state === "sealed" ? t("settings.account.secrets.encrypted") : t("settings.account.secrets.locked")} {...props}>
      <p className="settings-expand-text">{note}</p>
      <dl className="settings-where">
        <dt>{t("settings.account.secrets.serverHeading")}</dt>
        <dd>{state === "plain" ? t("settings.account.secrets.serverPlain") : t("settings.account.secrets.serverSealed")}</dd>
        <dt>{t("settings.account.secrets.deviceHeading")}</dt>
        <dd>{place && deviceStoreText(place, os)}</dd>
      </dl>
      {state === "locked" ? (
        <>
          <FormRow look="expand" type="password" placeholder={t("settings.account.secrets.passphrase")} autoComplete="current-password" value={phrase} onChange={(v) => (setPhrase(v), setTried(false), setSyncError(null))} tidy={(v) => v} submit={t("settings.account.secrets.unlock")} pending={busy} pendingLabel={t("settings.account.secrets.unlocking")} error={!busy && (syncError || (tried && t("settings.account.secrets.wrongPassphrase")))} onSubmit={(v) => void change(() => (unlockSecrets(profileId, v), setTried(true)))} />
          {!confirming ? (
            <div className="settings-expand-form">
              <Button variant="danger" onClick={() => setConfirming(true)} disabled={busy}>{t("settings.account.secrets.resetBtn")}</Button>
            </div>
          ) : (
            <>
              <p className="settings-expand-text">{t("settings.account.secrets.resetConfirm")}</p>
              <div className="settings-expand-form">
                <Button variant="danger" onClick={() => void change(() => (resetSecrets(profileId), setTried(false)))} disabled={busy}>{t("common.reset")}</Button>
                <Button onClick={() => setConfirming(false)} disabled={busy}>{t("common.cancel")}</Button>
              </div>
            </>
          )}
        </>
      ) : (
        <>
          <p className="settings-expand-text">
            {state === "plain" ? t("settings.account.secrets.plainExplain") : t("settings.account.secrets.changeExplain")}
          </p>
          <FormRow look="expand" type="password" placeholder={state === "plain" ? t("settings.account.secrets.passphrase") : t("settings.account.secrets.newPassphrase")} autoComplete="new-password" value={phrase} onChange={(v) => (setPhrase(v), setSyncError(null))} tidy={(v) => v} submit={state === "plain" ? t("settings.account.secrets.set") : t("settings.account.secrets.change")} pending={busy} pendingLabel={t("settings.account.secrets.encrypting")} error={!busy && syncError} onSubmit={(v) => void change(() => setSecretsPassphrase(profileId, v))} />
        </>
      )}
      {state === "sealed" && !confirming && <div className="settings-expand-form"><Button variant="danger" onClick={() => setConfirming(true)} disabled={busy}>{t("settings.account.secrets.removeBtn")}</Button></div>}
      {state === "sealed" && confirming && (
        <>
          <p className="settings-expand-text">{t("settings.account.secrets.removeConfirm")}</p>
          <div className="settings-expand-form">
            <Button variant="danger" onClick={() => void change(() => removeSecretsPassphrase(profileId))} disabled={busy}>{t("common.remove")}</Button>
            <Button onClick={() => setConfirming(false)} disabled={busy}>{t("common.cancel")}</Button>
          </div>
        </>
      )}
    </ExpandRow>
  );
}

function TvSignInRow(props: Expandable) {
  const t = useT();
  const account = useAccount();
  const [code, setCode] = useState("");
  const [asking, setAsking] = useState<{ code: string; device: string } | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const look = useMutation({ mutationFn: async (typed: string) => ({ code: typed, device: await account.tvSignIn.look(typed) }), onSuccess: (found) => (setAsking(found), setDone(null)) });
  const answer = useMutation({
    mutationFn: async (approve: boolean) => {
      if (approve && !(await guardAccountManage(account))) return null;
      if (asking) await account.tvSignIn.answer(asking.code, approve);
      return approve;
    },
    onSuccess: (approve) => {
      if (approve === null) return;
      setDone(approve ? t("settings.account.tvSignIn.approved", { device: asking?.device ?? "" }) : t("settings.account.tvSignIn.denied"));
      setAsking(null);
      setCode("");
    },
  });
  useLinkedTvCode((linked) => { if (!props.open) props.onToggle(); setAsking(null); setDone(null); setCode(formatTvCode(linked)); look.mutate(linked); });
  const typedWrong = code.replace(/[^A-Za-z0-9]/g, "").length >= 8 && !isTvCode(code);
  return (
    <ExpandRow data-setting="tv-sign-in" icon={Tv} title={t("settings.account.tvSignIn.title")} {...props}>
      {!asking ? (
        <>
          <p className="settings-expand-text">{t("settings.account.tvSignIn.instructions")}</p>
          <FormRow look="expand" aria-label={t("settings.account.tvSignIn.codeAria")} placeholder="ABCD-EFGH" autoComplete="off" autoCapitalize="characters" maxLength={12} value={code} onChange={(v) => (setCode(formatTvCode(v)), look.reset(), setDone(null))} tidy={(v) => (isTvCode(v) ? v : "")} submit={t("common.continue")} pending={look.isPending} pendingLabel={t("settings.account.security.checking")} error={(typedWrong && t("settings.account.tvSignIn.invalidCode")) || (look.isError && errorMessage(look.error))} onSubmit={(v) => look.mutate(v)} />
        </>
      ) : (
        <>
          <p className="settings-expand-text"><strong>{t("settings.account.tvSignIn.confirmTitle", { device: asking.device })}</strong> {t("settings.account.tvSignIn.confirmBody")}</p>
          <div className="settings-expand-form">
            <Button variant="primary" onClick={() => answer.mutate(true)} disabled={answer.isPending}>{t("settings.account.tvSignIn.approve")}</Button>
            <Button onClick={() => answer.mutate(false)} disabled={answer.isPending}>{t("settings.account.tvSignIn.deny")}</Button>
          </div>
          {answer.isError && <p className="settings-error">{errorMessage(answer.error)}</p>}
        </>
      )}
      {done && <p className="settings-expand-text" role="status">{done}</p>}
    </ExpandRow>
  );
}

function DeleteAccountRow(props: Expandable) {
  const t = useT();
  const account = useAccount();
  const [typed, setTyped] = useState("");
  const remove = useMutation({
    mutationFn: async () => {
      if (!(await guardAccountManage(account))) return;
      await account.deleteAccount();
    },
  });
  const confirmWord = t("settings.account.delete.confirmWord");
  const promptParts = t("settings.account.delete.confirmPrompt", { word: "\0" }).split("\0");
  const normalized = typed.trim().toLowerCase();
  const matched = normalized === confirmWord.toLowerCase() || normalized === "delete";
  return (
    <ExpandRow data-setting="deleteAccount" icon={Trash} title={t("account.deleteAccount")} caption={t("settings.account.delete.caption")} {...props}>
      <p className="settings-expand-text">
        {promptParts.map((part, i) => (
          <Fragment key={i}>
            {part}
            {i < promptParts.length - 1 && <strong>{confirmWord}</strong>}
          </Fragment>
        ))}
      </p>
      <div className="settings-expand-form">
        <TextField value={typed} onChange={setTyped} placeholder={confirmWord} />
        <Button variant="danger" disabled={!matched || remove.isPending} onClick={() => remove.mutate()}>{t("settings.account.delete.button")}</Button>
      </div>
      {remove.isError && <p className="settings-error">{errorMessage(remove.error)}</p>}
    </ExpandRow>
  );
}
