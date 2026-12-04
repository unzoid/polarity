import "../../styles/ui/code-input.css";
import { AnimatePresence, motion, useReducedMotion, type Variants } from "motion/react";
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";

export interface CodeInputProps {
  value: string;
  onChange: (value: string) => void;
  onComplete?: (value: string) => void;
  length?: number;
  groups?: readonly number[];
  errorKey?: number;
  disabled?: boolean;
  autoFocus?: boolean;
  "aria-label": string;
}

const RING = { type: "spring", stiffness: 620, damping: 32, mass: 1 } as const;
const roll: Variants = {
  enter: (dir: number) => ({ y: dir > 0 ? "78%" : "-70%", opacity: 0.3 }),
  shown: { y: "0%", opacity: 1, transition: { y: { duration: 0.14, ease: [0.2, 0.8, 0.2, 1] }, opacity: { duration: 0.18 } } },
  leave: (dir: number) => ({ y: dir > 0 ? "-70%" : "78%", opacity: 0, transition: { duration: 0.12, ease: [0.4, 0, 1, 1] } }),
};
const fade: Variants = { enter: { opacity: 0 }, shown: { opacity: 1, transition: { duration: 0.12 } }, leave: { opacity: 0, transition: { duration: 0.1 } } };

export function CodeInput({ value, onChange, onComplete, length = 6, groups = [3, 3], errorKey = 0, disabled = false, autoFocus = false, "aria-label": label }: CodeInputProps) {
  const reduce = useReducedMotion();
  const input = useRef<HTMLInputElement>(null);
  const row = useRef<HTMLDivElement>(null);
  const cells = useRef<(HTMLSpanElement | null)[]>([]);
  const [focused, setFocused] = useState(false);
  const [lefts, setLefts] = useState<number[]>([]);
  const [wrong, setWrong] = useState(false);
  const last = useRef(value);
  const dir = value.length >= last.current.length ? 1 : -1;
  useEffect(() => { last.current = value; }, [value]);

  useLayoutEffect(() => {
    const measure = () => setLefts(cells.current.map((c) => c?.offsetLeft ?? 0));
    measure();
    const ro = new ResizeObserver(measure);
    if (row.current) ro.observe(row.current);
    return () => ro.disconnect();
  }, [length]);

  const seen = useRef(errorKey);
  useEffect(() => {
    if (errorKey === seen.current) return;
    seen.current = errorKey;
    setWrong(true);
    if (reduce) return;
    row.current?.animate?.(
      [{ transform: "none" }, { transform: "translateX(-9px)" }, { transform: "translateX(8px)" }, { transform: "translateX(-6px)" }, { transform: "translateX(4px)" }, { transform: "translateX(-2px)" }, { transform: "none" }],
      { duration: 380, easing: "ease-out" },
    );
  }, [errorKey, reduce]);

  const set = (raw: string) => {
    const next = raw.replace(/\D/g, "").slice(0, length);
    if (next === value) return;
    setWrong(false);
    onChange(next);
    if (next.length === length && value.length < length) onComplete?.(next);
  };
  const toEnd = () => {
    const el = input.current;
    if (el && document.activeElement === el) el.setSelectionRange(el.value.length, el.value.length);
  };

  const at = Math.min(value.length, length - 1);
  const starts = groups.reduce<number[]>((acc, n) => [...acc, (acc.at(-1) ?? 0) + n], []).slice(0, -1);
  const variants = reduce ? fade : roll;

  return (
    <div className="code-input" data-focused={focused || undefined} data-wrong={wrong || undefined} data-disabled={disabled || undefined}>
      <div className="code-row" ref={row} aria-hidden>
        {Array.from({ length }, (_, i) => {
          const digit = value[i];
          return (
            <Fragment key={i}>
              {starts.includes(i) && <span className="code-dash" />}
              <span className="code-cell" data-filled={digit !== undefined || undefined} ref={(el) => void (cells.current[i] = el)}>
                <AnimatePresence initial={false} custom={dir}>
                  <motion.span key={digit !== undefined ? `d${digit}` : "ph"} className={digit !== undefined ? "code-glyph" : "code-glyph code-placeholder"} custom={dir} variants={variants} initial="enter" animate="shown" exit="leave">
                    {digit ?? "0"}
                  </motion.span>
                </AnimatePresence>
              </span>
            </Fragment>
          );
        })}
        {lefts.length === length && <motion.span className="code-ring" initial={false} animate={{ x: lefts[at] }} transition={reduce ? { duration: 0 } : RING} />}
      </div>
      <input
        ref={input} className="code-field" aria-label={label} inputMode="numeric" pattern="[0-9]*" autoComplete="one-time-code"
        spellCheck={false} autoCorrect="off" autoCapitalize="off" value={value} readOnly={disabled} autoFocus={autoFocus}
        onChange={(e) => set(e.target.value)} onFocus={() => { setFocused(true); requestAnimationFrame(toEnd); }}
        onBlur={() => setFocused(false)} onSelect={toEnd}
        onKeyDown={(e) => ["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key) && e.preventDefault()}
      />
    </div>
  );
}
