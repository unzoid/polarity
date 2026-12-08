import Foundation
import PolarKit
import SwiftUI

private struct ChosenSource: Identifiable {
    let id = UUID()
    let playing: Playing
    let source: Source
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
                    Notice(
                        title: PolarL10n.string("apple_player.tvNoSourcesTitle", defaultValue: "No sources"),
                        message: emptyReason(response)
                    )
                } else {
                    list(response)
                }
            } else {
                VStack(spacing: 24) {
                    ProgressView()
                    Text(PolarL10n.string("apple_player.tvLookingForSources", defaultValue: "Looking for sources…")).foregroundStyle(.secondary)
                }
            }
        }
        .navigationTitle(heading)
        .task { await load() }
        .fullScreenCover(item: $chosen) { picked in
            PlayerScreen(playing: picked.playing, source: picked.source)
        }
    }

    private var heading: String {
        guard let episode = playing.episode else { return playing.card.name }
        return "\(playing.card.name) · \(L10n.Media.seasonEpisode(season: Int(episode.season), episode: Int(episode.episode)))"
    }

    private func list(_ response: ScoredSourcesResponse) -> some View {
        let matching = response.sources.filter { !$0.source.otherEpisode }
        let others = response.sources.filter { $0.source.otherEpisode }
        return List {
            if !response.failed.isEmpty {
                Section {
                    Text(
                        PolarL10n.format(
                            "apple_player.tvAddonsDidntAnswer",
                            defaultValue: "Didn't answer: %1$@",
                            response.failed.joined(separator: ", ")
                        )
                    )
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            if let best = matching.first {
                Section(PolarL10n.string("apple_player.tvBestMatch", defaultValue: "Best Match")) {
                    sourceRow(best)
                }
            }
            let more = Array(matching.dropFirst())
            if !more.isEmpty {
                Section(PolarL10n.string("apple_player.tvMoreSources", defaultValue: "More Sources")) {
                    ForEach(Array(more.enumerated()), id: \.offset) { _, item in
                        sourceRow(item)
                    }
                }
            }
            if !others.isEmpty {
                Section(PolarL10n.string("apple_player.tvOtherEpisodes", defaultValue: "Other Episodes")) {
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
            chosen = ChosenSource(playing: resolvedPlaying(), source: source)
        } label: {
            VStack(alignment: .leading, spacing: 6) {
                Text(source.label.isEmpty ? source.addon : "\(source.label) · \(source.addon)")
                    .font(.headline)
                if !source.text.isEmpty {
                    Text(source.text).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                }
                if source.otherEpisode {
                    Text(PolarL10n.string("apple_player.tvFileNamesAnotherEpisode", defaultValue: "Its file names another episode"))
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
        }
    }

    /// Resolves the latest saved progress for this video so switching sources or re-opening
    /// playback never restarts from a stale `resumeAt`.
    private func resolvedPlaying() -> Playing {
        guard let client = library.client else { return playing }
        let latest = client.progressFor(metaId: playing.card.id)
            .first(where: { $0.videoId == playing.videoId })
        guard let latest else { return playing }
        return Playing(
            card: playing.card,
            videoId: playing.videoId,
            episode: playing.episode,
            resumeAt: resumeAt(latest)
        )
    }

    private func emptyReason(_ response: ScoredSourcesResponse) -> String {
        if response.asked.isEmpty {
            return PolarL10n.string(
                "apple_player.tvNoAddonsSourcesEmpty",
                defaultValue: "None of the account's add-ons has sources for this. Add-ons are set up on the account from another device."
            )
        }
        return PolarL10n.format(
            "apple_player.tvNoPlayableSourcesFromAddons",
            defaultValue: "The add-ons asked (%1$@) have no source the Apple TV can play for this.",
            response.asked.joined(separator: ", ")
        )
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
