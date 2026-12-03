import PolarKit
import SwiftUI

/// Full show-first Anime Hub backed by `PolarClient.animeHome` (batched AniList GraphQL + local Fribb mapping).
struct AnimeHubView: View {
    @Bindable var model: AppModel
    @Environment(\.polarCardStyle) private var cardStyle
    @State private var feed: AnimeHomeFeed?
    @State private var loading = true
    @State private var errorMessage: String?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: PolarSpacing.lg) {
                quickNavBar

                if let feed {
                    let heroItems = Array((feed.trending.isEmpty ? feed.season : feed.trending).prefix(6))
                    if !heroItems.isEmpty {
                        animeHeroCarousel(heroItems)
                    }

                    animeShelf(title: "Airing This Season", items: feed.season, showAiring: true)
                    animeShelf(title: "Trending Now", items: feed.trending)
                    animeShelf(title: "Top Rated", items: feed.top)
                    animeShelf(title: "Most Popular", items: feed.popular)
                    animeShelf(title: "Upcoming Next Season", items: feed.upcoming)
                    animeShelf(title: "Anime Movies", items: feed.movies)
                } else if loading {
                    PolarSkeleton(cornerRadius: 18)
                        .frame(height: 300)
                        .padding(.horizontal, PolarSpacing.md)
                    ForEach(0..<3, id: \.self) { _ in
                        VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                            PolarSkeleton(cornerRadius: 6)
                                .frame(width: 160, height: 20)
                                .padding(.horizontal, PolarSpacing.md)
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: PolarSpacing.sm) {
                                    ForEach(0..<5, id: \.self) { _ in
                                        PolarSkeleton().frame(width: cardStyle.posterWidth + 10, height: (cardStyle.posterWidth + 10) * 1.5)
                                    }
                                }
                                .padding(.horizontal, PolarSpacing.md)
                            }
                        }
                    }
                } else if let errorMessage {
                    ContentUnavailableView(
                        "Couldn't Load Anime Hub",
                        systemImage: "sparkles",
                        description: Text(errorMessage)
                    )
                    .padding(.top, 48)
                }
            }
            .padding(.bottom, PolarSpacing.xl)
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Anime")
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink(destination: AnimeScheduleView(model: model)) {
                    Image(systemName: "calendar.badge.clock")
                }
                .accessibilityLabel("Airing Schedule")
            }
            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink(destination: AnimeBrowseView(model: model)) {
                    Image(systemName: "line.3.horizontal.decrease.circle")
                }
                .accessibilityLabel("Browse Anime")
            }
        }
        .refreshable {
            await loadHome(force: true)
        }
        .task {
            if feed == nil {
                await loadHome(force: false)
            }
        }
    }

    private var quickNavBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 10) {
                NavigationLink(destination: AnimeBrowseView(model: model)) {
                    Label("Browse & Filter", systemImage: "square.grid.2x2")
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)
                        .polarGlass(in: Capsule(), interactive: true)
                }
                .buttonStyle(.plain)

                NavigationLink(destination: AnimeScheduleView(model: model)) {
                    Label("Weekly Schedule", systemImage: "calendar.badge.clock")
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)
                        .polarGlass(in: Capsule(), interactive: true)
                }
                .buttonStyle(.plain)

                ForEach(["Action", "Fantasy", "Sci-Fi", "Romance", "Mystery"], id: \.self) { genre in
                    NavigationLink(destination: AnimeBrowseView(model: model, initialGenre: genre)) {
                        Text(genre)
                            .font(.polar(.subheadline, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .padding(.horizontal, 13)
                            .padding(.vertical, 8)
                            .background(PolarColors.surfaceElevated, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, PolarSpacing.md)
        }
    }

    private func animeHeroCarousel(_ items: [AnimeCard]) -> some View {
        TabView {
            ForEach(items, id: \.id) { item in
                TitleDrawerButton(card: item.asCard, anime: item, imageURL: item.background ?? item.poster, cornerRadius: 18) {
                    ZStack(alignment: .bottomLeading) {
                        PolarImage(url: item.background ?? item.poster, maxPixelSize: 1100)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .clipped()

                        LinearGradient(
                            colors: [.clear, Color.black.opacity(0.32), Color.black.opacity(0.9)],
                            startPoint: .top,
                            endPoint: .bottom
                        )

                        VStack(alignment: .leading, spacing: 8) {
                            HStack(spacing: 8) {
                                if let fmt = item.format {
                                    Text(fmt)
                                        .font(.polar(.caption2, weight: .bold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                if let year = item.year {
                                    Text(String(year))
                                        .font(.polar(.caption2, weight: .medium))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                                if let score = item.score {
                                    ImdbRatingBadge(rating: String(format: "%.1f", score))
                                }
                                if let ep = item.airingEpisode {
                                    Text("Ep \(ep) airing")
                                        .font(.polar(.caption2, weight: .semibold))
                                        .foregroundStyle(PolarColors.accent)
                                }
                            }

                            Text(item.name)
                                .font(.polar(.title2, weight: .bold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(2)

                            if !item.genres.isEmpty {
                                Text(item.genres.prefix(3).joined(separator: " · "))
                                    .font(.polar(.caption))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .lineLimit(1)
                            }
                        }
                        .padding(.horizontal, PolarSpacing.md)
                        .padding(.top, PolarSpacing.md)
                        .padding(.bottom, 34)
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 18, style: .continuous)
                            .strokeBorder(PolarColors.hairline, lineWidth: 0.5)
                    )
                }
                .padding(.horizontal, PolarSpacing.md)
            }
        }
        .tabViewStyle(.page(indexDisplayMode: .automatic))
        .frame(height: 290)
    }

    @ViewBuilder
    private func animeShelf(title: String, items: [AnimeCard], showAiring: Bool = false) -> some View {
        if !items.isEmpty {
            VStack(alignment: .leading, spacing: PolarSpacing.sm) {
                Text(title)
                    .font(.polar(.title3, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, PolarSpacing.md)

                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: PolarSpacing.sm) {
                        ForEach(items, id: \.id) { item in
                            TitleDrawerButton(card: item.asCard, anime: item, imageURL: item.poster ?? item.background, cornerRadius: 8) {
                                VStack(alignment: .leading, spacing: 6) {
                                    ZStack(alignment: .topLeading) {
                                        PosterCard(card: item.asCard, isSaved: model.isSaved(item.id))
                                            .frame(width: cardStyle.posterWidth + 10)
                                        if showAiring, let ep = item.airingEpisode {
                                            Text("EP \(ep)")
                                                .font(.polar(.caption2, weight: .bold))
                                                .foregroundStyle(.white)
                                                .padding(.horizontal, 6)
                                                .padding(.vertical, 3)
                                                .background(PolarColors.accent, in: Capsule())
                                                .padding(6)
                                        }
                                    }
                                    if let label = item.seasonLabel, !label.isEmpty {
                                        Text(label)
                                            .font(.polar(.caption2))
                                            .foregroundStyle(PolarColors.inkSecondary)
                                            .lineLimit(1)
                                            .frame(width: cardStyle.posterWidth + 10, alignment: .leading)
                                    }
                                }
                            }
                            .contextMenu {
                                CardContextMenu(card: item.asCard, model: model)
                            }
                        }
                    }
                    .padding(.horizontal, PolarSpacing.md)
                }
            }
        }
    }

    private func loadHome(force: Bool) async {
        guard let client = model.client else { return }
        if force || feed == nil { loading = true }
        errorMessage = nil
        do {
            feed = try await client.animeHome(includeEvergreen: true)
        } catch {
            errorMessage = error.localizedDescription
        }
        loading = false
    }
}
