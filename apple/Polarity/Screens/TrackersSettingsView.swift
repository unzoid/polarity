import AuthenticationServices
import PolarKit
import SwiftUI
import UIKit

/// Links Trakt, Simkl, AniList, and MyAnimeList with Device Code polling (primary for Trakt & Simkl),
/// native `ASWebAuthenticationSession` OAuth + PKCE manual paste (for AniList & MyAnimeList),
/// My List import, scrobbling preferences, and Keychain token storage.
struct TrackersSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarL10n) private var polarL10n
    @Environment(\.polarAccent) private var accent
    @Environment(\.openURL) private var openURL

    /// Active foreground operation (`startOAuth`, `finishManual`, `importFrom`, `unlink`).
    @State private var busyService: TrackerKind?
    /// Active interactive `ASWebAuthenticationSession` service (prevents duplicate callback handling).
    @State private var activeOAuthService: TrackerKind?
    /// Active Device Code sign-in / polling service — decoupled from `busyService` so cancelling
    /// device polling never clobbers another tracker's busy state.
    @State private var pollingService: TrackerKind?
    @State private var deviceFlowGeneration: UInt64 = 0
    @State private var activeDeviceCode: TrackerDeviceCodeInfo?
    @State private var deviceSecondsLeft = 0
    @State private var copiedDeviceCode = false
    @State private var copyFeedbackTask: Task<Void, Never>?
    @State private var deviceStartTask: Task<Void, Never>?
    @State private var devicePollTask: Task<Void, Never>?
    @State private var deviceTimerTask: Task<Void, Never>?

    @State private var manualPasteTarget: ManualPasteTarget?
    @State private var manualPasteValue = ""
    @State private var manualPasteOpenedServices: Set<TrackerKind> = []
    @State private var manualPasteError: String?

    @State private var pendingUnlink: TrackerStatusInfo?
    @State private var statusBanner: String?
    @State private var errorMessage: String?
    @State private var lastHandledOAuthCallback: String?
    @State private var referenceDate = Date()
    @State private var lastSyncedTimestamps: [TrackerKind: Date] = [:]

    @AppStorage("polarity.prefs.autoScrobble") private var autoScrobble = true
    @AppStorage("polarity.prefs.askRating") private var askRating = false

    private struct ManualPasteTarget: Identifiable {
        let service: TrackerKind
        var id: TrackerKind { service }
    }

    private var hasAnyLinkedTracker: Bool {
        model.trackers.contains(where: \.linked)
    }

    private var hasRatingTrackerLinked: Bool {
        model.trackers.contains {
            $0.linked && ($0.service == .trakt || $0.service == .simkl || $0.service == .anilist || $0.service == .mal)
        }
    }

    private var pendingOAuthReadyKey: String {
        "\(model.pendingOAuthCallbackURL?.absoluteString ?? "")|\(model.client != nil)|\(model.isBootstrapping)|\(busyService == nil)"
    }

    private var anySignInActive: Bool {
        busyService != nil || pollingService != nil || OAuthSessionRunner.shared.isAuthenticating
    }

    private var activeSpaceKey: String {
        if let raw = model.accountStatus.activeProfileId?.trimmingCharacters(in: .whitespacesAndNewlines),
           !raw.isEmpty {
            return raw
        }
        return "local"
    }

    var body: some View {
        List {
            if let errorMessage {
                Section {
                    PolarNoticeCard(
                        icon: "exclamationmark.triangle.fill",
                        title: PolarL10n.string("apple_settings.trackerErrorTitle", defaultValue: "Tracker Error"),
                        message: errorMessage,
                        tint: PolarColors.danger
                    ) {
                        Button {
                            self.errorMessage = nil
                        } label: {
                            Image(systemName: "xmark")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(PolarL10n.string("apple_settings.dismissError", defaultValue: "Dismiss Error"))
                    }
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            }

            if let statusBanner {
                Section {
                    PolarNoticeCard(
                        icon: "checkmark.circle.fill",
                        message: statusBanner,
                        tint: PolarColors.good
                    ) {
                        Button {
                            self.statusBanner = nil
                        } label: {
                            Image(systemName: "xmark")
                                .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(PolarL10n.string("apple_settings.dismissNotice", defaultValue: "Dismiss notice"))
                    }
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                }
            }

            if let dc = activeDeviceCode {
                Section {
                    deviceCodeCard(dc)
                        .polarGroupedRow()
                } header: {
                    PolarGroupedSectionHeader(
                        PolarL10n.format("apple_settings.finishServiceSignInHeader", defaultValue: "Finish %1$@ Sign-In", serviceName(dc.service))
                    )
                }
            }

            if hasAnyLinkedTracker {
                Section {
                    Toggle(isOn: $autoScrobble) {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("play.circle")
                            Text(PolarL10n.string("apple_settings.scrobblePlaybackAutomatically", defaultValue: "Scrobble Playback Automatically"))
                                .polarText(.body)
                                .foregroundStyle(PolarColors.ink)
                        }
                    }
                    .tint(accent)
                    .polarGroupedRow()

                    if hasRatingTrackerLinked {
                        Toggle(isOn: $askRating) {
                            HStack(spacing: 12) {
                                PolarMonochromeIconTile("star")
                                Text(PolarL10n.string("apple_settings.askRatingAfterFinishing", defaultValue: "Ask for a Rating After Finishing"))
                                    .polarText(.body)
                                    .foregroundStyle(PolarColors.ink)
                            }
                        }
                        .tint(accent)
                        .polarGroupedRow()
                    }
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_settings.scrobblingRatingsHeader", defaultValue: "Scrobbling & Ratings"))
                } footer: {
                    Text(PolarL10n.string("apple_settings.scrobblingRatingsFooter", defaultValue: "Updates your linked trackers when you start, pause, or finish watching a title."))
                        .polarText(.caption)
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }

            ForEach(model.trackers, id: \.service) { tracker in
                trackerSection(for: tracker)
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .tint(PolarColors.ink)
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(PolarL10n.string("apple_settings.trackersAndListsTitle", defaultValue: "Trackers & Lists"))
        .refreshable {
            model.reloadLocalState()
            refreshLastSyncedTimestamps()
        }
        .onAppear {
            model.reloadLocalState()
            refreshLastSyncedTimestamps()
        }
        .onChange(of: model.accountStatus.activeProfileId) { _, _ in
            refreshLastSyncedTimestamps()
        }
        .onChange(of: pendingOAuthReadyKey, initial: true) { _, _ in
            handlePendingOAuthCallback(model.pendingOAuthCallbackURL)
        }
        .onDisappear {
            cancelDeviceFlow()
            OAuthSessionRunner.shared.cancelActiveSession()
        }
        .confirmationDialog(
            PolarL10n.format(
                "apple_settings.disconnectTrackerConfirmTitle",
                defaultValue: "Disconnect %1$@?",
                pendingUnlink?.displayName ?? PolarL10n.string("apple_settings.trackerFallbackName", defaultValue: "Tracker")
            ),
            isPresented: Binding(
                get: { pendingUnlink != nil },
                set: { if !$0 { pendingUnlink = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_settings.disconnectAction", defaultValue: "Disconnect"), role: .destructive) {
                if let target = pendingUnlink {
                    pendingUnlink = nil
                    Task { await unlink(target.service) }
                }
            }
            Button(L10n.Common.cancel, role: .cancel) { pendingUnlink = nil }
        } message: {
            Text(PolarL10n.string("apple_settings.disconnectTrackerConfirmMessage", defaultValue: "Removes the saved token from this device's Keychain. Your local Polarity library and watch history stay untouched."))
        }
        .sheet(item: $manualPasteTarget) { target in
            manualPasteSheet(for: target.service)
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackground(PolarColors.sheet)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
        }
    }

    // MARK: - Subviews

    @ViewBuilder
    private func trackerSection(for tracker: TrackerStatusInfo) -> some View {
        let isBusyHere = busyService == tracker.service
        let isPollingHere = pollingService == tracker.service
        let isStartingDeviceHere = isPollingHere && activeDeviceCode == nil
        let signInDisabled = anySignInActive || !tracker.configured
        let mutationDisabled = busyService != nil || isPollingHere

        Section {
            HStack(spacing: 12) {
                PolarMonochromeIconTile(iconFor(tracker.service))
                VStack(alignment: .leading, spacing: 2) {
                    Text(tracker.displayName)
                        .polarText(.headline)
                        .foregroundStyle(PolarColors.ink)
                    trackerStatusSubtitle(for: tracker, isPolling: isPollingHere)
                }
                Spacer(minLength: 8)
                if isBusyHere || isStartingDeviceHere {
                    ProgressView()
                        .tint(PolarColors.ink)
                }
            }
            .padding(.vertical, 2)
            .polarGroupedRow()

            if tracker.linked {
                if tracker.refused {
                    if usesDeviceCodePrimary(tracker.service) {
                        Button {
                            launchDeviceFlow(tracker.service)
                        } label: {
                            Label(
                                PolarL10n.format("apple_settings.reconnectNamedService", defaultValue: "Reconnect %1$@", tracker.displayName),
                                systemImage: "qrcode"
                            )
                                .polarText(.headline)
                                .foregroundStyle(PolarColors.ink)
                        }
                        .disabled(signInDisabled)
                        .polarGroupedRow()
                    } else {
                        Button {
                            Task { await startOAuth(tracker.service) }
                        } label: {
                            Label(
                                PolarL10n.format("apple_settings.reconnectNamedService", defaultValue: "Reconnect %1$@", tracker.displayName),
                                systemImage: "arrow.clockwise.circle"
                            )
                                .polarText(.headline)
                                .foregroundStyle(PolarColors.ink)
                        }
                        .disabled(signInDisabled)
                        .polarGroupedRow()

                        if tracker.configured {
                            Button {
                                openManualPasteSheet(for: tracker.service)
                            } label: {
                                Label(
                                    PolarL10n.format("apple_settings.pasteServiceTokenCallback", defaultValue: "Paste %1$@ Token or Callback…", tracker.displayName),
                                    systemImage: "doc.on.clipboard"
                                )
                                    .polarText(.body)
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                            .disabled(signInDisabled)
                            .polarGroupedRow()
                        }
                    }
                }

                Button {
                    Task { await importFrom(tracker.service) }
                } label: {
                    Label(importButtonTitle(for: tracker.service), systemImage: "square.and.arrow.down")
                        .polarText(.body)
                        .foregroundStyle(tracker.refused ? PolarColors.inkTertiary : PolarColors.ink)
                }
                .disabled(mutationDisabled || tracker.refused)
                .polarGroupedRow()

                Button(role: .destructive) {
                    pendingUnlink = tracker
                } label: {
                    Label(
                        PolarL10n.format("apple_settings.disconnectNamedService", defaultValue: "Disconnect %1$@", tracker.displayName),
                        systemImage: "link.badge.minus"
                    )
                        .polarText(.body)
                        .foregroundStyle(PolarColors.danger)
                }
                .disabled(mutationDisabled)
                .polarGroupedRow()
            } else if tracker.configured {
                if usesDeviceCodePrimary(tracker.service) {
                    Button {
                        launchDeviceFlow(tracker.service)
                    } label: {
                        HStack(spacing: 12) {
                            Label(
                                PolarL10n.format("apple_settings.signInWithService", defaultValue: "Sign In with %1$@", tracker.displayName),
                                systemImage: "qrcode"
                            )
                                .polarText(.headline)
                                .foregroundStyle(PolarColors.ink)
                            Spacer(minLength: 8)
                            Text(PolarL10n.string("apple_settings.deviceCodeBadge", defaultValue: "Device Code"))
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.inkTertiary)
                        }
                    }
                    .disabled(signInDisabled)
                    .polarGroupedRow()
                } else {
                    Button {
                        Task { await startOAuth(tracker.service) }
                    } label: {
                        Label(
                            PolarL10n.format("apple_settings.signInWithService", defaultValue: "Sign In with %1$@", tracker.displayName),
                            systemImage: "safari"
                        )
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                    }
                    .disabled(signInDisabled)
                    .polarGroupedRow()

                    Button {
                        openManualPasteSheet(for: tracker.service)
                    } label: {
                        Label(
                            PolarL10n.format("apple_settings.pasteServiceTokenCallback", defaultValue: "Paste %1$@ Token or Callback…", tracker.displayName),
                            systemImage: "doc.on.clipboard"
                        )
                            .polarText(.body)
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    .disabled(signInDisabled)
                    .polarGroupedRow()
                }
            }
        } header: {
            PolarGroupedSectionHeader(tracker.displayName)
        } footer: {
            if let footer = footerFor(tracker.service) {
                Text(footer)
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
    }

    @ViewBuilder
    private func trackerStatusSubtitle(for tracker: TrackerStatusInfo, isPolling: Bool) -> some View {
        if isPolling {
            Text(
                activeDeviceCode != nil
                    ? PolarL10n.string("apple_settings.waitingForBrowserAuth", defaultValue: "Waiting for browser authorization…")
                    : PolarL10n.string("apple_settings.requestingDeviceCode", defaultValue: "Requesting device code…")
            )
                .polarText(.caption)
                .foregroundStyle(accent)
        } else if tracker.linked {
            if tracker.refused {
                Text(PolarL10n.string("apple_settings.signInExpiredReconnect", defaultValue: "Sign-in expired — reconnect"))
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.warning)
            } else {
                Text(
                    PolarL10n.format(
                        "apple_settings.linkedAsAccount",
                        defaultValue: "Linked as %1$@",
                        tracker.accountName ?? PolarL10n.string("apple_settings.userFallbackName", defaultValue: "User")
                    )
                )
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.good)
                if let syncedAt = lastSyncedTimestamps[tracker.service] {
                    Text(PolarL10n.format("apple_settings.lastSyncedRelative", defaultValue: "Last synced %1$@", formattedLastSynced(syncedAt)))
                        .polarText(.caption)
                        .monospacedDigit()
                        .foregroundStyle(PolarColors.inkTertiary)
                }
            }
        } else if !tracker.configured {
            Text(PolarL10n.string("apple_settings.clientIdNotConfigured", defaultValue: "Client ID not configured in this build"))
                .polarText(.caption)
                .foregroundStyle(PolarColors.inkTertiary)
        } else {
            Text(PolarL10n.string("apple_settings.notLinkedStatus", defaultValue: "Not linked"))
                .polarText(.caption)
                .foregroundStyle(PolarColors.inkSecondary)
        }
    }

    private func deviceCodeCard(_ dc: TrackerDeviceCodeInfo) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(PolarL10n.format("apple_settings.enterCodeAtUrl", defaultValue: "Enter this code at %1$@:", dc.verificationUrl))
                .polarText(.caption)
                .foregroundStyle(PolarColors.inkSecondary)

            HStack(spacing: 12) {
                Text(dc.userCode)
                    .font(.system(.title2, design: .monospaced).weight(.bold))
                    .foregroundStyle(PolarColors.ink)
                    .environment(\.layoutDirection, .leftToRight)
                    .textSelection(.enabled)
                Spacer(minLength: 8)
                Button {
                    copyDeviceCode(dc.userCode)
                } label: {
                    Label(
                        copiedDeviceCode ? L10n.Common.copied : L10n.Common.copy,
                        systemImage: copiedDeviceCode ? "checkmark" : "doc.on.doc"
                    )
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.ink)
                }
                .buttonStyle(.bordered)
                .tint(PolarColors.ink)
                .controlSize(.small)
            }

            HStack(spacing: 8) {
                ProgressView()
                    .controlSize(.small)
                    .tint(accent)
                Text(deviceWaitText)
                    .polarText(.caption)
                    .foregroundStyle(PolarColors.inkSecondary)
                    .monospacedDigit()
            }

            HStack(spacing: 10) {
                if let url = URL(string: dc.completeUrl ?? dc.verificationUrl) {
                    Button {
                        openURL(url)
                    } label: {
                        Label(
                            PolarL10n.format("apple_settings.openNamedService", defaultValue: "Open %1$@", serviceName(dc.service)),
                            systemImage: "safari"
                        )
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                }
                Button(L10n.Common.cancel, role: .cancel) {
                    cancelDeviceFlow()
                }
                .buttonStyle(.bordered)
                .tint(PolarColors.ink)
                .controlSize(.regular)
            }
        }
        .padding(.vertical, 6)
    }

    private func manualPasteSheet(for service: TrackerKind) -> some View {
        let name = serviceName(service)
        let hasOpened = manualPasteOpenedServices.contains(service)
        let trimmed = manualPasteValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let isWorking = busyService == service

        return NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: PolarSpacing.md) {
                    PolarNoticeCard(
                        icon: service == .mal ? "key.fill" : "safari",
                        title: PolarL10n.format("apple_settings.signInWithService", defaultValue: "Sign In with %1$@", name),
                        message: service == .mal
                            ? PolarL10n.string("apple_settings.malManualSignInInstructions", defaultValue: "1. Tap Open MyAnimeList to initialize a secure sign-in session.\n2. Allow Polarity in your browser.\n3. Copy the full redirect URL (or return automatically) and paste it below.")
                            : PolarL10n.string("apple_settings.anilistManualSignInInstructions", defaultValue: "1. Tap Open AniList and allow Polarity.\n2. Copy the token or callback link AniList displays.\n3. Paste it below to finish connecting."),
                        tint: PolarColors.inkSecondary
                    )

                    if let manualPasteError {
                        PolarNoticeCard(
                            icon: "exclamationmark.triangle.fill",
                            title: PolarL10n.string("apple_settings.couldNotConnectTitle", defaultValue: "Couldn't Connect"),
                            message: manualPasteError,
                            tint: PolarColors.danger
                        )
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        Text(PolarL10n.string("apple_settings.step1AuthorizeBrowser", defaultValue: "Step 1 · Authorize in Browser"))
                            .polarText(.micro)
                            .foregroundStyle(PolarColors.inkTertiary)

                        Button {
                            openServiceForManualPaste(service)
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: hasOpened ? "checkmark.circle.fill" : "safari")
                                Text(
                                    hasOpened
                                        ? PolarL10n.format("apple_settings.openNamedServiceAgain", defaultValue: "Open %1$@ Again", name)
                                        : PolarL10n.format("apple_settings.openNamedService", defaultValue: "Open %1$@", name)
                                )
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle())
                        .disabled(isWorking)

                        if service == .mal && !hasOpened {
                            Text(PolarL10n.string("apple_settings.malOpenFirstHint", defaultValue: "Open MyAnimeList first so Polarity prepares your sign-in code before pasting."))
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.inkSecondary)
                        } else if hasOpened {
                            Text(
                                service == .mal
                                    ? PolarL10n.string("apple_settings.sessionReadyPasteCallback", defaultValue: "Session ready — paste the callback URL below.")
                                    : PolarL10n.string("apple_settings.sessionReadyPasteTokenOrCallback", defaultValue: "Session ready — paste the token or callback URL below.")
                            )
                                .polarText(.caption)
                                .foregroundStyle(PolarColors.good)
                        }
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Text(
                                service == .mal
                                    ? PolarL10n.string("apple_settings.step2PasteCallbackUrl", defaultValue: "Step 2 · Paste Callback URL")
                                    : PolarL10n.string("apple_settings.step2PasteTokenOrCallbackUrl", defaultValue: "Step 2 · Paste Token or Callback URL")
                            )
                                .polarText(.micro)
                                .foregroundStyle(PolarColors.inkTertiary)
                            Spacer()
                            PolarPasteButton(title: PolarL10n.string("apple_settings.paste", defaultValue: "Paste")) {
                                if let pasted = UIPasteboard.general.string {
                                    manualPasteValue = pasted
                                    manualPasteError = nil
                                }
                            }
                        }

                        TextField(
                            service == .mal
                                ? "polarity://oauth/mal?code=…"
                                : PolarL10n.string("apple_settings.tokenOrCallbackUrlPlaceholder", defaultValue: "Token or callback URL"),
                            text: $manualPasteValue,
                            axis: .vertical
                        )
                        .lineLimit(2...4)
                        .polarText(.body)
                        .foregroundStyle(PolarColors.ink)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .padding(12)
                        .background(
                            PolarColors.surface,
                            in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                                .strokeBorder(PolarColors.hairlineStrong, lineWidth: 1)
                        )

                        Button {
                            Task { await finishManualFromSheet(service, value: trimmed) }
                        } label: {
                            HStack(spacing: 8) {
                                if isWorking {
                                    ProgressView()
                                        .controlSize(.small)
                                        .tint(PolarColors.pillInk)
                                }
                                Text(
                                    isWorking
                                        ? PolarL10n.string("apple_settings.connectingStatus", defaultValue: "Connecting…")
                                        : PolarL10n.format("apple_settings.connectNamedService", defaultValue: "Connect %1$@", name)
                                )
                            }
                            .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle())
                        .disabled(trimmed.isEmpty || busyService != nil)
                        .opacity(trimmed.isEmpty || busyService != nil ? 0.5 : 1)
                    }
                }
                .padding(PolarSpacing.md)
            }
            .background(PolarColors.sheet.ignoresSafeArea())
            .navigationTitle(name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(L10n.Common.cancel) {
                        manualPasteTarget = nil
                    }
                    .foregroundStyle(PolarColors.ink)
                    .disabled(isWorking)
                }
            }
        }
        .tint(PolarColors.ink)
    }

    // MARK: - Actions

    private var deviceWaitText: String {
        guard deviceSecondsLeft > 0 else {
            return PolarL10n.string("apple_settings.waitingForAuthorization", defaultValue: "Waiting for authorization…")
        }
        let m = deviceSecondsLeft / 60
        let s = deviceSecondsLeft % 60
        let time = String(format: "%d:%02d", m, s)
        return PolarL10n.format("apple_settings.waitingForAuthorizationExpires", defaultValue: "Waiting for authorization · expires in %1$@", time)
    }

    private func copyDeviceCode(_ code: String) {
        UIPasteboard.general.string = code
        PolarHaptics.selection()
        copiedDeviceCode = true
        copyFeedbackTask?.cancel()
        copyFeedbackTask = Task {
            try? await Task.sleep(for: .seconds(1.8))
            guard !Task.isCancelled else { return }
            copiedDeviceCode = false
        }
    }

    private func openManualPasteSheet(for service: TrackerKind) {
        manualPasteValue = ""
        manualPasteError = nil
        manualPasteTarget = ManualPasteTarget(service: service)
    }

    private func openServiceForManualPaste(_ service: TrackerKind) {
        guard let client = model.client else {
            manualPasteError = PolarL10n.string("apple_settings.coreUnavailable", defaultValue: "Polarity core is unavailable.")
            return
        }
        manualPasteError = nil
        do {
            // Always initialize Rust's pending OAuth / PKCE verifier before opening the browser.
            let info = try client.trackerStartOauth(service: service, redirectUri: nil)
            guard let url = URL(string: info.authorizeUrl) else {
                manualPasteError = PolarL10n.string("apple_settings.invalidAuthorizeUrl", defaultValue: "Invalid authorize URL.")
                return
            }
            manualPasteOpenedServices.insert(service)
            openURL(url)
        } catch {
            manualPasteError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func startOAuth(_ service: TrackerKind) async {
        guard !anySignInActive, let client = model.client else { return }
        busyService = service
        activeOAuthService = service
        errorMessage = nil
        statusBanner = nil
        defer {
            if activeOAuthService == service { activeOAuthService = nil }
            if busyService == service { busyService = nil }
        }
        do {
            let info = try client.trackerStartOauth(service: service, redirectUri: nil)
            guard let url = URL(string: info.authorizeUrl) else {
                throw CoreError.Unsupported(message: PolarL10n.string("apple_settings.invalidAuthorizeUrl", defaultValue: "Invalid authorize URL."))
            }
            let callbackURL = try await OAuthSessionRunner.shared.authenticate(
                url: url,
                callbackScheme: info.callbackScheme
            )
            lastHandledOAuthCallback = callbackURL.absoluteString
            if model.pendingOAuthCallbackURL == callbackURL {
                model.pendingOAuthCallbackURL = nil
            }
            let updated = try await client.trackerFinishOauth(
                service: service,
                callbackOrToken: callbackURL.absoluteString
            )
            model.reloadLocalState()
            PolarHaptics.success()
            statusBanner = PolarL10n.format(
                "apple_settings.linkedServiceAsNotice",
                defaultValue: "Linked %1$@ as %2$@.",
                updated.displayName,
                updated.accountName ?? PolarL10n.string("apple_settings.userFallbackName", defaultValue: "User")
            )
        } catch {
            if !isCancellationError(error) {
                PolarHaptics.error()
                errorMessage = CoreDiagnostics.redact(error.localizedDescription)
            }
        }
    }

    private func finishManual(_ service: TrackerKind, value: String) async {
        guard busyService == nil, let client = model.client else { return }
        if pollingService == service {
            cancelDeviceFlow()
        }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        defer {
            if busyService == service { busyService = nil }
        }
        do {
            let updated = try await client.trackerFinishOauth(service: service, callbackOrToken: value)
            model.reloadLocalState()
            PolarHaptics.success()
            statusBanner = PolarL10n.format(
                "apple_settings.linkedServiceAsNotice",
                defaultValue: "Linked %1$@ as %2$@.",
                updated.displayName,
                updated.accountName ?? PolarL10n.string("apple_settings.userFallbackName", defaultValue: "User")
            )
        } catch {
            PolarHaptics.error()
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func finishManualFromSheet(_ service: TrackerKind, value: String) async {
        guard !value.isEmpty, busyService == nil, let client = model.client else { return }
        busyService = service
        manualPasteError = nil
        errorMessage = nil
        statusBanner = nil
        defer {
            if busyService == service { busyService = nil }
        }
        do {
            let updated = try await client.trackerFinishOauth(service: service, callbackOrToken: value)
            model.reloadLocalState()
            manualPasteTarget = nil
            manualPasteValue = ""
            PolarHaptics.success()
            statusBanner = PolarL10n.format(
                "apple_settings.linkedServiceAsNotice",
                defaultValue: "Linked %1$@ as %2$@.",
                updated.displayName,
                updated.accountName ?? PolarL10n.string("apple_settings.userFallbackName", defaultValue: "User")
            )
        } catch {
            PolarHaptics.error()
            manualPasteError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func handlePendingOAuthCallback(_ url: URL?) {
        guard let url,
              url.scheme?.lowercased() == "polarity",
              url.host?.lowercased() == "oauth" else { return }

        let rawURL = url.absoluteString
        if lastHandledOAuthCallback == rawURL {
            model.pendingOAuthCallbackURL = nil
            return
        }

        // If an interactive ASWebAuthenticationSession owns this callback, deliver it there instead
        // of double-exchanging the single-use PKCE authorization code.
        if OAuthSessionRunner.shared.isAuthenticating {
            _ = OAuthSessionRunner.shared.handleExternalCallback(url)
            return
        }
        if activeOAuthService != nil {
            return
        }

        let pathSegment = url.pathComponents
            .first(where: { $0 != "/" })?
            .lowercased()
        let resolvedService: TrackerKind? = switch pathSegment {
        case "anilist": .anilist
        case "mal", "myanimelist": .mal
        case "trakt": .trakt
        case "simkl": .simkl
        default: manualPasteTarget?.service
        }
        guard let service = resolvedService else { return }
        // Defer consuming the cold-start OAuth callback until bootstrap finishes and `model.client`
        // is ready (and no other tracker mutation is active) so callbacks are never dropped.
        guard model.client != nil, !model.isBootstrapping, busyService == nil else { return }

        model.pendingOAuthCallbackURL = nil
        lastHandledOAuthCallback = rawURL
        if manualPasteTarget?.service == service {
            manualPasteTarget = nil
            manualPasteValue = ""
            manualPasteError = nil
        }
        Task { await finishManual(service, value: rawURL) }
    }

    private func launchDeviceFlow(_ service: TrackerKind) {
        guard busyService == nil, !OAuthSessionRunner.shared.isAuthenticating else { return }
        cancelDeviceFlow()
        deviceFlowGeneration &+= 1
        let generation = deviceFlowGeneration
        pollingService = service
        errorMessage = nil
        statusBanner = nil
        deviceStartTask = Task {
            await startDeviceFlow(service, generation: generation)
        }
    }

    private func startDeviceFlow(_ service: TrackerKind, generation: UInt64) async {
        guard let client = model.client else {
            if generation == deviceFlowGeneration {
                pollingService = nil
            }
            return
        }
        do {
            let dc = try await client.trackerStartDeviceSignIn(service: service)
            guard !Task.isCancelled, generation == deviceFlowGeneration else { return }
            activeDeviceCode = dc
            startDeviceTimer(expiresAtMs: dc.expiresAtMs, generation: generation)
            devicePollTask = Task {
                var intervalMs = max(dc.intervalMs, 2000)
                while !Task.isCancelled, generation == deviceFlowGeneration {
                    let beforeSleepMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if beforeSleepMs >= dc.expiresAtMs {
                        finishDeviceFlow(
                            generation: generation,
                            error: PolarL10n.string("apple_settings.deviceCodeExpiredError", defaultValue: "Device code expired. Try again.")
                        )
                        return
                    }
                    try? await Task.sleep(for: .milliseconds(Int(intervalMs)))
                    guard !Task.isCancelled, generation == deviceFlowGeneration else { break }
                    let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if nowMs >= dc.expiresAtMs {
                        finishDeviceFlow(
                            generation: generation,
                            error: PolarL10n.string("apple_settings.deviceCodeExpiredError", defaultValue: "Device code expired. Try again.")
                        )
                        return
                    }
                    do {
                        let poll = try await client.trackerPollDeviceSignIn(service: service, deviceCode: dc.deviceCode)
                        guard !Task.isCancelled, generation == deviceFlowGeneration else { return }
                        switch poll {
                        case let .waiting(slower):
                            if slower { intervalMs = min(intervalMs + 5000, 60_000) }
                        case let .allowed(accountName):
                            cancelDeviceFlow()
                            model.reloadLocalState()
                            PolarHaptics.success()
                            statusBanner = PolarL10n.format(
                                "apple_settings.linkedServiceAsNotice",
                                defaultValue: "Linked %1$@ as %2$@.",
                                serviceName(service),
                                accountName
                            )
                            return
                        case .denied:
                            finishDeviceFlow(
                                generation: generation,
                                error: PolarL10n.format(
                                    "apple_settings.serviceSignInDeniedError",
                                    defaultValue: "%1$@ sign-in was denied.",
                                    serviceName(service)
                                )
                            )
                            return
                        case .expired:
                            finishDeviceFlow(
                                generation: generation,
                                error: PolarL10n.string("apple_settings.deviceCodeExpiredError", defaultValue: "Device code expired. Try again.")
                            )
                            return
                        case .invalid:
                            finishDeviceFlow(
                                generation: generation,
                                error: PolarL10n.string("apple_settings.deviceCodeRejectedError", defaultValue: "Device code was rejected.")
                            )
                            return
                        }
                    } catch {
                        guard !Task.isCancelled, generation == deviceFlowGeneration else { return }
                        let errNowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                        if errNowMs >= dc.expiresAtMs {
                            finishDeviceFlow(
                                generation: generation,
                                error: PolarL10n.string("apple_settings.deviceCodeExpiredError", defaultValue: "Device code expired. Try again.")
                            )
                            return
                        }
                        // Transient network error prior to expiry: retry next interval.
                    }
                }
            }
        } catch {
            guard !Task.isCancelled, generation == deviceFlowGeneration else { return }
            finishDeviceFlow(generation: generation, error: CoreDiagnostics.redact(error.localizedDescription))
        }
    }

    private func finishDeviceFlow(generation: UInt64, error: String) {
        guard generation == deviceFlowGeneration else { return }
        cancelDeviceFlow()
        errorMessage = error
    }

    private func startDeviceTimer(expiresAtMs: UInt64, generation: UInt64) {
        deviceTimerTask?.cancel()
        func computeLeft() -> Int {
            let nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
            guard expiresAtMs > nowMs else { return 0 }
            return Int((expiresAtMs - nowMs + 999) / 1000)
        }
        deviceSecondsLeft = computeLeft()
        deviceTimerTask = Task {
            while !Task.isCancelled, generation == deviceFlowGeneration {
                try? await Task.sleep(for: .seconds(1))
                guard !Task.isCancelled, generation == deviceFlowGeneration else { break }
                let left = computeLeft()
                deviceSecondsLeft = left
                if left == 0 { break }
            }
        }
    }

    /// Cancels only the Device Code tasks and `pollingService` — never touches `busyService`.
    private func cancelDeviceFlow() {
        deviceFlowGeneration &+= 1
        deviceStartTask?.cancel()
        deviceStartTask = nil
        devicePollTask?.cancel()
        devicePollTask = nil
        deviceTimerTask?.cancel()
        deviceTimerTask = nil
        copyFeedbackTask?.cancel()
        copyFeedbackTask = nil
        activeDeviceCode = nil
        deviceSecondsLeft = 0
        copiedDeviceCode = false
        pollingService = nil
    }

    private func importFrom(_ service: TrackerKind) async {
        guard busyService == nil, pollingService != service, let client = model.client else { return }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        defer {
            if busyService == service { busyService = nil }
        }
        do {
            let res = try await client.trackerImportLibrary(service: service)
            model.reloadLocalState()
            model.scheduleBackgroundSync()
            recordLastSynced(for: service)
            PolarHaptics.success()
            statusBanner = PolarL10n.format(
                "apple_settings.importedTitlesFromTracker",
                defaultValue: res.imported == 1
                    ? "Imported %1$lld title from %2$@ to My List."
                    : "Imported %1$lld titles from %2$@ to My List.",
                Int64(res.imported),
                serviceName(service)
            )
        } catch {
            PolarHaptics.error()
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func unlink(_ service: TrackerKind) async {
        guard busyService == nil, pollingService != service, let client = model.client else { return }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        defer {
            if busyService == service { busyService = nil }
        }
        do {
            try await client.trackerUnlink(service: service)
            clearLastSynced(for: service)
            model.reloadLocalState()
            statusBanner = PolarL10n.format("apple_settings.disconnectedServiceNotice", defaultValue: "Disconnected %1$@.", serviceName(service))
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    // MARK: - Last-Synced Timestamps (relative formatting via PolarL10n, "Just now" < 30s)

    private func lastSyncedStorageKey(for service: TrackerKind) -> String {
        "polarity.trackers.lastSynced.\(activeSpaceKey).\(serviceStorageSlug(service))"
    }

    private func refreshLastSyncedTimestamps() {
        referenceDate = Date()
        var loaded: [TrackerKind: Date] = [:]
        for service in [TrackerKind.trakt, .simkl, .anilist, .mal] {
            let ts = UserDefaults.standard.double(forKey: lastSyncedStorageKey(for: service))
            if ts > 0 {
                loaded[service] = Date(timeIntervalSince1970: ts)
            }
        }
        lastSyncedTimestamps = loaded
    }

    private func recordLastSynced(for service: TrackerKind) {
        let now = Date()
        UserDefaults.standard.set(now.timeIntervalSince1970, forKey: lastSyncedStorageKey(for: service))
        referenceDate = now
        lastSyncedTimestamps[service] = now
    }

    private func clearLastSynced(for service: TrackerKind) {
        UserDefaults.standard.removeObject(forKey: lastSyncedStorageKey(for: service))
        lastSyncedTimestamps.removeValue(forKey: service)
    }

    private func formattedLastSynced(_ date: Date) -> String {
        let elapsed = referenceDate.timeIntervalSince(date)
        if elapsed < 30 {
            return PolarL10n.string("apple_settings.justNow", defaultValue: "Just now")
        }
        return PolarL10n.shared.formatRelativeDate(date, relativeTo: referenceDate)
    }

    // MARK: - Service Metadata

    private func usesDeviceCodePrimary(_ service: TrackerKind) -> Bool {
        service == .trakt || service == .simkl
    }

    private func isCancellationError(_ error: Error) -> Bool {
        if error is CancellationError { return true }
        if let urlError = error as? URLError, urlError.code == .cancelled { return true }
        let ns = error as NSError
        if ns.domain == ASWebAuthenticationSessionError.errorDomain,
           ns.code == ASWebAuthenticationSessionError.canceledLogin.rawValue {
            return true
        }
        return false
    }

    private func iconFor(_ service: TrackerKind) -> String {
        switch service {
        case .trakt: "tv.and.mediabox"
        case .simkl: "list.star"
        case .anilist: "sparkles"
        case .mal: "books.vertical"
        }
    }

    private func serviceName(_ service: TrackerKind) -> String {
        switch service {
        case .trakt: "Trakt"
        case .simkl: "Simkl"
        case .anilist: "AniList"
        case .mal: "MyAnimeList"
        }
    }

    private func serviceStorageSlug(_ service: TrackerKind) -> String {
        switch service {
        case .trakt: "trakt"
        case .simkl: "simkl"
        case .anilist: "anilist"
        case .mal: "mal"
        }
    }

    private func importButtonTitle(for service: TrackerKind) -> String {
        switch service {
        case .trakt: PolarL10n.string("apple_settings.importTraktWatchlist", defaultValue: "Import Watchlist to My List")
        case .simkl: PolarL10n.string("apple_settings.importSimklPlanToWatch", defaultValue: "Import Plan to Watch to My List")
        case .anilist, .mal: PolarL10n.string("apple_settings.importTrackerList", defaultValue: "Import List to My List")
        }
    }

    private func footerFor(_ service: TrackerKind) -> String? {
        switch service {
        case .trakt:
            PolarL10n.string("apple_settings.traktFooter", defaultValue: "Uses Trakt Device Code sign-in. Tokens stay in this device's Keychain and are never synced. Polarity is not endorsed or certified by Trakt.")
        case .simkl:
            PolarL10n.string("apple_settings.simklFooter", defaultValue: "Uses Simkl Device Code sign-in. Tokens stay in this device's Keychain and are never synced. Polarity is not endorsed by Simkl.")
        case .mal:
            PolarL10n.string("apple_settings.malFooter", defaultValue: "Uses the MyAnimeList API. Tokens stay in this device's Keychain and are never synced.")
        case .anilist:
            PolarL10n.string("apple_settings.anilistFooter", defaultValue: "Tokens stay in this device's Keychain and are never synced.")
        }
    }
}
