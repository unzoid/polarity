import CoreGraphics
import PolarFFI
import PolarKit
import SwiftUI

/// Certification / age rating chip (`#20` Sec 5: `1.5pt` border, `PolarRadii.ageChip` r4, `12pt SemiBold`).
struct PolarAgeChip: View {
    let rated: String
    var onArtwork: Bool = false

    var body: some View {
        Text(rated)
            .font(.polar(12, weight: .semibold))
            .foregroundStyle(onArtwork ? PolarColors.onArtworkInk.opacity(0.92) : PolarColors.ink.opacity(0.88))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.ageChip, style: .continuous)
                    .strokeBorder(
                        onArtwork ? PolarColors.onArtworkInk.opacity(0.55) : PolarColors.ink.opacity(0.45),
                        lineWidth: 1.5
                    )
            )
            .fixedSize()
            .accessibilityLabel(PolarL10n.format("apple_detail.ratedAccessibility", defaultValue: "Rated %1$@", rated))
    }
}

/// Quiet monochrome inline IMDb score (`IMDb 8.5`) shown inside the Title Detail metadata row
/// when no secondary rating providers (MDBList / OMDb) are returned — zero yellow accent.
struct MonochromeImdbInlineBadge: View {
    let score: String

    var body: some View {
        HStack(spacing: 4) {
            AspectFitSVGShape(cached: DesktopBrandPaths.imdbPath, viewBox: CGSize(width: 24, height: 24))
                .fill(PolarColors.inkSecondary)
                .frame(width: 15, height: 15)
                .environment(\.layoutDirection, .leftToRight)
                .accessibilityHidden(true)

            Text(score)
                .font(.polar(14.5, weight: .regular).monospacedDigit())
                .foregroundStyle(PolarColors.inkSecondary)
        }
        .fixedSize()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(PolarL10n.format("apple_detail.imdbScoreAccessibility", defaultValue: "IMDb %1$@", score))
    }
}

