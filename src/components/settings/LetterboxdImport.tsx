import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useOptionalAccount } from "../../lib/account";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { t, useT } from "../../lib/i18n";
import { matchFilm, planLetterboxdImport, readLetterboxdFiles, yearOf, type LetterboxdChoice, type LetterboxdExport, type LetterboxdFilm } from "../../lib/library";
import type { MetaPreview } from "../../lib/types";
import { HiddenFileInput, invalidateLibrary, runConcurrent } from "../shared/settingsImports";
import { Button } from "../ui/Button";
import { TextField } from "../ui/TextField";
import { ActionRow, Card, RowText, ToggleRow } from "./rows";

interface Preview { exp: LetterboxdExport; watchlist: number; watched: number; ratings: number; }
interface Summary { library: number; progress: number; found: number; ratings: number; unreadable: number; }
interface ToPick { film: LetterboxdFilm; choices: MetaPreview[]; }

const PAGE = 20;
const titled = (name: string, year?: number) => (year ? `${name} (${year})` : name);
export const RATINGS_NOTE = "Ratings aren't imported: Polarity has no ratings of its own.";

export const chosenFilms = (films: LetterboxdFilm[], choice: LetterboxdChoice) =>
  films.filter((f) => (choice.watchlist && f.watchlistAt !== undefined) || (choice.watched && f.watchedAt !== undefined));

