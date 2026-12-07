import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { linkHasKey, useOptionalAccount } from "../../lib/account";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { needsMeta, parseStremioExport, planImport, watchedCount, type ImportChoice, type Skipped, type StremioExport } from "../../lib/library";
import { keys, useAddons } from "../../lib/net";
import type { Meta } from "../../lib/types";
import { count, HiddenFileInput, invalidateLibrary, runConcurrent } from "../shared/settingsImports";
import { useKeyGate } from "./KeyWarning";
import { ActionRow, Card, RowText, ToggleRow } from "./rows";

interface Preview { exp: StremioExport; library: number; libraryMovies: number; resume: number; movies: number; episodes: number; }
interface Summary { library: number; progress: number; addons: number; addonsFailed: number; unmatched: number; skipped: Skipped; }

const and = (parts: string[]) => (parts.length < 2 ? (parts[0] ?? "") : `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}`);

export function skippedText(s: Skipped): string | undefined {
  const parts = [
    s.ids && `${count(s.ids, "title")} from other catalogs (not IMDb or Kitsu ids)`,
    s.types && `${count(s.types, "item")} that aren't movies or shows`,
    s.unreadable && `${count(s.unreadable, "entry", "entries")} without an id`,
  ].filter((p): p is string => !!p);
  return parts.length ? and(parts) : undefined;
}

export function planText(p: Omit<Preview, "exp">, choice: ImportChoice, addons: number): string {
  const shows = p.library - p.libraryMovies;
  const parts = [
    choice.library && p.libraryMovies && count(p.libraryMovies, "movie"),
    choice.library && shows && count(shows, "show"),
    choice.resume && p.resume && `${count(p.resume, "title")} in progress`,
    choice.watched && p.movies && count(p.movies, "watched movie"),
    choice.watched && p.episodes && count(p.episodes, "watched episode"),
    addons && count(addons, "add-on"),
  ].filter((x): x is string => !!x);
  return parts.length ? `Import ${and(parts)}` : "Nothing chosen to import";
}

