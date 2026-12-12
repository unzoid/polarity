import PolarFFI
import SwiftUI

private enum CardArtworkPalette {
    static let fallbackTop = Color(red: 43.0 / 255.0, green: 43.0 / 255.0, blue: 43.0 / 255.0)       // #2B2B2B
    static let fallbackBottom = Color(red: 22.0 / 255.0, green: 22.0 / 255.0, blue: 22.0 / 255.0)    // #161616
    static let progressTrack = Color(red: 128.0 / 255.0, green: 128.0 / 255.0, blue: 128.0 / 255.0).opacity(0.75)
    static let overflowFill = Color(red: 18.0 / 255.0, green: 18.0 / 255.0, blue: 20.0 / 255.0).opacity(0.68)

    static var fallbackGradient: LinearGradient {
        LinearGradient(
            colors: [fallbackTop, fallbackBottom],
            startPoint: .topLeading,
            endPoint: .bottomTrailing
        )
    }

    static var landscapeShade: LinearGradient {
        LinearGradient(
            stops: [
                .init(color: Color.black.opacity(0.82), location: 0.00),
                .init(color: Color.black.opacity(0.52), location: 0.30),
                .init(color: Color.black.opacity(0.16), location: 0.58),
                .init(color: .clear, location: 0.82),
            ],
            startPoint: .bottom,
            endPoint: .top
        )
    }
}

/// Places a progress fill bar to an exact fraction of the available track width without `GeometryReader`.
private struct ProportionalProgressFillLayout: Layout {
    let fraction: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions(by: CGSize(width: 0, height: 3))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let subview = subviews.first else { return }
        let fillWidth = bounds.width * min(max(fraction, 0), 1)
        subview.place(
            at: CGPoint(x: bounds.minX, y: bounds.minY),
            anchor: .topLeading,
            proposal: ProposedViewSize(width: fillWidth, height: bounds.height)
        )
    }
}

/// Constrains a bottom-leading landscape card overlay (title logo or display headline) to a fraction
/// of the card's width without allocating a per-cell `GeometryReader`.
private struct BottomLeadingFractionalWidthLayout: Layout {
    let widthFraction: CGFloat
    let maxHeight: CGFloat?
    let horizontalInset: CGFloat
    let bottomInset: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        proposal.replacingUnspecifiedDimensions(by: .zero)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        guard let subview = subviews.first else { return }
        let maxAvailableWidth = max(0, bounds.width - horizontalInset * 2)
        let targetWidth = min(maxAvailableWidth, max(0, bounds.width * widthFraction))
        let maxAvailableHeight = max(0, bounds.height - bottomInset)
        let targetHeight = maxHeight.map { min(maxAvailableHeight, $0) }
        let childProposal = ProposedViewSize(width: targetWidth, height: targetHeight)
        let fitted = subview.sizeThatFits(childProposal)
        let placedWidth = min(fitted.width, targetWidth)
        let placedHeight = targetHeight.map { min(fitted.height, $0) } ?? min(fitted.height, maxAvailableHeight)
        subview.place(
            at: CGPoint(x: bounds.minX + horizontalInset, y: bounds.maxY - bottomInset),
            anchor: .bottomLeading,
            proposal: ProposedViewSize(width: placedWidth, height: placedHeight)
        )
    }
}

private extension View {
    @ViewBuilder
    func polarCardHoverEffect(cornerRadius: CGFloat) -> some View {
        #if os(iOS)
        self
            .contentShape(.hoverEffect, RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .hoverEffect(.highlight)
        #else
        self
        #endif
    }
}

/// Compact inline star + rating display for under-poster captions (honours `ratingColors` and percentage scores).
public struct PolarInlineRating: View {
    public let rating: String

    @Environment(\.polarCardStyle) private var style

    public init(rating: String) {
        self.rating = rating
    }

    private static func numericScore(from raw: String) -> Double? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasSuffix("%"), let pct = Double(trimmed.dropLast()) {
            return pct / 10.0
        }
        return Double(trimmed)
    }

