import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useRef, useState } from "react";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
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

const SEARCHES = 2;
const INTRO = "Paste a link to a public Letterboxd list. Its films are found in your catalog and kept in the list's order.";
const titled = (name: string, year?: number) => (year ? `${name} (${year})` : name);
const films = (n: number) => `${n.toLocaleString()} ${n === 1 ? "film" : "films"}`;

export function ImportPlaylistDialog({ open, onClose, onCreated }: { open: boolean; onClose: () => void; onCreated: (id: string) => void }) {
  const [link, setLink] = useState("");
  const [step, setStep] = useState<string | null>(null);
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
      setStep("Reading the list…");
      const list = await api.letterboxdList(link.trim());
      if (!live()) return;
      if (!list.films.length) throw new Error("That list has no films in it.");
      const entries: Entry[] = listFilms(list.films).map((film) => ({ film, choices: [] }));
      const search = concurrency(SEARCHES);
      let done = 0;
      setStep(`Finding films… 0 of ${entries.length.toLocaleString()}`);
      await Promise.all(
        entries.map((e) =>
          search(async () => {
            if (!live()) return;
            const m = await matchFilm(e.film, (q, y) => (live() ? api.searchMovies(q, y) : Promise.resolve([]))).catch(() => ({ choose: [] as MetaPreview[] }));
            if ("found" in m) e.found = m.found;
            else e.choices = m.choose;
            if (live()) setStep(`Finding films… ${(++done).toLocaleString()} of ${entries.length.toLocaleString()}`);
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
    if (!made) return setError(`You already have ${MAX_PLAYLISTS} playlists. Delete one to make room.`);
    close();
    onCreated(made.id);
  };

  const busy = step !== null;
  const valid = isLetterboxdListLink(link);
  const found = read?.entries.filter((e) => e.found).length ?? 0;
  const toPick = read?.entries.filter((e) => !e.found) ?? [];
  const chosen = found + toPick.filter((e) => e.picked).length;
  const status = step ?? (link.trim() && !valid ? "That doesn't look like a link to a Letterboxd list." : "");
  const title = read ? read.name : "Import Playlist";
  const createLabel = chosen ? `Make Playlist of ${films(chosen)}` : "No films to add";
  const onSubmit = (e: React.FormEvent) => { e.preventDefault(); if (!busy && valid) void start(); };
  const onLink = (v: string) => { setLink(v); setError(null); };
  const summary = read && (
    <>
      Found {found.toLocaleString()} of {films(read.entries.length)}.
      {read.truncated && " The list is longer than a playlist holds, so only its first 500 films were read."}
      {toPick.length > 0 && " Pick the right film for the rest, or leave them out."}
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
          ) : <span className="import-playlist-none">Not found, left out</span>}
        </li>
      ))}
    </ul>
  );

  if (phone) {
    return (
      <FamilyTray open={open} onClose={close} title={title} stepKey={read ? "picks" : "link"}>
        {!read ? (
          <>
            <p className="ft-desc">{INTRO}</p>
            <form className="ft-input-form" onSubmit={onSubmit}>
              <input className="text-field" value={link} onChange={(e) => onLink(e.target.value)} placeholder="letterboxd.com/name/list/…" aria-label="Letterboxd list link" inputMode="url" enterKeyHint="go" spellCheck={false} autoComplete="off" autoCapitalize="off" disabled={busy} autoFocus />
              <p className="ft-import-status" role="status">{status}</p>
              {error && <p className="ft-desc-error" role="alert">{error}</p>}
              <div className="ft-actions">
                <button type="submit" className="ft-pill ft-pill-cta" disabled={busy || !valid}>{busy ? "Importing…" : "Import"}</button>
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
              <button type="button" className="ft-pill ft-pill-secondary" onClick={reset}>Use Another Link</button>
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
              <Dialog.Description className="party-dialog-text">{INTRO}</Dialog.Description>
              <form className="import-playlist-form" onSubmit={onSubmit}>
                <TextField look="block" value={link} onChange={onLink} placeholder="letterboxd.com/name/list/…" aria-label="Letterboxd list link" inputMode="url" spellCheck={false} autoComplete="off" disabled={busy} autoFocus />
                <Button variant="primary" busy={busy} disabled={busy || !valid}>Import</Button>
              </form>
              <p className="import-playlist-status" role="status">{status}</p>
            </>
          ) : (
            <>
              <Dialog.Description className="party-dialog-text">{summary}</Dialog.Description>
              {picks}
              <div className="import-playlist-actions">
                <Button variant="primary" disabled={!chosen} onClick={create}>{createLabel}</Button>
                <Button onClick={reset}>Use Another Link</Button>
              </div>
            </>
          )}
          {error && <p className="import-playlist-error" role="alert">{error}</p>}
          <Dialog.Close className={iconButtonClass("party")} aria-label="Close"><Close size={18} /></Dialog.Close>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
