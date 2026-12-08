import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Fragment, useEffect, useState, type ReactNode } from "react";
import { deviceLabel, groupSecret, isTwoStepCode, tidyCode, tidyEmail, TWO_STEP_CODE_LENGTH, useAccount, type AccountSecurity, type Authenticator, type AuthenticatorSetup } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { formFactor, isTvDevice, os } from "../../lib/platform";
import { Edit, Key, Lock } from "../icons";
import { guardAccountManage } from "../profileLock/ManageGate";
import { Button } from "../ui/Button";
import { Card, ExpandRow, FormRow, type Expandable } from "./rows";

const authenticatorsKey = (userId: string) => ["account", "authenticators", userId] as const;
const passkeysKey = (userId: string) => ["account", "passkeys", userId] as const;

function renderTokens(text: string, tokens: Record<string, ReactNode>): ReactNode {
  const parts = text.split(/(\u0000[a-zA-Z]+\u0000)/);
  return parts.map((part, i) => {
    if (part.startsWith("\u0000") && part.endsWith("\u0000")) {
      const name = part.slice(1, -1);
      if (name in tokens) return <Fragment key={i}>{tokens[name]}</Fragment>;
    }
    return part;
  });
}

export function AccountSecurityCard({ expand }: { expand: (id: string) => Expandable }) {
  const t = useT();
  const account = useAccount();
  if (!account.security || !account.user) return null;
  const userId = account.user.id;
  return (
    <Card key={userId} title={t("settings.account.security.heading")}>
      <EmailRow security={account.security} email={account.user.email} waiting={account.user.newEmail} {...expand("email")} />
      {account.security.passkeys && <PasskeysRow security={account.security} userId={userId} {...expand("passkeys")} />}
      <TwoStepRow security={account.security} userId={userId} {...expand("two-step")} />
    </Card>
  );
}

function CredentialList({ label, items, disabled, onRemove }: { label: string; items: { id: string; name: string }[]; disabled?: boolean; onRemove: (id: string) => void }) {
  const t = useT();
  if (!items.length) return null;
  return (
    <ul className="settings-expand-text" aria-label={label}>
      {items.map((item) => (
        <li key={item.id}>{item.name} <Button variant="plain" onClick={() => onRemove(item.id)} disabled={disabled}>{t("settings.account.security.removeCredential", { name: item.name })}</Button></li>
      ))}
    </ul>
  );
}

type EmailStage = { to: string; ask: "new" | "current" };

