import { useEffect, useRef, useState, type FormEvent } from "react";
import { AccountError } from "../../lib/account/backend";
import type { Reauth } from "../../lib/account/unlock";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { Captcha } from "../../screens/account/Captcha";
import { Button } from "../ui/Button";
import { TextField } from "../ui/TextField";

export function AccountCheck({ reauth, onDone }: { reauth: Reauth; onDone: () => void }) {
  const t = useT();
  const [sent, setSent] = useState(false);
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [captcha, setCaptcha] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const aliveRef = useRef(true);
  useEffect(() => {
    aliveRef.current = true;
    return () => { aliveRef.current = false; };
  }, []);

  const run = async (fn: () => Promise<void>, after: () => void) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await fn();
      if (!aliveRef.current) return;
      after();
    } catch (e) {
      if (!aliveRef.current) return;
      if (e instanceof AccountError && e.code === "captcha_needed") setCaptcha((n) => n + 1);
      else setError(errorMessage(e));
    } finally {
      if (aliveRef.current) setBusy(false);
    }
  };
  const send = (token?: string) => run(() => reauth.start(token), () => (setSent(true), setCaptcha(0)));
  const confirm = (e: FormEvent) => {
    e.preventDefault();
    if (code.trim()) void run(() => reauth.verify(code.trim()), onDone);
  };

  return (
    <div className="pin-account">
      {!sent ? (
        <>
          <p className="pin-text">{t("profile.pin.accountCheckPrompt", { email: reauth.email })}</p>
          {captcha > 0 && <Captcha key={captcha} onToken={(tok) => void send(tok)} />}
          <Button variant="accent" size="block" busy={busy} disabled={busy} onClick={() => void send()}>{t("profile.pin.sendCode")}</Button>
        </>
      ) : (
        <form onSubmit={confirm} className="pin-account-form">
          <p className="pin-text">{t("profile.pin.enterCodeSentTo", { email: reauth.email })}</p>
          <TextField look="block" value={code} onChange={setCode} aria-label={t("profile.pin.codeFromEmailAria")} placeholder={t("profile.pin.codePlaceholder")} inputMode="numeric" autoComplete="one-time-code" autoFocus />
          <Button variant="accent" size="block" type="submit" busy={busy} disabled={busy || !code.trim()}>{t("common.confirm")}</Button>
        </form>
      )}
      {error && <p className="pin-error" role="alert">{error}</p>}
    </div>
  );
}
