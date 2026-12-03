import PolarKit
import SwiftUI

struct DiscoverView: View {
    @Bindable var model: AppModel
    @State private var contentType = "movie"
    @State private var catalogId = "trending"
    @State private var selectedGenre: String? = nil

    private var catalogs: [CatalogInfo] {
        model.client?.discoverCatalogs(kind: contentType) ?? []
    }

    private var genres: [String] {
        model.client?.browseGenres(kind: contentType) ?? []
    }

    private var currentCatalogTitle: String {
        catalogs.first(where: { $0.id == catalogId })?.title ?? "Trending"
    }

    var body: some View {
        VStack(spacing: 0) {
            filterBar
            CatalogGridContent(
                contentType: contentType,
                catalogId: catalogId,
                genre: selectedGenre,
                seedId: nil,
                model: model
            )
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Discover")
        .navigationBarTitleDisplayMode(.large)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    model.showingSettings = true
                } label: {
                    Image(systemName: "gearshape")
                }
            }
        }
    }

    private var filterBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: PolarSpacing.xs) {
                Menu {
                    Picker("Type", selection: $contentType) {
                        Text("Movies").tag("movie")
                        Text("Series").tag("series")
                    }
                } label: {
                    FilterChipLabel(
                        title: contentType == "movie" ? "Movies" : "Series",
                        systemImage: "film",
                        active: true
                    )
                }
                .onChange(of: contentType) { _, _ in
                    if let g = selectedGenre, !genres.contains(g) {
                        selectedGenre = nil
                    }
                }

                Menu {
                    ForEach(catalogs, id: \.id) { cat in
                        Button {
                            catalogId = cat.id
                        } label: {
                            if cat.id == catalogId {
                                Label(cat.title, systemImage: "checkmark")
                            } else {
                                Text(cat.title)
                            }
                        }
                    }
                } label: {
                    FilterChipLabel(
                        title: currentCatalogTitle,
                        systemImage: "line.3.horizontal.decrease",
                        active: catalogId != "trending"
                    )
                }

                Menu {
                    Button {
                        selectedGenre = nil
                    } label: {
                        if selectedGenre == nil {
                            Label("All Genres", systemImage: "checkmark")
                        } else {
                            Text("All Genres")
                        }
                    }
                    Divider()
                    ForEach(genres, id: \.self) { g in
                        Button {
                            selectedGenre = g
                        } label: {
                            if selectedGenre == g {
                                Label(g, systemImage: "checkmark")
                            } else {
                                Text(g)
                            }
                        }
                    }
                } label: {
                    FilterChipLabel(
                        title: selectedGenre ?? "All Genres",
                        systemImage: "tag",
                        active: selectedGenre != nil
                    )
                }
            }
            .padding(.horizontal, PolarSpacing.md)
            .padding(.vertical, PolarSpacing.xs)
        }
    }
}

struct CatalogGridView: View {
    let destination: CatalogDestination
    @Bindable var model: AppModel

    var body: some View {
        CatalogGridContent(
            contentType: destination.contentType,
            catalogId: destination.catalogId,
            genre: destination.genre,
            seedId: destination.seedId,
            model: model
        )
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle(destination.title)
        .navigationBarTitleDisplayMode(.large)
    }
}

struct CatalogGridContent: View {
    let contentType: String
    let catalogId: String
    let genre: String?
    let seedId: String?
    @Bindable var model: AppModel

    @State private var items: [Card] = []
    @State private var loading = true
    @State private var loadingMore = false
    @State private var hasMore = true
    @State private var errorMessage: String?

    @Environment(\.polarCardStyle) private var cardStyle
    /// Poster columns sized by Settings → Appearance → Card Size.
    private var columns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 12)]
    }

    private var queryKey: String {
        "\(contentType)|\(catalogId)|\(genre ?? "")|\(seedId ?? "")|\(model.indexSource)"
    }

    var body: some View {
        ScrollView {
            if loading && items.isEmpty {
                LazyVGrid(columns: columns, spacing: 14) {
                    ForEach(0..<12, id: \.self) { _ in
                        PolarSkeleton()
                            .aspectRatio(2.0 / 3.0, contentMode: .fit)
                    }
                }
                .padding(PolarSpacing.md)
            } else if let errorMessage, items.isEmpty {
                ContentUnavailableView(
                    "Couldn't Load Catalog",
                    systemImage: "wifi.exclamationmark",
                    description: Text(errorMessage)
                )
                .padding(.top, 60)
            } else if items.isEmpty {
                ContentUnavailableView(
                    "No Titles Found",
                    systemImage: "film.stack",
                    description: Text("Try a different genre or catalog.")
                )
                .padding(.top, 60)
            } else {
                LazyVGrid(columns: columns, spacing: 14) {
                    ForEach(items, id: \.id) { card in
                        TitleDrawerButton(card: card, imageURL: card.poster ?? card.background, cornerRadius: 8) {
                            PosterCard(card: card, isSaved: model.isSaved(card.id))
                        }
                        .contextMenu {
                            CardContextMenu(card: card, model: model)
                        }
                        .onAppear {
                            if card.id == items.last?.id, hasMore, !loadingMore, seedId == nil {
                                Task { await loadMore() }
                            }
                        }
                    }
                }
                .padding(PolarSpacing.md)

                if loadingMore {
                    ProgressView()
                        .padding(.vertical, PolarSpacing.md)
                }
            }
        }
        .refreshable {
            await loadInitial()
        }
        .task(id: queryKey) {
            await loadInitial()
        }
    }

    private func loadInitial() async {
        guard let client = model.client else { return }
        loading = true
        errorMessage = nil
        hasMore = seedId == nil
        do {
            let fetched: [Card]
            if let seedId {
                fetched = try await client.recommend(kind: contentType, id: seedId)
            } else {
                fetched = try await client.catalog(kind: contentType, id: catalogId, skip: 0, genre: genre)
            }
            items = deduplicated(fetched)
            hasMore = seedId == nil && fetched.count >= 15
        } catch {
            errorMessage = error.localizedDescription
            items = []
        }
        loading = false
    }

    private func loadMore() async {
        guard let client = model.client, !loadingMore, hasMore else { return }
        loadingMore = true
        let skip = UInt32(items.count)
        do {
            let page = try await client.catalog(kind: contentType, id: catalogId, skip: skip, genre: genre)
            let existing = Set(items.map(\.id))
            let fresh = page.filter { !existing.contains($0.id) }
            if fresh.isEmpty {
                hasMore = false
            } else {
                items.append(contentsOf: fresh)
            }
        } catch {
            hasMore = false
        }
        loadingMore = false
    }

    private func deduplicated(_ list: [Card]) -> [Card] {
        var seen = Set<String>()
        return list.filter { seen.insert($0.id).inserted }
    }
}

struct FilterChipLabel: View {
    let title: String
    let systemImage: String
    let active: Bool

    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: systemImage)
                .font(.polar(.caption, weight: .semibold))
            Text(title)
                .font(.polar(.subheadline, weight: .medium))
            Image(systemName: "chevron.down")
                .font(.polar(.caption2, weight: .semibold))
        }
        .foregroundStyle(active ? PolarColors.ink : PolarColors.inkSecondary)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(
            active ? PolarColors.accent.opacity(0.24) : PolarColors.surfaceElevated,
            in: Capsule()
        )
        .overlay(
            Capsule()
                .strokeBorder(active ? PolarColors.accent.opacity(0.55) : PolarColors.hairline, lineWidth: 0.75)
        )
    }
}
