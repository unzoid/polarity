import { useMutation } from "@tanstack/react-query";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useAccount } from "../../lib/account";
import { useLocale, useT } from "../../lib/i18n";
import { PAGE_SECTIONS, sectionOf, type PageId } from "../../lib/settings";
import { searchSettings, SETTINGS, type SettingEntry } from "../../lib/settings/catalog";
import { tvModeAvailable } from "../../tv/tvMode";
import type { Icon as IconT } from "../icons";
import { FamilyConfirmTray, FamilyWarningIcon } from "../settings/FamilyTray";
import { PAGES } from "../settings/pages";
import { ExpandRow, FormRow, PhoneChoiceButton, type Expandable } from "../settings/rows";
import { Button } from "../ui/Button";
import { Switch } from "../ui/Switch";

const ROW_LABELS = ".settings-row-title, .settings-group-title, .sub-setting-label, .shortcut-label";
const ROW_BOXES = ".settings-row, .settings-group-title, .sub-setting, .shortcut-row";
const hitTimers = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

/** Scrolls to the row (or section) for `entry`; a row that isn't shown falls back to its section's heading. False when neither is in `root` yet. */
export function revealSetting(root: HTMLElement, entry: SettingEntry): boolean {
  const sectionEl = (id: string) => root.querySelector<HTMLElement>(`[data-section="${CSS.escape(id)}"]`);
  const section = sectionEl(entry.id);
  if (section) {
    section.scrollIntoView({ block: "start" });
    return true;
  }
  const marked = root.querySelector<HTMLElement>(`[data-setting="${CSS.escape(entry.id)}"]`);
  const label = marked ?? [...root.querySelectorAll<HTMLElement>(ROW_LABELS)].find((el) => el.textContent?.trim() === entry.title);
  if (!label) {
    const home = sectionOf(entry.page, entry.id);
    const heading = home && sectionEl(home.id);
    if (!heading) return false;
    heading.scrollIntoView({ block: "start" });
    return true;
  }
  const box = marked ?? label.closest<HTMLElement>(ROW_BOXES) ?? label;
  const expand = box.classList.contains("settings-expand") ? box : box.closest<HTMLElement>(".settings-expand");
  if (expand?.dataset.open === "false") expand.querySelector<HTMLButtonElement>('.settings-row-button[aria-expanded="false"]')?.click();
  box.scrollIntoView({ block: "center" });
  clearTimeout(hitTimers.get(box));
  box.removeAttribute("data-search-hit");
  void box.offsetWidth;
  box.setAttribute("data-search-hit", "");
  const unmark = () => {
    clearTimeout(hitTimers.get(box));
    box.removeEventListener("animationend", unmark);
    box.removeEventListener("animationcancel", unmark);
    box.removeAttribute("data-search-hit");
  };
  box.addEventListener("animationend", unmark);
  box.addEventListener("animationcancel", unmark);
  hitTimers.set(box, setTimeout(unmark, 1400));
  return true;
}

const TV_ONLY = new Set(["tvMode", "showTvButton"]);

/** Shared page/section/search/reveal state for both desktop SettingsOverlay and PhoneFamilySettings. */
export function useSettingsShell({
  visible,
  requested,
  requestedSettingId,
  initialPage,
  transform,
  onReset,
}: {
  visible: boolean;
  requested: PageId | null | undefined;
  requestedSettingId?: string | null;
  initialPage?: PageId;
  transform: (entries: SettingEntry[]) => SettingEntry[];
  onReset?: (asked: boolean) => void;
}) {
  const { locale } = useLocale();
  const account = useAccount();
  const pages = useMemo(() => (account.enabled ? PAGES : PAGES.filter((p) => p.id !== "account")), [account.enabled]);
  const fallback = pages.find((p) => p.id === "playback")?.id ?? pages[0].id;
  const [page, setPage] = useState<PageId>(() => {
    if (requested && pages.some((p) => p.id === requested)) return requested;
    if (initialPage && initialPage !== "account" && pages.some((p) => p.id === initialPage)) return initialPage;
    return fallback;
  });
  const [sectionId, setSectionId] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [target, setTarget] = useState<{ entry: SettingEntry } | null>(null);

  useEffect(() => {
    if (!visible) return;
    const asked = !!requested && pages.some((p) => p.id === requested);
    const nextPage = asked ? requested : page === "account" ? fallback : page;
    if (asked) setPage(requested);
    else if (page === "account") setPage(fallback);
    const nextSection = requestedSettingId ? (sectionOf(nextPage, requestedSettingId)?.id ?? null) : null;
    setSectionId(nextSection);
    setQuery("");
    if (requestedSettingId) {
      const def = SETTINGS.find((d) => d.id === requestedSettingId);
      setTarget({
        entry: def
          ? { id: def.id, title: def.title, page: def.page, keywords: def.keywords }
          : { id: requestedSettingId, title: requestedSettingId, page: nextPage },
      });
    } else {
      setTarget(null);
    }
    onReset?.(asked || !!requestedSettingId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visible, requested, requestedSettingId]);

  const pageOf = (id: PageId) => pages.find((p) => p.id === id) ?? pages[0];
  const section = PAGE_SECTIONS[page]?.find((s) => s.id === sectionId) ?? null;
  const current = pageOf(page);
  const searching = query.trim() !== "";
  const results = useMemo(
    () =>
      searching
        ? transform(searchSettings(query, (id) => pageOf(id).label, new Set(pages.map((p) => p.id)))).filter((e) => tvModeAvailable || !TV_ONLY.has(e.id))
        : [],
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [searching, query, pages, transform, locale],
  );

  return { account, pages, page, setPage, sectionId, setSectionId, section, current, pageOf, query, setQuery, searching, results, target, setTarget };
}

export function useSyncedField(saved: string | null | undefined, fallback = "") {
  const [value, setValue] = useState(saved ?? fallback);
  useEffect(() => setValue(saved ?? fallback), [saved, fallback]);
  return [value, setValue] as const;
}

export function useCopied(ms = 1600) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), ms);
    return () => window.clearTimeout(t);
  }, [copied, ms]);
  return { copied, copy: (text: string) => void navigator.clipboard.writeText(text).then(() => setCopied(true), () => {}) };
}

