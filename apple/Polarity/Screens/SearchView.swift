import PolarKit
import SwiftUI

struct SearchView: View {
    @Bindable var model: AppModel
    @State private var query = ""
    @State private var results: SearchResponse?
    @State private var searching = false

    private let quickGenres = ["Action", "Comedy", "Drama", "Horror", "Sci-Fi", "Thriller", "Romance", "Documentary"]
    @Environment(\.polarCardStyle) private var cardStyle
    /// Poster columns sized by Settings → Appearance → Card Size.
    private var columns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 12)]
    }

    private var matchedGenre: String? {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        return model.client?.genreOf(query: trimmed)
    }

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: PolarSpacing.lg) {
                if query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    idleContent
                } else {
                    searchResultsContent
                }
            }
            .padding(.vertical, PolarSpacing.md)
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Search")
        .navigationBarTitleDisplayMode(.large)
        .searchable(text: $query, prompt: "Movies, series, genres, people")
        .onSubmit(of: .search) {
            model.recordSearch(query)
        }
        .task(id: query) {
            let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else {
                results = nil
                searching = false
                return
            }
            searching = true
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled, let client = model.client else { return }
            do {
                results = try await client.search(query: trimmed)
            } catch {
                results = SearchResponse(movies: [], series: [], people: [])
            }
            searching = false
        }
    }

    @ViewBuilder
    private var idleContent: some View {
        if !model.recentSearches.isEmpty {
            VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                HStack {
                    Text("Recent Searches")
                        .font(.polar(.headline))
                        .foregroundStyle(PolarColors.ink)
                    Spacer()
                    Button("Clear") {
                        model.clearRecentSearches()
                    }
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                }
                .padding(.horizontal, PolarSpacing.md)

                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: PolarSpacing.xs) {
                        ForEach(model.recentSearches, id: \.self) { recent in
                            HStack(spacing: 6) {
                                Button(recent) {
                                    query = recent
                                }
                                .font(.polar(.subheadline, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                                Button {
                                    model.removeRecentSearch(recent)
                                } label: {
                                    Image(systemName: "xmark")
                                        .font(.polar(.caption2, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(PolarColors.surfaceElevated, in: Capsule())
                        }
                    }
                    .padding(.horizontal, PolarSpacing.md)
                }
            }
        }

        VStack(alignment: .leading, spacing: PolarSpacing.sm) {
            Text("Browse by Genre")
                .font(.polar(.headline))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, PolarSpacing.md)

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 145), spacing: 10)], spacing: 10) {
                ForEach(quickGenres, id: \.self) { genre in
                    NavigationLink(
                        value: CatalogDestination(
                            title: genre,
                            contentType: "movie",
                            catalogId: "popular",
                            genre: genre
                        )
                    ) {
                        HStack {
                            Text(genre)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                            Spacer()
                            Image(systemName: "chevron.right")
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 14)
                        .background(PolarColors.surface, in: RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: PolarRadii.card, style: .continuous)
                                .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, PolarSpacing.md)
        }
    }

    @ViewBuilder
    private var searchResultsContent: some View {
        if let genre = matchedGenre {
            HStack(spacing: PolarSpacing.xs) {
                NavigationLink(
                    value: CatalogDestination(title: "\(genre) Movies", contentType: "movie", catalogId: "popular", genre: genre)
                ) {
                    Label("\(genre) Movies", systemImage: "film")
                        .font(.polar(.subheadline, weight: .semibold))
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                        .background(PolarColors.accent.opacity(0.22), in: Capsule())
                }
                NavigationLink(
                    value: CatalogDestination(title: "\(genre) Series", contentType: "series", catalogId: "popular", genre: genre)
                ) {
                    Label("\(genre) Series", systemImage: "tv")
                        .font(.polar(.subheadline, weight: .semibold))
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                        .background(PolarColors.accent.opacity(0.22), in: Capsule())
                }
            }
            .padding(.horizontal, PolarSpacing.md)
        }

        if searching && results == nil {
            ProgressView("Searching…")
                .frame(maxWidth: .infinity)
                .padding(.top, 48)
        } else if let results {
            let hasAny = !results.movies.isEmpty || !results.series.isEmpty || !results.people.isEmpty
            if !hasAny {
                ContentUnavailableView.search(text: query)
                    .padding(.top, 48)
            } else {
                if !results.movies.isEmpty {
                    resultSection("Movies", cards: results.movies)
                }
                if !results.series.isEmpty {
                    resultSection("Series", cards: results.series)
                }
                if !results.people.isEmpty {
                    VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                        Text("People")
                            .font(.polar(.title3, weight: .bold))
                            .foregroundStyle(PolarColors.ink)
                            .padding(.horizontal, PolarSpacing.md)
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: PolarSpacing.sm) {
                                ForEach(results.people, id: \.id) { person in
                                    VStack(spacing: 6) {
                                        PolarImage(url: person.photo, maxPixelSize: 220)
                                            .frame(width: 72, height: 72)
                                            .clipShape(Circle())
                                        Text(person.name)
                                            .font(.polar(.caption, weight: .medium))
                                            .foregroundStyle(PolarColors.ink)
                                            .lineLimit(1)
                                            .frame(width: 82)
                                    }
                                }
                            }
                            .padding(.horizontal, PolarSpacing.md)
                        }
                    }
                }
            }
        }
    }

    private func resultSection(_ title: String, cards: [Card]) -> some View {
        VStack(alignment: .leading, spacing: PolarSpacing.sm) {
            Text(title)
                .font(.polar(.title3, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, PolarSpacing.md)

            LazyVGrid(columns: columns, spacing: 14) {
                ForEach(cards, id: \.id) { card in
                    TitleDrawerButton(card: card, imageURL: card.poster ?? card.background, cornerRadius: 8) {
                        PosterCard(card: card, isSaved: model.isSaved(card.id))
                    }
                    .simultaneousGesture(TapGesture().onEnded {
                        model.recordSearch(query)
                    })
                    .contextMenu {
                        CardContextMenu(card: card, model: model)
                    }
                }
            }
            .padding(.horizontal, PolarSpacing.md)
        }
    }
}
