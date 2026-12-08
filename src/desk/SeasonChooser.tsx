import { Popover, PopoverContent, PopoverTitle } from "@ui-sdk/react/popover";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useT } from "../lib/i18n";
import { IconCheck } from "../phone/icons";
import { ListDialog } from "./ListDialog";

export interface SeasonOption {
  id: number;
  label: string;
  count?: number;
}

const FULLSCREEN_THRESHOLD = 10;
const EMPTY_LIST_OPTIONS: readonly { id: number; label: string; meta?: string }[] = [];

/**
 * Season selector: renders an anchored dropdown with each season's episode count next to it for shows
 * with fewer than 10 seasons, and switches to the fullscreen ListDialog when a show has 10+ seasons.
 */
export const SeasonChooser = memo(function SeasonChooser({
  label,
  options,
  value,
  currentLabel,
  onPick,
  triggerClassName = "dk-season",
  popupClassName = "dk-season-pop",
  disabled = false,
  resetKey,
}: {
  label?: string; options: readonly SeasonOption[]; value?: number; currentLabel: string; onPick: (id: number) => void;
  triggerClassName?: string; popupClassName?: string; disabled?: boolean; resetKey?: boolean | number | string;
}) {
  const t = useT();
  const resolvedLabel = label ?? t("detail.seasons");
  const countLabel = useCallback((n?: number) => (n != null && n > 0 ? t("media.episodes", { count: n }) : undefined), [t]);
  const [open, setOpen] = useState(false);
  const [everOpen, setEverOpen] = useState(false);
  if (open && !everOpen) setEverOpen(true);

  const triggerRef = useRef<HTMLButtonElement>(null);
  const anchor = useRef({
    getBoundingClientRect: () => (triggerRef.current ?? document.body).getBoundingClientRect(),
  }).current;
  const closedAt = useRef(0);
  const prevResetKey = useRef(resetKey);
  const fullscreen = options.length >= FULLSCREEN_THRESHOLD;

  useEffect(() => {
    if (prevResetKey.current === resetKey) return;
    prevResetKey.current = resetKey;
    setOpen(false);
  }, [resetKey]);

  const openRef = useRef(open);
  openRef.current = open;
  const handleOpenChange = useCallback((next: boolean) => {
    if (!next && openRef.current) closedAt.current = performance.now();
    setOpen(next);
  }, []);

  const choose = useCallback(
    (id: number) => {
      onPick(id);
      handleOpenChange(false);
    },
    [onPick, handleOpenChange],
  );

  const close = useCallback(() => handleOpenChange(false), [handleOpenChange]);

  const listOptions = useMemo(
    () => (fullscreen && everOpen ? options.map((o) => ({ id: o.id, label: o.label, meta: countLabel(o.count) })) : EMPTY_LIST_OPTIONS),
    [fullscreen, everOpen, options, countLabel],
  );

  return (
    <>
      <button ref={triggerRef} type="button" className={triggerClassName} disabled={disabled} aria-haspopup={fullscreen ? "dialog" : "listbox"} aria-expanded={open} onClick={() => { if (performance.now() - closedAt.current > 200) handleOpenChange(!open); }}>
        <span>{currentLabel}</span>
        <svg className="dk-season-caret" width="14" height="14" viewBox="0 0 14 14" aria-hidden><path d="M2.5 5l4.5 4.5L11.5 5" fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round" /></svg>
      </button>
      {everOpen &&
        (fullscreen ? (
          <ListDialog
            open={open}
            label={resolvedLabel}
            options={listOptions}
            value={value}
            onPick={choose}
            onClose={close}
          />
        ) : (
          <Popover open={open} onOpenChange={handleOpenChange}>
            <PopoverContent
              className={popupClassName}
              anchor={anchor}
              side="bottom"
              align="start"
              sideOffset={6}
              collisionPadding={12}
            >
              <PopoverTitle className="dk-sr">{resolvedLabel}</PopoverTitle>
              <ul className="dk-season-menu" role="listbox" aria-label={resolvedLabel}>
                {options.map((o) => {
                  const active = o.id === value;
                  const eps = countLabel(o.count);
                  return (
                    <li key={o.id} role="presentation">
                      <button
                        type="button"
                        role="option"
                        aria-selected={active}
                        className="dk-season-opt"
                        onClick={() => choose(o.id)}
                      >
                        <span className="dk-season-opt-check" aria-hidden>
                          {active && <IconCheck size={15} stroke={2.3} />}
                        </span>
                        <span className="dk-season-opt-label">{o.label}</span>
                        {eps && <span className="dk-season-opt-count tabular">{eps}</span>}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </PopoverContent>
          </Popover>
        ))}
    </>
  );
});
