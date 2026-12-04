import { useEffect, useRef, useState } from "react";
import { prefersReducedMotion } from "../../lib/ui";
import { iconButtonClass } from "../ui/Button";
import { Tip } from "../ui/Tooltip";

const HOLD_MS = 900;
const EASE = "cubic-bezier(0.23, 1, 0.32, 1)";

export function SkipTransport({
  direction, seconds, kick, onSkip, label, title, shortcut, onPointerEnter, onPointerLeave,
}: {
  direction: "back" | "forward";
  seconds: number;
  kick: number;
  onSkip: () => void;
  label: string;
  title?: string;
  shortcut?: string | null;
  onPointerEnter?: React.PointerEventHandler<HTMLButtonElement>;
  onPointerLeave?: React.PointerEventHandler<HTMLButtonElement>;
}) {
  const [out, setOut] = useState(false);
  const outRef = useRef(false);
  const [count, setCount] = useState(seconds);
  const timer = useRef<number>(undefined);
  const seen = useRef(kick);
  const arrowRef = useRef<SVGSVGElement>(null);
  const totalRef = useRef<HTMLSpanElement>(null);
  const flip = direction === "back";

  useEffect(() => () => window.clearTimeout(timer.current), []);
  useEffect(() => {
    if (kick === seen.current) return;
    const delta = Math.max(1, kick - seen.current) * seconds;
    seen.current = kick;
    const wasOut = outRef.current;
    setCount((c) => (wasOut ? c + delta : delta));
    outRef.current = true;
    setOut(true);
    if (wasOut && !prefersReducedMotion()) {
      totalRef.current?.animate?.([{ scale: 1 }, { scale: 1.18, offset: 0.35 }, { scale: 1 }], { duration: 220, easing: EASE });
      arrowRef.current?.animate?.([{ rotate: "0deg" }, { rotate: flip ? "-18deg" : "18deg", offset: 0.35 }, { rotate: "0deg" }], { duration: 240, easing: EASE });
    }
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => { outRef.current = false; setOut(false); }, HOLD_MS);
  }, [kick, seconds, flip]);

  return (
    <Tip content={title} shortcut={shortcut} side="top" sideOffset={10}>
      <button className={iconButtonClass("transport", "skip-transport")} data-dir={direction} data-out={out} onClick={onSkip} onPointerEnter={onPointerEnter} onPointerLeave={onPointerLeave} aria-label={label}>
        <svg ref={arrowRef} className="skip-arrow" width={56} height={56} viewBox="0 0 24 24" fill="none" aria-hidden>
          <g transform={flip ? "translate(24 0) scale(-1 1)" : undefined} stroke="currentColor" strokeWidth={1.2} strokeLinecap="round" strokeLinejoin="round">
            <path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8" />
            <path d="M21 3v5h-5" />
          </g>
        </svg>
        <span className="skip-num tabular" aria-hidden>{seconds}</span>
        <span ref={totalRef} className="skip-total tabular" aria-hidden>{flip ? "−" : "+"}{count}</span>
      </button>
    </Tip>
  );
}
