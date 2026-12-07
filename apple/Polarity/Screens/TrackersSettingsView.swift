import AuthenticationServices
import PolarKit
import SwiftUI
import UIKit

/// Links Trakt, Simkl, AniList, and MyAnimeList via native `ASWebAuthenticationSession` OAuth
/// (plus Device Code polling for Trakt & Simkl), with Library Import, Scrobbling preferences,
/// and Keychain token storage.
struct TrackersSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.openURL) private var openURL
    @State private var busyService: TrackerKind?
    @State private var activeDeviceCode: TrackerDeviceCodeInfo?
    @State private var deviceSecondsLeft = 0
    @State private var copiedDeviceCode = false
    @State private var deviceStartTask: Task<Void, Never>?
    @State private var devicePollTask: Task<Void, Never>?
    @State private var deviceTimerTask: Task<Void, Never>?
    @State private var manualPasteService: TrackerKind?
    @State private var manualPasteValue = ""
    @State private var pendingUnlink: TrackerStatusInfo?
    @State private var statusBanner: String?
    @State private var errorMessage: String?

    @AppStorage("polarity.prefs.autoScrobble") private var autoScrobble = true
    @AppStorage("polarity.prefs.askRating") private var askRating = false

    private var hasAnyLinkedTracker: Bool {
        model.trackers.contains(where: \.linked)
    }

    private var hasRatingTrackerLinked: Bool {
        model.trackers.contains { $0.linked && ($0.service == .trakt || $0.service == .simkl) }
    }

    var body: some View {
        List {
            if let errorMessage {
                Section {
                    Label(errorMessage, systemImage: "exclamationmark.triangle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.red)
                }
            }
            if let statusBanner {
                Section {
                    Label(statusBanner, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            }

            if let dc = activeDeviceCode {
                Section("Finish \(serviceName(dc.service)) Sign-In") {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("Enter this code at \(dc.verificationUrl):")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                        HStack {
                            Text(dc.userCode)
                                .font(.system(.title2, design: .monospaced).weight(.bold))
                                .textSelection(.enabled)
                            Spacer()
                            Button {
                                UIPasteboard.general.string = dc.userCode
                                copiedDeviceCode = true
                                Task {
                                    try? await Task.sleep(for: .seconds(1.8))
                                    copiedDeviceCode = false
                                }
                            } label: {
                                Label(copiedDeviceCode ? "Copied" : "Copy", systemImage: copiedDeviceCode ? "checkmark" : "doc.on.doc")
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small)
                            Text(deviceWaitText)
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                                .monospacedDigit()
                        }
                        HStack(spacing: 10) {
                            if let url = URL(string: dc.completeUrl ?? dc.verificationUrl) {
                                Button("Open Browser") {
                                    openURL(url)
                                }
                                .buttonStyle(PolarPrimaryPillButtonStyle())
                            }
                            Button("Cancel", role: .cancel) {
                                cancelDeviceFlow()
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }
                    }
                    .padding(.vertical, 4)
                }
            }

            if hasAnyLinkedTracker {
                Section {
                    Toggle("Scrobble Playback Automatically", isOn: $autoScrobble)
                        .tint(model.settings.resolvedAccentColor)
                    if hasRatingTrackerLinked {
                        Toggle("Ask for a Rating After Finishing", isOn: $askRating)
                            .tint(model.settings.resolvedAccentColor)
                    }
                } header: {
                    Text("Scrobbling & Ratings")
                } footer: {
                    Text("Updates your linked trackers when you start, pause, or finish watching a title.")
                }
            }

            ForEach(model.trackers, id: \.service) { tracker in
                Section {
                    HStack(spacing: 12) {
                        Image(systemName: iconFor(tracker.service))
                            .font(.polar(.title3))
                            .foregroundStyle(accent)
                            .frame(width: 28)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(tracker.displayName)
                                .font(.polar(.headline))
                            if tracker.linked {
                                Text(tracker.refused ? "Sign-in expired — reconnect" : "Linked as \(tracker.accountName ?? "User")")
                                    .font(.polar(.caption))
                                    .foregroundStyle(tracker.refused ? .orange : .green)
                            } else if !tracker.configured {
                                Text("Client ID not configured in this build")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                            } else {
                                Text("Not linked")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                            }
                        }
                        Spacer()
                        if busyService == tracker.service {
                            ProgressView()
                        }
                    }

                    if tracker.linked {
                        if tracker.refused {
                            Button {
                                Task { await startOAuth(tracker.service) }
                            } label: {
                                Label("Reconnect \(tracker.displayName)", systemImage: "arrow.clockwise.circle.fill")
                                    .fontWeight(.semibold)
                            }
                            .disabled(busyService != nil || !tracker.configured)

                            if tracker.service == .trakt || tracker.service == .simkl {
                                Button {
                                    launchDeviceFlow(tracker.service)
                                } label: {
                                    Label("Reconnect with Device Code", systemImage: "qrcode")
                                }
                                .disabled(busyService != nil || !tracker.configured)
                            }
                        }

                        Button {
                            Task { await importFrom(tracker.service) }
                        } label: {
                            Label("Import Watchlist to Library", systemImage: "square.and.arrow.down")
                        }
                        .disabled(busyService != nil || tracker.refused)

                        Button("Unlink \(tracker.displayName)", role: .destructive) {
                            pendingUnlink = tracker
                        }
                        .disabled(busyService != nil)
                    } else {
                        Button {
                            Task { await startOAuth(tracker.service) }
                        } label: {
                            Label("Sign In with \(tracker.displayName)", systemImage: "safari")
                                .fontWeight(.semibold)
                        }
                        .disabled(busyService != nil || !tracker.configured)

                        if tracker.service == .trakt || tracker.service == .simkl {
                            Button {
                                launchDeviceFlow(tracker.service)
                            } label: {
                                Label("Sign In with Device Code", systemImage: "qrcode")
                            }
                            .disabled(busyService != nil || !tracker.configured)
                        }

                        if (tracker.service == .anilist || tracker.service == .mal) && tracker.configured {
                            Button("Paste \(tracker.displayName) Token or Callback…") {
                                manualPasteService = tracker.service
                                manualPasteValue = ""
                            }
                            .font(.polar(.caption))
                            .disabled(busyService != nil)
                        }
                    }
                } footer: {
                    if let footer = footerFor(tracker.service) {
                        Text(footer)
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Trackers & Lists")
        .onAppear { model.reloadLocalState() }
        .onDisappear { cancelDeviceFlow() }
        .confirmationDialog(
            "Unlink \(pendingUnlink?.displayName ?? "Tracker")?",
            isPresented: Binding(
                get: { pendingUnlink != nil },
                set: { if !$0 { pendingUnlink = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Unlink", role: .destructive) {
                if let target = pendingUnlink {
                    pendingUnlink = nil
                    Task { await unlink(target.service) }
                }
            }
            Button("Cancel", role: .cancel) { pendingUnlink = nil }
        } message: {
            Text("Removes the saved token from this device's Keychain. Your local Polarity library and watch history stay untouched.")
        }
        .alert("Paste Token or Redirect URL", isPresented: Binding(
            get: { manualPasteService != nil },
            set: { if !$0 { manualPasteService = nil } }
        )) {
            TextField("Token or callback URL", text: $manualPasteValue)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
            Button("Connect") {
                if let svc = manualPasteService {
                    let value = manualPasteValue.trimmingCharacters(in: .whitespacesAndNewlines)
                    manualPasteService = nil
                    if !value.isEmpty {
                        Task { await finishManual(svc, value: value) }
                    }
                }
            }
            Button("Cancel", role: .cancel) { manualPasteService = nil }
        }
    }

    private var deviceWaitText: String {
        guard deviceSecondsLeft > 0 else { return "Waiting for authorization…" }
        let m = deviceSecondsLeft / 60
        let s = deviceSecondsLeft % 60
        return String(format: "Waiting for authorization · expires in %d:%02d", m, s)
    }

    private func startOAuth(_ service: TrackerKind) async {
        guard let client = model.client else { return }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        do {
            let info = try client.trackerStartOauth(service: service, redirectUri: nil)
            guard let url = URL(string: info.authorizeUrl) else {
                throw CoreError.Unsupported(message: "Invalid authorize URL.")
            }
            let callbackURL = try await OAuthSessionRunner.shared.authenticate(
                url: url,
                callbackScheme: info.callbackScheme
            )
            let updated = try await client.trackerFinishOauth(
                service: service,
                callbackOrToken: callbackURL.absoluteString
            )
            model.reloadLocalState()
            statusBanner = "Linked \(updated.displayName) as \(updated.accountName ?? "User")."
        } catch {
            let ns = error as NSError
            let isCanceled = ns.domain == ASWebAuthenticationSessionError.errorDomain
                && ns.code == ASWebAuthenticationSessionError.canceledLogin.rawValue
            if !isCanceled {
                errorMessage = error.localizedDescription
            }
        }
        busyService = nil
    }

    private func finishManual(_ service: TrackerKind, value: String) async {
        guard let client = model.client else { return }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        do {
            let updated = try await client.trackerFinishOauth(service: service, callbackOrToken: value)
            model.reloadLocalState()
            statusBanner = "Linked \(updated.displayName) as \(updated.accountName ?? "User")."
        } catch {
            errorMessage = error.localizedDescription
        }
        busyService = nil
    }

    private func launchDeviceFlow(_ service: TrackerKind) {
        cancelDeviceFlow()
        deviceStartTask = Task {
            await startDeviceFlow(service)
        }
    }

    private func startDeviceFlow(_ service: TrackerKind) async {
        guard let client = model.client else { return }
        devicePollTask?.cancel()
        devicePollTask = nil
        deviceTimerTask?.cancel()
        deviceTimerTask = nil
        activeDeviceCode = nil
        deviceSecondsLeft = 0
        busyService = service
        errorMessage = nil
        statusBanner = nil
        do {
            let dc = try await client.trackerStartDeviceSignIn(service: service)
            guard !Task.isCancelled else {
                busyService = nil
                return
            }
            activeDeviceCode = dc
            startDeviceTimer(expiresAtMs: dc.expiresAtMs)
            busyService = nil
            devicePollTask = Task {
                var intervalMs = max(dc.intervalMs, 2000)
                while !Task.isCancelled {
                    let beforeSleepMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if beforeSleepMs >= dc.expiresAtMs {
                        cancelDeviceFlow()
                        errorMessage = "Device code expired. Try again."
                        return
                    }
                    try? await Task.sleep(for: .milliseconds(Int(intervalMs)))
                    guard !Task.isCancelled else { break }
                    let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if nowMs >= dc.expiresAtMs {
                        cancelDeviceFlow()
                        errorMessage = "Device code expired. Try again."
                        return
                    }
                    do {
                        let poll = try await client.trackerPollDeviceSignIn(service: service, deviceCode: dc.deviceCode)
                        guard !Task.isCancelled else { return }
                        switch poll {
                        case let .waiting(slower):
                            if slower { intervalMs = min(intervalMs + 5000, 60_000) }
                        case let .allowed(accountName):
                            cancelDeviceFlow()
                            model.reloadLocalState()
                            statusBanner = "Linked \(serviceName(service)) as \(accountName)."
                            return
                        case .denied:
                            cancelDeviceFlow()
                            errorMessage = "\(serviceName(service)) sign-in was denied."
                            return
                        case .expired:
                            cancelDeviceFlow()
                            errorMessage = "Device code expired. Try again."
                            return
                        case .invalid:
                            cancelDeviceFlow()
                            errorMessage = "Device code was rejected."
                            return
                        }
                    } catch {
                        guard !Task.isCancelled else { return }
                        let errNowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                        if errNowMs >= dc.expiresAtMs {
                            cancelDeviceFlow()
                            errorMessage = "Device code expired. Try again."
                            return
                        }
                        // Transient network error prior to expiry: retry next interval.
                    }
                }
            }
        } catch {
            busyService = nil
            if !Task.isCancelled {
                errorMessage = error.localizedDescription
            }
        }
    }

    private func startDeviceTimer(expiresAtMs: UInt64) {
        deviceTimerTask?.cancel()
        func computeLeft() -> Int {
            let nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
            guard expiresAtMs > nowMs else { return 0 }
            return Int((expiresAtMs - nowMs + 999) / 1000)
        }
        deviceSecondsLeft = computeLeft()
        deviceTimerTask = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                if Task.isCancelled { break }
                let left = computeLeft()
                deviceSecondsLeft = left
                if left == 0 { break }
            }
        }
    }

    private func cancelDeviceFlow() {
        deviceStartTask?.cancel()
        deviceStartTask = nil
        devicePollTask?.cancel()
        devicePollTask = nil
        deviceTimerTask?.cancel()
        deviceTimerTask = nil
        activeDeviceCode = nil
        deviceSecondsLeft = 0
        busyService = nil
    }

    private func importFrom(_ service: TrackerKind) async {
        guard let client = model.client else { return }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        do {
            let res = try await client.trackerImportLibrary(service: service)
            model.reloadLocalState()
            model.scheduleBackgroundSync()
            statusBanner = "Imported \(res.imported) title\(res.imported == 1 ? "" : "s") from \(serviceName(service))."
        } catch {
            errorMessage = error.localizedDescription
        }
        busyService = nil
    }

    private func unlink(_ service: TrackerKind) async {
        guard let client = model.client else { return }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        do {
            try await client.trackerUnlink(service: service)
            model.reloadLocalState()
            statusBanner = "Unlinked \(serviceName(service))."
        } catch {
            errorMessage = error.localizedDescription
        }
        busyService = nil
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

    private func footerFor(_ service: TrackerKind) -> String? {
        switch service {
        case .trakt:
            "Tokens stay in this device's Keychain and are never synced. Polarity is not endorsed or certified by Trakt."
        case .simkl:
            "Tokens stay in this device's Keychain and are never synced. Polarity is not endorsed by Simkl."
        case .mal:
            "Uses the MyAnimeList API. Tokens stay in this device's Keychain."
        case .anilist:
            "Tokens stay in this device's Keychain and are never synced."
        }
    }
}
