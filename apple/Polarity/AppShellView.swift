import PolarFFI
import PolarKit
import SwiftUI
import UIKit

/// Root native iOS & iPadOS shell with a system `TabView` (sidebar-adaptable on iPadOS 18+,
/// scroll-minimizing on iOS 26+), independent `NavigationStack` per tab (pop-to-root on re-tap),
/// Polarity's animated Title Drawer, serialized root modal & local-file player coordinator,
/// live Watch Party bottom accessory / pill, universal & notification deep-link routing,
/// and global + modal-aware toast overlays.
struct AppShellView: View {
    fileprivate enum RootModal: String, Identifiable, Equatable, CaseIterable {
        case settings
        case profileSwitcher
        case watchParty
        case signIn

        var id: String { rawValue }
        var isFullScreen: Bool { self == .signIn }
    }

    private enum RootCover: Identifiable, Equatable {
        case signIn
        case localPlayer(PlaybackSessionRequest)

        var id: String {
            switch self {
            case .signIn: "signIn"
            case let .localPlayer(request): "localPlayer:\(request.id)"
            }
        }

        static func == (lhs: RootCover, rhs: RootCover) -> Bool {
            lhs.id == rhs.id
        }
    }

    private struct ObservedErrorKey: Equatable {
        let nonce: UInt64
        let message: String?
    }

    private struct DeepLinkTitlePlaceholder: Equatable {
        let kind: String
        let id: String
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

    @State private var localPlaybackRequest: PlaybackSessionRequest?
    @State private var queuedLocalPlaybackRequest: PlaybackSessionRequest?
    @State private var localPlaybackStopAccess: (() -> Void)?
    @State private var queuedLocalPlaybackStopAccess: (() -> Void)?
    @State private var isDismissingLocalPlayer = false

    @State private var resolvingDeepLinkTitle: DeepLinkTitlePlaceholder?
    @State private var deepLinkDetailTask: Task<Void, Never>?
    @State private var lastToastedPartyExitID: UInt64?

    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.motionReduced) private var reduceMotion

