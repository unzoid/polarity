import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { linkHasKey, useOptionalAccount } from "../../lib/account";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { t, useT } from "../../lib/i18n";
import { needsMeta, parseStremioExport, planImport, watchedCount, type ImportChoice, type Skipped, type StremioExport } from "../../lib/library";
import { keys, useAddons } from "../../lib/net";
import type { Meta } from "../../lib/types";
import { HiddenFileInput, invalidateLibrary, runConcurrent } from "../shared/settingsImports";
import { useKeyGate } from "./KeyWarning";
import { ActionRow, Card, RowText, ToggleRow } from "./rows";

interface Preview { exp: StremioExport; library: number; libraryMovies: number; resume: number; movies: number; episodes: number; }
interface Summary { library: number; progress: number; addons: number; addonsFailed: number; unmatched: number; skipped: Skipped; }

const and = (parts: string[]) =>
  parts.length < 2
    ? (parts[0] ?? "")
    : t("settings.import.joinAnd", { first: parts.slice(0, -1).join(", "), second: parts[parts.length - 1] });

export function skippedText(s: Skipped): string | undefined {
  const parts = [
    s.ids && t("settings.import.stremio.skipIds", { titles: t("library.itemCount", { count: s.ids }) }),
    s.types && t("settings.import.stremio.skipTypes", { items: t("settings.import.count.item", { count: s.types }) }),
    s.unreadable && t("settings.import.stremio.skipUnreadable", { entries: t("settings.import.count.entry", { count: s.unreadable }) }),
  ].filter((p): p is string => !!p);
  return parts.length ? and(parts) : undefined;
}

export function planText(p: Omit<Preview, "exp">, choice: ImportChoice, addons: number): string {
  const shows = p.library - p.libraryMovies;
  const parts = [
    choice.library && p.libraryMovies && t("settings.import.count.movie", { count: p.libraryMovies }),
    choice.library && shows && t("settings.import.count.show", { count: shows }),
    choice.resume && p.resume && t("settings.import.stremio.inProgress", { titles: t("library.itemCount", { count: p.resume }) }),
    choice.watched && p.movies && t("settings.import.count.watchedMovie", { count: p.movies }),
    choice.watched && p.episodes && t("settings.import.count.watchedEpisode", { count: p.episodes }),
    addons && t("settings.import.count.addon", { count: addons }),
  ].filter((x): x is string => !!x);
  return parts.length ? t("settings.import.stremio.planImport", { items: and(parts) }) : t("settings.import.nothingChosen");
}

