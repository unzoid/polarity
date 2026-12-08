import { useMutation, useQuery } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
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
import { keys, useAddons, useSettings } from "../../lib/net";
import { os } from "../../lib/platform";
import { useSettingsOverlay } from "../../lib/settings";

export function AccountPage() {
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
        <ActionRow title="Not signed in" caption="Sign in to sync profiles, library, history and settings." label="Sign In" variant="primary" onClick={account.showSignIn} />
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
      <Card><ActionRow title="Email" caption={account.user?.email} label="Sign Out" onClick={() => void account.signOut()} /></Card>
      <AccountSecurityCard expand={expand} />
      <Card><TvSignInRow {...expand("tv")} /></Card>
      <Card title="Profiles">
        {account.profiles.map((p) => (
          <div className="settings-row" key={p.id}>
            <Avatar id={p.avatar} style={{ width: 32, borderRadius: 7 }} />
            <RowText title={p.name} caption={p.id === account.profile?.id ? "Current profile" : undefined} />
          </div>
        ))}
        <LinkRow icon={Edit} title="Manage profiles" onClick={() => account.switchProfile("manage")} />
      </Card>
      <Card title="Sync">
        {account.profile && <SecretsRow profileId={account.profile.id} {...expand("secrets")} />}
        <SettingRow id="shareSetup" />
        {settingsProblem === "too_large" && <p className="settings-error">This profile's settings are too large to sync. Add-on links take the most room: remove some to sync again.</p>}
        {settingsProblem === "not_set_up" && <p className="settings-error">Settings and addons can't sync: the account server isn't set up for them yet. They stay on this device; your library and history still sync.</p>}
      </Card>
      <FriendsSettings />
      <CopySetup />
      <StremioImport />
      <LetterboxdImport />
      <PolarityExport />
      <Card title="Danger Zone"><DeleteAccountRow {...expand("delete")} /></Card>
    </>
  );
}

function ExposedNotice({ profileId, onPassphrase }: { profileId: string; onPassphrase: () => void }) {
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
  const what = [k && (k === 1 ? "an API key" : `${k} API keys`), l && `${l === 1 ? "an add-on link" : `${l} add-on links`} with a key in it`].filter(Boolean).join(" and ");
  const one = exposed.length === 1;
  return (
    <section className="settings-group">
      <h2 className="settings-group-title">Keys Stored Unencrypted</h2>
      <div className="settings-key-warning" role="status" data-kind="notice">
        <p className="settings-expand-text">
          This profile has {what}. {one ? "It syncs" : "They sync"} to your account unencrypted: anyone with access to the account server could read {one ? "it" : "them"}, and use what {one ? "it opens" : "they open"}. Set a passphrase to encrypt {one ? "it" : "them"}.
        </p>
        <div className="settings-expand-form">
          <Button variant="primary" onClick={onPassphrase}>Set a Passphrase</Button>
          <Button variant="plain" onClick={() => (dismissNotice(profileId, exposed), setDismissed((n) => n + 1))}>Dismiss</Button>
        </div>
      </div>
    </section>
  );
}

