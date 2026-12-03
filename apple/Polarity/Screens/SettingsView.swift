import PolarKit
import SwiftUI
import UIKit

struct SettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarAccent) private var accent
    @State private var searchText = ""
    @State private var navigateToAddons = false
    @State private var navigateToAccount = false

    private var trimmedQuery: String {
        searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    private func matches(_ terms: String...) -> Bool {
        let q = trimmedQuery
        if q.isEmpty { return true }
        return terms.contains { $0.lowercased().contains(q) }
    }

    private var showAccount: Bool {
        matches("account", "profile", "profiles", "sync", "passphrase", "encryption", "sign in", "sign out", "tv code", "export", "backup", "library")
    }

    private var showAddons: Bool {
        matches("addons", "add-ons", "manifest", "install", "streams", "configure", "stremio")
    }

    private var showPlayback: Bool {
        matches("playback", "autoplay", "skip", "intro", "recap", "speed", "seek", "resume", "watched", "countdown", "preview", "timeline", "controls")
    }

    private var showSubtitles: Bool {
        matches("subtitles", "captions", "audio", "sound", "language", "font", "opendyslexic", "delay", "offset", "outline", "background", "dialogue", "volume", "drc", "night mode")
    }

    private var showSources: Bool {
        matches("sources", "quality", "resolution", "4k", "1440p", "1080p", "cam", "size", "filter", "sort", "exclude", "keywords", "hdr", "dolby", "remux", "atmos")
    }

    private var showAnime: Bool {
        matches("anime", "sub", "dub", "japanese", "romaji", "anilist", "filler", "recap", "tmdb", "countdown", "score", "spoiler")
    }

    private var showWatchParty: Bool {
        matches("watch party", "party", "sync", "room", "share")
    }

    private var showFriends: Bool {
        matches("friends", "friend code", "invite", "social")
    }

    private var showTrackers: Bool {
        matches("trackers", "trakt", "simkl", "anilist", "mal", "myanimelist", "scrobble", "lists", "import", "rating")
    }

    private var showServices: Bool {
        matches("services", "tmdb", "cinemeta", "mdblist", "omdb", "seekr", "ratings", "metadata", "api", "keys", "keychain", "modules", "trailers", "previews")
    }

    private var showNotifications: Bool {
        matches("notifications", "alerts", "episodes", "seasons", "downloads", "reminders", "pacing", "permission")
    }

    private var showAppearance: Bool {
        matches("appearance", "theme", "accent", "color", "colour", "dark", "light", "system", "cards", "font", "polarity sans", "motion", "accessibility", "rating badge")
    }

    private var showBrowsing: Bool {
        matches("browsing", "spoiler", "thumbnails", "descriptions", "trailers", "start page", "hero", "continue watching", "calendar", "recent searches", "history")
    }

    private var showController: Bool {
        matches("controller", "gamepad", "xbox", "playstation", "dualsense", "nintendo", "switch", "mfi", "buttons", "stick", "dpad")
    }

    private var showAdvanced: Bool {
        matches("advanced", "cache", "clear", "diagnostics", "logs", "redacted", "mpv", "hwdec", "hardware", "deband", "buffer", "reset", "defaults")
    }

    private var showAbout: Bool {
        matches("about", "credits", "license", "licences", "lgpl", "gpl", "ofl", "mpv", "ffmpeg", "opendyslexic", "polarity sans", "simkl", "tmdb", "trakt", "privacy", "terms", "version")
    }

    private var showPlayerContentSection: Bool {
        showAddons || showPlayback || showSubtitles || showSources || showAnime
    }

    private var showSocialServicesSection: Bool {
        showWatchParty || showFriends || showTrackers || showServices || showNotifications
    }

    private var showInterfaceSection: Bool {
        showAppearance || showBrowsing || showController
    }

    private var showSystemSection: Bool {
        showAdvanced || showAbout
    }

    private var hasAnyMatches: Bool {
        showAccount || showPlayerContentSection || showSocialServicesSection || showInterfaceSection || showSystemSection
    }

    var body: some View {
        NavigationStack {
            List {
                if !hasAnyMatches {
                    ContentUnavailableView.search(text: searchText)
                        .listRowBackground(Color.clear)
                }

                if showAccount {
                    Section("Account") {
                        NavigationLink(destination: AccountSettingsView(model: model)) {
                            HStack(spacing: 12) {
                                if let profile = model.activeProfile {
                                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 42, showBorder: true)
                                } else {
                                    Image(systemName: "person.crop.circle.fill")
                                        .font(.polar(38))
                                        .foregroundStyle(accent)
                                }
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(model.accountStatus.signedIn ? (model.activeProfile?.name ?? "Polarity Account") : "Sign In to Polarity")
                                        .font(.polar(.headline))
                                    Text(accountSubtitle)
                                        .font(.polar(.caption))
                                        .foregroundStyle(model.accountStatus.hasUnopenedSecrets ? .orange : .secondary)
                                }
                                Spacer(minLength: 4)
                                if model.accountStatus.hasUnopenedSecrets {
                                    Image(systemName: "lock.trianglebadge.exclamationmark.fill")
                                        .foregroundStyle(.orange)
                                        .accessibilityLabel("Passphrase needed")
                                }
                            }
                            .padding(.vertical, 2)
                        }
                        .accessibilityIdentifier("settings.account")
                    }
                }

                if showPlayerContentSection {
                    Section("Player & Content") {
                        if showAddons {
                            NavigationLink(destination: AddonsSettingsView(model: model)) {
                                LabeledContent {
                                    Text(addonsSummary)
                                        .foregroundStyle(.secondary)
                                } label: {
                                    SettingsRowLabel(title: "Add-ons", systemImage: "puzzlepiece.extension")
                                }
                            }
                            .accessibilityIdentifier("settings.addons")
                        }

                        if showPlayback {
                            NavigationLink(destination: PlaybackSettingsView(model: model)) {
                                LabeledContent {
                                    Text(model.settings.autoplayNext ? "Autoplay" : "Manual")
                                        .foregroundStyle(.secondary)
                                } label: {
                                    SettingsRowLabel(title: "Playback", systemImage: "play.circle")
                                }
                            }
                            .accessibilityIdentifier("settings.playback")
                        }

                        if showSubtitles {
                            NavigationLink(destination: SubtitlesSettingsView(model: model)) {
                                LabeledContent {
                                    Text(subtitlesSummary)
                                        .foregroundStyle(.secondary)
                                } label: {
                                    SettingsRowLabel(title: "Subtitles & Audio", systemImage: "captions.bubble")
                                }
                            }
                            .accessibilityIdentifier("settings.subtitles")
                        }

                        if showSources {
                            NavigationLink(destination: SourcesSettingsView(model: model)) {
                                LabeledContent {
                                    Text(sourcesSummary)
                                        .foregroundStyle(.secondary)
                                } label: {
                                    SettingsRowLabel(title: "Sources", systemImage: "server.rack")
                                }
                            }
                            .accessibilityIdentifier("settings.sources")
                        }

                        if showAnime {
                            NavigationLink(destination: AnimeSettingsView(model: model)) {
                                SettingsRowLabel(title: "Anime", systemImage: "sparkles")
                            }
                            .accessibilityIdentifier("settings.anime")
                        }
                    }
                }

                if showSocialServicesSection {
                    Section("Social & Services") {
                        if showWatchParty {
                            Button {
                                model.showingSettings = false
                                Task { @MainActor in
                                    try? await Task.sleep(for: .milliseconds(250))
                                    model.showingWatchParty = true
                                }
                            } label: {
                                LabeledContent {
                                    Text(model.watchParty.state.map { "Live · \($0.code)" } ?? "Off")
                                        .foregroundStyle(model.watchParty.isInParty ? .green : .secondary)
                                } label: {
                                    SettingsRowLabel(title: "Watch Party", systemImage: "person.2.wave.2")
                                }
                            }
                            .foregroundStyle(.primary)
                            .accessibilityIdentifier("settings.watchParty")
                        }

                        if showFriends {
                            NavigationLink(destination: FriendsView(model: model)) {
                                SettingsRowLabel(title: "Friends", systemImage: "person.2")
                            }
                            .accessibilityIdentifier("settings.friends")
                        }

                        if showTrackers {
                            NavigationLink(destination: TrackersSettingsView(model: model)) {
                                let linked = model.trackers.filter(\.linked)
                                let hasRefused = linked.contains(where: \.refused)
                                LabeledContent {
                                    Text(hasRefused ? "Reconnect" : (linked.isEmpty ? "None" : "\(linked.count) linked"))
                                        .foregroundStyle(hasRefused ? .orange : .secondary)
                                } label: {
                                    SettingsRowLabel(title: "Trackers & Lists", systemImage: "arrow.triangle.2.circlepath.circle")
                                }
                            }
                            .accessibilityIdentifier("settings.trackers")
                        }

                        if showServices {
                            NavigationLink(destination: ServicesSettingsView(model: model)) {
                                LabeledContent {
                                    Text(shortIndexSource)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                } label: {
                                    SettingsRowLabel(title: "Services & Keys", systemImage: "key.horizontal")
                                }
                            }
                            .accessibilityIdentifier("settings.services")
                        }

                        if showNotifications {
                            NavigationLink(destination: NotificationsSettingsView(model: model)) {
                                LabeledContent {
                                    Text(model.notifications.permission.rawValue)
                                        .foregroundStyle(model.notifications.permission == .denied ? .orange : .secondary)
                                } label: {
                                    SettingsRowLabel(title: "Notifications", systemImage: "bell.badge")
                                }
                            }
                            .accessibilityIdentifier("settings.notifications")
                        }
                    }
                }

                if showInterfaceSection {
                    Section("Interface & Controls") {
                        if showAppearance {
                            NavigationLink(destination: AppearanceSettingsView(model: model)) {
                                LabeledContent {
                                    HStack(spacing: 6) {
                                        Circle()
                                            .fill(accent)
                                            .frame(width: 10, height: 10)
                                        Text(schemeSummary)
                                            .foregroundStyle(.secondary)
                                    }
                                } label: {
                                    SettingsRowLabel(title: "Appearance", systemImage: "paintbrush")
                                }
                            }
                            .accessibilityIdentifier("settings.appearance")
                        }

                        if showBrowsing {
                            NavigationLink(destination: BrowsingSettingsView(model: model)) {
                                LabeledContent {
                                    Text(startPageSummary)
                                        .foregroundStyle(.secondary)
                                } label: {
                                    SettingsRowLabel(title: "Browsing", systemImage: "safari")
                                }
                            }
                            .accessibilityIdentifier("settings.browsing")
                        }

                        if showController {
                            NavigationLink(destination: ControllerSettingsView(model: model)) {
                                SettingsRowLabel(title: "Controller & Gamepad", systemImage: "gamecontroller")
                            }
                            .accessibilityIdentifier("settings.controller")
                        }
                    }
                }

                if showSystemSection {
                    Section("System") {
                        if showAdvanced {
                            NavigationLink(destination: AdvancedSettingsView(model: model)) {
                                SettingsRowLabel(title: "Advanced & Diagnostics", systemImage: "wrench.and.screwdriver")
                            }
                            .accessibilityIdentifier("settings.advanced")
                        }

                        if showAbout {
                            NavigationLink(destination: AboutCreditsView(colorScheme: model.settings.resolvedColorScheme)) {
                                LabeledContent {
                                    Text("v\(appVersion)")
                                        .foregroundStyle(.secondary)
                                } label: {
                                    SettingsRowLabel(title: "About & Credits", systemImage: "info.circle")
                                }
                            }
                            .accessibilityIdentifier("settings.about")
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .contentMargins(.bottom, 76, for: .scrollContent)
            .searchable(
                text: $searchText,
                placement: .navigationBarDrawer(displayMode: .always),
                prompt: "Search Settings"
            )
            .navigationTitle("Settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                        .fontWeight(.semibold)
                        .foregroundStyle(PolarColors.ink)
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
        .preferredColorScheme(model.settings.resolvedColorScheme)
        .tint(PolarColors.ink)
    }

    private var appVersion: String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.23.0"
    }

    private var shortIndexSource: String {
        let src = model.indexSource
        if src.localizedCaseInsensitiveContains("tmdb") { return "TMDB" }
        if src.localizedCaseInsensitiveContains("cinemeta") { return "Cinemeta" }
        return src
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

    private var addonsSummary: String {
        let total = model.addons.count
        guard total > 0 else { return "None" }
        let enabled = model.addons.filter { !$0.disabled }.count
        return enabled == total ? "\(total)" : "\(enabled) of \(total)"
    }

    private var subtitlesSummary: String {
        let lang = model.settings.subtitleLanguage
        return lang.isEmpty ? "Off" : SettingsLanguages.name(lang)
    }

    private var sourcesSummary: String {
        let maxRes = model.settings.maxResolution
        if maxRes == 0 {
            return model.settings.autoPickSource ? "Auto" : "Manual"
        }
        return maxRes >= 2160 ? "4K max" : "\(maxRes)p max"
    }

    private var schemeSummary: String {
        switch model.settings.colorScheme {
        case "light": "Light"
        case "system": "System"
        default: "Dark"
        }
    }

    private var startPageSummary: String {
        switch model.settings.startPage {
        case "movies": "Movies"
        case "series": "Shows"
        case "anime": "Anime"
        case "library": "Library"
        case "discover": "Discover"
        default: "Home"
        }
    }
}

/// Clean accent-tinted SF Symbol row label (matches Polarity's restrained accent-based icon style).
struct SettingsRowLabel: View {
    let title: String
    let systemImage: String
    @Environment(\.polarAccent) private var accent

    var body: some View {
        Label {
            Text(title)
                .foregroundStyle(.primary)
        } icon: {
            Image(systemName: systemImage)
                .foregroundStyle(accent)
        }
    }
}

// MARK: - Add-ons Settings

struct AddonsSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.openURL) private var openURL

    @State private var manifestURL = ""
    @State private var preview: InstalledAddonInfo?
    @State private var busy = false
    @State private var refreshingURL: String?
    @State private var copiedURL: String?
    @State private var expandedURLs: Set<String> = []
    @State private var pendingRemove: InstalledAddonInfo?
    @State private var statusMessage: String?
    @State private var errorMessage: String?

    var body: some View {
        List {
            if model.accountStatus.signedIn && model.accountStatus.hasUnopenedSecrets {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Label("Synced Add-ons Are Locked", systemImage: "lock.trianglebadge.exclamationmark.fill")
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(.orange)
                        Text("Your account's add-ons are sealed with a passphrase this device doesn't have yet. Unlock them in Account Settings before installing or syncing add-ons.")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                        NavigationLink("Unlock in Account Settings") {
                            AccountSettingsView(model: model)
                        }
                        .font(.polar(.subheadline, weight: .semibold))
                    }
                    .padding(.vertical, 4)
                }
            }

            if let statusMessage {
                Section {
                    Label(statusMessage, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            }

            if let errorMessage {
                Section {
                    Label(errorMessage, systemImage: "exclamationmark.triangle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.red)
                }
            }

            Section {
                HStack(spacing: 8) {
                    TextField("https://addon.example.com/manifest.json", text: $manifestURL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                        .submitLabel(.go)
                        .disabled(busy)
                        .onSubmit {
                            Task { await runPreview() }
                        }

                    if !manifestURL.isEmpty {
                        Button {
                            manifestURL = ""
                            preview = nil
                            errorMessage = nil
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Clear URL")
                    } else {
                        Button("Paste") {
                            if let pasted = UIPasteboard.general.string {
                                manifestURL = pasted.trimmingCharacters(in: .whitespacesAndNewlines)
                                errorMessage = nil
                            }
                        }
                        .font(.polar(.caption, weight: .semibold))
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                }

                Button {
                    Task { await runPreview() }
                } label: {
                    HStack {
                        Label("Preview Add-on", systemImage: "magnifyingglass")
                        Spacer()
                        if busy && preview == nil { ProgressView() }
                    }
                }
                .disabled(busy || manifestURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            } header: {
                Text("Install from URL")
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
                        addonCapabilityChips(preview)
                    }
                    .padding(.vertical, 4)

                    Button {
                        Task { await confirmInstall(url: preview.manifestUrl) }
                    } label: {
                        HStack {
                            Label("Install \(preview.name)", systemImage: "plus.circle.fill")
                                .fontWeight(.semibold)
                            Spacer()
                            if busy { ProgressView() }
                        }
                    }
                    .disabled(busy)

                    Button("Cancel", role: .cancel) {
                        self.preview = nil
                    }
                    .disabled(busy)
                }
            }

            Section {
                if model.addons.isEmpty {
                    PolarEmptyState(
                        icon: "puzzlepiece.extension",
                        title: "No Add-ons Installed",
                        message: "Paste an add-on manifest URL above to install one.",
                        compact: true
                    )
                    .frame(maxWidth: .infinity)
                    .listRowBackground(Color.clear)
                } else {
                    ForEach(model.addons, id: \.manifestUrl) { addon in
                        installedAddonRow(addon)
                            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                                Button(role: .destructive) {
                                    pendingRemove = addon
                                } label: {
                                    Label("Remove", systemImage: "trash")
                                }
                            }
                    }
                    .onMove { source, destination in
                        guard let from = source.first else { return }
                        let to = destination > from ? destination - 1 : destination
                        guard from != to else { return }
                        model.moveAddon(from: from, to: to)
                    }
                }
            } header: {
                Text("Installed (\(model.addons.count))")
            } footer: {
                if !model.addons.isEmpty {
                    Text(
                        model.addons.count > 1
                            ? "Use Edit to reorder add-ons (equally good sources and subtitles list in this order). Tap an add-on for Configure, Refresh, or Copy Link."
                            : "Tap an add-on for details, Configure, Manifest refresh, or Copy Link. Add-on links are stored in your device Keychain."
                    )
                }
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Add-ons")
        .toolbar {
            if model.addons.count > 1 {
                ToolbarItem(placement: .topBarTrailing) {
                    EditButton()
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .confirmationDialog(
            "Remove \(pendingRemove?.name ?? "Add-on")?",
            isPresented: Binding(
                get: { pendingRemove != nil },
                set: { if !$0 { pendingRemove = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Remove Add-on", role: .destructive) {
                if let target = pendingRemove {
                    pendingRemove = nil
                    removeAddon(target)
                }
            }
            Button("Cancel", role: .cancel) { pendingRemove = nil }
        } message: {
            Text("This add-on will be removed from this profile. You can reinstall it later from its manifest URL.")
        }
        .onAppear {
            if let pending = model.pendingAddonURL {
                manifestURL = pending
                model.pendingAddonURL = nil
                Task { await runPreview() }
            }
        }
    }

    @ViewBuilder
    private func installedAddonRow(_ addon: InstalledAddonInfo) -> some View {
        let isExpanded = Binding<Bool>(
            get: { expandedURLs.contains(addon.manifestUrl) },
            set: { open in
                if open {
                    expandedURLs.insert(addon.manifestUrl)
                } else {
                    expandedURLs.remove(addon.manifestUrl)
                }
            }
        )
        let hasKey = Self.linkLooksKeyed(addon.manifestUrl)

        DisclosureGroup(isExpanded: isExpanded) {
            VStack(alignment: .leading, spacing: 10) {
                if let desc = addon.description, !desc.isEmpty {
                    Text(desc)
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                }

                addonCapabilityChips(addon)

                if let host = URL(string: addon.manifestUrl)?.host {
                    Label(host, systemImage: "globe")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                }

                if hasKey {
                    Label(
                        model.accountStatus.signedIn && model.accountStatus.secretsMode == .plain
                            ? "This link contains configuration or key data. Set a sync passphrase in Account Settings to encrypt it end-to-end."
                            : "This link contains configuration or key data — keep it private.",
                        systemImage: "key.fill"
                    )
                    .font(.polar(.caption2))
                    .foregroundStyle(.orange)
                }

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        if let configURL = Self.configureURL(for: addon.manifestUrl) {
                            Button {
                                openURL(configURL)
                            } label: {
                                Label("Configure", systemImage: "slider.horizontal.3")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }

                        Button {
                            Task { await refreshManifest(addon) }
                        } label: {
                            if refreshingURL == addon.manifestUrl {
                                ProgressView().controlSize(.mini)
                            } else {
                                Label("Refresh", systemImage: "arrow.clockwise")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        .disabled(refreshingURL != nil || busy)

                        Button {
                            UIPasteboard.general.string = addon.manifestUrl
                            copiedURL = addon.manifestUrl
                            Task {
                                try? await Task.sleep(for: .seconds(1.8))
                                if copiedURL == addon.manifestUrl { copiedURL = nil }
                            }
                        } label: {
                            Label(
                                copiedURL == addon.manifestUrl ? "Copied" : "Copy Link",
                                systemImage: copiedURL == addon.manifestUrl ? "checkmark" : "link"
                            )
                            .font(.polar(.caption, weight: .semibold))
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button(role: .destructive) {
                            pendingRemove = addon
                        } label: {
                            Label("Remove", systemImage: "trash")
                                .font(.polar(.caption, weight: .semibold))
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        .tint(.red)
                    }
                }
            }
            .padding(.vertical, 6)
        } label: {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 5) {
                        Text(addon.name)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(addon.disabled ? .secondary : .primary)
                        if hasKey {
                            Image(systemName: "key.fill")
                                .font(.system(size: 10))
                                .foregroundStyle(.orange)
                                .accessibilityLabel("Contains key")
                        }
                    }
                    Text(addonSubtitle(addon))
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 8)
                Toggle("", isOn: Binding(
                    get: { !addon.disabled },
                    set: { enabled in
                        setAddonEnabled(addon, enabled: enabled)
                    }
                ))
                .labelsHidden()
                .tint(model.settings.resolvedAccentColor)
                .accessibilityLabel("Enable \(addon.name)")
            }
        }
    }

    private func addonSubtitle(_ addon: InstalledAddonInfo) -> String {
        var parts = ["v\(addon.version)"]
        if addon.servesStreams { parts.append("Streams") }
        if addon.servesSubtitles { parts.append("Subtitles") }
        if addon.catalogCount > 0 { parts.append("\(addon.catalogCount) Catalog\(addon.catalogCount == 1 ? "" : "s")") }
        if addon.disabled { parts.append("Disabled") }
        return parts.joined(separator: " · ")
    }

    @ViewBuilder
    private func addonCapabilityChips(_ addon: InstalledAddonInfo) -> some View {
        HStack(spacing: 8) {
            if addon.servesStreams {
                Label("Streams", systemImage: "play.circle")
                    .font(.polar(.caption2, weight: .medium))
            }
            if addon.servesSubtitles {
                Label("Subtitles", systemImage: "captions.bubble")
                    .font(.polar(.caption2, weight: .medium))
            }
            if addon.catalogCount > 0 {
                Label("\(addon.catalogCount) Catalog\(addon.catalogCount == 1 ? "" : "s")", systemImage: "square.grid.2x2")
                    .font(.polar(.caption2, weight: .medium))
            }
        }
        .foregroundStyle(.secondary)
    }

    private func normalizedInputURL() -> String? {
        var trimmed = manifestURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        if trimmed.lowercased().hasPrefix("stremio://") {
            trimmed = "https://" + trimmed.dropFirst("stremio://".count)
        }
        guard let url = URL(string: trimmed),
              let scheme = url.scheme?.lowercased(),
              scheme == "https" || scheme == "http",
              url.host != nil else {
            return nil
        }
        return trimmed
    }

    private func runPreview() async {
        guard let client = model.client else { return }
        guard let normalized = normalizedInputURL() else {
            errorMessage = "Enter a valid https:// (or stremio://) manifest URL."
            return
        }
        busy = true
        errorMessage = nil
        statusMessage = nil
        preview = nil
        do {
            preview = try await client.addonPreview(url: normalized)
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func confirmInstall(url: String) async {
        guard let client = model.client else { return }
        busy = true
        errorMessage = nil
        statusMessage = nil
        do {
            let installed = try await client.addonInstall(url: url)
            preview = nil
            manifestURL = ""
            model.reloadLocalState()
            model.scheduleBackgroundSync()
            statusMessage = "Installed \(installed.name)."
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func setAddonEnabled(_ addon: InstalledAddonInfo, enabled: Bool) {
        errorMessage = nil
        model.setAddonDisabled(manifestUrl: addon.manifestUrl, disabled: !enabled)
        if let err = model.lastError {
            errorMessage = err
        }
    }

    private func removeAddon(_ addon: InstalledAddonInfo) {
        errorMessage = nil
        statusMessage = nil
        expandedURLs.remove(addon.manifestUrl)
        model.removeAddon(manifestUrl: addon.manifestUrl)
        if let err = model.lastError {
            errorMessage = err
        } else {
            statusMessage = "Removed \(addon.name)."
        }
    }

    private func refreshManifest(_ addon: InstalledAddonInfo) async {
        refreshingURL = addon.manifestUrl
        errorMessage = nil
        statusMessage = nil
        do {
            let updated = try await model.refreshAddon(manifestUrl: addon.manifestUrl)
            statusMessage = "Refreshed \(updated.name) (v\(updated.version))."
        } catch {
            errorMessage = error.localizedDescription
        }
        refreshingURL = nil
    }

    private static func configureURL(for manifestUrl: String) -> URL? {
        guard manifestUrl.hasSuffix("/manifest.json") else { return nil }
        let base = String(manifestUrl.dropLast("/manifest.json".count))
        return URL(string: "\(base)/configure")
    }

    /// Heuristic matching `linkHasKey` on desktop: path segments before `/manifest.json` or query items
    /// often encode per-user config or keys.
    private static func linkLooksKeyed(_ manifestUrl: String) -> Bool {
        guard let comps = URLComponents(string: manifestUrl) else { return false }
        if let items = comps.queryItems, !items.isEmpty { return true }
        let segments = comps.path.split(separator: "/").map(String.init)
        if segments.count >= 2 && segments.last == "manifest.json" {
            return segments.dropLast().contains { $0.count >= 16 || $0.contains("=") || $0.contains("|") }
        }
        return false
    }
}
