import { useQuery } from "@tanstack/react-query";
import { Card, PickRow, Sections, ToggleRow, type SectionProps } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { api } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { keys, useSettings, useUpdateSettings } from "../../lib/net";
import { buildChannel, isDesktop } from "../../lib/platform";
import { usePrefs } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";

export function PlaybackPage({ section, openSection }: SectionProps) {
  const t = useT();
  const { data } = useSettings();
  const update = useUpdateSettings();
  const { data: discord } = useQuery({ queryKey: keys.discord, queryFn: api.discordAvailable, staleTime: Infinity });
  const { discordPresence } = usePrefs();
  const { form, touch } = useFormFactor();
  if (!data) return null;
  const recapsOn = data.autoSkipRecaps ?? data.autoSkip;

  const render = (id: string) => {
    switch (id) {
      case "autoplay":
        return (
          <Card>
            <SettingRow id="autoPickSource" />
            <SettingRow id="autoplayNext" />
            {data.autoplayNext && <SettingRow id="autoplayCountdown" />}
            {data.autoplayNext && <SettingRow id="stillWatchingAfter" />}
            <SettingRow id="nextUpTiming" />
          </Card>
        );
      case "skipping":
        return (
          <Card>
            <SettingRow id="autoSkip" />
            <ToggleRow data-setting="autoSkipRecaps" title={t("settings.playback.autoSkipRecaps")} checked={recapsOn} onChange={(v) => update.mutate({ autoSkipRecaps: v })} />
            {(data.autoSkip || recapsOn) && <SettingRow id="autoSkipDelay" />}
            <SettingRow id="preferFileChapters" />
          </Card>
        );
      case "resuming":
        return (
          <Card>
            <SettingRow id="resumePlayback" />
            {(data.resumePlayback ?? true) && <SettingRow id="resumeRewind" />}
            <SettingRow id="watchedThreshold" />
          </Card>
        );
      case "downloads":
        return (
          <Card>
            <SettingRow id="autoDownloadNext" />
            <SettingRow id="autoDownloadRemoveWatched" />
          </Card>
        );
      case "player":
        return (
          <Card>
            <SettingRow id="startFullscreen" />
            <SettingRow id="pauseOnMinimize" />
            {discord && <SettingRow id="discordPresence" />}
            {discord === false && buildChannel === "dev" && isDesktop && (
              <PickRow setting="discordPresence" title="Show on Discord" caption="Not set up for dev builds: this build was made without the Polarity Dev Discord application, so it doesn't show on Discord.">
                {null}
              </PickRow>
            )}
            {discord && discordPresence !== "off" && <SettingRow id="discordJoin" />}
            <ToggleRow data-setting="rememberSpeed" title={t("settings.playback.rememberSpeed")} checked={!!data.rememberSpeed} onChange={(v) => update.mutate({ rememberSpeed: v, playbackSpeed: 1 })} />
          </Card>
        );
      case "controls":
        return (
          <Card>
            <SettingRow id="timeDisplay" />
            <SettingRow id="showPlayingFormat" />
            <SettingRow id="loadingDetails" />
            <SettingRow id="seekStep" />
            <SettingRow id="controlsHideSecs" />
            <SettingRow id="pauseShowsControls" />
            <SettingRow id="pauseDetails" />
            <SettingRow id="holdSpeed" />
            <SettingRow id="clickAction" />
            <SettingRow id="wheelAction" />
            {form === "phone" && touch && <SettingRow id="swipeGestures" />}
          </Card>
        );
      default:
        return null;
    }
  };

  return <Sections page="playback" section={section} openSection={openSection} render={render} />;
}