function EmailRow({ security, email, waiting, ...props }: Expandable & { security: AccountSecurity; email: string; waiting?: string }) {
  const t = useT();
  const account = useAccount();
  const [typed, setTyped] = useState("");
  const [code, setCode] = useState("");
  const [stage, setStage] = useState<EmailStage | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [another, setAnother] = useState(false);
  const pending = stage ?? (waiting && !another ? { to: waiting, ask: "new" as const } : null);

  useEffect(() => { if (props.open) void security.refreshUser().catch(() => {}); }, [props.open, security]);

  const change = useMutation({
    mutationFn: async (to: string) => {
      if (!(await guardAccountManage(account))) return null;
      await security.changeEmail(to);
      return to;
    },
    onSuccess: (to) => {
      if (!to) return;
      setStage({ to, ask: "new" });
      setAnother(false);
      setCode("");
      setDone(null);
    },
  });
  const confirm = useMutation({
    mutationFn: async ({ at, to, value }: { at: EmailStage; to: string; value: string }) => {
      if (!(await guardAccountManage(account))) return null;
      return { at, changed: await security.confirmEmailChange(at.ask === "new" ? to : email, to, value) };
    },
    onSuccess: (res) => {
      if (!res) return;
      const { at, changed } = res;
      setCode("");
      if (changed) { setStage(null); setTyped(""); setDone(t("settings.account.security.emailChanged", { email: at.to })); }
      else setStage({ to: at.to, ask: "current" });
    },
  });

  return (
    <ExpandRow data-setting="email" icon={Edit} title={t("settings.account.security.emailTitle")} caption={pending ? t("settings.account.security.emailWaitingCaption", { email: pending.to }) : email} value={pending ? t("settings.account.security.emailWaiting") : t("settings.account.security.changeBtn")} {...props}>
      {!pending ? (
        <>
          <p className="settings-expand-text">{renderTokens(t("settings.account.security.emailIntro", { email: "\u0000email\u0000" }), { email: <strong>{email}</strong> })}</p>
          <FormRow
            look="expand" inputMode="email" aria-label={t("settings.account.security.emailNewPlaceholder")} placeholder={t("settings.account.security.emailNewPlaceholder")} autoComplete="email"
            value={typed} onChange={(v) => (setTyped(v), setProblem(null), change.reset())} submit={t("settings.account.secrets.change")} pending={change.isPending} pendingLabel={t("settings.account.security.sending")}
            error={problem ?? (change.isError && errorMessage(change.error))}
            onSubmit={(v) => {
              const to = tidyEmail(v);
              if (!to) return setProblem(t("settings.account.security.emailInvalid"));
              if (to === email.toLowerCase()) return setProblem(t("settings.account.security.emailAlready"));
              setProblem(null);
              change.mutate(to);
            }}
          />
        </>
      ) : (
        <>
          <p className="settings-expand-text" role="status">
            {pending.ask === "new"
              ? renderTokens(t("settings.account.security.emailCheckNew", { newEmail: "\u0000newEmail\u0000", currentEmail: "\u0000currentEmail\u0000" }), { newEmail: <strong>{pending.to}</strong>, currentEmail: <strong>{email}</strong> })
              : renderTokens(t("settings.account.security.emailCheckCurrent", { newEmail: "\u0000newEmail\u0000", currentEmail: "\u0000currentEmail\u0000" }), { newEmail: <strong>{pending.to}</strong>, currentEmail: <strong>{email}</strong> })}
          </p>
          <FormRow look="expand" aria-label={t("settings.account.security.codeSentAria", { email: pending.ask === "new" ? pending.to : email })} placeholder={t("settings.account.security.codePlaceholder")} inputMode="numeric" autoComplete="one-time-code" maxLength={10} value={code} onChange={(v) => (setCode(v.replace(/\D/g, "")), confirm.reset())} submit={t("common.confirm")} pending={confirm.isPending} pendingLabel={t("settings.account.security.confirming")} error={confirm.isError && errorMessage(confirm.error)} onSubmit={(v) => confirm.mutate({ at: pending, to: pending.to, value: v })} />
          <div className="settings-expand-form">
            <Button onClick={() => change.mutate(pending.to)} disabled={change.isPending}>{t("settings.account.security.resendCode")}</Button>
            <Button variant="plain" onClick={() => (setStage(null), setAnother(true), setCode(""), change.reset(), confirm.reset(), setTyped(""))}>{t("settings.account.security.useAnotherEmail")}</Button>
          </div>
          {change.isError && <p className="settings-error">{errorMessage(change.error)}</p>}
        </>
      )}
      {done && <p className="settings-expand-text" role="status">{done}</p>}
    </ExpandRow>
  );
}

function PasskeysRow({ security, userId, ...props }: Expandable & { security: AccountSecurity; userId: string }) {
  const t = useT();
  const account = useAccount();
  const qc = useQueryClient();
  const queryKey = passkeysKey(userId);
  const list = useQuery({ queryKey, queryFn: () => security.passkeys!() });
  const passkeys = list.data ?? [];
  const [done, setDone] = useState<string | null>(null);
  const add = useMutation({
    mutationFn: async () => {
      if (!(await guardAccountManage(account))) return false;
      await security.addPasskey!(deviceLabel(os, formFactor().form, isTvDevice));
      return true;
    },
    onSuccess: (ok) => { if (!ok) return; setDone(t("settings.account.security.passkeyAdded")); void qc.invalidateQueries({ queryKey }); },
  });
  const remove = useMutation({
    mutationFn: async (id: string) => {
      if (!(await guardAccountManage(account))) return false;
      await security.removePasskey!(id);
      return true;
    },
    onSuccess: (ok) => { if (!ok) return; setDone(t("settings.account.security.passkeyRemoved")); void qc.invalidateQueries({ queryKey }); },
  });
  const addError = add.isError && (!(add.error instanceof Error) || !("code" in add.error) || add.error.code !== "cancelled");

  return (
    <ExpandRow data-setting="passkeys" icon={Key} title={t("settings.account.security.passkeysTitle")} caption={t("settings.account.security.passkeysCaption")} value={list.isSuccess ? (passkeys.length ? t("settings.account.security.passkeysSaved", { count: passkeys.length }) : t("common.none")) : undefined} {...props}>
      {list.isError && <p className="settings-error">{errorMessage(list.error)}</p>}
      {list.isSuccess && (
        <>
          <p className="settings-expand-text">{passkeys.length ? t("settings.account.security.passkeysExisting") : t("settings.account.security.passkeysEmpty")}</p>
          <CredentialList label={t("settings.account.security.passkeysTitle")} items={passkeys} disabled={remove.isPending} onRemove={(id) => (setDone(null), remove.mutate(id))} />
          {security.passkeysSupported ? (
            <div className="settings-expand-form"><Button variant="primary" onClick={() => (setDone(null), add.mutate())} disabled={add.isPending}>{add.isPending ? t("settings.account.security.passkeysWaiting") : t("settings.account.security.addPasskey")}</Button></div>
          ) : (
            <p className="settings-expand-text">{t("settings.account.security.passkeysUnsupported")}</p>
          )}
          {addError && <p className="settings-error">{errorMessage(add.error)}</p>}
          {remove.isError && <p className="settings-error">{errorMessage(remove.error)}</p>}
        </>
      )}
      {done && <p className="settings-expand-text" role="status">{done}</p>}
    </ExpandRow>
  );
}

