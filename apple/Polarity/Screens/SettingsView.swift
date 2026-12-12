import Darwin
import PolarFFI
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
                return PolarL10n.string("apple_settings.addonDeepLinkInvalidUrl", defaultValue: "This add-on link isn't a valid URL.")
            case .requiresHTTPS:
                return PolarL10n.string("apple_settings.addonDeepLinkRequiresHttps", defaultValue: "External add-on links must use HTTPS.")
            case .credentialsNotAllowed:
                return PolarL10n.string("apple_settings.addonDeepLinkNoCredentials", defaultValue: "External add-on links cannot contain embedded credentials.")
            case .fragmentNotAllowed:
                return PolarL10n.string("apple_settings.addonDeepLinkNoFragment", defaultValue: "External add-on links cannot contain URL fragments.")
            case .invalidManifestPath:
                return PolarL10n.string("apple_settings.addonDeepLinkInvalidManifest", defaultValue: "External add-on links must point directly to a /manifest.json file.")
            case .localOrPrivateHost:
                return PolarL10n.string("apple_settings.addonDeepLinkLocalHost", defaultValue: "This add-on link points at a local or private network address. To install a local add-on, paste its address manually.")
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

// MARK: - Guardian PIN / ManageGate Session (Shared across Add-ons & Services)

/// Temporary Guardian PIN authorization window for managing Add-ons and Services/API Keys
/// while a restricted/Kids profile (`viewingLimit != nil`) is active.
@Observable
@MainActor
final class SettingsManageSession {
    static let shared = SettingsManageSession()

    private(set) var unlockedProfileId: String?
    private(set) var unlockedByName: String?
    private(set) var unlockedUntil: Date = .distantPast
    @ObservationIgnored private var revokeObserver: NSObjectProtocol?

    private init() {
        revokeObserver = NotificationCenter.default.addObserver(
            forName: AppModel.didRevokeManageSessionNotification,
            object: nil,
            queue: nil
        ) { [weak self] _ in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.revoke()
                }
            } else {
                Task { @MainActor [weak self] in
                    self?.revoke()
                }
            }
        }
    }

    /// `true` when the active signed-in profile carries a viewing limit and requires Guardian authorization.
    func isRestricted(model: AppModel) -> Bool {
        model.accountStatus.signedIn && model.activeProfile?.viewingLimit != nil
    }

    /// Guardian profile able to authorize management on a restricted profile (`ProfileGuardPolicy`).
    func guardianProfile(for model: AppModel) -> AccountProfile? {
        guard isRestricted(model: model) else { return nil }
        return ProfileGuardPolicy.guardProfileForAccountManage(
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        )
    }

    /// `true` when management mutations are currently permitted for the active profile.
    func isUnlocked(for model: AppModel, now: Date = Date()) -> Bool {
        guard isRestricted(model: model) else { return true }
        guard let activeId = model.activeProfile?.id else { return false }
        if unlockedProfileId == activeId && now < unlockedUntil {
            return true
        }
        return false
    }

    func grant(for profileId: String, guardianName: String, duration: TimeInterval = 600) {
        unlockedProfileId = profileId
        unlockedByName = guardianName
        unlockedUntil = Date().addingTimeInterval(duration)
    }

    func revoke() {
        unlockedProfileId = nil
        unlockedByName = nil
        unlockedUntil = .distantPast
    }
}

/// Non-optional Guardian PIN sheet payload so SwiftUI can never render a blank sheet.
struct GuardianPinPrompt: Identifiable {
    let id = UUID()
    let guardian: AccountProfile
    let subtitle: String
    let onAuthorized: @MainActor () -> Void
}

// MARK: - Settings Routes & Search Index

private enum SettingsRoute: String, Hashable, Identifiable {
    case account
    case addons
    case playback
    case subtitles
    case sources
    case anime
    case friends
    case trackers
    case services
    case notifications
    case appearance
    case browsing
    case controller
    case advanced
    case about

    var id: String { rawValue }

    init?(routeString: String) {
        let normalized = routeString.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch normalized {
        case "account", "profile", "profiles", "backup": self = .account
        case "addons", "add-ons": self = .addons
        case "playback": self = .playback
        case "subtitles", "audio": self = .subtitles
        case "sources": self = .sources
        case "anime": self = .anime
        case "friends": self = .friends
        case "trackers", "lists": self = .trackers
        case "services", "keys": self = .services
        case "notifications": self = .notifications
        case "appearance", "theme", "accent": self = .appearance
        case "browsing": self = .browsing
        case "controller", "gamepad": self = .controller
        case "advanced", "storage", "cache", "diagnostics": self = .advanced
        case "about", "credits", "licenses": self = .about
        default: return nil
        }
    }
}

private struct SettingsSearchEntry: Identifiable {
    enum Target {
        case route(SettingsRoute)
        case watchParty
    }

    let id: String
    let title: String
    let breadcrumb: String
    let systemImage: String
    let target: Target
    let isPageRoot: Bool
    let keywords: [String]

    func matches(tokens: [String]) -> Bool {
        let haystack = ([title, breadcrumb] + keywords).map { $0.lowercased() }
        return tokens.allSatisfy { token in
            haystack.contains { $0.contains(token) }
        }
    }

    private static func audioSubtitlesBreadcrumb(fromLocalized raw: String, fallbackLeaf: String) -> String {
        let section = L10n.Settings.Section.subtitles
        for separator in [" › ", " ‹ ", " ← ", " → "] {
            if let range = raw.range(of: separator) {
                let leaf = String(raw[range.upperBound...])
                return "\(section)\(separator)\(leaf)"
            }
        }
        return "\(section) › \(fallbackLeaf)"
    }