/// Desktop-style borderless score row (`ScoreRow` in `src/components/title/TitleDetails.tsx` +
/// `src/components/BrandIcon.tsx` + `src/styles/detail.css`): each enabled provider's crisp vector mark
/// paired directly with its tabular score — clean multi-line wrapping, WCAG Light Mode contrast, uniform
/// aspect-fit vector marks, merged IMDb fallback, and tappable provider page links on detail screens.
struct RatingPillsRow: View {
    let ratings: TitleRatings?
    let settings: PolarSettingsDocument
    var onArtwork: Bool = false
    /// Fallback IMDb rating string from `Card.rating` before full `TitleRatings` finishes loading
    /// (prevents layout jump when full multi-provider scores arrive).
    var fallbackImdbRating: String? = nil
    /// Metadata used to open official provider pages when scores are tapped on Title Detail.
    var titleName: String? = nil
    var kind: String = "movie"
    var imdbId: String? = nil
    var tmdbId: UInt64? = nil
    var malId: UInt32? = nil

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.openURL) private var openURL

    /// Returns `true` when any non-IMDb score is both enabled in settings and present on `ratings`.
    static func hasNonImdbScores(ratings: TitleRatings?, settings: PolarSettingsDocument) -> Bool {
        guard settings.ratingsEnabled, let r = ratings else { return false }
        return (settings.ratingsTmdb && r.tmdb != nil)
            || (settings.ratingsTrakt && r.trakt != nil)
            || (settings.ratingsLetterboxd && r.letterboxd != nil)
            || (settings.ratingsRottenTomatoes && r.rottenTomatoes != nil)
            || (settings.ratingsAudience && r.audience != nil)
            || (settings.ratingsMetacritic && r.metacritic != nil)
            || (settings.ratingsMal && r.mal != nil)
    }

    /// Formats the single IMDb score from `TitleRatings` or `Card.rating` fallback.
    static func formattedImdbScore(ratings: TitleRatings?, fallbackImdbRating: String?) -> String? {
        if let imdb = ratings?.imdb {
            return String(format: "%.1f", imdb)
        }
        guard let raw = fallbackImdbRating?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        if let parsed = ImdbRatingBadge.parsedScore(raw) {
            return String(format: "%.1f", parsed)
        }
        return raw
    }

    private var isLightSurface: Bool {
        !onArtwork && colorScheme == .light
    }

    private enum ProviderMark {
        case imdb
        case tmdb
        case trakt
        case letterboxd
        case rottenTomatoes(fresh: Bool)
        case audience(fresh: Bool)
        case metacritic(score: Int)
        case mal
    }

    private struct ScoreItem: Identifiable {
        let id: String
        let spokenName: String
        let value: String
        let mark: ProviderMark
    }

    private var resolvedImdbText: String? {
        if let imdb = ratings?.imdb {
            return String(format: "%.1f", imdb)
        }
        guard let raw = fallbackImdbRating?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        if let parsed = ImdbRatingBadge.parsedScore(raw) {
            return String(format: "%.1f", parsed)
        }
        return raw
    }

    private var items: [ScoreItem] {
        guard settings.ratingsEnabled else { return [] }
        let s = settings
        let r = ratings
        return [
            s.ratingsImdb ? resolvedImdbText.map {
                ScoreItem(id: "imdb", spokenName: "IMDb", value: $0, mark: .imdb)
            } : nil,
            s.ratingsTmdb ? r?.tmdb.map {
                ScoreItem(id: "tmdb", spokenName: "TMDB", value: "\($0)%", mark: .tmdb)
            } : nil,
            s.ratingsTrakt ? r?.trakt.map {
                ScoreItem(id: "trakt", spokenName: "Trakt", value: "\($0)%", mark: .trakt)
            } : nil,
            s.ratingsLetterboxd ? r?.letterboxd.map {
                ScoreItem(id: "letterboxd", spokenName: "Letterboxd", value: String(format: "%.1f", $0), mark: .letterboxd)
            } : nil,
            s.ratingsRottenTomatoes ? r?.rottenTomatoes.map { score in
                let fresh = score >= 60
                return ScoreItem(
                    id: "rt",
                    spokenName: fresh
                        ? PolarL10n.string("apple_detail.ratingRottenTomatoesFresh", defaultValue: "Rotten Tomatoes Fresh")
                        : PolarL10n.string("apple_detail.ratingRottenTomatoesRotten", defaultValue: "Rotten Tomatoes Rotten"),
                    value: "\(score)%",
                    mark: .rottenTomatoes(fresh: fresh)
                )
            } : nil,
            s.ratingsAudience ? r?.audience.map { score in
                let fresh = score >= 60
                return ScoreItem(
                    id: "audience",
                    spokenName: PolarL10n.string("apple_detail.ratingRottenTomatoesAudience", defaultValue: "Rotten Tomatoes Audience"),
                    value: "\(score)%",
                    mark: .audience(fresh: fresh)
                )
            } : nil,
            s.ratingsMetacritic ? r?.metacritic.map { score in
                ScoreItem(id: "metacritic", spokenName: "Metacritic", value: "\(score)", mark: .metacritic(score: Int(score)))
            } : nil,
            s.ratingsMal ? r?.mal.map {
                ScoreItem(id: "mal", spokenName: "MyAnimeList", value: String(format: "%.1f", $0), mark: .mal)
            } : nil,
        ].compactMap { $0 }
    }

    var body: some View {
        let scores = items
        if !scores.isEmpty {
            let flow = ScoreRowFlowLayout(
                horizontalSpacing: onArtwork ? 14 : 16,
                verticalSpacing: onArtwork ? 6 : 8,
                centered: onArtwork
            ) {
                ForEach(scores) { item in
                    scoreItemView(item)
                }
            }
            .accessibilityElement(children: .contain)

            if onArtwork {
                flow.dynamicTypeSize(...DynamicTypeSize.accessibility2)
            } else {
                flow
            }
        }
    }

    @ViewBuilder
    private func scoreItemView(_ item: ScoreItem) -> some View {
        if !onArtwork, let url = providerURL(for: item.mark) {
            Button {
                openURL(url)
            } label: {
                scoreCell(item)
                    .padding(.vertical, 4)
                    .contentShape(Rectangle())
            }
            .buttonStyle(PolarPressStyle(scale: 0.96, pressedOpacity: 0.72))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(item.spokenName) \(item.value)")
            .accessibilityHint(PolarL10n.format("apple_detail.opensProviderHint", defaultValue: "Opens %1$@", item.spokenName))
            .accessibilityAddTraits(.isLink)
        } else {
            scoreCell(item)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(item.spokenName) \(item.value)")
        }
    }

    private func scoreCell(_ item: ScoreItem) -> some View {
        HStack(spacing: 5) {
            markView(item.mark)
                .accessibilityHidden(true)
            Text(item.value)
                .font(.polar(13.5, weight: .semibold).monospacedDigit())
                .foregroundStyle(scoreColor(for: item.mark))
                .shadow(color: onArtwork ? .black.opacity(0.45) : .clear, radius: 3, y: 1)
        }
        .fixedSize()
    }

    private static let urlPathSegmentAllowed: CharacterSet = {
        var allowed = CharacterSet.urlPathAllowed
        allowed.remove(charactersIn: "/?#%;&+=")
        return allowed
    }()

    private func providerQueryURL(host: String, path: String, queryName: String, value: String) -> URL? {
        var components = URLComponents()
        components.scheme = "https"
        components.host = host
        components.path = path
        components.queryItems = [URLQueryItem(name: queryName, value: value)]
        if let encodedQuery = components.percentEncodedQuery {
            components.percentEncodedQuery = encodedQuery.replacingOccurrences(of: "+", with: "%2B")
        }
        return components.url
    }

    private func providerPathSearchURL(host: String, prefix: String, value: String) -> URL? {
        guard let encoded = value.addingPercentEncoding(withAllowedCharacters: Self.urlPathSegmentAllowed),
              !encoded.isEmpty else {
            return nil
        }
        var components = URLComponents()
        components.scheme = "https"
        components.host = host
        components.percentEncodedPath = "\(prefix)\(encoded)/"
        return components.url
    }

    private func providerURL(for mark: ProviderMark) -> URL? {
        let cleanImdb = imdbId.flatMap { $0.hasPrefix("tt") ? $0 : nil }
        let trimmedName = titleName?.trimmingCharacters(in: .whitespacesAndNewlines)
        let searchName = trimmedName.flatMap { $0.isEmpty ? nil : $0 }
        let isSeries = kind == "series"

        switch mark {
        case .imdb:
            if let cleanImdb {
                return URL(string: "https://www.imdb.com/title/\(cleanImdb)/")
            }
            return searchName.flatMap { providerQueryURL(host: "www.imdb.com", path: "/find/", queryName: "q", value: $0) }
        case .tmdb:
            if let tmdbId {
                return URL(string: "https://www.themoviedb.org/\(isSeries ? "tv" : "movie")/\(tmdbId)")
            }
            return searchName.flatMap { providerQueryURL(host: "www.themoviedb.org", path: "/search", queryName: "query", value: $0) }
        case .trakt:
            if let cleanImdb {
                return URL(string: "https://app.trakt.tv/\(isSeries ? "shows" : "movies")/\(cleanImdb)")
            }
            return searchName.flatMap { providerQueryURL(host: "trakt.tv", path: "/search", queryName: "query", value: $0) }
        case .letterboxd:
            if let cleanImdb, !isSeries {
                return URL(string: "https://letterboxd.com/imdb/\(cleanImdb)/")
            }
            return searchName.flatMap { providerPathSearchURL(host: "letterboxd.com", prefix: "/search/", value: $0) }
        case .rottenTomatoes, .audience:
            return searchName.flatMap { providerQueryURL(host: "www.rottentomatoes.com", path: "/search", queryName: "search", value: $0) }
        case .metacritic:
            return searchName.flatMap { providerPathSearchURL(host: "www.metacritic.com", prefix: "/search/", value: $0) }
        case .mal:
            if let malId {
                return URL(string: "https://myanimelist.net/anime/\(malId)")
            }
            return searchName.flatMap { providerQueryURL(host: "myanimelist.net", path: "/search/all", queryName: "q", value: $0) }
        }
    }

    private func scoreColor(for mark: ProviderMark) -> Color {
        switch mark {
        case .imdb:
            return isLightSurface ? Color(polarHex: "#8F6B00") : PolarColors.imdbGold
        case .tmdb:
            return isLightSurface ? Color(polarHex: "#007699") : Color(polarHex: "#01B4E4")
        case .trakt:
            return isLightSurface ? Color(polarHex: "#C6121A") : Color(polarHex: "#ED1C24")
        case .letterboxd:
            return onArtwork ? PolarColors.onArtworkInk : PolarColors.ink
        case let .rottenTomatoes(fresh), let .audience(fresh):
            if isLightSurface {
                return fresh ? Color(polarHex: "#C92405") : Color(polarHex: "#157A3C")
            }
            return fresh ? Color(polarHex: "#FA320A") : Color(polarHex: "#0AC855")
        case let .metacritic(score):
            if score >= 61 {
                return isLightSurface ? Color(polarHex: "#2B7A14") : Color(polarHex: "#66CC33")
            }
            if score >= 40 {
                return isLightSurface ? Color(polarHex: "#8F6500") : Color(polarHex: "#FFCC33")
            }
            return isLightSurface ? Color(polarHex: "#C62828") : Color(polarHex: "#FF4D4D")
        case .mal:
            return isLightSurface ? Color(polarHex: "#2E51A2") : Color(polarHex: "#6B96FF")
        }
    }

    private func markTint(for mark: ProviderMark) -> Color {
        switch mark {
        case .imdb:
            return isLightSurface ? Color(polarHex: "#B58500") : PolarColors.imdbGold
        case .tmdb:
            return isLightSurface ? Color(polarHex: "#0082A8") : Color(polarHex: "#01B4E4")
        case .trakt:
            return isLightSurface ? Color(polarHex: "#C6121A") : Color(polarHex: "#ED1C24")
        case .metacritic:
            return isLightSurface ? Color(polarHex: "#B07D00") : Color(polarHex: "#FFCC34")
        case .mal:
            return isLightSurface ? Color(polarHex: "#2E51A2") : Color(polarHex: "#6B96FF")
        case let .rottenTomatoes(fresh), let .audience(fresh):
            if isLightSurface {
                return fresh ? Color(polarHex: "#C92405") : Color(polarHex: "#157A3C")
            }
            return fresh ? Color(polarHex: "#FA320A") : Color(polarHex: "#0AC855")
        case .letterboxd:
            return onArtwork ? PolarColors.onArtworkInk : PolarColors.ink
        }
    }

    private func markView(_ mark: ProviderMark) -> some View {
        Group {
            switch mark {
            case .imdb:
                AspectFitSVGShape(cached: DesktopBrandPaths.imdbPath, viewBox: CGSize(width: 24, height: 24))
                    .fill(markTint(for: mark))
                    .frame(width: 17, height: 17)

            case .tmdb:
                AspectFitSVGShape(cached: DesktopBrandPaths.tmdbPath, viewBox: CGSize(width: 24, height: 24))
                    .fill(markTint(for: mark))
                    .frame(width: 17, height: 17)

            case .trakt:
                AspectFitSVGShape(cached: DesktopBrandPaths.traktPath, viewBox: CGSize(width: 24, height: 24))
                    .fill(markTint(for: mark))
                    .frame(width: 17, height: 17)

            case .letterboxd:
                LetterboxdDotsMark()
                    .frame(width: 19, height: 17)

            case let .rottenTomatoes(fresh):
                if fresh {
                    TomatoMark()
                        .frame(width: 17, height: 17)
                } else {
                    AspectFitSVGShape(cached: DesktopBrandPaths.splatPath, viewBox: CGSize(width: 16, height: 16))
                        .fill(markTint(for: mark))
                        .frame(width: 17, height: 17)
                }

            case let .audience(fresh):
                PopcornMark(spilled: !fresh, lightMode: isLightSurface)
                    .frame(width: 17, height: 17)

            case .metacritic:
                AspectFitSVGShape(cached: DesktopBrandPaths.metacriticPath, viewBox: CGSize(width: 24, height: 24))
                    .fill(markTint(for: mark))
                    .frame(width: 17, height: 17)

            case .mal:
                AspectFitSVGShape(cached: DesktopBrandPaths.myanimelistPath, viewBox: CGSize(width: 24, height: 24))
                    .fill(markTint(for: mark))
                    .frame(width: 17, height: 17)
            }
        }
        .environment(\.layoutDirection, .leftToRight)
    }
}

