import PolarFFI
import SwiftUI

/// 2:3 vertical poster card used on Home poster shelves, Discover grids, Search, and Library.
public struct PosterCard: View {
    public let card: Card
    public let isSaved: Bool
    public let showCaption: Bool
    public let fallbackPosterURL: String?
    public let logoURL: String?
    public let overlayTitleOnTextlessArt: Bool

    public init(
        card: Card,
        isSaved: Bool = false,
        showCaption: Bool = true,
        fallbackPosterURL: String? = nil,
        logoURL: String? = nil,
        overlayTitleOnTextlessArt: Bool = false
    ) {
        self.card = card
        self.isSaved = isSaved
        self.showCaption = showCaption
        self.fallbackPosterURL = fallbackPosterURL
        self.logoURL = logoURL
        self.overlayTitleOnTextlessArt = overlayTitleOnTextlessArt
    }

    @Environment(\.polarCardStyle) private var style
    @State private var resolvedPosterURL: String?

    private var primaryPosterURL: String? {
        card.poster ?? card.background
    }

    private var validResolvedPosterURL: String? {
        guard let resolvedPosterURL else { return nil }
        if resolvedPosterURL == primaryPosterURL || resolvedPosterURL == fallbackPosterURL {
            return resolvedPosterURL
        }
        return nil
    }

    private var displayedPosterURL: String? {
        validResolvedPosterURL ?? primaryPosterURL ?? fallbackPosterURL
    }

    private var effectiveLogoURL: String? {
        if let logoURL, !logoURL.isEmpty { return logoURL }
        if let cardLogo = card.logo, !cardLogo.isEmpty { return cardLogo }
        return nil
    }

    private static func isTextlessPosterURL(_ urlString: String?) -> Bool {
        guard let urlString, !urlString.isEmpty else { return false }
        // AniList cover artwork is textless key art without baked-in title typography.
        return urlString.lowercased().contains("anilist.co")
    }

    private var shouldShowTextlessOverlay: Bool {
        guard overlayTitleOnTextlessArt, !style.showTitles else { return false }
        if let resolved = validResolvedPosterURL {
            return Self.isTextlessPosterURL(resolved)
        }
        return Self.isTextlessPosterURL(primaryPosterURL ?? fallbackPosterURL)
    }

