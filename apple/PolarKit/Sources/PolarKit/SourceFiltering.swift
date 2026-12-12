import Foundation
import PolarFFI

/// Filtering and sorting a title's sources (`src/lib/playback/sources.ts`), on what the core's ranker read off
/// each one (`ScoredSourceItem.quality`): the resolution, the audio language, where the file came from, its
/// size, and features (Dolby Vision, HDR, Remux, Atmos…) that narrow the list one by one. The core's order is
/// Best Match; the other sorts reorder what it sent.
public struct SourceFilterState: Sendable, Equatable {
    public enum ResolutionFilter: String, CaseIterable, Sendable, Identifiable {
        case all = "All"
        case uhd = "4K"
        case fhd = "1080p"
        case hd = "720p"
        case other = "SD"

        public var id: String { rawValue }

        /// Localized display label (keeps technical resolution badges verbatim).
        public var localizedLabel: String {
            switch self {
            case .all:
                return PolarL10n.string("apple_detail.filterAll", defaultValue: "All")
            case .uhd, .fhd, .hd, .other:
                return rawValue
            }
        }
    }

    public enum Sort: String, CaseIterable, Sendable, Identifiable {
        case best = "Best Match"
        case quality = "Highest Quality"
        case sizeDesc = "Largest File"
        case sizeAsc = "Smallest File"

        public var id: String { rawValue }

        /// Localized display label for the sort mode.
        public var localizedLabel: String {
            switch self {
            case .best:
                return PolarL10n.string("apple_detail.sourceSortBestMatch", defaultValue: "Best Match")
            case .quality:
                return PolarL10n.string("apple_detail.sourceSortHighestQuality", defaultValue: "Highest Quality")
            case .sizeDesc:
                return PolarL10n.string("apple_detail.sourceSortLargestFile", defaultValue: "Largest File")
            case .sizeAsc:
                return PolarL10n.string("apple_detail.sourceSortSmallestFile", defaultValue: "Smallest File")
            }
        }
    }

    /// A size range in GB, inclusive; sources of unknown size always pass.
    public struct SizeRange: Sendable, Equatable, Hashable {
        public let low: Double
        public let high: Double
        public let label: String

        /// Localized display label for standard size presets.
        public var localizedLabel: String {
            switch (low, high) {
            case (0, 2):
                return PolarL10n.string("apple_detail.sourceSizeUnder2GB", defaultValue: "Under 2 GB")
            case (2, 8):
                return PolarL10n.string("apple_detail.sourceSize2To8GB", defaultValue: "2–8 GB")
            case (8, 20):
                return PolarL10n.string("apple_detail.sourceSize8To20GB", defaultValue: "8–20 GB")
            case (20, 10_000):
                return PolarL10n.string("apple_detail.sourceSizeOver20GB", defaultValue: "Over 20 GB")
            default:
                return label
            }
        }
    }

    public static let sizePresets: [SizeRange] = [
        SizeRange(low: 0, high: 2, label: "Under 2 GB"),
        SizeRange(low: 2, high: 8, label: "2–8 GB"),
        SizeRange(low: 8, high: 20, label: "8–20 GB"),
        SizeRange(low: 20, high: 10_000, label: "Over 20 GB"),
    ]

    public var resolution: ResolutionFilter = .all
    public var addon: String?
    public var language: String?
    /// The release's origin (`quality.source`).
    public var origin: String?
    public var size: SizeRange?
    public var tags: Set<String> = []
    public var sort: Sort = .best
    /// Leave out files naming another episode.
    public var exactEpisode = false
    /// Settings → Sources → Filters Hide Other Sources: off, the language, source, size and feature filters
    /// sort what matches first instead of hiding the rest (quality, add-on and episode always narrow).
    public var hideNonMatching = true

    /// The sort a stored `sourceSort` setting names (the other apps' values).
    public static func sort(fromSetting value: String) -> Sort {
        switch value {
        case "quality": return .quality
        case "sizeDesc": return .sizeDesc
        case "sizeAsc": return .sizeAsc
        default: return .best
        }
    }