// MARK: - Aspect-Fit Pre-Parsed Vector Shape

private struct CachedSVGPath: @unchecked Sendable {
    let cgPath: CGPath
}

private struct AspectFitSVGShape: Shape {
    let cached: CachedSVGPath
    let viewBox: CGSize

    var layoutDirectionBehavior: LayoutDirectionBehavior { .fixed }

    func path(in rect: CGRect) -> Path {
        PolarSVGPath.aspectFitPath(from: cached.cgPath, in: rect, viewBox: viewBox)
    }
}

// MARK: - Exact Desktop Rating Vector Marks (`src/components/title/TitleDetails.tsx` & `BrandIcon.tsx`)

private struct LetterboxdDotsMark: View {
    var body: some View {
        Canvas { context, size in
            let s = min(size.width / 24.0, size.height / 24.0)
            let dx = (size.width - 24.0 * s) * 0.5
            let dy = (size.height - 24.0 * s) * 0.5
            let dots: [(CGFloat, Color)] = [
                (4.5, Color(polarHex: "#FF8000")),
                (12.0, Color(polarHex: "#00E054")),
                (19.5, Color(polarHex: "#40BCF4")),
            ]
            let r = 4.4 * s
            for (cx, color) in dots {
                let rect = CGRect(x: dx + cx * s - r, y: dy + 12.0 * s - r, width: r * 2, height: r * 2)
                context.fill(Path(ellipseIn: rect), with: .color(color))
            }
        }
    }
}