    private var accessibilitySummary: String {
        var parts = [card.name]
        if let year = card.releaseInfo, !year.isEmpty {
            parts.append(year)
        }
        if style.ratingsShown, let rating = card.rating, !rating.isEmpty {
            parts.append("Rated \(rating)")
        }
        if isSaved {
            parts.append("In Library")
        }
        return parts.joined(separator: ", ")
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ZStack(alignment: .topTrailing) {
                PolarImage(
                    url: primaryPosterURL,
                    fallbackURL: fallbackPosterURL,
                    maxPixelSize: 420,
                    onResolvedURL: { resolved in
                        if resolvedPosterURL != resolved {
                            resolvedPosterURL = resolved
                        }
                    }
                )
                .aspectRatio(2.0 / 3.0, contentMode: .fill)
                .frame(maxWidth: .infinity)
                .clipped()
                .overlay(alignment: .bottom) {
                    if shouldShowTextlessOverlay {
                        ZStack(alignment: .bottom) {
                            LinearGradient(
                                stops: [
                                    .init(color: .clear, location: 0.42),
                                    .init(color: Color.black.opacity(0.45), location: 0.68),
                                    .init(color: Color.black.opacity(0.86), location: 1.0),
                                ],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                            PolarTitleLogo(
                                logoURL: effectiveLogoURL,
                                backdropURL: displayedPosterURL,
                                title: card.name,
                                spot: .posterCard,
                                maxHeight: 28,
                                alignment: .center,
                                fallbackFont: .polar(12, weight: .bold)
                            )
                            .frame(maxWidth: .infinity, alignment: .center)
                            .padding(.horizontal, 6)
                            .padding(.bottom, 8)
                        }
                        .allowsHitTesting(false)
                    }
                }

                HStack(spacing: 4) {
                    if isSaved {
                        Image(systemName: "bookmark.fill")
                            .font(.polar(10, weight: .semibold))
                            .foregroundStyle(PolarColors.onArtworkInk)
                            .padding(5)
                            .background(PolarColors.onArtworkScrim, in: Circle())
                            .overlay(Circle().strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.5))
                    }
                    if style.ratingsShown, style.ratingOnPoster, let rating = card.rating, !rating.isEmpty {
                        ImdbRatingBadge(rating: rating)
                    }
                }
                .padding(5)
            }
            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .drawerArt(cornerRadius: PolarRadii.poster)

            let showDetails = style.showTitles && style.showDetails
            if showCaption && (style.showTitles || showDetails || (style.ratingsShown && !style.ratingOnPoster && !(card.rating ?? "").isEmpty)) {
                VStack(alignment: .leading, spacing: 2) {
                    if style.showTitles {
                        Text(card.name)
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                    }
                    HStack(spacing: 6) {
                        if showDetails, let year = card.releaseInfo, !year.isEmpty {
                            Text(year)
                                .font(.polar(.caption2))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .lineLimit(1)
                        }
                        if style.ratingsShown, !style.ratingOnPoster, let rating = card.rating, !rating.isEmpty {
                            HStack(spacing: 2) {
                                Image(systemName: "star.fill")
                                    .font(.polar(8, weight: .bold))
                                    .foregroundStyle(PolarColors.imdbGold)
                                Text(rating)
                                    .font(.polar(.caption2, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        }
                    }
                }
            }
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilitySummary)
    }
}

/// 16:9 landscape artwork card used for Continue Watching and landscape Home shelves.
/// Displays the title's vector/artwork logo (`PolarTitleLogo`) when available instead of plain text.
public struct LandscapeCard: View {
    public let title: String
    public let subtitle: String?
    public let imageURL: String?
    public let logoURL: String?
    public let rating: String?
    public let progress: Double?

    public init(
        title: String,
        subtitle: String? = nil,
        imageURL: String?,
        logoURL: String? = nil,
        rating: String? = nil,
        progress: Double? = nil
    ) {
        self.title = title
        self.subtitle = subtitle
        self.imageURL = imageURL
        self.logoURL = logoURL
        self.rating = rating
        self.progress = progress
    }

    @Environment(\.polarCardStyle) private var style
    @Environment(\.polarAccent) private var accent

    private var accessibilitySummary: String {
        var parts = [title]
        if let subtitle, !subtitle.isEmpty {
            parts.append(subtitle)
        }
        if style.ratingsShown, let rating, !rating.isEmpty {
            parts.append("Rated \(rating)")
        }
        if let progress, progress > 0 {
            let pct = Int((min(max(progress, 0), 1) * 100).rounded())
            parts.append("\(pct) percent watched")
        }
        return parts.joined(separator: ", ")
    }

    public var body: some View {
        ZStack(alignment: .bottomLeading) {
            PolarImage(url: imageURL, maxPixelSize: 640)
                .aspectRatio(16.0 / 9.0, contentMode: .fill)
                .frame(maxWidth: .infinity)
                .clipped()

            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.25),
                    .init(color: Color.black.opacity(0.38), location: 0.62),
                    .init(color: Color.black.opacity(0.88), location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )

            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .bottom) {
                    VStack(alignment: .leading, spacing: 3) {
                        if let logoURL, !logoURL.isEmpty {
                            PolarTitleLogo(
                                logoURL: logoURL,
                                backdropURL: imageURL,
                                title: title,
                                spot: .landscapeCard,
                                maxHeight: 34,
                                alignment: .leading,
                                fallbackFont: .polar(.subheadline, weight: .semibold)
                            )
                            .frame(maxWidth: 168, alignment: .leading)
                        } else {
                            Text(title)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.onArtworkInk)
                                .shadow(color: .black.opacity(0.65), radius: 3, y: 1)
                                .lineLimit(1)
                        }
                        if (progress != nil || (logoURL == nil && style.showTitles && style.showDetails)), let subtitle, !subtitle.isEmpty {
                            Text(subtitle)
                                .font(.polar(.caption2))
                                .foregroundStyle(PolarColors.onArtworkSecondary)
                                .shadow(color: .black.opacity(0.55), radius: 2, y: 1)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 6)
                    if style.ratingsShown, let rating, !rating.isEmpty {
                        ImdbRatingBadge(rating: rating)
                    }
                }

                if let progress, progress > 0 {
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.white.opacity(0.26))
                            Capsule()
                                .fill(accent)
                                .frame(width: geo.size.width * min(max(progress, 0.02), 1.0))
                        }
                    }
                    .frame(height: 3)
                    .padding(.top, 2)
                }
            }
            .padding(10)
        }
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.5)
        )
        .drawerArt(cornerRadius: 8)
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilitySummary)
    }
}

