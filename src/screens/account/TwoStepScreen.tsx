import { useState } from "react";
import { CodeInput } from "../../components/ui/CodeInput";
import { isTwoStepCode, TWO_STEP_CODE_LENGTH, useAccount } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { AccountShell } from "./AccountShell";
import { ErrorLine, errorCode, SignInFrame, WrongCode } from "./SignInFrame";

export function TwoStepScreen() {
  const t = useT();
  const account = useAccount();
  return (
    <AccountShell plain>
      <SignInFrame step="two-step" badge="lock" lead={{ label: t("account.auth.backToSignIn"), onPress: () => void account.cancelTwoStep() }}>
        <TwoStepBody />
      </SignInFrame>
    </AccountShell>
  );
}

export function TwoStepBody() {
  const t = useT();
  const account = useAccount();
  const authenticators = account.twoStep ?? [];
  const [pick, setPick] = useState(0);
  const [choosing, setChoosing] = useState(false);
  const [code, setCode] = useState("");
  const [refused, setRefused] = useState(0);
  const [wrong, setWrong] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const current = authenticators[Math.min(pick, authenticators.length - 1)];

  const verify = async (value: string) => {
    if (!current || busy) return;
    if (!isTwoStepCode(value)) return setError(t("account.twoStep.enterCodeError", { length: TWO_STEP_CODE_LENGTH }));
    setBusy(true);
    setError(null);
    try {
      await account.verifyTwoStep(current.id, value);
    } catch (e) {
      if (errorCode(e) === "invalid_code") setWrong(true);
      else setError(errorMessage(e));
      setRefused((n) => n + 1);
      setCode("");
    } finally {
      setBusy(false);
    }
  };

  if (choosing) {
    return (
      <div className="si-step-body">
        <h1 className="si-title">{t("account.twoStep.useAnotherTitle")}</h1>
        <p className="si-sub">{t("account.twoStep.useAnotherSub")}</p>
        <div className="si-choices">
          {authenticators.map((a, i) => (
            <button key={a.id} type="button" className="si-choice" aria-current={i === pick || undefined} onClick={() => (setPick(i), setChoosing(false), setCode(""), setError(null))}>
              {a.name}
            </button>
          ))}
        </div>
        <button type="button" className="si-text-link" onClick={() => setChoosing(false)}>{t("common.back")}</button>
      </div>
    );
  }

  return (
    <form className="si-step-body" onSubmit={(e) => (e.preventDefault(), void verify(code))} noValidate>
      <h1 className="si-title">{t("account.twoStep.title")}</h1>
      <p className="si-sub">
        {authenticators.length > 1 && current
          ? t("account.twoStep.promptNamed", { length: TWO_STEP_CODE_LENGTH, name: current.name })
          : t("account.twoStep.prompt", { length: TWO_STEP_CODE_LENGTH })}
      </p>
      <div className="si-code">
        <CodeInput aria-label={t("account.twoStep.codeAria")} length={TWO_STEP_CODE_LENGTH} value={code} onChange={(v) => (setCode(v), setError(null), setWrong(false))} onComplete={(v) => void verify(v)} errorKey={refused} disabled={busy} autoFocus />
      </div>
      {authenticators.length > 1 && (
        <p className="si-resend"><button type="button" onClick={() => setChoosing(true)}>{t("account.twoStep.useAnotherButton")}</button></p>
      )}
      <WrongCode show={wrong} />
      <ErrorLine error={error ? { message: error } : null} />
      <button type="submit" hidden />
    </form>
  );
}
