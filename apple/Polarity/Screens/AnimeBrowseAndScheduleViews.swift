import PolarKit
import SwiftUI

// MARK: - Shared Anime Catalog Helpers

enum AnimeSeasonOption: String, CaseIterable, Identifiable, Hashable {
    case winter = "WINTER"
    case spring = "SPRING"
    case summer = "SUMMER"
    case fall = "FALL"

    var id: String { rawValue }

    var label: String {
        switch self {
        case .winter: "Winter"
        case .spring: "Spring"
        case .summer: "Summer"
        case .fall: "Fall"
        }
    }

    var systemImage: String {
        switch self {
        case .winter: "snowflake"
        case .spring: "leaf"
        case .summer: "sun.max"
        case .fall: "wind"
        }
    }

    static var gregorianCalendar: Calendar {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = .current
        return cal
    }

    /// Matches `crates/anime/src/catalog.rs::current_anime_season` using Gregorian years/months for AniList.
    static func current(date: Date = .now, calendar: Calendar = gregorianCalendar) -> (season: AnimeSeasonOption, year: Int) {
        let cal: Calendar
        if calendar.identifier == .gregorian {
            cal = calendar
        } else {
            var g = Calendar(identifier: .gregorian)
            g.timeZone = calendar.timeZone
            cal = g
        }
        let year = cal.component(.year, from: date)
        let month = cal.component(.month, from: date)
        let season: AnimeSeasonOption = switch month {
        case 1...3: .winter
        case 4...6: .spring
        case 7...9: .summer
        default: .fall
        }
        return (season, year)
    }

    static func next(from season: AnimeSeasonOption, year: Int) -> (season: AnimeSeasonOption, year: Int) {
        switch season {
        case .winter: (.spring, year)
        case .spring: (.summer, year)
        case .summer: (.fall, year)
        case .fall: (.winter, year + 1)
        }
    }

    static func previous(from season: AnimeSeasonOption, year: Int) -> (season: AnimeSeasonOption, year: Int) {
        switch season {
        case .winter: (.fall, year - 1)
        case .spring: (.winter, year)
        case .summer: (.spring, year)
        case .fall: (.summer, year)
        }
    }
}

@MainActor
enum AnimeCatalogHelpers {
    /// Complete AniList genre list matching `src/lib/anime/anilist.ts::ANIME_GENRES`.
    static let genres: [String] = [
        "Action",
        "Adventure",
        "Comedy",
        "Drama",
        "Fantasy",
        "Horror",
        "Mahou Shoujo",
        "Mecha",
        "Music",
        "Mystery",
        "Psychological",
        "Romance",
        "Sci-Fi",
        "Slice of Life",
        "Sports",
        "Supernatural",
        "Thriller",
    ]

    /// Complete AniList theme/tag list matching `src/lib/anime/anilist.ts::ANIME_TAGS`.
    static let tags: [String] = [
        "Isekai",
        "Shounen",
        "Seinen",
        "Shoujo",
        "Josei",
        "Iyashikei",
        "Super Power",
        "Martial Arts",
        "Military",
        "School",
        "Reincarnation",
        "Time Loop",
        "Vampire",
        "Cyberpunk",
        "Historical",
        "Survival",
        "Idol",
    ]

    static let formats: [(id: String, label: String)] = [
        ("", "All Formats"),
        ("TV", "TV Series"),
        ("MOVIE", "Movie"),
        ("ONA", "ONA"),
        ("OVA", "OVA"),
        ("SPECIAL", "Special"),
        ("TV_SHORT", "TV Short"),
    ]

    static let statuses: [(id: String, label: String)] = [
        ("", "Any Status"),
        ("RELEASING", "Airing"),
        ("FINISHED", "Finished"),
        ("NOT_YET_RELEASED", "Upcoming"),
        ("HIATUS", "On Hiatus"),
        ("CANCELLED", "Cancelled"),
    ]

    static let sorts: [(id: String, label: String)] = [
        ("POPULARITY_DESC", "Most Popular"),
        ("TRENDING_DESC", "Trending"),
        ("SCORE_DESC", "Highest Rated"),
        ("START_DATE_DESC", "Newest"),
        ("TITLE_ROMAJI", "Title A–Z"),
    ]

    static var archiveYears: [Int] {
        archiveYears(for: .now)
    }

    /// Always computes Gregorian years for AniList and clamps the upper bound to `>= 1970`
    /// so non-Gregorian device calendars (Japanese/ROC/Islamic) never trap on `1970...maxYear`.
    nonisolated static func archiveYears(for date: Date, calendar: Calendar = AnimeSeasonOption.gregorianCalendar) -> [Int] {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = calendar.timeZone
        let maxYear = gregorian.component(.year, from: date) + 1
        return clampedArchiveYears(maxYear: maxYear)
    }

    nonisolated static func clampedArchiveYears(maxYear: Int) -> [Int] {
        let upper = max(1970, maxYear)
        return Array((1970...upper).reversed())
    }

    /// Cached local time formatter (`8:30 PM` / `20:30` according to user locale & timezone).
    private static let localClockFormatter: DateFormatter = {
        let df = DateFormatter()
        df.timeStyle = .short
        df.dateStyle = .none
        return df
    }()

    private static let shortDateFormatter: DateFormatter = {
        let df = DateFormatter()
        df.setLocalizedDateFormatFromTemplate("MMMd")
        return df
    }()

    private static let shortWeekdayFormatter: DateFormatter = {
        let df = DateFormatter()
        df.setLocalizedDateFormatFromTemplate("EEE")
        return df
    }()