function SecretsRow({ profileId, ...props }: Expandable & { profileId: string }) {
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
    <ExpandRow setting="secrets" icon={Lock} title="API keys and addons" caption={state === "locked" ? "Encrypted with a passphrase this device doesn't have" : "Synced to your account"} value={state === "plain" ? "Not encrypted" : state === "sealed" ? "Encrypted" : "Locked"} {...props}>
      <p className="settings-expand-text">{note}</p>
      <dl className="settings-where">
        <dt>On the account server</dt>
        <dd>{state === "plain" ? "Your API keys and add-on links as you typed them: protected by your sign-in, but readable by anyone with access to the server." : "Your API keys and add-on links, encrypted with your passphrase. The server can't read them."}</dd>
        <dt>On this device</dt>
        <dd>{place && deviceStoreText(place, os)}</dd>
      </dl>
      {state === "locked" ? (
        <>
          <FormRow look="expand" type="password" placeholder="Passphrase" autoComplete="current-password" value={phrase} onChange={(v) => (setPhrase(v), setTried(false), setSyncError(null))} tidy={(v) => v} submit="Unlock" pending={busy} pendingLabel="Unlocking…" error={!busy && (syncError || (tried && "That passphrase doesn't open them."))} onSubmit={(v) => void change(() => (unlockSecrets(profileId, v), setTried(true)))} />
          {!confirming ? (
            <div className="settings-expand-form">
              <Button variant="danger" onClick={() => setConfirming(true)} disabled={busy}>Reset Encrypted Keys &amp; Add-ons</Button>
            </div>
          ) : (
            <>
              <p className="settings-expand-text">Forgot your passphrase? This replaces the locked keys and add-ons on your account with what&apos;s on this device. Any keys or add-ons that were only stored encrypted will need to be entered again.</p>
              <div className="settings-expand-form">
                <Button variant="danger" onClick={() => void change(() => (resetSecrets(profileId), setTried(false)))} disabled={busy}>Reset</Button>
                <Button onClick={() => setConfirming(false)} disabled={busy}>Cancel</Button>
              </div>
            </>
          )}
        </>
      ) : (
        <>
          <p className="settings-expand-text">
            {state === "plain"
              ? "With a passphrase, the server holds them encrypted. Each of your devices asks for it once; nobody can get it back if it's forgotten, and then you'd enter your keys and addons again."
              : "Type a new passphrase to change it; your other devices then ask for the new one."}
          </p>
          <FormRow look="expand" type="password" placeholder={state === "plain" ? "Passphrase" : "New passphrase"} autoComplete="new-password" value={phrase} onChange={(v) => (setPhrase(v), setSyncError(null))} tidy={(v) => v} submit={state === "plain" ? "Set" : "Change"} pending={busy} pendingLabel="Encrypting…" error={!busy && syncError} onSubmit={(v) => void change(() => setSecretsPassphrase(profileId, v))} />
        </>
      )}
      {state === "sealed" && !confirming && <div className="settings-expand-form"><Button variant="danger" onClick={() => setConfirming(true)} disabled={busy}>Remove Passphrase</Button></div>}
      {state === "sealed" && confirming && (
        <>
          <p className="settings-expand-text">Your API keys and addons will be stored readable on the server again, for every device on this account.</p>
          <div className="settings-expand-form">
            <Button variant="danger" onClick={() => void change(() => removeSecretsPassphrase(profileId))} disabled={busy}>Remove</Button>
            <Button onClick={() => setConfirming(false)} disabled={busy}>Cancel</Button>
          </div>
        </>
      )}
    </ExpandRow>
  );
}

function TvSignInRow(props: Expandable) {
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
      setDone(approve ? `${asking?.device} is signing in. Pick a profile there.` : "Denied. That device stays signed out.");
      setAsking(null);
      setCode("");
    },
  });
  useLinkedTvCode((linked) => { if (!props.open) props.onToggle(); setAsking(null); setDone(null); setCode(formatTvCode(linked)); look.mutate(linked); });
  const typedWrong = code.replace(/[^A-Za-z0-9]/g, "").length >= 8 && !isTvCode(code);
  return (
    <ExpandRow setting="tv-sign-in" icon={Tv} title="Sign in a TV" {...props}>
      {!asking ? (
        <>
          <p className="settings-expand-text">On the TV, choose “Sign in with your phone” (on a computer or phone, “Sign in with another device”), then enter the code it shows.</p>
          <FormRow look="expand" aria-label="Code from the TV" placeholder="ABCD-EFGH" autoComplete="off" autoCapitalize="characters" maxLength={12} value={code} onChange={(v) => (setCode(formatTvCode(v)), look.reset(), setDone(null))} tidy={(v) => (isTvCode(v) ? v : "")} submit="Continue" pending={look.isPending} pendingLabel="Checking…" error={(typedWrong && "That isn't a code from the TV. Check it and try again.") || (look.isError && errorMessage(look.error))} onSubmit={(v) => look.mutate(v)} />
        </>
      ) : (
        <>
          <p className="settings-expand-text"><strong>Sign in on {asking.device}?</strong> It will be signed in to this account, with all its profiles. Only approve a device that's in front of you.</p>
          <div className="settings-expand-form">
            <Button variant="primary" onClick={() => answer.mutate(true)} disabled={answer.isPending}>Approve</Button>
            <Button onClick={() => answer.mutate(false)} disabled={answer.isPending}>Deny</Button>
          </div>
          {answer.isError && <p className="settings-error">{errorMessage(answer.error)}</p>}
        </>
      )}
      {done && <p className="settings-expand-text" role="status">{done}</p>}
    </ExpandRow>
  );
}

function DeleteAccountRow(props: Expandable) {
  const account = useAccount();
  const [typed, setTyped] = useState("");
  const remove = useMutation({
    mutationFn: async () => {
      if (!(await guardAccountManage(account))) return;
      await account.deleteAccount();
    },
  });
  return (
    <ExpandRow icon={Trash} title="Delete account" caption="Removes all profiles and synced data" {...props}>
      <p className="settings-expand-text">This can't be undone. Type <strong>delete</strong> to confirm.</p>
      <div className="settings-expand-form">
        <TextField value={typed} onChange={setTyped} placeholder="delete" />
        <Button variant="danger" disabled={typed.trim().toLowerCase() !== "delete" || remove.isPending} onClick={() => remove.mutate()}>Delete Account</Button>
      </div>
      {remove.isError && <p className="settings-error">{errorMessage(remove.error)}</p>}
    </ExpandRow>
  );
}
