import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useLayer } from "../../lib/ui";
import { IconClose } from "../../phone/icons";

export interface OptionListItem<T extends string | number> {
  id: T;
  label: string;
  meta?: string;
}

export interface OptionListProps<T extends string | number> {
  open: boolean;
  label: string;
  options: readonly OptionListItem<T>[];
  value?: T;
  onPick: (id: T) => void;
  onClose: () => void;
}

export function OptionListLayer<T extends string | number>({ variant, open, label, options, value, onPick, onClose }: OptionListProps<T> & { variant: "dialog" | "overlay" }) {
  const isDialog = variant === "dialog";
  const list = useRef<HTMLUListElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(open);
  const [leaving, setLeaving] = useState(false);

  if (!isDialog && open && !shown) {
    setShown(true);
    if (leaving) setLeaving(false);
  }

  useLayoutEffect(() => {
    if (!isDialog || !open) return;
    const at = list.current?.querySelector<HTMLElement>("[aria-current]");
    if (at && list.current) list.current.scrollTop = at.offsetTop - list.current.clientHeight / 2 + at.offsetHeight / 2;
  }, [isDialog, open]);

  useEffect(() => {
    if (isDialog) return;
    if (open) { setShown(true); setLeaving(false); }
    else if (shown) {
      setLeaving(true);
      const t = window.setTimeout(() => { setShown(false); setLeaving(false); }, 180);
      return () => window.clearTimeout(t);
    }
  }, [isDialog, open]); // eslint-disable-line react-hooks/exhaustive-deps

  useLayer(panel, !isDialog && open && shown, onClose, { modal: true });

  useEffect(() => {
    if (!isDialog && open && shown) panel.current?.querySelector<HTMLElement>("[aria-current='true']")?.scrollIntoView({ block: "center" });
  }, [isDialog, open, shown]);

  const items = options.map((o) => (
    <li key={o.id}>
      <button type="button" aria-current={isDialog ? (o.id === value || undefined) : o.id === value} onClick={() => onPick(o.id)}>
        {isDialog ? <><span>{o.label}</span>{o.meta && <span className="dk-list-meta">{o.meta}</span>}</> : o.label}
      </button>
    </li>
  ));

  if (isDialog) {
    return (
      <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
        <DialogBackdrop className="dk-list-backdrop" />
        <DialogContent
          className="dk-list"
          initialFocus={() => list.current?.querySelector<HTMLElement>("[aria-current]") ?? list.current?.querySelector<HTMLElement>("button") ?? null}
        >
          <DialogTitle className="dk-sr">{label}</DialogTitle>
          <ul ref={list} className="dk-list-items">{items}</ul>
          <DialogClose className="dk-list-close" aria-label="Close"><IconClose size={28} stroke={2} /></DialogClose>
        </DialogContent>
      </Dialog>
    );
  }
  if (!shown) return null;
  return createPortal(
    <div className="ph-list-overlay scheme-dark" ref={panel} role="dialog" aria-modal aria-label={label} data-leaving={leaving || undefined} tabIndex={-1}>
      <div className="ph-list-scroll"><ul>{items}</ul></div>
      <button type="button" className="ph-list-close" aria-label="Close" onClick={onClose}><IconClose size={28} stroke={2.2} /></button>
    </div>,
    document.querySelector(".ph") ?? document.body,
  );
}