private struct TomatoMark: View {
    var body: some View {
        Canvas { context, size in
            let s = min(size.width, size.height) / 16.0
            let dx = (size.width - 16.0 * s) * 0.5
            let dy = (size.height - 16.0 * s) * 0.5
            let r = 6.25 * s
            let bodyRect = CGRect(x: dx + 8.0 * s - r, y: dy + 9.0 * s - r, width: r * 2, height: r * 2)
            context.fill(Path(ellipseIn: bodyRect), with: .color(Color(polarHex: "#FA320A")))

            let boxRect = CGRect(x: dx, y: dy, width: 16.0 * s, height: 16.0 * s)
            let stem = PolarSVGPath.aspectFitPath(
                from: DesktopBrandPaths.tomatoStemPath.cgPath,
                in: boxRect,
                viewBox: CGSize(width: 16, height: 16)
            )
            context.fill(stem, with: .color(Color(polarHex: "#00912D")))
        }
    }
}

private struct PopcornMark: View {
    let spilled: Bool
    var lightMode: Bool = false

    var body: some View {
        Canvas { context, size in
            let s = min(size.width, size.height) / 16.0
            let dx = (size.width - 16.0 * s) * 0.5
            let dy = (size.height - 16.0 * s) * 0.5

            context.translateBy(x: dx, y: dy)
            if spilled {
                context.translateBy(x: 8 * s, y: 9 * s)
                context.rotate(by: .degrees(-35))
                context.translateBy(x: -8 * s, y: -9 * s)
            }

            let kernel1: Color = spilled
                ? (lightMode ? Color(polarHex: "#157A3C") : Color(polarHex: "#0AC855"))
                : (lightMode ? Color(polarHex: "#D99B00") : Color(polarHex: "#FFD65C"))
            let kernelMid: Color = spilled
                ? (lightMode ? Color(polarHex: "#157A3C") : Color(polarHex: "#0AC855"))
                : (lightMode ? Color(polarHex: "#E8B923") : Color(polarHex: "#FFE9A3"))
            let stripeColor: Color = spilled
                ? (lightMode ? Color(polarHex: "#157A3C") : Color(polarHex: "#0AC855"))
                : (lightMode ? Color(polarHex: "#C92405") : Color(polarHex: "#FA320A"))
            let bucketFill: Color = lightMode ? Color(polarHex: "#ECECF0") : .white

            func fillCircle(cx: CGFloat, cy: CGFloat, r: CGFloat, color: Color) {
                let rect = CGRect(x: (cx - r) * s, y: (cy - r) * s, width: r * 2 * s, height: r * 2 * s)
                context.fill(Path(ellipseIn: rect), with: .color(color))
                if lightMode && !spilled {
                    context.stroke(
                        Path(ellipseIn: rect),
                        with: .color(Color(polarHex: "#1D1D1F").opacity(0.18)),
                        lineWidth: max(0.5, 0.55 * s)
                    )
                }
            }

            fillCircle(cx: 4.6, cy: 5.6, r: 2.1, color: kernel1)
            fillCircle(cx: 8.0, cy: 4.3, r: 2.5, color: kernelMid)
            fillCircle(cx: 11.4, cy: 5.6, r: 2.1, color: kernel1)

            let boxRect = CGRect(x: 0, y: 0, width: 16 * s, height: 16 * s)
            let bucket = PolarSVGPath.aspectFitPath(
                from: DesktopBrandPaths.popcornBucketPath.cgPath,
                in: boxRect,
                viewBox: CGSize(width: 16, height: 16)
            )
            context.fill(bucket, with: .color(bucketFill))

            let stripes = PolarSVGPath.aspectFitPath(
                from: DesktopBrandPaths.popcornStripesPath.cgPath,
                in: boxRect,
                viewBox: CGSize(width: 16, height: 16)
            )
            context.fill(stripes, with: .color(stripeColor))

            if lightMode {
                context.stroke(
                    bucket,
                    with: .color(Color(polarHex: "#1D1D1F").opacity(0.32)),
                    lineWidth: max(0.65, 0.85 * s)
                )
            }
        }
    }
}

