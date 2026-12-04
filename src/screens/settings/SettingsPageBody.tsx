import type { ComponentType } from "react";
import { MarketplacePage } from "../../components/Marketplace";
import { ManageGate } from "../../components/profileLock/ManageGate";
import type { SectionProps } from "../../components/settings/rows";
import type { PageId } from "../../lib/settings";
import { AboutPage } from "./AboutPage";
import { AccountPage } from "./AccountPage";
import { AddonsPage } from "./AddonsPage";
import { AdvancedPage } from "./AdvancedPage";
import { AnimePage } from "./AnimePage";
import { AppearancePage } from "./AppearancePage";
import { BrowsingPage } from "./BrowsingPage";
import { ControllerPage } from "./ControllerPage";
import { ControlsPage } from "./ControlsPage";
import { NotificationsPage } from "./NotificationsPage";
import { PlaybackPage } from "./PlaybackPage";
import { ServicesPage } from "./ServicesPage";
import { SourcesPage } from "./SourcesPage";
import { SubtitlesPage } from "./SubtitlesPage";

const SECTIONED: Partial<Record<PageId, ComponentType<SectionProps>>> = {
  playback: PlaybackPage, subtitles: SubtitlesPage, browsing: BrowsingPage, anime: AnimePage,
};
const PLAIN: Partial<Record<PageId, ComponentType>> = {
  sources: SourcesPage, appearance: AppearancePage, notifications: NotificationsPage, advanced: AdvancedPage,
  controls: ControlsPage, controller: ControllerPage, marketplace: MarketplacePage, addons: AddonsPage, services: ServicesPage, about: AboutPage,
};

export function SettingsPageBody({ page, section, openSection }: { page: PageId } & SectionProps) {
  if (page === "account") return <ManageGate><AccountPage /></ManageGate>;
  const Sectioned = SECTIONED[page];
  if (Sectioned) return <Sectioned section={section} openSection={openSection} />;
  const Plain = PLAIN[page]!;
  return <Plain />;
}
