import PolarKit
import SwiftUI

/// Upcoming & recently aired episodes for series in your Library and Continue Watching,
/// powered by `PolarClient.calendarEpisodes`.
struct CalendarView: View {
    @Bindable var model: AppModel
    @State private var entries: [CalendarEntryInfo] = []
    @State private var loading = true

    private struct DayGroup: Identifiable {
        let id: String
        let airDate: String
        let dayOffset: Int32
        let episodes: [CalendarEntryInfo]
    }

    private var groupedDays: [DayGroup] {
        var groups: [DayGroup] = []
        for entry in entries {
            if let last = groups.last, last.airDate == entry.airDate {
                groups[groups.count - 1] = DayGroup(
                    id: last.id,
                    airDate: last.airDate,
                    dayOffset: last.dayOffset,
                    episodes: last.episodes + [entry]
                )
            } else {
                groups.append(DayGroup(id: entry.airDate, airDate: entry.airDate, dayOffset: entry.dayOffset, episodes: [entry]))
            }
        }
        return groups
    }

    var body: some View {
        Group {
            if loading && entries.isEmpty {
                ProgressView("Checking upcoming episodes…")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if groupedDays.isEmpty {
                ContentUnavailableView(
                    "No Upcoming Episodes",
                    systemImage: "calendar",
                    description: Text("Add series to your Watchlist or start watching a show to see their release schedule here.")
                )
            } else {
                List {
                    ForEach(groupedDays) { group in
                        Section {
                            ForEach(group.episodes, id: \.videoId) { entry in
                                let showCard = Card(
                                    id: entry.showId,
                                    kind: "series",
                                    name: entry.showName,
                                    poster: entry.showPoster,
                                    background: entry.showBackground,
                                    logo: nil,
                                    releaseInfo: nil,
                                    rating: nil
                                )
                                let isAired = entry.dayOffset <= 0
                                NavigationLink(value: showCard) {
                                    HStack(spacing: 12) {
                                        PolarImage(
                                            url: (isAired ? entry.thumbnail : nil) ?? entry.showBackground ?? entry.showPoster,
                                            maxPixelSize: 320
                                        )
                                        .frame(width: 96, height: 56)
                                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))

                                        VStack(alignment: .leading, spacing: 3) {
                                            Text(entry.showName)
                                                .font(.polar(.subheadline, weight: .semibold))
                                                .lineLimit(1)
                                            Text(episodeLabel(entry))
                                                .font(.polar(.caption))
                                                .foregroundStyle(.secondary)
                                                .lineLimit(1)
                                        }
                                    }
                                    .padding(.vertical, 2)
                                }
                            }
                        } header: {
                            HStack {
                                Text(dayHeaderTitle(group))
                                    .font(.polar(.subheadline, weight: .bold))
                                    .foregroundStyle(group.dayOffset == 0 ? PolarColors.accent : .primary)
                                Spacer()
                                Text(group.airDate)
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                .listStyle(.insetGrouped)
            }
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .navigationTitle("Calendar")
        .navigationBarTitleDisplayMode(.inline)
        .refreshable {
            await loadCalendar()
        }
        .task {
            await loadCalendar()
        }
    }

    private func dayHeaderTitle(_ group: DayGroup) -> String {
        switch group.dayOffset {
        case 0: return "Today"
        case 1: return "Tomorrow"
        case -1: return "Yesterday"
        default:
            let df = DateFormatter()
            df.dateFormat = "yyyy-MM-dd"
            if let d = df.date(from: group.airDate) {
                let out = DateFormatter()
                out.dateFormat = "EEEE, MMM d"
                return out.string(from: d)
            }
            return group.airDate
        }
    }

    private func episodeLabel(_ e: CalendarEntryInfo) -> String {
        if let title = e.episodeTitle, !title.isEmpty {
            return "S\(e.season) E\(e.episode) · \(title)"
        }
        return "S\(e.season) E\(e.episode)"
    }

    private func loadCalendar() async {
        guard let client = model.client else { return }
        loading = true
        entries = await client.calendarEpisodes(includeAll: false)
        loading = false
    }
}
