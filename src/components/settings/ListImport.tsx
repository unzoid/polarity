import { api } from "../../lib/api";
import { listClient, listImportDeps, liveLink, planListImport, previewList, SignedOut, type ListPreview, type ListService } from "../../lib/lists";
import { count, ServiceImport } from "../shared/settingsImports";

export function previewText(p: Pick<ListPreview, "shows" | "films" | "watched" | "adult">, hiddenBy?: string) {
  const parts = [p.shows && count(p.shows, "show"), p.films && count(p.films, "film")].filter(Boolean);
  const watched = p.films ? count(p.watched, "episode or film", "episodes and films") : count(p.watched, "episode");
  const what = parts.length ? `${parts.join(" and ")} on your list, ${watched} watched` : "Your list is empty";
  if (!p.adult) return `${what}.`;
  const adult = `${count(p.adult, "adult entry", "adult entries")} left out`;
  return hiddenBy ? `${what}. ${adult}: your ${hiddenBy} account hides them.` : `${what}. ${adult}.`;
}

export interface ImportSummary {
  library: number;
  progress: number;
  unlinked: number;
  unmatched: number;
}

export function summaryText(s: ImportSummary) {
  const added = `Added ${count(s.library, "title")} to your library and ${count(s.progress, "watched episode")}.`;
  const skipped = [
    s.unlinked && `${count(s.unlinked, "entry", "entries")} Polarity can't play from`,
    s.unmatched && `the watched episodes of ${count(s.unmatched, "entry", "entries")} that couldn't all be matched`,
  ].filter(Boolean);
  return skipped.length ? `${added} Skipped ${skipped.join(" and ")}.` : added;
}

export function ListImport({ service, space }: { service: ListService; space: string | null }) {
  const { name } = listClient(service);
  return (
    <ServiceImport<ListPreview>
      space={space}
      intro={`Add the anime on your ${name} list to your library, and mark the episodes you've watched. Nothing is removed, and importing again adds only what's new.`}
      readLabel="Import List…"
      readStep="Reading your list…"
      libraryLabel="Add to library"
      watchedLabel="Mark watched episodes"
      failImport="Couldn't import the list. Try again."
      previewText={(p) => previewText(p, service === "anilist" ? name : undefined)}
      read={async () => {
        const live = await liveLink(service, space);
        if (!live) throw new SignedOut(name);
        return previewList(await listClient(service).wholeList(live.userId, { token: live.token }), live.adult);
      }}
      readError={(e) =>
        e instanceof SignedOut
          ? `${name} no longer accepts this sign-in. Unlink, then sign in again.`
          : `Couldn't read your ${name} list. Check your connection.`
      }
      run={async (preview, choice, setStep, targetSpace, isActive) => {
        setStep(`Matching… 0 of ${preview.entries.length}`);
        const plan = await planListImport(preview.entries, choice, listImportDeps(service, (n, of) => setStep(`Matching… ${n} of ${of}`)));
        if (!isActive()) return "";
        setStep("Importing…");
        const added = await api.importLibrary(plan.library, plan.progress, targetSpace);
        return summaryText({ ...added, unlinked: plan.unlinked, unmatched: plan.unmatched });
      }}
      counts={(p) => ({
        library: p.entries.length,
        watched: p.watched,
        empty: !p.entries.length,
        nothing: (c) => !c.library && !(c.watched && p.watched),
      })}
    />
  );
}
