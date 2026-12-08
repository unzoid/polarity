import { Fragment, useEffect, useState, type ReactNode } from "react";
import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { usePresence } from "../lib/ui";
import { dismissUpdate, downloadUpdate, installUpdate, releaseUrl, takeWhatsNew, useUpdate, useUpdateDismissed, type WhatsNew } from "../lib/updater";
import { Close } from "./icons";
import { Sheet } from "./Sheet";
import { Button, IconButton } from "./ui/Button";
import { TOAST_OUT_MS, Toast } from "./ui/Toast";
import { Tip } from "./ui/Tooltip";

export function UpdateToast({ hidden }: { hidden: boolean }) {
  const t = useT();
  const s = useUpdate();
  const dismissed = useUpdateDismissed();
  const [notes, setNotes] = useState(false);

  const version = "version" in s ? s.version : null;
  const active = !hidden && version !== null && dismissed !== version && (s.phase === "available" || s.phase === "downloading" || s.phase === "ready" || s.phase === "installing") ? s : null;
  const { shown, leaving } = usePresence(active, TOAST_OUT_MS);

  return (
    <>
      {shown && (
        <Toast
          className="update-toast" leaving={leaving} data-phase={shown.phase}
          icon={
            <svg className="toast-icon update-icon" viewBox="0 0 24 24" width={24} height={24} fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
              <circle cx="12" cy="12" r="9" /><path d="M12 7.5v8M8.5 12.5 12 16l3.5-3.5" />
            </svg>
          }
          actions={
            <>
              {(shown.phase === "available" || shown.phase === "ready") && shown.notes && <Button variant="glass" className="toast-action" onClick={() => setNotes(true)}>{t("common.updates.whatsNew")}</Button>}
              {shown.phase === "available" && <Button variant="primary" className="toast-action" onClick={() => void downloadUpdate()}>{t("common.updates.updateButton")}</Button>}
              {shown.phase === "ready" && <Button variant="primary" className="toast-action" onClick={() => void installUpdate()}>{t("common.updates.restartNow")}</Button>}
              {shown.phase !== "installing" && (
                <Tip content={shown.phase === "ready" ? t("common.updates.laterTip") : t("common.dismiss")} side="top">
                  <IconButton label={shown.phase === "ready" ? t("common.updates.later") : t("common.dismiss")} onClick={dismissUpdate}><Close size={18} /></IconButton>
                </Tip>
              )}
            </>
          }
        >
          {shown.phase === "available" && <strong>{t("common.updates.available", { name: shown.name })}</strong>}
          {shown.phase === "downloading" && (
            <>
              <strong>{t("common.updates.downloading", { name: shown.name })}</strong>
              <span>{shown.progress == null ? t("common.updates.starting") : `${Math.round(shown.progress * 100)}%`}</span>
              <span className="update-progress" aria-hidden><span style={{ transform: `scaleX(${shown.progress ?? 0.04})` }} /></span>
            </>
          )}
          {shown.phase === "ready" && <><strong>{t("common.updates.ready", { name: shown.name })}</strong><span>{t("common.updates.readyBody")}</span></>}
          {shown.phase === "installing" && <><strong>{t("common.updates.installing", { name: shown.name })}</strong><span>{t("common.updates.installingBody")}</span></>}
        </Toast>
      )}
      <Sheet open={notes && "notes" in s} onClose={() => setNotes(false)} title={version ? t("common.updates.whatsNewInVersion", { version }) : t("common.updates.whatsNew")}>
        <div className="whats-new">
          <ReleaseNotes text={"notes" in s ? s.notes : ""} />
          <a className="whats-new-link" href={releaseUrl(version ?? undefined)} onClick={openExternally}>{t("common.updates.fullReleaseNotes")}</a>
        </div>
      </Sheet>
    </>
  );
}

export function WhatsNewSheet() {
  const t = useT();
  const [info, setInfo] = useState<WhatsNew | null>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    let live = true;
    void takeWhatsNew().then((w) => { if (live && w) { setInfo(w); setOpen(true); } });
    return () => { live = false; };
  }, []);
  return (
    <Sheet open={open && !!info} onClose={() => setOpen(false)} title={t("common.updates.updatedTitle", { version: info?.version ?? "" })} subtitle={info ? t("common.updates.updatedFrom", { previous: info.previous }) : undefined}>
      <div className="whats-new">
        {info?.notes ? <ReleaseNotes text={info.notes} /> : <p>{t("common.updates.fixesAndImprovements")}</p>}
        <div className="whats-new-actions">
          <Button variant="primary" onClick={() => setOpen(false)}>{t("common.updates.gotIt")}</Button>
          <a className="whats-new-link" href={releaseUrl(info?.version)} onClick={openExternally}>{t("common.updates.fullReleaseNotes")}</a>
        </div>
      </div>
    </Sheet>
  );
}

const openExternally = (e: React.MouseEvent<HTMLAnchorElement>) => { e.preventDefault(); void api.openExternal(e.currentTarget.href); };

export function ReleaseNotes({ text }: { text: string }) {
  const blocks: ReactNode[] = [];
  let list: string[] = [];
  const flush = () => {
    if (list.length) blocks.push(<ul key={blocks.length}>{list.map((l, i) => <li key={i}>{inline(l)}</li>)}</ul>);
    list = [];
  };
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    const bullet = line.match(/^[-*•]\s+(.*)/);
    if (bullet) { list.push(bullet[1]); continue; }
    flush();
    if (!line) continue;
    const heading = line.match(/^#+\s+(.*)/);
    blocks.push(heading ? <h3 key={blocks.length}>{inline(heading[1])}</h3> : <p key={blocks.length}>{inline(line)}</p>);
  }
  flush();
  return <div className="release-notes">{blocks}</div>;
}

const inline = (s: string) =>
  s.split(/(\*\*[^*]+\*\*|`[^`]+`)/).map((part, i) =>
    part.startsWith("**") ? <strong key={i}>{part.slice(2, -2)}</strong> : part.startsWith("`") ? <code key={i}>{part.slice(1, -1)}</code> : <Fragment key={i}>{part}</Fragment>,
  );