/// Wrapping flex-row layout mirroring `.score-row { display: flex; flex-wrap: wrap; }` (`src/styles/detail.css`).
private struct ScoreRowFlowLayout: Layout {
    var horizontalSpacing: CGFloat
    var verticalSpacing: CGFloat
    var centered: Bool

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        let rows = buildRows(maxWidth: maxWidth, subviews: subviews)
        let totalHeight = rows.reduce(CGFloat(0)) { $0 + $1.height }
            + CGFloat(max(0, rows.count - 1)) * verticalSpacing
        let maxRowWidth = rows.map(\.width).max() ?? 0
        return CGSize(width: min(maxWidth, maxRowWidth), height: totalHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let rows = buildRows(maxWidth: bounds.width, subviews: subviews)
        var y = bounds.minY
        for row in rows {
            var x = centered ? bounds.minX + max(0, (bounds.width - row.width) * 0.5) : bounds.minX
            for (index, size) in row.items {
                let itemY = y + (row.height - size.height) * 0.5
                subviews[index].place(at: CGPoint(x: x, y: itemY), proposal: ProposedViewSize(size))
                x += size.width + horizontalSpacing
            }
            y += row.height + verticalSpacing
        }
    }

    private struct Row {
        var items: [(Int, CGSize)] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func buildRows(maxWidth: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = []
        var current = Row()
        for (idx, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            let needed = current.items.isEmpty ? size.width : current.width + horizontalSpacing + size.width
            if !current.items.isEmpty && needed > maxWidth {
                rows.append(current)
                current = Row()
            }
            current.width = current.items.isEmpty ? size.width : current.width + horizontalSpacing + size.width
            current.height = max(current.height, size.height)
            current.items.append((idx, size))
        }
        if !current.items.isEmpty {
            rows.append(current)
        }
        return rows
    }
}

/// Simple Icons (CC0) & desktop TitleDetails paths copied verbatim from `src/components/BrandIcon.tsx`
/// and `src/components/title/TitleDetails.tsx`, pre-parsed once into `CGPath`.
private enum DesktopBrandPaths {
    static let imdb = "M22.3781 0H1.6218C.7411.0583.0587.7437.0018 1.5953l-.001 20.783c.0585.8761.7125 1.543 1.5559 1.6191A.337.337 0 0 0 1.6016 24h20.7971a.4579.4579 0 0 0 .0437-.002c.8727-.0768 1.5568-.8271 1.5568-1.7085V1.7098c0-.8914-.696-1.6416-1.584-1.7078A.3294.3294 0 0 0 22.3781 0zm0 .496a1.2144 1.2144 0 0 1 1.1252 1.2139v20.5797c0 .6377-.4875 1.1602-1.1045 1.2145H1.6016c-.5967-.0543-1.0645-.5297-1.1053-1.1258V1.6284C.5371 1.0185 1.0184.5364 1.6217.496h20.7564zM4.7954 8.2603v7.3636H2.8899V8.2603h1.9055zm6.5367 0v7.3636H9.6707v-4.9704l-.6711 4.9704H7.813l-.6986-4.8618-.0066 4.8618h-1.668V8.2603h2.468c.0748.4476.1492.9694.2307 1.5734l.2712 1.8713.4407-3.4447h2.4817zm2.9772 1.3289c.0742.0404.122.108.1417.2034.0279.0953.0345.3118.0345.6442v2.8548c0 .4881-.0345.7867-.0955.8954-.0609.1152-.2304.1695-.5018.1695V9.5211c.204 0 .3457.0205.4211.0681zm-.0211 6.0347c.4543 0 .8006-.0265 1.0245-.0742.2304-.0477.4204-.1357.5694-.2648.1556-.1218.2642-.298.3251-.5219.0611-.2238.1021-.6648.1021-1.3224v-2.5832c0-.6986-.0271-1.1668-.0742-1.4039-.041-.237-.1431-.4543-.3126-.6437-.1695-.1973-.4198-.3324-.7456-.421-.3191-.0808-.8542-.1285-1.7694-.1285h-1.4244v7.3636h2.3051zm5.14-1.7827c0 .3523-.0199.5762-.0544.6708-.033.0947-.1894.1424-.3046.1424-.1086 0-.19-.0477-.2238-.1351-.041-.0887-.0609-.2986-.0609-.6238v-1.9469c0-.3324.0199-.5423.0543-.6237.0338-.0808.1086-.122.2171-.122.1153 0 .2709.0412.3114.1425.041.0947.0609.2986.0609.6032v1.8926zm-2.4747-5.5809v7.3636h1.7157l.1152-.4675c.1556.1894.3251.3324.5152.4271.1828.0881.4608.1357.678.1357.3047 0 .5629-.0748.7802-.237.2165-.1562.3589-.3462.4198-.5628.0543-.2173.0887-.543.0887-.9841v-2.0675c0-.4409-.0139-.7324-.0344-.8681-.0199-.1357-.0742-.2781-.1695-.4204-.1021-.1425-.2437-.251-.4272-.3325-.1834-.0742-.3999-.1152-.6576-.1152-.2172 0-.4952.0477-.6846.1285-.1835.0887-.353.2238-.5086.4007V8.2603h-1.8309z"