    private var usesNativeTabBottomAccessory: Bool {
        if #available(iOS 26.1, *) {
            return true
        }
        return false
    }

    private var activeWatchPartyPillSnapshot: PartySnapshot? {
        guard let party = model.watchParty.state,
              !model.showingWatchParty,
              !drawer.isPresented,
              resolvingDeepLinkTitle == nil else {
            return nil
        }
        return party
    }

    private var fallbackPartyPillBottomPadding: CGFloat {
        if verticalSizeClass == .compact { return 44 }
        guard horizontalSizeClass == .compact else { return 16 }
        return 58
    }

    private var tabSelection: Binding<AppTab> {
        Binding(
            get: { model.selectedTab },
            set: { next in
                if next == model.selectedTab {
                    handleActiveTabRetap(next)
                } else {
                    model.suppressNextTabDrawerClose = false
                    cancelDeepLinkTitleResolution()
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

    private var coverBinding: Binding<RootCover?> {
        Binding(
            get: {
                if let modal = presentedModal, modal.isFullScreen {
                    return .signIn
                }
                if let request = localPlaybackRequest {
                    return .localPlayer(request)
                }
                return nil
            },
            set: { next in
                guard next == nil else { return }
                if let current = presentedModal, current.isFullScreen {
                    lastPresentedModal = current
                    isDismissingModal = true
                    presentedModal = nil
                    scheduleDismissSafetyGuard(for: current)
                } else if localPlaybackRequest != nil {
                    isDismissingLocalPlayer = true
                    localPlaybackRequest = nil
                    scheduleDismissSafetyGuard(for: nil)
                }
            }
        )
    }

    var body: some View {
        applyPresentations(
            applyErrorAndPartyObservers(
                applyRoutingObservers(
                    applyModalObservers(
                        applyLifecycle(shellStage)
                    )
                )
            )
        )
    }

    private var shellStage: some View {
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
            .accessibilityHidden(drawer.isPresented || resolvingDeepLinkTitle != nil)

            if !usesNativeTabBottomAccessory, let party = activeWatchPartyPillSnapshot {
                VStack {
                    Spacer()
                    activeWatchPartyPill(party)
                        .padding(.horizontal, PolarSpacing.md)
                        .padding(.bottom, fallbackPartyPillBottomPadding)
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
            } else if resolvingDeepLinkTitle != nil {
                DeepLinkTitleSkeletonOverlay(onClose: cancelDeepLinkTitleResolution)
                    .zIndex(50)
                    .transition(.opacity)

                Button("") {
                    cancelDeepLinkTitleResolution()
                }
                .keyboardShortcut(.escape, modifiers: [])
                .frame(width: 0, height: 0)
                .opacity(0.001)
                .accessibilityHidden(true)
            }

            if presentedModal == nil && localPlaybackRequest == nil {
                PolarToastOverlay(
                    center: toastCenter,
                    bottomClearance: (drawer.isPresented || resolvingDeepLinkTitle != nil) ? 16 : nil
                )
                .zIndex(90)
            }
        }
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui, value: model.watchParty.state?.code)
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui, value: resolvingDeepLinkTitle)
        .background(PolarColors.canvas.ignoresSafeArea())
        .environment(\.titleDrawer, drawer)
        .environment(\.polarToast, toastCenter)
    }

    private func applyLifecycle<V: View>(_ content: V) -> some View {
        content
            .onAppear(perform: handleShellAppear)
            .task {
                await model.refreshNotificationInbox()
            }
            .onDisappear(perform: handleShellDisappear)
    }

    private func applyModalObservers<V: View>(_ content: V) -> some View {
        content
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
            .onChange(of: presentedModal) { _, modal in
                if modal != .watchParty {
                    surfaceWatchPartyExitIfNeeded(model.watchParty.exitNotice)
                }
            }
    }

    private func applyRoutingObservers<V: View>(_ content: V) -> some View {
        content
            .onChange(of: model.pendingNotificationRoute) { _, route in
                handleNotificationRoute(route)
            }
            .onChange(of: model.pendingOAuthCallbackURL) { _, url in
                handlePendingOAuthCallback(url)
            }
            .onChange(of: model.pendingFriendCode) { _, code in
                handlePendingFriendCode(code)
            }
            .onChange(of: model.pendingSettingsRoute) { _, route in
                handlePendingSettingsRoute(route)
            }
            .onChange(of: model.pendingLocalFilePlayback) { _, file in
                handlePendingLocalFilePlayback(file)
            }
            .onChange(of: model.selectedTab) { _, _ in
                handleSelectedTabChange()
            }
    }

    private func applyErrorAndPartyObservers<V: View>(_ content: V) -> some View {
        let errorKey = ObservedErrorKey(nonce: model.lastErrorNonce, message: model.lastError)
        return content
            .onChange(of: model.accountError) { _, error in
                if let error, !error.isEmpty {
                    toastCenter.show(CoreDiagnostics.redact(error), tone: .error, duration: 4.0)
                }
            }
            .onChange(of: errorKey) { _, next in
                if let error = next.message, !error.isEmpty {
                    toastCenter.show(CoreDiagnostics.redact(error), tone: .error, duration: 4.0)
                }
            }
            .onChange(of: model.watchParty.exitNotice) { _, exit in
                surfaceWatchPartyExitIfNeeded(exit)
            }
            .onChange(of: model.watchParty.isPlayerAttached) { _, attached in
                if !attached {
                    surfaceWatchPartyExitIfNeeded(model.watchParty.exitNotice)
                }
            }
    }

    private func applyPresentations<V: View>(_ content: V) -> some View {
        content
            .sheet(item: sheetBinding, onDismiss: {
                handleModalDismissed(lastPresentedModal)
            }) { modal in
                modalContent(modal)
                    .modifier(ShellModalStyle(settings: model.settings, toastCenter: toastCenter))
                    .modifier(ShellSheetPresentationModifier(modal: modal))
            }
            .fullScreenCover(item: coverBinding, onDismiss: {
                handleCoverDismissed()
            }) { cover in
                coverContent(cover)
            }
    }

    @ViewBuilder
    private func coverContent(_ cover: RootCover) -> some View {
        switch cover {
        case .signIn:
            SignInSheetView(model: model)
                .modifier(ShellModalStyle(settings: model.settings, toastCenter: toastCenter))
                .modifier(ShellSheetPresentationModifier(modal: .signIn))
        case let .localPlayer(request):
            PlayerView(request: request, model: model)
                .modifier(ShellModalStyle(settings: model.settings, toastCenter: toastCenter, colorSchemeOverride: .dark))
        }
    }

    private func handleShellAppear() {
        handlePendingOAuthCallback(model.pendingOAuthCallbackURL)
        handlePendingFriendCode(model.pendingFriendCode)
        handlePendingSettingsRoute(model.pendingSettingsRoute)
        syncInitialModalState()
        handlePendingLocalFilePlayback(model.pendingLocalFilePlayback)
        if let route = model.pendingNotificationRoute {
            handleNotificationRoute(route)
        }
        _ = model.consumeSuppressTabDrawerClose()
        surfaceStorageProblemIfNeeded()
        surfaceWatchPartyExitIfNeeded(model.watchParty.exitNotice)
    }

    private func handleShellDisappear() {
        handoffTask?.cancel()
        dismissSafetyTask?.cancel()
        deepLinkDetailTask?.cancel()
    }

    private func handleSelectedTabChange() {
        if model.consumeSuppressTabDrawerClose() {
            return
        }
        if case .detail = model.pendingNotificationRoute {
            return
        }
        cancelDeepLinkTitleResolution()
        if drawer.isPresented {
            drawer.finishClose()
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
            Tab(L10n.Nav.home, systemImage: "house.fill", value: AppTab.home) {
                tabStack(.home, path: $homePath) { HomeView(model: model) }
            }
            Tab(L10n.Nav.discover, systemImage: "square.grid.2x2.fill", value: AppTab.discover) {
                tabStack(.discover, path: $discoverPath) { DiscoverView(model: model) }
            }
            Tab(L10n.Nav.anime, systemImage: "sparkles", value: AppTab.anime) {
                tabStack(.anime, path: $animePath) { AnimeHubView(model: model) }
            }
            Tab(L10n.Nav.library, systemImage: "bookmark.fill", value: AppTab.library) {
                tabStack(.library, path: $libraryPath) { LibraryView(model: model) }
            }
            Tab(L10n.Nav.search, systemImage: "magnifyingglass", value: AppTab.search, role: .search) {
                tabStack(.search, path: $searchPath) { SearchView(model: model) }
            }
        }
        .tabViewStyle(.sidebarAdaptable)
        .tint(PolarColors.ink)
        .modifier(ShellTabBarBehaviorModifier())
        .modifier(
            ShellWatchPartyBottomAccessoryModifier(
                party: activeWatchPartyPillSnapshot,
                onOpen: {
                    PolarHaptics.impact(.light)
                    model.showingWatchParty = true
                }
            )
        )
        .polarNetflixTabCrossfade(selection: model.selectedTab, reduceMotion: reduceMotion)
        .sensoryFeedback(.selection, trigger: model.selectedTab)
    }

    private var legacyTabView: some View {
        TabView(selection: tabSelection) {
            tabStack(.home, path: $homePath) { HomeView(model: model) }
                .tabItem { Label(L10n.Nav.home, systemImage: "house.fill") }
                .tag(AppTab.home)

            tabStack(.discover, path: $discoverPath) { DiscoverView(model: model) }
                .tabItem { Label(L10n.Nav.discover, systemImage: "square.grid.2x2.fill") }
                .tag(AppTab.discover)

            tabStack(.anime, path: $animePath) { AnimeHubView(model: model) }
                .tabItem { Label(L10n.Nav.anime, systemImage: "sparkles") }
                .tag(AppTab.anime)

            tabStack(.library, path: $libraryPath) { LibraryView(model: model) }
                .tabItem { Label(L10n.Nav.library, systemImage: "bookmark.fill") }
                .tag(AppTab.library)

            tabStack(.search, path: $searchPath) { SearchView(model: model) }
                .tabItem { Label(L10n.Nav.search, systemImage: "magnifyingglass") }
                .tag(AppTab.search)
        }
        .tint(PolarColors.ink)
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
                    PushedTitleDetailDestination(card: card, model: model)
                }
                .navigationDestination(for: CatalogDestination.self) { dest in
                    CatalogGridView(destination: dest, model: model)
                }
                .navigationDestination(for: PlaylistRecord.self) { playlist in
                    PlaylistDetailView(playlistId: playlist.id, model: model)
                }
        }
    }

    // MARK: - Unified Modal & Local-Player Coordinator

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

    private func dismissAllRootModals(preservingQueuedLocalPlayback: Bool = false) {
        handoffTask?.cancel()
        handoffTask = nil
        pendingHandoffModal = nil
        queuedModal = nil
        if !preservingQueuedLocalPlayback {
            queuedLocalPlaybackStopAccess?()
            queuedLocalPlaybackStopAccess = nil
            queuedLocalPlaybackRequest = nil
        }

        for modal in RootModal.allCases {
            setModelFlag(modal, false)
        }

        if let current = presentedModal {
            lastPresentedModal = current
            isDismissingModal = true
            presentedModal = nil
            scheduleDismissSafetyGuard(for: current)
        } else if localPlaybackRequest != nil {
            isDismissingLocalPlayer = true
            localPlaybackRequest = nil
            scheduleDismissSafetyGuard(for: nil)
        }
    }

    private func scheduleDismissSafetyGuard(for modal: RootModal?) {
        dismissSafetyTask?.cancel()
        dismissSafetyTask = Task { @MainActor in
            // If UIKit dropped a colliding presentation, `onDismiss` never fires; recover cleanly so
            // `isDismissingModal` / `isDismissingLocalPlayer` can never wedge presentations (`APPLE-9`).
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled else { return }
            if isDismissingLocalPlayer && localPlaybackRequest == nil && presentedModal == nil {
                handleCoverDismissed()
            } else if isDismissingModal && presentedModal == nil {
                handleModalDismissed(modal)
            }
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
        } else if localPlaybackRequest != nil {
            queuedModal = target
            isDismissingLocalPlayer = true
            localPlaybackRequest = nil
            scheduleDismissSafetyGuard(for: nil)
        } else if isDismissingModal || isDismissingLocalPlayer {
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

    private func handleCoverDismissed() {
        if isDismissingLocalPlayer || (localPlaybackStopAccess != nil && lastPresentedModal != .signIn) {
            dismissSafetyTask?.cancel()
            dismissSafetyTask = nil
            isDismissingLocalPlayer = false
            localPlaybackRequest = nil
            localPlaybackStopAccess?()
            localPlaybackStopAccess = nil
            surfaceWatchPartyExitIfNeeded(model.watchParty.exitNotice)
            drainQueuedPresentation()
        } else {
            handleModalDismissed(lastPresentedModal)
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
        drainQueuedPresentation()
    }

    private func drainQueuedPresentation() {
        if let nextLocal = queuedLocalPlaybackRequest {
            let stopAccess = queuedLocalPlaybackStopAccess
            queuedLocalPlaybackRequest = nil
            queuedLocalPlaybackStopAccess = nil
            handoffTask?.cancel()
            handoffTask = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(80))
                guard !Task.isCancelled else {
                    stopAccess?()
                    return
                }
                if presentedModal == nil && !isDismissingModal && localPlaybackRequest == nil && !isDismissingLocalPlayer {
                    lastPresentedModal = nil
                    localPlaybackStopAccess?()
                    localPlaybackStopAccess = stopAccess
                    localPlaybackRequest = nextLocal
                } else {
                    stopAccess?()
                }
            }
            return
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
            if presentedModal == nil && !isDismissingModal && localPlaybackRequest == nil && !isDismissingLocalPlayer {
                lastPresentedModal = next
                presentedModal = next
            }
        }
    }

    // MARK: - Shell Chrome & Routing

    private func startupErrorView(_ error: String) -> some View {
        let redacted = CoreDiagnostics.redact(error)
        return VStack {
            Spacer()
            PolarErrorState(
                title: PolarL10n.string("apple_browse.startupErrorTitle", defaultValue: "Polarity Couldn't Start"),
                message: redacted,
                retryTitle: PolarL10n.string("apple_browse.copyErrorDetails", defaultValue: "Copy Error Details"),
                onRetry: {
                    UIPasteboard.general.string = "Polarity iOS Startup Error: \(redacted)"
                    toastCenter.show(
                        PolarL10n.string("apple_browse.errorDetailsCopied", defaultValue: "Redacted error details copied."),
                        tone: .info
                    )
                }
            )
            Spacer()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PolarColors.canvas.ignoresSafeArea())
    }

    private func activeWatchPartyPill(_ party: PartySnapshot) -> some View {
        let status = WatchPartyPillStatus(party: party)
        return Button {
            PolarHaptics.impact(.light)
            model.showingWatchParty = true
        } label: {
            HStack(spacing: 10) {
                Circle()
                    .fill(status.dotColor)
                    .frame(width: 8, height: 8)
                VStack(alignment: .leading, spacing: 1) {
                    Text(
                        PolarL10n.format(
                            "apple_browse.watchPartyPillTitle",
                            defaultValue: "Watch Party · %1$@",
                            party.code
                        )
                    )
                        .font(.polar(.caption, weight: .bold).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)
                    Text(status.subtitle)
                        .font(.polar(.caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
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
        .accessibilityLabel(
            PolarL10n.format(
                "apple_browse.a11yActiveWatchParty",
                defaultValue: "Active Watch Party %1$@, %2$@",
                party.code,
                status.accessibilityStatus
            )
        )
        .accessibilityHint(
            PolarL10n.string("apple_browse.a11yOpenWatchPartyHint", defaultValue: "Opens Watch Party controls")
        )
    }

    private func handleActiveTabRetap(_ tab: AppTab) {
        if resolvingDeepLinkTitle != nil {
            PolarHaptics.selection()
            cancelDeepLinkTitleResolution()
            return
        }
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

    private func handlePendingOAuthCallback(_ url: URL?) {
        guard let url else { return }
        if OAuthSessionRunner.shared.handleExternalCallback(url) {
            model.pendingOAuthCallbackURL = nil
        } else if !model.showingSettings {
            model.pendingSettingsRoute = "trackers"
            model.showingSettings = true
        }
    }

    private func handlePendingFriendCode(_ code: String?) {
        guard let code, !code.isEmpty else { return }
        if model.pendingSettingsRoute == nil {
            model.pendingSettingsRoute = "friends"
        }
        if !model.showingSettings {
            model.showingSettings = true
        }
    }

    private func handlePendingSettingsRoute(_ route: String?) {
        guard let route, !route.isEmpty else { return }
        if !model.showingSettings {
            model.showingSettings = true
        }
    }

    private func handlePendingLocalFilePlayback(_ file: LocalMediaFile?) {
        guard let file else { return }
        model.pendingLocalFilePlayback = nil

        guard let resolved = model.localFiles.resolvePlayableURL(for: file) else {
            toastCenter.show(
                PolarL10n.format(
                    "apple_browse.localFileAccessError",
                    defaultValue: "Couldn't access \"%1$@\". Import it from Library to play.",
                    file.name
                ),
                tone: .error,
                duration: 4.0
            )
            return
        }

        let localId = "local:\(file.id)"
        let resumeAt = model.progressForVideo(metaId: localId, videoId: localId)
        let request = file.asPlaybackRequest(resolvedURL: resolved.url, resumeAt: resumeAt)

        cancelDeepLinkTitleResolution()
        if drawer.isPresented {
            drawer.finishClose()
        }

        if presentedModal != nil || localPlaybackRequest != nil || isDismissingModal || isDismissingLocalPlayer {
            queuedLocalPlaybackStopAccess?()
            queuedLocalPlaybackRequest = request
            queuedLocalPlaybackStopAccess = resolved.stopAccess
            dismissAllRootModals(preservingQueuedLocalPlayback: true)
        } else {
            lastPresentedModal = nil
            localPlaybackStopAccess?()
            localPlaybackStopAccess = resolved.stopAccess
            localPlaybackRequest = request
        }
    }

    private func cancelDeepLinkTitleResolution() {
        deepLinkDetailTask?.cancel()
        deepLinkDetailTask = nil
        resolvingDeepLinkTitle = nil
    }

    private func locallyKnownCard(kind: String, id: String) -> Card? {
        if let saved = model.library.first(where: { $0.id == id })?.asCard,
           !saved.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return saved
        }
        if let cw = model.continueWatching.first(where: { $0.metaId == id })?.asCard,
           !cw.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return cw
        }
        if let hist = model.watchHistory.first(where: { $0.metaId == id })?.asCard,
           !hist.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return hist
        }
        if let ep = model.recentNotificationEpisodes.first(where: { $0.showId == id }),
           !ep.showName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return Card(
                id: id,
                kind: kind,
                name: ep.showName,
                poster: ep.showPoster,
                background: ep.showBackground,
                logo: nil,
                releaseInfo: nil,
                rating: nil
            )
        }
        if let hydrated = model.hydratedPlaylistMeta[id],
           hydrated.isHydrated,
           !hydrated.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return hydrated.asCard
        }
        if let dl = model.downloads.first(where: { $0.metaId == id }),
           !dl.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return Card(
                id: id,
                kind: dl.kind,
                name: dl.name,
                poster: dl.poster,
                background: dl.background,
                logo: nil,
                releaseInfo: nil,
                rating: nil
            )
        }
        return nil
    }

    private func handleNotificationRoute(_ route: NotificationRouteInfo?) {
        guard let route else { return }
        model.pendingNotificationRoute = nil
        switch route {
        case let .detail(kind, id):
            dismissAllRootModals()
            cancelDeepLinkTitleResolution()
            if let existing = locallyKnownCard(kind: kind, id: id) {
                drawer.open(card: existing)
                return
            }

            let placeholder = DeepLinkTitlePlaceholder(kind: kind, id: id)
            let fallbackCard = Card(
                id: id,
                kind: kind,
                name: "",
                poster: nil,
                background: nil,
                logo: nil,
                releaseInfo: nil,
                rating: nil
            )
            guard let client = model.client else {
                drawer.open(card: fallbackCard)
                return
            }
            resolvingDeepLinkTitle = placeholder
            deepLinkDetailTask = Task { @MainActor in
                let resolved = try? await client.meta(kind: kind, id: id).card
                guard !Task.isCancelled, resolvingDeepLinkTitle == placeholder else { return }
                resolvingDeepLinkTitle = nil
                deepLinkDetailTask = nil
                drawer.open(card: resolved ?? fallbackCard)
            }
        case .downloads:
            cancelDeepLinkTitleResolution()
            model.pendingLibrarySection = "Downloads"
            model.selectedTab = .library
        case .library:
            cancelDeepLinkTitleResolution()
            model.selectedTab = .library
        case let .party(code):
            cancelDeepLinkTitleResolution()
            model.pendingPartyCode = normalizePartyCode(input: code)
            model.showingWatchParty = true
        }
    }

    private func surfaceWatchPartyExitIfNeeded(_ exit: PartyExitInfo?) {
        guard let exit, !exit.text.isEmpty else { return }
        guard lastToastedPartyExitID != exit.id else { return }
        // When WatchPartySheetView or PlayerView is active, it surfaces the exit notice directly.
        guard presentedModal != .watchParty,
              !model.watchParty.isPlayerAttached,
              localPlaybackRequest == nil else {
            return
        }
        lastToastedPartyExitID = exit.id
        toastCenter.show(
            CoreDiagnostics.redact(exit.text),
            tone: .warning,
            icon: "person.2.wave.2",
            duration: 4.5,
            title: L10n.Social.watchParty
        )
        model.watchParty.dismissExit()
    }

    private func surfaceStorageProblemIfNeeded() {
        guard !shownStorageWarning, let problem = model.client?.storageProblem(), !problem.isEmpty else { return }
        shownStorageWarning = true
        toastCenter.show(
            PolarL10n.string(
                "apple_browse.localStorageWarning",
                defaultValue: "Local storage warning — open Diagnostics for details."
            ),
            tone: .warning,
            actionTitle: L10n.Nav.settings,
            action: { model.showingSettings = true },
            duration: 5.0
        )
    }
}

