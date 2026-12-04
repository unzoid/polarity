import { Suspense } from "react";
import type { PageId } from "../../lib/settings";
import type { SectionProps } from "../../components/settings/rows";
import { ManageGate } from "../../components/profileLock/ManageGate";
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

/** Warms a lazy settings page chunk (e.g. on sidebar hover/focus). */
export function preloadSettingsPage(page: PageId) {
  switch (page) {
    case "account":
      return void LazyAccountPage.preload().catch(() => {});
    case "addons":
      return void LazyAddonsPage.preload().catch(() => {});
    case "services":
      return void LazyServicesPage.preload().catch(() => {});
    case "marketplace":
      return void LazyMarketplacePage.preload().catch(() => {});
    case "controls":
      return void LazyControlsPage.preload().catch(() => {});
    case "controller":
      return void LazyControllerPage.preload().catch(() => {});
    case "about":
      return void LazyAboutPage.preload().catch(() => {});
    case "advanced":
      return void LazyAdvancedPage.preload().catch(() => {});
    default:
      return;
  }
}

/**
 * One settings page's content, drawn inside the settings overlay. Options sit in cards; everything saves the
 * moment it changes, except typed values (keys, addresses), which save on their own button. A long page
 * (PAGE_SECTIONS) shows its list of sections, or the one section open.
 */
export function SettingsPageBody({ page, section, openSection }: { page: PageId } & SectionProps) {
  switch (page) {
    case "account":
      return (
        <ManageGate>
          <Suspense fallback={null}>
            <LazyAccountPage />
          </Suspense>
        </ManageGate>
      );
    case "playback":
      return <PlaybackPage section={section} openSection={openSection} />;
    case "sources":
      return <SourcesPage />;
    case "subtitles":
      return <SubtitlesPage section={section} openSection={openSection} />;
    case "appearance":
      return <AppearancePage />;
    case "browsing":
      return <BrowsingPage section={section} openSection={openSection} />;
    case "anime":
      return <AnimePage section={section} openSection={openSection} />;
    case "notifications":
      return <NotificationsPage />;
    case "advanced":
      return (
        <Suspense fallback={null}>
          <LazyAdvancedPage />
        </Suspense>
      );
    case "controls":
      return (
        <Suspense fallback={null}>
          <LazyControlsPage />
        </Suspense>
      );
    case "controller":
      return (
        <Suspense fallback={null}>
          <LazyControllerPage />
        </Suspense>
      );
    case "marketplace":
      return (
        <Suspense fallback={null}>
          <LazyMarketplacePage />
        </Suspense>
      );
    case "addons":
      return (
        <Suspense fallback={null}>
          <LazyAddonsPage />
        </Suspense>
      );
    case "services":
      return (
        <Suspense fallback={null}>
          <LazyServicesPage />
        </Suspense>
      );
    case "about":
      return (
        <Suspense fallback={null}>
          <LazyAboutPage />
        </Suspense>
      );
  }
}