type TwoStepAction = { kind: "add" } | { kind: "remove"; ids: string[]; all: boolean };

function TwoStepRow({ security, userId, ...props }: Expandable & { security: AccountSecurity; userId: string }) {
  const t = useT();
  const account = useAccount();
  const qc = useQueryClient();
  const queryKey = authenticatorsKey(userId);
  const list = useQuery({ queryKey, queryFn: () => security.authenticators() });
  const authenticators = list.data ?? [];
  const on = authenticators.length > 0;
  const [action, setAction] = useState<TwoStepAction | null>(null);
  const [setup, setSetup] = useState<AuthenticatorSetup | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const refresh = () => qc.invalidateQueries({ queryKey });

  const start = useMutation({
    mutationFn: async (proof?: { id: string; code: string }) => {
      if (!(await guardAccountManage(account))) return null;
      return security.addAuthenticator(proof);
    },
    onSuccess: (s) => { if (!s) return; setSetup(s); setAction(null); setDone(null); },
  });
  const confirm = useMutation({
    mutationFn: async ({ id, code }: { id: string; code: string }) => {
      if (!(await guardAccountManage(account))) return false;
      await security.confirmAuthenticator(id, code);
      return true;
    },
    onSuccess: (ok) => { if (!ok) return; setSetup(null); setDone(on ? t("settings.account.security.backupAdded") : t("settings.account.security.twoStepOn")); void refresh(); },
  });
  const remove = useMutation({
    mutationFn: async ({ ids, proof }: { ids: string[]; proof: { id: string; code: string }; all: boolean }) => {
      if (!(await guardAccountManage(account))) return false;
      await security.removeAuthenticators(ids, proof);
      return true;
    },
    onSuccess: (ok, { all }) => { if (!ok) return; setAction(null); setDone(all ? t("settings.account.security.twoStepOff") : t("settings.account.security.authRemoved")); void refresh(); },
  });

  return (
    <ExpandRow data-setting="two-step" icon={Lock} title={t("settings.account.security.twoStepTitle")} caption={t("settings.account.security.twoStepCaption")} value={list.isSuccess ? (on ? t("common.on") : t("common.off")) : undefined} {...props}>
      {list.isError && <p className="settings-error">{errorMessage(list.error)}</p>}
      {list.isSuccess && !setup && !action && (
        <>
          <p className="settings-expand-text">{on ? t("settings.account.security.twoStepIntroOn") : t("settings.account.security.twoStepIntroOff", { digits: TWO_STEP_CODE_LENGTH })}</p>
          <CredentialList label={t("settings.account.security.authenticatorsLabel")} items={authenticators} onRemove={(id) => (setAction({ kind: "remove", ids: [id], all: authenticators.length === 1 }), setDone(null))} />
          <p className="settings-expand-text">
            {on ? t("settings.account.security.twoStepRecoveryOn") : t("settings.account.security.twoStepRecoveryOff")}
          </p>
          <div className="settings-expand-form">
            {on ? (
              <>
                <Button variant="primary" onClick={() => (setAction({ kind: "add" }), setDone(null))}>{t("settings.account.security.addBackupAuth")}</Button>
                <Button variant="danger" onClick={() => (setAction({ kind: "remove", ids: authenticators.map((a) => a.id), all: true }), setDone(null))}>{t("settings.account.security.turnOff")}</Button>
              </>
            ) : (
              <Button variant="primary" onClick={() => start.mutate(undefined)} disabled={start.isPending}>{start.isPending ? t("settings.account.security.starting") : t("settings.account.security.turnOn")}</Button>
            )}
          </div>
          {start.isError && <p className="settings-error">{errorMessage(start.error)}</p>}
        </>
      )}

      {action && (
        <ProveCode
          authenticators={authenticators}
          lead={action.kind === "add" ? t("settings.account.security.twoStepProveAdd") : action.all ? t("settings.account.security.twoStepProveRemoveAll") : t("settings.account.security.twoStepProveRemoveOne")}
          submit={action.kind === "add" ? t("common.continue") : action.all ? t("settings.account.security.turnOff") : t("common.remove")}
          pending={start.isPending || remove.isPending}
          error={(start.isError && errorMessage(start.error)) || (remove.isError && errorMessage(remove.error)) || null}
          onProof={(proof) => (action.kind === "add" ? start.mutate(proof) : remove.mutate({ ids: action.ids, proof, all: action.all }))}
          onCancel={() => (setAction(null), start.reset(), remove.reset())}
        />
      )}

      {setup && (
        <>
          <p className="settings-expand-text">{t("settings.account.security.twoStepScan", { digits: TWO_STEP_CODE_LENGTH })}</p>
          {setup.qr ? <img className="settings-qr" src={setup.qr} alt={t("settings.account.security.qrAlt")} draggable={false} /> : <p className="settings-expand-text">{t("settings.account.security.qrUnavailable")}</p>}
          <p className="settings-expand-text">{renderTokens(t("settings.account.security.twoStepKeyLabel", { secret: "\u0000secret\u0000" }), { secret: <code className="settings-secret">{groupSecret(setup.secret)}</code> })}</p>
          {!on && <p className="settings-expand-text">{t("settings.account.security.twoStepOtherDevices")}</p>}
          <CodeForm label={t("settings.account.security.authCodeLabel")} submit={t("common.confirm")} pending={confirm.isPending} error={confirm.isError ? errorMessage(confirm.error) : null} onReset={() => confirm.reset()} onCode={(code) => confirm.mutate({ id: setup.id, code })} />
          <div className="settings-expand-form"><Button variant="plain" onClick={() => { void security.cancelAuthenticator(setup.id).catch(() => {}); setSetup(null); confirm.reset(); }}>{t("common.cancel")}</Button></div>
        </>
      )}

      {done && <p className="settings-expand-text" role="status">{done}</p>}
    </ExpandRow>
  );
}