// MARK: - Watch Party Pill Status & iOS 26 Tab Bar Modifiers

private struct WatchPartyPillStatus {
    let dotColor: Color
    let subtitle: String
    let accessibilityStatus: String

    init(party: PartySnapshot) {
        if party.status == .error || !(party.error ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            dotColor = PolarColors.danger
            subtitle = PolarL10n.string("apple_browse.partyConnectionIssue", defaultValue: "Connection issue")
            accessibilityStatus = PolarL10n.string("apple_browse.a11yPartyConnectionIssue", defaultValue: "connection issue")
        } else if party.knocking {
            dotColor = PolarColors.warning
            subtitle = PolarL10n.string("apple_browse.partyWaitingForHost", defaultValue: "Waiting for host…")
            accessibilityStatus = PolarL10n.string("apple_browse.a11yPartyWaitingForHost", defaultValue: "waiting for host approval")
        } else {
            switch party.status {
            case .live:
                let count = party.members.count
                let viewers = PolarL10n.format(
                    "apple_browse.partyViewerCount",
                    defaultValue: "%1$lld viewers",
                    Int64(count)
                )
                dotColor = PolarColors.online
                subtitle = viewers
                accessibilityStatus = PolarL10n.format(
                    "apple_browse.a11yPartyConnected",
                    defaultValue: "connected, %1$@",
                    viewers
                )
            case .connecting:
                dotColor = PolarColors.warning
                subtitle = PolarL10n.string("apple_browse.partyConnecting", defaultValue: "Connecting…")
                accessibilityStatus = PolarL10n.string("apple_browse.a11yPartyConnecting", defaultValue: "connecting")
            case .error:
                dotColor = PolarColors.danger
                subtitle = PolarL10n.string("apple_browse.partyConnectionIssue", defaultValue: "Connection issue")
                accessibilityStatus = PolarL10n.string("apple_browse.a11yPartyConnectionIssue", defaultValue: "connection issue")
            }
        }
    }
}