export function LetterboxdImport() {
  const tr = useT();
  const qc = useQueryClient();
  const account = useOptionalAccount();
  const currentSpace = account?.status === "ready" && account.profile ? account.profile.id : "local";
  const file = useRef<HTMLInputElement>(null);
  const [loaded, setLoaded] = useState<Preview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [choice, setChoice] = useState<LetterboxdChoice>({ watchlist: true, watched: true });
  const [step, setStep] = useState<string | null>(null);
  const [summary, setSummary] = useState<Summary | null>(null);
  const [toPick, setToPick] = useState<ToPick[]>([]);
  const [shown, setShown] = useState(PAGE);
  const [ran, setRan] = useState<LetterboxdChoice>(choice);
  const aliveRef = useRef(true);
  const genRef = useRef(0);
  const spaceRef = useRef(currentSpace);
  spaceRef.current = currentSpace;
  const prevSpaceRef = useRef(currentSpace);
  const ranSpaceRef = useRef(currentSpace);

  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      genRef.current++;
    };
  }, []);

  useEffect(() => {
    if (prevSpaceRef.current === currentSpace) return;
    prevSpaceRef.current = currentSpace;
    genRef.current++;
    ranSpaceRef.current = currentSpace;
    setLoaded(null);
    setToPick([]);
    setSummary(null);
    setError(null);
    setStep(null);
  }, [currentSpace]);

  const read = async (list: FileList | null) => {
    const files = [...(list ?? [])];
    if (!files.length) return;
    const gen = genRef.current;
    const isActive = () => aliveRef.current && genRef.current === gen;
    setError(null); setSummary(null); setToPick([]);
    try {
      const exp = await readLetterboxdFiles(files.map((f) => ({ name: f.name, size: f.size, bytes: async () => new Uint8Array(await f.arrayBuffer()) })));
      if (!isActive()) return;
      setLoaded({
        exp,
        watchlist: exp.films.filter((f) => f.watchlistAt !== undefined).length,
        watched: exp.films.filter((f) => f.watchedAt !== undefined).length,
        ratings: exp.films.filter((f) => f.rating !== undefined).length,
      });
    } catch (e) { if (isActive()) { setLoaded(null); setError(errorMessage(e)); } }
  };

  const run = async () => {
    if (!loaded) return;
    const gen = genRef.current;
    const targetSpace = spaceRef.current;
    const isActive = () => aliveRef.current && genRef.current === gen && spaceRef.current === targetSpace;
    const updateStep = (s: string) => { if (isActive()) setStep(s); };
    setError(null);
    try {
      const films = chosenFilms(loaded.exp.films, choice);
      const matched = new Map<string, MetaPreview>();
      const rest: ToPick[] = [];
      const finished = await runConcurrent(films, 2, tr("settings.import.letterboxd.finding"), updateStep, async (film) => {
        const m = await matchFilm(film, api.searchMovies).catch(() => ({ choose: [] }));
        if ("found" in m) matched.set(film.key, m.found);
        else rest.push({ film, choices: m.choose });
      }, () => !isActive());
      if (!finished || !isActive()) return;
      updateStep(tr("settings.import.importing"));
      const plan = planLetterboxdImport(films, matched, choice);
      const added = await api.importLibrary(plan.library, plan.progress, targetSpace);
      if (!isActive()) return;
      invalidateLibrary(qc);
      const order = new Map(films.map((f, i) => [f.key, i]));
      ranSpaceRef.current = targetSpace;
      setToPick(rest.sort((a, b) => order.get(a.film.key)! - order.get(b.film.key)!));
      setShown(PAGE); setRan(choice);
      setSummary({ ...added, found: matched.size, ratings: loaded.ratings, unreadable: loaded.exp.unreadable });
      setLoaded(null);
    } catch (e) { if (isActive()) setError(errorMessage(e)); } finally { if (isActive()) setStep(null); }
  };

  const pick = async (item: ToPick, film: MetaPreview) => {
    const gen = genRef.current;
    const targetSpace = ranSpaceRef.current;
    const isActive = () => aliveRef.current && genRef.current === gen && spaceRef.current === targetSpace;
    if (!isActive()) return;
    const plan = planLetterboxdImport([item.film], new Map([[item.film.key, film]]), ran);
    const added = await api.importLibrary(plan.library, plan.progress, targetSpace);
    if (!isActive()) return;
    invalidateLibrary(qc);
    setSummary((s) => s && { ...s, library: s.library + added.library, progress: s.progress + added.progress });
    setToPick((list) => list.filter((x) => x !== item));
  };

  const busy = step != null;
  const films = loaded ? chosenFilms(loaded.exp.films, choice).length : 0;

  return (
    <>
      <Card title={tr("settings.import.letterboxd.title")}>
        <ActionRow data-setting="letterboxdImport" title={loaded ? tr("settings.import.letterboxd.exportRead") : tr("settings.import.letterboxd.exportFile")} caption={loaded ? tr("settings.import.count.film", { count: loaded.exp.films.length }) : tr("settings.import.letterboxd.exportHint")} label={tr("settings.import.chooseFile")} disabled={busy} onClick={() => file.current?.click()} />
        <HiddenFileInput inputRef={file} accept=".zip,.csv,application/zip,text/csv" multiple onFiles={(f) => void read(f)} />
        {loaded && (
          <>
            <ToggleRow title={tr("library.watchlist")} caption={tr("settings.import.letterboxd.watchlistCaption", { films: tr("settings.import.count.film", { count: loaded.watchlist }) })} checked={choice.watchlist && !!loaded.watchlist} disabled={busy || !loaded.watchlist} onChange={(v) => setChoice((c) => ({ ...c, watchlist: v }))} />
            <ToggleRow title={tr("library.watched")} caption={tr("settings.import.letterboxd.watchedCaption", { films: tr("settings.import.count.film", { count: loaded.watched }) })} checked={choice.watched && !!loaded.watched} disabled={busy || !loaded.watched} onChange={(v) => setChoice((c) => ({ ...c, watched: v }))} />
            {!!loaded.ratings && <div className="settings-row"><RowText title={tr("settings.import.letterboxd.ratingsTitle")} caption={tr("settings.import.letterboxd.ratingsCaption", { films: tr("settings.import.count.film", { count: loaded.ratings }), note: tr("settings.import.letterboxd.ratingsNote") })} /></div>}
            <ActionRow title={films ? tr("settings.import.letterboxd.findAndImport", { films: tr("settings.import.count.film", { count: films }) }) : tr("settings.import.nothingChosen")} caption={step ?? tr("settings.import.letterboxd.lookupCaption")} label={tr("settings.import.actionBtn")} variant="primary" disabled={!films} pending={busy} pendingLabel={tr("settings.import.importing")} onClick={() => void run()} />
          </>
        )}
        {error && <p className="settings-error settings-card-pad">{error}</p>}
        {summary && <div className="settings-row"><RowText title={tr("settings.import.importedTitle")} caption={describe(summary, toPick.length)} /></div>}
      </Card>

      {toPick.length > 0 && (
        <Card title={tr("settings.import.letterboxd.pickTitle")} footer={tr("settings.import.letterboxd.pickFooter")}>
          {toPick.slice(0, shown).map((item) => <PickRow key={item.film.key} item={item} onPick={(m) => pick(item, m)} onSkip={() => setToPick((l) => l.filter((x) => x !== item))} />)}
          {toPick.length > shown && <ActionRow title={tr("settings.import.count.moreFilm", { count: toPick.length - shown })} label={tr("common.showMore")} onClick={() => setShown((n) => n + PAGE)} />}
        </Card>
      )}
    </>
  );
}