/// Apple TV-style 16:9 Continue Watching card with true progressive bottom blur, title logo overlay,
/// inline white progress bar + episode/remaining metadata (`S1, E1 · 56m`), and trailing `•••` menu.
public struct AppleTVContinueWatchingCard<MenuContent: View>: View {
    public let title: String
    public let metadata: String
    public let imageURL: String?
    public let logoURL: String?
    public let progress: Double
    private let hasMenu: Bool
    @ViewBuilder private let menuContent: () -> MenuContent

    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    public init(
        title: String,
        metadata: String,
        imageURL: String?,
        logoURL: String? = nil,
        progress: Double,
        @ViewBuilder menuContent: @escaping () -> MenuContent
    ) {
        self.title = title
        self.metadata = metadata
        self.imageURL = imageURL
        self.logoURL = logoURL
        self.progress = progress
        self.hasMenu = MenuContent.self != EmptyView.self
        self.menuContent = menuContent
    }

    /// Formats Continue Watching metadata in Apple TV's concise style: `"S1, E1 · 56m"` or `"56m"`.
    public static func formatMetadata(
        season: UInt32?,
        episode: UInt32?,
        position: Double,
        duration: Double
    ) -> String {
        var parts: [String] = []
        if let season, let episode {
            parts.append("S\(season), E\(episode)")
        }
        if duration > 0 {
            let remainingMin = max(1, Int(((max(0, duration - position)) / 60.0).rounded()))
            if remainingMin >= 60 {
                let h = remainingMin / 60
                let m = remainingMin % 60
                parts.append(m > 0 ? "\(h)h \(m)m" : "\(h)h")
            } else {
                parts.append("\(remainingMin)m")
            }
        }
        return parts.joined(separator: " · ")
    }

