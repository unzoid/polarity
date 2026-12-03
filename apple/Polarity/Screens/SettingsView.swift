import PolarKit
import SwiftUI

struct SettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var searchText = ""
    @State private var navigateToAddons = false
    @State private var navigateToAccount = false

    private func matches(_ terms: String...) -> Bool {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return true }
        return terms.contains { $0.lowercased().contains(q) }
    }

    var body: some View {
        NavigationStack {
            List {
                if matches("account", "profile", "sync", "passphrase", "sign in", "tv code") {
                    Section("Account") {
                        NavigationLink(destination: AccountSettingsView(model: model)) {
                            HStack(spacing: 12) {
                                if let profile = model.activeProfile {
                                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 42, showBorder: true)
                                } else {
                                    Image(systemName: "person.crop.circle.fill")
                                        .font(.polar(38))
                                        .foregroundStyle(PolarColors.accent)
                                }
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(model.accountStatus.signedIn ? (model.activeProfile?.name ?? "Polarity Account") : "Sign In to Polarity")
                                        .font(.polar(.headline))
                                    Text(accountSubtitle)
                                        .font(.polar(.caption))
                                        .foregroundStyle(model.accountStatus.hasUnopenedSecrets ? .orange : .secondary)
                                }
                            }
                            .padding(.vertical, 2)
                        }
                    }
                }

                if matches("playback", "autoplay", "skip", "intro", "recap", "speed", "seek", "subtitles", "language", "font", "opendyslexic", "sources", "resolution", "cam", "size", "anime", "addons", "add-ons", "manifest") {
                    Section("Player & Content") {
                        if matches("addons", "add-ons", "manifest", "install", "streams") {
                            NavigationLink(destination: AddonsSettingsView(model: model)) {
                                LabeledContent {
                                    Text("\(model.addons.count)")
                                        .foregroundStyle(.secondary)
                                } label: {
                                    Label("Add-ons", systemImage: "puzzlepiece.extension")
                                }
                            }
                        }

                        if matches("playback", "autoplay", "skip", "intro", "recap", "speed", "seek", "resume", "watched") {
                            NavigationLink(destination: PlaybackSettingsView(model: model)) {
                                Label("Playback", systemImage: "play.circle")
                            }
                        }

                        if matches("subtitles", "captions", "audio", "language", "font", "opendyslexic") {
                            NavigationLink(destination: SubtitlesSettingsView(model: model)) {
                                Label("Subtitles & Audio", systemImage: "captions.bubble")
                            }
                        }

                        if matches("sources", "quality", "resolution", "4k", "cam", "size", "filter", "sort") {
                            NavigationLink(destination: SourcesSettingsView(model: model)) {
                                Label("Sources", systemImage: "server.rack")
                            }
                        }

                        if matches("anime", "sub", "dub", "japanese", "anilist", "filler") {
                            NavigationLink(destination: AnimeSettingsView(model: model)) {
                                Label("Anime", systemImage: "sparkles")
                            }
                        }
                    }
                }

                if matches("watch party", "friends", "trackers", "trakt", "simkl", "anilist", "mal", "myanimelist", "services", "tmdb", "mdblist", "omdb", "seekr", "ratings", "api", "notifications", "alerts", "calendar") {
                    Section("Social & Services") {
                        if matches("watch party", "party", "sync", "room", "share") {
                            Button {
                                dismiss()
                                model.showingWatchParty = true
                            } label: {
                                LabeledContent {
                                    Text(model.watchParty.state.map { "Live · \($0.code)" } ?? "Off")
                                        .foregroundStyle(model.watchParty.isInParty ? .green : .secondary)
                                } label: {
                                    Label("Watch Party", systemImage: "person.2.wave.2")
                                }
                            }
                            .foregroundStyle(.primary)
                        }

                        if matches("friends", "friend code", "invite", "social") {
                            NavigationLink(destination: FriendsView(model: model)) {
                                Label("Friends", systemImage: "person.2")
                            }
                        }

                        if matches("trackers", "trakt", "simkl", "anilist", "mal", "myanimelist", "scrobble", "lists") {
                            NavigationLink(destination: TrackersSettingsView(model: model)) {
                                let linked = model.trackers.filter(\.linked).count
                                LabeledContent {
                                    Text(linked > 0 ? "\(linked) linked" : "None")
                                        .foregroundStyle(.secondary)
                                } label: {
                                    Label("Trackers & Lists", systemImage: "arrow.triangle.2.circlepath.circle")
                                }
                            }
                        }

                        if matches("services", "tmdb", "cinemeta", "mdblist", "omdb", "seekr", "ratings", "metadata", "api") {
                            NavigationLink(destination: ServicesSettingsView(model: model)) {
                                LabeledContent {
                                    Text(model.indexSource)
                                        .foregroundStyle(.secondary)
                                } label: {
                                    Label("Services & Keys", systemImage: "key.horizontal")
                                }
                            }
                        }

                        if matches("notifications", "alerts", "episodes", "downloads", "reminders") {
                            NavigationLink(destination: NotificationsSettingsView(model: model)) {
                                LabeledContent {
                                    Text(model.notifications.permission.rawValue)
                                        .foregroundStyle(.secondary)
                                } label: {
                                    Label("Notifications", systemImage: "bell.badge")
                                }
                            }
                        }
                    }
                }

                if matches("appearance", "theme", "accent", "color", "dark", "light", "motion", "browsing", "spoiler", "trailers", "start page", "continue watching", "calendar") {
                    Section("Appearance & Browsing") {
                        if matches("appearance", "theme", "accent", "color", "dark", "light", "cards", "motion", "accessibility") {
                            NavigationLink(destination: AppearanceSettingsView(model: model)) {
                                Label("Appearance", systemImage: "paintbrush")
                            }
                        }

                        if matches("browsing", "spoiler", "thumbnails", "descriptions", "trailers", "start page", "hero", "continue watching") {
                            NavigationLink(destination: BrowsingSettingsView(model: model)) {
                                Label("Browsing", systemImage: "safari")
                            }
                        }
                    }
                }

                if matches("advanced", "cache", "clear", "diagnostics", "logs", "redacted", "about", "credits", "license", "lgpl", "mpv", "ffmpeg", "simkl", "tmdb", "version") {
                    Section("System") {
                        if matches("advanced", "cache", "clear", "diagnostics", "logs", "redacted", "mpv") {
                            NavigationLink(destination: AdvancedSettingsView(model: model)) {
                                Label("Advanced & Diagnostics", systemImage: "wrench.and.screwdriver")
                            }
                        }

                        if matches("about", "credits", "license", "licences", "lgpl", "mpv", "ffmpeg", "opendyslexic", "simkl", "tmdb", "version") {
                            NavigationLink(destination: AboutCreditsView()) {
                                Label("About & Credits", systemImage: "info.circle")
                            }
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .searchable(text: $searchText, prompt: "Search Settings")
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
            .navigationDestination(isPresented: $navigateToAddons) {
                AddonsSettingsView(model: model)
            }
            .navigationDestination(isPresented: $navigateToAccount) {
                AccountSettingsView(model: model)
            }
            .onAppear {
                if model.pendingAddonURL != nil {
                    navigateToAddons = true
                } else if model.pendingTvCode != nil {
                    navigateToAccount = true
                }
            }
        }
    }

    private var accountSubtitle: String {
        if !model.accountStatus.signedIn {
            return "Sync Watchlist, progress, profiles & sealed keys"
        }
        if model.accountStatus.hasUnopenedSecrets {
            return "Passphrase needed to unlock sealed keys"
        }
        return model.accountStatus.email ?? "Signed in"
    }
}

struct AddonsSettingsView: View {
    @Bindable var model: AppModel
    @State private var manifestURL = ""
    @State private var preview: InstalledAddonInfo?
    @State private var busy = false
    @State private var errorMessage: String?

    var body: some View {
        List {
            Section {
                TextField("https://addon.example.com/manifest.json", text: $manifestURL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)

                Button {
                    Task { await runPreview() }
                } label: {
                    HStack {
                        Text("Preview Add-on")
                        Spacer()
                        if busy { ProgressView() }
                    }
                }
                .disabled(busy || manifestURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                if let errorMessage {
                    Text(errorMessage)
                        .font(.polar(.caption))
                        .foregroundStyle(.red)
                }
            } header: {
                Text("Install Add-on")
            } footer: {
                Text("Polarity ships no third-party stream add-ons. Only install add-ons you choose and trust.")
            }

            if let preview {
                Section("Confirm Installation") {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(preview.name)
                            .font(.polar(.headline))
                        Text("v\(preview.version) · \(preview.id)")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                        if let desc = preview.description, !desc.isEmpty {
                            Text(desc)
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                        HStack(spacing: 8) {
                            if preview.servesStreams {
                                Label("Streams", systemImage: "play.circle")
                                    .font(.polar(.caption2))
                            }
                            if preview.servesSubtitles {
                                Label("Subtitles", systemImage: "captions.bubble")
                                    .font(.polar(.caption2))
                            }
                            if preview.catalogCount > 0 {
                                Label("\(preview.catalogCount) Catalogs", systemImage: "square.grid.2x2")
                                    .font(.polar(.caption2))
                            }
                        }
                        .foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 4)

                    Button("Install \(preview.name)") {
                        Task { await confirmInstall(url: preview.manifestUrl) }
                    }
                    .disabled(busy)
                    .fontWeight(.semibold)
                }
            }

            Section("Installed (\(model.addons.count))") {
                if model.addons.isEmpty {
                    Text("No add-ons installed yet.")
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(model.addons, id: \.manifestUrl) { addon in
                        HStack {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(addon.name)
                                    .font(.polar(.subheadline, weight: .semibold))
                                Text("v\(addon.version)\(addon.servesStreams ? " · Streams" : "")\(addon.servesSubtitles ? " · Subtitles" : "")")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                            }
                            Spacer()
                            Toggle("", isOn: Binding(
                                get: { !addon.disabled },
                                set: { enabled in
                                    try? model.client?.addonSetDisabled(
                                        manifestUrl: addon.manifestUrl,
                                        disabled: !enabled
                                    )
                                    model.reloadLocalState()
                                }
                            ))
                            .labelsHidden()
                        }
                        .swipeActions {
                            Button(role: .destructive) {
                                try? model.client?.addonRemove(manifestUrl: addon.manifestUrl)
                                model.reloadLocalState()
                            } label: {
                                Label("Remove", systemImage: "trash")
                            }
                        }
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Add-ons")
        .onAppear {
            if let pending = model.pendingAddonURL {
                manifestURL = pending
                model.pendingAddonURL = nil
                Task { await runPreview() }
            }
        }
    }

    private func runPreview() async {
        guard let client = model.client else { return }
        let trimmed = manifestURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        busy = true
        errorMessage = nil
        preview = nil
        do {
            preview = try await client.addonPreview(url: trimmed)
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func confirmInstall(url: String) async {
        guard let client = model.client else { return }
        busy = true
        errorMessage = nil
        do {
            _ = try await client.addonInstall(url: url)
            preview = nil
            manifestURL = ""
            model.reloadLocalState()
            model.scheduleBackgroundSync()
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }
}