    static let trakt = "m15.082 15.107-.73-.73 9.578-9.583a4.499 4.499 0 0 0-.115-.575L13.662 14.382l1.08 1.08-.73.73-1.81-1.81L23.422 3.144c-.075-.15-.155-.3-.25-.44L11.508 14.377l2.154 2.155-.73.73-7.193-7.199.73-.73 4.309 4.31L22.546 1.86A5.618 5.618 0 0 0 18.362 0H5.635A5.637 5.637 0 0 0 0 5.634V18.37A5.632 5.632 0 0 0 5.635 24h12.732C21.477 24 24 21.48 24 18.37V6.19l-8.913 8.918zm-4.314-2.155L6.814 8.988l.73-.73 3.954 3.96zm1.075-1.084-3.954-3.96.73-.73 3.959 3.96zm9.853 5.688a4.141 4.141 0 0 1-4.14 4.14H6.438a4.144 4.144 0 0 1-4.139-4.14V6.438A4.141 4.141 0 0 1 6.44 2.3h10.387v1.04H6.438c-1.71 0-3.099 1.39-3.099 3.1V17.55c0 1.71 1.39 3.105 3.1 3.105h11.117c1.71 0 3.1-1.395 3.1-3.105v-1.754h1.04v1.754z"

    static let metacritic = "M11.99 0A12 12 0 1 0 24 12v-.014A12 12 0 0 0 11.99 0Zm-.055 2.564a9.399 9.399 0 0 1 9.407 9.389v.01a9.399 9.399 0 1 1-9.408-9.399Zm-1.61 17.198 2.046-2.046-3.94-3.94c-.165-.166-.345-.373-.442-.608-.221-.47-.318-1.203.221-1.742.664-.664 1.548-.387 2.406.47l3.788 3.788 2.046-2.046-3.954-3.954a2.48 2.48 0 0 1-.456-.622c-.263-.539-.25-1.216.235-1.7.677-.678 1.562-.429 2.544.553l3.677 3.677 2.046-2.046-3.982-3.982c-2.018-2.018-3.912-1.949-5.212-.65-.498.499-.802 1.024-.954 1.618a4.026 4.026 0 0 0-.055 1.686l-.027.028c-.996-.414-2.13-.166-3 .705-1.162 1.161-1.12 2.392-.982 3.11l-.042.043-1.009-.816-1.77 1.77a64.1 64.1 0 0 1 2.213 2.1z"

