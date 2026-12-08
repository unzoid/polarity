import { api } from "../../lib/api";
import { t, useT } from "../../lib/i18n";
import { listClient, listImportDeps, liveLink, planListImport, previewList, SignedOut, type ListPreview, type ListService } from "../../lib/lists";
import { ServiceImport } from "../shared/settingsImports";

function joinTwo(parts: string[]): string {
  return parts.length === 2 ? t("settings.import.joinAnd", { first: parts[0], second: parts[1] }) : (parts[0] ?? "");
}

export function previewText(p: Pick<ListPreview, "shows" | "films" | "watched" | "adult">, hiddenBy?: string) {
  const parts = [
    p.shows && t("settings.import.count.show", { count: p.shows }),
    p.films && t("settings.import.count.film", { count: p.films }),
  ].filter((x): x is string => !!x);
  const watched = p.films
    ? t("settings.import.count.episodeOrFilm", { count: p.watched })
    : t("settings.import.count.episode", { count: p.watched });
  const what = parts.length
    ? t("settings.import.list.preview", { items: joinTwo(parts), watched })
    : t("settings.import.list.empty");
  if (!p.adult) return what;
  const adult = t("settings.import.count.adultEntry", { count: p.adult });
  const note = hiddenBy
    ? t("settings.import.list.adultHiddenBy", { adult, service: hiddenBy })
    : t("settings.import.list.adultLeftOut", { adult });
  return `${what} ${note}`;
}

export interface ImportSummary {
  library: number;
  progress: number;
  unlinked: number;
  unmatched: number;
}

export function summaryText(s: ImportSummary) {
  const added = t("settings.import.list.summaryAdded", {
    library: t("library.itemCount", { count: s.library }),
    episodes: t("settings.import.count.watchedEpisode", { count: s.progress }),
  });
  const skipped = [
    s.unlinked && t("settings.import.list.summaryUnlinked", { entries: t("settings.import.count.entry", { count: s.unlinked }) }),
    s.unmatched && t("settings.import.list.summaryUnmatched", { entries: t("settings.import.count.entry", { count: s.unmatched }) }),
  ].filter((x): x is string => !!x);
  return skipped.length ? `${added} ${t("settings.import.list.summarySkipped", { reasons: joinTwo(skipped) })}` : added;
}

export function ListImport({ service, space }: { service: ListService; space: string | null }) {
  const tr = useT();
  const { name } = listClient(service);
  return (
    <ServiceImport<ListPreview>
      space={space}
      intro={tr("settings.import.list.intro", { service: name })}
      readLabel={tr("settings.import.list.readLabel")}
      readStep={tr("settings.import.list.readStep")}
      libraryLabel={tr("settings.import.list.addLibrary")}
      watchedLabel={tr("settings.import.list.markWatched")}
      failImport={tr("settings.import.list.fail")}
      previewText={(p) => previewText(p, service === "anilist" ? name : undefined)}
      read={async () => {
        const live = await liveLink(service, space);
        if (!live) throw new SignedOut(name);
        return previewList(await listClient(service).wholeList(live.userId, { token: live.token }), live.adult);
      }}
      readError={(e) =>
        e instanceof SignedOut
          ? tr("settings.import.list.readErrorSignedOut", { service: name })
          : tr("settings.import.list.readErrorUnreachable", { service: name })
      }
      run={async (preview, choice, setStep, targetSpace, isActive) => {
        setStep(tr("settings.import.list.matchingStep", { done: 0, total: preview.entries.length }));
        const plan = await planListImport(preview.entries, choice, listImportDeps(service, (n, of) => setStep(tr("settings.import.list.matchingStep", { done: n, total: of }))));
        if (!isActive()) return "";
        setStep(tr("settings.import.importing"));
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