private struct ShellTabBarBehaviorModifier: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 26.0, *) {
            content.tabBarMinimizeBehavior(.onScrollDown)
        } else {
            content
        }
    }
}

private struct ShellWatchPartyBottomAccessoryModifier: ViewModifier {
    let party: PartySnapshot?
    let onOpen: () -> Void

    func body(content: Content) -> some View {
        if #available(iOS 26.1, *) {
            content.tabViewBottomAccessory(isEnabled: party != nil) {
                if let party {
                    WatchPartyBottomAccessoryView(party: party, onOpen: onOpen)
                }
            }
        } else {
            content
        }
    }
}

@available(iOS 26.1, *)
private struct WatchPartyBottomAccessoryView: View {
    let party: PartySnapshot
    let onOpen: () -> Void

    @Environment(\.tabViewBottomAccessoryPlacement) private var placement

    var body: some View {
        let status = WatchPartyPillStatus(party: party)
        Button(action: onOpen) {
            if placement == .inline {
                HStack(spacing: 8) {
                    Circle()
                        .fill(status.dotColor)
                        .frame(width: 8, height: 8)
                    Text(
                        PolarL10n.format(
                            "apple_browse.watchPartyPillShort",
                            defaultValue: "Party · %1$@",
                            party.code
                        )
                    )
                        .font(.polar(.caption, weight: .bold).monospacedDigit())
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.up")
                        .font(.polar(.caption2, weight: .bold))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                .padding(.horizontal, 12)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            } else {
                HStack(spacing: 10) {
                    Circle()
                        .fill(status.dotColor)
                        .frame(width: 8, height: 8)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(
                            PolarL10n.format(
                                "apple_browse.watchPartyPillTitle",
                                defaultValue: "Watch Party · %1$@",
                                party.code
                            )
                        )
                            .font(.polar(.caption, weight: .bold).monospacedDigit())
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        Text(status.subtitle)
                            .font(.polar(.caption2))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    Image(systemName: "chevron.up")
                        .font(.polar(.caption, weight: .bold))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
                .padding(.horizontal, 14)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(
            PolarL10n.format(
                "apple_browse.a11yActiveWatchParty",
                defaultValue: "Active Watch Party %1$@, %2$@",
                party.code,
                status.accessibilityStatus
            )
        )
        .accessibilityHint(
            PolarL10n.string("apple_browse.a11yOpenWatchPartyHint", defaultValue: "Opens Watch Party controls")
        )
    }
}

// MARK: - Pushed Title Detail & Empty-Name Deep-Link Skeleton

/// Wraps `TitleDetailView` when pushed in a tab `NavigationStack` (`inDrawer == false`) so it
/// gets a native inline navigation title, matching `PolarColors.titlePage` surface, and a clean
/// loading skeleton when a notification/universal link arrives with an empty `card.name`.
private struct PushedTitleDetailDestination: View {
    let card: Card
    @Bindable var model: AppModel

    @State private var resolvedCard: Card?
    @State private var resolutionFinished = false

    private var activeCard: Card {
        resolvedCard ?? card
    }

    private var trimmedName: String {
        activeCard.name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var isResolvingEmptyName: Bool {
        trimmedName.isEmpty && !resolutionFinished
    }

    var body: some View {
        Group {
            if isResolvingEmptyName {
                TitleDetailLoadingSkeleton()
            } else {
                TitleDetailView(card: activeCard, model: model)
            }
        }
        .background(PolarColors.titlePage.ignoresSafeArea())
        .navigationTitle(trimmedName.isEmpty ? L10n.Detail.details : trimmedName)
        .navigationBarTitleDisplayMode(.inline)
        .task(id: card.id) {
            guard card.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                resolutionFinished = true
                return
            }
            if let existing = model.library.first(where: { $0.id == card.id })?.asCard,
               !existing.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                resolvedCard = existing
                resolutionFinished = true
                return
            }
            if let existing = model.continueWatching.first(where: { $0.metaId == card.id })?.asCard,
               !existing.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                resolvedCard = existing
                resolutionFinished = true
                return
            }
            if let client = model.client,
               let fetched = try? await client.meta(kind: card.kind, id: card.id).card {
                resolvedCard = fetched
            }
            resolutionFinished = true
        }
    }
}

/// Full-bleed loading skeleton matching `TitleDetailView`'s 16:9 media header, title block,
/// stacked pill CTAs, and overview rhythm while resolving an empty-name deep-link card.
private struct TitleDetailLoadingSkeleton: View {
    @Environment(\.verticalSizeClass) private var verticalSizeClass

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                PolarSkeleton(cornerRadius: 0)
                    .aspectRatio(16.0 / 9.0, contentMode: .fill)
                    .frame(maxWidth: .infinity, maxHeight: verticalSizeClass == .compact ? 160 : nil)
                    .clipped()

                VStack(alignment: .leading, spacing: 14) {
                    PolarSkeleton(cornerRadius: 6)
                        .frame(width: 220, height: 26)
                    PolarSkeleton(cornerRadius: 5)
                        .frame(width: 150, height: 14)

                    VStack(spacing: 10) {
                        PolarSkeleton(cornerRadius: PolarRadii.pill)
                            .frame(height: 42)
                        PolarSkeleton(cornerRadius: PolarRadii.pill)
                            .frame(height: 42)
                    }
                    .padding(.top, 4)

                    VStack(alignment: .leading, spacing: 8) {
                        PolarSkeleton(cornerRadius: 4)
                            .frame(height: 13)
                        PolarSkeleton(cornerRadius: 4)
                            .frame(height: 13)
                        PolarSkeleton(cornerRadius: 4)
                            .frame(width: 210, height: 13)
                    }
                    .padding(.top, 6)
                }
                .padding(.horizontal, 20)
            }
            .padding(.bottom, 36)
        }
        .scrollDisabled(true)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PolarColors.titlePage.ignoresSafeArea())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            PolarL10n.string("apple_browse.a11yLoadingTitleDetails", defaultValue: "Loading title details")
        )
    }
}

