import { api } from "../../lib/api";
import { liveTraktLink, planTraktImport, readTraktImport, TraktSignedOut, type TraktImportPreview } from "../../lib/trakt";
import { count, ServiceImport, simpleServiceCounts, watchedSummaryText } from "../shared/settingsImports";

export function traktPreviewText(p: Pick<TraktImportPreview, "listedFilms" | "listedShows" | "watchedFilms" | "watchedEpisodes" | "unlinked">) {
  const listed = [p.listedFilms && count(p.listedFilms, "film"), p.listedShows && count(p.listedShows, "show")].filter(Boolean);
  const watched = [p.watchedFilms && count(p.watchedFilms, "film"), p.watchedEpisodes && count(p.watchedEpisodes, "episode")].filter(Boolean);
  const parts = [
    listed.length ? `${listed.join(" and ")} on your watchlist.` : "Your watchlist is empty.",
    watched.length ? `${watched.join(" and ")} watched.` : "Nothing watched yet.",
  ];
  if (p.unlinked) parts.push(`${count(p.unlinked, "title")} without an IMDb page left out.`);
  return parts.join(" ");
}

export const traktSummaryText = watchedSummaryText;

export function TraktImport({ space }: { space: string | null }) {
  return (
    <ServiceImport<TraktImportPreview>
      space={space}
      intro="Add your Trakt watchlist to your library, and mark the films and episodes you've watched on Trakt. Nothing is removed, and importing again adds only what's new."
      readLabel="Import from Trakt…" readStep="Reading your Trakt account…"
      libraryLabel="Add the watchlist to the library" watchedLabel="Mark watched films and episodes"
      failImport="Couldn't import from Trakt. Try again." previewText={traktPreviewText}
      read={async () => { const live = await liveTraktLink(space); if (!live) throw new TraktSignedOut(); return readTraktImport(live.token); }}
      readError={(e) => e instanceof TraktSignedOut ? "Trakt no longer accepts this sign-in. Unlink, then sign in again." : "Couldn't read your Trakt account. Check your connection."}
      run={async (preview, choice, _setStep, targetSpace, isActive) => {
        if (!isActive()) return "";
        const plan = planTraktImport(preview, choice);
        return traktSummaryText(await api.importLibrary(plan.library, plan.progress, targetSpace));
      }}
      counts={simpleServiceCounts}
    />
  );
}
