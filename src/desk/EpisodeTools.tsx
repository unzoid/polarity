import { AnimatePresence, motion, type Variants } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useMeasuredHeight } from "../components/shared/title/titleModel";
import { Tip } from "../components/ui/Tooltip";
import type { Video } from "../lib/types";
import { prefersReducedMotion, springs } from "../lib/ui";
import { IconSearch } from "../phone/icons";

const swapVariants: Variants = {
  enter: ({ dir, still, slide }: { dir: number; still: boolean; slide: number }) => ({ x: still ? 0 : dir * slide, opacity: 0, filter: still ? "blur(0px)" : "blur(4px)" }),
  center: { x: 0, opacity: 1, filter: "blur(0px)" },
  exit: ({ dir, still, slide }: { dir: number; still: boolean; slide: number }) => ({ x: still ? 0 : -dir * slide, opacity: 0, filter: still ? "blur(0px)" : "blur(4px)" }),
};

/** Directional slide + blur + height-eased panel swapper for tabs, episode layouts, and rating views. */
export function AnimatedSwap({
  activeKey, dir = 1, slide = 44, instant = false, frameClass = "dk-swap-frame", innerClass = "dk-swap-inner", panelClass = "dk-swap-panel", children,
}: {
  activeKey: string | number; dir?: number; slide?: number; instant?: boolean; frameClass?: string; innerClass?: string; panelClass?: string; children: ReactNode;
}) {
  const innerRef = useRef<HTMLDivElement>(null);
  const height = useMeasuredHeight(innerRef);
  const still = prefersReducedMotion() || instant;
  const transition = instant ? { duration: 0 } : prefersReducedMotion() ? { duration: 0.15 } : springs.tabs;
  const custom = { dir, still, slide };
  return (
    <motion.div className={frameClass} initial={false} animate={height === null ? undefined : { height }} transition={transition}>
      <div ref={innerRef} className={innerClass || undefined}>
        <AnimatePresence mode="popLayout" initial={false} custom={custom}>
          <motion.div key={activeKey} className={panelClass} custom={custom} variants={swapVariants} initial="enter" animate="center" exit="exit" transition={transition}>
            {children}
          </motion.div>
        </AnimatePresence>
      </div>
    </motion.div>
  );
}

/** Matches an episode by number ("42", "ep 42", "s1e42", "#42"), title, or overview. */
export function filterEpisodes<T extends Video>(episodes: readonly T[], rawQuery: string, numberOf?: (v: T) => number): T[] {
  const q = rawQuery.trim().toLowerCase();
  if (!q) return episodes as T[];
  const se = q.match(/^s(\d+)\s*e(\d+)$/i);
  const numMatch = !se ? q.match(/^(?:ep\.?\s*|episode\s*|e|#)?(\d+)$/i) : null;
  const targetSeason = se ? Number(se[1]) : undefined;
  const targetNum = se ? Number(se[2]) : numMatch ? Number(numMatch[1]) : undefined;
  return episodes.filter((v) => {
    const num = numberOf ? numberOf(v) : v.episode;
    if (targetNum !== undefined) {
      if (targetSeason !== undefined && v.season !== targetSeason) return false;
      if (num === targetNum || v.episode === targetNum || String(num).startsWith(String(targetNum))) return true;
    }
    return (v.title?.toLowerCase().includes(q) ?? false) || (v.overview?.toLowerCase().includes(q) ?? false);
  });
}

/** Expandable inline episode search inside `.dk-eps-layout`. */
export function EpisodeSearch({ value, onChange, resetKey }: { value: string; onChange: (next: string) => void; resetKey?: string | number }) {
  const [open, setOpen] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null), wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => { setOpen(false); onChange(""); /* eslint-disable-next-line react-hooks/exhaustive-deps */ }, [resetKey]);
  useEffect(() => {
    if (!open) return;
    const id = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(id);
  }, [open]);

  const expanded = open || value.length > 0;
  return (
    <div ref={wrapRef} className="dk-eps-search" data-open={expanded || undefined}>
      <Tip content="Search episodes" side="top" disabled={expanded}>
        <button type="button" className="dk-eps-search-btn" aria-label={expanded ? "Focus episode search" : "Search episodes"} aria-expanded={expanded} onClick={() => { setOpen(true); inputRef.current?.focus(); }}>
          <IconSearch size={15} stroke={2.1} />
        </button>
      </Tip>
      <input
        ref={inputRef} type="search" className="dk-eps-search-input" aria-label="Search episodes" placeholder="Episode # or title"
        autoComplete="off" spellCheck={false} tabIndex={expanded ? 0 : -1} value={value} onChange={(e) => onChange(e.target.value)}
        onBlur={(e) => { if (!value && !wrapRef.current?.contains(e.relatedTarget as Node | null)) setOpen(false); }}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.preventDefault(); e.stopPropagation();
          if (value) onChange(""); else { setOpen(false); inputRef.current?.blur(); }
        }}
      />
      {value && (
        <Tip content="Clear search" shortcut="Esc" side="top">
          <button type="button" className="dk-eps-search-clear" aria-label="Clear episode search" onPointerDown={(e) => e.preventDefault()} onClick={() => { onChange(""); inputRef.current?.focus(); }}>
            <svg width="11" height="11" viewBox="0 0 12 12" aria-hidden><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" /></svg>
          </button>
        </Tip>
      )}
    </div>
  );
}
