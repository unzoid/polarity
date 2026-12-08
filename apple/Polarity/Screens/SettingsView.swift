import Darwin
import PolarKit
import SwiftUI
import UIKit

/// Strict deep-link URL validator for `stremio://` and `polarity://addon` (`APPLE-4`),
/// matching `src/lib/deepLink/stremio.ts`: HTTPS-only, public host, `/manifest.json`, no credentials or fragments.
enum AddonDeepLinkValidator {
    enum ValidationError: LocalizedError, Equatable {
        case invalidURL
        case requiresHTTPS
        case credentialsNotAllowed
        case fragmentNotAllowed
        case invalidManifestPath
        case localOrPrivateHost

        var errorDescription: String? {
            switch self {
            case .invalidURL:
                return "This add-on link isn't a valid URL."
            case .requiresHTTPS:
                return "External add-on links must use HTTPS."
            case .credentialsNotAllowed:
                return "External add-on links cannot contain embedded credentials."
            case .fragmentNotAllowed:
                return "External add-on links cannot contain URL fragments."
            case .invalidManifestPath:
                return "External add-on links must point directly to a /manifest.json file."
            case .localOrPrivateHost:
                return "This add-on link points at a local or private network address. To install a local add-on, paste its address manually."
            }
        }
    }

    static func validateDeepLinkURL(_ raw: String) -> Result<String, ValidationError> {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return .failure(.invalidURL) }

        let candidate: String
        if trimmed.lowercased().hasPrefix("stremio://") {
            let rest = String(trimmed.dropFirst("stremio://".count))
            guard !rest.isEmpty, !rest.hasPrefix("/") else { return .failure(.invalidURL) }
            candidate = "https://\(rest)"
        } else {
            candidate = trimmed
        }

