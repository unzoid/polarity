import PolarKit
import SwiftUI

/// Framed living-room cinema hero showcase:
/// - Frame `1784×708pt`, radius `20pt`, crisp `1.5pt` translucent rounded border (`white@0.24` / `0.30`).
/// - Top-aligned widescreen backdrop with balanced left + bottom scrims.
/// - Immediate Frame-0 rendering of title logo, plain `Genre • Year • Seasons/Runtime • Age • [CC]`
///   facts line, 3-line synopsis, Liquid Glass `Play` & `More Info` capsules, and bottom-trailing
///   real-data Polarity contextual badges (never hidden behind calm-preview fades or delayed reveals).
struct TVHeroBanner: View {
    private enum HeroControl: Hashable {
        case play
        case moreInfo
    }

    let card: Card
    var isAnime: Bool = false
    var rowTitle: String? = nil
    var rowID: String? = nil
    var isPageActive: Bool = true
    var focusHeroToken: Int = 0
    var storageNotice: String? = nil
    var onPlay: (Card) -> Void
    var onOpenDetail: (Card) -> Void
    var onFocusChanged: ((Bool) -> Void)? = nil

    @EnvironmentObject private var library: Library
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var focusedControl: HeroControl?
    @Namespace private var heroScope

    init(
        card: Card,
        isAnime: Bool = false,
        rowTitle: String? = nil,
        rowID: String? = nil,
        isPageActive: Bool = true,
        focusHeroToken: Int = 0,
        storageNotice: String? = nil,
        onPlay: @escaping (Card) -> Void,
        onOpenDetail: @escaping (Card) -> Void,
        onFocusChanged: ((Bool) -> Void)? = nil
    ) {
        self.card = card
        self.isAnime = isAnime
        self.rowTitle = rowTitle
        self.rowID = rowID
        self.isPageActive = isPageActive
        self.focusHeroToken = focusHeroToken
        self.storageNotice = storageNotice
        self.onPlay = onPlay
        self.onOpenDetail = onOpenDetail
        self.onFocusChanged = onFocusChanged
    }

    static func focusReturnID(for cardID: String) -> String {
        "hero:\(cardID)"
    }

    private var info: TVEnrichedCardInfo? {
        library.cachedInfo(for: card)
    }

    private var resolvedCard: Card {
        library.resolvedCard(for: card)
    }

    private var activeResume: Resume? {
        guard let resume = library.latestResume(for: card.id),
              resume.duration > 0,
              resume.position > 0,
              resume.progressFraction < library.watchedThresholdFraction else {
            return nil
        }
        return resume
    }

    private var isHeroFocused: Bool {
        focusedControl != nil
    }

    private var playPresentation: PlayTargetLabel.Presentation {
        PlayTargetLabel.presentation(
            for: resolvedCard,
            resume: activeResume,
            watchedThreshold: library.watchedThresholdFraction
        )
    }

    private var formattedFacts: TVFactsFormatter.Output {
        TVFactsFormatter.format(
            card: resolvedCard,
            info: info,
            includeRating: library.settings.ratingsEnabled && library.settings.ratingsOnHero,
            includeWatched: false
        )
    }

    private var synopsisText: String? {
        guard let raw = info?.description?.trimmingCharacters(in: .whitespacesAndNewlines).tvDecodingHTMLEntities,
              !raw.isEmpty else {
            return nil
        }
        return raw
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: TVTheme.heroRadius, style: .continuous)

        VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .bottomLeading) {
                // 1. Top-aligned widescreen backdrop
                TVArtworkImage(
                    url: resolvedCard.background ?? resolvedCard.poster,
                    fallbackURL: resolvedCard.poster,
                    label: resolvedCard.name,
                    maxPixelSize: 1920,
                    contentMode: .fill,
                    alignment: .top
                )
                .frame(width: TVTheme.heroSize.width, height: TVTheme.heroSize.height)

                // 2. Left readability scrim
                LinearGradient(
                    stops: [
                        .init(color: Color.black.opacity(0.82), location: 0.0),
                        .init(color: Color.black.opacity(0.56), location: 0.26),
                        .init(color: Color.black.opacity(0.18), location: 0.50),
                        .init(color: .clear, location: 0.68),
                    ],
                    startPoint: .leading,
                    endPoint: .trailing
                )

                // 3. Bottom readability scrim
                LinearGradient(
                    stops: [
                        .init(color: Color.black.opacity(0.74), location: 0.0),
                        .init(color: Color.black.opacity(0.28), location: 0.28),
                        .init(color: .clear, location: 0.50),
                    ],
                    startPoint: .bottom,
                    endPoint: .top
                )

                // 4. Immediate Frame-0 editorial column (bottom-leading)
                editorialColumn
                    .padding(.leading, 64)
                    .padding(.bottom, 52)

                // 5. Bottom-trailing resume progress & real-data Polarity contextual badges
                bottomTrailingAccessories
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                    .padding(.trailing, 48)
                    .padding(.bottom, 52)
                    .allowsHitTesting(false)
            }
            .frame(width: TVTheme.heroSize.width, height: TVTheme.heroSize.height)
            .clipShape(shape)
            .overlay(
                shape.strokeBorder(
                    Color.white.opacity(isHeroFocused ? 0.30 : 0.24),
                    lineWidth: TVTheme.heroBorderWidth
                )
                .allowsHitTesting(false)
            )
            .padding(.horizontal, TVTheme.inset)

            if let storageNotice, !storageNotice.isEmpty {
                Text(storageNotice)
                    .font(.polar(20, weight: .medium, relativeTo: .callout))
                    .foregroundStyle(PolarColors.warning)
                    .lineLimit(1)
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.top, 8)
            }
        }
        .focusSection()
        .focusScope(heroScope)
        .defaultFocus($focusedControl, .play)
        .onPlayPauseCommand {
            onPlay(resolvedCard)
        }
        .onChange(of: isHeroFocused) { _, focused in
            onFocusChanged?(focused)
            if focused {
                library.updateAmbientTint(for: resolvedCard)
            }
        }
        .onChange(of: focusHeroToken) { _, _ in
            guard isPageActive, router.titleStack.isEmpty else { return }
            Task { @MainActor in
                await Task.yield()
                guard isPageActive, router.titleStack.isEmpty else { return }
                focusedControl = .play
                try? await Task.sleep(for: .milliseconds(45))
                if isPageActive, router.titleStack.isEmpty, focusedControl == nil {
                    focusedControl = .play
                }
            }
        }
        .onChange(of: router.titleStack.isEmpty) { _, isEmpty in
            guard isEmpty, router.returnFocusID == Self.focusReturnID(for: card.id) else { return }
            Task { @MainActor in
                await Task.yield()
                guard router.titleStack.isEmpty else { return }
                focusedControl = .play
                router.returnFocusID = nil
            }
        }
        .onAppear {
            claimInitialHeroFocusIfNeeded()
        }
        .task(id: card.id) {
            claimInitialHeroFocusIfNeeded()
            await library.enrichCardIfNeeded(card)
        }
    }

    private func claimInitialHeroFocusIfNeeded() {
        let shouldClaimColdLaunch = !router.hasClaimedInitialHeroFocus && router.selectedTab == .home
        guard isPageActive, router.titleStack.isEmpty, focusedControl == nil else {
            return
        }
        guard shouldClaimColdLaunch || !router.isTopNavFocused else {
            return
        }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(60))
            guard isPageActive, router.titleStack.isEmpty, focusedControl == nil else {
                return
            }
            if !router.hasClaimedInitialHeroFocus && router.selectedTab == .home {
                router.hasClaimedInitialHeroFocus = true
                focusedControl = .play
            } else if !router.isTopNavFocused {
                focusedControl = .play
            }
        }
    }

    private var editorialColumn: some View {
        let facts = formattedFacts

        return VStack(alignment: .leading, spacing: 0) {
            PolarTitleLogo(
                logoURL: resolvedCard.logo,
                backdropURL: resolvedCard.background,
                title: resolvedCard.name,
                spot: .hero,
                maxHeight: 132,
                alignment: .bottomLeading,
                fallbackFont: TVTheme.heroLogoFallbackFont
            )
            .frame(maxWidth: 540, maxHeight: 132, alignment: .bottomLeading)

            if !facts.parts.isEmpty || facts.certification != nil {
                Spacer().frame(height: 16)

                TVFactsLine(
                    parts: facts.parts,
                    certification: facts.certification,
                    font: TVTheme.heroFactsFont,
                    color: TVTheme.ink,
                    dotColor: TVTheme.ink.opacity(0.48),
                    showCC: facts.showCC,
                    plainCertification: true
                )
            }

            if let synopsisText {
                Spacer().frame(height: 14)

                Text(synopsisText)
                    .font(TVTheme.heroSynopsisFont)
                    .lineSpacing(6)
                    .foregroundStyle(TVTheme.ink.opacity(0.90))
                    .lineLimit(3)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 680, alignment: .leading)
            }

            Spacer().frame(height: 28)

            TVGlassButtonGroup(spacing: 16) {
                Button {
                    onPlay(resolvedCard)
                } label: {
                    HStack(spacing: 10) {
                        Image(systemName: playPresentation.systemImage)
                            .font(.system(size: 20, weight: .semibold))
                        Text(playPresentation.title)
                    }
                }
                .buttonStyle(TVLiquidGlassHeroButtonStyle(height: 60, horizontalPadding: 30, anchor: .leading))
                .focused($focusedControl, equals: .play)
                .prefersDefaultFocus(true, in: heroScope)

                Button {
                    onOpenDetail(resolvedCard)
                } label: {
                    Text(PolarL10n.string("apple_player.tvMoreInfo", defaultValue: "More Info"))
                }
                .buttonStyle(TVLiquidGlassHeroButtonStyle(height: 60, horizontalPadding: 30, anchor: .center))
                .focused($focusedControl, equals: .moreInfo)
            }
        }
        .frame(width: 720, alignment: .leading)
    }

    private var bottomTrailingAccessories: some View {
        VStack(alignment: .trailing, spacing: 14) {
            if let resume = activeResume {
                resumeContextualView(resume)
            }

            TVContextualBadges(
                card: resolvedCard,
                rowTitle: rowTitle,
                rowID: rowID,
                maxBadges: activeResume != nil ? 1 : 2,
                alignment: .trailing
            )
        }
    }

    private func resumeContextualView(_ resume: Resume) -> some View {
        let caption = resume.tvHeroResumeCaption
        return VStack(alignment: .trailing, spacing: 10) {
            if !caption.isEmpty {
                Text(caption)
                    .font(.polar(20, weight: .semibold, relativeTo: .callout))
                    .foregroundStyle(TVTheme.ink.opacity(0.88))
                    .shadow(color: .black.opacity(0.60), radius: 6)
                    .lineLimit(1)
            }
            TVProgressBar(fraction: resume.progressFraction, height: 4)
                .frame(width: 220)
        }
    }
}