export function PhoneConfirmRow({ setting, "data-setting": dataSetting, title, value, disabled, warnIcon = true, trayTitle, description, confirmLabel, pending, error, open: controlledOpen, onOpenChange, onConfirm }: {
  setting?: string; "data-setting"?: string; title: string; value?: string; disabled?: boolean; warnIcon?: boolean; trayTitle: string; description: string;
  confirmLabel: string; pending?: boolean; error?: string | null; open?: boolean; onOpenChange?: (open: boolean) => void; onConfirm: () => void;
}) {
  const [innerOpen, setInnerOpen] = useState(false);
  const open = controlledOpen ?? innerOpen;
  const setOpen = onOpenChange ?? setInnerOpen;
  return (
    <>
      <PhoneChoiceButton setting={dataSetting ?? setting} lead={<FamilyWarningIcon size={21} className={`settings-row-icon${warnIcon && !disabled ? " ft-warn-ico" : ""}`} />} title={title} value={value} open={open} disabled={disabled} dots={!disabled} onClick={() => setOpen(true)} />
      <FamilyConfirmTray open={open} onClose={() => setOpen(false)} title={trayTitle} description={description} confirmLabel={confirmLabel} pending={pending} error={error} onConfirm={() => { onConfirm(); if (controlledOpen === undefined) setOpen(false); }} />
    </>
  );
}

export function SubToggleRow({ title, caption, checked, disabled, onChange }: { title: string; caption?: string; checked: boolean; disabled?: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="settings-subrow">
      {caption ? <span className="settings-subrow-text"><span className="settings-subrow-title">{title}</span><span className="settings-subrow-caption">{caption}</span></span> : <span className="settings-subrow-title">{title}</span>}
      <Switch checked={checked} disabled={disabled} onChange={onChange} />
    </label>
  );
}

export function LinkedServiceRow({ icon, title, setting, "data-setting": dataSetting, state, accountName, linkedNote, ready, unconfiguredNote, onUnlink, linkedContent, signedOutContent, footer, ...expand }: Expandable & {
  icon: IconT; title: string; setting?: string; "data-setting"?: string; state: "linked" | "none" | "expired" | "refused" | undefined; accountName?: string;
  linkedNote: string; ready: boolean; unconfiguredNote: string; onUnlink: () => Promise<unknown>; linkedContent: ReactNode; signedOutContent: ReactNode; footer?: ReactNode;
}) {
  const t = useT();
  const unlink = useMutation({ mutationFn: onUnlink });
  if (state === undefined) return null;
  const linkedPrefix = accountName ? t("settings.services.linkedAs", { name: "\0" }).split("\0") : null;
  return (
    <ExpandRow icon={icon} title={title} setting={dataSetting ?? setting} value={state === "linked" ? t("settings.services.linked") : state === "none" ? t("common.off") : t("settings.services.signInAgain")} {...expand}>
      {state === "linked" && accountName && linkedPrefix ? (
        <>
          <p className="settings-expand-text">{linkedPrefix[0]}<strong>{accountName}</strong>{linkedPrefix[1] ?? ""} {linkedNote}</p>
          <div className="settings-expand-form">
            <Button variant="danger" disabled={unlink.isPending} onClick={() => unlink.mutate()}>{unlink.isPending ? t("settings.services.unlinking") : t("settings.services.unlink")}</Button>
          </div>
          {linkedContent}
        </>
      ) : !ready ? (
        <p className="settings-expand-text">{unconfiguredNote}</p>
      ) : (
        signedOutContent
      )}
      {footer}
      {unlink.isError && <p className="settings-expand-text settings-error">{t("settings.services.unlinkError")}</p>}
    </ExpandRow>
  );
}

export function PasteSignIn({ intro, openLabel, onOpen, placeholder, ariaLabel, onLink, formatError }: {
  intro: string; openLabel: string; onOpen: () => void; placeholder: string; ariaLabel: string; onLink: (text: string) => Promise<unknown>; formatError: (err: unknown) => string;
}) {
  const t = useT();
  const [text, setText] = useState("");
  const signIn = useMutation({ mutationFn: onLink, onSuccess: () => setText("") });
  return (
    <>
      <p className="settings-expand-text">{intro}</p>
      <div className="settings-expand-form"><Button variant="glass" onClick={onOpen}>{openLabel}</Button></div>
      <FormRow look="expand" type="password" placeholder={placeholder} aria-label={ariaLabel} autoComplete="off" value={text} onChange={(v) => { setText(v); signIn.reset(); }} submit={t("settings.services.link")} pending={signIn.isPending} pendingLabel={t("settings.services.linking")} onSubmit={(v) => signIn.mutate(v)} />
      {signIn.error && <p className="settings-expand-text settings-error">{formatError(signIn.error)}</p>}
    </>
  );
}
