import { Menu as Base } from "@base-ui/react/menu";
import { createContext, useContext, type ComponentProps, type CSSProperties, type ReactNode } from "react";
import { Check, ChevronRight } from "../icons";

export type MenuLook = "compact" | "roomy";
const LookContext = createContext<MenuLook>("compact");

export const MenuRoot = Base.Root;
export const MenuTrigger = Base.Trigger;

type Positioning = Pick<ComponentProps<typeof Base.Positioner>, "anchor" | "side" | "align" | "sideOffset" | "alignOffset" | "collisionPadding">;
export type MenuPopupProps = Positioning & { look?: MenuLook; "aria-label"?: string; className?: string; style?: CSSProperties; backdrop?: ReactNode; children: ReactNode };

export function MenuPopup({ look = "compact", "aria-label": label, className, style, backdrop, children, ...positioning }: MenuPopupProps) {
  return (
    <Base.Portal>
      <Base.Positioner className="select-positioner" {...positioning}>
        <Base.Popup className={`menu menu-${look}${className ? ` ${className}` : ""}`} style={style} aria-label={label}>
          {backdrop}
          <LookContext.Provider value={look}>{children}</LookContext.Provider>
        </Base.Popup>
      </Base.Positioner>
    </Base.Portal>
  );
}

export function MenuHeader({ title, detail }: { title: ReactNode; detail?: ReactNode }) {
  return (
    <div className="menu-head">
      <strong>{title}</strong>
      {detail && <span>{detail}</span>}
    </div>
  );
}

export type MenuItemProps = { icon?: ReactNode; children: ReactNode; onClick: () => void; disabled?: boolean; meta?: ReactNode; closeOnClick?: boolean; danger?: boolean };

export function MenuItem({ icon, children, onClick, disabled, meta, closeOnClick, danger }: MenuItemProps) {
  const roomy = useContext(LookContext) === "roomy";
  return (
    <Base.Item className={roomy ? "menu-roomy-item" : "menu-item"} disabled={disabled} onClick={onClick} closeOnClick={closeOnClick} data-danger={danger || undefined}>
      {icon}
      {roomy ? children : <span>{children}</span>}
      {!roomy && meta != null && <span className="menu-meta tabular">{meta}</span>}
    </Base.Item>
  );
}

export function MenuCheckItem({ checked, onCheckedChange, children, meta }: { checked: boolean; onCheckedChange: (checked: boolean) => void; children: ReactNode; meta?: ReactNode }) {
  return (
    <Base.CheckboxItem className="menu-item menu-check-item" checked={checked} closeOnClick={false} onCheckedChange={onCheckedChange}>
      <span className="menu-check" aria-hidden><Check /></span>
      <span className="menu-check-label">{children}</span>
      {meta != null && <span className="menu-meta tabular">{meta}</span>}
    </Base.CheckboxItem>
  );
}

export function MenuSeparator() {
  return <Base.Separator className="menu-sep" />;
}

export function MenuSub({ icon, label, children, popupClassName }: { icon?: ReactNode; label: ReactNode; children: ReactNode; popupClassName?: string }) {
  return (
    <Base.SubmenuRoot>
      <Base.SubmenuTrigger className="menu-item">
        {icon}
        <span>{label}</span>
        <ChevronRight className="menu-chevron" />
      </Base.SubmenuTrigger>
      <MenuPopup sideOffset={0} alignOffset={-5} collisionPadding={12} className={popupClassName}>
        {children}
      </MenuPopup>
    </Base.SubmenuRoot>
  );
}