function PickRow({ item, onPick, onSkip }: { item: ToPick; onPick: (m: MetaPreview) => Promise<void>; onSkip: () => void }) {
  const tr = useT();
  const [choices, setChoices] = useState(item.choices);
  const [query, setQuery] = useState(item.film.name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const act = async (task: () => Promise<void>) => {
    setBusy(true); setError(null);
    try { await task(); } catch (e) { setError(errorMessage(e)); } finally { setBusy(false); }
  };
  const caption = [item.film.watchlistAt !== undefined && tr("settings.import.letterboxd.onWatchlist"), item.film.watchedAt !== undefined && tr("library.watched"), choices.length ? tr("settings.import.count.possibleFilm", { count: choices.length }) : tr("settings.import.letterboxd.noFilmFound")].filter((x): x is string => !!x);
  return (
    <div className="settings-row settings-pick">
      <RowText title={titled(item.film.name, item.film.year)} caption={caption.join(" · ")} />
      {choices.length > 0 && (
        <div className="settings-expand-actions settings-pick-choices">
          {choices.map((m) => <Button key={m.id} variant="outline" size="sm" disabled={busy} onClick={() => void act(() => onPick(m))}>{titled(m.name, yearOf(m.releaseInfo))}</Button>)}
        </div>
      )}
      <form className="settings-expand-form" onSubmit={(e) => { e.preventDefault(); const q = query.trim(); if (q && !busy) void act(async () => setChoices((await api.searchMovies(q)).filter((m) => /^tt\d+$/.test(m.id)).slice(0, 5))); }}>
        <TextField value={query} onChange={setQuery} aria-label={tr("settings.import.letterboxd.searchForAria", { name: item.film.name })} spellCheck={false} />
        <Button variant="outline" size="sm" disabled={busy || !query.trim()}>{tr("common.search")}</Button>
        <Button type="button" variant="plain" size="sm" disabled={busy} onClick={onSkip}>{tr("common.skip")}</Button>
      </form>
      {error && <p className="settings-error">{error}</p>}
    </div>
  );
}

function describe(s: Summary, left: number) {
  const parts = [
    t("settings.import.letterboxd.summaryFound", {
      found: t("settings.import.count.film", { count: s.found }),
      library: t("settings.import.count.film", { count: s.library }),
      watched: t("settings.import.count.film", { count: s.progress }),
    }),
  ];
  if (left) parts.push(t("settings.import.letterboxd.summaryToPick", { films: t("settings.import.count.film", { count: left }) }));
  if (s.unreadable) parts.push(t("settings.import.letterboxd.summarySkippedRows", { rows: t("settings.import.count.row", { count: s.unreadable }) }));
  if (s.ratings) parts.push(t("settings.import.letterboxd.ratingsNote"));
  return parts.join(" ");
}
