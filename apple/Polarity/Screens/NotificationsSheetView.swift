import PolarKit
import SwiftUI

/// The bell (`src/phone/NotificationsSheet.tsx`): what's new for you, as Netflix's Notifications are. Polarity's
/// news is the episodes of your shows that came out this past week (the Calendar's), newest first; a tap opens
/// the show.
struct NotificationsSheetView: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.titleDrawer) private var drawer

    @State private var entries: [CalendarEntryInfo] = []
    @State private var loading = true

    var body: some View {
        NavigationStack {
            Group {
                if loading && entries.isEmpty {
                    ProgressView()
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if entries.isEmpty {
                    ContentUnavailableView(
                        "Nothing New Yet",
                        systemImage: "bell",
                        description: Text("New episodes of the shows you follow show up here.")
                    )
                } else {
                    List(entries, id: \.videoId) { entry in
                        Button {
                            dismiss()
                            let card = Card(
                                id: entry.showId,
                                kind: "series",
                                name: entry.showName,
                                poster: entry.showPoster,
                                background: entry.showBackground,
                                logo: nil,
                                releaseInfo: nil,
                                rating: nil
                            )
                            Task { @MainActor in
                                try? await Task.sleep(for: .milliseconds(320))
                                drawer?.open(card: card)
                            }
                        } label: {
                            row(entry)
                        }
                        .buttonStyle(.plain)
                        .listRowBackground(Color.clear)
                        .listRowSeparator(.hidden)
                    }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                }
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle("Notifications")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .task {
            guard let client = model.client else { return }
            let all = await client.calendarEpisodes(includeAll: true)
            entries = all
                .filter { $0.dayOffset <= 0 && $0.dayOffset >= -7 }
                .sorted { $0.dayOffset > $1.dayOffset }
            loading = false
        }
    }

    private func row(_ entry: CalendarEntryInfo) -> some View {
        HStack(spacing: 12) {
            PolarImage(url: entry.thumbnail ?? entry.showBackground ?? entry.showPoster, maxPixelSize: 360)
                .frame(width: 124, height: 70)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            VStack(alignment: .leading, spacing: 3) {
                Text("New Episode")
                    .font(.polar(15, weight: .bold))
                    .foregroundStyle(.white)
                Text("\(entry.showName): S\(entry.season) E\(entry.episode)\(entry.episodeTitle.map { " · \($0)" } ?? "")")
                    .font(.polar(13))
                    .foregroundStyle(.white.opacity(0.75))
                    .lineLimit(2)
                Text(entry.dayOffset == 0 ? "Today" : entry.dayOffset == -1 ? "Yesterday" : "\(-entry.dayOffset) days ago")
                    .font(.polar(12))
                    .foregroundStyle(.white.opacity(0.45))
            }
            Spacer(minLength: 0)
        }
        .padding(.vertical, 4)
        .contentShape(Rectangle())
    }
}