    private static let fullDayFormatter: DateFormatter = {
        let df = DateFormatter()
        df.setLocalizedDateFormatFromTemplate("EEEEMMMd")
        return df
    }()

    static func localClockTime(unixSeconds: UInt64) -> String {
        localClockFormatter.string(from: Date(timeIntervalSince1970: TimeInterval(unixSeconds)))
    }

    static func shortMonthDay(for date: Date) -> String {
        shortDateFormatter.string(from: date)
    }

    static func shortWeekday(for date: Date) -> String {
        shortWeekdayFormatter.string(from: date)
    }

    static func fullDayHeading(for date: Date, dayOffset: Int) -> String {
        switch dayOffset {
        case 0: return "Today · \(shortMonthDay(for: date))"
        case 1: return "Tomorrow · \(shortMonthDay(for: date))"
        default: return fullDayFormatter.string(from: date)
        }
    }

    /// Lowercase weekday string expected by `PolarClient.animeSchedule(day:)` (`"sunday"`..`"saturday"`).
    static func weekdayKey(for date: Date = .now) -> String {
        let names = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"]
        let idx = max(1, min(7, Calendar.current.component(.weekday, from: date))) - 1
        return names[idx]
    }

    static func formatLabel(_ raw: String?) -> String? {
        guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
        switch raw.uppercased() {
        case "TV": return "TV"
        case "TV_SHORT": return "TV Short"
        case "MOVIE": return "Movie"
        case "OVA": return "OVA"
        case "ONA": return "ONA"
        case "SPECIAL": return "Special"
        case "MUSIC": return "Music"
        default: return raw
        }
    }

    static func statusLabel(_ raw: String?) -> String? {
        guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else { return nil }
        switch raw.uppercased() {
        case "RELEASING": return "Airing"
        case "FINISHED": return "Finished"
        case "NOT_YET_RELEASED": return "Upcoming"
        case "HIATUS": return "On Hiatus"
        case "CANCELLED": return "Cancelled"
        default: return raw
        }
    }

    /// Matches `src/lib/anime/format.ts::countdown` (`"3d 4h"`, `"5h 12m"`, `"18m"`).
    static func countdownString(until unixSeconds: UInt64, now: Date = .now) -> String {
        let remaining = Int(Double(unixSeconds) - now.timeIntervalSince1970)
        if remaining <= 0 { return "now" }
        let days = remaining / 86_400
        let hours = (remaining % 86_400) / 3600
        let minutes = (remaining % 3600) / 60
        if days > 0 { return "\(days)d \(hours)h" }
        if hours > 0 { return "\(hours)h \(minutes)m" }
        return "\(max(1, minutes))m"
    }

    static func secondsUntil(_ unixSeconds: UInt64, now: Date = .now) -> Int {
        Int(Double(unixSeconds) - now.timeIntervalSince1970)
    }

    /// Strips residual HTML tags/entities and trailing source credits from AniList synopses.
    static func cleanDescription(_ raw: String?) -> String? {
        guard var text = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else {
            return nil
        }
        text = text.replacingOccurrences(of: "<br\\s*/?>", with: " ", options: .regularExpression)
        text = text.replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression)
        text = text
            .replacingOccurrences(of: "&quot;", with: "\"")
            .replacingOccurrences(of: "&#039;", with: "'")
            .replacingOccurrences(of: "&apos;", with: "'")
            .replacingOccurrences(of: "&amp;", with: "&")
            .replacingOccurrences(of: "&mdash;", with: "—")
            .replacingOccurrences(of: "&ndash;", with: "–")
        text = text.replacingOccurrences(of: "\\(Source:[^)]*\\)", with: "", options: [.regularExpression, .caseInsensitive])
        text = text.replacingOccurrences(of: "\\[Written by MAL Rewrite\\]", with: "", options: [.regularExpression, .caseInsensitive])
        text = text.replacingOccurrences(of: "\\s+", with: " ", options: .regularExpression)
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    static func deduplicated(_ list: [AnimeCard]) -> [AnimeCard] {
        var seen = Set<String>()
        return list.filter { seen.insert($0.id).inserted }
    }

