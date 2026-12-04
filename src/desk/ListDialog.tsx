import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { memo, useCallback, useLayoutEffect, useRef, useState } from "react";
import { IconClose } from "../phone/icons";

/**
 * Netflix's chooser (Categories, a season, a list): the screen blurred and darkened, the choices in a centred column
 * that scrolls, the one in use white and the rest grey, and a white round ✕ at the foot.
 */
function ListDialogImpl<T extends string | number>({
  open,
  label,
  options,
  value,
  onPick,
  onClose,
}: {
  open: boolean;
  label: string;
  options: readonly { id: T; label: string; meta?: string }[];
  value?: T;
  onPick: (id: T) => void;
  onClose: () => void;
}) {
  const [everOpen, setEverOpen] = useState(open);
  if (open && !everOpen) setEverOpen(true);

  const list = useRef<HTMLUListElement>(null);
  const activeBtn = useRef<HTMLButtonElement | null>(null);

  useLayoutEffect(() => {
    if (!open) return;
    const at = activeBtn.current ?? list.current?.querySelector<HTMLElement>("[aria-current]");
    if (at && list.current) list.current.scrollTop = at.offsetTop - list.current.clientHeight / 2 + at.offsetHeight / 2;
  }, [open]);

  const handleOpenChange = useCallback((next: boolean) => {
    if (!next) onClose();
  }, [onClose]);

  const initialFocus = useCallback(
    () => activeBtn.current ?? list.current?.querySelector<HTMLElement>("button") ?? null,
    [],
  );

  if (!everOpen) return null;

  activeBtn.current = null;
  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogBackdrop className="dk-list-backdrop" />
      <DialogContent className="dk-list" initialFocus={initialFocus}>
        <DialogTitle className="dk-sr">{label}</DialogTitle>
        <ul ref={list} className="dk-list-items">
          {options.map((o) => {
            const active = o.id === value;
            return (
              <li key={o.id}>
                <button
                  ref={active ? activeBtn : undefined}
                  type="button"
                  aria-current={active || undefined}
                  onClick={() => onPick(o.id)}
                >
                  <span>{o.label}</span>
                  {o.meta && <span className="dk-list-meta">{o.meta}</span>}
                </button>
              </li>
            );
          })}
        </ul>
        <DialogClose className="dk-list-close" aria-label="Close">
          <IconClose size={28} stroke={2} />
        </DialogClose>
      </DialogContent>
    </Dialog>
  );
}

export const ListDialog = memo(ListDialogImpl) as typeof ListDialogImpl;