    public var body: some View {
        let colored = style.ratingColors ? Self.numericScore(from: rating).map(ImdbRatingBadge.scale) : nil
        if let colored {
            HStack(spacing: 2) {
                Image(systemName: "star.fill")
                    .font(.polar(8, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(colored.ink)
                Text(rating)
                    .font(.polar(11, weight: .semibold, relativeTo: .caption2).monospacedDigit())
                    .foregroundStyle(colored.ink)
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 1)
            .background(colored.fill, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
        } else {
            HStack(spacing: 2) {
                Image(systemName: "star.fill")
                    .font(.polar(8.5, weight: .bold, relativeTo: .caption2))
                    .foregroundStyle(PolarColors.imdbGold)
                Text(rating)
                    .font(.polar(11, weight: .semibold, relativeTo: .caption2).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
    }
}

/// 2:3 vertical poster card used on Home poster shelves, Discover grids, Search, and Library.
public struct PosterCard: View {
    public let card: Card
    public let isSaved: Bool
    public let showCaption: Bool
    public let fallbackPosterURL: String?
    public let logoURL: String?
    public let overlayTitleOnTextlessArt: Bool
    public let progress: Double?

    public init(
        card: Card,
        isSaved: Bool = false,
        showCaption: Bool = true,
        fallbackPosterURL: String? = nil,
        logoURL: String? = nil,
        overlayTitleOnTextlessArt: Bool = false,
        progress: Double? = nil
    ) {
        self.card = card
        self.isSaved = isSaved
        self.showCaption = showCaption
        self.fallbackPosterURL = fallbackPosterURL
        self.logoURL = logoURL
        self.overlayTitleOnTextlessArt = overlayTitleOnTextlessArt
        self.progress = progress
    }

    @Environment(\.polarCardStyle) private var style
    @Environment(\.polarAccent) private var accent
    @State private var resolvedPosterURL: String?
    @State private var failedArtKey: String?

    private var primaryPosterURL: String? {
        card.poster ?? card.background
    }

    private var artKey: String {
        "\(primaryPosterURL ?? "")|\(fallbackPosterURL ?? "")"
    }

    private var hasMissingArtwork: Bool {
        let primaryEmpty = (primaryPosterURL ?? "").isEmpty
        let fallbackEmpty = (fallbackPosterURL ?? "").isEmpty
        return (primaryEmpty && fallbackEmpty) || failedArtKey == artKey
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
        guard overlayTitleOnTextlessArt, !style.showTitles, !hasMissingArtwork else { return false }
        if let resolved = validResolvedPosterURL {
            return Self.isTextlessPosterURL(resolved)
        }
        return Self.isTextlessPosterURL(primaryPosterURL ?? fallbackPosterURL)
    }

    private var hasProgress: Bool {
        if let progress, progress > 0 { return true }
        return false
    }

    private var accessibilitySummary: String {
        var parts = [card.name]
        if let year = card.releaseInfo, !year.isEmpty {
            parts.append(year)
        }
        if style.ratingsShown, let rating = card.rating, !rating.isEmpty {
            parts.append(PolarL10n.format("apple_browse.a11yRated", defaultValue: "Rated %1$@", rating))
        }
        if isSaved {
            parts.append(L10n.Detail.inLibrary)
        }
        if let progress, progress > 0 {
            let pct = Int((min(max(progress, 0), 1) * 100).rounded())
            parts.append(
                PolarL10n.format(
                    "apple_browse.a11yPercentWatched",
                    defaultValue: "%1$lld percent watched",
                    Int64(pct)
                )
            )
        }
        return parts.joined(separator: ", ")
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.poster, style: .continuous)
        let currentKey = artKey
        let hasInlineRating = style.ratingsShown && !style.ratingOnPoster && !(card.rating ?? "").isEmpty
        let showDetails = style.showTitles && style.showDetails

        VStack(alignment: .leading, spacing: 6) {
            ZStack(alignment: .topTrailing) {
                CardArtworkPalette.fallbackGradient
                    .aspectRatio(2.0 / 3.0, contentMode: .fill)
                    .frame(maxWidth: .infinity)
                    .overlay {
                        if !((primaryPosterURL ?? "").isEmpty && (fallbackPosterURL ?? "").isEmpty) {
                            let trackResolvedURL = overlayTitleOnTextlessArt
                            PolarImage(
                                url: primaryPosterURL,
                                fallbackURL: fallbackPosterURL,
                                maxPixelSize: 480,
                                onResolvedURL: { resolved in
                                    if let resolved {
                                        if trackResolvedURL, resolvedPosterURL != resolved {
                                            resolvedPosterURL = resolved
                                        }
                                        if failedArtKey == currentKey {
                                            failedArtKey = nil
                                        }
                                    } else {
                                        if trackResolvedURL, resolvedPosterURL != nil {
                                            resolvedPosterURL = nil
                                        }
                                        if failedArtKey != currentKey {
                                            failedArtKey = currentKey
                                        }
                                    }
                                }
                            )
                        }
                        if hasMissingArtwork {
                            CardArtworkPalette.fallbackGradient
                                .overlay {
                                    Text(card.name)
                                        .font(.polar(13, weight: .semibold, relativeTo: .caption))
                                        .foregroundStyle(PolarColors.onArtworkInk.opacity(0.88))
                                        .multilineTextAlignment(.center)
                                        .lineLimit(3)
                                        .padding(10)
                                        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                                }
                                .allowsHitTesting(false)
                        }
                    }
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
                                    fallbackFont: .polar(12, weight: .bold, relativeTo: .caption)
                                )
                                .frame(maxWidth: .infinity, alignment: .center)
                                .padding(.horizontal, 6)
                                .padding(.bottom, hasProgress ? 11 : 8)
                                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                            }
                            .allowsHitTesting(false)
                        }
                    }
                    .overlay(alignment: .bottom) {
                        if let progress, progress > 0 {
                            ZStack(alignment: .leading) {
                                Rectangle()
                                    .fill(CardArtworkPalette.progressTrack)
                                ProportionalProgressFillLayout(fraction: min(max(progress, 0.02), 1.0)) {
                                    UnevenRoundedRectangle(
                                        topLeadingRadius: 0,
                                        bottomLeadingRadius: 0,
                                        bottomTrailingRadius: 2,
                                        topTrailingRadius: 2,
                                        style: .continuous
                                    )
                                    .fill(accent)
                                }
                            }
                            .frame(height: 3)
                            .allowsHitTesting(false)
                        }
                    }

                // At most 2 compact badges top-trailing inset 5pt.
                HStack(spacing: 4) {
                    if isSaved {
                        Image(systemName: "bookmark.fill")
                            .font(.polar(10, weight: .semibold, relativeTo: .caption2))
                            .foregroundStyle(PolarColors.onArtworkInk)
                            .padding(5)
                            .background(PolarColors.onArtworkScrim, in: Circle())
                            .overlay(Circle().strokeBorder(PolarColors.onArtworkHairline, lineWidth: 0.5))
                    }
                    if style.ratingsShown, style.ratingOnPoster, let rating = card.rating, !rating.isEmpty {
                        ImdbRatingBadge(rating: rating)
                    }
                }
                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                .padding(5)
            }
            .clipShape(shape)
            .overlay(
                shape.strokeBorder(PolarColors.ink.opacity(0.07), lineWidth: 0.5)
            )
            .polarCardHoverEffect(cornerRadius: PolarRadii.poster)
            .drawerArt(cornerRadius: PolarRadii.poster)

            if showCaption && (style.showTitles || showDetails || hasInlineRating) {
                VStack(alignment: .leading, spacing: 2) {
                    if style.showTitles {
                        Text(card.name)
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                    }
                    if (showDetails && !(card.releaseInfo ?? "").isEmpty) || hasInlineRating {
                        HStack(spacing: 6) {
                            if showDetails, let year = card.releaseInfo, !year.isEmpty {
                                Text(year)
                                    .font(.polar(11, weight: .regular, relativeTo: .caption2).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .lineLimit(1)
                            }
                            if hasInlineRating, let rating = card.rating {
                                PolarInlineRating(rating: rating)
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

/// Unified 16:9 widescreen artwork card surface shared by `LandscapeCard` and `AppleTVContinueWatchingCard`.
/// Uses r12 continuous corners, white@10% inner border, cinema bottom shade (0.78 → 0.46 → 0.12 → clear),
/// logo ≤ 68% × 52pt at inset 14 / bottom 30, unified CW footer (`play.fill`, 44×3.5 white progress track,
/// 12pt SemiBold label), and a top-right 28pt overflow circle inside a 44×44 HIG touch target.
private struct PolarLandscapeCardCore<MenuContent: View>: View {
    let title: String
    let subtitle: String?
    let imageURL: String?
    let logoURL: String?
    let rating: String?
    let progress: Double?
    let showContinueFooter: Bool
    let alwaysShowSubtitle: Bool
    let hasMenu: Bool
    @ViewBuilder let menuContent: () -> MenuContent

    @Environment(\.polarCardStyle) private var style
    @State private var failedImageURL: String?

    private var hasMissingArtwork: Bool {
        let empty = (imageURL ?? "").isEmpty
        return empty || (failedImageURL != nil && failedImageURL == imageURL)
    }

    private var showSubtitleLine: Bool {
        guard let subtitle, !subtitle.isEmpty else { return false }
        if showContinueFooter || progress != nil || alwaysShowSubtitle {
            return true
        }
        return logoURL == nil && style.showTitles && style.showDetails
    }

    private var hasFooter: Bool {
        showContinueFooter || progress != nil || showSubtitleLine
    }

    private var clampedProgress: Double {
        guard let progress, progress > 0 else { return 0 }
        return min(max(progress, 0.04), 1.0)
    }

    private var accessibilitySummary: String {
        var parts = [title]
        if let subtitle, !subtitle.isEmpty {
            parts.append(subtitle)
        }
        if style.ratingsShown, let rating, !rating.isEmpty {
            parts.append(PolarL10n.format("apple_browse.a11yRated", defaultValue: "Rated %1$@", rating))
        }
        if let progress, progress > 0 {
            let pct = Int((min(max(progress, 0), 1) * 100).rounded())
            parts.append(
                PolarL10n.format(
                    "apple_browse.a11yPercentWatched",
                    defaultValue: "%1$lld percent watched",
                    Int64(pct)
                )
            )
        }
        return parts.joined(separator: ", ")
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
        let currentURL = imageURL

        ZStack(alignment: .topTrailing) {
            CardArtworkPalette.fallbackGradient
                .aspectRatio(16.0 / 9.0, contentMode: .fit)
                .frame(maxWidth: .infinity)
                .overlay {
                    if !(imageURL ?? "").isEmpty {
                        PolarImage(
                            url: imageURL,
                            maxPixelSize: 640,
                            onResolvedURL: { resolved in
                                if resolved == nil {
                                    if failedImageURL != currentURL {
                                        failedImageURL = currentURL
                                    }
                                } else if failedImageURL == currentURL {
                                    failedImageURL = nil
                                }
                            }
                        )
                    }
                    if hasMissingArtwork {
                        CardArtworkPalette.fallbackGradient
                            .allowsHitTesting(false)
                    }
                }
                .clipped()
                .overlay {
                    CardArtworkPalette.landscapeShade
                        .allowsHitTesting(false)
                }
                // Title logo / display title: ≤ 68% width × 52pt height, inset 14, bottom 30 above footer.
                .overlay {
                    if let logoURL, !logoURL.isEmpty {
                        BottomLeadingFractionalWidthLayout(
                            widthFraction: 0.68,
                            maxHeight: 52,
                            horizontalInset: 14,
                            bottomInset: hasFooter ? 30 : 12
                        ) {
                            PolarTitleLogo(
                                logoURL: logoURL,
                                backdropURL: imageURL,
                                title: title,
                                spot: .landscapeCard,
                                maxHeight: 52,
                                alignment: .leading,
                                fallbackFont: .polar(17, weight: .bold, relativeTo: .headline)
                            )
                        }
                        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                        .allowsHitTesting(false)
                    } else {
                        BottomLeadingFractionalWidthLayout(
                            widthFraction: 0.78,
                            maxHeight: nil,
                            horizontalInset: 14,
                            bottomInset: hasFooter ? 30 : 12
                        ) {
                            Text(title)
                                .font(.polar(17, weight: .bold, relativeTo: .headline))
                                .tracking(PolarL10n.isArabicScriptActive ? 0 : -0.3)
                                .foregroundStyle(PolarColors.onArtworkInk)
                                .lineLimit(2)
                                .multilineTextAlignment(.leading)
                        }
                        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                        .allowsHitTesting(false)
                    }
                }
                // Footer row: CW play glyph + 44×3.5 white progress track + 12pt SemiBold label.
                .overlay(alignment: .bottomLeading) {
                    if hasFooter {
                        HStack(spacing: 8) {
                            if showContinueFooter || progress != nil {
                                Image(systemName: "play.fill")
                                    .font(.polar(11.5, weight: .bold, relativeTo: .caption2))
                                    .foregroundStyle(PolarColors.onArtworkInk)

                                ZStack(alignment: .leading) {
                                    Capsule()
                                        .fill(Color.white.opacity(0.34))
                                    if clampedProgress > 0 {
                                        Capsule()
                                            .fill(Color.white)
                                            .frame(width: 44 * clampedProgress)
                                    }
                                }
                                .frame(width: 44, height: 3.5)
                            }

                            if showSubtitleLine, let subtitle, !subtitle.isEmpty {
                                Text(subtitle)
                                    .font(.polar(12, weight: .semibold, relativeTo: .caption).monospacedDigit())
                                    .foregroundStyle(PolarColors.onArtworkInk.opacity(0.92))
                                    .lineLimit(1)
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.bottom, 11)
                        .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                        .allowsHitTesting(false)
                    }
                }
                // Rating badge top-trailing when no overflow menu occupies that corner.
                .overlay(alignment: .topTrailing) {
                    if !hasMenu, style.ratingsShown, let rating, !rating.isEmpty {
                        ImdbRatingBadge(rating: rating)
                            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                            .padding(8)
                            .allowsHitTesting(false)
                    }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(accessibilitySummary)

            // Top-right 28pt overflow circle nested inside a guaranteed 44×44pt HIG hit target.
            if hasMenu {
                Menu {
                    menuContent()
                } label: {
                    ZStack(alignment: .topTrailing) {
                        Color.clear
                        Image(systemName: "ellipsis")
                            .font(.polar(13, weight: .bold, relativeTo: .caption))
                            .foregroundStyle(Color.white.opacity(0.92))
                            .frame(width: 28, height: 28)
                            .background(CardArtworkPalette.overflowFill, in: Circle())
                            .overlay(
                                Circle().strokeBorder(Color.white.opacity(0.16), lineWidth: 1)
                            )
                            .padding(.top, 8)
                            .padding(.trailing, 8)
                    }
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
                }
                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                .accessibilityLabel(
                    PolarL10n.format("apple_browse.a11yMoreOptionsFor", defaultValue: "More options for %1$@", title)
                )
                .accessibilityHint(
                    PolarL10n.string("apple_browse.a11yCardMenuHint", defaultValue: "Shows playback and library actions")
                )
            }
        }
        .clipShape(shape)
        .overlay(
            shape.strokeBorder(PolarColors.ink.opacity(0.08), lineWidth: 1)
        )
        .polarCardHoverEffect(cornerRadius: PolarRadii.card)
        .drawerArt(cornerRadius: PolarRadii.card)
        .contentShape(shape)
        .modifier(LandscapeCardAccessibilityModifier(hasMenu: hasMenu, summary: accessibilitySummary))
    }
}

private struct LandscapeCardAccessibilityModifier: ViewModifier {
    let hasMenu: Bool
    let summary: String

    @ViewBuilder
    func body(content: Content) -> some View {
        if hasMenu {
            content.accessibilityElement(children: .contain)
        } else {
            content
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(summary)
        }
    }
}

/// 16:9 landscape artwork card used for Continue Watching, Airing Today, and landscape Home shelves.
/// Shares Polarity's unified r12 widescreen card architecture with `AppleTVContinueWatchingCard`.
public struct LandscapeCard: View {
    public let title: String
    public let subtitle: String?
    public let imageURL: String?
    public let logoURL: String?
    public let rating: String?
    public let progress: Double?
    public let alwaysShowSubtitle: Bool

    public init(
        title: String,
        subtitle: String? = nil,
        imageURL: String?,
        logoURL: String? = nil,
        rating: String? = nil,
        progress: Double? = nil,
        alwaysShowSubtitle: Bool = false
    ) {
        self.title = title
        self.subtitle = subtitle
        self.imageURL = imageURL
        self.logoURL = logoURL
        self.rating = rating
        self.progress = progress
        self.alwaysShowSubtitle = alwaysShowSubtitle
    }

    public var body: some View {
        PolarLandscapeCardCore(
            title: title,
            subtitle: subtitle,
            imageURL: imageURL,
            logoURL: logoURL,
            rating: rating,
            progress: progress,
            showContinueFooter: progress != nil,
            alwaysShowSubtitle: alwaysShowSubtitle,
            hasMenu: false,
            menuContent: { EmptyView() }
        )
    }
}

/// 16:9 Continue Watching card built on Polarity's unified r12 landscape card surface, featuring
/// bottom shade scrim, title logo overlay, inline white progress bar + episode/remaining metadata
/// (`S1, E1 · 56m`), and a top-right 28pt overflow menu inside a 44×44 HIG touch target.
public struct AppleTVContinueWatchingCard<MenuContent: View>: View {
    public let title: String
    public let metadata: String
    public let imageURL: String?
    public let logoURL: String?
    public let progress: Double
    private let hasMenu: Bool
    @ViewBuilder private let menuContent: () -> MenuContent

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

    /// Formats Continue Watching metadata in Polarity's concise style: `"S1, E1 · 56m"` or `"56m"`.
    public static func formatMetadata(
        season: UInt32?,
        episode: UInt32?,
        position: Double,
        duration: Double
    ) -> String {
        var parts: [String] = []
        if let season, let episode {
            parts.append(L10n.Media.seasonEpisode(season: Int(season), episode: Int(episode)))
        }
        if duration > 0 {
            let remainingMin = max(1, Int(((max(0, duration - position)) / 60.0).rounded()))
            if remainingMin >= 60 {
                let h = remainingMin / 60
                let m = remainingMin % 60
                if m > 0 {
                    parts.append(
                        PolarL10n.format(
                            "apple_browse.durationHoursMinutes",
                            defaultValue: "%1$lldh %2$lldm",
                            Int64(h),
                            Int64(m)
                        )
                    )
                } else {
                    parts.append(
                        PolarL10n.format("apple_browse.durationHours", defaultValue: "%1$lldh", Int64(h))
                    )
                }
            } else {
                parts.append(
                    PolarL10n.format("apple_browse.durationMinutes", defaultValue: "%1$lldm", Int64(remainingMin))
                )
            }
        }
        return parts.joined(separator: " · ")
    }

    public var body: some View {
        PolarLandscapeCardCore(
            title: title,
            subtitle: metadata,
            imageURL: imageURL,
            logoURL: logoURL,
            rating: nil,
            progress: progress,
            showContinueFooter: true,
            alwaysShowSubtitle: true,
            hasMenu: hasMenu,
            menuContent: menuContent
        )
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
