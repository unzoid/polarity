import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { PIN_LENGTH } from "../../lib/account/pin";
import { useT } from "../../lib/i18n";
import { playSound } from "../../tv/sounds";
import { isTvMode } from "../../tv/tvMode";
import { Backspace } from "../icons";

const KEYS = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "del"];
const COLUMNS = 3;
const ROWS = KEYS.length / COLUMNS;

export function PinPad({ onComplete, disabled = false, failures = 0, label }: { onComplete: (pin: string) => void; disabled?: boolean; failures?: number; label: string }) {
  const t = useT();
  const [digits, setDigits] = useState("");
  const [lastFailure, setLastFailure] = useState(failures);
  const digitsRef = useRef(digits);
  digitsRef.current = digits;
  if (failures !== lastFailure) { setLastFailure(failures); setDigits(""); digitsRef.current = ""; }
  const refs = useRef({ onComplete, disabled });
  refs.current = { onComplete, disabled };
  const keysRef = useRef<HTMLDivElement>(null);

  const type = (d: string) => {
    if (refs.current.disabled || digitsRef.current.length >= PIN_LENGTH) return;
    const next = (digitsRef.current + d).slice(0, PIN_LENGTH);
    digitsRef.current = next;
    setDigits(next);
    if (next.length === PIN_LENGTH) refs.current.onComplete(next);
  };
  const erase = () => {
    if (refs.current.disabled || !digitsRef.current) return;
    const next = digitsRef.current.slice(0, -1);
    digitsRef.current = next;
    setDigits(next);
    if (!next && (document.activeElement as HTMLElement | null)?.dataset.slot === "11") {
      keysRef.current?.querySelector<HTMLButtonElement>('button[data-slot="10"]')?.focus();
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (/^[0-9]$/.test(e.key)) { e.preventDefault(); e.stopPropagation(); type(e.key); }
      else if (e.key === "Backspace" && digitsRef.current) { e.preventDefault(); e.stopPropagation(); erase(); }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const move = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const raw = (document.activeElement as HTMLElement | null)?.dataset.slot;
    if (raw == null || !["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp"].includes(e.key)) return;
    const slot = Number(raw);
    const row = Math.floor(slot / COLUMNS);
    const col = slot % COLUMNS;
    const keyAt = (s: number) => e.currentTarget.querySelector<HTMLButtonElement>(`button[data-slot="${s}"]:not(:disabled)`);
    let next: HTMLButtonElement | null = null;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      const step = e.key === "ArrowLeft" ? -1 : 1;
      for (let c = col + step; c >= 0 && c < COLUMNS; c += step) if ((next = keyAt(row * COLUMNS + c))) break;
    } else if (e.key === "ArrowUp" && row > 0) next = keyAt((row - 1) * COLUMNS + col) ?? keyAt((row - 1) * COLUMNS + 1);
    else if (e.key === "ArrowDown" && row < ROWS - 1) next = keyAt((row + 1) * COLUMNS + col) ?? keyAt((row + 1) * COLUMNS + 1);
    if (!next) return;
    e.preventDefault();
    e.stopPropagation();
    next.focus();
    if (isTvMode()) playSound("move");
  };

  return (
    <div className="pin-pad">
      <div key={failures} className="pin-dots" data-shake={failures > 0 || undefined} role="status" aria-label={t("profile.pin.dotsAria", { entered: digits.length, label, total: PIN_LENGTH })}>
        {Array.from({ length: PIN_LENGTH }, (_, i) => <span key={i} className="pin-dot" data-filled={i < digits.length || undefined} />)}
      </div>
      <div ref={keysRef} className="pin-keys" onKeyDown={move}>
        {KEYS.map((k, i) =>
          k === "" ? <span key={i} aria-hidden />
          : k === "del" ? <button key={i} type="button" data-slot={i} className="pin-key" aria-label={t("common.delete")} onClick={erase} disabled={disabled || !digits}><Backspace size={22} /></button>
          : <button key={i} type="button" data-slot={i} className="pin-key" onClick={() => type(k)} disabled={disabled} autoFocus={k === "1"} data-nav-default={k === "1" || undefined}>{k}</button>,
        )}
      </div>
    </div>
  );
}