    static let myanimelist = "M8.273 7.247v8.423l-2.103-.003v-5.216l-2.03 2.404-1.989-2.458-.02 5.285H.001L0 7.247h2.203l1.865 2.545 2.015-2.546 2.19.001zm8.628 2.069l.025 6.335h-2.365l-.008-2.871h-2.8c.07.499.21 1.266.417 1.779.155.381.298.751.583 1.128l-1.705 1.125c-.349-.636-.622-1.337-.878-2.082a9.296 9.296 0 0 1-.507-2.179c-.085-.75-.097-1.471.107-2.212a3.908 3.908 0 0 1 1.161-1.866c.313-.293.749-.5 1.1-.687.351-.187.743-.264 1.107-.359a7.405 7.405 0 0 1 1.191-.183c.398-.034 1.107-.066 2.39-.028l.545 1.749H14.51c-.593.008-.878.001-1.341.209a2.236 2.236 0 0 0-1.278 1.92l2.663.033.038-1.81h2.309zm3.992-2.099v6.627l3.107.032-.43 1.775h-4.807V7.187l2.13.03z"

    static let tmdb = "M6.62 12a2.291 2.291 0 0 1 2.292-2.295h-.013A2.291 2.291 0 0 1 11.189 12a2.291 2.291 0 0 1-2.29 2.291h.013A2.291 2.291 0 0 1 6.62 12zm10.72-4.062h4.266a2.291 2.291 0 0 0 2.29-2.291 2.291 2.291 0 0 0-2.29-2.296H17.34a2.291 2.291 0 0 0-2.291 2.296 2.291 2.291 0 0 0 2.29 2.29zM2.688 20.645h8.285a2.291 2.291 0 0 0 2.291-2.292 2.291 2.291 0 0 0-2.29-2.295H2.687a2.291 2.291 0 0 0-2.291 2.295 2.291 2.291 0 0 0 2.29 2.292zm10.881-6.354h.81l1.894-4.586H15.19l-1.154 3.008h-.013l-1.135-3.008h-1.154zm4.208 0h1.011V9.705h-1.011zm2.878 0h3.235v-.93h-2.223v-.933h1.99v-.934h-1.99v-.855h2.107v-.934h-3.112zM1.31 7.941h1.01V4.247h1.31v-.895H0v.895h1.31zm3.747 0h1.011V5.959h1.958v1.984h1.011v-4.59h-1.01v1.711H6.061V3.351H5.057zm5.348 0h3.242v-.933H11.41v-.934h1.99v-.933h-1.99v-.856h2.107v-.934h-3.112zM.162 14.296h1.005v-3.52h.013l1.167 3.52h.765l1.206-3.52h.013v3.52h1.011v-4.59H3.82L2.755 12.7h-.013L1.686 9.705H.156zm14.534 6.353h1.641a3.188 3.188 0 0 0 .98-.149 2.531 2.531 0 0 0 .824-.437 2.123 2.123 0 0 0 .567-.713 2.193 2.193 0 0 0 .223-.983 2.399 2.399 0 0 0-.218-1.07 1.958 1.958 0 0 0-.586-.716 2.405 2.405 0 0 0-.873-.392 4.349 4.349 0 0 0-1.046-.13h-1.519zm1.013-3.656h.596a2.26 2.26 0 0 1 .606.08 1.514 1.514 0 0 1 .503.244 1.167 1.167 0 0 1 .34.412 1.28 1.28 0 0 1 .13.587 1.546 1.546 0 0 1-.13.658 1.127 1.127 0 0 1-.347.433 1.41 1.41 0 0 1-.518.238 2.797 2.797 0 0 1-.649.07h-.538zm4.686 3.656h1.88a2.997 2.997 0 0 0 .613-.064 1.735 1.735 0 0 0 .554-.214 1.221 1.221 0 0 0 .402-.39 1.105 1.105 0 0 0 .155-.606 1.188 1.188 0 0 0-.071-.415 1.01 1.01 0 0 0-.204-.34 1.087 1.087 0 0 0-.317-.24 1.297 1.297 0 0 0-.413-.13v-.012a1.203 1.203 0 0 0 .575-.366.962.962 0 0 0 .216-.648 1.081 1.081 0 0 0-.149-.603 1.022 1.022 0 0 0-.389-.354 1.673 1.673 0 0 0-.54-.169 4.463 4.463 0 0 0-.6-.041h-1.712zm1.011-3.734h.687a1.4 1.4 0 0 1 .24.022.748.748 0 0 1 .22.075.432.432 0 0 1 .16.147.418.418 0 0 1 .061.236.47.47 0 0 1-.055.233.433.433 0 0 1-.146.156.62.62 0 0 1-.204.084 1.058 1.058 0 0 1-.23.026h-.745zm0 1.835h.765a1.96 1.96 0 0 1 .266.02 1.015 1.015 0 0 1 .26.07.519.519 0 0 1 .204.152.406.406 0 0 1 .08.26.481.481 0 0 1-.06.253.519.519 0 0 1-.16.168.62.62 0 0 1-.217.09 1.155 1.155 0 0 1-.237.027H21.4z"

