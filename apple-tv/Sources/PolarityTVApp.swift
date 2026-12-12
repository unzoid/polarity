import PolarKit
import SwiftUI

/// Polarity for Apple TV: a native SwiftUI cinema experience unified onto `PolarKit` (`PolarClient`).
@main
struct PolarityTVApp: App {
    @StateObject private var library: Library
    @StateObject private var account: Account
    @StateObject private var router = TVRouter()

    init() {
        PolarFont.register()
        let library = Library()
        _library = StateObject(wrappedValue: library)
        _account = StateObject(wrappedValue: Account(library: library))
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(library)
                .environmentObject(account)
                .environmentObject(router)
                .preferredColorScheme(.dark)
        }
    }
}

/// Sign-in and Who's Watching first; then the overlaid-nav cinema shell on one `NavigationStack`.
struct RootView: View {
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var account: Account
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    var body: some View {
        let l10n = PolarL10n.shared
        let resolvedCode = l10n.settingCode == library.settings.displayLanguage
            ? l10n.activeCode
            : PolarL10n.resolveCode(for: library.settings.displayLanguage)
        let effectiveLocale = Locale(identifier: resolvedCode)
        let effectiveDirection: LayoutDirection = PolarInterfaceLanguage.rtlCodes.contains(resolvedCode)
            ? .rightToLeft
            : .leftToRight

        Group {
            if let problem = library.startProblem {
                ZStack {
                    TVAmbientBackground(washOpacity: 0.08)
                    TVEmptyStateView(
                        icon: "exclamationmark.triangle",
                        title: PolarL10n.string("apple_player.tvCannotStart", defaultValue: "Polarity can't start"),
                        message: problem
                    )
                }
            } else {
                switch account.state {
                case .starting:
                    ZStack {
                        TVAmbientBackground(washOpacity: 0.0)
                        VStack(spacing: 28) {
                            PolarFullLogo(height: 52, color: TVTheme.ink.opacity(0.92))
                            ProgressView()
                                .tint(TVTheme.ink)
                        }
                    }
                case .signedOut, .requesting, .waiting:
                    SignInView()
                case let .choosing(profiles):
                    ProfilesView(profiles: profiles)
                case .watching, .unavailable:
                    TVShellView()
                }
            }
        }
        .environment(\.locale, effectiveLocale)
        .environment(\.layoutDirection, effectiveDirection)
        .environment(\.polarL10n, l10n)
        .environment(\.polarFontFamily, library.settings.appearancePreferences.resolvedFontFamily)
        .environment(\.motionReduced, library.settings.motionReduced(system: systemReduceMotion))
        .onAppear {
            PolarL10n.shared.apply(settingCode: library.settings.displayLanguage)
        }
        .onChange(of: library.settings.displayLanguage) { _, next in
            PolarL10n.shared.apply(settingCode: next)
        }
        .onChange(of: account.state) { _, next in
            switch next {
            case .signedOut, .choosing:
                router.popToRoot()
                router.selectedTab = .home
                router.activeFeedPageIsHero = true
            default:
                break
            }
        }
        .task { await account.start() }
    }
}

