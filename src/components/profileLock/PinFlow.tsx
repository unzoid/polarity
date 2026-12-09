import "../../styles/account.css";
import { useEffect, useRef, useState } from "react";
import type { Profile } from "../../lib/account/backend";
import { triesOf, waitLeft, waitText } from "../../lib/account/pinTries";
import { checkPin, type PinAnswer, type PinRequest } from "../../lib/account/unlock";
import { useT } from "../../lib/i18n";
import { Avatar } from "../Avatar";
import { AccountCheck } from "./AccountCheck";
import { PinPad } from "./PinPad";

export function PinFlow({ request, onDone }: { request: PinRequest; onDone: (answer: PinAnswer) => void }) {
  if (request.kind === "check") return <CheckPin request={request} onDone={onDone} />;
  if (request.kind === "new") return <NewPin onDone={onDone} />;
  return <AccountCheck reauth={request.reauth} onDone={() => onDone(true)} />;
}

function useWait(profile: Profile | null) {
  const [now, setNow] = useState(() => Date.now());
  const left = profile ? waitLeft(triesOf(profile.id), now) : 0;
  useEffect(() => {
    if (left <= 0) return;
    const id = setTimeout(() => setNow(Date.now()), Math.min(left, 1000));
    return () => clearTimeout(id);
  }, [left, now]);
  return { left, refresh: () => setNow(Date.now()) };
}

function CheckPin({ request, onDone }: { request: Extract<PinRequest, { kind: "check" }>; onDone: (a: PinAnswer) => void }) {
  const t = useT();
  const [whose, setWhose] = useState<Profile | null>(request.profiles.length === 1 ? request.profiles[0] : null);
  const [forgot, setForgot] = useState(false);
  const [failures, setFailures] = useState(0);
  const [checking, setChecking] = useState(false);
  const aliveRef = useRef(true);
  const attemptRef = useRef(0);
  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      attemptRef.current++;
    };
  }, []);
  const wait = useWait(whose);

  if (forgot && request.forgot) {
    return (
      <>
        <p className="pin-text">{t("profile.pin.forgotPrompt")}</p>
        <AccountCheck reauth={request.forgot} onDone={() => onDone("account")} />
      </>
    );
  }

  if (!whose) {
    return (
      <div className="pin-whose">
        <p className="pin-text">{t("profile.pin.whosePin")}</p>
        <div className="pin-whose-list">
          {request.profiles.map((p) => (
            <button key={p.id} type="button" className="pin-whose-profile pressable" onClick={() => setWhose(p)}>
              <Avatar id={p.avatar} /><span>{p.name}</span>
            </button>
          ))}
        </div>
      </div>
    );
  }

  const enter = async (pin: string) => {
    if (checking) return;
    const attempt = ++attemptRef.current;
    setChecking(true);
    try {
      const result = await checkPin(whose, pin);
      if (!aliveRef.current || attempt !== attemptRef.current) return;
      if (result.ok) return onDone({ profile: whose.id, pin });
      setFailures((n) => n + 1);
      wait.refresh();
    } catch {
      if (aliveRef.current && attempt === attemptRef.current) setFailures((n) => n + 1);
    } finally {
      if (aliveRef.current && attempt === attemptRef.current) setChecking(false);
    }
  };

  return (
    <>
      {request.profiles.length > 1 && (
        <button type="button" className="pin-whose-current pressable" onClick={() => { attemptRef.current++; setChecking(false); setWhose(null); setFailures(0); }}>
          <Avatar id={whose.avatar} /><span>{whose.name}</span>
        </button>
      )}
      <PinPad label={t("profile.pin.label")} failures={failures} onComplete={(pin) => void enter(pin)} disabled={checking || wait.left > 0} />
      <p className="pin-error" role="alert">{wait.left > 0 ? t("profile.pin.tooManyWrong", { wait: waitText(wait.left) }) : failures > 0 ? t("profile.pin.wrongPin") : ""}</p>
      {request.forgot && <button type="button" className="auth-link" onClick={() => { attemptRef.current++; setChecking(false); setForgot(true); }}>{t("profile.pin.forgotLink")}</button>}
    </>
  );
}

function NewPin({ onDone }: { onDone: (a: PinAnswer) => void }) {
  const t = useT();
  const [first, setFirst] = useState<string | null>(null);
  const [failures, setFailures] = useState(0);
  return (
    <>
      <p className="pin-text">{first ? t("profile.pin.enterAgain") : t("profile.pin.enterNew")}</p>
      <PinPad
        key={first ? "again" : "first"} label={first ? t("profile.pin.againLabel") : t("profile.pin.newLabel")} failures={first ? 0 : failures}
        onComplete={(pin) => {
          if (!first) return setFirst(pin);
          if (pin === first) return onDone({ pin });
          setFirst(null);
          setFailures((n) => n + 1);
        }}
      />
      <p className="pin-error" role="alert">{failures > 0 && !first ? t("profile.pin.mismatch") : ""}</p>
    </>
  );
}
