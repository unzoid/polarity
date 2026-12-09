import { Fragment, useEffect, useRef, useState } from "react";
import { api } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { Button } from "../ui/Button";

export interface ShownCode {
  userCode: string;
  verificationUrl: string;
  openUrl?: string;
}

export type SignInEnd<Why extends string> = { linked: true } | { linked: false; why: Why };

type Step<Code, Why extends string> =
  | { at: "idle" }
  | { at: "asking" }
  | { at: "code"; code: Code }
  | { at: "linking" }
  | { at: "failed"; why: Why | "unreachable" };

export interface DeviceCodeSignInProps<Code extends ShownCode, Why extends string> {
  service: string;
  intro: string;
  start: () => Promise<Code>;
  finish: (code: Code, signal: AbortSignal, linking: () => void) => Promise<SignInEnd<Why>>;
  why: Record<Why, string> & Partial<Record<"unreachable", string>>;
}

export function DeviceCodeSignIn<Code extends ShownCode, Why extends string>({ service, intro, start, finish, why }: DeviceCodeSignInProps<Code, Why>) {
  const t = useT();
  const [step, setStep] = useState<Step<Code, Why>>({ at: "idle" });
  const abort = useRef<AbortController | null>(null);
  useEffect(() => () => abort.current?.abort(), []);

  const go = async () => {
    abort.current?.abort();
    const controller = new AbortController();
    abort.current = controller;
    setStep({ at: "asking" });
    try {
      const code = await start();
      if (controller.signal.aborted) return;
      setStep({ at: "code", code });
      const end = await finish(code, controller.signal, () => !controller.signal.aborted && setStep({ at: "linking" }));
      if (!controller.signal.aborted && !end.linked) setStep({ at: "failed", why: end.why });
    } catch {
      if (!controller.signal.aborted) setStep({ at: "failed", why: "unreachable" });
    }
  };

  const cancel = () => {
    abort.current?.abort();
    setStep({ at: "idle" });
  };

  if (step.at === "code") {
    const { code } = step;
    const displayUrl = code.verificationUrl.replace(/^https:\/\//, "");
    const parts = t("settings.services.deviceCode.instructions", { url: "\u0000url\u0000", service }).split("\u0000url\u0000");
    return (
      <>
        <p className="settings-expand-text">
          {parts.map((part, i) => (
            <Fragment key={i}>
              {part}
              {i < parts.length - 1 && <span className="settings-url">{displayUrl}</span>}
            </Fragment>
          ))}
        </p>
        <p className="device-code" aria-label={t("settings.services.deviceCode.codeAria", { service })}>{code.userCode}</p>
        <div className="settings-expand-form">
          <Button variant="glass" onClick={() => void api.openExternal(code.openUrl ?? code.verificationUrl)}>{t("settings.services.deviceCode.openService", { service })}</Button>
          <Button variant="glass" onClick={cancel}>{t("common.cancel")}</Button>
        </div>
        <p className="settings-expand-text t-caption" role="status">{t("settings.services.deviceCode.waiting", { service })}</p>
      </>
    );
  }

  const failure =
    step.at === "failed"
      ? step.why === "unreachable"
        ? (why.unreachable ?? t("settings.services.deviceCode.unreachable", { service }))
        : why[step.why]
      : null;
  const label =
    step.at === "asking"
      ? t("settings.services.deviceCode.asking")
      : step.at === "linking"
        ? t("settings.services.linking")
        : step.at === "failed"
          ? t("settings.services.deviceCode.getNewCode")
          : t("settings.services.deviceCode.getCode");
  return (
    <>
      <p className="settings-expand-text">{intro}</p>
      <div className="settings-expand-form">
        <Button variant="primary" disabled={step.at === "asking" || step.at === "linking"} onClick={() => void go()}>{label}</Button>
      </div>
      {failure && <p className="settings-expand-text settings-error" role="alert">{failure}</p>}
    </>
  );
}