    static let tomatoStem = "M8 3.6c-.9-1.3-2.4-1.6-3.4-1.1 1 .3 1.6.9 1.9 1.6-1.2-.2-2.2.2-2.8 1 1.3-.2 2.4.1 3.1.8.3-.6.7-.9 1.2-1 .5.1.9.4 1.2 1 .7-.7 1.8-1 3.1-.8-.6-.8-1.6-1.2-2.8-1 .4-.8 1-1.3 1.9-1.6-1-.5-2.5-.2-3.4 1.1Z"

    static let splat = "M8.2 1.5c.7 1.6.4 2.6 1.3 2.8 1 .2 1.6-1.4 3-1.2-.5 1.4-1.6 2-1 2.8.7.8 2.2-.2 3.1.6-1.3.8-2.4.6-2.3 1.6 0 1 1.7 1.3 1.7 2.6-1.4-.3-2-1.4-2.9-.8-.8.6.2 2.2-.6 3.2-.9-1.2-.6-2.5-1.6-2.6-1 0-1.2 1.6-2.6 2 .2-1.5 1.3-2.1.7-2.9-.6-.8-2.2.2-3.4-.5 1.2-.8 2.5-.8 2.5-1.7 0-.9-1.6-1-2.3-2.3 1.5 0 2.2.9 3 .4.8-.6.1-2 .4-3.5 1 .9 1 2.2 1.9 2.1.8-.1.6-1.5 1.8-3.7Z"

    static let imdbPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: imdb))
    static let traktPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: trakt))
    static let metacriticPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: metacritic))
    static let myanimelistPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: myanimelist))
    static let tmdbPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: tmdb))
    static let tomatoStemPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: tomatoStem))
    static let splatPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: splat))
    static let popcornBucketPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: "M2.8 6.6h10.4l-1.4 8.4H4.2z"))
    static let popcornStripesPath = CachedSVGPath(cgPath: PolarSVGPath.cgPath(from: "M5 6.6h1.7l.4 8.4H5.6zM9.3 6.6H11l-.6 8.4H8.9z"))
}
