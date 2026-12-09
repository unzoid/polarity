import PolarKit
import SwiftUI

/// Home: the account bar, Continue Watching, My Library, then PolarClient's shelves and add-on rows.
struct HomeView: View {
    @EnvironmentObject private var library: Library

    var body: some View {
        ScrollView(.vertical) {
            LazyVStack(alignment: .leading, spacing: 48) {
                AccountBar()
                if !library.continueWatching.isEmpty {
                    TvShelf(title: L10n.Browse.continueWatching) {
                        ForEach(library.continueWatching, id: \.videoId) { resume in
                            NavigationLink(value: resume.playing) {
                                TvResumeCard(resume: resume)
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                }
                if !library.savedLibrary.isEmpty {
                    TvShelf(title: PolarL10n.string("apple_player.tvMyLibrary", defaultValue: "My Library")) {
                        ForEach(library.savedLibrary, id: \.id) { saved in
                            NavigationLink(value: saved.asCard) {
                                TvPosterCard(card: saved.asCard)
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                }
                ForEach(library.rows, id: \.id) { row in
                    TvShelf(title: row.title) {
                        ForEach(row.cards, id: \.id) { card in
                            NavigationLink(value: card) {
                                TvPosterCard(card: card)
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                }
                if library.rows.isEmpty {
                    if library.loading {
                        ProgressView().frame(maxWidth: .infinity)
                    } else {
                        VStack(spacing: 28) {
                            Notice(
                                title: PolarL10n.string("apple_player.tvNothingToShow", defaultValue: "Nothing to show yet"),
                                message: PolarL10n.string(
                                    "apple_player.tvHomeLoadFailed",
                                    defaultValue: "Home's rows couldn't be loaded. Check the Apple TV's network connection."
                                )
                            )
                            Button(PolarL10n.string("apple_player.tryAgain", defaultValue: "Try Again")) {
                                Task { await library.reloadHome() }
                            }
                        }
                        .frame(maxWidth: .infinity)
                        .focusSection()
                    }
                }
            }
            .padding(.vertical, 20)
        }
        .task { await library.loadHome() }
        .onAppear { library.refreshProgress() }
    }
}

/// Who's watching, as a link to the Account page, and what of the profile or storage didn't come across.
struct AccountBar: View {
    @EnvironmentObject private var account: Account
    @EnvironmentObject private var library: Library

    var body: some View {
        HStack(spacing: 40) {
            NavigationLink(value: SearchPage()) {
                Label(L10n.Nav.search, systemImage: "magnifyingglass")
            }
            NavigationLink(value: AccountPage()) {
                Label(label, systemImage: "person.crop.circle")
            }
            VStack(alignment: .leading, spacing: 6) {
                if let problem = library.storageProblem {
                    Text(
                        PolarL10n.format(
                            "apple_player.tvStorageProblemNotice",
                            defaultValue: "Watch progress couldn't be read (%1$@), so it won't be saved to disk this run.",
                            problem
                        )
                    )
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .lineLimit(2)
                }
                if let notice = account.notice {
                    Text(notice)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
            }
        }
        .focusSection()
    }

    private var label: String {
        switch account.state {
        case let .watching(profile?): return profile.name
        case .unavailable: return L10n.Settings.Section.account
        default: return account.signedIn ? L10n.Settings.Section.account : L10n.Account.signIn
        }
    }
}

/// A titled row of cards, scrolling sideways. Relies on tvOS's built-in safe-area insets rather than doubling 80pt.
struct TvShelf<Content: View>: View {
    let title: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            Text(title)
                .font(.title3)
                .bold()
            ScrollView(.horizontal) {
                LazyHStack(spacing: 40) {
                    content
                }
                .padding(.vertical, 30)
            }
            .scrollClipDisabled()
        }
        .focusSection()
    }
}

/// A title's poster lockup: rounded artwork lifts cleanly above its label.
struct TvPosterCard: View {
    let card: Card

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            TvArtwork(url: card.poster, label: card.name)
                .frame(width: 240, height: 360)
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            Text(card.name)
                .font(.caption)
                .lineLimit(1)
                .frame(width: 240, alignment: .leading)
        }
    }
}

/// A Continue Watching lockup: rounded widescreen artwork lifts above its subtitle.
struct TvResumeCard: View {
    let resume: Resume

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            TvArtwork(url: resume.background ?? resume.poster, label: resume.name)
                .frame(width: 480, height: 270)
                .overlay(alignment: .bottom) {
                    LinearGradient(colors: [.clear, .black.opacity(0.65)], startPoint: .top, endPoint: .bottom)
                        .frame(height: 64)
                }
                .overlay(alignment: .bottom) {
                    ProgressView(value: resume.duration > 0 ? min(resume.position / resume.duration, 1) : 0)
                        .environment(\.layoutDirection, .leftToRight)
                        .padding(16)
                }
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            Text(resume.tvSubtitle)
                .font(.caption)
                .lineLimit(1)
                .frame(width: 480, alignment: .leading)
        }
    }
}

extension Resume {
    /// "Name" for a movie, "Name · S1, E5" for an episode.
    var tvSubtitle: String {
        guard let season, let episode else { return name }
        return "\(name) · \(L10n.Media.seasonEpisode(season: Int(season), episode: Int(episode)))"
    }
}

/// A picture from the web, or the title's name on a plain card while there's none.
struct TvArtwork: View {
    let url: String?
    let label: String

    var body: some View {
        AsyncImage(url: url.flatMap(URL.init(string:))) { phase in
            if let image = phase.image {
                image.resizable().aspectRatio(contentMode: .fill)
            } else {
                ZStack {
                    Rectangle().fill(.quaternary)
                    Text(label)
                        .font(.caption)
                        .multilineTextAlignment(.center)
                        .padding()
                }
            }
        }
        .clipped()
    }
}
