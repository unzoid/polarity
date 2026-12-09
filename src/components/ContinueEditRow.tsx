import { memo, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { useT } from "../lib/i18n";
import { removeFromContinueWatching } from "../lib/library/titleActions";
import type { Progress } from "../lib/types";
import { TrashLid, useConfirmDelete } from "./ConfirmDeleteButton";
import { Check, CheckAll, Close, Edit } from "./icons";
import { useFormFactor } from "../lib/ui";
import { Row } from "./Row";
import { Button, buttonClass } from "./ui/Button";
import { Tip } from "./ui/Tooltip";

const EMPTY_SET: ReadonlySet<string> = new Set();
const BTN_STYLE_0 = { "--i": 0 } as CSSProperties;
const BTN_STYLE_1 = { "--i": 1 } as CSSProperties;
const BTN_STYLE_2 = { "--i": 2 } as CSSProperties;
const SLOT_STYLES: readonly CSSProperties[] = Array.from({ length: 9 }, (_, i) => ({ "--i": i }) as CSSProperties);

const ContinueEditCardSlot = memo(function ContinueEditCardSlot({ p, card }: { p: Progress; card: (p: Progress) => ReactNode }) {
  return <>{card(p)}</>;
});

const ContinueEditItem = memo(function ContinueEditItem({
  p,
  index,
  editing,
  selected,
  onToggle,
  card,
}: {
  p: Progress;
  index: number;
  editing: boolean;
  selected: boolean;
  onToggle: (id: string) => void;
  card: (p: Progress) => ReactNode;
}) {
  const t = useT();
  const handleToggle = useCallback(() => onToggle(p.videoId), [onToggle, p.videoId]);
  return (
    <div className="cw-select" data-selected={selected || undefined} style={SLOT_STYLES[Math.min(index, 8)]}>
      <div className="cw-select-card" inert={editing}>
        <ContinueEditCardSlot p={p} card={card} />
      </div>
      <button
        type="button"
        role="checkbox"
        aria-checked={selected}
        aria-label={p.season != null ? t("browse.continue.episodeAria", { title: p.name, season: p.season, episode: p.episode ?? 0 }) : p.name}
        className="cw-select-toggle"
        inert={!editing}
        onClick={handleToggle}
      >
        <span className="cw-select-mark" aria-hidden>
          <Check size={16} />
        </span>
      </button>
    </div>
  );
});

/**
 * Home's Continue Watching row, with a way to remove several at once: the cards become checkboxes (the card
 * itself goes inert, so a click picks it rather than opening it), with Select All, Remove and Done as round
 * buttons in the heading (Remove asks for a second click, its bin's lid open, as a download's Delete does). With a keyboard it's there while Shift is held, and stays once something is picked, until Done,
 * Escape or Remove; a touch screen, with no Shift, has an Edit button for it. Remove does what each card menu's
 * "Remove from Continue Watching" does (titleActions.ts): the video goes back to its start, the rest of the
 * title's history stays.
 */
export function ContinueEditRow({
  items,
  order,
  card,
  remove = removeFromContinueWatching,
}: {
  items: Progress[];
  order: string;
  card: (p: Progress) => ReactNode;
  /** For tests; the card menu's removal otherwise. */
  remove?: (entries: Progress[]) => unknown;
}) {
  const t = useT();
  const [opened, setOpened] = useState(false);
  const shift = useShiftHeld();
  const touch = useCoarsePointer();
  const phone = useFormFactor().form === "phone";
  const [picked, setPicked] = useState<ReadonlySet<string>>(EMPTY_SET);
  // What's picked and still in the row (a card can leave it while editing: played elsewhere, synced).
  const selected = useMemo(() => (picked.size ? items.filter((p) => picked.has(p.videoId)) : []), [items, picked]);
  const editing = opened || shift || selected.length > 0;
  const all = selected.length === items.length;
  const box = useRef<HTMLDivElement>(null);
  const editButton = useRef<HTMLButtonElement>(null);
  const wasEditing = useRef(false);
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  const removeRef = useRef(remove);
  removeRef.current = remove;

  // Leaving Edit puts focus back on its button (touch), so the keyboard isn't dropped at the top of the page: when
  // focus was in the row, or fell out of it with the bar it was on. Letting go of Shift elsewhere moves nothing.
  useEffect(() => {
    const at = document.activeElement;
    const dropped = !at || !!box.current?.contains(at) || at.contains(box.current);
    if (wasEditing.current && !editing && dropped) editButton.current?.focus({ preventScroll: true });
    wasEditing.current = editing;
  }, [editing]);

  const done = useCallback(() => {
    setOpened(false);
    setPicked(EMPTY_SET);
  }, []);
  const toggle = useCallback(
    (id: string) =>
      setPicked((s) => {
        const next = new Set(s);
        if (!next.delete(id)) next.add(id);
        return next;
      }),
    [],
  );
  const removeSelected = useCallback(() => {
    const cur = selectedRef.current;
    if (!cur.length) return;
    void removeRef.current(cur);
    done();
  }, [done]);

  const openEdit = useCallback(() => setOpened(true), []);
  const toggleAll = useCallback(
    () => setPicked(all ? EMPTY_SET : new Set(items.map((p) => p.videoId))),
    [all, items],
  );
  const handleKeyDown = useCallback(
    (e: ReactKeyboardEvent<HTMLDivElement>) => {
      if (editing && e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        done();
      }
    },
    [editing, done],
  );

  const { armed, props: confirm } = useConfirmDelete(removeSelected, t("browse.continue.removeTitleCount", { count: selected.length }));
  const n = selected.length;
  const [shiftBefore, shiftAfter] = t("browse.continue.holdShiftToSelect", { key: "\0" }).split("\0");

  // Both states are always there, one faded out and inert, so pressing Shift eases the bar in rather than
  // swapping one header for another; its buttons come in one after another (--i).
  const action = (
    <div className="cw-edit-actions" data-editing={editing || undefined}>
      {touch && phone ? (
        // A phone: the pencil alone, no button around it.
        <button ref={editButton} type="button" className="cw-edit-open cw-edit-icon" inert={editing} onClick={openEdit} aria-label={t("browse.continue.edit")}>
          <Edit size={20} />
        </button>
      ) : touch ? (
        <Button ref={editButton} size="sm" variant="glass" className="cw-edit-open" inert={editing} onClick={openEdit} aria-label={t("browse.continue.edit")}>
          {t("common.edit")}
        </Button>
      ) : (
        <span className="cw-edit-hint t-callout faint" aria-hidden={editing}>
          {shiftBefore}<kbd>Shift</kbd>{shiftAfter}
        </span>
      )}
      <div className="cw-edit-bar" role="toolbar" aria-label={t("browse.continue.edit")} inert={!editing}>
        <span className="cw-edit-count t-callout faint tabular" role="status">
          {n ? t("browse.continue.selectedCount", { count: n }) : t("browse.continue.selectTitlesToRemove")}
        </span>
        <Tip content={all ? t("browse.continue.deselectAllTip") : t("browse.continue.selectAllTip")} side="top">
          <button
            type="button"
            className={buttonClass("glass", true, "cw-edit-btn pressable")}
            style={BTN_STYLE_0}
            aria-label={all ? t("browse.continue.deselectAll") : t("browse.continue.selectAll")}
            aria-pressed={all}
            onClick={toggleAll}
          >
            <CheckAll size={18} />
          </button>
        </Tip>
        <Tip content={armed ? t("browse.continue.clickAgainToRemove") : n ? t("browse.continue.removeCount", { count: n }) : t("browse.continue.nothingSelected")} closeOnPress={false} side="top" disabled={!n}>
          <button
            type="button"
            className={buttonClass("glass", true, "cw-edit-btn confirm-delete pressable")}
            style={BTN_STYLE_1}
            disabled={!n}
            aria-label={armed ? t("browse.continue.clickAgainToRemove") : t("browse.continue.removeCount", { count: n })}
            {...confirm}
          >
            <TrashLid size={18} />
          </button>
        </Tip>
        <Tip content={t("common.done")} shortcut="Esc" side="top">
          <button
            type="button"
            className={buttonClass("glass", true, "cw-edit-btn pressable")}
            style={BTN_STYLE_2}
            aria-label={t("common.done")}
            onClick={done}
          >
            <Close size={18} />
          </button>
        </Tip>
      </div>
    </div>
  );

  return (
    <div ref={box} className="cw-edit" data-editing={editing || undefined} onKeyDown={handleKeyDown}>
      <Row title={t("browse.continueWatching")} shape="landscape" order={order} action={action}>
        {/* Each card is wrapped the same way selecting or not, so nothing is remounted when Shift goes down. */}
        {items.map((p, i) => (
          <ContinueEditItem
            key={p.videoId}
            p={p}
            index={i}
            editing={editing}
            selected={picked.has(p.videoId)}
            onToggle={toggle}
            card={card}
          />
        ))}
      </Row>
    </div>
  );
}

/** Whether Shift is held, not while typing in a field (a capital letter isn't a request to select). */
function useShiftHeld(): boolean {
  const [held, setHeld] = useState(false);
  useEffect(() => {
    const typing = (t: EventTarget | null) => t instanceof HTMLElement && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
    const down = (e: KeyboardEvent) => e.key === "Shift" && !e.repeat && !typing(e.target) && setHeld(true);
    const up = (e: KeyboardEvent) => e.key === "Shift" && setHeld(false);
    // A Shift let go in another window never comes back as a keyup here.
    const lost = () => setHeld(false);
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    window.addEventListener("blur", lost);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      window.removeEventListener("blur", lost);
    };
  }, []);
  return held;
}

/** A touch screen, with no Shift to hold: Edit is a button there. */
function useCoarsePointer(): boolean {
  const [coarse] = useState(() => typeof window.matchMedia === "function" && window.matchMedia("(pointer: coarse)").matches);
  return coarse;
}
