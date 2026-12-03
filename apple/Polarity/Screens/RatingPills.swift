import PolarFFI
import PolarKit
import SwiftUI

/// A title's scores as small pills, one per provider the user keeps on (Settings → Services → Ratings).
struct RatingPillsRow: View {
    let ratings: TitleRatings
    let settings: PolarSettingsDocument

    private var pills: [(String, String)] {
        guard settings.ratingsEnabled else { return [] }
        let r = ratings
        let s = settings
        return [
            s.ratingsImdb ? r.imdb.map { ("IMDb", String(format: "%.1f", $0)) } : nil,
            s.ratingsRottenTomatoes ? r.rottenTomatoes.map { ("RT", "\($0)%") } : nil,
            s.ratingsAudience ? r.audience.map { ("Audience", "\($0)%") } : nil,
            s.ratingsMetacritic ? r.metacritic.map { ("Metacritic", "\($0)") } : nil,
            s.ratingsMal ? r.mal.map { ("MAL", String(format: "%.2f", $0)) } : nil,
            s.ratingsTmdb ? r.tmdb.map { ("TMDB", "\($0)%") } : nil,
            s.ratingsTrakt ? r.trakt.map { ("Trakt", "\($0)%") } : nil,
            s.ratingsLetterboxd ? r.letterboxd.map { ("Letterboxd", String(format: "%.1f", $0)) } : nil,
        ].compactMap { $0 }
    }

    var body: some View {
        let pills = pills
        if !pills.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(pills, id: \.0) { label, value in
                        HStack(spacing: 4) {
                            Text(label)
                                .font(.polar(.caption2, weight: .medium))
                                .foregroundStyle(.white.opacity(0.6))
                            Text(value)
                                .font(.polar(.caption2, weight: .bold).monospacedDigit())
                                .foregroundStyle(.white)
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(Color.white.opacity(0.08), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        }
    }
}
