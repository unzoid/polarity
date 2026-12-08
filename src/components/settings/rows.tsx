import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import { PAGE_SECTIONS, type PageId } from "../../lib/settings/pages";
import { prefersReducedMotion, springs, useFormFactor } from "../../lib/ui";
import { ChevronRight, type Icon as IconT } from "../icons";
import { SliderField } from "../SliderField";
import { Button, type ButtonVariant } from "../ui/Button";
import { Switch } from "../ui/Switch";
import { TextField, type TextFieldProps } from "../ui/TextField";
import { FamilyTray, MoreDots } from "./FamilyTray";
import { SECTION_ICONS } from "./pages";

export function Card({ title, footer, setting, "data-setting": dataSetting, children }: {
  title?: string; footer?: ReactNode; setting?: string; "data-setting"?: string; children: ReactNode;
}) {
  return (
    <section className="settings-group" data-setting={dataSetting ?? setting}>
      {title && <h2 className="settings-group-title">{title}</h2>}
      <div className="settings-card">{children}</div>
      {footer && <p className="settings-footer">{footer}</p>}
    </section>
  );
}

export function RowText({ title, caption, status }: { title: string; caption?: ReactNode; status?: string | null }) {
  return (
    <span className="settings-row-text">
      <span className="settings-row-title">{title}</span>
      {(caption || status) && <span className="settings-row-caption">{caption}{status && <span className="settings-row-status">{status}</span>}</span>}
    </span>
  );
}

export function PhoneChoiceButton({ setting, "data-setting": dataSetting, lead, title, caption, value, open, disabled, dots = true, onClick }: {
  setting?: string; "data-setting"?: string; lead?: ReactNode; title: string; caption?: ReactNode; value?: ReactNode; open: boolean; disabled?: boolean; dots?: boolean; onClick: () => void;
}) {
  return (
    <button type="button" className="settings-row settings-row-button ft-choice-row" data-setting={dataSetting ?? setting} disabled={disabled} aria-haspopup="dialog" aria-expanded={open} onClick={onClick}>
      {lead}
      <RowText title={title} caption={caption} />
      <span className="ft-choice-right">{value != null && <span className="ft-choice-value">{value}</span>}{dots && <MoreDots size={16} className="ft-choice-dots" />}</span>
    </button>
  );
}

export function ToggleRow({ setting, "data-setting": dataSetting, title, caption, status, checked, onChange, disabled }: {
  setting?: string; "data-setting"?: string; title: string; caption?: string; status?: string | null; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean;
}) {
  return <label className="settings-row" data-setting={dataSetting ?? setting}><RowText title={title} caption={caption} status={status} /><Switch checked={checked} disabled={disabled} onChange={onChange} /></label>;
}

export function PickRow({ setting, "data-setting": dataSetting, title, caption, children }: {
  setting?: string; "data-setting"?: string; title: string; caption?: string; children: ReactNode;
}) {
  return <div className="settings-row" data-setting={dataSetting ?? setting}><RowText title={title} caption={caption} />{children}</div>;
}

export function ActionRow({ setting, "data-setting": dataSetting, title, caption, label, glyph, variant, onClick, disabled, pending, pendingLabel }: {
  setting?: string; "data-setting"?: string; title: string; caption?: ReactNode; label: ReactNode; glyph?: ReactNode; variant?: ButtonVariant; onClick: () => void; disabled?: boolean; pending?: boolean; pendingLabel?: ReactNode;
}) {
  return (
    <div className="settings-row" data-setting={dataSetting ?? setting}>
      <RowText title={title} caption={caption} />
      <Button variant={variant} disabled={disabled || pending} onClick={onClick}>{glyph}{pending ? (pendingLabel ?? label) : label}</Button>
    </div>
  );
}