    /// Picks the title language configured in Settings → Anime (`"english"`, `"romaji"`, `"native"`).
    static func displayTitle(for item: AnimeCard, preference: String) -> String {
        func nonEmpty(_ value: String?) -> String? {
            guard let trimmed = value?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
                return nil
            }
            return trimmed
        }
        switch preference {
        case "romaji":
            return nonEmpty(item.titleRomaji) ?? nonEmpty(item.titleEnglish) ?? nonEmpty(item.titleNative) ?? item.name
        case "native":
            return nonEmpty(item.titleNative) ?? nonEmpty(item.titleRomaji) ?? nonEmpty(item.titleEnglish) ?? item.name
        default:
            return nonEmpty(item.titleEnglish) ?? nonEmpty(item.titleRomaji) ?? nonEmpty(item.titleNative) ?? item.name
        }
    }

    /// Formats a 0–10 score according to Settings → Anime → Score Format (`"ten"` → `8.6`, `"percent"` → `86%`).
    static func formatScore(_ score: Float?, format: String) -> String? {
        guard let score, score > 0 else { return nil }
        if format == "percent" {
            return "\(Int((score * 10).rounded()))%"
        }
        return String(format: "%.1f", score)
    }

    /// Builds a `Card` honoring the user's preferred anime title script and score format.
    static func card(for item: AnimeCard, titlePreference: String, scoreFormat: String) -> Card {
        Card(
            id: item.id,
            kind: item.kind,
            name: displayTitle(for: item, preference: titlePreference),
            poster: item.poster,
            background: item.background,
            logo: item.logo,
            releaseInfo: item.year.map(String.init),
            rating: formatScore(item.score, format: scoreFormat)
        )
    }

    static func cardAccessibilityLabel(
        for item: AnimeCard,
        includeAiring: Bool = false,
        now: Date = .now,
        titlePreference: String = "english",
        scoreFormat: String = "ten",
        showCountdown: Bool = true
    ) -> String {
        var parts: [String] = [displayTitle(for: item, preference: titlePreference)]
        if let fmt = formatLabel(item.format) { parts.append(fmt) }
        if let year = item.year { parts.append(String(year)) }
        if let formatted = formatScore(item.score, format: scoreFormat) { parts.append("Rated \(formatted)") }
        if includeAiring, let ep = item.airingEpisode {
            if let airingAt = item.airingAt {
                let left = secondsUntil(airingAt, now: now)
                if left <= 0 {
                    parts.append("Episode \(ep), aired at \(localClockTime(unixSeconds: airingAt))")
                } else if showCountdown {
                    parts.append("Episode \(ep), airs at \(localClockTime(unixSeconds: airingAt)), in \(countdownString(until: airingAt, now: now))")
                } else {
                    parts.append("Episode \(ep), airs at \(localClockTime(unixSeconds: airingAt))")
                }
            } else {
                parts.append("Episode \(ep)")
            }
        } else if let label = item.seasonLabel, !label.isEmpty {
            parts.append(label)
        }
        return parts.joined(separator: ", ")
    }
}

// MARK: - Anime Browse & Filter

/// Searchable & filterable Anime catalog powered by `PolarClient.animeBrowse`.
struct AnimeBrowseView: View {
    @Bindable var model: AppModel
    var customTitle: String? = nil

    @State private var searchText = ""
    @State private var genre: String
    @State private var tag: String
    @State private var format: String
    @State private var status: String
    @State private var season: String
    @State private var year: Int
    @State private var sort: String

    @State private var items: [AnimeCard] = []
    @State private var page: UInt32 = 1
    @State private var hasNextPage = false
    @State private var loading = true
    @State private var loadingMore = false
    @State private var errorMessage: String?
    @State private var paginationError: String?
    @State private var requestToken = 0
    @State private var showingFiltersSheet = false

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true

    init(
        model: AppModel,
        initialGenre: String = "",
        initialTag: String = "",
        initialFormat: String = "",
        initialStatus: String = "",
        initialSeason: String = "",
        initialYear: Int = 0,
        initialSort: String = "POPULARITY_DESC",
        customTitle: String? = nil
    ) {
        self.model = model
        self.customTitle = customTitle
        _genre = State(initialValue: initialGenre)
        _tag = State(initialValue: initialTag)
        _format = State(initialValue: initialFormat)
        _status = State(initialValue: initialStatus)
        _season = State(initialValue: initialSeason)
        _year = State(initialValue: initialYear)
        _sort = State(initialValue: initialSort)
    }

    /// Poster columns sized by Settings → Appearance → Card Size.
    private var columns: [GridItem] {
        let minWidth = max(92, cardStyle.posterWidth - 2)
        return [GridItem(.adaptive(minimum: minWidth, maximum: minWidth * 1.5), spacing: 8)]
    }

    /// Compact removable chips only for filters set inside the Filter sheet (Genre & Sort live directly in the 2-chip bar).
    private var sheetActiveFilters: [(id: String, label: String, clear: () -> Void)] {
        var list: [(id: String, label: String, clear: () -> Void)] = []
        if !tag.isEmpty {
            list.append(("tag", tag, { tag = "" }))
        }
        if !format.isEmpty, let label = AnimeCatalogHelpers.formatLabel(format) {
            list.append(("format", label, { format = "" }))
        }
        if !status.isEmpty, let label = AnimeCatalogHelpers.statusLabel(status) {
            list.append(("status", label, { status = "" }))
        }
        if !season.isEmpty, let opt = AnimeSeasonOption(rawValue: season) {
            list.append(("season", opt.label, { season = "" }))
        }
        if year > 0 {
            list.append(("year", String(year), { year = 0 }))
        }
        return list
    }

    private var hasAnyFilter: Bool {
        !genre.isEmpty || !sheetActiveFilters.isEmpty
    }

    private var filterKey: String {
        let viewing = ViewingLimit.active(for: model)
        let profileId = model.accountStatus.activeProfileId ?? ""
        return "\(searchText.trimmingCharacters(in: .whitespacesAndNewlines))|\(genre)|\(tag)|\(format)|\(status)|\(season)|\(year)|\(sort)|\(profileId)|\(viewing.cacheKey)"
    }

    private var navigationHeading: String {
        if let customTitle, !customTitle.isEmpty { return customTitle }
        if !genre.isEmpty && tag.isEmpty && format.isEmpty && season.isEmpty && year == 0 && status.isEmpty {
            return "\(genre) Anime"
        }
        if !tag.isEmpty && genre.isEmpty && format.isEmpty && season.isEmpty && year == 0 && status.isEmpty {
            return "\(tag) Anime"
        }
        return "Browse Anime"
    }

