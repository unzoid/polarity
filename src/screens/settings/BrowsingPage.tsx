import { useMemo, useState } from "react";
import { Dropdown } from "../../components/Dropdown";
import { LimitFromProfile } from "../../components/profileLock/LimitFromProfile";
import { FamilyPickerTray } from "../../components/settings/FamilyTray";
import { HiddenTitlesCard } from "../../components/settings/HiddenTitlesCard";
import { Card, PhoneChoiceButton, PickRow, Sections, ToggleRow, type SectionProps } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { clearRecentSearches, useLimitFromProfile } from "../../lib/catalog";
import { useSettings, useUpdateSettings } from "../../lib/net";
import { usePref } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";

export function BrowsingPage({ section, openSection }: SectionProps) {
  const { data } = useSettings();
  const update = useUpdateSettings();
  const animeEnabled = usePref("animeEnabled");
  const viewingLimit = usePref("viewingLimit");
  const fromProfile = useLimitFromProfile();
  const phone = useFormFactor().form === "phone";
  const [startPageOpen, setStartPageOpen] = useState(false);
  const startPageOptions = useMemo(
    () => [
      { value: "home" as const, label: "Home" },
      { value: "movies" as const, label: "Movies" },
      { value: "series" as const, label: "Shows" },
      ...(animeEnabled ? [{ value: "anime" as const, label: "Anime" }] : []),
      { value: "library" as const, label: "Library" },
    ],
    [animeEnabled],
  );
  if (!data) return null;
  const startPageVal = data.startPage === "anime" && !animeEnabled ? "home" : (data.startPage ?? "home");

  const render = (id: string) => {
    switch (id) {
      case "general":
        return (
          <>
            <Card>
              {phone ? (
                <>
                  <PhoneChoiceButton setting="startPage" title="Open the app on" value={startPageOptions.find((o) => o.value === startPageVal)?.label ?? "Home"} open={startPageOpen} onClick={() => setStartPageOpen(true)} />
                  <FamilyPickerTray open={startPageOpen} onClose={() => setStartPageOpen(false)} title="Open the app on" value={startPageVal} options={startPageOptions} onPick={(v) => update.mutate({ startPage: v })} />
                </>
              ) : (
                <PickRow setting="startPage" title="Open the app on">
                  <Dropdown label="Open the app on" value={startPageVal} onChange={(v) => update.mutate({ startPage: v })} options={startPageOptions} />
                </PickRow>
              )}
              <SettingRow id="language" caption={!data.tmdbKey ? "Needs a TMDB key (Services → Artwork and episode info)" : data.tmdbEnabled === false ? "TMDB is turned off (Services → Artwork and episode info)" : undefined} />
            </Card>
            <Card title="Family">
              {fromProfile ? <LimitFromProfile /> : <SettingRow id="viewingLimit" />}
              {!fromProfile && viewingLimit > 0 && <SettingRow id="viewingHideUnrated" />}
              <SettingRow id="matureContent" />
            </Card>
            <Card title="Search">
              <SettingRow id="searchSuggestions" />
              <SettingRow id="saveRecentSearches" onChanged={(v) => !v && clearRecentSearches()} />
            </Card>
          </>
        );
      case "pages":
        return (
          <>
            <Card title="Home">
              <SettingRow id="heroAutoplay" />
              <SettingRow id="showContinueWatching" />
              <SettingRow id="hideWatched" />
            </Card>
            <HiddenTitlesCard />
            <Card title="Title Pages">
              <SettingRow id="trailerAutoplay" />
              {(data.trailerAutoplay ?? true) && <SettingRow id="trailerSound" />}
            </Card>
            <Card title="Calendar">
              <SettingRow id="showCalendar" />
            </Card>
          </>
        );
      case "cards":
        return (
          <>
            <Card title="Cards">
              <SettingRow id="showCardTitles" />
              <ToggleRow setting="showCardDetails" title="Show details" checked={data.showCardTitles && data.showCardDetails} disabled={!data.showCardTitles} onChange={(v) => update.mutate({ showCardDetails: v })} />
              <SettingRow id="showCardRatings" />
              {(data.showCardRatings ?? false) && <SettingRow id="cardRatingPosition" />}
              <SettingRow id="ratingColors" />
            </Card>
            <Card title="Episodes">
              <SettingRow id="episodeLayout" />
            </Card>
            <Card title="Spoilers">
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