    private var accessibilitySummary: String {
        var parts = [title]
        if !metadata.isEmpty { parts.append(metadata) }
        if progress > 0 {
            let pct = Int((min(max(progress, 0), 1) * 100).rounded())
            parts.append("\(pct) percent watched")
        }
        return parts.joined(separator: ", ")
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        let clampedProgress = min(max(progress, 0.08), 1.0)

        ZStack(alignment: .bottomLeading) {
            // Sharp base artwork
            PolarImage(url: imageURL, maxPixelSize: 640)
                .aspectRatio(16.0 / 9.0, contentMode: .fill)
                .frame(maxWidth: .infinity)
                .clipped()

            // True progressive bottom blur (sharp top ~50%, smoothly frosted across bottom ~45%)
            if !reduceTransparency {
                PolarImage(url: imageURL, maxPixelSize: 360)
                    .aspectRatio(16.0 / 9.0, contentMode: .fill)
                    .frame(maxWidth: .infinity)
                    .scaleEffect(1.08)
                    .blur(radius: 14)
                    .clipped()
                    .mask(
                        LinearGradient(
                            stops: [
                                .init(color: .clear, location: 0.44),
                                .init(color: .black.opacity(0.42), location: 0.66),
                                .init(color: .black.opacity(0.92), location: 0.84),
                                .init(color: .black, location: 1.0),
                            ],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                    .allowsHitTesting(false)
            }

            // Soft bottom legibility scrim (keeps white text & progress crisp even over bright skies)
            LinearGradient(
                stops: [
                    .init(color: .clear, location: 0.44),
                    .init(color: Color.black.opacity(reduceTransparency ? 0.56 : 0.24), location: 0.70),
                    .init(color: Color.black.opacity(reduceTransparency ? 0.86 : 0.54), location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .allowsHitTesting(false)

            // Artwork title logo (sits cleanly above the bottom control bar)
            VStack(alignment: .leading, spacing: 0) {
                Spacer(minLength: 0)
                if let logoURL, !logoURL.isEmpty {
                    PolarTitleLogo(
                        logoURL: logoURL,
                        backdropURL: imageURL,
                        title: title,
                        spot: .landscapeCard,
                        maxHeight: 38,
                        alignment: .leading,
                        fallbackFont: .polar(.headline, weight: .bold)
                    )
                    .frame(maxWidth: 185, alignment: .leading)
                } else {
                    Text(title)
                        .font(.polar(.headline, weight: .bold))
                        .foregroundStyle(PolarColors.onArtworkInk)
                        .shadow(color: .black.opacity(0.55), radius: 4, y: 1.5)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 14)
            .padding(.bottom, 42)
            .allowsHitTesting(false)

            // Single Apple TV bottom control row: ▶  [===   ]  S1, E1 · 56m        •••
            HStack(spacing: 8) {
                Image(systemName: "play.fill")
                    .font(.system(size: 11.5, weight: .bold))
                    .foregroundStyle(Color.white)

                ZStack(alignment: .leading) {
                    Capsule()
                        .fill(Color.white.opacity(0.34))
                    Capsule()
                        .fill(Color.white)
                        .frame(width: 48 * clampedProgress)
                }
                .frame(width: 48, height: 4.5)

                if !metadata.isEmpty {
                    Text(metadata)
                        .font(.polar(13.5, weight: .semibold).monospacedDigit())
                        .foregroundStyle(Color.white.opacity(0.95))
                        .lineLimit(1)
                }

                Spacer(minLength: 4)

                if hasMenu {
                    Menu {
                        menuContent()
                    } label: {
                        Image(systemName: "ellipsis")
                            .font(.system(size: 15, weight: .bold))
                            .foregroundStyle(Color.white.opacity(0.92))
                            .frame(width: 32, height: 32)
                            .contentShape(Rectangle())
                    }
                    .accessibilityLabel("More options for \(title)")
                }
            }
            .shadow(color: .black.opacity(0.35), radius: 3, y: 1)
            .padding(.leading, 14)
            .padding(.trailing, hasMenu ? 8 : 14)
            .padding(.bottom, hasMenu ? 6 : 12)
        }
        .aspectRatio(16.0 / 9.0, contentMode: .fit)
        .clipShape(shape)
        .overlay(
            shape.strokeBorder(Color.white.opacity(0.14), lineWidth: 0.67)
        )
        .drawerArt(cornerRadius: 16)
        .contentShape(shape)
        .accessibilityElement(children: hasMenu ? .contain : .ignore)
        .accessibilityLabel(accessibilitySummary)
    }
}

public extension AppleTVContinueWatchingCard where MenuContent == EmptyView {
    init(
        title: String,
        metadata: String,
        imageURL: String?,
        logoURL: String? = nil,
        progress: Double
    ) {
        self.init(
            title: title,
            metadata: metadata,
            imageURL: imageURL,
            logoURL: logoURL,
            progress: progress,
            menuContent: { EmptyView() }
        )
    }
}
