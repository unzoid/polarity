import { api } from "../../lib/api";
import { liveSimklLink, planSimklImport, readSimklImport, SimklError, SimklSignedOut, type SimklImportPreview } from "../../lib/simkl";
import { count, ServiceImport, simpleServiceCounts, watchedSummaryText } from "../shared/settingsImports";

export function simklPreviewText(p: Pick<SimklImportPreview, "listed" | "watchedFilms" | "watchedEpisodes" | "unlinked">) {
  const watched = [p.watchedFilms && count(p.watchedFilms, "film"), p.watchedEpisodes && count(p.watchedEpisodes, "episode")].filter(Boolean);
  const parts = [
    p.listed ? `${count(p.listed, "title")} on Plan to Watch.` : "Nothing on Plan to Watch.",
    watched.length ? `${watched.join(" and ")} watched.` : "Nothing watched yet.",
  ];
  if (p.unlinked) parts.push(`${count(p.unlinked, "title")} without an IMDb page or a Kitsu entry left out.`);
  return parts.join(" ");
}

export const simklSummaryText = watchedSummaryText;

export function SimklImport({ space }: { space: string | null }) {
  return (
    <ServiceImport<SimklImportPreview>
      space={space}
      intro="Add your Simkl Plan to Watch to your library, and mark the films and episodes you've watched on Simkl. Nothing is removed, and importing again adds only what's new."
      readLabel="Import from Simkl…" readStep="Reading your Simkl account…"
      libraryLabel="Add Plan to Watch to the library" watchedLabel="Mark watched films and episodes"
      failImport="Couldn't import from Simkl. Try again." previewText={simklPreviewText}
      read={async () => { const live = await liveSimklLink(space); if (!live) throw new SimklSignedOut(); return readSimklImport(live.token); }}
      readError={(e) => e instanceof SimklSignedOut ? "Simkl no longer accepts this sign-in. Unlink, then sign in again." : e instanceof SimklError && e.code === "user_limit_exceeded" ? "Your Simkl account has used today's requests. Try again tomorrow." : "Couldn't read your Simkl account. Check your connection."}
      run={async (preview, choice, _setStep, targetSpace, isActive) => {
        if (!isActive()) return "";
        const plan = planSimklImport(preview, choice);
        return simklSummaryText(await api.importLibrary(plan.library, plan.progress, targetSpace));
      }}
      counts={simpleServiceCounts}
    />
  );
}
