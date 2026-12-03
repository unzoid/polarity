import PolarKit
import SwiftUI

/// Searchable & filterable Anime catalog powered by `PolarClient.animeBrowse`.
struct AnimeBrowseView: View {
    @Bindable var model: AppModel
    var initialGenre: String = ""

    @State private var searchText = ""
    @State private var genre = ""
    @State private var format = ""
    @State private var sort = "POPULARITY_DESC"
    @State private var items: [AnimeCard] = []
    @State private var page: UInt32 = 1
    @State private var hasNextPage = false
    @State private var loading = false

    private let genres = ["", "Action", "Adventure", "Comedy", "Drama", "Fantasy", "Horror", "Mecha", "Mystery", "Psychological", "Romance", "Sci-Fi", "Slice of Life", "Sports", "Supernatural", "Thriller"]
    private let formats: [(id: String, label: String)] = [
        ("", "All Formats"),
        ("TV", "TV Series"),
        ("MOVIE", "Movies"),
        ("OVA", "OVA"),
        ("ONA", "ONA"),
    ]
    private let sorts: [(id: String, label: String)] = [
        ("POPULARITY_DESC", "Most Popular"),
        ("TRENDING_DESC", "Trending"),
        ("SCORE_DESC", "Top Rated"),
        ("START_DATE_DESC", "Newest"),
    ]
    @Environment(\.polarCardStyle) private var cardStyle
    /// Poster columns sized by Settings → Appearance → Card Size.
    private var columns: [GridItem] {
        let min = cardStyle.posterWidth - 2
        return [GridItem(.adaptive(minimum: min, maximum: min * 1.5), spacing: 12)]
    }

    var body: some View {
        VStack(spacing: 0) {
            filterBar

            ScrollView {
                if items.isEmpty && loading {
                    LazyVGrid(columns: columns, spacing: 14) {
                        ForEach(0..<12, id: \.self) { _ in
                            PolarSkeleton().aspectRatio(2.0 / 3.0, contentMode: .fit)
                        }
                    }
                    .padding(PolarSpacing.md)
                } else if items.isEmpty {
                    ContentUnavailableView(
                        "No Anime Matched",
                        systemImage: "sparkles",
                        description: Text("Try clearing a filter or searching another title.")
                    )
                    .padding(.top, 64)
                } else {
                    LazyVGrid(columns: columns, spacing: 14) {
                        ForEach(items, id: \.id) { item in
                            TitleDrawerButton(card: item.asCard, anime: item, imageURL: item.poster ?? item.background, cornerRadius: 8) {
                                PosterCard(card: item.asCard, isSaved: model.isSaved(item.id))
                            }
                            .onAppear {
                                if hasNextPage, !loading, item.id == items.last?.id {
                                    Task { await loadPage(reset: false) }
                                }
                            }
                        }
                    }
                    .padding(PolarSpacing.md)

                    if loading {
                        ProgressView().padding()
                    }
                }
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Browse Anime")
        .navigationBarTitleDisplayMode(.inline)
        .searchable(text: $searchText, prompt: "Search anime")
        .onAppear {
            if genre.isEmpty && !initialGenre.isEmpty {
                genre = initialGenre
            }
        }
        .task(id: "\(searchText)|\(genre)|\(format)|\(sort)") {
            try? await Task.sleep(for: .milliseconds(250))
            guard !Task.isCancelled else { return }
            await loadPage(reset: true)
        }
    }

    private var filterBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                Menu {
                    Picker("Genre", selection: $genre) {
                        ForEach(genres, id: \.self) { g in
                            Text(g.isEmpty ? "All Genres" : g).tag(g)
                        }
                    }
                } label: {
                    filterChip(title: genre.isEmpty ? "Genre" : genre, active: !genre.isEmpty)
                }

                Menu {
                    Picker("Format", selection: $format) {
                        ForEach(formats, id: \.id) { f in
                            Text(f.label).tag(f.id)
                        }
                    }
                } label: {
                    let lbl = formats.first(where: { $0.id == format })?.label ?? "Format"
                    filterChip(title: lbl, active: !format.isEmpty)
                }

                Menu {
                    Picker("Sort", selection: $sort) {
                        ForEach(sorts, id: \.id) { s in
                            Text(s.label).tag(s.id)
                        }
                    }
                } label: {
                    let lbl = sorts.first(where: { $0.id == sort })?.label ?? "Sort"
                    filterChip(title: lbl, active: true)
                }
            }
            .padding(.horizontal, PolarSpacing.md)
            .padding(.vertical, PolarSpacing.xs)
        }
    }

    private func filterChip(title: String, active: Bool) -> some View {
        HStack(spacing: 4) {
            Text(title)
            Image(systemName: "chevron.down")
                .font(.polar(.caption2))
        }
        .font(.polar(.caption, weight: .semibold))
        .foregroundStyle(active ? PolarColors.ink : PolarColors.inkSecondary)
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .background(active ? PolarColors.accent.opacity(0.24) : PolarColors.surfaceElevated, in: Capsule())
    }

    private func loadPage(reset: Bool) async {
        guard let client = model.client else { return }
        if loading { return }
        loading = true
        let nextPage: UInt32 = reset ? 1 : page + 1
        do {
            let result = try await client.animeBrowse(
                filter: AnimeBrowseFilter(
                    search: searchText,
                    genre: genre,
                    season: "",
                    year: 0,
                    format: format,
                    status: "",
                    sort: sort,
                    page: nextPage
                )
            )
            if reset {
                items = result.items
            } else {
                let seen = Set(items.map(\.id))
                items.append(contentsOf: result.items.filter { !seen.contains($0.id) })
            }
            page = nextPage
            hasNextPage = result.hasNextPage
        } catch {
            if reset { items = [] }
        }
        loading = false
    }
}