/// Root tvOS cinema shell:
/// - Full-bleed pure-black canvas + desaturated top-only `TVAmbientBackground` (`0.20` on Hero, `0.10` on stage/rails/search).
/// - Directional `±56pt` RTL-aware slide + atomic dual-alpha crossfade (`AnyTransition.tvTabSwap`, `PolarMotion.tabs`)
///   clipped cleanly underneath the stationary `TVTopNavBar`.
/// - `TVTopNavBar` overlaid at `zIndex(10)` (hidden while a title page is open or when pushed onto Settings/Profiles/Licences).
/// - `router.titleStack.last` presented as a full-screen `ZStack` overlay (`zIndex(40)`).
/// - Complete Menu button chain: Panel -> Title page -> Nav (current tab) -> Home tab -> System exit.
private struct TVShellView: View {
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var account: Account
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.layoutDirection) private var layoutDirection

    @FocusState private var navFocus: TVTopNavFocus?
    @State private var tabTransitionEdge: Edge = .trailing
    @State private var lastSelectedTab: TVTab = .home

    private var activeProfile: AccountProfile? {
        if case let .watching(profile?) = account.state {
            return profile
        }
        guard let status = library.client?.accountStatus(),
              let activeId = status.activeProfileId else { return nil }
        return status.profiles.first(where: { $0.id == activeId })
    }

    private var profileName: String {
        if let profile = activeProfile {
            return profile.name
        }
        if case .unavailable = account.state {
            return L10n.Settings.Section.account
        }
        return account.signedIn ? L10n.Settings.Section.account : L10n.Account.signIn
    }

    private var hasStatusAlert: Bool {
        account.secretsLocked || library.storageProblem != nil
    }

    private var isTitleOpen: Bool {
        !router.titleStack.isEmpty
    }

    private var isNavOverHero: Bool {
        router.selectedTab.isBrowseFeed && router.activeFeedPageIsHero
    }

    private var ambientWashOpacity: Double {
        if isTitleOpen {
            return 0.12
        }
        return isNavOverHero ? 0.20 : 0.10
    }

    var body: some View {
        NavigationStack(path: $router.path) {
            ZStack(alignment: .top) {
                // Layer 0: Pure-black canvas + calm top-only ambient wash (stationary across tab switches)
                TVAmbientBackground(tint: library.ambientTint, washOpacity: ambientWashOpacity)

                // Layer 1: Full-height tab canvas with iOS-parity directional slide + atomic dual-alpha crossfade
                ZStack {
                    tabContent
                        .id(router.selectedTab)
                        .compositingGroup()
                        .transition(
                            .tvTabSwap(
                                insertionFrom: tabTransitionEdge,
                                layoutDirection: layoutDirection,
                                reduceMotion: reduceMotion
                            )
                        )
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()
                .environment(\.tvReturnToTopNav) {
                    router.returnToTopNav()
                }
                .environment(\.tvSelectTab) { nextTab in
                    selectTab(nextTab)
                }
                .onExitCommand(
                    perform: (navFocus == nil && !isTitleOpen)
                        ? { router.returnToTopNav() }
                        : nil
                )
                .focusDisabled(isTitleOpen)

                // Layer 2: Floating top navigation bar overlaid on content (zIndex 10, never clipped)
                TVTopNavBar(
                    selectedTab: $router.selectedTab,
                    navFocus: $navFocus,
                    showAnimeTab: library.showAnimeTab,
                    isOverHero: isNavOverHero,
                    profileAvatarID: activeProfile?.avatar ?? "guest",
                    profileName: profileName,
                    showStatusDot: hasStatusAlert,
                    onOpenAccount: {
                        router.openAccount()
                    },
                    onSelectTab: { tab in
                        selectTab(tab)
                    }
                )
                .opacity(isTitleOpen ? 0 : 1)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isTitleOpen)
                .focusDisabled(isTitleOpen)
                .zIndex(10)

                // Layer 3: Full-screen title page overlay stack (zIndex 40)
                if let activeCard = router.activeTitleCard {
                    TitleView(card: activeCard)
                        .id("\(activeCard.id)#\(router.titleStack.count)")
                        .zIndex(40)
                        .transition(
                            reduceMotion
                                ? .opacity
                                : .asymmetric(
                                    insertion: .opacity.combined(with: .scale(scale: 1.02)),
                                    removal: .opacity
                                )
                        )
                }
            }
            .ignoresSafeArea()
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(for: Playing.self) { playing in
                SourcesView(playing: playing)
            }
            .navigationDestination(for: AccountPage.self) { _ in
                AccountView()
            }
            .navigationDestination(for: ProfilesPage.self) { _ in
                ProfilesView(profiles: library.client?.accountStatus().profiles ?? [])
            }
            .navigationDestination(for: SearchPage.self) { _ in
                SearchView()
            }
            .navigationDestination(for: LicencesPage.self) { _ in
                LicencesView()
            }
            .navigationDestination(for: PlaylistDetailPage.self) { page in
                TVPlaylistDetailView(page: page)
            }
        }
        .fullScreenCover(item: $router.activePlayer) { playing in
            SourcesView(playing: playing)
        }
        .onChange(of: navFocus) { _, newValue in
            router.isTopNavFocused = (newValue != nil)
        }
        .onChange(of: router.focusTopNavToken) { _, _ in
            guard router.titleStack.isEmpty else { return }
            navFocus = .tab(router.selectedTab)
        }
        .onChange(of: router.selectedTab) { oldValue, newValue in
            guard newValue != lastSelectedTab else { return }
            let order = TVTab.visibleTabs(animeEnabled: library.showAnimeTab)
            tabTransitionEdge = PolarMotion.edge(from: oldValue, to: newValue, in: order)
            lastSelectedTab = newValue
        }
        .onChange(of: library.showAnimeTab) { _, enabled in
            if !enabled && router.selectedTab == .anime {
                selectTab(.home)
            }
        }
    }

    private func selectTab(_ next: TVTab) {
        guard next != router.selectedTab else {
            handleTabSelection(next)
            return
        }
        let order = TVTab.visibleTabs(animeEnabled: library.showAnimeTab)
        tabTransitionEdge = PolarMotion.edge(from: router.selectedTab, to: next, in: order)
        lastSelectedTab = next
        let animation: Animation = reduceMotion ? PolarMotion.reduced : TVTheme.tabSwap
        withAnimation(animation) {
            router.selectedTab = next
        }
        handleTabSelection(next)
    }

    private func handleTabSelection(_ tab: TVTab) {
        router.activeFeedPageIsHero = tab.isBrowseFeed
        if tab.isBrowseFeed {
            if let hero = library.heroCard(for: tab) {
                library.updateAmbientTint(for: hero)
            }
        } else if tab == .myPolarity, let first = library.continueWatching.first {
            library.updateAmbientTint(for: first.asCard)
        }
    }

    @ViewBuilder
    private var tabContent: some View {
        switch router.selectedTab {
        case .search:
            SearchView()
        case .home, .shows, .movies, .anime:
            HomeView(tab: router.selectedTab)
        case .myPolarity:
            MyPolarityView()
        }
    }
}

/// Route for pushing the Account & Settings screen.
struct AccountPage: Hashable, Sendable {}

/// Full-screen message used by player, sources, and error states.
struct Notice: View {
    let title: String
    let message: String

    var body: some View {
        TVEmptyStateView(title: title, message: message)
    }
}
