import PolarFFI
import PolarKit
import SwiftUI
import UIKit

/// Root native iOS & iPadOS shell with a system `TabView` (sidebar-adaptable on iPadOS 18+),
/// independent `NavigationStack` per tab (pop-to-root on re-tap), Polarity's animated Title Drawer,
/// serialized root modal coordinator (prevents SwiftUI sheet conflicts), active Watch Party pill,
/// notification deep-link routing, and global toast overlay.
struct AppShellView: View {
    private enum RootModal: String, Identifiable, Equatable, CaseIterable {
        case settings
        case profileSwitcher
        case watchParty
        case signIn

        var id: String { rawValue }
        var isFullScreen: Bool { self == .signIn }
    }

    @Bindable var model: AppModel
    @State private var drawer = TitleDrawerCoordinator()
    @State private var toastCenter = PolarToastCenter()

    @State private var homePath = NavigationPath()
    @State private var discoverPath = NavigationPath()
    @State private var animePath = NavigationPath()
    @State private var libraryPath = NavigationPath()
    @State private var searchPath = NavigationPath()
    @State private var shownStorageWarning = false

    @State private var presentedModal: RootModal?
    @State private var lastPresentedModal: RootModal?
    @State private var queuedModal: RootModal?
    @State private var pendingHandoffModal: RootModal?
    @State private var isDismissingModal = false
    @State private var handoffTask: Task<Void, Never>?
    @State private var dismissSafetyTask: Task<Void, Never>?
    @State private var lastObservedTab: AppTab?
    @State private var suppressDrawerCloseOnNextTabChange = false

    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.motionReduced) private var reduceMotion

    private var tabSelection: Binding<AppTab> {
        Binding(
            get: { model.selectedTab },
            set: { next in
                if next == model.selectedTab {
                    handleActiveTabRetap(next)
                } else {
                    if drawer.isPresented {
                        drawer.finishClose()
                    }
                    model.selectedTab = next
                }
            }
        )
    }

    private var sheetBinding: Binding<RootModal?> {
        Binding(
            get: {
                guard let modal = presentedModal, !modal.isFullScreen else { return nil }
                return modal
            },
            set: { next in
                if next == nil, let current = presentedModal, !current.isFullScreen {
                    lastPresentedModal = current
                    isDismissingModal = true
                    presentedModal = nil
                    scheduleDismissSafetyGuard(for: current)
                }
            }
        )
    }

    private var coverBinding: Binding<RootModal?> {
        Binding(
            get: {
                guard let modal = presentedModal, modal.isFullScreen else { return nil }
                return modal
            },
            set: { next in
                if next == nil, let current = presentedModal, current.isFullScreen {
                    lastPresentedModal = current
                    isDismissingModal = true
                    presentedModal = nil
                    scheduleDismissSafetyGuard(for: current)
                }
            }
        )
    }

    var body: some View {
        ZStack {
            Group {
                if let error = model.startError {
                    startupErrorView(error)
                } else if #available(iOS 18.0, *) {
                    modernTabView
                } else {
                    legacyTabView
                }
            }
            .accessibilityHidden(drawer.isPresented)

            if let party = model.watchParty.state, !model.showingWatchParty, !drawer.isPresented {
                VStack {
                    Spacer()
                    activeWatchPartyPill(party)
                        .padding(.horizontal, PolarSpacing.md)
                        .padding(.bottom, horizontalSizeClass == .compact ? 86 : 18)
                }
                .zIndex(30)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            if drawer.isPresented {
                TitleDrawerOverlay(drawer: drawer, model: model)
                    .zIndex(50)

                // Hardware keyboard Escape dismisses the Title Drawer cleanly on iPadOS / Catalyst.
                Button("") {
                    drawer.requestClose()
                }
                .keyboardShortcut(.escape, modifiers: [])
                .frame(width: 0, height: 0)
                .opacity(0.001)
                .accessibilityHidden(true)
            }

            PolarToastOverlay(center: toastCenter)
                .zIndex(90)
        }
        .animation(reduceMotion ? .easeOut(duration: 0.16) : PolarMotion.ui, value: model.watchParty.state?.code)
        .background(PolarColors.canvas.ignoresSafeArea())
        .environment(\.titleDrawer, drawer)
        .environment(\.polarToast, toastCenter)
        .onAppear {
            lastObservedTab = model.selectedTab
            syncInitialModalState()
            if let route = model.pendingNotificationRoute {
                handleNotificationRoute(route)
            }
            surfaceStorageProblemIfNeeded()
        }
        .onChange(of: model.showingSettings) { _, now in
            handleModelFlagChange(.settings, isPresented: now)
        }
        .onChange(of: model.showingProfileSwitcher) { _, now in
            handleModelFlagChange(.profileSwitcher, isPresented: now)
        }
        .onChange(of: model.showingWatchParty) { _, now in
            handleModelFlagChange(.watchParty, isPresented: now)
        }
        .onChange(of: model.showingSignIn) { _, now in
            handleModelFlagChange(.signIn, isPresented: now)
        }
        .onChange(of: model.pendingNotificationRoute) { _, route in
            handleNotificationRoute(route)
        }
        .onChange(of: model.selectedTab) { _, nextTab in
            lastObservedTab = nextTab
            if suppressDrawerCloseOnNextTabChange {
                suppressDrawerCloseOnNextTabChange = false
                return
            }
            if case .detail = model.pendingNotificationRoute {
                return
            }
            if drawer.isPresented {
                drawer.finishClose()
            }
        }
        .onChange(of: model.accountError) { _, error in
            if let error, !error.isEmpty {
                toastCenter.show(error, tone: .error, duration: 4.0)
            }
        }
        .sheet(item: sheetBinding, onDismiss: {
            handleModalDismissed(lastPresentedModal)
        }) { modal in
            modalContent(modal)
                .modifier(ShellModalStyle(settings: model.settings, toastCenter: toastCenter))
        }
        .fullScreenCover(item: coverBinding, onDismiss: {
            handleModalDismissed(lastPresentedModal)
        }) { modal in
            modalContent(modal)
                .modifier(ShellModalStyle(settings: model.settings, toastCenter: toastCenter))
        }
    }

    @ViewBuilder
    private func modalContent(_ modal: RootModal) -> some View {
        switch modal {
        case .settings:
            SettingsView(model: model)
        case .profileSwitcher:
            ProfileSwitcherSheet(model: model)
        case .watchParty:
            WatchPartySheetView(model: model)
        case .signIn:
            SignInSheetView(model: model)
        }
    }

    @available(iOS 18.0, *)
    private var modernTabView: some View {
        TabView(selection: tabSelection) {
            Tab("Home", systemImage: "house.fill", value: AppTab.home) {
                tabStack(.home, path: $homePath) { HomeView(model: model) }
            }
            Tab("Discover", systemImage: "square.grid.2x2.fill", value: AppTab.discover) {
                tabStack(.discover, path: $discoverPath) { DiscoverView(model: model) }
            }
            Tab("Anime", systemImage: "sparkles", value: AppTab.anime) {
                tabStack(.anime, path: $animePath) { AnimeHubView(model: model) }
            }
            Tab("Library", systemImage: "bookmark.fill", value: AppTab.library) {
                tabStack(.library, path: $libraryPath) { LibraryView(model: model) }
            }
            Tab("Search", systemImage: "magnifyingglass", value: AppTab.search, role: .search) {
                tabStack(.search, path: $searchPath) { SearchView(model: model) }
            }
        }
        .tabViewStyle(.sidebarAdaptable)
        .tint(model.settings.resolvedAccentColor)
        .polarNetflixTabCrossfade(selection: model.selectedTab, reduceMotion: reduceMotion)
        .sensoryFeedback(.selection, trigger: model.selectedTab)
    }

    private var legacyTabView: some View {
        TabView(selection: tabSelection) {
            tabStack(.home, path: $homePath) { HomeView(model: model) }
                .tabItem { Label("Home", systemImage: "house.fill") }
                .tag(AppTab.home)

            tabStack(.discover, path: $discoverPath) { DiscoverView(model: model) }
                .tabItem { Label("Discover", systemImage: "square.grid.2x2.fill") }
                .tag(AppTab.discover)

            tabStack(.anime, path: $animePath) { AnimeHubView(model: model) }
                .tabItem { Label("Anime", systemImage: "sparkles") }
                .tag(AppTab.anime)

            tabStack(.library, path: $libraryPath) { LibraryView(model: model) }
                .tabItem { Label("Library", systemImage: "bookmark.fill") }
                .tag(AppTab.library)

            tabStack(.search, path: $searchPath) { SearchView(model: model) }
                .tabItem { Label("Search", systemImage: "magnifyingglass") }
                .tag(AppTab.search)
        }
        .tint(model.settings.resolvedAccentColor)
        .polarNetflixTabCrossfade(selection: model.selectedTab, reduceMotion: reduceMotion)
        .sensoryFeedback(.selection, trigger: model.selectedTab)
    }

    @ViewBuilder
    private func tabStack<Content: View>(
        _ tab: AppTab,
        path: Binding<NavigationPath>,
        @ViewBuilder root: () -> Content
    ) -> some View {
        NavigationStack(path: path) {
            root()
                .navigationDestination(for: Card.self) { card in
                    TitleDetailView(card: card, model: model)
                }
                .navigationDestination(for: CatalogDestination.self) { dest in
                    CatalogGridView(destination: dest, model: model)
                }
                .navigationDestination(for: PlaylistRecord.self) { playlist in
                    PlaylistDetailView(playlistId: playlist.id, model: model)
                }
        }
        .tint(PolarColors.ink)
    }

    // MARK: - Unified Modal Coordinator

    private func syncInitialModalState() {
        if model.showingSignIn {
            requestModal(.signIn)
        } else if model.showingWatchParty {
            requestModal(.watchParty)
        } else if model.showingProfileSwitcher {
            requestModal(.profileSwitcher)
        } else if model.showingSettings {
            requestModal(.settings)
        }
    }

    private func setModelFlag(_ modal: RootModal, _ value: Bool) {
        switch modal {
        case .settings:
            if model.showingSettings != value { model.showingSettings = value }
        case .profileSwitcher:
            if model.showingProfileSwitcher != value { model.showingProfileSwitcher = value }
        case .watchParty:
            if model.showingWatchParty != value { model.showingWatchParty = value }
        case .signIn:
            if model.showingSignIn != value { model.showingSignIn = value }
        }
    }

    private func isModelFlagTrue(_ modal: RootModal) -> Bool {
        switch modal {
        case .settings: model.showingSettings
        case .profileSwitcher: model.showingProfileSwitcher
        case .watchParty: model.showingWatchParty
        case .signIn: model.showingSignIn
        }
    }

    private func scheduleDismissSafetyGuard(for modal: RootModal) {
        dismissSafetyTask?.cancel()
        dismissSafetyTask = Task { @MainActor in
            // If UIKit dropped a colliding presentation, `onDismiss` never fires; recover cleanly so
            // `isDismissingModal` can never wedge root modals permanently (`APPLE-9`).
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled, isDismissingModal, presentedModal == nil else { return }
            handleModalDismissed(modal)
        }
    }

    private func handleModelFlagChange(_ modal: RootModal, isPresented: Bool) {
        if isPresented {
            requestModal(modal)
        } else if presentedModal == modal {
            handoffTask?.cancel()
            handoffTask = nil
            pendingHandoffModal = nil
            lastPresentedModal = modal
            isDismissingModal = true
            presentedModal = nil
            scheduleDismissSafetyGuard(for: modal)
        } else if queuedModal == modal {
            queuedModal = nil
        } else if pendingHandoffModal == modal {
            handoffTask?.cancel()
            handoffTask = nil
            pendingHandoffModal = nil
        }
    }

    private func requestModal(_ target: RootModal) {
        handoffTask?.cancel()
        handoffTask = nil
        pendingHandoffModal = nil

        if presentedModal == target {
            return
        }
        if let current = presentedModal {
            // Another sheet/cover is active (e.g. Sign In or Watch Party tapped inside Settings):
            // queue `target` and cleanly dismiss `current` first so SwiftUI never drops or hijacks it.
            queuedModal = target
            lastPresentedModal = current
            isDismissingModal = true
            setModelFlag(current, false)
            presentedModal = nil
            scheduleDismissSafetyGuard(for: current)
        } else if isDismissingModal {
            // A previous modal is mid-dismissal in the same runloop tick; wait for `onDismiss`.
            queuedModal = target
        } else {
            dismissSafetyTask?.cancel()
            dismissSafetyTask = nil
            for other in RootModal.allCases where other != target {
                setModelFlag(other, false)
            }
            lastPresentedModal = target
            presentedModal = target
        }
    }

    private func handleModalDismissed(_ dismissed: RootModal?) {
        dismissSafetyTask?.cancel()
        dismissSafetyTask = nil
        isDismissingModal = false
        if let dismissed {
            if queuedModal != dismissed && pendingHandoffModal != dismissed {
                setModelFlag(dismissed, false)
            }
            if presentedModal == dismissed {
                presentedModal = nil
            }
        }
        guard let next = queuedModal else { return }
        queuedModal = nil
        setModelFlag(next, true)
        handoffTask?.cancel()
        pendingHandoffModal = next
        handoffTask = Task { @MainActor in
            // Give UIKit one beat to complete modal presentation-controller teardown.
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled, pendingHandoffModal == next else { return }
            pendingHandoffModal = nil
            guard isModelFlagTrue(next) else { return }
            if presentedModal == nil && !isDismissingModal {
                lastPresentedModal = next
                presentedModal = next
            }
        }
    }

    // MARK: - Shell Chrome & Routing

    private func startupErrorView(_ error: String) -> some View {
        VStack {
            Spacer()
            PolarErrorState(
                title: "Polarity Couldn't Start",
                message: error,
                retryTitle: "Copy Error Details",
                onRetry: {
                    let sanitized = error.replacingOccurrences(
                        of: #"(/Users/[^\s:]+|/var/[^\s:]+|/private/[^\s:]+)"#,
                        with: "<redacted-path>",
                        options: .regularExpression
                    )
                    UIPasteboard.general.string = "Polarity iOS Startup Error: \(sanitized)"
                    toastCenter.show("Redacted error details copied.", tone: .info)
                }
            )
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PolarColors.canvas.ignoresSafeArea())
    }

    private func activeWatchPartyPill(_ party: PartySnapshot) -> some View {
        Button {
            PolarHaptics.impact(.light)
            model.showingWatchParty = true
        } label: {
            HStack(spacing: 10) {
                Circle()
                    .fill(PolarColors.online)
                    .frame(width: 8, height: 8)
                VStack(alignment: .leading, spacing: 1) {
                    Text("Watch Party · \(party.code)")
                        .font(.polar(.caption, weight: .bold).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)
                    Text("\(party.members.count) \(party.members.count == 1 ? "viewer" : "viewers")")
                        .font(.polar(.caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                Spacer(minLength: 8)
                Image(systemName: "chevron.up")
                    .font(.polar(.caption, weight: .bold))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .frame(maxWidth: 320, minHeight: 44)
            .polarGlass(in: Capsule(), interactive: true)
            .shadow(color: Color.black.opacity(0.22), radius: 12, y: 4)
        }
        .polarPressable()
        .accessibilityLabel("Active Watch Party \(party.code), \(party.members.count) \(party.members.count == 1 ? "viewer" : "viewers")")
        .accessibilityHint("Opens Watch Party controls")
    }

    private func handleActiveTabRetap(_ tab: AppTab) {
        if drawer.isPresented {
            PolarHaptics.selection()
            drawer.requestClose()
            return
        }
        switch tab {
        case .home where !homePath.isEmpty:
            PolarHaptics.selection()
            homePath = NavigationPath()
        case .discover where !discoverPath.isEmpty:
            PolarHaptics.selection()
            discoverPath = NavigationPath()
        case .anime where !animePath.isEmpty:
            PolarHaptics.selection()
            animePath = NavigationPath()
        case .library where !libraryPath.isEmpty:
            PolarHaptics.selection()
            libraryPath = NavigationPath()
        case .search where !searchPath.isEmpty:
            PolarHaptics.selection()
            searchPath = NavigationPath()
        default:
            break
        }
    }

    private func handleNotificationRoute(_ route: NotificationRouteInfo?) {
        guard let route else { return }
        model.pendingNotificationRoute = nil
        switch route {
        case let .detail(kind, id):
            if let lastObservedTab, lastObservedTab != model.selectedTab {
                suppressDrawerCloseOnNextTabChange = true
            }
            let existing = model.library.first(where: { $0.id == id })?.asCard
                ?? model.continueWatching.first(where: { $0.metaId == id })?.asCard
            let card = existing ?? Card(
                id: id,
                kind: kind,
                name: "",
                poster: nil,
                background: nil,
                logo: nil,
                releaseInfo: nil,
                rating: nil
            )
            drawer.open(card: card)
        case .downloads:
            model.pendingLibrarySection = "Downloads"
            model.selectedTab = .library
        case .library:
            model.selectedTab = .library
        case let .party(code):
            model.pendingPartyCode = normalizePartyCode(input: code)
            model.showingWatchParty = true
        }
    }

    private func surfaceStorageProblemIfNeeded() {
        guard !shownStorageWarning, let problem = model.client?.storageProblem(), !problem.isEmpty else { return }
        shownStorageWarning = true
        toastCenter.show(
            "Local storage warning — open Diagnostics for details.",
            tone: .warning,
            actionTitle: "Settings",
            action: { model.showingSettings = true },
            duration: 5.0
        )
    }
}

/// Ensures root modal sheets and fullScreenCovers inherit Polarity's dynamic color scheme,
/// accent color, font family, preferences environment, and toast presenter.
private struct ShellModalStyle: ViewModifier {
    let settings: PolarSettingsDocument
    let toastCenter: PolarToastCenter

    func body(content: Content) -> some View {
        let _ = PolarFont.applyFontPreference(settings.uiFont)
        content
            .font(.polar(.body))
            .polarityPreferences(settings)
            .preferredColorScheme(settings.resolvedColorScheme)
            .tint(PolarColors.ink)
            .environment(\.polarToast, toastCenter)
    }
}