    public init() {}

    /// Builds the default filter state from user settings (`sources.ts::defaultFilter`), honoring
    /// `animeAudioLanguage` (when `isAnime == true`) or `audioLanguage` (when non-English and present
    /// in non-`otherEpisode` items) and `sourceAutoTags` only while at least one source remains playable.
    public static func defaultFilter(
        for items: [ScoredSourceItem],
        settings: PolarSettingsDocument,
        isAnime: Bool = false
    ) -> SourceFilterState {
        var state = SourceFilterState()
        state.sort = sort(fromSetting: settings.sourceSort)
        state.hideNonMatching = settings.sourceFiltersHide
        let candidates = items.filter { !$0.source.otherEpisode }
        guard !candidates.isEmpty else { return state }

        var remaining = candidates
        let rawAudio: String
        if isAnime {
            let animePref = settings.animeAudioLanguage.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if animePref == "same" {
                rawAudio = settings.audioLanguage.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            } else {
                rawAudio = animePref
            }
        } else {
            rawAudio = settings.audioLanguage.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        }
        let effectiveAudio: String
        if rawAudio.isEmpty || rawAudio == "same" {
            effectiveAudio = ""
        } else if rawAudio == "original" {
            effectiveAudio = isAnime ? "ja" : ""
        } else {
            effectiveAudio = rawAudio.replacingOccurrences(of: "_", with: "-")
        }
        let prefBase = effectiveAudio.isEmpty ? "" : PlayerPreferences.base(effectiveAudio)
        if !prefBase.isEmpty && prefBase != "en" {
            var exactMatch: String?
            var bareBaseMatch: String?
            var fallbackMatch: String?
            outer: for item in candidates {
                for lang in item.quality.languages {
                    let normalized = lang.trimmingCharacters(in: .whitespacesAndNewlines)
                        .lowercased()
                        .replacingOccurrences(of: "_", with: "-")
                    guard !normalized.isEmpty else { continue }
                    if normalized == effectiveAudio {
                        exactMatch = lang
                        break outer
                    }
                    if bareBaseMatch == nil && normalized == prefBase {
                        bareBaseMatch = lang
                    } else if fallbackMatch == nil && PlayerPreferences.base(normalized) == prefBase {
                        fallbackMatch = lang
                    }
                }
            }
            if let langKey = exactMatch ?? bareBaseMatch ?? fallbackMatch {
                let matched = candidates.filter { item in
                    let langs = languagesOf(item.quality)
                    return langs.contains(langKey) || (langKey != "multi" && langs.contains("multi"))
                }
                if !matched.isEmpty {
                    state.language = langKey
                    remaining = matched
                }
            }
        }

        var keptTags: Set<String> = []
        for rawTag in settings.sourceAutoTags {
            let tag = rawTag.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            guard !tag.isEmpty else { continue }
            let next = remaining.filter { Set(tagsOf($0.quality)).contains(tag) }
            if !next.isEmpty {
                keptTags.insert(tag)
                remaining = next
            }
        }
        state.tags = keptTags
        return state
    }

    /// Something besides the picture narrows the list (what the Filters button counts).
    public var secondaryCount: Int {
        (language != nil ? 1 : 0) + (origin != nil ? 1 : 0) + (size != nil ? 1 : 0) + tags.count
            + (sort != .best ? 1 : 0) + (exactEpisode ? 1 : 0)
    }

    public var isActive: Bool {
        resolution != .all || addon != nil || secondaryCount > 0
    }

    // MARK: Matching

    public enum Facet { case resolution, addon, language, origin, size, tags }

    public static func resolutionOf(_ q: SourceQualityInfo) -> ResolutionFilter {
        switch q.resolution {
        case 2160: return .uhd
        case 1080, 1440: return .fhd
        case 720: return .hd
        default: return .other
        }
    }

    public static func languagesOf(_ q: SourceQualityInfo) -> [String] {
        q.languages.isEmpty ? ["en"] : q.languages
    }