export function StremioImport() {
  const qc = useQueryClient();
  const account = useOptionalAccount();
  const currentSpace = account?.status === "ready" && account.profile ? account.profile.id : "local";
  const { data: addons } = useAddons();
  const file = useRef<HTMLInputElement>(null);
  const [loaded, setLoaded] = useState<Preview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [choice, setChoice] = useState<ImportChoice>({ library: true, resume: true, watched: true });
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [step, setStep] = useState<string | null>(null);
  const [summary, setSummary] = useState<Summary | null>(null);
  const gate = useKeyGate();
  const aliveRef = useRef(true);
  const genRef = useRef(0);
  const spaceRef = useRef(currentSpace);
  spaceRef.current = currentSpace;
  const prevSpaceRef = useRef(currentSpace);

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
    setLoaded(null);
    setPicked(new Set());
    setSummary(null);
    setError(null);
    setStep(null);
  }, [currentSpace]);

  const read = async (f: File | undefined) => {
    if (!f) return;
    const gen = genRef.current;
    const isActive = () => aliveRef.current && genRef.current === gen;
    setError(null); setSummary(null); setPicked(new Set());
    try {
      const exp = parseStremioExport(await f.text(), (addons ?? []).flatMap((a) => [a.manifest.id, a.manifestUrl]));
      const episodes = await Promise.all(exp.items.map((i) => (i.watched ? watchedCount(i.watched) : 0)));
      if (!isActive()) return;
      setLoaded({
        exp,
        library: exp.items.filter((i) => i.inLibrary).length,
        libraryMovies: exp.items.filter((i) => i.inLibrary && i.type === "movie").length,
        resume: exp.items.filter((i) => i.resume).length,
        movies: exp.items.filter((i) => i.watchedMovie).length,
        episodes: episodes.reduce((a, b) => a + b, 0),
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
      const metas = new Map<string, Meta | null>();
      const finished = await runConcurrent(needsMeta(loaded.exp.items, choice), 4, "Reading shows…", updateStep, async (s) => {
        metas.set(s.id, await api.meta(s.type, s.id).catch(() => null));
      }, () => !isActive());
      if (!finished || !isActive()) return;
      updateStep("Importing…");
      const plan = await planImport(loaded.exp, metas, choice);
      if (!isActive()) return;
      const added = await api.importLibrary(plan.library, plan.progress, targetSpace);
      if (!isActive()) return;
      let installed = 0, failed = 0;
      for (const addon of loaded.exp.addons.filter((a) => picked.has(a.id))) {
        if (!isActive()) return;
        updateStep(`Installing ${addon.name}…`);
        await api.installAddon(addon.url).then(() => installed++, () => failed++);
      }
      if (!isActive()) return;
      invalidateLibrary(qc, [keys.addons, keys.streamsAll]);
      setSummary({ ...added, addons: installed, addonsFailed: failed, unmatched: plan.unmatched, skipped: loaded.exp.skipped });
      setLoaded(null);
    } catch (e) { if (isActive()) setError(errorMessage(e)); } finally { if (isActive()) setStep(null); }
  };

  const toggle = (id: string, on: boolean) => setPicked((p) => { const next = new Set(p); if (on) next.add(id); else next.delete(id); return next; });
  const busy = step != null;
  const nothing = loaded && !(choice.library && loaded.library) && !(choice.resume && loaded.resume) && !(choice.watched && (loaded.movies || loaded.episodes)) && !picked.size;
  const skipped = loaded && skippedText(loaded.exp.skipped);
  const offered = loaded?.exp.addons ?? [];
  const all = offered.length > 0 && offered.every((a) => picked.has(a.id));

  return (
    <>
      <Card title="Import from Stremio">
        <ActionRow setting="stremioImport" title={loaded ? "Export file read" : "Export file"} caption={loaded ? `${count(loaded.exp.items.length, "title")} Polarity can show` : "A .json file exported from Stremio"} label="Choose File…" disabled={busy} onClick={() => file.current?.click()} />
        <HiddenFileInput inputRef={file} accept=".json,application/json" ariaLabel="Stremio export file" onFiles={(f) => void read(f?.[0])} />
        {loaded && (
          <>
            <ToggleRow title="Library" caption={count(loaded.library, "title")} checked={choice.library && !!loaded.library} disabled={busy || !loaded.library} onChange={(v) => setChoice((c) => ({ ...c, library: v }))} />
            <ToggleRow title="Where you left off" caption={`${count(loaded.resume, "title")} in progress`} checked={choice.resume && !!loaded.resume} disabled={busy || !loaded.resume} onChange={(v) => setChoice((c) => ({ ...c, resume: v }))} />
            <ToggleRow title="Watched" caption={`${count(loaded.movies, "movie")} · ${count(loaded.episodes, "episode")}`} checked={choice.watched && !!(loaded.movies || loaded.episodes)} disabled={busy || !(loaded.movies || loaded.episodes)} onChange={(v) => setChoice((c) => ({ ...c, watched: v }))} />
            {skipped && <div className="settings-row"><RowText title="Not imported" caption={`${skipped}: Polarity can't show these.`} /></div>}
          </>
        )}
        {!loaded && error && <p className="settings-error">{error}</p>}
        {summary && <div className="settings-row"><RowText title="Imported" caption={describe(summary)} /></div>}
      </Card>

      {loaded && !!offered.length && (
        <Card title="Add-ons in the file" footer="Installed only if you turn them on. Their links can hold your own keys or settings: after installing, they sync like the add-ons you add yourself.">
          <ToggleRow title="All add-ons" caption={count(offered.length, "add-on")} checked={all} disabled={busy} onChange={(v) => setPicked(new Set(v ? offered.map((a) => a.id) : []))} />
          {offered.map((a) => (
            <ToggleRow key={a.id} title={a.name} caption={linkHasKey(a.url) ? `${a.description ? `${a.description} · ` : ""}This link contains a key` : a.description} checked={picked.has(a.id)} disabled={busy} onChange={(v) => toggle(a.id, v)} />
          ))}
        </Card>
      )}

      {loaded && (
        <Card footer="Shows are looked up one by one to match their episodes.">
          <ActionRow title={planText(loaded, choice, picked.size)} caption={step ?? undefined} label="Import" variant="primary" disabled={!!nothing} pending={busy} pendingLabel="Importing…" onClick={() => gate.guard(offered.some((a) => picked.has(a.id) && linkHasKey(a.url)) ? "link" : null, () => void run())} />
          {gate.warning}
          {error && <p className="settings-error">{error}</p>}
        </Card>
      )}
    </>
  );
}

function describe(s: Summary) {
  const added = [`Added ${count(s.library, "title")} to your library and ${count(s.progress, "progress entry", "progress entries")}`];
  if (s.addons) added.push(`installed ${count(s.addons, "add-on")}`);
  const skipped = [skippedText(s.skipped), s.unmatched && `the watched episodes of ${count(s.unmatched, "show")} that couldn't be matched`, s.addonsFailed && `${count(s.addonsFailed, "add-on")} that didn't answer`].filter(Boolean);
  return `${added.join(", ")}.${skipped.length ? ` Skipped ${skipped.join(", ")}.` : ""}`;
}