    static var catalog: [SettingsSearchEntry] {
        [
            // Account & Profiles
            SettingsSearchEntry(
                id: "root.account",
                title: L10n.Settings.Section.account,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAccount", defaultValue: "Profiles, Sync & Backup"),
                systemImage: "person.crop.circle", target: .route(.account), isPageRoot: true,
                keywords: ["account", "profile", "profiles", "sync", "sign in", "sign out", "passphrase", "encryption", "tv code", "my list", "library"]
            ),
            SettingsSearchEntry(
                id: "account.pin",
                title: PolarL10n.string("apple_settings.searchTitleAccountPin", defaultValue: "Profile PIN & Parental Controls"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAccountProfiles", defaultValue: "Account › Profiles"),
                systemImage: "lock.shield", target: .route(.account), isPageRoot: false,
                keywords: ["pin", "kids", "parental", "viewing", "limit", "restrictions", "lock", "guardian", "age", "rating", "unrated"]
            ),
            SettingsSearchEntry(
                id: "account.avatar",
                title: PolarL10n.string("apple_settings.searchTitleAccountAvatar", defaultValue: "Profile Name & Avatar"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAccountProfiles", defaultValue: "Account › Profiles"),
                systemImage: "person.crop.square", target: .route(.account), isPageRoot: false,
                keywords: ["avatar", "profile", "profiles", "icon", "picture", "switch", "name"]
            ),
            SettingsSearchEntry(
                id: "account.backup",
                title: PolarL10n.string("apple_settings.searchTitleAccountBackup", defaultValue: "Backup, Export & Import Library"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAccountBackup", defaultValue: "Account › Backup"),
                systemImage: "arrow.up.doc", target: .route(.account), isPageRoot: false,
                keywords: ["backup", "export", "import", "json", "library", "restore", "my list"]
            ),
            SettingsSearchEntry(
                id: "account.passphrase",
                title: PolarL10n.string("apple_settings.searchTitleAccountPassphrase", defaultValue: "Sync Passphrase & Encryption"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAccountSecurity", defaultValue: "Account › Security"),
                systemImage: "key.viewfinder", target: .route(.account), isPageRoot: false,
                keywords: ["sync", "passphrase", "encrypt", "encryption", "keys", "unlock"]
            ),

            // Add-ons
            SettingsSearchEntry(
                id: "root.addons",
                title: L10n.Settings.Section.addons,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAddons", defaultValue: "Install, Order & Manifests"),
                systemImage: "puzzlepiece.extension", target: .route(.addons), isPageRoot: true,
                keywords: ["addons", "add-ons", "manifest", "install", "streams", "configure", "stremio", "url", "catalog", "catalogs", "reorder"]
            ),
            SettingsSearchEntry(
                id: "addons.reorder",
                title: PolarL10n.string("apple_settings.searchTitleAddonsReorder", defaultValue: "Reorder & Manage Add-ons"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAddonsInstalled", defaultValue: "Add-ons › Installed"),
                systemImage: "arrow.up.arrow.down", target: .route(.addons), isPageRoot: false,
                keywords: ["reorder", "order", "priority", "catalog", "catalogs", "refresh", "remove", "disable", "addons", "add-ons"]
            ),

            // Playback
            SettingsSearchEntry(
                id: "root.playback",
                title: L10n.Settings.Section.playback,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbPlayback", defaultValue: "Autoplay, Skip & Speed"),
                systemImage: "play.circle", target: .route(.playback), isPageRoot: true,
                keywords: ["playback", "autoplay", "skip", "intro", "recap", "speed", "seek", "resume", "watched", "countdown", "preview", "timeline", "controls", "up next"]
            ),
            SettingsSearchEntry(
                id: "playback.skip",
                title: PolarL10n.string("apple_settings.searchTitlePlaybackSkip", defaultValue: "Auto-Skip Intros & Recaps"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbPlaybackSkip", defaultValue: "Playback › Skip & Resume"),
                systemImage: "forward.end", target: .route(.playback), isPageRoot: false,
                keywords: ["skip", "intro", "recap", "resume", "rewind", "watched", "threshold"]
            ),

            // Subtitles & Audio
            SettingsSearchEntry(
                id: "root.subtitles",
                title: L10n.Settings.Section.subtitles,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbSubtitles", defaultValue: "Languages, Style & Sound"),
                systemImage: "captions.bubble", target: .route(.subtitles), isPageRoot: true,
                keywords: ["subtitle", "subtitles", "captions", "audio", "sound", "language", "font", "opendyslexic", "delay", "offset", "outline", "background", "dialogue", "volume", "drc", "night mode"]
            ),
            SettingsSearchEntry(
                id: "subtitles.style",
                title: PolarL10n.string("apple_settings.searchTitleSubtitlesStyle", defaultValue: "Subtitle Font, Size & Color"),
                breadcrumb: audioSubtitlesBreadcrumb(
                    fromLocalized: PolarL10n.string("apple_settings.searchBreadcrumbSubtitlesStyle", defaultValue: "Audio & Subtitles › Subtitle Style"),
                    fallbackLeaf: "Subtitle Style"
                ),
                systemImage: "textformat.size", target: .route(.subtitles), isPageRoot: false,
                keywords: ["subtitle", "subtitles", "font", "opendyslexic", "size", "color", "outline", "opacity", "delay", "lift"]
            ),
            SettingsSearchEntry(
                id: "subtitles.sound",
                title: PolarL10n.string("apple_settings.searchTitleSubtitlesSound", defaultValue: "Dialogue Boost & Dynamic Range"),
                breadcrumb: audioSubtitlesBreadcrumb(
                    fromLocalized: PolarL10n.string("apple_settings.searchBreadcrumbSubtitlesSound", defaultValue: "Audio & Subtitles › Sound Defaults"),
                    fallbackLeaf: "Sound Defaults"
                ),
                systemImage: "speaker.wave.3", target: .route(.subtitles), isPageRoot: false,
                keywords: ["audio", "sound", "dialogue", "volume", "leveling", "drc", "late night", "living room"]
            ),

            // Sources
            SettingsSearchEntry(
                id: "root.sources",
                title: L10n.Settings.Section.sources,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbSources", defaultValue: "Quality, Filters & Ranking"),
                systemImage: "server.rack", target: .route(.sources), isPageRoot: true,
                keywords: ["sources", "quality", "resolution", "4k", "1440p", "1080p", "cam", "size", "filter", "sort", "exclude", "keywords", "hdr", "dolby", "remux", "atmos", "hevc", "av1"]
            ),
            SettingsSearchEntry(
                id: "sources.hdr",
                title: PolarL10n.string("apple_settings.searchTitleSourcesHdr", defaultValue: "HDR, Dolby Vision & Audio Auto-Tags"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbSourcesHdr", defaultValue: "Sources › Turn On When Available"),
                systemImage: "sparkles.tv", target: .route(.sources), isPageRoot: false,
                keywords: ["hdr", "hdr10", "dolby", "vision", "atmos", "truehd", "remux", "hevc", "av1", "4k", "quality"]
            ),

            // Anime
            SettingsSearchEntry(
                id: "root.anime",
                title: L10n.Settings.Section.anime,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAnime", defaultValue: "Audio, Titles & Filler Filters"),
                systemImage: "sparkles", target: .route(.anime), isPageRoot: true,
                keywords: ["anime", "sub", "dub", "japanese", "romaji", "anilist", "filler", "recap", "tmdb", "countdown", "score", "spoiler", "catalog", "4k", "upscale"]
            ),

            // Watch Party
            SettingsSearchEntry(
                id: "root.watchParty",
                title: L10n.Social.watchParty,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbWatchParty", defaultValue: "Synced Viewing Rooms"),
                systemImage: "person.2.wave.2", target: .watchParty, isPageRoot: true,
                keywords: ["watch party", "party", "sync", "room", "share", "invite", "code", "together"]
            ),

            // Friends
            SettingsSearchEntry(
                id: "root.friends",
                title: L10n.Social.friends,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbFriends", defaultValue: "Friend Codes & Invites"),
                systemImage: "person.2", target: .route(.friends), isPageRoot: true,
                keywords: ["friends", "friend code", "invite", "social", "block", "party"]
            ),

            // Trackers & Lists
            SettingsSearchEntry(
                id: "root.trackers",
                title: PolarL10n.string("apple_settings.trackersAndListsTitle", defaultValue: "Trackers & Lists"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbTrackers", defaultValue: "Trakt, Simkl, AniList & MAL"),
                systemImage: "arrow.triangle.2.circlepath.circle", target: .route(.trackers), isPageRoot: true,
                keywords: ["trackers", "trakt", "simkl", "anilist", "mal", "myanimelist", "scrobble", "lists", "import", "rating", "sync", "watchlist"]
            ),
            SettingsSearchEntry(
                id: "trackers.import",
                title: PolarL10n.string("apple_settings.searchTitleTrackersImport", defaultValue: "Import History & Watchlists"),
                breadcrumb: PolarL10n.string("apple_settings.trackersAndListsTitle", defaultValue: "Trackers & Lists"),
                systemImage: "square.and.arrow.down", target: .route(.trackers), isPageRoot: false,
                keywords: ["import", "trakt", "simkl", "anilist", "mal", "myanimelist", "lists", "sync", "history"]
            ),

            // Services & Keys
            SettingsSearchEntry(
                id: "root.services",
                title: PolarL10n.string("apple_settings.servicesAndKeysTitle", defaultValue: "Services & Keys"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbServices", defaultValue: "TMDB, Ratings & Previews"),
                systemImage: "key.horizontal", target: .route(.services), isPageRoot: true,
                keywords: ["services", "tmdb", "cinemeta", "mdblist", "omdb", "seekr", "ratings", "metadata", "api", "keys", "keychain", "modules", "trailers", "previews", "catalog"]
            ),
            SettingsSearchEntry(
                id: "services.ratings",
                title: PolarL10n.string("apple_settings.searchTitleServicesRatings", defaultValue: "Ratings Display & Providers"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbServicesRatings", defaultValue: "Services & Keys › Ratings"),
                systemImage: "star.leadinghalf.filled", target: .route(.services), isPageRoot: false,
                keywords: ["ratings", "imdb", "tmdb", "rotten tomatoes", "metacritic", "trakt", "letterboxd", "mal", "mdblist", "omdb"]
            ),

            // Notifications
            SettingsSearchEntry(
                id: "root.notifications",
                title: L10n.Settings.Section.notifications,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbNotifications", defaultValue: "New Episodes, Seasons & Downloads"),
                systemImage: "bell.badge", target: .route(.notifications), isPageRoot: true,
                keywords: ["notifications", "alerts", "episodes", "seasons", "downloads", "reminders", "pacing", "permission"]
            ),

            // Appearance
            SettingsSearchEntry(
                id: "root.appearance",
                title: L10n.Settings.Section.appearance,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAppearance", defaultValue: "Language, Theme, Accent & Cards"),
                systemImage: "paintbrush", target: .route(.appearance), isPageRoot: true,
                keywords: ["appearance", "language", "locale", "display", "translation", "rtl", "arabic", "theme", "accent", "color", "colour", "indigo", "dark", "light", "system", "cards", "font", "polarity sans", "motion", "accessibility", "rating badge"]
            ),
            SettingsSearchEntry(
                id: "appearance.language",
                title: L10n.Settings.DisplayLanguage.title,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAppearanceLanguage", defaultValue: "Appearance › Language"),
                systemImage: "globe", target: .route(.appearance), isPageRoot: false,
                keywords: ["language", "locale", "display", "interface", "translation", "rtl", "arabic", "english"]
            ),
            SettingsSearchEntry(
                id: "appearance.accent",
                title: PolarL10n.string("apple_settings.searchTitleAppearanceAccent", defaultValue: "Accent Color & Theme"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAppearanceTheme", defaultValue: "Appearance › Theme & Accent"),
                systemImage: "paintpalette", target: .route(.appearance), isPageRoot: false,
                keywords: ["accent", "color", "colour", "indigo", "dark", "light", "system", "theme", "swatch"]
            ),
            SettingsSearchEntry(
                id: "appearance.cards",
                title: PolarL10n.string("apple_settings.searchTitleAppearanceCards", defaultValue: "Poster Card Size & Rating Badges"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAppearanceCards", defaultValue: "Appearance › Cards & Layout"),
                systemImage: "rectangle.grid.2x2", target: .route(.appearance), isPageRoot: false,
                keywords: ["cards", "poster", "size", "titles", "ratings", "episode layout", "compact", "large"]
            ),

            // Browsing
            SettingsSearchEntry(
                id: "root.browsing",
                title: L10n.Settings.Section.browsing,
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbBrowsing", defaultValue: "Start Page, Trailers & Spoilers"),
                systemImage: "safari", target: .route(.browsing), isPageRoot: true,
                keywords: ["browsing", "spoiler", "thumbnails", "descriptions", "trailers", "start page", "hero", "continue watching", "calendar", "recent searches", "history"]
            ),

            // Controller & Gamepad
            SettingsSearchEntry(
                id: "root.controller",
                title: PolarL10n.string("apple_settings.controllerAndGamepadTitle", defaultValue: "Controller & Gamepad"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbController", defaultValue: "Bindings, Labels & Stick"),
                systemImage: "gamecontroller", target: .route(.controller), isPageRoot: true,
                keywords: ["controller", "gamepad", "xbox", "playstation", "dualsense", "nintendo", "switch", "mfi", "buttons", "stick", "dpad"]
            ),

            // Advanced & Diagnostics
            SettingsSearchEntry(
                id: "root.advanced",
                title: PolarL10n.string("apple_settings.advancedAndDiagnosticsTitle", defaultValue: "Advanced & Diagnostics"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAdvanced", defaultValue: "Video Engine, Storage & Logs"),
                systemImage: "wrench.and.screwdriver", target: .route(.advanced), isPageRoot: true,
                keywords: ["advanced", "storage", "cache", "clear", "downloads", "diagnostics", "logs", "redacted", "mpv", "hwdec", "hardware", "deband", "hdr", "buffer", "reset", "defaults"]
            ),
            SettingsSearchEntry(
                id: "advanced.video",
                title: PolarL10n.string("apple_settings.searchTitleAdvancedVideo", defaultValue: "HDR Output, Hardware Decoding & Buffer"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAdvancedVideo", defaultValue: "Advanced › Video Engine"),
                systemImage: "video.badge.checkmark", target: .route(.advanced), isPageRoot: false,
                keywords: ["hdr", "sdr", "hwdec", "hardware", "decoding", "deband", "buffer", "mpv", "libmpv", "video"]
            ),
            SettingsSearchEntry(
                id: "advanced.storage",
                title: PolarL10n.string("apple_settings.searchTitleAdvancedStorage", defaultValue: "Storage Breakdown & Clear Cache"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAdvancedStorage", defaultValue: "Advanced › Storage & Cache"),
                systemImage: "internaldrive", target: .route(.advanced), isPageRoot: false,
                keywords: ["storage", "cache", "clear", "downloads", "disk", "space", "artwork", "metadata"]
            ),

            // About & Credits
            SettingsSearchEntry(
                id: "root.about",
                title: PolarL10n.string("apple_settings.aboutAndCreditsTitle", defaultValue: "About & Credits"),
                breadcrumb: PolarL10n.string("apple_settings.searchBreadcrumbAbout", defaultValue: "Version, Licenses & Data Credits"),
                systemImage: "info.circle", target: .route(.about), isPageRoot: true,
                keywords: ["about", "credits", "license", "licences", "lgpl", "gpl", "ofl", "mit", "mpv", "ffmpeg", "opendyslexic", "polarity sans", "simkl", "tmdb", "trakt", "privacy", "terms", "version"]
            ),
        ]
    }
}

// MARK: - Settings Root

struct SettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @State private var searchText = ""
    @State private var navigationPath: [SettingsRoute] = []

    private var trimmedQuery: String {
        searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    private var searchTokens: [String] {
        trimmedQuery
            .split(whereSeparator: \.isWhitespace)
            .map(String.init)
    }

    private var searchResults: [SettingsSearchEntry] {
        guard !searchTokens.isEmpty else { return [] }
        let query = trimmedQuery
        return SettingsSearchEntry.catalog
            .filter { $0.matches(tokens: searchTokens) }
            .sorted { lhs, rhs in
                let lTitle = lhs.title.lowercased().hasPrefix(query)
                let rTitle = rhs.title.lowercased().hasPrefix(query)
                if lTitle != rTitle { return lTitle }
                if lhs.isPageRoot != rhs.isPageRoot { return lhs.isPageRoot }
                return false
            }
    }

    var body: some View {
        NavigationStack(path: $navigationPath) {
            List {
                if !trimmedQuery.isEmpty {
                    searchResultsList
                } else {
                    accountSection
                    playerContentSection
                    socialServicesSection
                    interfaceSection
                    systemSection
                }
            }
            .listStyle(.insetGrouped)
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .contentMargins(.bottom, verticalSizeClass == .compact ? 24 : 76, for: .scrollContent)
            .searchable(
                text: $searchText,
                placement: .navigationBarDrawer(displayMode: verticalSizeClass == .compact ? .automatic : .always),
                prompt: L10n.Settings.searchPlaceholder
            )
            .navigationTitle(L10n.Settings.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(L10n.Common.done) { dismiss() }
                        .fontWeight(.semibold)
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .navigationDestination(for: SettingsRoute.self) { route in
                destinationView(for: route)
            }
            .onAppear {
                consumePendingRoutes()
            }
            .onChange(of: model.pendingAddonURL) { _, _ in
                consumePendingRoutes()
            }
            .onChange(of: model.pendingTvCode) { _, _ in
                consumePendingRoutes()
            }
            .onChange(of: model.pendingSettingsRoute) { _, _ in
                consumePendingRoutes()
            }
        }
        .environment(\.layoutDirection, polarL10n.layoutDirection)
        .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
        .tint(PolarColors.ink)
    }

    // MARK: - Search Results

    @ViewBuilder
    private var searchResultsList: some View {
        if searchResults.isEmpty {
            ContentUnavailableView.search(text: searchText)
                .listRowBackground(Color.clear)
                .listRowSeparator(.hidden)
        } else {
            Section {
                ForEach(searchResults) { entry in
                    switch entry.target {
                    case let .route(route):
                        NavigationLink(value: route) {
                            searchResultRow(entry)
                        }
                    case .watchParty:
                        Button {
                            model.showingWatchParty = true
                        } label: {
                            HStack(spacing: 12) {
                                searchResultRow(entry)
                                Spacer(minLength: 4)
                                Image(systemName: "chevron.forward")
                                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                        }
                        .foregroundStyle(PolarColors.ink)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.matchingSettingsHeader", defaultValue: "Matching settings"))
            }
            .polarGroupedRow()
        }
    }

    private func searchResultRow(_ entry: SettingsSearchEntry) -> some View {
        HStack(spacing: 12) {
            PolarMonochromeIconTile(entry.systemImage)
            VStack(alignment: .leading, spacing: 2) {
                Text(entry.title)
                    .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.ink)
                Text(entry.breadcrumb)
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
        .padding(.vertical, 2)
    }

    // MARK: - Root Sections

    private var accountSection: some View {
        Section {
            NavigationLink(value: SettingsRoute.account) {
                HStack(spacing: 12) {
                    if let profile = model.activeProfile {
                        ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 42, showBorder: false)
                    } else {
                        Image(systemName: "person.fill")
                            .font(.polar(18, weight: .medium, relativeTo: .body))
                            .foregroundStyle(PolarColors.ink)
                            .frame(width: 42, height: 42)
                            .background(PolarColors.fill3, in: Circle())
                            .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
                            .accessibilityHidden(true)
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(
                            model.accountStatus.signedIn
                                ? (model.activeProfile?.name ?? PolarL10n.string("apple_settings.polarityAccount", defaultValue: "Polarity Account"))
                                : PolarL10n.string("apple_settings.signInToPolarity", defaultValue: "Sign In to Polarity")
                        )
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                        Text(accountSubtitle)
                            .font(.polar(.caption))
                            .foregroundStyle(model.accountStatus.hasUnopenedSecrets ? PolarColors.warning : PolarColors.inkSecondary)
                    }
                    Spacer(minLength: 4)
                    if model.accountStatus.hasUnopenedSecrets {
                        Image(systemName: "lock.trianglebadge.exclamationmark.fill")
                            .foregroundStyle(PolarColors.warning)
                            .accessibilityLabel(PolarL10n.string("apple_settings.passphraseNeededAccessibility", defaultValue: "Passphrase needed"))
                    } else if model.activeProfile?.viewingLimit != nil {
                        Image(systemName: "lock.shield.fill")
                            .font(.polar(14, weight: .medium, relativeTo: .footnote))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .accessibilityLabel(PolarL10n.string("apple_settings.viewingLimitActive", defaultValue: "Viewing Limit Active"))
                    }
                }
                .padding(.vertical, 4)
            }
            .accessibilityIdentifier("settings.account")
        } header: {
            PolarGroupedSectionHeader(L10n.Settings.Section.account)
        }
        .polarGroupedRow()
    }

    private var playerContentSection: some View {
        Section {
            NavigationLink(value: SettingsRoute.addons) {
                LabeledContent {
                    Text(addonsSummary)
                        .font(.polar(.subheadline).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(title: L10n.Settings.Section.addons, systemImage: "puzzlepiece.extension")
                }
            }
            .accessibilityIdentifier("settings.addons")

            NavigationLink(value: SettingsRoute.playback) {
                LabeledContent {
                    Text(
                        model.settings.autoplayNext
                            ? PolarL10n.string("apple_settings.autoplaySummary", defaultValue: "Autoplay")
                            : PolarL10n.string("apple_settings.manualSummary", defaultValue: "Manual")
                    )
                        .font(.polar(.subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(title: L10n.Settings.Section.playback, systemImage: "play.circle")
                }
            }
            .accessibilityIdentifier("settings.playback")

            NavigationLink(value: SettingsRoute.subtitles) {
                LabeledContent {
                    Text(subtitlesSummary)
                        .font(.polar(.subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(title: L10n.Settings.Section.subtitles, systemImage: "captions.bubble")
                }
            }
            .accessibilityIdentifier("settings.subtitles")

            NavigationLink(value: SettingsRoute.sources) {
                LabeledContent {
                    Text(sourcesSummary)
                        .font(.polar(.subheadline).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(title: L10n.Settings.Section.sources, systemImage: "server.rack")
                }
            }
            .accessibilityIdentifier("settings.sources")

            NavigationLink(value: SettingsRoute.anime) {
                SettingsRowLabel(title: L10n.Settings.Section.anime, systemImage: "sparkles")
            }
            .accessibilityIdentifier("settings.anime")
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.sectionPlayerContent", defaultValue: "Player & content"))
        }
        .polarGroupedRow()
    }

    private var socialServicesSection: some View {
        Section {
            Button {
                model.showingWatchParty = true
            } label: {
                LabeledContent {
                    HStack(spacing: 8) {
                        Text(
                            model.watchParty.state.map {
                                PolarL10n.format("apple_settings.watchPartyLiveCode", defaultValue: "Live · %1$@", $0.code)
                            } ?? L10n.Common.off
                        )
                            .font(.polar(.subheadline).monospacedDigit())
                            .foregroundStyle(model.watchParty.isInParty ? PolarColors.good : PolarColors.inkSecondary)
                        Image(systemName: "chevron.forward")
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .accessibilityHidden(true)
                    }
                } label: {
                    SettingsRowLabel(title: L10n.Social.watchParty, systemImage: "person.2.wave.2")
                }
            }
            .foregroundStyle(PolarColors.ink)
            .accessibilityIdentifier("settings.watchParty")

            NavigationLink(value: SettingsRoute.friends) {
                SettingsRowLabel(title: L10n.Social.friends, systemImage: "person.2")
            }
            .accessibilityIdentifier("settings.friends")

            NavigationLink(value: SettingsRoute.trackers) {
                let linked = model.trackers.filter(\.linked)
                let hasRefused = linked.contains(where: \.refused)
                LabeledContent {
                    Text(
                        hasRefused
                            ? PolarL10n.string("apple_settings.reconnectLabel", defaultValue: "Reconnect")
                            : (
                                linked.isEmpty
                                    ? L10n.Common.none
                                    : PolarL10n.format(
                                        "apple_settings.trackersLinkedCount",
                                        defaultValue: "%1$lld linked",
                                        Int64(linked.count)
                                    )
                            )
                    )
                        .font(.polar(.subheadline).monospacedDigit())
                        .foregroundStyle(hasRefused ? PolarColors.warning : PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(
                        title: PolarL10n.string("apple_settings.trackersAndListsTitle", defaultValue: "Trackers & Lists"),
                        systemImage: "arrow.triangle.2.circlepath.circle"
                    )
                }
            }
            .accessibilityIdentifier("settings.trackers")

            NavigationLink(value: SettingsRoute.services) {
                LabeledContent {
                    Text(shortIndexSource)
                        .font(.polar(.subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                } label: {
                    SettingsRowLabel(
                        title: PolarL10n.string("apple_settings.servicesAndKeysTitle", defaultValue: "Services & Keys"),
                        systemImage: "key.horizontal"
                    )
                }
            }
            .accessibilityIdentifier("settings.services")

            NavigationLink(value: SettingsRoute.notifications) {
                LabeledContent {
                    Text(model.notifications.permission.localizedLabel)
                        .font(.polar(.subheadline))
                        .foregroundStyle(model.notifications.permission == .denied ? PolarColors.warning : PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(title: L10n.Settings.Section.notifications, systemImage: "bell.badge")
                }
            }
            .accessibilityIdentifier("settings.notifications")
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.sectionSocialServices", defaultValue: "Social & services"))
        }
        .polarGroupedRow()
    }

    private var interfaceSection: some View {
        Section {
            NavigationLink(value: SettingsRoute.appearance) {
                LabeledContent {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(accent)
                            .frame(width: 10, height: 10)
                        Text(schemeSummary)
                            .font(.polar(.subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                } label: {
                    SettingsRowLabel(title: L10n.Settings.Section.appearance, systemImage: "paintbrush")
                }
            }
            .accessibilityIdentifier("settings.appearance")

            NavigationLink(value: SettingsRoute.browsing) {
                LabeledContent {
                    Text(startPageSummary)
                        .font(.polar(.subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(title: L10n.Settings.Section.browsing, systemImage: "safari")
                }
            }
            .accessibilityIdentifier("settings.browsing")

            NavigationLink(value: SettingsRoute.controller) {
                SettingsRowLabel(
                    title: PolarL10n.string("apple_settings.controllerAndGamepadTitle", defaultValue: "Controller & Gamepad"),
                    systemImage: "gamecontroller"
                )
            }
            .accessibilityIdentifier("settings.controller")
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.sectionInterfaceControls", defaultValue: "Interface & controls"))
        }
        .polarGroupedRow()
    }

    private var systemSection: some View {
        Section {
            NavigationLink(value: SettingsRoute.advanced) {
                SettingsRowLabel(
                    title: PolarL10n.string("apple_settings.advancedAndDiagnosticsTitle", defaultValue: "Advanced & Diagnostics"),
                    systemImage: "wrench.and.screwdriver"
                )
            }
            .accessibilityIdentifier("settings.advanced")

            NavigationLink(value: SettingsRoute.about) {
                LabeledContent {
                    Text(PolarL10n.format("apple_settings.shortVersionBadge", defaultValue: "v%1$@", appVersion))
                        .font(.polar(.subheadline).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                } label: {
                    SettingsRowLabel(
                        title: PolarL10n.string("apple_settings.aboutAndCreditsTitle", defaultValue: "About & Credits"),
                        systemImage: "info.circle"
                    )
                }
            }
            .accessibilityIdentifier("settings.about")
        } header: {
            PolarGroupedSectionHeader(L10n.Common.system)
        }
        .polarGroupedRow()
    }

    // MARK: - Destination Routing

    @ViewBuilder
    private func destinationView(for route: SettingsRoute) -> some View {
        switch route {
        case .account:
            AccountSettingsView(model: model)
        case .addons:
            AddonsSettingsView(model: model)
        case .playback:
            PlaybackSettingsView(model: model)
        case .subtitles:
            SubtitlesSettingsView(model: model)
        case .sources:
            SourcesSettingsView(model: model)
        case .anime:
            AnimeSettingsView(model: model)
        case .friends:
            FriendsView(model: model)
        case .trackers:
            TrackersSettingsView(model: model)
        case .services:
            ServicesSettingsView(model: model)
        case .notifications:
            NotificationsSettingsView(model: model)
        case .appearance:
            AppearanceSettingsView(model: model)
        case .browsing:
            BrowsingSettingsView(model: model)
        case .controller:
            ControllerSettingsView(model: model)
        case .advanced:
            AdvancedSettingsView(model: model)
        case .about:
            AboutCreditsView(appearancePreferences: model.appearancePreferences)
        }
    }

    private func pushRoute(_ route: SettingsRoute) {
        if navigationPath.last != route {
            navigationPath.append(route)
        }
    }

    private func consumePendingRoutes() {
        if model.pendingAddonURL != nil {
            pushRoute(.addons)
        } else if model.pendingTvCode != nil {
            pushRoute(.account)
        } else if let raw = model.pendingSettingsRoute {
            model.pendingSettingsRoute = nil
            if let route = SettingsRoute(routeString: raw) {
                pushRoute(route)
            }
        }
    }

    // MARK: - Summaries

    private var appVersion: String {
        Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.25.0"
    }

    private var shortIndexSource: String {
        let src = model.indexSource
        if src.localizedCaseInsensitiveContains("tmdb") { return "TMDB" }
        if src.localizedCaseInsensitiveContains("cinemeta") { return "Cinemeta" }
        return src
    }

    private var accountSubtitle: String {
        if !model.accountStatus.signedIn {
            return PolarL10n.string("apple_settings.syncMyListProgressProfiles", defaultValue: "Sync My List, progress and profiles")
        }
        if model.accountStatus.hasUnopenedSecrets {
            return PolarL10n.string("apple_settings.passphraseNeededSubtitle", defaultValue: "Passphrase needed to unlock synced items")
        }
        return model.accountStatus.email ?? PolarL10n.string("apple_settings.signedInFallback", defaultValue: "Signed in")
    }

    private var addonsSummary: String {
        let total = model.addons.count
        guard total > 0 else { return L10n.Common.none }
        let enabled = model.addons.filter { !$0.disabled }.count
        return enabled == total
            ? PolarL10n.shared.formatNumber(total)
            : PolarL10n.format("apple_settings.enabledOfTotal", defaultValue: "%1$lld of %2$lld", Int64(enabled), Int64(total))
    }

    private var subtitlesSummary: String {
        let lang = model.settings.subtitleLanguage
        return lang.isEmpty ? L10n.Common.off : SettingsLanguages.name(lang)
    }

    private var sourcesSummary: String {
        let maxRes = model.settings.maxResolution
        if maxRes == 0 {
            return model.settings.autoPickSource
                ? PolarL10n.string("apple_settings.autoSummary", defaultValue: "Auto")
                : PolarL10n.string("apple_settings.manualSummary", defaultValue: "Manual")
        }
        return maxRes >= 2160
            ? PolarL10n.string("apple_settings.max4kSummary", defaultValue: "4K max")
            : PolarL10n.format("apple_settings.maxResolutionPSummary", defaultValue: "%1$lldp max", Int64(maxRes))
    }

    private var schemeSummary: String {
        switch model.settings.colorScheme {
        case "light": PolarL10n.string("apple_settings.themeLight", defaultValue: "Light")
        case "system": L10n.Common.system
        default: PolarL10n.string("apple_settings.themeDark", defaultValue: "Dark")
        }
    }

    private var startPageSummary: String {
        switch model.settings.startPage {
        case "movies": L10n.Nav.movies
        case "series": L10n.Nav.series
        case "anime": L10n.Nav.anime
        case "library": L10n.Nav.library
        case "discover": L10n.Nav.discover
        default: L10n.Nav.home
        }
    }
}

/// Monochrome Settings row label with Polarity's `29pt` `r7` `fill3` + `ink` icon tile.
struct SettingsRowLabel: View {
    let title: String
    let systemImage: String

    var body: some View {
        HStack(spacing: 12) {
            PolarMonochromeIconTile(systemImage)
            Text(title)
                .font(.polar(.body))
                .foregroundStyle(PolarColors.ink)
        }
        .padding(.vertical, 1)
    }
}

// MARK: - Add-ons Settings

struct AddonsSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.openURL) private var openURL
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n

    private var manageSession: SettingsManageSession { .shared }
    @State private var guardianPrompt: GuardianPinPrompt?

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

    private var isRestricted: Bool {
        manageSession.isRestricted(model: model)
    }

    private var isUnlocked: Bool {
        manageSession.isUnlocked(for: model)
    }

    private var guardianProfile: AccountProfile? {
        manageSession.guardianProfile(for: model)
    }

    private var isHardBlockedByLimit: Bool {
        isRestricted && !isUnlocked && guardianProfile == nil
    }

    private var hasValidManifestURL: Bool {
        normalizedInputURL() != nil
    }

    private enum AddonGuardReason {
        case previewAndInstall
        case install(name: String)
        case remove(name: String)
        case reorder
        case refresh(name: String)
        case refreshAll
        case enable(name: String)
        case disable(name: String)
        case manage

        var switchProfileError: String {
            switch self {
            case .previewAndInstall:
                PolarL10n.string("apple_settings.addonsSwitchPreviewInstall", defaultValue: "Switch to an unrestricted profile to preview and install an add-on.")
            case let .install(name):
                PolarL10n.format("apple_settings.addonsSwitchInstallNamed", defaultValue: "Switch to an unrestricted profile to install %1$@.", name)
            case let .remove(name):
                PolarL10n.format("apple_settings.addonsSwitchRemoveNamed", defaultValue: "Switch to an unrestricted profile to remove %1$@.", name)
            case .reorder:
                PolarL10n.string("apple_settings.addonsSwitchReorder", defaultValue: "Switch to an unrestricted profile to reorder add-ons.")
            case let .refresh(name):
                PolarL10n.format("apple_settings.addonsSwitchRefreshNamed", defaultValue: "Switch to an unrestricted profile to refresh %1$@.", name)
            case .refreshAll:
                PolarL10n.string("apple_settings.addonsSwitchRefreshAll", defaultValue: "Switch to an unrestricted profile to refresh installed add-ons.")
            case let .enable(name):
                PolarL10n.format("apple_settings.addonsSwitchEnableNamed", defaultValue: "Switch to an unrestricted profile to enable %1$@.", name)
            case let .disable(name):
                PolarL10n.format("apple_settings.addonsSwitchDisableNamed", defaultValue: "Switch to an unrestricted profile to disable %1$@.", name)
            case .manage:
                PolarL10n.string("apple_settings.addonsSwitchManage", defaultValue: "Switch to an unrestricted profile to manage add-ons on this profile.")
            }
        }

        func guardianPinSubtitle(guardianName: String) -> String {
            switch self {
            case .previewAndInstall:
                PolarL10n.format("apple_settings.addonsPinPreviewInstall", defaultValue: "Enter %1$@'s 4-digit PIN to preview and install an add-on.", guardianName)
            case let .install(name):
                PolarL10n.format("apple_settings.addonsPinInstallNamed", defaultValue: "Enter %1$@'s 4-digit PIN to install %2$@.", guardianName, name)
            case let .remove(name):
                PolarL10n.format("apple_settings.addonsPinRemoveNamed", defaultValue: "Enter %1$@'s 4-digit PIN to remove %2$@.", guardianName, name)
            case .reorder:
                PolarL10n.format("apple_settings.addonsPinReorder", defaultValue: "Enter %1$@'s 4-digit PIN to reorder add-ons.", guardianName)
            case let .refresh(name):
                PolarL10n.format("apple_settings.addonsPinRefreshNamed", defaultValue: "Enter %1$@'s 4-digit PIN to refresh %2$@.", guardianName, name)
            case .refreshAll:
                PolarL10n.format("apple_settings.addonsPinRefreshAll", defaultValue: "Enter %1$@'s 4-digit PIN to refresh installed add-ons.", guardianName)
            case let .enable(name):
                PolarL10n.format("apple_settings.addonsPinEnableNamed", defaultValue: "Enter %1$@'s 4-digit PIN to enable %2$@.", guardianName, name)
            case let .disable(name):
                PolarL10n.format("apple_settings.addonsPinDisableNamed", defaultValue: "Enter %1$@'s 4-digit PIN to disable %2$@.", guardianName, name)
            case .manage:
                PolarL10n.format("apple_settings.addonsPinManage", defaultValue: "Enter %1$@'s 4-digit PIN to manage add-ons on this profile.", guardianName)
            }
        }
    }

    var body: some View {
        List {
            if isRestricted {
                manageGateNoticeSection
            }

            if model.accountStatus.signedIn && model.accountStatus.hasUnopenedSecrets {
                Section {
                    VStack(alignment: .leading, spacing: 10) {
                        PolarNoticeCard(
                            icon: "lock.trianglebadge.exclamationmark.fill",
                            title: PolarL10n.string("apple_settings.addonsLockedTitle", defaultValue: "Synced Add-ons Are Locked"),
                            message: PolarL10n.string("apple_settings.addonsLockedMessage", defaultValue: "Your account's add-ons are encrypted with a passphrase this device doesn't have yet. Unlock them in Account Settings before installing or syncing add-ons."),
                            tint: PolarColors.warning
                        )
                        NavigationLink {
                            AccountSettingsView(model: model)
                        } label: {
                            HStack {
                                Text(PolarL10n.string("apple_settings.unlockInAccountSettings", defaultValue: "Unlock in Account Settings"))
                                    .font(.polar(14, weight: .semibold, relativeTo: .subheadline))
                                    .foregroundStyle(PolarColors.ink)
                                Spacer()
                                Image(systemName: "chevron.forward")
                                    .font(.polar(12, weight: .semibold, relativeTo: .caption))
                                    .foregroundStyle(PolarColors.inkTertiary)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 12)
                            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            if let pendingLink = pendingDeepLinkURL, preview == nil {
                Section {
                    VStack(alignment: .leading, spacing: 10) {
                        PolarNoticeCard(
                            icon: "link.badge.plus",
                            title: PolarL10n.string("apple_settings.confirmExternalAddonLinkTitle", defaultValue: "Confirm External Add-on Link"),
                            message: PolarL10n.format(
                                "apple_settings.confirmExternalAddonLinkMessage",
                                defaultValue: "An external link asked to preview an add-on from %1$@. Review the address before connecting.",
                                URL(string: pendingLink)?.host ?? pendingLink
                            ),
                            tint: PolarColors.warning
                        )

                        Text(pendingLink)
                            .font(.system(.caption2, design: .monospaced))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(3)
                            .padding(.horizontal, 4)

                        HStack(spacing: 10) {
                            Button {
                                guardMutation(reason: .previewAndInstall) {
                                    pendingDeepLinkURL = nil
                                    manifestURL = pendingLink
                                    Task { await runPreview() }
                                }
                            } label: {
                                Label(PolarL10n.string("apple_settings.previewAddonAction", defaultValue: "Preview Add-on"), systemImage: "magnifyingglass")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                            .buttonStyle(AddonPrimaryPillButtonStyle())
                            .disabled(busy || isHardBlockedByLimit)

                            Button(PolarL10n.string("apple_settings.dismissAction", defaultValue: "Dismiss"), role: .cancel) {
                                pendingDeepLinkURL = nil
                                manifestURL = ""
                            }
                            .buttonStyle(PolarChipButtonStyle())
                            .disabled(busy)
                        }
                    }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            if let statusMessage {
                Section {
                    PolarNoticeCard(
                        icon: "checkmark.circle.fill",
                        message: statusMessage,
                        tint: PolarColors.good
                    )
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            if let errorMessage {
                Section {
                    PolarNoticeCard(
                        icon: "exclamationmark.triangle.fill",
                        message: errorMessage,
                        tint: PolarColors.danger
                    )
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            }

            Section {
                HStack(spacing: 8) {
                    TextField(PolarL10n.string("apple_settings.addonUrlPlaceholder", defaultValue: "Add-on URL"), text: $manifestURL)
                        .font(.polar(.body))
                        .foregroundStyle(PolarColors.ink)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                        .submitLabel(.go)
                        .disabled(busy || isHardBlockedByLimit)
                        .accessibilityIdentifier("addons.urlField")
                        .onSubmit {
                            guardMutation(reason: .previewAndInstall) {
                                Task { await runPreview() }
                            }
                        }

                    if !manifestURL.isEmpty {
                        Button {
                            manifestURL = ""
                            preview = nil
                            errorMessage = nil
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(PolarColors.inkTertiary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(PolarL10n.string("apple_settings.clearUrlAccessibility", defaultValue: "Clear URL"))
                    } else {
                        PolarPasteButton(title: PolarL10n.string("apple_settings.paste", defaultValue: "Paste")) {
                            if let pasted = UIPasteboard.general.string {
                                manifestURL = pasted.trimmingCharacters(in: .whitespacesAndNewlines)
                                errorMessage = nil
                            }
                        }
                        .disabled(busy || isHardBlockedByLimit)
                    }
                }
                .listRowSeparator(.hidden)

                let previewDisabled = busy || isHardBlockedByLimit || !hasValidManifestURL
                Button {
                    guardMutation(reason: .previewAndInstall) {
                        Task { await runPreview() }
                    }
                } label: {
                    HStack {
                        Spacer()
                        if busy && preview == nil {
                            ProgressView()
                                .tint(previewDisabled ? PolarColors.inkTertiary : PolarColors.pillInk)
                        } else {
                            Text(PolarL10n.string("apple_settings.previewAddonAction", defaultValue: "Preview Add-on"))
                        }
                        Spacer()
                    }
                }
                .buttonStyle(AddonPrimaryPillButtonStyle())
                .disabled(previewDisabled)
                .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))
                .listRowSeparator(.hidden)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.installFromUrlHeader", defaultValue: "Install from URL"))
            } footer: {
                Text(PolarL10n.string("apple_settings.installFromUrlFooter", defaultValue: "Polarity doesn't include add-ons. Install only add-ons you trust."))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()

            if let preview {
                Section {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(alignment: .top, spacing: 12) {
                            AddonLogoTile(addon: preview)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(preview.name)
                                    .font(.polar(16, weight: .semibold, relativeTo: .headline))
                                    .foregroundStyle(PolarColors.ink)
                                HStack(spacing: 6) {
                                    Text(PolarL10n.format("apple_settings.shortVersionBadge", defaultValue: "v%1$@", preview.version))
                                        .font(.system(.caption, design: .monospaced))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                    Text("·")
                                        .foregroundStyle(PolarColors.inkTertiary)
                                    Text(preview.id)
                                        .font(.system(.caption2, design: .monospaced))
                                        .foregroundStyle(PolarColors.inkTertiary)
                                        .lineLimit(1)
                                }
                                addonCapabilityChips(preview)
                            }
                        }

                        if let desc = preview.description, !desc.isEmpty {
                            Text(desc)
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }

                        if Self.linkLooksKeyed(preview.manifestUrl) && model.accountStatus.signedIn && model.accountStatus.secretsMode == .plain {
                            PolarNoticeCard(
                                icon: "key.fill",
                                message: PolarL10n.string("apple_settings.addonPreviewKeyedLinkWarning", defaultValue: "This link appears to include configuration or key data. Set a sync passphrase in Account Settings to encrypt it end-to-end."),
                                tint: PolarColors.warning
                            )
                        }
                    }
                    .padding(.vertical, 4)

                    Button {
                        guardMutation(reason: .install(name: preview.name)) {
                            Task { await confirmInstall(url: preview.manifestUrl) }
                        }
                    } label: {
                        HStack {
                            Spacer()
                            if busy {
                                ProgressView().tint(PolarColors.pillInk)
                            } else {
                                Label(
                                    PolarL10n.format("apple_settings.installNamedAddon", defaultValue: "Install %1$@", preview.name),
                                    systemImage: "plus.circle.fill"
                                )
                            }
                            Spacer()
                        }
                    }
                    .buttonStyle(AddonPrimaryPillButtonStyle())
                    .disabled(busy || isHardBlockedByLimit)
                    .listRowInsets(EdgeInsets(top: 8, leading: 16, bottom: 8, trailing: 16))

                    Button(L10n.Common.cancel, role: .cancel) {
                        self.preview = nil
                    }
                    .foregroundStyle(PolarColors.inkSecondary)
                    .disabled(busy)
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_settings.confirmInstallationHeader", defaultValue: "Confirm installation"))
                }
                .polarGroupedRow()
            }

            Section {
                if model.addons.isEmpty {
                    PolarEmptyState(
                        icon: "puzzlepiece.extension",
                        title: PolarL10n.string("apple_settings.noAddonsInstalledTitle", defaultValue: "No Add-ons Installed"),
                        message: PolarL10n.string("apple_settings.noAddonsInstalledMessage", defaultValue: "Paste an add-on URL above to install one."),
                        compact: true
                    )
                    .frame(maxWidth: .infinity)
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                } else {
                    ForEach(Array(model.addons.enumerated()), id: \.element.manifestUrl) { index, addon in
                        installedAddonRow(addon, index: index, total: model.addons.count)
                            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                                Button(role: .destructive) {
                                    guardMutation(reason: .remove(name: addon.name)) {
                                        pendingRemove = addon
                                    }
                                } label: {
                                    Label(L10n.Common.remove, systemImage: "trash")
                                }
                                .disabled(isHardBlockedByLimit)
                            }
                    }
                    .onMove { source, destination in
                        guard let from = source.first else { return }
                        let to = destination > from ? destination - 1 : destination
                        guard from != to else { return }
                        guardMutation(reason: .reorder) {
                            model.moveAddon(from: from, to: to)
                        }
                    }
                }
            } header: {
                PolarGroupedSectionHeader(
                    PolarL10n.format("apple_settings.installedCountHeader", defaultValue: "Installed (%1$lld)", Int64(model.addons.count))
                )
            } footer: {
                if !model.addons.isEmpty {
                    Text(
                        model.addons.count > 1
                            ? PolarL10n.string("apple_settings.installedAddonsMultiFooter", defaultValue: "Use Edit or long-press to reorder add-ons (equally good sources and subtitles list in this order). Pull down to refresh manifests.")
                            : PolarL10n.string("apple_settings.installedAddonsSingleFooter", defaultValue: "Tap an add-on for Configure, Refresh Manifest, or Copy Link. Pull down to refresh manifests.")
                    )
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .polarGroupedRow()
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(L10n.Settings.Section.addons)
        .refreshable {
            await refreshAllAddons()
        }
        .toolbar {
            if model.addons.count > 1 && (!isRestricted || isUnlocked) {
                ToolbarItem(placement: .topBarTrailing) {
                    EditButton()
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .confirmationDialog(
            PolarL10n.format(
                "apple_settings.removeAddonConfirmTitle",
                defaultValue: "Remove %1$@?",
                pendingRemove?.name ?? PolarL10n.string("apple_settings.addonFallbackName", defaultValue: "Add-on")
            ),
            isPresented: Binding(
                get: { pendingRemove != nil },
                set: { if !$0 { pendingRemove = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_settings.removeAddonAction", defaultValue: "Remove Add-on"), role: .destructive) {
                if let target = pendingRemove {
                    pendingRemove = nil
                    Task { await removeAddon(target) }
                }
            }
            Button(L10n.Common.cancel, role: .cancel) { pendingRemove = nil }
        } message: {
            Text(PolarL10n.string("apple_settings.removeAddonConfirmMessage", defaultValue: "This add-on will be removed from this profile. You can reinstall it later from its manifest URL."))
        }
        .sheet(item: $guardianPrompt) { prompt in
            ProfilePinEntrySheet(
                profile: prompt.guardian,
                model: model,
                title: PolarL10n.string("apple_settings.guardianPinTitle", defaultValue: "Guardian PIN"),
                subtitle: prompt.subtitle
            ) { _ in
                if let activeId = model.activeProfile?.id {
                    manageSession.grant(for: activeId, guardianName: prompt.guardian.name)
                }
                let action = prompt.onAuthorized
                guardianPrompt = nil
                action()
            }
            .polarPreferences(model.appearancePreferences)
            .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
            .tint(PolarColors.ink)
        }
        .onAppear {
            consumePendingAddonDeepLink()
        }
        .onChange(of: model.pendingAddonURL) { _, _ in
            consumePendingAddonDeepLink()
        }
        .onChange(of: model.accountStatus.activeProfileId) { _, _ in
            manageSession.revoke()
        }
    }

    // MARK: - ManageGate Banner & Guard

    private var manageGateNoticeSection: some View {
        Section {
            if isUnlocked {
                PolarNoticeCard(
                    icon: "lock.open.fill",
                    title: PolarL10n.string("apple_settings.unlockedForManagementTitle", defaultValue: "Unlocked for Management"),
                    message: PolarL10n.format(
                        "apple_settings.unlockedForManagementMessage",
                        defaultValue: "Temporarily unlocked by %1$@ for this restricted profile.",
                        manageSession.unlockedByName ?? PolarL10n.string("apple_settings.guardianFallbackName", defaultValue: "Guardian")
                    ),
                    tint: PolarColors.good
                ) {
                    Button(PolarL10n.string("apple_settings.lockAction", defaultValue: "Lock")) {
                        manageSession.revoke()
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(PolarColors.fill3, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
            } else if let guardian = guardianProfile {
                PolarNoticeCard(
                    icon: "lock.shield.fill",
                    title: PolarL10n.string("apple_settings.viewingLimitActive", defaultValue: "Viewing Limit Active"),
                    message: PolarL10n.format(
                        "apple_settings.addonsGuardianNoticeMessage",
                        defaultValue: "Enter %1$@'s PIN to install, change, reorder, or remove add-ons.",
                        guardian.name
                    ),
                    tint: PolarColors.warning
                ) {
                    Button(PolarL10n.string("apple_settings.unlockAction", defaultValue: "Unlock")) {
                        promptGuardianPin(reason: .manage) {}
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.pillInk)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(PolarColors.pillLight, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
            } else {
                PolarNoticeCard(
                    icon: "lock.shield.fill",
                    title: PolarL10n.string("apple_settings.viewingLimitActive", defaultValue: "Viewing Limit Active"),
                    message: PolarL10n.string("apple_settings.addonsRestrictedNoGuardianMessage", defaultValue: "This profile has a viewing limit. Switch to an unrestricted profile to manage add-ons."),
                    tint: PolarColors.warning
                ) {
                    Button(PolarL10n.string("apple_settings.switchAction", defaultValue: "Switch")) {
                        model.showingProfileSwitcher = true
                    }
                    .font(.polar(.caption, weight: .semibold))
                    .foregroundStyle(PolarColors.pillInk)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .background(PolarColors.pillLight, in: Capsule())
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .buttonStyle(.plain)
                }
            }
        }
        .listRowBackground(Color.clear)
        .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
        .listRowSeparator(.hidden)
    }

    private func guardMutation(reason: AddonGuardReason, action: @escaping @MainActor () -> Void) {
        guard isRestricted else {
            action()
            return
        }
        if isUnlocked {
            action()
            return
        }
        promptGuardianPin(reason: reason, onAuthorized: action)
    }

    private func promptGuardianPin(reason: AddonGuardReason, onAuthorized: @escaping @MainActor () -> Void) {
        guard let guardian = guardianProfile else {
            errorMessage = reason.switchProfileError
            return
        }
        guardianPrompt = GuardianPinPrompt(
            guardian: guardian,
            subtitle: reason.guardianPinSubtitle(guardianName: guardian.name),
            onAuthorized: onAuthorized
        )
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

    // MARK: - Installed Row

    @ViewBuilder
    private func installedAddonRow(_ addon: InstalledAddonInfo, index: Int, total: Int) -> some View {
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
        let canMoveUp = index > 0
        let canMoveDown = index < total - 1

        DisclosureGroup(isExpanded: isExpanded) {
            VStack(alignment: .leading, spacing: 10) {
                if let desc = addon.description, !desc.isEmpty {
                    Text(desc)
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }

                if let host = URL(string: addon.manifestUrl)?.host {
                    Label(host, systemImage: "globe")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                }

                if hasKey {
                    PolarNoticeCard(
                        icon: "key.fill",
                        message: model.accountStatus.signedIn && model.accountStatus.secretsMode == .plain
                            ? PolarL10n.string("apple_settings.addonKeyedLinkPlainWarning", defaultValue: "This link contains configuration or key data. Set a sync passphrase in Account Settings to encrypt it end-to-end.")
                            : PolarL10n.string("apple_settings.addonKeyedLinkPrivateWarning", defaultValue: "This link contains configuration or key data — keep it private."),
                        tint: PolarColors.warning
                    )
                }

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        if let configURL = Self.configureURL(for: addon.manifestUrl) {
                            Button {
                                openURL(configURL)
                            } label: {
                                Label(PolarL10n.string("apple_settings.configureAction", defaultValue: "Configure"), systemImage: "slider.horizontal.3")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                            .buttonStyle(AddonActionPillStyle())
                        }

                        Button {
                            guardMutation(reason: .refresh(name: addon.name)) {
                                Task { await refreshManifest(addon) }
                            }
                        } label: {
                            if refreshingURL == addon.manifestUrl {
                                PolarSpinner(controlSize: .mini)
                            } else {
                                Label(PolarL10n.string("apple_settings.refreshAction", defaultValue: "Refresh"), systemImage: "arrow.clockwise")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                        }
                        .buttonStyle(AddonActionPillStyle())
                        .disabled(refreshingURL != nil || busy || isHardBlockedByLimit)

                        Button {
                            UIPasteboard.general.string = addon.manifestUrl
                            copiedURL = addon.manifestUrl
                            Task {
                                try? await Task.sleep(for: .seconds(1.8))
                                if copiedURL == addon.manifestUrl { copiedURL = nil }
                            }
                        } label: {
                            Label(
                                copiedURL == addon.manifestUrl
                                    ? L10n.Common.copied
                                    : PolarL10n.string("apple_settings.copyLinkAction", defaultValue: "Copy Link"),
                                systemImage: copiedURL == addon.manifestUrl ? "checkmark" : "link"
                            )
                            .font(.polar(.caption, weight: .semibold))
                        }
                        .buttonStyle(AddonActionPillStyle())

                        if canMoveUp {
                            Button {
                                guardMutation(reason: .reorder) {
                                    model.moveAddon(from: index, to: index - 1)
                                }
                            } label: {
                                Label(PolarL10n.string("apple_settings.moveUpAction", defaultValue: "Move Up"), systemImage: "arrow.up")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                            .buttonStyle(AddonActionPillStyle())
                            .disabled(isHardBlockedByLimit)
                        }

                        if canMoveDown {
                            Button {
                                guardMutation(reason: .reorder) {
                                    model.moveAddon(from: index, to: index + 1)
                                }
                            } label: {
                                Label(PolarL10n.string("apple_settings.moveDownAction", defaultValue: "Move Down"), systemImage: "arrow.down")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                            .buttonStyle(AddonActionPillStyle())
                            .disabled(isHardBlockedByLimit)
                        }

                        Button(role: .destructive) {
                            guardMutation(reason: .remove(name: addon.name)) {
                                pendingRemove = addon
                            }
                        } label: {
                            Label(L10n.Common.remove, systemImage: "trash")
                                .font(.polar(.caption, weight: .semibold))
                        }
                        .buttonStyle(AddonActionPillStyle(destructive: true))
                        .disabled(isHardBlockedByLimit)
                    }
                }
            }
            .padding(.vertical, 6)
        } label: {
            HStack(alignment: .center, spacing: 10) {
                AddonLogoTile(addon: addon)

                VStack(alignment: .leading, spacing: 5) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        Text(addon.name)
                            .font(.polar(16, weight: .semibold, relativeTo: .headline))
                            .foregroundStyle(addon.disabled ? PolarColors.inkSecondary : PolarColors.ink)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .layoutPriority(1)

                        Text(PolarL10n.format("apple_settings.shortVersionBadge", defaultValue: "v%1$@", addon.version))
                            .font(.system(.caption, design: .monospaced).weight(.medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                            .truncationMode(.tail)

                        if hasKey {
                            Image(systemName: "key.fill")
                                .font(.polar(10, weight: .semibold, relativeTo: .caption2))
                                .foregroundStyle(PolarColors.warning)
                                .accessibilityLabel(PolarL10n.string("apple_settings.containsKeyAccessibility", defaultValue: "Contains key"))
                        }
                    }

                    addonCapabilityChips(addon)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .layoutPriority(1)

                Toggle("", isOn: Binding(
                    get: { !addon.disabled },
                    set: { enabled in
                        guardMutation(reason: enabled ? .enable(name: addon.name) : .disable(name: addon.name)) {
                            Task { await setAddonEnabled(addon, enabled: enabled) }
                        }
                    }
                ))
                .labelsHidden()
                .fixedSize()
                .tint(accent)
                .disabled(isHardBlockedByLimit)
                .accessibilityLabel(PolarL10n.format("apple_settings.enableNamedAddonAccessibility", defaultValue: "Enable %1$@", addon.name))
            }
            .padding(.vertical, 3)
        }
        .contextMenu {
            if canMoveUp {
                Button {
                    guardMutation(reason: .reorder) {
                        model.moveAddon(from: index, to: index - 1)
                    }
                } label: {
                    Label(PolarL10n.string("apple_settings.moveUpAction", defaultValue: "Move Up"), systemImage: "arrow.up")
                }
                .disabled(isHardBlockedByLimit)
            }
            if canMoveDown {
                Button {
                    guardMutation(reason: .reorder) {
                        model.moveAddon(from: index, to: index + 1)
                    }
                } label: {
                    Label(PolarL10n.string("apple_settings.moveDownAction", defaultValue: "Move Down"), systemImage: "arrow.down")
                }
                .disabled(isHardBlockedByLimit)
            }
            Button {
                guardMutation(reason: .refresh(name: addon.name)) {
                    Task { await refreshManifest(addon) }
                }
            } label: {
                Label(PolarL10n.string("apple_settings.refreshManifestAction", defaultValue: "Refresh Manifest"), systemImage: "arrow.clockwise")
            }
            .disabled(refreshingURL != nil || busy || isHardBlockedByLimit)
            if let configURL = Self.configureURL(for: addon.manifestUrl) {
                Button {
                    openURL(configURL)
                } label: {
                    Label(PolarL10n.string("apple_settings.configureAction", defaultValue: "Configure"), systemImage: "slider.horizontal.3")
                }
            }
            Button {
                UIPasteboard.general.string = addon.manifestUrl
            } label: {
                Label(PolarL10n.string("apple_settings.copyLinkAction", defaultValue: "Copy Link"), systemImage: "link")
            }
            Divider()
            Button(role: .destructive) {
                guardMutation(reason: .remove(name: addon.name)) {
                    pendingRemove = addon
                }
            } label: {
                Label(PolarL10n.string("apple_settings.removeAddonAction", defaultValue: "Remove Add-on"), systemImage: "trash")
            }
            .disabled(isHardBlockedByLimit)
        }
        .accessibilityAction(named: PolarL10n.string("apple_settings.moveUpAction", defaultValue: "Move Up")) {
            guard canMoveUp, !isHardBlockedByLimit else { return }
            guardMutation(reason: .reorder) {
                model.moveAddon(from: index, to: index - 1)
            }
        }
        .accessibilityAction(named: PolarL10n.string("apple_settings.moveDownAction", defaultValue: "Move Down")) {
            guard canMoveDown, !isHardBlockedByLimit else { return }
            guardMutation(reason: .reorder) {
                model.moveAddon(from: index, to: index + 1)
            }
        }
    }

    @ViewBuilder
    private func addonCapabilityChips(_ addon: InstalledAddonInfo) -> some View {
        let chips = capabilityLabels(for: addon)
        FlowLayout(spacing: 5) {
            ForEach(chips, id: \.self) { label in
                Text(label)
                    .font(.polar(11, weight: .medium, relativeTo: .caption2).monospacedDigit())
                    .foregroundStyle(addon.disabled ? PolarColors.inkTertiary : PolarColors.inkSecondary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2.5)
                    .background(
                        PolarColors.fill2,
                        in: RoundedRectangle(cornerRadius: 6, style: .continuous)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                    )
            }
            if addon.disabled {
                Text(PolarL10n.string("apple_settings.disabledLabel", defaultValue: "Disabled"))
                    .font(.polar(11, weight: .medium, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.inkTertiary)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
            }
        }
    }

    private func capabilityLabels(for addon: InstalledAddonInfo) -> [String] {
        var labels: [String] = []
        if addon.catalogCount > 0 {
            labels.append(
                PolarL10n.format(
                    "apple_settings.addonCatalogCount",
                    defaultValue: addon.catalogCount == 1 ? "%1$lld Catalog" : "%1$lld Catalogs",
                    Int64(addon.catalogCount)
                )
            )
        }
        if addon.servesStreams {
            labels.append(PolarL10n.string("apple_settings.addonCapabilityStreams", defaultValue: "Streams"))
        }
        if addon.servesSubtitles {
            labels.append(L10n.Player.subtitles)
        }
        if labels.isEmpty {
            labels.append(PolarL10n.string("apple_settings.addonCapabilityMeta", defaultValue: "Meta"))
        }
        return labels
    }

    // MARK: - Actions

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
            errorMessage = PolarL10n.string("apple_settings.enterValidAddonUrl", defaultValue: "Enter a valid add-on manifest URL.")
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
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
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
            statusMessage = PolarL10n.format("apple_settings.installedAddonNotice", defaultValue: "Installed %1$@.", installed.name)
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }

    private func setAddonEnabled(_ addon: InstalledAddonInfo, enabled: Bool) async {
        errorMessage = nil
        if let err = await model.setAddonDisabledAsync(addon.manifestUrl, disabled: !enabled) {
            errorMessage = err
        }
    }

    private func removeAddon(_ addon: InstalledAddonInfo) async {
        errorMessage = nil
        statusMessage = nil
        if let err = await model.removeAddonAsync(addon.manifestUrl) {
            errorMessage = err
        } else {
            expandedURLs.remove(addon.manifestUrl)
            statusMessage = PolarL10n.format("apple_settings.removedAddonNotice", defaultValue: "Removed %1$@.", addon.name)
        }
    }

    private func refreshManifest(_ addon: InstalledAddonInfo) async {
        refreshingURL = addon.manifestUrl
        errorMessage = nil
        statusMessage = nil
        do {
            let updated = try await model.refreshAddon(manifestUrl: addon.manifestUrl)
            statusMessage = PolarL10n.format("apple_settings.refreshedAddonNotice", defaultValue: "Refreshed %1$@ (v%2$@).", updated.name, updated.version)
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        refreshingURL = nil
    }

    private func refreshAllAddons() async {
        guard !model.addons.isEmpty else { return }
        if isRestricted && !isUnlocked {
            promptGuardianPin(reason: .refreshAll) {
                Task { await refreshAllAddons() }
            }
            return
        }
        errorMessage = nil
        statusMessage = nil
        let targets = model.addons
        var refreshedCount = 0
        var lastErr: String?
        for addon in targets {
            guard !Task.isCancelled else { break }
            refreshingURL = addon.manifestUrl
            do {
                _ = try await model.refreshAddon(manifestUrl: addon.manifestUrl)
                refreshedCount += 1
            } catch {
                lastErr = CoreDiagnostics.redact(error.localizedDescription)
            }
        }
        refreshingURL = nil
        if let lastErr, refreshedCount == 0 {
            errorMessage = lastErr
        } else if refreshedCount > 0 {
            statusMessage = PolarL10n.format(
                "apple_settings.refreshedAddonsCount",
                defaultValue: refreshedCount == 1
                    ? "Refreshed %1$lld add-on manifest."
                    : "Refreshed %1$lld add-on manifests.",
                Int64(refreshedCount)
            )
        }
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

/// `40×40pt` `r10` add-on identity tile matching desktop `AddonsPage.tsx`: loads `addon.logo` then
/// `<origin>/favicon.ico` via `ImagePipeline.shared`, falling back to a monogram or puzzle icon.
private struct AddonLogoTile: View {
    private static let logoMaxPixelSize = 160

    let addon: InstalledAddonInfo
    private let candidateURLs: [String]

    @Environment(\.motionReduced) private var reduceMotion
    @State private var image: UIImage?
    @State private var loadedURL: String?

    init(addon: InstalledAddonInfo) {
        self.addon = addon
        let candidates = Self.resolveCandidateURLs(for: addon)
        self.candidateURLs = candidates

        for candidate in candidates where !ImagePipeline.shared.isKnownMissing(candidate) {
            if let cached = ImagePipeline.shared.cachedImageNow(for: candidate, sizes: [Self.logoMaxPixelSize]),
               cached.size.width > 0, cached.size.height > 0 {
                _image = State(initialValue: cached)
                _loadedURL = State(initialValue: candidate)
                break
            }
        }
    }

    private var taskKey: String {
        candidateURLs.joined(separator: "|")
    }

    private var monogram: String? {
        let words = addon.name
            .split(whereSeparator: { $0.isWhitespace || $0 == "-" || $0 == "_" })
            .map(String.init)
            .filter { !$0.isEmpty }
        guard !words.isEmpty else { return nil }
        if words.count >= 2, let a = words[0].first, let b = words[1].first {
            return "\(a)\(b)".uppercased()
        }
        return String(words[0].prefix(2)).uppercased()
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let displayedImage: UIImage? = {
            guard let loadedURL, candidateURLs.contains(loadedURL) else { return nil }
            return image
        }()

        ZStack {
            shape.fill(PolarColors.fill3)
            if let displayedImage {
                Image(uiImage: displayedImage)
                    .resizable()
                    .interpolation(.high)
                    .scaledToFit()
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .padding(4)
                    .opacity(addon.disabled ? 0.55 : 1.0)
                    .transition(reduceMotion ? .identity : .opacity)
            } else if let monogram {
                Text(monogram)
                    .font(.polar(14, weight: .bold, relativeTo: .subheadline))
                    .foregroundStyle(addon.disabled ? PolarColors.inkTertiary : PolarColors.ink)
            } else {
                Image(systemName: "puzzlepiece.extension")
                    .font(.polar(18, weight: .medium, relativeTo: .body))
                    .foregroundStyle(addon.disabled ? PolarColors.inkTertiary : PolarColors.ink)
            }
        }
        .frame(width: 40, height: 40)
        .clipShape(shape)
        .overlay(shape.strokeBorder(PolarColors.hairline, lineWidth: 0.75))
        .accessibilityHidden(true)
        .task(id: taskKey) {
            await loadLogo()
        }
    }

    @MainActor
    private func loadLogo() async {
        let candidates = candidateURLs
        guard !candidates.isEmpty else {
            image = nil
            loadedURL = nil
            return
        }

        let preferred = candidates.first { !ImagePipeline.shared.isKnownMissing($0) } ?? candidates[0]
        if loadedURL == preferred, image != nil {
            return
        }

        if let loadedURL, !candidates.contains(loadedURL) {
            self.image = nil
            self.loadedURL = nil
        }

        for candidate in candidates {
            if ImagePipeline.shared.isKnownMissing(candidate) {
                continue
            }
            if let cached = ImagePipeline.shared.cachedImageNow(for: candidate, sizes: [Self.logoMaxPixelSize]),
               cached.size.width > 0, cached.size.height > 0 {
                guard !Task.isCancelled else { return }
                image = cached
                loadedURL = candidate
                return
            }
            let loaded = await ImagePipeline.shared.load(urlString: candidate, maxPixelSize: Self.logoMaxPixelSize)
            guard !Task.isCancelled else { return }
            if let loaded, loaded.size.width > 0, loaded.size.height > 0 {
                if reduceMotion {
                    image = loaded
                    loadedURL = candidate
                } else {
                    withAnimation(PolarMotion.imageFade) {
                        image = loaded
                        loadedURL = candidate
                    }
                }
                return
            }
        }

        if !Task.isCancelled {
            image = nil
            loadedURL = nil
        }
    }

    private static func resolveCandidateURLs(for addon: InstalledAddonInfo) -> [String] {
        var result: [String] = []
        if let logoURL = validHTTPURLString(addon.logo) {
            result.append(logoURL)
        }
        if let faviconURL = originFaviconURLString(for: addon.manifestUrl),
           !result.contains(faviconURL) {
            result.append(faviconURL)
        }
        return result
    }

    private static func validHTTPURLString(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              var comps = URLComponents(string: trimmed),
              let scheme = comps.scheme?.lowercased(),
              scheme == "https" || scheme == "http",
              let host = comps.host, !host.isEmpty else {
            return nil
        }
        comps.scheme = scheme
        guard let url = comps.url else { return nil }
        if url.pathExtension.lowercased() == "svg" {
            return nil
        }
        return url.absoluteString
    }

    private static func originFaviconURLString(for manifestUrl: String) -> String? {
        let trimmed = manifestUrl.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty,
              let comps = URLComponents(string: trimmed),
              let scheme = comps.scheme?.lowercased(),
              scheme == "https" || scheme == "http",
              let host = comps.host, !host.isEmpty else {
            return nil
        }
        var origin = URLComponents()
        origin.scheme = scheme
        origin.host = host
        if let port = comps.port,
           !((scheme == "https" && port == 443) || (scheme == "http" && port == 80)) {
            origin.port = port
        }
        origin.path = "/favicon.ico"
        return origin.url?.absoluteString
    }
}

/// Primary pill button style for Add-ons with clean disabled surface contrast (`PolarColors.fill3` + `PolarColors.inkTertiary`).
private struct AddonPrimaryPillButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.motionReduced) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.polar(.subheadline, weight: .semibold))
            .foregroundStyle(isEnabled ? PolarColors.pillInk : PolarColors.inkTertiary)
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .frame(minHeight: 44)
            .background(isEnabled ? PolarColors.pillLight : PolarColors.fill3, in: Capsule())
            .scaleEffect(isEnabled && !reduceMotion && configuration.isPressed ? 0.97 : 1.0)
            .opacity(isEnabled && configuration.isPressed ? 0.88 : 1.0)
            .animation(reduceMotion ? nil : .spring(duration: 0.18, bounce: 0), value: configuration.isPressed)
    }
}

/// Compact monochrome pill button style for expanded Add-on actions.
private struct AddonActionPillStyle: ButtonStyle {
    var destructive: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(destructive ? PolarColors.danger : PolarColors.ink)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(minHeight: 36)
            .background(
                destructive ? PolarColors.danger.opacity(0.14) : PolarColors.fill3,
                in: Capsule()
            )
            .overlay(
                Capsule().strokeBorder(
                    destructive ? PolarColors.danger.opacity(0.26) : PolarColors.hairline,
                    lineWidth: 0.75
                )
            )
            .frame(minHeight: 44)
            .contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.75 : 1.0)
    }
}
