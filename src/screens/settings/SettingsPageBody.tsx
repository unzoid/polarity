import { Suspense, type ComponentType } from "react";
import { ManageGate } from "../../components/profileLock/ManageGate";
import type { SectionProps } from "../../components/settings/rows";
import type { PageId } from "../../lib/settings";
import { lazyNamed } from "../../lib/ui";
import { AnimePage } from "./AnimePage";
import { AppearancePage } from "./AppearancePage";
import { BrowsingPage } from "./BrowsingPage";
import { NotificationsPage } from "./NotificationsPage";
import { PlaybackPage } from "./PlaybackPage";
import { SourcesPage } from "./SourcesPage";
import { SubtitlesPage } from "./SubtitlesPage";

// Heavy settings pages (importers, OAuth, drag-reorder, gamepad bindings, marketplace, updater)
// load on demand so opening Settings for a common Playback or Appearance toggle never parses them.
const LazyAccountPage = lazyNamed(() => import("./AccountPage"), "AccountPage");
const LazyAddonsPage = lazyNamed(() => import("./AddonsPage"), "AddonsPage");
const LazyServicesPage = lazyNamed(() => import("./ServicesPage"), "ServicesPage");
const LazyMarketplacePage = lazyNamed(() => import("../../components/Marketplace"), "MarketplacePage");
const LazyControlsPage = lazyNamed(() => import("./ControlsPage"), "ControlsPage");
const LazyControllerPage = lazyNamed(() => import("./ControllerPage"), "ControllerPage");
const LazyAboutPage = lazyNamed(() => import("./AboutPage"), "AboutPage");
const LazyAdvancedPage = lazyNamed(() => import("./AdvancedPage"), "AdvancedPage");

const SECTIONED: Partial<Record<PageId, ComponentType<SectionProps>>> = {
  playback: PlaybackPage, subtitles: SubtitlesPage, browsing: BrowsingPage, anime: AnimePage,
};
const PLAIN: Partial<Record<PageId, ComponentType>> = {
  sources: SourcesPage, appearance: AppearancePage, notifications: NotificationsPage,
};
const LAZY_PAGES = {
  account: LazyAccountPage,
  addons: LazyAddonsPage,
  services: LazyServicesPage,
  marketplace: LazyMarketplacePage,
  controls: LazyControlsPage,
  controller: LazyControllerPage,
  about: LazyAboutPage,
  advanced: LazyAdvancedPage,
} as const;

/** Warms a lazy settings page chunk (e.g. on sidebar hover/focus). */
export function preloadSettingsPage(page: PageId) {
  const target = LAZY_PAGES[page as keyof typeof LAZY_PAGES];
  if (target) void target.preload().catch(() => {});
}

export function SettingsPageBody({ page, section, openSection }: { page: PageId } & SectionProps) {
  if (page === "account") return <ManageGate><Suspense fallback={null}><LazyAccountPage /></Suspense></ManageGate>;
  const Sectioned = SECTIONED[page];
  if (Sectioned) return <Sectioned section={section} openSection={openSection} />;
  const Plain = PLAIN[page];
  if (Plain) return <Plain />;
  const Lazy = LAZY_PAGES[page as keyof typeof LAZY_PAGES];
  return <Suspense fallback={null}><Lazy /></Suspense>;
}
