import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useRef, useState } from "react";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { useT } from "../../lib/i18n";
import { createPlaylistOf, isLetterboxdListLink, listFilms, matchFilm, MAX_PLAYLISTS, yearOf, type LetterboxdFilm } from "../../lib/library";
import { concurrency } from "../../lib/net";
import type { MetaPreview } from "../../lib/types";
import { useFormFactor } from "../../lib/ui";
import { Close, Download } from "../icons";
import { FamilyTray } from "../settings/FamilyTray";
import { Button, iconButtonClass } from "../ui/Button";
import { TextField } from "../ui/TextField";

interface Entry { film: LetterboxdFilm; found?: MetaPreview; choices: MetaPreview[]; picked?: MetaPreview; }
interface Read { name: string; entries: Entry[]; truncated: boolean; }
type StepState = { kind: "reading" } | { kind: "finding"; done: number; total: number } | null;

const SEARCHES = 2;
const titled = (name: string, year?: number) => (year ? `${name} (${year})` : name);

export function ImportPlaylistDialog({ open, onClose, onCreated }: { open: boolean; onClose: () => void; onCreated: (id: string) => void }) {
  const t = useT();
  const [link, setLink] = useState("");
  const [step, setStep] = useState<StepState>(null);
  const [error, setError] = useState<string | null>(null);
  const [read, setRead] = useState<Read | null>(null);
  const run = useRef(0);
  const phone = useFormFactor().form === "phone";

  useEffect(() => {
    if (!open) {
      run.current++;
      setStep(null);
    }
  }, [open]);
  useEffect(() => () => { run.current++; }, []);

  const reset = () => { run.current++; setStep(null); setError(null); setRead(null); };
  const close = () => { reset(); setLink(""); onClose(); };

  const start = async () => {
    const mine = ++run.current;
    const live = () => run.current === mine;
    setError(null);
    setRead(null);
    try {
      setStep({ kind: "reading" });
      const list = await api.letterboxdList(link.trim());
      if (!live()) return;
      if (!list.films.length) {
        setError(t("library.import.noFilms"));
        return;
      }
      const entries: Entry[] = listFilms(list.films).map((film) => ({ film, choices: [] }));
      const search = concurrency(SEARCHES);
      let done = 0;
      setStep({ kind: "finding", done: 0, total: entries.length });
      await Promise.all(
        entries.map((e) =>
          search(async () => {
            if (!live()) return;
            const m = await matchFilm(e.film, (q, y) => (live() ? api.searchMovies(q, y) : Promise.resolve([]))).catch(() => ({ choose: [] as MetaPreview[] }));
            if ("found" in m) e.found = m.found;
            else e.choices = m.choose;
            if (live()) setStep({ kind: "finding", done: ++done, total: entries.length });
          }),
        ),
      );
      if (live()) setRead({ name: list.name, entries, truncated: list.truncated });
    } catch (e) {
      if (live()) setError(errorMessage(e));
    } finally {
      if (live()) setStep(null);
    }
  };

  const pick = (entry: Entry, film: MetaPreview) =>
    setRead((r) => r && { ...r, entries: r.entries.map((e) => (e === entry ? { ...e, picked: e.picked?.id === film.id ? undefined : film } : e)) });

  const create = () => {
    if (!read) return;
    const titles = read.entries.flatMap((e) => (e.found ?? e.picked ? [(e.found ?? e.picked)!] : []));
    const made = createPlaylistOf(read.name, titles);
    if (!made) return setError(t("library.playlist.limitError", { count: MAX_PLAYLISTS }));
    close();
    onCreated(made.id);
  };

  const busy = step !== null;
  const valid = isLetterboxdListLink(link);
  const found = read?.entries.filter((e) => e.found).length ?? 0;
  const toPick = read?.entries.filter((e) => !e.found) ?? [];
  const chosen = found + toPick.filter((e) => e.picked).length;
  const stepText = step?.kind === "reading"
    ? t("library.import.reading")
    : step?.kind === "finding"
      ? t("library.import.findingProgress", { done: step.done, total: step.total })
      : null;
  const status = stepText ?? (link.trim() && !valid ? t("library.import.invalidLink") : "");
  const title = read ? read.name : t("library.playlist.import");
  const createLabel = chosen ? t("library.import.makePlaylist", { count: chosen }) : t("library.import.noFilmsToAdd");
  const intro = t("library.import.intro");
  const onSubmit = (e: React.FormEvent) => { e.preventDefault(); if (!busy && valid) void start(); };
  const onLink = (v: string) => { setLink(v); setError(null); };
  const summary = read && (
    <>
      {t("library.import.foundSummary", { found, count: read.entries.length })}
      {read.truncated && ` ${t("library.import.truncatedNote")}`}
      {toPick.length > 0 && ` ${t("library.import.pickRestNote")}`}
    </>
  );
  const picks = toPick.length > 0 && (
    <ul className="import-playlist-picks">
      {toPick.map((e) => (
        <li key={e.film.key}>
          <span className="import-playlist-film">{titled(e.film.name, e.film.year)}</span>
          {e.choices.length ? (
            <span className="import-playlist-choices">
              {e.choices.map((m) => (
                <button key={m.id} type="button" className="import-playlist-choice" aria-pressed={e.picked?.id === m.id} onClick={() => pick(e, m)}>
                  {titled(m.name, yearOf(m.releaseInfo))}
                </button>
              ))}
            </span>
          ) : <span className="import-playlist-none">{t("library.import.notFoundLeftOut")}</span>}
        </li>
      ))}
    </ul>
  );

  if (phone) {
    return (
      <FamilyTray open={open} onClose={close} title={title} stepKey={read ? "picks" : "link"}>
        {!read ? (
          <>
            <p className="ft-desc">{intro}</p>
            <form className="ft-input-form" onSubmit={onSubmit}>
              <input className="text-field" value={link} onChange={(e) => onLink(e.target.value)} placeholder={t("library.import.linkPlaceholder")} aria-label={t("library.import.linkAria")} inputMode="url" enterKeyHint="go" spellCheck={false} autoComplete="off" autoCapitalize="off" disabled={busy} autoFocus />
              <p className="ft-import-status" role="status">{status}</p>
              {error && <p className="ft-desc-error" role="alert">{error}</p>}
              <div className="ft-actions">
                <button type="submit" className="ft-pill ft-pill-cta" disabled={busy || !valid}>{busy ? t("library.import.importing") : t("library.import.action")}</button>
              </div>
            </form>
          </>
        ) : (
          <>
            <p className="ft-desc">{summary}</p>
            {picks}
            {error && <p className="ft-desc-error" role="alert">{error}</p>}
            <div className="ft-actions ft-actions-stack">
              <button type="button" className="ft-pill ft-pill-cta" disabled={!chosen} onClick={create}>{createLabel}</button>
              <button type="button" className="ft-pill ft-pill-secondary" onClick={reset}>{t("library.import.useAnotherLink")}</button>
            </div>
          </>
        )}
      </FamilyTray>
    );
  }

  return (
    <Dialog.Root open={open} onOpenChange={(o) => !o && close()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="party-dialog-scrim" />
        <Dialog.Popup className="party-dialog import-playlist">
          <div className="party-dialog-icon" aria-hidden><Download size={22} /></div>
          <Dialog.Title className="party-dialog-title">{title}</Dialog.Title>
          {!read ? (
            <>
              <Dialog.Description className="party-dialog-text">{intro}</Dialog.Description>
              <form className="import-playlist-form" onSubmit={onSubmit}>
                <TextField look="block" value={link} onChange={onLink} placeholder={t("library.import.linkPlaceholder")} aria-label={t("library.import.linkAria")} inputMode="url" spellCheck={false} autoComplete="off" disabled={busy} autoFocus />
                <Button variant="primary" busy={busy} disabled={busy || !valid}>{t("library.import.action")}</Button>
              </form>
              <p className="import-playlist-status" role="status">{status}</p>
            </>
          ) : (
            <>
              <Dialog.Description className="party-dialog-text">{summary}</Dialog.Description>
              {picks}
              <div className="import-playlist-actions">
                <Button variant="primary" disabled={!chosen} onClick={create}>{createLabel}</Button>
                <Button onClick={reset}>{t("library.import.useAnotherLink")}</Button>
              </div>
            </>
          )}
          {error && <p className="import-playlist-error" role="alert">{error}</p>}
          <Dialog.Close className={iconButtonClass("party")} aria-label={t("common.close")}><Close size={18} /></Dialog.Close>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