/// Drawer-aligned skeleton overlay shown briefly while resolving an uncached notification or
/// universal-link `.detail` route so `TitleDetailView` opens with populated metadata.
private struct DeepLinkTitleSkeletonOverlay: View {
    let onClose: () -> Void
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass

    private var isRegular: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    var body: some View {
        ZStack {
            if isRegular {
                Color.black.opacity(0.60)
                    .ignoresSafeArea()
                    .onTapGesture(perform: onClose)
            }

            ZStack(alignment: .topTrailing) {
                TitleDetailLoadingSkeleton()

                Button {
                    PolarHaptics.selection()
                    onClose()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(.subheadline, weight: .bold))
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .frame(width: 34, height: 34)
                        .polarGlass(in: Circle(), interactive: true, onArtwork: true)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.top, 12)
                .padding(.trailing, 12)
                .accessibilityLabel(L10n.Common.close)
            }
            .frame(
                maxWidth: isRegular ? 850 : .infinity,
                maxHeight: isRegular ? 720 : .infinity
            )
            .clipShape(
                RoundedRectangle(
                    cornerRadius: isRegular ? PolarRadii.dialog : 0,
                    style: .continuous
                )
            )
            .shadow(
                color: isRegular ? Color.black.opacity(0.70) : .clear,
                radius: isRegular ? 40 : 0,
                y: isRegular ? 18 : 0
            )
        }
    }
}