    var body: some View {
        VStack(spacing: 0) {
            filterBar

            if !sheetActiveFilters.isEmpty {
                activeFilterChipsBar
            }

            ScrollView {
                if items.isEmpty && loading {
                    LazyVGrid(columns: columns, spacing: 14) {
                        ForEach(0..<12, id: \.self) { _ in
                            PolarSkeleton(cornerRadius: PolarRadii.card)
                                .aspectRatio(2.0 / 3.0, contentMode: .fit)
                        }
                    }
                    .padding(PolarSpacing.md)
                } else if let errorMessage, items.isEmpty {
                    PolarErrorState(
                        title: "Couldn't Load Anime",
                        message: errorMessage,
                        icon: "wifi.exclamationmark",
                        onRetry: { Task { await loadPage(reset: true) } }
                    )
                    .padding(.top, 48)
                } else if items.isEmpty {
                    PolarEmptyState(
                        icon: "sparkles",
                        title: "No Anime Matched",
                        message: "Try clearing a filter or searching another title.",
                        actionTitle: (hasAnyFilter || !searchText.isEmpty) ? "Clear All Filters" : nil,
                        actionIcon: "arrow.counterclockwise",
                        action: (hasAnyFilter || !searchText.isEmpty) ? { clearAllFilters() } : nil
                    )
                    .padding(.top, 48)
                } else {
                    LazyVGrid(columns: columns, spacing: 14) {
                        ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                            browsePosterCell(item)
                                .onAppear {
                                    let threshold = max(0, items.count - 4)
                                    if index >= threshold, hasNextPage, !loading, !loadingMore, paginationError == nil {
                                        Task { await loadPage(reset: false) }
                                    }
                                }
                        }

                        if loadingMore {
                            ForEach(0..<3, id: \.self) { _ in
                                PolarSkeleton(cornerRadius: PolarRadii.card)
                                    .aspectRatio(2.0 / 3.0, contentMode: .fit)
                            }
                        }
                    }
                    .padding(PolarSpacing.md)

                    if let paginationError {
                        VStack(spacing: 8) {
                            Text(paginationError)
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .multilineTextAlignment(.center)
                            Button("Retry Loading More") {
                                self.paginationError = nil
                                Task { await loadPage(reset: false) }
                            }
                            .buttonStyle(PolarGlassButtonStyle())
                        }
                        .padding(.horizontal, PolarSpacing.md)
                        .padding(.bottom, PolarSpacing.lg)
                    }
                }
            }
            .scrollDismissesKeyboard(.interactively)
            .refreshable {
                await loadPage(reset: true)
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(navigationHeading)
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: $searchText, placement: .navigationBarDrawer(displayMode: .always), prompt: "Search anime")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    showingFiltersSheet = true
                } label: {
                    Image(systemName: sheetActiveFilters.isEmpty ? "slider.horizontal.3" : "line.3.horizontal.decrease.circle.fill")
                        .foregroundStyle(PolarColors.ink)
                }
                .accessibilityLabel(sheetActiveFilters.isEmpty ? "All Filters" : "All Filters, \(sheetActiveFilters.count) active")
            }
        }
        .sheet(isPresented: $showingFiltersSheet) {
            filterSheet
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sensoryFeedback(.selection, trigger: filterKey)
        .task(id: filterKey) {
            let debounceMs = searchText.isEmpty ? 60 : 280
            try? await Task.sleep(for: .milliseconds(debounceMs))
            guard !Task.isCancelled else { return }
            await loadPage(reset: true)
        }
    }

    private func browsePosterCell(_ item: AnimeCard) -> some View {
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)
        let subtitleText: String? = {
            if let label = item.seasonLabel, !label.isEmpty { return label }
            if animeCardCountdown, let airingAt = item.airingAt, AnimeCatalogHelpers.secondsUntil(airingAt) > 0 {
                return "in \(AnimeCatalogHelpers.countdownString(until: airingAt))"
            }
            var parts: [String] = []
            if let year = item.year { parts.append(String(year)) }
            if let fmt = AnimeCatalogHelpers.formatLabel(item.format) { parts.append(fmt) }
            return parts.isEmpty ? nil : parts.joined(separator: " · ")
        }()

        return TitleDrawerButton(card: displayCard, anime: item, imageURL: item.poster ?? item.posterFallback ?? item.background, cornerRadius: PolarRadii.poster) {
            VStack(alignment: .leading, spacing: 6) {
                PosterCard(
                    card: displayCard,
                    isSaved: model.isSaved(item.id),
                    showCaption: false,
                    fallbackPosterURL: item.posterFallback,
                    logoURL: item.logo,
                    overlayTitleOnTextlessArt: true
                )
                .aspectRatio(2.0 / 3.0, contentMode: .fit)

                if cardStyle.showTitles || cardStyle.showDetails {
                    VStack(alignment: .leading, spacing: 2) {
                        if cardStyle.showTitles {
                            Text(titleText)
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                        }
                        if cardStyle.showDetails {
                            Text(subtitleText ?? " ")
                                .font(.polar(.caption2).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                                .opacity(subtitleText == nil ? 0 : 1)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                }
            }
        }
        .contextMenu {
            CardContextMenu(card: displayCard, model: model)
        }
        .accessibilityLabel(
            AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: item.airingEpisode != nil,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown
            )
        )
        .accessibilityHint("Opens anime details")
    }

    private var filterBar: some View {
        HStack(spacing: 8) {
            Menu {
                Picker("Genre", selection: $genre) {
                    Text("All Genres").tag("")
                    ForEach(AnimeCatalogHelpers.genres, id: \.self) { g in
                        Text(g).tag(g)
                    }
                }
            } label: {
                filterChip(title: genre.isEmpty ? "Genre" : genre, active: !genre.isEmpty)
            }
            .accessibilityLabel(genre.isEmpty ? "Genre filter" : "Genre: \(genre)")

            Menu {
                Picker("Sort", selection: $sort) {
                    ForEach(AnimeCatalogHelpers.sorts, id: \.id) { s in
                        Text(s.label).tag(s.id)
                    }
                }
            } label: {
                let lbl = AnimeCatalogHelpers.sorts.first(where: { $0.id == sort })?.label ?? "Sort"
                filterChip(title: lbl, active: sort != "POPULARITY_DESC")
            }
            .accessibilityLabel("Sort by \(AnimeCatalogHelpers.sorts.first(where: { $0.id == sort })?.label ?? "Most Popular")")

            Spacer(minLength: 0)
        }
        .padding(.horizontal, PolarSpacing.md)
        .padding(.vertical, PolarSpacing.xxs)
    }

    private var activeFilterChipsBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(sheetActiveFilters, id: \.id) { filter in
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            filter.clear()
                        }
                    } label: {
                        HStack(spacing: 5) {
                            Text(filter.label)
                                .font(.polar(.caption, weight: .semibold).monospacedDigit())
                            Image(systemName: "xmark")
                                .font(.polar(10, weight: .bold))
                        }
                        .foregroundStyle(PolarColors.pillInk)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .background(PolarColors.pillLight, in: Capsule())
                        .frame(minHeight: 40)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Remove \(filter.label) filter")
                }

                if sheetActiveFilters.count > 1 {
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            clearAllFilters()
                        }
                    } label: {
                        Text("Clear All")
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .padding(.horizontal, 10)
                            .frame(minHeight: 40)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Clear all active filters")
                }
            }
            .padding(.horizontal, PolarSpacing.md)
        }
    }

    private var filterSheet: some View {
        NavigationStack {
            Form {
                Section("Sort") {
                    Picker("Sort By", selection: $sort) {
                        ForEach(AnimeCatalogHelpers.sorts, id: \.id) { s in
                            Text(s.label).tag(s.id)
                        }
                    }
                }
                .polarGroupedRow()

                Section("Filter Catalog") {
                    Picker("Genre", selection: $genre) {
                        Text("All Genres").tag("")
                        ForEach(AnimeCatalogHelpers.genres, id: \.self) { g in
                            Text(g).tag(g)
                        }
                    }
                    Picker("Theme", selection: $tag) {
                        Text("Any Theme").tag("")
                        ForEach(AnimeCatalogHelpers.tags, id: \.self) { t in
                            Text(t).tag(t)
                        }
                    }
                    Picker("Format", selection: $format) {
                        ForEach(AnimeCatalogHelpers.formats, id: \.id) { f in
                            Text(f.label).tag(f.id)
                        }
                    }
                    Picker("Status", selection: $status) {
                        ForEach(AnimeCatalogHelpers.statuses, id: \.id) { s in
                            Text(s.label).tag(s.id)
                        }
                    }
                    Picker("Season", selection: $season) {
                        Text("Any Season").tag("")
                        ForEach(AnimeSeasonOption.allCases) { opt in
                            Text(opt.label).tag(opt.rawValue)
                        }
                    }
                    Picker("Year", selection: $year) {
                        Text("Any Year").tag(0)
                        ForEach(AnimeCatalogHelpers.archiveYears, id: \.self) { y in
                            Text(String(y)).tag(y)
                        }
                    }
                }
                .polarGroupedRow()

                if hasAnyFilter {
                    Section {
                        Button("Reset All Filters", role: .destructive) {
                            clearAllFilters()
                        }
                    }
                    .polarGroupedRow()
                }
            }
            .polarGroupedList()
            .navigationTitle("Filters")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { showingFiltersSheet = false }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private func filterChip(title: String, active: Bool) -> some View {
        HStack(spacing: 5) {
            Text(title)
                .font(.polar(.subheadline, weight: .semibold).monospacedDigit())
            Image(systemName: "chevron.down")
                .font(.polar(10, weight: .semibold))
        }
        .foregroundStyle(active ? PolarColors.pillInk : PolarColors.inkSecondary)
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(active ? PolarColors.pillLight : PolarColors.surfaceElevated, in: Capsule())
        .overlay(
            Capsule()
                .strokeBorder(active ? Color.clear : PolarColors.hairline, lineWidth: 0.75)
        )
        .frame(minHeight: 44)
        .contentShape(Rectangle())
    }

    private func clearAllFilters() {
        genre = ""
        tag = ""
        format = ""
        status = ""
        season = ""
        year = 0
        searchText = ""
    }

    private func loadPage(reset: Bool) async {
        guard let client = model.client else {
            loading = false
            errorMessage = "Polarity core is unavailable."
            return
        }

        let token: Int
        if reset {
            requestToken += 1
            token = requestToken
            loading = true
            loadingMore = false
            errorMessage = nil
            paginationError = nil
        } else {
            guard !loading, !loadingMore, hasNextPage else { return }
            token = requestToken
            loadingMore = true
            paginationError = nil
        }

        let nextPage: UInt32 = reset ? 1 : page + 1
        let trimmedSearch = searchText.trimmingCharacters(in: .whitespacesAndNewlines)
        let clampedYear: UInt16 = year > 0 && year <= Int(UInt16.max) ? UInt16(year) : 0

        let browseFilter = AnimeBrowseFilter(
            search: trimmedSearch,
            genre: genre,
            season: season,
            year: clampedYear,
            format: format,
            status: status,
            sort: sort,
            page: nextPage
        )

        do {
            let result = tag.isEmpty
                ? try await client.animeBrowse(filter: browseFilter)
                : try await client.animeBrowseTagged(filter: browseFilter, tag: tag)
            guard token == requestToken, !Task.isCancelled else { return }

            let viewing = ViewingLimit.active(for: model)
            let allowedItems = await ViewingLimitCertificationResolver.shared.filterAnime(
                result.items,
                limit: viewing,
                client: client
            )
            guard token == requestToken, !Task.isCancelled else { return }

            if reset {
                items = AnimeCatalogHelpers.deduplicated(allowedItems)
            } else {
                var seen = Set(items.map(\.id))
                items.append(contentsOf: allowedItems.filter { seen.insert($0.id).inserted })
            }
            page = nextPage
            hasNextPage = result.hasNextPage
            errorMessage = nil
            paginationError = nil
        } catch is CancellationError {
            return
        } catch {
            guard token == requestToken, !Task.isCancelled else { return }
            if reset {
                items = []
                hasNextPage = false
                errorMessage = error.localizedDescription
            } else {
                paginationError = error.localizedDescription
            }
        }

        if token == requestToken {
            loading = false
            loadingMore = false
        }
    }
}

// MARK: - Weekly Airing Schedule

/// Weekly Anime Airing Schedule powered by `PolarClient.animeSchedule` with local timezone conversion,
/// live minute-by-minute countdowns, Today highlight, and Watchlist filtering.
struct AnimeScheduleView: View {
    @Bindable var model: AppModel

    private struct ScheduleSlotOption: Identifiable, Hashable {
        let id: String
        let apiDay: String?
        let topLabel: String
        let bottomLabel: String
        let heading: String
        let isToday: Bool
    }

    @State private var selectedSlotID: String
    @State private var myListOnly = false
    @State private var items: [AnimeCard] = []
    @State private var loading = true
    @State private var errorMessage: String?
    @State private var requestToken = 0

    @Environment(\.polarCardStyle) private var cardStyle
    @Environment(\.motionReduced) private var reduceMotion

    @AppStorage("polarity.prefs.animeTitles") private var animeTitles = "english"
    @AppStorage("polarity.prefs.animeScoreFormat") private var animeScoreFormat = "ten"
    @AppStorage("polarity.prefs.animeCardCountdown") private var animeCardCountdown = true

    private let daySlots: [ScheduleSlotOption]

    init(model: AppModel) {
        self.model = model
        let calendar = Calendar.current
        let todayStart = calendar.startOfDay(for: .now)
        var slots: [ScheduleSlotOption] = []
        for offset in 0..<7 {
            let date = calendar.date(byAdding: .day, value: offset, to: todayStart) ?? todayStart
            let key = AnimeCatalogHelpers.weekdayKey(for: date)
            let top: String = switch offset {
            case 0: "Today"
            case 1: "Tmrw"
            default: AnimeCatalogHelpers.shortWeekday(for: date)
            }
            slots.append(
                ScheduleSlotOption(
                    id: key,
                    apiDay: key,
                    topLabel: top,
                    bottomLabel: AnimeCatalogHelpers.shortMonthDay(for: date),
                    heading: AnimeCatalogHelpers.fullDayHeading(for: date, dayOffset: offset),
                    isToday: offset == 0
                )
            )
        }
        slots.append(
            ScheduleSlotOption(
                id: "all-week",
                apiDay: nil,
                topLabel: "7 Days",
                bottomLabel: "All",
                heading: "Next 7 Days",
                isToday: false
            )
        )
        self.daySlots = slots
        _selectedSlotID = State(initialValue: slots.first?.id ?? "all-week")
    }

    private var activeSlot: ScheduleSlotOption {
        daySlots.first(where: { $0.id == selectedSlotID }) ?? daySlots[0]
    }

    private var trackedIDs: Set<String> {
        var ids = model.libraryIDs
        for item in model.continueWatching {
            ids.insert(item.metaId)
        }
        return ids
    }

    private var displayedItems: [AnimeCard] {
        guard myListOnly else { return items }
        let tracked = trackedIDs
        return items.filter { tracked.contains($0.id) }
    }

    private var localTimeZoneLabel: String {
        TimeZone.current.abbreviation() ?? "Local"
    }

    var body: some View {
        VStack(spacing: 0) {
            daySelectorBar
            scheduleSubheader

            ScrollView {
                if loading && items.isEmpty {
                    scheduleSkeletonList
                } else if let errorMessage, items.isEmpty {
                    PolarErrorState(
                        title: "Couldn't Load Schedule",
                        message: errorMessage,
                        icon: "calendar.badge.exclamationmark",
                        onRetry: { Task { await loadSchedule() } }
                    )
                    .padding(.top, 48)
                } else if displayedItems.isEmpty {
                    PolarEmptyState(
                        icon: "calendar",
                        title: myListOnly ? "No Saved Anime Airing" : "Nothing Scheduled",
                        message: myListOnly
                            ? "None of your Watchlist or Continue Watching anime air on this day."
                            : "No airing episodes listed for this day.",
                        actionTitle: myListOnly ? "Show All Airing" : nil,
                        actionIcon: "calendar",
                        action: myListOnly ? { myListOnly = false } : nil
                    )
                    .padding(.top, 48)
                } else {
                    TimelineView(.periodic(from: .now, by: 60)) { context in
                        LazyVStack(spacing: 10) {
                            ForEach(displayedItems, id: \.id) { item in
                                scheduleRow(item: item, now: context.date)
                            }
                        }
                        .padding(.horizontal, PolarSpacing.md)
                        .padding(.vertical, PolarSpacing.sm)
                    }
                }
            }
            .refreshable {
                await loadSchedule()
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Airing Schedule")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                        myListOnly.toggle()
                    }
                } label: {
                    Image(systemName: myListOnly ? "bookmark.fill" : "bookmark")
                        .foregroundStyle(PolarColors.ink)
                }
                .accessibilityLabel(myListOnly ? "Showing My List only. Tap to show all." : "Filter by My List")
                .accessibilityAddTraits(myListOnly ? .isSelected : [])
            }
        }
        .sensoryFeedback(.selection, trigger: selectedSlotID)
        .sensoryFeedback(.selection, trigger: myListOnly)
        .task(id: "\(selectedSlotID)|\(model.accountStatus.activeProfileId ?? "")|\(ViewingLimit.active(for: model).cacheKey)") {
            await loadSchedule()
        }
    }

    private var daySelectorBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(daySlots) { slot in
                    let isSelected = slot.id == selectedSlotID
                    Button {
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            selectedSlotID = slot.id
                        }
                    } label: {
                        VStack(spacing: 3) {
                            HStack(spacing: 4) {
                                Text(slot.topLabel)
                                    .font(.polar(.caption, weight: .bold))
                                if slot.isToday {
                                    Circle()
                                        .fill(isSelected ? PolarColors.pillInk : PolarColors.ink)
                                        .frame(width: 5, height: 5)
                                }
                            }
                            Text(slot.bottomLabel)
                                .font(.polar(.caption2, weight: .medium).monospacedDigit())
                                .opacity(isSelected ? 0.92 : 0.78)
                        }
                        .foregroundStyle(isSelected ? PolarColors.pillInk : PolarColors.inkSecondary)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .frame(minWidth: 64, minHeight: 48)
                        .background(
                            isSelected ? PolarColors.pillLight : PolarColors.surfaceElevated,
                            in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 14, style: .continuous)
                                .strokeBorder(
                                    slot.isToday && !isSelected ? PolarColors.ink.opacity(0.45) : PolarColors.hairline,
                                    lineWidth: slot.isToday && !isSelected ? 1 : 0.5
                                )
                        )
                    }
                    .buttonStyle(PolarPressStyle())
                    .accessibilityLabel("\(slot.heading)\(slot.isToday ? ", Today" : "")")
                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                }
            }
            .padding(.horizontal, PolarSpacing.md)
            .padding(.vertical, PolarSpacing.xs)
        }
    }

    private var scheduleSubheader: some View {
        HStack(spacing: 8) {
            Text(activeSlot.heading)
                .font(.polar(.subheadline, weight: .bold))
                .foregroundStyle(PolarColors.ink)

            Spacer()

            HStack(spacing: 4) {
                Image(systemName: "clock")
                    .font(.polar(10, weight: .semibold))
                Text("\(localTimeZoneLabel)\(!loading ? " · \(displayedItems.count)" : "")")
                    .font(.polar(.caption2, weight: .medium).monospacedDigit())
            }
            .foregroundStyle(PolarColors.inkSecondary)
        }
        .padding(.horizontal, PolarSpacing.md)
        .padding(.top, 4)
        .padding(.bottom, 6)
    }

    private var scheduleSkeletonList: some View {
        LazyVStack(spacing: 10) {
            ForEach(0..<7, id: \.self) { _ in
                HStack(spacing: 12) {
                    PolarSkeleton(cornerRadius: 6)
                        .frame(width: 54, height: 18)
                    PolarSkeleton(cornerRadius: 8)
                        .frame(width: 54, height: 81)
                    VStack(alignment: .leading, spacing: 8) {
                        PolarSkeleton(cornerRadius: 5)
                            .frame(height: 15)
                        PolarSkeleton(cornerRadius: 5)
                            .frame(width: 120, height: 12)
                    }
                    Spacer()
                    PolarSkeleton(cornerRadius: 999)
                        .frame(width: 62, height: 24)
                }
                .padding(10)
                .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            }
        }
        .padding(.horizontal, PolarSpacing.md)
        .padding(.vertical, PolarSpacing.sm)
    }

    private func scheduleRow(item: AnimeCard, now: Date) -> some View {
        let left = item.airingAt.map { AnimeCatalogHelpers.secondsUntil($0, now: now) }
        let isAired = (left ?? 1) <= 0
        let isImminent = !isAired && (left ?? Int.max) <= 3600
        let localTime = item.airingAt.map(AnimeCatalogHelpers.localClockTime) ?? "TBA"
        let isSaved = model.isSaved(item.id)
        let displayCard = AnimeCatalogHelpers.card(for: item, titlePreference: animeTitles, scoreFormat: animeScoreFormat)
        let titleText = AnimeCatalogHelpers.displayTitle(for: item, preference: animeTitles)

        return TitleDrawerButton(card: displayCard, anime: item, imageURL: item.poster ?? item.posterFallback ?? item.background, cornerRadius: PolarRadii.poster) {
            HStack(spacing: 12) {
                // Local broadcast time column
                VStack(alignment: .trailing, spacing: 2) {
                    Text(localTime)
                        .font(.polar(.caption, weight: .bold).monospacedDigit())
                        .foregroundStyle(isAired ? PolarColors.inkTertiary : PolarColors.ink)
                        .lineLimit(1)
                        .minimumScaleFactor(0.85)
                    if activeSlot.apiDay == nil, let airingAt = item.airingAt {
                        Text(AnimeCatalogHelpers.shortWeekday(for: Date(timeIntervalSince1970: TimeInterval(airingAt))))
                            .font(.polar(.caption2, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
                .frame(width: 58, alignment: .trailing)

                // 2:3 Anime poster
                ZStack(alignment: .topTrailing) {
                    PolarImage(
                        url: item.poster ?? item.posterFallback ?? item.background,
                        fallbackURL: item.posterFallback,
                        maxPixelSize: 220
                    )
                        .aspectRatio(2.0 / 3.0, contentMode: .fill)
                        .frame(width: 54, height: 81)
                        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                        )
                        .drawerArt(cornerRadius: PolarRadii.poster)

                    if isSaved {
                        Image(systemName: "bookmark.fill")
                            .font(.polar(8, weight: .bold))
                            .foregroundStyle(.white)
                            .padding(4)
                            .background(Color.black.opacity(0.72), in: Circle())
                            .padding(3)
                            .accessibilityHidden(true)
                    }
                }

                // Title & episode details
                VStack(alignment: .leading, spacing: 4) {
                    Text(titleText)
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .lineLimit(2)
                        .multilineTextAlignment(.leading)

                    HStack(spacing: 6) {
                        if let ep = item.airingEpisode {
                            Text("Ep \(ep)")
                                .font(.polar(.caption, weight: .bold).monospacedDigit())
                                .foregroundStyle(PolarColors.ink)
                        }
                        if let meta = scheduleMetaSummary(item) {
                            Text(meta)
                                .font(.polar(.caption2, weight: .medium).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }
                    }

                    if cardStyle.ratingsShown, let formattedScore = AnimeCatalogHelpers.formatScore(item.score, format: animeScoreFormat) {
                        HStack(spacing: 3) {
                            Image(systemName: "star.fill")
                                .font(.polar(9, weight: .bold))
                                .foregroundStyle(PolarColors.imdbGold)
                            Text(formattedScore)
                                .font(.polar(.caption2, weight: .semibold).monospacedDigit())
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                // Countdown / Aired badge
                if let airingAt = item.airingAt, isAired || animeCardCountdown {
                    countdownBadge(airingAt: airingAt, now: now, isAired: isAired, isImminent: isImminent)
                }
            }
            .padding(10)
            .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(isImminent ? PolarColors.hairlineStrong : PolarColors.hairline, lineWidth: isImminent ? 1 : 0.5)
            )
            .opacity(isAired ? 0.78 : 1.0)
        }
        .contextMenu {
            CardContextMenu(card: displayCard, model: model)
        }
        .accessibilityLabel(
            AnimeCatalogHelpers.cardAccessibilityLabel(
                for: item,
                includeAiring: true,
                now: now,
                titlePreference: animeTitles,
                scoreFormat: animeScoreFormat,
                showCountdown: animeCardCountdown
            )
        )
        .accessibilityHint("Opens anime details")
    }

    private func countdownBadge(airingAt: UInt64, now: Date, isAired: Bool, isImminent: Bool) -> some View {
        let label: String = if isAired {
            "Aired"
        } else {
            "in \(AnimeCatalogHelpers.countdownString(until: airingAt, now: now))"
        }
        return Text(label)
            .font(.polar(.caption2, weight: .bold).monospacedDigit())
            .foregroundStyle(
                isImminent ? PolarColors.pillInk : (isAired ? PolarColors.inkTertiary : PolarColors.ink)
            )
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(
                isImminent ? PolarColors.pillLight : PolarColors.surfaceElevated,
                in: Capsule()
            )
            .overlay(
                Capsule()
                    .strokeBorder(isImminent ? Color.clear : PolarColors.hairline, lineWidth: 0.5)
            )
            .fixedSize(horizontal: true, vertical: false)
    }

    private func scheduleMetaSummary(_ item: AnimeCard) -> String? {
        var parts: [String] = []
        if let label = item.seasonLabel, !label.isEmpty {
            parts.append(label)
        } else if let fmt = AnimeCatalogHelpers.formatLabel(item.format), fmt != "TV" {
            parts.append(fmt)
        }
        if let episodes = item.episodes, episodes > 0 {
            parts.append("\(episodes) eps")
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func loadSchedule() async {
        guard let client = model.client else {
            loading = false
            errorMessage = "Polarity core is unavailable."
            return
        }
        requestToken += 1
        let token = requestToken
        loading = true
        errorMessage = nil
        let targetDay = activeSlot.apiDay
        do {
            let fetched = try await client.animeSchedule(day: targetDay)
            guard token == requestToken, !Task.isCancelled else { return }
            let viewing = ViewingLimit.active(for: model)
            let allowed = await ViewingLimitCertificationResolver.shared.filterAnime(
                fetched,
                limit: viewing,
                client: client
            )
            guard token == requestToken, !Task.isCancelled else { return }
            items = AnimeCatalogHelpers.deduplicated(allowed)
            errorMessage = nil
        } catch is CancellationError {
            return
        } catch {
            guard token == requestToken, !Task.isCancelled else { return }
            items = []
            errorMessage = error.localizedDescription
        }
        if token == requestToken {
            loading = false
        }
    }
}
