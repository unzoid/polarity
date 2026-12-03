import PolarKit
import SwiftUI
import UIKit

/// Links Trakt, Simkl, AniList, and MyAnimeList via native `ASWebAuthenticationSession` OAuth
/// (plus Device Code polling for Trakt & Simkl), with Library Import and Keychain token storage.
struct TrackersSettingsView: View {
    @Bindable var model: AppModel
    @State private var busyService: TrackerKind?
    @State private var activeDeviceCode: TrackerDeviceCodeInfo?
    @State private var devicePollTask: Task<Void, Never>?
    @State private var manualPasteService: TrackerKind?
    @State private var manualPasteValue = ""
    @State private var statusBanner: String?
    @State private var errorMessage: String?

    var body: some View {
        List {
            if let errorMessage {
                Section {
                    Text(errorMessage)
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
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Enter this code at \(dc.verificationUrl):")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                        HStack {
                            Text(dc.userCode)
                                .font(.polar(.title2).monospaced().weight(.bold))
                            Spacer()
                            Button("Copy") {
                                UIPasteboard.general.string = dc.userCode
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }
                        HStack(spacing: 10) {
                            if let url = URL(string: dc.completeUrl ?? dc.verificationUrl) {
                                Link("Open Browser", destination: url)
                                    .buttonStyle(.borderedProminent)
                                    .controlSize(.small)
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

            ForEach(model.trackers, id: \.service) { tracker in
                Section {
                    HStack(spacing: 12) {
                        Image(systemName: iconFor(tracker.service))
                            .font(.polar(.title3))
                            .foregroundStyle(PolarColors.accent)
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
                        Button {
                            Task { await importFrom(tracker.service) }
                        } label: {
                            Label("Import Watchlist to Library", systemImage: "square.and.arrow.down")
                        }
                        .disabled(busyService != nil)

                        Button("Unlink \(tracker.displayName)", role: .destructive) {
                            Task { await unlink(tracker.service) }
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
                                Task { await startDeviceFlow(tracker.service) }
                            } label: {
                                Label("Sign In with Device Code", systemImage: "qrcode")
                            }
                            .disabled(busyService != nil || !tracker.configured)
                        }

                        if tracker.service == .anilist {
                            Button("Paste AniList Token…") {
                                manualPasteService = .anilist
                                manualPasteValue = ""
                            }
                            .font(.polar(.caption))
                        }
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Trackers & Lists")
        .onDisappear { cancelDeviceFlow() }
        .alert("Paste Token or Redirect URL", isPresented: Binding(
            get: { manualPasteService != nil },
            set: { if !$0 { manualPasteService = nil } }
        )) {
            TextField("Token or callback URL", text: $manualPasteValue)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
            Button("Connect") {
                if let svc = manualPasteService {
                    let value = manualPasteValue
                    manualPasteService = nil
                    Task { await finishManual(svc, value: value) }
                }
            }
            Button("Cancel", role: .cancel) { manualPasteService = nil }
        }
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
            if (error as NSError).code != 1 { // Ignore ASWebAuthenticationSession canceledLogin
                errorMessage = error.localizedDescription
            }
        }
        busyService = nil
    }

    private func finishManual(_ service: TrackerKind, value: String) async {
        guard let client = model.client else { return }
        busyService = service
        errorMessage = nil
        do {
            let updated = try await client.trackerFinishOauth(service: service, callbackOrToken: value)
            model.reloadLocalState()
            statusBanner = "Linked \(updated.displayName) as \(updated.accountName ?? "User")."
        } catch {
            errorMessage = error.localizedDescription
        }
        busyService = nil
    }

    private func startDeviceFlow(_ service: TrackerKind) async {
        guard let client = model.client else { return }
        cancelDeviceFlow()
        busyService = service
        errorMessage = nil
        statusBanner = nil
        do {
            let dc = try await client.trackerStartDeviceSignIn(service: service)
            activeDeviceCode = dc
            busyService = nil
            devicePollTask = Task {
                var intervalMs = max(dc.intervalMs, 2000)
                while !Task.isCancelled {
                    try? await Task.sleep(for: .milliseconds(Int(intervalMs)))
                    guard !Task.isCancelled else { break }
                    do {
                        let poll = try await client.trackerPollDeviceSignIn(service: service, deviceCode: dc.deviceCode)
                        switch poll {
                        case let .waiting(slower):
                            if slower { intervalMs = min(intervalMs + 5000, 60_000) }
                        case let .allowed(accountName):
                            activeDeviceCode = nil
                            model.reloadLocalState()
                            statusBanner = "Linked \(serviceName(service)) as \(accountName)."
                            return
                        case .denied:
                            activeDeviceCode = nil
                            errorMessage = "\(serviceName(service)) sign-in was denied."
                            return
                        case .expired:
                            activeDeviceCode = nil
                            errorMessage = "Device code expired. Try again."
                            return
                        case .invalid:
                            activeDeviceCode = nil
                            errorMessage = "Device code was rejected."
                            return
                        }
                    } catch {
                        // Transient network error: retry next interval.
                    }
                }
            }
        } catch {
            errorMessage = error.localizedDescription
            busyService = nil
        }
    }

    private func cancelDeviceFlow() {
        devicePollTask?.cancel()
        devicePollTask = nil
        activeDeviceCode = nil
    }

    private func importFrom(_ service: TrackerKind) async {
        guard let client = model.client else { return }
        busyService = service
        errorMessage = nil
        statusBanner = nil
        do {
            let res = try await client.trackerImportLibrary(service: service)
            model.reloadLocalState()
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
}
