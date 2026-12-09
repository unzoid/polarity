import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState, type RefObject } from "react";
import { sync } from "../../lib/account";
import { t, useT } from "../../lib/i18n";
import { formatNumber } from "../../lib/i18n/format";
import { concurrency, keys } from "../../lib/net";
import { Button } from "../ui/Button";
import { Switch } from "../ui/Switch";

export const count = (n: number, one: string, many = `${one}s`) => `${formatNumber(n)} ${n === 1 ? one : many}`;

export const watchedSummaryText = (added: { library: number; progress: number }) =>
  t("settings.import.watchedSummary", {
    library: t("library.itemCount", { count: added.library }),
    progress: t("settings.import.count.watchedFilmOrEp", { count: added.progress }),
  });

export const simpleServiceCounts = (p: { library: unknown[]; progress: unknown[] }) => ({
  library: p.library.length,
  watched: p.progress.length,
  empty: !p.library.length && !p.progress.length,
  nothing: (c: ServiceImportChoice) => !(c.library && p.library.length) && !(c.watched && p.progress.length),
});

export function invalidateLibrary(qc: QueryClient, extra: readonly (readonly unknown[])[] = []) {
  for (const key of [keys.library, keys.progressAll, keys.continue, keys.history, ...extra]) void qc.invalidateQueries({ queryKey: key });
  sync.schedule();
}

export async function runConcurrent<T>(
  items: T[],
  limit: number,
  prefix: string,
  setStep: (s: string) => void,
  fn: (item: T) => Promise<void>,
  shouldStop?: () => boolean,
): Promise<boolean> {
  const work = concurrency(limit);
  let done = 0;
  const total = items.length;
  if (shouldStop?.()) return false;
  setStep(t("settings.import.progressStep", { prefix, done: 0, total }));
  await Promise.all(
    items.map((item) =>
      work(async () => {
        if (shouldStop?.()) return;
        await fn(item);
        if (!shouldStop?.()) setStep(t("settings.import.progressStep", { prefix, done: ++done, total }));
      }),
    ),
  );
  return !shouldStop?.();
}

export function HiddenFileInput({ inputRef, accept, multiple, ariaLabel, onFiles }: {
  inputRef: RefObject<HTMLInputElement | null>; accept: string; multiple?: boolean; ariaLabel?: string; onFiles: (files: FileList | null) => void;
}) {
  return <input ref={inputRef} type="file" accept={accept} multiple={multiple} hidden aria-label={ariaLabel} onChange={(e) => { onFiles(e.target.files); e.target.value = ""; }} />;
}

export interface ServiceImportChoice { library: boolean; watched: boolean; }

export interface ServiceImportProps<P> {
  space?: string | null;
  intro: string; readLabel: string; readStep: string; libraryLabel: string; watchedLabel: string; failImport: string;
  previewText: (preview: P) => string; read: () => Promise<P>; readError: (error: unknown) => string;
  run: (preview: P, choice: ServiceImportChoice, setStep: (s: string) => void, targetSpace: string, isActive: () => boolean) => Promise<string>;
  counts: (preview: P) => { library: number; watched: number; empty: boolean; nothing: (choice: ServiceImportChoice) => boolean };
}

export function ServiceImport<P>(p: ServiceImportProps<P>) {
  const tr = useT();
  const qc = useQueryClient();
  const [preview, setPreview] = useState<P | null>(null);
  const [choice, setChoice] = useState<ServiceImportChoice>({ library: true, watched: true });
  const [step, setStep] = useState<string | null>(null);
  const [summary, setSummary] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const targetSpaceNow = p.space ?? "local";
  const aliveRef = useRef(true);
  const genRef = useRef(0);
  const spaceRef = useRef(targetSpaceNow);
  spaceRef.current = targetSpaceNow;
  const prevSpaceRef = useRef(targetSpaceNow);
  useEffect(() => {
    aliveRef.current = true;
    return () => {
      aliveRef.current = false;
      genRef.current++;
    };
  }, []);
  useEffect(() => {
    if (prevSpaceRef.current === targetSpaceNow) return;
    prevSpaceRef.current = targetSpaceNow;
    genRef.current++;
    setPreview(null);
    setSummary(null);
    setError(null);
    setStep(null);
  }, [targetSpaceNow]);
  const busy = step !== null;

  const read = async () => {
    const gen = genRef.current;
    const isActive = () => aliveRef.current && genRef.current === gen;
    setError(null); setSummary(null); setStep(p.readStep);
    try {
      const next = await p.read();
      if (isActive()) setPreview(next);
    } catch (e) {
      if (isActive()) setError(p.readError(e));
    } finally {
      if (isActive()) setStep(null);
    }
  };
  const run = async () => {
    if (!preview) return;
    const gen = genRef.current;
    const targetSpace = spaceRef.current;
    const isActive = () => aliveRef.current && genRef.current === gen && spaceRef.current === targetSpace;
    setError(null); setStep(tr("settings.import.importing"));
    try {
      const done = await p.run(preview, choice, (s) => { if (isActive()) setStep(s); }, targetSpace, isActive);
      if (!isActive()) return;
      invalidateLibrary(qc);
      setSummary(done);
      setPreview(null);
    } catch {
      if (isActive()) setError(p.failImport);
    } finally {
      if (isActive()) setStep(null);
    }
  };

  const info = preview ? p.counts(preview) : null;
  const ready = !!(preview && info && !info.empty);
  return (
    <>
      <p className="settings-expand-text">{preview ? p.previewText(preview) : p.intro}</p>
      {ready && info && (
        <>
          <label className="settings-expand-toggle"><span>{p.libraryLabel}</span><Switch checked={choice.library && !!info.library} disabled={busy || !info.library} onChange={(on) => setChoice((c) => ({ ...c, library: on }))} /></label>
          <label className="settings-expand-toggle"><span>{p.watchedLabel}</span><Switch checked={choice.watched && !!info.watched} disabled={busy || !info.watched} onChange={(on) => setChoice((c) => ({ ...c, watched: on }))} /></label>
        </>
      )}
      <div className="settings-expand-form">
        {ready && info ? (
          <Button variant="primary" disabled={busy || info.nothing(choice)} onClick={() => void run()}>{busy ? tr("settings.import.importing") : tr("settings.import.actionBtn")}</Button>
        ) : (
          <Button variant="glass" disabled={busy} onClick={() => void read()}>{busy ? tr("settings.import.reading") : p.readLabel}</Button>
        )}
      </div>
      {step && <p className="settings-expand-text" role="status">{step}</p>}
      {summary && <p className="settings-expand-text" role="status">{summary}</p>}
      {error && <p className="settings-expand-text settings-error">{error}</p>}
    </>
  );
}
