import PolarFFI
import SwiftUI

/// 2:3 vertical poster card used on Home poster shelves, Discover grids, Search, and Library.
public struct PosterCard: View {
    public let card: Card
    public let isSaved: Bool
    public let showCaption: Bool

    public init(card: Card, isSaved: Bool = false, showCaption: Bool = true) {
        self.card = card
        self.isSaved = isSaved
        self.showCaption = showCaption
    }

    @Environment(\.polarCardStyle) private var style

    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ZStack(alignment: .topTrailing) {
                PolarImage(url: card.poster ?? card.background, maxPixelSize: 420)
                    .aspectRatio(2.0 / 3.0, contentMode: .fill)
                    .frame(maxWidth: .infinity)
                    .clipped()

                HStack(spacing: 4) {
                    if isSaved {
                        Image(systemName: "bookmark.fill")
                            .font(.polar(10, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .padding(5)
                            .background(Color.black.opacity(0.68), in: Circle())
                    }
                    if style.ratingsShown, let rating = card.rating, !rating.isEmpty {
                        ImdbRatingBadge(rating: rating)
                    }
                }
                .padding(7)
            }
            .clipShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                    .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
            )
            .drawerArt(cornerRadius: PolarRadii.card)

            if showCaption && (style.showTitles || style.showDetails) {
                VStack(alignment: .leading, spacing: 2) {
                    if style.showTitles {
                        Text(card.name)
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                    }
                    if style.showDetails, let year = card.releaseInfo, !year.isEmpty {
                        Text(year)
                            .font(.polar(.caption2))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                    }
                }
            }
        }
        .contentShape(Rectangle())
    }
}

/// 16:9 landscape artwork card used for Continue Watching and landscape Home shelves.
public struct LandscapeCard: View {
    public let title: String
    public let subtitle: String?
    public let imageURL: String?
    public let rating: String?
    public let progress: Double?

    public init(
        title: String,
        subtitle: String? = nil,
        imageURL: String?,
        rating: String? = nil,
        progress: Double? = nil
    ) {
        self.title = title
        self.subtitle = subtitle
        self.imageURL = imageURL
        self.rating = rating
        self.progress = progress
    }

    @Environment(\.polarCardStyle) private var style

    public var body: some View {
        ZStack(alignment: .bottomLeading) {
            PolarImage(url: imageURL, maxPixelSize: 640)
                .aspectRatio(16.0 / 9.0, contentMode: .fill)
                .frame(maxWidth: .infinity)
                .clipped()

            LinearGradient(
                colors: [.clear, Color.black.opacity(0.25), Color.black.opacity(0.84)],
                startPoint: .top,
                endPoint: .bottom
            )

            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .bottom) {
                    VStack(alignment: .leading, spacing: 2) {
                        if style.showTitles {
                            Text(title)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                        }
                        if style.showDetails || progress != nil, let subtitle, !subtitle.isEmpty {
                            Text(subtitle)
                                .font(.polar(.caption2))
                                .foregroundStyle(PolarColors.inkSecondary)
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
                            Capsule().fill(Color.white.opacity(0.24))
                            Capsule()
                                .fill(PolarColors.accent)
                                .frame(width: geo.size.width * min(max(progress, 0.02), 1.0))
                        }
                    }
                    .frame(height: 3)
                    .padding(.top, 2)
                }
            }
            .padding(10)
        }
        .clipShape(RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
        )
        .drawerArt(cornerRadius: PolarRadii.card)
        .contentShape(Rectangle())
    }
}