    /// Whether `item` passes every filter but `except` (so a facet's counts say what picking it would give).
    public func matches(_ item: ScoredSourceItem, except: Facet? = nil) -> Bool {
        let q = item.quality
        if exactEpisode && item.source.otherEpisode { return false }
        if except != .resolution, resolution != .all, Self.resolutionOf(q) != resolution { return false }
        if except != .addon, let addon, item.source.addon != addon { return false }
        if except != .language, let language {
            let langs = Self.languagesOf(q)
            if !langs.contains(language) && !(language != "multi" && langs.contains("multi")) { return false }
        }
        if except != .origin, let origin, q.source != origin { return false }
        if except != .size, let size, let bytes = q.sizeBytes {
            let gb = Double(bytes) / 1e9
            if gb < size.low - 0.05 || gb > size.high + 0.05 { return false }
        }
        if except != .tags, !tags.isEmpty {
            let has = Set(Self.tagsOf(q))
            if !tags.isSubset(of: has) { return false }
        }
        return true
    }

    /// Matches the narrowing filters (quality, add-on, episode) but not the soft ones.
    private func matchesStrict(_ item: ScoredSourceItem) -> Bool {
        var strict = self
        strict.language = nil
        strict.origin = nil
        strict.size = nil
        strict.tags = []
        return strict.matches(item)
    }

    public func apply(to items: [ScoredSourceItem]) -> [ScoredSourceItem] {
        let kept: [ScoredSourceItem]
        if hideNonMatching {
            kept = items.filter { matches($0) }
        } else {
            let pool = items.filter { matchesStrict($0) }
            let exact = pool.filter { !$0.source.otherEpisode }
            let other = pool.filter { $0.source.otherEpisode }
            return sortedKeepingOrder(exact.filter { matches($0) })
                + sortedKeepingOrder(exact.filter { !matches($0) })
                + sortedKeepingOrder(other.filter { matches($0) })
                + sortedKeepingOrder(other.filter { !matches($0) })
        }
        let exact = kept.filter { !$0.source.otherEpisode }
        let other = kept.filter { $0.source.otherEpisode }
        return sortedKeepingOrder(exact) + sortedKeepingOrder(other)
    }

    private func sortedKeepingOrder(_ kept: [ScoredSourceItem]) -> [ScoredSourceItem] {
        func res(_ i: ScoredSourceItem) -> Int { Int(i.quality.resolution ?? 0) }
        func size(_ i: ScoredSourceItem) -> UInt64 { i.quality.sizeBytes ?? 0 }
        switch sort {
        case .best:
            return kept
        case .quality:
            return kept.enumerated().sorted { a, b in
                (res(a.element), size(a.element), -a.offset) > (res(b.element), size(b.element), -b.offset)
            }.map(\.element)
        case .sizeDesc:
            return kept.enumerated().sorted { a, b in (size(a.element), -a.offset) > (size(b.element), -b.offset) }.map(\.element)
        case .sizeAsc:
            return kept.enumerated().sorted { a, b in
                let sa = size(a.element) == 0 ? UInt64.max : size(a.element)
                let sb = size(b.element) == 0 ? UInt64.max : size(b.element)
                return (sa, a.offset) < (sb, b.offset)
            }.map(\.element)
        }
    }

    // MARK: Tags & Badges

