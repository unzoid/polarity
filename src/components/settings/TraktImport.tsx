import { api } from "../../lib/api";
import { t, useT } from "../../lib/i18n";
import { liveTraktLink, planTraktImport, readTraktImport, TraktSignedOut, type TraktImportPreview } from "../../lib/trakt";
import { ServiceImport, simpleServiceCounts, watchedSummaryText } from "../shared/settingsImports";

function joinTwo(parts: string[]): string {
  return parts.length === 2 ? t("settings.import.joinAnd", { first: parts[0], second: parts[1] }) : (parts[0] ?? "");
}

export function traktPreviewText(p: Pick<TraktImportPreview, "listedFilms" | "listedShows" | "watchedFilms" | "watchedEpisodes" | "unlinked">) {
  const listed = [
    p.listedFilms && t("settings.import.count.film", { count: p.listedFilms }),
    p.listedShows && t("settings.import.count.show", { count: p.listedShows }),
  ].filter((x): x is string => !!x);
  const watched = [
    p.watchedFilms && t("settings.import.count.film", { count: p.watchedFilms }),
    p.watchedEpisodes && t("settings.import.count.episode", { count: p.watchedEpisodes }),
  ].filter((x): x is string => !!x);
  const parts = [
    listed.length ? t("settings.import.trakt.watchlistCount", { items: joinTwo(listed) }) : t("settings.import.trakt.emptyWatchlist"),
    watched.length ? t("settings.import.simkl.watchedCount", { items: joinTwo(watched) }) : t("settings.import.simkl.nothingWatched"),
  ];
  if (p.unlinked) parts.push(t("settings.import.trakt.unlinked", { titles: t("library.itemCount", { count: p.unlinked }) }));
  return parts.join(" ");
}

export const traktSummaryText = watchedSummaryText;

export function TraktImport({ space }: { space: string | null }) {
  const tr = useT();
  return (
    <ServiceImport<TraktImportPreview>
      space={space}
      intro={tr("settings.import.trakt.intro")}
      readLabel={tr("settings.import.trakt.readLabel")} readStep={tr("settings.import.trakt.readStep")}
      libraryLabel={tr("settings.import.trakt.addLibrary")} watchedLabel={tr("settings.import.trakt.markWatched")}
      failImport={tr("settings.import.trakt.fail")} previewText={traktPreviewText}
      read={async () => { const live = await liveTraktLink(space); if (!live) throw new TraktSignedOut(); return readTraktImport(live.token); }}
      readError={(e) => e instanceof TraktSignedOut ? tr("settings.import.trakt.readErrorSignedOut") : tr("settings.import.trakt.readErrorUnreachable")}
      run={async (preview, choice, _setStep, targetSpace, isActive) => {
        if (!isActive()) return "";
        const plan = planTraktImport(preview, choice);
        return traktSummaryText(await api.importLibrary(plan.library, plan.progress, targetSpace));
      }}
      counts={simpleServiceCounts}
    />
  );
}
