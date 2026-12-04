import PolarKit
import SwiftUI

private struct ChosenSource: Identifiable {
    let id: String
    let source: Source

    init(source: Source) {
        self.id = source.url
        self.source = source
    }
}

/// The sources the account's add-ons have for one video, best first, ranked by `PolarClient`
/// for this Apple TV's display and codec capabilities.
struct SourcesView: View {
    let playing: Playing
    @EnvironmentObject private var library: Library
    @State private var response: ScoredSourcesResponse?
    @State private var chosen: ChosenSource?

    var body: some View {
        Group {
            if let response {
                if response.sources.isEmpty {
                    Notice(title: "No sources", message: emptyReason(response))
                } else {
                    list(response)
                }
            } else {
                VStack(spacing: 24) {
                    ProgressView()
                    Text("Looking for sources…").foregroundStyle(.secondary)
                }
            }
        }
        .navigationTitle(heading)
        .task { await load() }
        .fullScreenCover(item: $chosen) { picked in
            PlayerScreen(playing: playing, source: picked.source)
        }
    }

    private var heading: String {
        guard let episode = playing.episode else { return playing.card.name }
        return "\(playing.card.name) · S\(episode.season) E\(episode.episode)"
    }

    private func list(_ response: ScoredSourcesResponse) -> some View {
        let matching = response.sources.filter { !$0.source.otherEpisode }
        let others = response.sources.filter { $0.source.otherEpisode }
        return List {
            if !response.failed.isEmpty {
                Section {
                    Text("Didn't answer: \(response.failed.joined(separator: ", "))")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            if let best = matching.first {
                Section("Best Match") {
                    sourceRow(best)
                }
            }
            let more = Array(matching.dropFirst())
            if !more.isEmpty {
                Section("More Sources") {
                    ForEach(Array(more.enumerated()), id: \.offset) { _, item in
                        sourceRow(item)
                    }
                }
            }
            if !others.isEmpty {
                Section("Other Episodes") {
                    ForEach(Array(others.enumerated()), id: \.offset) { _, item in
                        sourceRow(item)
                    }
                }
            }
        }
    }

    private func sourceRow(_ item: ScoredSourceItem) -> some View {
        let source = item.source
        return Button {
            chosen = ChosenSource(source: source)
        } label: {
            VStack(alignment: .leading, spacing: 6) {
                Text(source.label.isEmpty ? source.addon : "\(source.label) · \(source.addon)")
                    .font(.headline)
                if !source.text.isEmpty {
                    Text(source.text).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                }
                if source.otherEpisode {
                    Text("Its file names another episode").font(.caption).foregroundStyle(.orange)
                }
            }
        }
    }

    private func emptyReason(_ response: ScoredSourcesResponse) -> String {
        if response.asked.isEmpty {
            return "None of the account's add-ons has sources for this. Add-ons are set up on the account from another device."
        }
        return "The add-ons asked (\(response.asked.joined(separator: ", "))) have no source the Apple TV can play for this."
    }

    private func load() async {
        guard let client = library.client, response == nil else { return }
        response = await client.sources(
            kind: playing.card.kind,
            videoId: playing.videoId,
            device: library.deviceCapabilities(),
            runtimeSec: nil,
            connectionMbps: nil
        )
    }
}