/// Weekly Anime Airing Schedule powered by `PolarClient.animeSchedule`.
struct AnimeScheduleView: View {
    @Bindable var model: AppModel
    @State private var selectedDay: String = ""
    @State private var items: [AnimeCard] = []
    @State private var loading = true

    private let days: [(id: String, label: String)] = [
        ("", "Upcoming"),
        ("monday", "Mon"),
        ("tuesday", "Tue"),
        ("wednesday", "Wed"),
        ("thursday", "Thu"),
        ("friday", "Fri"),
        ("saturday", "Sat"),
        ("sunday", "Sun"),
    ]

    var body: some View {
        VStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(days, id: \.id) { day in
                        Button {
                            selectedDay = day.id
                        } label: {
                            Text(day.label)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(selectedDay == day.id ? .white : PolarColors.inkSecondary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 8)
                                .background(
                                    selectedDay == day.id ? PolarColors.accent : PolarColors.surfaceElevated,
                                    in: Capsule()
                                )
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, PolarSpacing.md)
                .padding(.vertical, PolarSpacing.xs)
            }

            if loading && items.isEmpty {
                ProgressView()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if items.isEmpty {
                ContentUnavailableView(
                    "Nothing Scheduled",
                    systemImage: "calendar",
                    description: Text("No airing episodes listed for this day.")
                )
            } else {
                List(items, id: \.id) { item in
                    TitleDrawerButton(card: item.asCard, anime: item, imageURL: item.poster, cornerRadius: 8) {
                        HStack(spacing: 12) {
                            PolarImage(url: item.poster, maxPixelSize: 220)
                                .frame(width: 52, height: 76)
                                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                            VStack(alignment: .leading, spacing: 4) {
                                Text(item.name)
                                    .font(.polar(.subheadline, weight: .semibold))
                                    .lineLimit(2)
                                if let ep = item.airingEpisode {
                                    Text("Episode \(ep)\(item.airingLabel.map { " · \($0)" } ?? "")")
                                        .font(.polar(.caption, weight: .medium))
                                        .foregroundStyle(PolarColors.accent)
                                }
                                if let airingAt = item.airingAt {
                                    let date = Date(timeIntervalSince1970: TimeInterval(airingAt))
                                    Text(date, style: .relative)
                                        .font(.polar(.caption2))
                                        .foregroundStyle(.secondary)
                                }
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }
                .listStyle(.plain)
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Airing Schedule")
        .navigationBarTitleDisplayMode(.inline)
        .task(id: selectedDay) {
            await loadSchedule()
        }
    }

    private func loadSchedule() async {
        guard let client = model.client else { return }
        loading = true
        items = (try? await client.animeSchedule(day: selectedDay.isEmpty ? nil : selectedDay)) ?? []
        loading = false
    }
}
