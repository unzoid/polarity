import { useEffect, useRef, useState } from "react";
import { CAPTCHA_SITE_KEY, loadTurnstile } from "../../lib/account/captcha";
import { errorMessage } from "../../lib/errors";
import { t, useT } from "../../lib/i18n";

/**
 * The check the server asked for before it sends a code (#110; lib/account/captcha.ts): Turnstile's
 * widget, which hands back a one-use token. Mounted only after a `captcha_needed`.
 */
export function Captcha({ onToken }: { onToken: (token: string) => void }) {
  const tr = useT();
  const box = useRef<HTMLDivElement>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const done = useRef(onToken);
  done.current = onToken;

  useEffect(() => {
    if (!CAPTCHA_SITE_KEY) return;
    let id: string | undefined;
    let gone = false;
    loadTurnstile().then(
      (turnstile) => {
        if (gone || !box.current) return;
        id = turnstile.render(box.current, {
          sitekey: CAPTCHA_SITE_KEY!,
          theme: document.documentElement.dataset.scheme === "light" ? "light" : "dark",
          callback: (token) => done.current(token),
          "error-callback": () => setFailed(t("account.auth.captchaFailed")),
          "expired-callback": () => setFailed(t("account.auth.captchaExpired")),
        });
      },
      (e) => !gone && setFailed(errorMessage(e)),
    );
    return () => {
      gone = true;
      if (id) void loadTurnstile().then((turnstile) => turnstile.remove(id!));
    };
  }, []);

  if (!CAPTCHA_SITE_KEY) {
    return (
      <p className="auth-error" role="alert">
        {tr("account.auth.captchaUnsupported")}
      </p>
    );
  }
  return (
    <div className="auth-captcha">
      <div ref={box} />
      {failed && (
        <p className="auth-error" role="alert">
          {failed}
        </p>
      )}
    </div>
  );
}