export function StremioImport() {
  const tr = useT();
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
      const finished = await runConcurrent(needsMeta(loaded.exp.items, choice), 4, tr("settings.import.stremio.readingShows"), updateStep, async (s) => {
        metas.set(s.id, await api.meta(s.type, s.id).catch(() => null));
      }, () => !isActive());
      if (!finished || !isActive()) return;
      updateStep(tr("settings.import.importing"));
      const plan = await planImport(loaded.exp, metas, choice);
      if (!isActive()) return;
      const added = await api.importLibrary(plan.library, plan.progress, targetSpace);
      if (!isActive()) return;
      let installed = 0, failed = 0;
      for (const addon of loaded.exp.addons.filter((a) => picked.has(a.id))) {
        if (!isActive()) return;
        updateStep(tr("settings.import.stremio.installingAddon", { name: addon.name }));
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
      <Card title={tr("settings.import.stremio.title")}>
        <ActionRow data-setting="stremioImport" title={loaded ? tr("settings.import.stremio.exportRead") : tr("settings.import.stremio.exportFile")} caption={loaded ? tr("settings.import.stremio.canShow", { titles: tr("library.itemCount", { count: loaded.exp.items.length }) }) : tr("settings.import.stremio.exportHint")} label={tr("settings.import.chooseFile")} disabled={busy} onClick={() => file.current?.click()} />
        <HiddenFileInput inputRef={file} accept=".json,application/json" ariaLabel={tr("settings.import.stremio.fileAria")} onFiles={(f) => void read(f?.[0])} />
        {loaded && (
          <>
            <ToggleRow title={tr("library.title")} caption={tr("library.itemCount", { count: loaded.library })} checked={choice.library && !!loaded.library} disabled={busy || !loaded.library} onChange={(v) => setChoice((c) => ({ ...c, library: v }))} />
            <ToggleRow title={tr("settings.import.stremio.resumeTitle")} caption={tr("settings.import.stremio.inProgress", { titles: tr("library.itemCount", { count: loaded.resume }) })} checked={choice.resume && !!loaded.resume} disabled={busy || !loaded.resume} onChange={(v) => setChoice((c) => ({ ...c, resume: v }))} />
            <ToggleRow title={tr("library.watched")} caption={`${tr("settings.import.count.movie", { count: loaded.movies })} · ${tr("settings.import.count.episode", { count: loaded.episodes })}`} checked={choice.watched && !!(loaded.movies || loaded.episodes)} disabled={busy || !(loaded.movies || loaded.episodes)} onChange={(v) => setChoice((c) => ({ ...c, watched: v }))} />
            {skipped && <div className="settings-row"><RowText title={tr("settings.import.stremio.notImported")} caption={tr("settings.import.stremio.notImportedCaption", { skipped })} /></div>}
          </>
        )}
        {!loaded && error && <p className="settings-error">{error}</p>}
        {summary && <div className="settings-row"><RowText title={tr("settings.import.importedTitle")} caption={describe(summary)} /></div>}
      </Card>

      {loaded && !!offered.length && (
        <Card title={tr("settings.import.stremio.addonsTitle")} footer={tr("settings.import.stremio.addonsFooter")}>
          <ToggleRow title={tr("settings.import.stremio.allAddons")} caption={tr("settings.import.count.addon", { count: offered.length })} checked={all} disabled={busy} onChange={(v) => setPicked(new Set(v ? offered.map((a) => a.id) : []))} />
          {offered.map((a) => (
            <ToggleRow key={a.id} title={a.name} caption={linkHasKey(a.url) ? `${a.description ? `${a.description} · ` : ""}${tr("settings.addons.keyedCaption")}` : a.description} checked={picked.has(a.id)} disabled={busy} onChange={(v) => toggle(a.id, v)} />
          ))}
        </Card>
      )}

      {loaded && (
        <Card footer={tr("settings.import.stremio.lookupFooter")}>
          <ActionRow title={planText(loaded, choice, picked.size)} caption={step ?? undefined} label={tr("settings.import.actionBtn")} variant="primary" disabled={!!nothing} pending={busy} pendingLabel={tr("settings.import.importing")} onClick={() => gate.guard(offered.some((a) => picked.has(a.id) && linkHasKey(a.url)) ? "link" : null, () => void run())} />
          {gate.warning}
          {error && <p className="settings-error">{error}</p>}
        </Card>
      )}
    </>
  );
}

function describe(s: Summary) {
  const added = [
    t("settings.import.stremio.summaryAdded", {
      library: t("library.itemCount", { count: s.library }),
      progress: t("settings.import.count.progressEntry", { count: s.progress }),
    }),
  ];
  if (s.addons) added.push(t("settings.import.stremio.summaryInstalled", { addons: t("settings.import.count.addon", { count: s.addons }) }));
  const skipped = [
    skippedText(s.skipped),
    s.unmatched && t("settings.import.stremio.summaryUnmatched", { shows: t("settings.import.count.show", { count: s.unmatched }) }),
    s.addonsFailed && t("settings.import.stremio.summaryAddonsFailed", { addons: t("settings.import.count.addon", { count: s.addonsFailed }) }),
  ].filter((x): x is string => !!x);
  return `${added.join(", ")}.${skipped.length ? ` ${t("settings.import.list.summarySkipped", { reasons: skipped.join(", ") })}` : ""}`;
}
