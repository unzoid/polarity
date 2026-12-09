import { ALL_SECTIONS, Card, FormRow, Sections, type SectionProps } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { useSyncedField } from "../../components/shared/settingsShared";
import { ToggleChip } from "../../components/ui/Chip";
import { ANIME_SHELVES, preferredGroups, setShelfVisible, useShelfVisible, type AnimeShelfId } from "../../lib/anime";
import { useT } from "../../lib/i18n";
import { setPrefs, usePrefs } from "../../lib/settings";

const ANIME_SHELF_LABEL_KEYS = {
  hero: "browse.featured",
  today: "anime.airingToday",
  season: "anime.thisSeason",
  trending: "settings.anime.shelf.trendingNow",
  upcoming: "settings.anime.shelf.nextSeason",
  top: "settings.anime.shelf.highestRated",
  popular: "settings.anime.shelf.mostPopular",
  movies: "nav.movies",
  genres: "browse.genres",
} as const satisfies Record<AnimeShelfId, string>;

export function AnimePage({ section, openSection }: SectionProps) {
  const t = useT();
  const prefs = usePrefs();
  const shelfVisible = useShelfVisible();
  const [groups, setGroups] = useSyncedField(prefs.animePreferredGroups);
  const toggle = (
    <Card footer={prefs.animeEnabled ? undefined : t("settings.anime.disabledFooter")}>
      <SettingRow id="animeEnabled" />
    </Card>
  );
  if (!prefs.animeEnabled) return toggle;

  const render = (id: string) => {
    switch (id) {
      case "language":
        return <Card><SettingRow id="animeTitles" /><SettingRow id="animeVoices" /><SettingRow id="animeAudioLanguage" /><SettingRow id="animeSubtitleLanguage" /></Card>;
      case "browsing":
        return (
          <>
            <Card data-setting="animeShelves" title={t("settings.anime.shelvesTitle")}>
              <div className="settings-row settings-chip-row">
                <div className="srcf-tags" role="group" aria-label={t("settings.anime.shelvesAria")}>
                  {ANIME_SHELVES.map((s) => { const on = shelfVisible(s.id); return <ToggleChip key={s.id} on={on} label={t(ANIME_SHELF_LABEL_KEYS[s.id])} onToggle={() => setShelfVisible(s.id, !on)} />; })}
                </div>
              </div>
            </Card>
            <Card title={t("settings.browsing.cardsHeading")}><SettingRow id="animeCardTitles" /><SettingRow id="animeCardPeek" /><SettingRow id="animeCardScores" /><SettingRow id="animeScoreFormat" /><SettingRow id="animeCardCountdown" /></Card>
            <Card title={t("anime.schedule")}><SettingRow id="animeScheduleAll" /></Card>
          </>
        );
      case "episodes":
        return (
          <>
            <Card title={t("detail.episodes")}><SettingRow id="animeSkipFiller" /><SettingRow id="animeHideRecaps" /><SettingRow id="animeNo4k" /><SettingRow id="animeSpoilerTags" /></Card>
            <Card title={t("anime.franchise")}><SettingRow id="animeReadOn" /><SettingRow id="animeHideUnplayable" /></Card>
            <Card data-setting="animePreferredGroups" title={t("settings.anime.preferredGroups.title")} footer={t("settings.anime.preferredGroups.footer")}>
              <FormRow title={t("settings.anime.preferredGroups.rowTitle")} trayHint={t("settings.anime.preferredGroups.footer")} emptyValue={t("common.none")} placeholder={t("settings.anime.preferredGroups.placeholder")} aria-label={t("settings.anime.preferredGroups.rowTitle")} value={groups} onChange={setGroups} saved={prefs.animePreferredGroups} tidy={(g) => preferredGroups(g).join(", ")} onSubmit={(g) => { setPrefs({ animePreferredGroups: g }); setGroups(g); }} />
            </Card>
          </>
        );
      default:
        return null;
    }
  };

  const sections = <Sections page="anime" section={section} openSection={openSection} render={render} />;
  return section && section !== ALL_SECTIONS ? sections : <>{toggle}{sections}</>;
}