export function FormRow({
  setting, "data-setting": dataSetting, title, trayTitle, trayHint, emptyValue, icon: Icon, value, onChange, onSubmit, saved,
  tidy = (v) => v.trim(), submit, glyph, pending, pendingLabel, error, look = "row", spellCheck = false, ...field
}: Omit<TextFieldProps, "onSubmit" | "look"> & {
  setting?: string; "data-setting"?: string; title?: string; trayTitle?: string; trayHint?: string; emptyValue?: string; icon?: IconT;
  onSubmit: (value: string) => void | boolean | Promise<boolean | void>; saved?: string; tidy?: (value: string) => string; submit?: ReactNode;
  glyph?: ReactNode; pending?: boolean; pendingLabel?: ReactNode; error?: ReactNode; look?: "row" | "expand";
}) {
  const t = useT();
  const resolvedEmpty = emptyValue ?? t("common.add");
  const resolvedSubmit = submit ?? t("common.save");
  const resolvedSetting = dataSetting ?? setting;
  const phone = useFormFactor().form === "phone";
  const [trayOpen, setTrayOpen] = useState(false);
  const submitSeq = useRef(0);
  const waitingPending = useRef(false);
  const sawPending = useRef(false);
  const next = tidy(value);
  const ready = saved === undefined ? next !== "" : next !== saved;
  const btnText = <>{glyph}{pending ? (pendingLabel ?? resolvedSubmit) : resolvedSubmit}</>;

  useEffect(() => () => { submitSeq.current++; }, []);

  useEffect(() => {
    if (!trayOpen) {
      waitingPending.current = false;
      sawPending.current = false;
      return;
    }
    if (!waitingPending.current) return;
    if (pending) {
      sawPending.current = true;
    } else if (sawPending.current) {
      waitingPending.current = false;
      sawPending.current = false;
      if (!error) setTrayOpen(false);
    }
  }, [trayOpen, pending, error]);

  if (phone && look === "row") {
    const rowTitle = title ?? (typeof field["aria-label"] === "string" ? field["aria-label"] : typeof resolvedSubmit === "string" ? resolvedSubmit : t("common.edit"));
    const closeTray = () => {
      submitSeq.current++;
      waitingPending.current = false;
      sawPending.current = false;
      setTrayOpen(false);
    };
    return (
      <>
        <PhoneChoiceButton setting={resolvedSetting} lead={Icon && <Icon className="settings-row-icon" size={20} strokeWidth={1.9} />} title={rowTitle} value={saved?.trim() || resolvedEmpty} open={trayOpen} onClick={() => setTrayOpen(true)} />
        <FamilyTray open={trayOpen} onClose={closeTray} title={trayTitle ?? rowTitle} stepKey={rowTitle}>
          {trayHint && <p className="ft-desc">{trayHint}</p>}
          <form
            className="ft-input-form"
            onSubmit={(e) => {
              e.preventDefault();
              if (!ready || pending) return;
              const seq = ++submitSeq.current;
              const res = onSubmit(next);
              if (res && typeof (res as Promise<unknown>).then === "function") {
                void (res as Promise<boolean | void>).then(
                  (ok) => {
                    if (submitSeq.current === seq && ok !== false) setTrayOpen(false);
                  },
                  () => {},
                );
                return;
              }
              if (res === false) return;
              if (pending === undefined) {
                if (!error) setTrayOpen(false);
              } else {
                waitingPending.current = true;
                sawPending.current = false;
              }
            }}
          >
            <TextField value={value} onChange={onChange} spellCheck={spellCheck} autoFocus {...field} />
            {error && <p className="ft-desc ft-desc-error" role="alert">{error}</p>}
            <div className="ft-actions"><button type="submit" className="ft-pill ft-pill-cta" disabled={!ready || pending}>{btnText}</button></div>
          </form>
        </FamilyTray>
      </>
    );
  }

  return (
    <>
      <form className={look === "row" ? "settings-row" : "settings-expand-form"} data-setting={resolvedSetting} onSubmit={(e) => { e.preventDefault(); if (ready && !pending) void onSubmit(next); }}>
        <TextField value={value} onChange={onChange} spellCheck={spellCheck} {...field} />
        <Button variant="primary" disabled={!ready || pending}>{btnText}</Button>
      </form>
      {error && <p className="settings-error settings-card-pad">{error}</p>}
    </>
  );
}

export function NumberRow({ setting, "data-setting": dataSetting, title, caption, ...slider }: {
  setting?: string; "data-setting"?: string; title: string; caption?: string; value: number; min: number; max: number; step?: number; unit?: string; zero?: string; disabled?: boolean; onChange: (n: number) => void;
}) {
  return <PickRow setting={dataSetting ?? setting} title={title} caption={caption}><SliderField label={title} {...slider} /></PickRow>;
}

export type Expandable = { open: boolean; onToggle: () => void };