function ProveCode({ authenticators, lead, submit, pending, error, onProof, onCancel }: {
  authenticators: Authenticator[]; lead: string; submit: string; pending: boolean; error: string | null; onProof: (proof: { id: string; code: string }) => void; onCancel: () => void;
}) {
  const t = useT();
  const [from, setFrom] = useState(authenticators[0]?.id ?? "");
  return (
    <>
      <p className="settings-expand-text">{lead}</p>
      {authenticators.length > 1 && (
        <div className="settings-expand-form" role="group" aria-label={t("settings.account.security.codeFrom")}>
          {authenticators.map((a) => <Button key={a.id} variant={a.id === from ? "primary" : "plain"} aria-pressed={a.id === from} onClick={() => setFrom(a.id)}>{a.name}</Button>)}
        </div>
      )}
      <CodeForm label={t("settings.account.security.authCodeLabel")} submit={submit} pending={pending} error={error} onCode={(code) => onProof({ id: from, code })} />
      <div className="settings-expand-form"><Button variant="plain" onClick={onCancel}>{t("common.cancel")}</Button></div>
    </>
  );
}

function CodeForm({ label, submit, pending, error, onCode, onReset }: { label: string; submit: string; pending: boolean; error: string | null; onCode: (code: string) => void; onReset?: () => void }) {
  const t = useT();
  const [code, setCode] = useState("");
  const [short, setShort] = useState(false);
  return (
    <FormRow
      look="expand" aria-label={label} placeholder="123456" inputMode="numeric" autoComplete="one-time-code" maxLength={TWO_STEP_CODE_LENGTH}
      value={code} onChange={(v) => (setCode(tidyCode(v)), setShort(false), onReset?.())} tidy={tidyCode}
      submit={submit} pending={pending} pendingLabel={t("settings.account.security.checking")} error={(short && t("settings.account.security.enterDigits", { digits: TWO_STEP_CODE_LENGTH })) || error}
      onSubmit={(v) => (isTwoStepCode(v) ? (onCode(v), setCode("")) : setShort(true))}
    />
  );
}