        guard let comps = URLComponents(string: candidate),
              let url = comps.url,
              let scheme = comps.scheme?.lowercased() else {
            return .failure(.invalidURL)
        }
        guard scheme == "https" else {
            return .failure(.requiresHTTPS)
        }
        guard comps.user == nil && comps.password == nil else {
            return .failure(.credentialsNotAllowed)
        }
        guard comps.fragment == nil else {
            return .failure(.fragmentNotAllowed)
        }
        guard let host = comps.host, !host.isEmpty else {
            return .failure(.invalidURL)
        }
        guard comps.path.lowercased().hasSuffix("/manifest.json") else {
            return .failure(.invalidManifestPath)
        }
        if isLocalOrPrivateHost(host) {
            return .failure(.localOrPrivateHost)
        }
        return .success(url.absoluteString)
    }

    static func isLocalOrPrivateHost(_ rawHost: String) -> Bool {
        var host = rawHost.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if host.hasPrefix("[") && host.hasSuffix("]") {
            host = String(host.dropFirst().dropLast())
        }
        while host.hasSuffix(".") {
            host.removeLast()
        }
        guard !host.isEmpty else { return true }

        if host == "localhost"
            || host == "metadata.google.internal"
            || host == "metadata.goog"
            || host.hasSuffix(".localhost")
            || host.hasSuffix(".local")
            || host.hasSuffix(".lan")
            || host.hasSuffix(".home")
            || host.hasSuffix(".internal")
            || host.hasSuffix(".home.arpa") {
            return true
        }

        // Reject IPv6 literals or IPv4-mapped IPv6 addresses targeting non-public ranges.
        if host.contains(":") {
            var addr6 = in6_addr()
            guard host.withCString({ inet_pton(AF_INET6, $0, &addr6) }) == 1 else {
                return true
            }
            let bytes = withUnsafeBytes(of: &addr6) { Array($0) }
            return isNonPublicIPv6(bytes)
        }

        // Single-label hostnames (no dot) cannot be public DNS names; also catch decimal/hex integer IPs.
        if !host.contains(".") {
            return true
        }

        // Parse standard and legacy IPv4 forms (`127.0.0.1`, `127.1`, `0x7f000001`, `0177.0.0.1`).
        var addr4 = in_addr()
        if host.withCString({ inet_aton($0, &addr4) }) != 0 {
            let ip = UInt32(bigEndian: addr4.s_addr)
            return isNonPublicIPv4(ip)
        }

        return false
    }

    private static func isNonPublicIPv4(_ ip: UInt32) -> Bool {
        let a = (ip >> 24) & 0xFF
        let b = (ip >> 16) & 0xFF
        let c = (ip >> 8) & 0xFF
        if a == 0 { return true }                          // 0.0.0.0/8
        if a == 10 { return true }                         // 10.0.0.0/8
        if a == 100 && (64...127).contains(b) { return true } // 100.64.0.0/10 (CGNAT)
        if a == 127 { return true }                        // 127.0.0.0/8
        if a == 169 && b == 254 { return true }            // 169.254.0.0/16 (link-local / IMDS)
        if a == 172 && (16...31).contains(b) { return true } // 172.16.0.0/12
        if a == 192 && b == 0 && c == 0 { return true }    // 192.0.0.0/24
        if a == 192 && b == 0 && c == 2 { return true }    // 192.0.2.0/24 (TEST-NET-1)
        if a == 192 && b == 168 { return true }            // 192.168.0.0/16
        if a == 198 && (b == 18 || b == 19) { return true } // 198.18.0.0/15
        if a == 198 && b == 51 && c == 100 { return true } // 198.51.100.0/24
        if a == 203 && b == 0 && c == 113 { return true }  // 203.0.113.0/24
        if a >= 224 { return true }                        // multicast & reserved
        return false
    }

    private static func isNonPublicIPv6(_ b: [UInt8]) -> Bool {
        guard b.count == 16 else { return true }
        let allZero = b.allSatisfy { $0 == 0 }
        let isLoopback = b[0..<15].allSatisfy { $0 == 0 } && b[15] == 1
        if allZero || isLoopback { return true }
        // IPv4-mapped `::ffff:0:0/96`
        if b[0..<10].allSatisfy({ $0 == 0 }) && b[10] == 0xFF && b[11] == 0xFF {
            let v4 = (UInt32(b[12]) << 24) | (UInt32(b[13]) << 16) | (UInt32(b[14]) << 8) | UInt32(b[15])
            return isNonPublicIPv4(v4)
        }
        // IPv4-compatible `::/96`
        if b[0..<12].allSatisfy({ $0 == 0 }) {
            let v4 = (UInt32(b[12]) << 24) | (UInt32(b[13]) << 16) | (UInt32(b[14]) << 8) | UInt32(b[15])
            return isNonPublicIPv4(v4)
        }
        // ULA `fc00::/7`
        if (b[0] & 0xFE) == 0xFC { return true }
        // Link-local `fe80::/10`
        if b[0] == 0xFE && (b[1] & 0xC0) == 0x80 { return true }
        // Multicast `ff00::/8`
        if b[0] == 0xFF { return true }
        // NAT64 `64:ff9b::/96` & `64:ff9b:1::/48`
        if b[0] == 0x00 && b[1] == 0x64 && b[2] == 0xFF && b[3] == 0x9B { return true }
        // 6to4 `2002::/16`
        if b[0] == 0x20 && b[1] == 0x02 {
            let v4 = (UInt32(b[2]) << 24) | (UInt32(b[3]) << 16) | (UInt32(b[4]) << 8) | UInt32(b[5])
            return isNonPublicIPv4(v4)
        }
        // Teredo `2001:0000::/32` & Documentation `2001:0db8::/32`
        if b[0] == 0x20 && b[1] == 0x01 && ((b[2] == 0x00 && b[3] == 0x00) || (b[2] == 0x0D && b[3] == 0xB8)) {
            return true
        }
        return false
    }
}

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
            .onChange(of: model.pendingAddonURL) { _, url in
                if url != nil {
                    navigateToAddons = true
                }
            }
            .onChange(of: model.pendingTvCode) { _, code in
                if code != nil {
                    navigateToAccount = true
                }
            }
        }
        .preferredColorScheme(model.settings.resolvedColorScheme)
        .tint(PolarColors.ink)
    }

    private var appVersion: String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.24.0"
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
    @State private var pendingDeepLinkURL: String?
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

            if let pendingLink = pendingDeepLinkURL, preview == nil {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Label("Confirm External Add-on Link", systemImage: "link.badge.plus")
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(.orange)
                        Text("An external link asked to preview an add-on from \(URL(string: pendingLink)?.host ?? pendingLink). Review the address before connecting.")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                        Text(pendingLink)
                            .font(.polar(.caption2).monospaced())
                            .foregroundStyle(.secondary)
                            .lineLimit(3)
                        HStack(spacing: 10) {
                            Button {
                                pendingDeepLinkURL = nil
                                manifestURL = pendingLink
                                Task { await runPreview() }
                            } label: {
                                Label("Preview Add-on", systemImage: "magnifyingglass")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                            .buttonStyle(PolarPrimaryPillButtonStyle())
                            .disabled(busy)

                            Button("Dismiss", role: .cancel) {
                                pendingDeepLinkURL = nil
                                manifestURL = ""
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                            .disabled(busy)
                        }
                        .padding(.top, 2)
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
            consumePendingAddonDeepLink()
        }
        .onChange(of: model.pendingAddonURL) { _, _ in
            consumePendingAddonDeepLink()
        }
    }

    private func consumePendingAddonDeepLink() {
        guard let pending = model.pendingAddonURL else { return }
        model.pendingAddonURL = nil
        preview = nil
        statusMessage = nil
        switch AddonDeepLinkValidator.validateDeepLinkURL(pending) {
        case let .success(validated):
            manifestURL = validated
            pendingDeepLinkURL = validated
            errorMessage = nil
        case let .failure(validationError):
            pendingDeepLinkURL = nil
            errorMessage = validationError.localizedDescription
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
            let rest = String(trimmed.dropFirst("stremio://".count))
            guard !rest.isEmpty, !rest.hasPrefix("/") else { return nil }
            trimmed = "https://" + rest
        }
        guard let comps = URLComponents(string: trimmed),
              let url = comps.url,
              let scheme = comps.scheme?.lowercased(),
              scheme == "https" || scheme == "http",
              comps.user == nil,
              comps.password == nil,
              let host = comps.host, !host.isEmpty else {
            return nil
        }
        return url.absoluteString
    }

    private func runPreview() async {
        guard let client = model.client else { return }
        guard let normalized = normalizedInputURL() else {
            errorMessage = "Enter a valid https:// (or stremio://) manifest URL."
            return
        }
        pendingDeepLinkURL = nil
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