export function ExpandRow({ icon: Icon, lead, title, caption, value, open, onToggle, setting, "data-setting": dataSetting, accessory, handle, inline, children }: Expandable & {
  setting?: string; "data-setting"?: string; icon?: IconT; lead?: ReactNode; title: string; caption?: ReactNode; value?: ReactNode; accessory?: ReactNode; handle?: ReactNode; inline?: boolean; children: ReactNode;
}) {
  const resolvedSetting = dataSetting ?? setting;
  const phone = useFormFactor().form === "phone";
  const iconNode = lead ?? (Icon && <Icon className="settings-row-icon" size={20} strokeWidth={1.9} />);
  const head = (row: ReactNode, acc?: ReactNode) =>
    acc || handle ? <div className="settings-expand-head">{row}{handle && <div className="settings-expand-handle">{handle}</div>}{acc && <div className="settings-expand-accessory">{acc}</div>}</div> : row;

  if (phone && !inline) {
    return (
      <div className="settings-expand" data-open={open} data-setting={resolvedSetting}>
        {head(<PhoneChoiceButton lead={iconNode} title={title} caption={caption} value={value} open={open} onClick={onToggle} />)}
        <FamilyTray open={open} onClose={onToggle} title={title} stepKey={title}><div className="ft-tray-body">{children}</div></FamilyTray>
      </div>
    );
  }

  return (
    <div className="settings-expand" data-open={open} data-setting={resolvedSetting}>
      {head(
        <button className="settings-row settings-row-button" aria-expanded={open} onClick={onToggle} data-accessory={accessory ? "" : undefined}>
          {iconNode}
          <RowText title={title} caption={caption} />
          {value != null && <span className="settings-row-value">{value}</span>}
          <ChevronRight className="settings-chevron" size={18} strokeWidth={2.25} />
        </button>,
        accessory,
      )}
      <AnimatePresence initial={false}>
        {open && (
          <motion.div className="settings-expand-reveal" initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }} exit={{ height: 0, opacity: 0 }} transition={prefersReducedMotion() ? { duration: 0 } : { ...springs.sheet, opacity: { duration: 0.18 } }}>
            <div className="settings-expand-body">{children}</div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export function LinkRow({ setting, "data-setting": dataSetting, icon: Icon, title, caption, onClick }: {
  setting?: string; "data-setting"?: string; icon?: IconT; title: string; caption?: string; onClick: () => void;
}) {
  return (
    <button className="settings-row settings-row-button" data-setting={dataSetting ?? setting} onClick={onClick}>
      {Icon && <Icon className="settings-row-icon" size={20} strokeWidth={1.9} />}
      <RowText title={title} caption={caption} />
      <ChevronRight className="settings-chevron" size={18} strokeWidth={2.25} />
    </button>
  );
}

/** `section` for a page shown whole: every section in turn under its own heading (the computer's window). */
export const ALL_SECTIONS = "*";

/** `section`: one section's id (the phone's pushed view), `ALL_SECTIONS`, or null for the list of sections. */
export type SectionProps = { section: string | null; openSection: (id: string) => void };

export function SectionList({ page, openSection }: { page: PageId; openSection: (id: string) => void }) {
  useT();
  return <Card>{(PAGE_SECTIONS[page] ?? []).map((s) => <LinkRow key={s.id} icon={SECTION_ICONS[s.id]} title={s.label} caption={s.caption} onClick={() => openSection(s.id)} />)}</Card>;
}

/** A sectioned page: the list of its sections, one of them, or all of them one after another. */
export function Sections({ page, section, openSection, render }: SectionProps & { page: PageId; render: (id: string) => ReactNode }) {
  useT();
  if (section === ALL_SECTIONS) {
    return (PAGE_SECTIONS[page] ?? []).map((s) => (
      <section key={s.id} className="settings-section" data-section={s.id} aria-labelledby={`settings-section-${s.id}`}>
        <h2 className="settings-section-title" id={`settings-section-${s.id}`}>{s.label}</h2>
        {render(s.id)}
      </section>
    ));
  }
  if (section) return render(section);
  return <SectionList page={page} openSection={openSection} />;
}

export function useExpanded(initial: () => string | null = () => null) {
  const [open, setOpen] = useState<string | null>(initial);
  return (id: string): Expandable => ({ open: open === id, onToggle: () => setOpen((o) => (o === id ? null : id)) });
}
