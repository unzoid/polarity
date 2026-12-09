import { useQuery } from "@tanstack/react-query";
import { DEFAULT_SUBTITLE_STYLE, SubtitleSettings, subtitleCueVars } from "../../components/player/SubtitleSettings";
import { PhoneSubtitleStyle } from "../../components/settings/PhoneSubtitleStyle";
import { Card, Sections, type SectionProps } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { api } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { keys, useSettings, useUpdateSettings } from "../../lib/net";
import { isDesktop, isTvDevice, os } from "../../lib/platform";
import { usePrefs } from "../../lib/settings";
import { useFormFactor } from "../../lib/ui";

export function SubtitlesPage({ section, openSection }: SectionProps) {
  const t = useT();
  const { data } = useSettings();
  const update = useUpdateSettings();
  const { secondSubtitles } = usePrefs();
  const phone = useFormFactor().form === "phone";
  const { data: hasMpv } = useQuery({ queryKey: keys.mpv, queryFn: api.mpvAvailable, staleTime: Infinity });
  if (!data) return null;
  const style = data.subtitleStyle ?? DEFAULT_SUBTITLE_STYLE;

  const render = (id: string) => {
    switch (id) {
      case "languages":
        return (
          <Card>
            <SettingRow id="audioLanguage" />
            <SettingRow id="subtitleLanguage" />
            {!!data.subtitleLanguage && <SettingRow id="subtitleMode" />}
            <SettingRow id="preferSdh" />
            {hasMpv && <SettingRow id="secondSubtitles" />}
            {hasMpv && secondSubtitles && <SettingRow id="secondSubtitleLanguage" />}
          </Card>
        );
      case "style":
        if (phone) return <PhoneSubtitleStyle style={style} onChange={(patch) => update.mutate({ subtitleStyle: { ...style, ...patch } })} canPosition />;
        return (
          <Card>
            <div className="settings-sub-sample" data-setting="subtitleStyle" style={subtitleCueVars(style)} aria-hidden>
              <span>{t("settings.subtitles.sampleText")}</span>
            </div>
            <div className="settings-card-pad">
              <SubtitleSettings style={style} onChange={(patch) => update.mutate({ subtitleStyle: { ...style, ...patch } })} canPosition />
            </div>
          </Card>
        );
      case "sound":
        return (
          <Card footer={hasMpv === false ? t("settings.subtitles.needsMpv") : undefined}>
            <SettingRow id="dialogueBoost" disabled={hasMpv === false} />
            <SettingRow id="volumeLeveling" disabled={hasMpv === false} />
            <SettingRow id="drcProfile" disabled={hasMpv === false} />
            {(isDesktop || isTvDevice) && <SettingRow id="maxVolume" disabled={hasMpv === false} />}
            {os !== "ios" && <SettingRow id="passthrough" disabled={hasMpv === false} />}
          </Card>
        );
      default:
        return null;
    }
  };

  return <Sections page="subtitles" section={section} openSection={openSection} render={render} />;
}