    private static let channels71Regex = try! NSRegularExpression(pattern: #"(?:^|\b)7\.1(?:\b|$)"#)
    private static let channels51Regex = try! NSRegularExpression(pattern: #"(?:^|\b)5\.1(?:\b|$)"#)

    /// Tag keys in the order the chips show, with their labels (`TAG_LABELS`).
    public static let tagLabels: [(key: String, label: String)] = [
        ("dv", "Dolby Vision"), ("hdr10+", "HDR10+"), ("hdr", "HDR"), ("remux", "Remux"), ("atmos", "Atmos"),
        ("truehd", "TrueHD"), ("dts:x", "DTS:X"), ("dts-hd", "DTS-HD"), ("7.1", "7.1"), ("5.1", "5.1"),
        ("10-bit", "10-bit"), ("hevc", "HEVC"), ("av1", "AV1"), ("av2", "AV2"), ("h.264", "H.264"), ("imax", "IMAX"),
        ("3d", "3D"), ("bluray", "BluRay"), ("web-dl", "WEB"),
    ]

    /// What features a source has (`tagsOf`): its own tags, read as the chips name them.
    public static func tagsOf(_ q: SourceQualityInfo) -> [String] {
        var out = Set<String>()
        if q.dolbyVision { out.insert("dv") }
        if q.hdr10Plus { out.insert("hdr10+"); out.insert("hdr") }
        if q.hdr { out.insert("hdr") }
        func add(_ raw: String?) {
            guard let low = raw?.trimmingCharacters(in: .whitespaces).lowercased(), !low.isEmpty else { return }
            out.insert(low)
            if low.contains("dolby vision") || low == "dovi" { out.insert("dv") }
            if low.contains("hdr10+") || low.contains("hdr10plus") { out.insert("hdr10+") } else if low.hasPrefix("hdr") { out.insert("hdr") }
            if low.contains("truehd") { out.insert("truehd") }
            if low.contains("atmos") { out.insert("atmos") }
            if low.contains("dts:x") || low.contains("dtsx") { out.insert("dts:x") } else if low.contains("dts-hd") || low.contains("dtshd") { out.insert("dts-hd") }
            if low.contains("7.1"), matchesPrecompiled(channels71Regex, in: low) { out.insert("7.1") }
            if low.contains("5.1"), matchesPrecompiled(channels51Regex, in: low) { out.insert("5.1") }
            if low.contains("hevc") || low == "x265" || low == "h.265" || low == "h265" { out.insert("hevc") }
            if low == "av1" { out.insert("av1") }
            if low == "av2" { out.insert("av2") }
            if low == "h.264" || low == "h264" || low == "x264" || low == "avc" { out.insert("h.264") }
            if low.contains("10-bit") || low.contains("10bit") { out.insert("10-bit") }
            if low.contains("remux") { out.insert("remux") }
            if low.contains("imax") { out.insert("imax") }
            if low == "3d" { out.insert("3d") }
        }
        for t in q.tags { add(t) }
        add(q.codec)
        return Array(out)
    }

    private static func matchesPrecompiled(_ regex: NSRegularExpression, in text: String) -> Bool {
        let range = NSRange(location: 0, length: (text as NSString).length)
        return regex.firstMatch(in: text, range: range) != nil
    }

    /// Ordered feature badges for a source row (`src/lib/playback/sources.ts::sourceBadges`),
    /// emitting both `Atmos` and `TrueHD` on TrueHD Atmos remuxes and including `AV2`, `10-bit`, and `3D`.
    public static func badges(
        for quality: SourceQualityInfo,
        maxCount: Int = 5
    ) -> [SourceBadge] {
        let has = Set(tagsOf(quality))
        var out: [SourceBadge] = []

        if has.contains("dv") { out.append(SourceBadge(key: "dv", label: "DV", kind: .range)) }
        if has.contains("hdr10+") {
            out.append(SourceBadge(key: "hdr10+", label: "HDR10+", kind: .range))
        } else if !has.contains("dv") && has.contains("hdr") {
            out.append(SourceBadge(key: "hdr", label: "HDR", kind: .range))
        }

        if has.contains("atmos") { out.append(SourceBadge(key: "atmos", label: "Atmos", kind: .audio)) }
        if has.contains("truehd") { out.append(SourceBadge(key: "truehd", label: "TrueHD", kind: .audio)) }
        if has.contains("dts:x") {
            out.append(SourceBadge(key: "dts:x", label: "DTS:X", kind: .audio))
        } else if has.contains("dts-hd") {
            out.append(SourceBadge(key: "dts-hd", label: "DTS-HD", kind: .audio))
        }
        if has.contains("7.1") {
            out.append(SourceBadge(key: "7.1", label: "7.1", kind: .audio))
        } else if has.contains("5.1") {
            out.append(SourceBadge(key: "5.1", label: "5.1", kind: .audio))
        }

        if has.contains("av2") {
            out.append(SourceBadge(key: "av2", label: "AV2", kind: .codec))
        } else if has.contains("av1") {
            out.append(SourceBadge(key: "av1", label: "AV1", kind: .codec))
        } else if has.contains("hevc") {
            out.append(SourceBadge(key: "hevc", label: "HEVC", kind: .codec))
        }

        if has.contains("remux") { out.append(SourceBadge(key: "remux", label: "Remux", kind: .edition)) }
        if has.contains("imax") { out.append(SourceBadge(key: "imax", label: "IMAX", kind: .edition)) }
        if has.contains("10-bit") { out.append(SourceBadge(key: "10-bit", label: "10-bit", kind: .edition)) }
        if has.contains("3d") { out.append(SourceBadge(key: "3d", label: "3D", kind: .edition)) }
        if quality.lowQualitySource { out.append(SourceBadge(key: "cam", label: "CAM", kind: .warning)) }

        return Array(out.prefix(max(0, maxCount)))
    }

    /// A language code as its name ("Multi-audio" for "multi"), localized to the active display language.
    public static func languageLabel(_ code: String) -> String {
        if code == "multi" {
            return PolarL10n.string("apple_detail.sourceMultiAudio", defaultValue: "Multi-audio")
        }
        let activeLocale: Locale = Thread.isMainThread
            ? MainActor.assumeIsolated { PolarL10n.shared.locale }
            : .current
        if let localized = activeLocale.localizedString(forLanguageCode: code), !localized.isEmpty {
            return localized
        }
        if let localized = activeLocale.localizedString(forIdentifier: code), !localized.isEmpty {
            return localized
        }
        return code.uppercased()
    }
}

/// What can be picked, with how many sources each choice leaves (`facets` in sources.ts).
public struct SourceFacets: Sendable {
    public struct Option: Sendable, Identifiable, Hashable {
        public let key: String
        public let label: String
        public let count: Int
        public var id: String { key }
    }

    public let resolutions: [Option]
    public let addons: [Option]
    public let languages: [Option]
    public let origins: [Option]
    public let tags: [Option]
    public let maxGB: Double

    public init(items: [ScoredSourceItem], filter: SourceFilterState) {
        func count<K: Hashable>(_ facet: SourceFilterState.Facet, _ key: (ScoredSourceItem) -> [K]) -> [K: Int] {
            var out: [K: Int] = [:]
            for item in items where filter.matches(item, except: facet) {
                for k in Set(key(item)) { out[k, default: 0] += 1 }
            }
            return out
        }

        let seenRes = Set(items.map { SourceFilterState.resolutionOf($0.quality) })
        let resCounts = count(.resolution) { [SourceFilterState.resolutionOf($0.quality)] }
        resolutions = SourceFilterState.ResolutionFilter.allCases
            .filter { $0 != .all && seenRes.contains($0) }
            .map { Option(key: $0.rawValue, label: $0.rawValue, count: resCounts[$0] ?? 0) }

        var addonOrder: [String] = []
        for item in items where !addonOrder.contains(item.source.addon) { addonOrder.append(item.source.addon) }
        let addonCounts = count(.addon) { [$0.source.addon] }
        addons = addonOrder.map { Option(key: $0, label: $0, count: addonCounts[$0] ?? 0) }

        let allLangs = Set(items.flatMap { SourceFilterState.languagesOf($0.quality) })
        var langCounts: [String: Int] = [:]
        for item in items where filter.matches(item, except: .language) {
            let langs = SourceFilterState.languagesOf(item.quality)
            if langs.contains("multi") {
                for l in allLangs { langCounts[l, default: 0] += 1 }
            } else {
                for l in Set(langs) { langCounts[l, default: 0] += 1 }
            }
        }
        languages = allLangs
            .map { Option(key: $0, label: SourceFilterState.languageLabel($0), count: langCounts[$0] ?? 0) }
            .sorted { ($0.count, $1.label) > ($1.count, $0.label) }

        let seenOrigins = Set(items.compactMap(\.quality.source))
        let originCounts = count(.origin) { $0.quality.source.map { [$0] } ?? [] }
        origins = seenOrigins
            .map { Option(key: $0, label: $0, count: originCounts[$0] ?? 0) }
            .sorted { ($0.count, $1.label) > ($1.count, $0.label) }

        // Tags narrow together: count within what's shown (excluding other episodes). A tag every listed source has filters nothing.
        let shown = items.filter { !$0.source.otherEpisode && filter.matches($0) }
        var tagCounts: [String: Int] = [:]
        for item in shown { for t in SourceFilterState.tagsOf(item.quality) { tagCounts[t, default: 0] += 1 } }
        tags = SourceFilterState.tagLabels.compactMap { key, label in
            let c = tagCounts[key] ?? 0
            let on = filter.tags.contains(key)
            guard on || (c > 0 && c < shown.count) else { return nil }
            return Option(key: key, label: label, count: c)
        }

        let maxBytes = items.compactMap(\.quality.sizeBytes).max() ?? 0
        maxGB = maxBytes > 0 ? ceil(Double(maxBytes) / 1e9) : 0
    }
}

/// A compact feature badge displayed on a source row (`src/lib/playback/sources.ts::sourceBadges`).
public struct SourceBadge: Sendable, Equatable, Hashable, Identifiable {
    public enum Kind: String, Sendable, Equatable, Hashable {
        case range
        case audio
        case codec
        case edition
        case warning
    }

    public let key: String
    public let label: String
    public let kind: Kind
    public var id: String { key }
    public var isHighlighted: Bool { kind == .range }
    public var isWarning: Bool { kind == .warning }

    public init(key: String, label: String, kind: Kind) {
        self.key = key
        self.label = label
        self.kind = kind
    }
}

/// Redacts stream URLs, tokens, query values, home paths, and private/LAN/ULA/link-local/CGNAT hosts
/// before showing or copying source details (AGENTS.md Rule 7 & `src/lib/playback/sourceInfo.ts`).
public enum SourceRedactor {
    public static let mask = "•••"

    private static let secretWords: Set<String> = [
        "apikey", "api-key", "api_key", "key", "token", "access-token", "access_token",
        "auth", "authorization", "secret", "password", "passwd", "pass", "pwd",
        "session", "sid", "sig", "signature", "credential", "credentials", "bearer", "cookie",
    ]

    private static let uuidRegex = try! NSRegularExpression(
        pattern: #"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b"#
    )
    private static let jwtRegex = try! NSRegularExpression(
        pattern: #"(?<![A-Za-z0-9])eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_=-]*"#
    )
    private static let emailRegex = try! NSRegularExpression(
        pattern: #"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}"#
    )
    private static let hex16Regex = try! NSRegularExpression(pattern: #"^[0-9a-fA-F]{16,}$"#)
    private static let digitRegex = try! NSRegularExpression(pattern: #"\d"#)
    private static let letterRegex = try! NSRegularExpression(pattern: #"[A-Za-z]"#)
    private static let urlRegex = try! NSRegularExpression(pattern: #"\b[a-zA-Z][a-zA-Z0-9+.-]*://[^\s"'<>()]+"#)
    private static let homePathRegex = try! NSRegularExpression(pattern: #"(?:/home/|/Users/|[A-Za-z]:\\Users\\)[^\s/\\"']+"#)

    private static func matches(_ regex: NSRegularExpression, in text: String) -> Bool {
        let range = NSRange(location: 0, length: (text as NSString).length)
        return regex.firstMatch(in: text, range: range) != nil
    }

    public static func looksSecret(_ segment: String) -> Bool {
        let decoded = segment.removingPercentEncoding ?? segment
        if decoded.contains("{") || decoded.contains("}") { return true }
        if matches(uuidRegex, in: decoded) { return true }
        if matches(jwtRegex, in: decoded) { return true }
        if decoded.contains("@") && matches(emailRegex, in: decoded) { return true }
        if matches(hex16Regex, in: decoded) { return true }
        if !decoded.contains(".") {
            if decoded.count >= 24 && !decoded.contains(" ") { return true }
            if decoded.count >= 16
                && matches(digitRegex, in: decoded)
                && matches(letterRegex, in: decoded)
                && !decoded.contains(" ") {
                return true
            }
            return false
        }
        if !decoded.contains(" ") {
            for part in decoded.split(separator: ".") where part.count >= 16 {
                let token = String(part)
                if matches(hex16Regex, in: token) { return true }
                if token.count >= 24
                    && matches(digitRegex, in: token)
                    && matches(letterRegex, in: token) {
                    return true
                }
            }
        }
        return false
    }

    public static func hostLabel(_ url: URL) -> String {
        guard let rawHost = url.host?.trimmingCharacters(in: .whitespacesAndNewlines), !rawHost.isEmpty else {
            return mask
        }
        var host = rawHost.lowercased()
        if host.hasPrefix("[") && host.hasSuffix("]") && host.count >= 2 {
            host = String(host.dropFirst().dropLast())
        }
        if host == "localhost" || host == "127.0.0.1" || host == "::1" || host == "0:0:0:0:0:0:0:1" {
            return "this-computer"
        }
        if CoreDiagnostics.isNonPublicHost(rawHost) {
            return "a-device-on-your-network"
        }
        if let port = url.port {
            return host.contains(":") ? "[\(host)]:\(port)" : "\(host):\(port)"
        }
        return host
    }

    public static func maskURL(_ raw: String) -> String {
        guard let url = URL(string: raw), let scheme = url.scheme else { return mask }
        if scheme == "file" { return "file://~/" + mask }
        guard url.host != nil else { return "\(scheme):\(mask)" }

        let comps = URLComponents(url: url, resolvingAgainstBaseURL: false)
        let rawSegments = url.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        var maskedSegments: [String] = []
        for (i, seg) in rawSegments.enumerated() {
            let prevSecret = i > 0 && secretWords.contains(rawSegments[i - 1].lowercased())
            if !seg.isEmpty && (looksSecret(seg) || prevSecret) {
                maskedSegments.append(mask)
            } else {
                maskedSegments.append(seg.removingPercentEncoding ?? seg)
            }
        }
        let path = maskedSegments.joined(separator: "/")
        let query: String = {
            guard let items = comps?.queryItems, !items.isEmpty else { return "" }
            let keys = Array(Set(items.map { looksSecret($0.name) ? mask : $0.name })).sorted()
            return "?" + keys.map { "\($0)=\(mask)" }.joined(separator: "&")
        }()
        let creds = (url.user != nil || url.password != nil) ? "\(mask)@" : ""
        let frag = url.fragment != nil ? "#\(mask)" : ""
        return "\(scheme)://\(creds)\(hostLabel(url))\(path)\(query)\(frag)"
    }

    public static func maskText(_ text: String) -> String {
        var out = text
        let urlMatches = urlRegex.matches(in: out, range: NSRange(out.startIndex..., in: out)).reversed()
        for m in urlMatches {
            if let r = Range(m.range, in: out) {
                out.replaceSubrange(r, with: maskURL(String(out[r])))
            }
        }
        out = homePathRegex.stringByReplacingMatches(
            in: out,
            range: NSRange(out.startIndex..., in: out),
            withTemplate: "~"
        )
        out = jwtRegex.stringByReplacingMatches(
            in: out,
            range: NSRange(out.startIndex..., in: out),
            withTemplate: mask
        )
        out = emailRegex.stringByReplacingMatches(
            in: out,
            range: NSRange(out.startIndex..., in: out),
            withTemplate: mask
        )
        return out
    }
}
