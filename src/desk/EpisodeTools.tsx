import { memo, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Tip } from "../components/ui/Tooltip";
import type { Video } from "../lib/types";
import { prefersReducedMotion } from "../lib/ui";
import { IconSearch } from "../phone/icons";

const SWAP_EASE = "cubic-bezier(0.22, 1, 0.36, 1)";

/**
 * Lightweight directional slide + fade view swapper: runs strictly on the compositor (`transform` + `opacity`)
 * with zero `ResizeObserver`, zero `height` layout animation, zero `filter: blur()`, and zero double-mounting.
 */
export function AnimatedSwap({
  activeKey,
  dir = 1,
  slide = 16,
  children,
}: {
  activeKey: string | number;
  dir?: number;
  slide?: number;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLDivElement>(null);
  const prevKey = useRef(activeKey);

  useLayoutEffect(() => {
    if (prevKey.current === activeKey) return;
    prevKey.current = activeKey;
    const el = panelRef.current;
    if (!el) return;
    if (prefersReducedMotion()) {
      el.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 120, easing: "ease-out" });
      return;
    }
    const dx = Math.sign(dir || 1) * Math.min(20, Math.abs(slide));
    el.animate(
      [
        { opacity: 0, transform: `translate3d(${dx}px, 0, 0)` },
        { opacity: 1, transform: "translate3d(0, 0, 0)" },
      ],
      { duration: 180, easing: SWAP_EASE },
    );
  }, [activeKey, dir, slide]);

  return (
    <div className="dk-swap-frame">
      <div ref={panelRef} className="dk-swap-panel">
        {children}
      </div>
    </div>
  );
}

/** Matches an episode by number ("42", "ep 42", "s1e42", "#42"), title, or overview. */
export function filterEpisodes<T extends Video>(episodes: readonly T[], rawQuery: string, numberOf?: (v: T) => number): T[] {
  const q = rawQuery.trim().toLowerCase();
  if (!q) return episodes as T[];

  // Extract explicit episode number patterns: "42", "#42", "ep 42", "ep.42", "e42", "s2e42", "s2 e42"
  const seMatch = q.match(/^s(\d+)\s*e(\d+)$/i);
  const numMatch = !seMatch ? q.match(/^(?:ep\.?\s*|episode\s*|e|#)?(\d+)$/i) : null;
  const targetSeason = seMatch ? Number(seMatch[1]) : undefined;
  const targetNum = seMatch ? Number(seMatch[2]) : numMatch ? Number(numMatch[1]) : undefined;

  return episodes.filter((v) => {
    const num = numberOf ? numberOf(v) : v.episode;
    if (targetNum !== undefined) {
      if (targetSeason !== undefined && v.season !== targetSeason) return false;
      if (num === targetNum || v.episode === targetNum || String(num).startsWith(String(targetNum))) return true;
    }
    const title = v.title?.toLowerCase() ?? "";
    if (title.includes(q)) return true;
    const overview = v.overview?.toLowerCase() ?? "";
    if (overview.includes(q)) return true;
    return false;
  });
}

/**
 * Expandable episode search tucked directly inside the `.dk-eps-layout` pill:
 * starts as a compact search icon button matching the layout radios, and smoothly
 * expands into an inline filter input for jumping straight to any episode.
 */
export const EpisodeSearch = memo(function EpisodeSearch({
  value,
  onChange,
  resetKey,
}: {
  value: string;
  onChange: (next: string) => void;
  resetKey?: string | number;
}) {
  const [open, setOpen] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const prevResetKey = useRef(resetKey);

  useEffect(() => {
    if (prevResetKey.current === resetKey) return;
    prevResetKey.current = resetKey;
    setOpen(false);
    onChange("");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [resetKey]);

  useEffect(() => {
    if (!open) return;
    const id = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(id);
  }, [open]);

  const expanded = open || value.length > 0;

  return (
    <div ref={wrapRef} className="dk-eps-search" data-open={expanded || undefined}>
      <Tip content="Search episodes" side="top" disabled={expanded}>
        <button
          type="button"
          className="dk-eps-search-btn"
          aria-label={expanded ? "Focus episode search" : "Search episodes"}
          aria-expanded={expanded}
          onClick={() => {
            setOpen(true);
            inputRef.current?.focus();
          }}
        >
          <IconSearch size={15} stroke={2.1} />
        </button>
      </Tip>
      <input
        ref={inputRef}
        type="search"
        className="dk-eps-search-input"
        aria-label="Search episodes"
        placeholder="Episode # or title"
        autoComplete="off"
        spellCheck={false}
        tabIndex={expanded ? 0 : -1}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onBlur={(e) => {
          if (!value && !wrapRef.current?.contains(e.relatedTarget as Node | null)) setOpen(false);
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            if (value) onChange("");
            else {
              setOpen(false);
              inputRef.current?.blur();
            }
          }
        }}
      />
      {value && (
        <Tip content="Clear search" shortcut="Esc" side="top">
          <button
            type="button"
            className="dk-eps-search-clear"
            aria-label="Clear episode search"
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => {
              onChange("");
              inputRef.current?.focus();
            }}
          >
            <svg width="11" height="11" viewBox="0 0 12 12" aria-hidden>
              <path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
            </svg>
          </button>
        </Tip>
      )}
    </div>
  );
});
