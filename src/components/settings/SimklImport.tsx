import { api } from "../../lib/api";
import { t, useT } from "../../lib/i18n";
import { liveSimklLink, planSimklImport, readSimklImport, SimklError, SimklSignedOut, type SimklImportPreview } from "../../lib/simkl";
import { ServiceImport, simpleServiceCounts, watchedSummaryText } from "../shared/settingsImports";

function joinTwo(parts: string[]): string {
  return parts.length === 2 ? t("settings.import.joinAnd", { first: parts[0], second: parts[1] }) : (parts[0] ?? "");
}

export function simklPreviewText(p: Pick<SimklImportPreview, "listed" | "watchedFilms" | "watchedEpisodes" | "unlinked">) {
  const watched = [
    p.watchedFilms && t("settings.import.count.film", { count: p.watchedFilms }),
    p.watchedEpisodes && t("settings.import.count.episode", { count: p.watchedEpisodes }),
  ].filter((x): x is string => !!x);
  const parts = [
    p.listed ? t("settings.import.simkl.planCount", { titles: t("library.itemCount", { count: p.listed }) }) : t("settings.import.simkl.nothingPlan"),
    watched.length ? t("settings.import.simkl.watchedCount", { items: joinTwo(watched) }) : t("settings.import.simkl.nothingWatched"),
  ];
  if (p.unlinked) parts.push(t("settings.import.simkl.unlinked", { titles: t("library.itemCount", { count: p.unlinked }) }));
  return parts.join(" ");
}

export const simklSummaryText = watchedSummaryText;

export function SimklImport({ space }: { space: string | null }) {
  const tr = useT();
  return (
    <ServiceImport<SimklImportPreview>
      space={space}
      intro={tr("settings.import.simkl.intro")}
      readLabel={tr("settings.import.simkl.readLabel")} readStep={tr("settings.import.simkl.readStep")}
      libraryLabel={tr("settings.import.simkl.addLibrary")} watchedLabel={tr("settings.import.simkl.markWatched")}
      failImport={tr("settings.import.simkl.fail")} previewText={simklPreviewText}
      read={async () => { const live = await liveSimklLink(space); if (!live) throw new SimklSignedOut(); return readSimklImport(live.token); }}
      readError={(e) => e instanceof SimklSignedOut ? tr("settings.import.simkl.readErrorSignedOut") : e instanceof SimklError && e.code === "user_limit_exceeded" ? tr("settings.import.simkl.readErrorLimit") : tr("settings.import.simkl.readErrorUnreachable")}
      run={async (preview, choice, _setStep, targetSpace, isActive) => {
        if (!isActive()) return "";
        const plan = planSimklImport(preview, choice);
        return simklSummaryText(await api.importLibrary(plan.library, plan.progress, targetSpace));
      }}
      counts={simpleServiceCounts}
    />
  );
}
