import { useMemo, useState } from "react";
import { Dropdown } from "../../components/Dropdown";
import { LimitFromProfile } from "../../components/profileLock/LimitFromProfile";
import { FamilyPickerTray } from "../../components/settings/FamilyTray";
import { HiddenTitlesCard } from "../../components/settings/HiddenTitlesCard";
import { Card, PhoneChoiceButton, PickRow, Sections, ToggleRow, type SectionProps } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { clearRecentSearches, useLimitFromProfile } from "../../lib/catalog";
import { useT } from "../../lib/i18n";
import { useSettings, useUpdateSettings } from "../../lib/net";
import { usePref } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";

export function BrowsingPage({ section, openSection }: SectionProps) {
  const t = useT();
  const { data } = useSettings();
  const update = useUpdateSettings();
  const animeEnabled = usePref("animeEnabled");
  const viewingLimit = usePref("viewingLimit");
  const fromProfile = useLimitFromProfile();
  const phone = useFormFactor().form === "phone";
  const [startPageOpen, setStartPageOpen] = useState(false);
  const startPageOptions = useMemo(
    () => [
      { value: "home" as const, label: t("nav.home") },
      { value: "movies" as const, label: t("nav.movies") },
      { value: "series" as const, label: t("nav.shows") },
      ...(animeEnabled ? [{ value: "anime" as const, label: t("nav.anime") }] : []),
      { value: "library" as const, label: t("nav.library") },
    ],
    [animeEnabled, t],
  );
  if (!data) return null;
  const startPageVal = data.startPage === "anime" && !animeEnabled ? "home" : (data.startPage ?? "home");
  const startPageTitle = t("settings.browsing.startPage");

  const render = (id: string) => {
    switch (id) {
      case "general":
        return (
          <>
            <Card>
              {phone ? (
                <>
                  <PhoneChoiceButton data-setting="startPage" title={startPageTitle} value={startPageOptions.find((o) => o.value === startPageVal)?.label ?? t("nav.home")} open={startPageOpen} onClick={() => setStartPageOpen(true)} />
                  <FamilyPickerTray open={startPageOpen} onClose={() => setStartPageOpen(false)} title={startPageTitle} value={startPageVal} options={startPageOptions} onPick={(v) => update.mutate({ startPage: v })} />
                </>
              ) : (
                <PickRow data-setting="startPage" title={startPageTitle}>
                  <Dropdown label={startPageTitle} value={startPageVal} onChange={(v) => update.mutate({ startPage: v })} options={startPageOptions} />
                </PickRow>
              )}
              <SettingRow id="displayLanguage" />
              <SettingRow id="language" caption={!data.tmdbKey ? t("settings.browsing.metadataNeedsKey") : data.tmdbEnabled === false ? t("settings.browsing.metadataTmdbOff") : undefined} />
            </Card>
            <Card title={t("settings.browsing.familyHeading")}>
              {fromProfile ? <LimitFromProfile /> : <SettingRow id="viewingLimit" />}
              {!fromProfile && viewingLimit > 0 && <SettingRow id="viewingHideUnrated" />}
              <SettingRow id="matureContent" />
            </Card>
            <Card title={t("nav.search")}>
              <SettingRow id="searchSuggestions" />
              <SettingRow id="saveRecentSearches" onChanged={(v) => !v && clearRecentSearches()} />
            </Card>
          </>
        );
      case "pages":
        return (
          <>
            <Card title={t("nav.home")}>
              <SettingRow id="heroAutoplay" />
              <SettingRow id="showContinueWatching" />
              <SettingRow id="hideWatched" />
            </Card>
            <HiddenTitlesCard />
            <Card title={t("settings.appearance.titlePagesHeading")}>
              <SettingRow id="trailerAutoplay" />
              {(data.trailerAutoplay ?? true) && <SettingRow id="trailerSound" />}
            </Card>
            <Card title={t("nav.calendar")}>
              <SettingRow id="showCalendar" />
            </Card>
          </>
        );
      case "cards":
        return (
          <>
            <Card title={t("settings.browsing.cardsHeading")}>
              <SettingRow id="showCardTitles" />
              <ToggleRow data-setting="showCardDetails" title={t("settings.browsing.showCardDetails")} checked={data.showCardTitles && data.showCardDetails} disabled={!data.showCardTitles} onChange={(v) => update.mutate({ showCardDetails: v })} />
              <SettingRow id="showCardRatings" />
              {(data.showCardRatings ?? false) && <SettingRow id="cardRatingPosition" />}
              <SettingRow id="ratingColors" />
            </Card>
            <Card title={t("detail.episodes")}>
              <SettingRow id="episodeLayout" />
            </Card>
            <Card title={t("settings.browsing.spoilersHeading")}>
              <SettingRow id="hideEpisodeThumbs" />
              <SettingRow id="hideEpisodeDescriptions" />
            </Card>
          </>
        );
      default:
        return null;
    }
  };

  return <Sections page="browsing" section={section} openSection={openSection} render={render} />;
}
