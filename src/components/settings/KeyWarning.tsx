import { useContext, useState, type ReactNode } from "react";
import { AccountContext, setSecretsPassphrase, sync, useSecretsState } from "../../lib/account";
import { useT } from "../../lib/i18n";
import { useFormFactor } from "../../lib/ui";
import { Button } from "../ui/Button";
import { TextField } from "../ui/TextField";
import { FamilyTray, FamilyWarningIcon } from "./FamilyTray";
import { FormRow } from "./rows";
import { showWhereStored } from "./secretsNote";

export type KeyKind = "key" | "keys" | "link";

const HEADLINE_KEYS = {
  key: "settings.account.keyWarn.headlineKey",
  keys: "settings.account.keyWarn.headlineKeys",
  link: "settings.account.keyWarn.headlineLink",
} as const;
const TRAY_TITLE_KEYS = {
  key: "settings.account.keyWarn.titleKey",
  keys: "settings.account.keyWarn.titleKeys",
  link: "settings.account.keyWarn.titleLink",
} as const;

export function useSecretsPlain(): boolean {
  const account = useContext(AccountContext);
  const profileId = account?.status === "ready" ? account.profile?.id : null;
  const state = useSecretsState(profileId);
  return !!profileId && state === "plain";
}

export function useKeyGate(): { guard: (kind: KeyKind | null, save: () => void) => void; warning: ReactNode } {
  const account = useContext(AccountContext);
  const plain = useSecretsPlain();
  const [asking, setAsking] = useState<{ kind: KeyKind; save: () => void } | null>(null);
  const guard = (kind: KeyKind | null, save: () => void) => (kind && plain ? setAsking({ kind, save }) : (setAsking(null), save()));
  const profileId = account?.status === "ready" ? account.profile?.id : undefined;
  const warning = asking && profileId ? (
    <KeyWarning
      kind={asking.kind}
      onPassphrase={(phrase) => { setSecretsPassphrase(profileId, phrase); setAsking(null); asking.save(); void sync.flush().catch(() => {}); }}
      onSave={() => { setAsking(null); asking.save(); }}
      onCancel={() => setAsking(null)}
    />
  ) : null;
  return { guard, warning };
}

function KeyWarning({ kind, onPassphrase, onSave, onCancel }: { kind: KeyKind; onPassphrase: (phrase: string) => void; onSave: () => void; onCancel: () => void }) {
  const t = useT();
  const phone = useFormFactor().form === "phone";
  const [typing, setTyping] = useState(false);
  const [dir, setDir] = useState<"forward" | "back">("forward");
  const [phrase, setPhrase] = useState("");
  const headline = t(HEADLINE_KEYS[kind]);
  const passphraseNote = t("settings.account.keyWarn.passphraseNote");
  const passphraseLabel = t("settings.account.secrets.passphrase");
  const setPassphraseLabel = t("settings.account.exposed.setPassphrase");

  if (phone) {
    return (
      <FamilyTray open onClose={onCancel} title={typing ? setPassphraseLabel : t(TRAY_TITLE_KEYS[kind])} heroIcon={typing ? undefined : <FamilyWarningIcon size={36} className="ft-warn-ico" />} stepKey={typing ? "passphrase" : `warn-${kind}`} direction={dir} onBack={typing ? () => { setDir("back"); setTyping(false); } : undefined}>
        {typing ? (
          <form className="ft-input-form" onSubmit={(e) => { e.preventDefault(); if (phrase) onPassphrase(phrase); }}>
            <p className="ft-desc">{passphraseNote}</p>
            <TextField type="password" placeholder={passphraseLabel} aria-label={passphraseLabel} autoComplete="new-password" autoFocus value={phrase} onChange={setPhrase} />
            <div className="ft-actions"><button type="submit" className="ft-pill ft-pill-cta" disabled={!phrase}>{t("settings.account.keyWarn.setAndSave")}</button></div>
          </form>
        ) : (
          <div className="ft-key-warn" role="alert" data-kind={kind}>
            <p className="ft-desc">{headline} {t("settings.account.keyWarn.bodySuffixPhone")} <button type="button" className="ft-inline-link" onClick={showWhereStored}>{t("settings.account.keyWarn.whereStored")}</button></p>
            <div className="ft-key-warn-actions">
              <button type="button" className="ft-pill ft-pill-cta" onClick={() => { setDir("forward"); setTyping(true); }}>{setPassphraseLabel}</button>
              <div className="ft-actions">
                <button type="button" className="ft-pill ft-pill-secondary" onClick={onCancel}>{t("common.cancel")}</button>
                <button type="button" className="ft-pill ft-pill-danger" onClick={onSave}>{t("settings.account.keyWarn.saveAnyway")}</button>
              </div>
            </div>
          </div>
        )}
      </FamilyTray>
    );
  }

  return (
    <div className="settings-key-warning" role="alert" data-kind={kind}>
      <p className="settings-expand-text"><strong>{headline}</strong> {t("settings.account.keyWarn.bodySuffix")}</p>
      {typing ? (
        <>
          <p className="settings-expand-text">{passphraseNote}</p>
          <FormRow look="expand" type="password" placeholder={passphraseLabel} aria-label={passphraseLabel} autoComplete="new-password" autoFocus value={phrase} onChange={setPhrase} tidy={(v) => v} submit={t("settings.account.keyWarn.setAndSave")} onSubmit={onPassphrase} />
          <div className="settings-expand-form"><Button onClick={() => setTyping(false)}>{t("settings.account.keyWarn.back")}</Button></div>
        </>
      ) : (
        <div className="settings-expand-form">
          <Button variant="primary" onClick={() => setTyping(true)}>{setPassphraseLabel}</Button>
          <Button onClick={onSave}>{t("settings.account.keyWarn.saveAnyway")}</Button>
          <Button variant="plain" onClick={onCancel}>{t("common.cancel")}</Button>
        </div>
      )}
      <p className="settings-expand-text"><button type="button" className="settings-link" onClick={showWhereStored}>{t("settings.account.keyWarn.whereStored")}</button></p>
    </div>
  );
}