// MARK: - Root Modal Styling & Sheet Detents

/// Applies spec-aligned detents, drag indicators, and sheet backgrounds to root modals while
/// preserving native iOS 26 Liquid Glass chrome on partial-detent sheets.
private struct ShellSheetPresentationModifier: ViewModifier {
    let modal: AppShellView.RootModal
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    func body(content: Content) -> some View {
        switch modal {
        case .settings, .signIn:
            content
                .presentationDetents([.large])
                .presentationBackground(PolarColors.sheet)
        case .profileSwitcher:
            content
                .presentationDetents([.large])
                .presentationDragIndicator(.hidden)
                .presentationBackground(PolarColors.sheet)
        case .watchParty:
            let sized = content
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
            if #available(iOS 26.0, *), !reduceTransparency {
                sized
            } else {
                sized.presentationBackground(PolarColors.sheet)
            }
        }
    }
}

/// Ensures root modal sheets and fullScreenCovers inherit Polarity's dynamic color scheme,
/// reactive preferences/accent/font environment, monochrome nav chrome tint, and modal-layer toast overlay.
private struct ShellModalStyle: ViewModifier {
    let settings: PolarSettingsDocument
    let toastCenter: PolarToastCenter
    var colorSchemeOverride: ColorScheme? = nil

    func body(content: Content) -> some View {
        content
            .polarityPreferences(settings)
            .preferredColorScheme(colorSchemeOverride ?? settings.resolvedColorScheme)
            .tint(PolarColors.ink)
            .environment(\.polarToast, toastCenter)
            .overlay {
                PolarToastOverlay(center: toastCenter, bottomClearance: 12)
            }
    }
}
