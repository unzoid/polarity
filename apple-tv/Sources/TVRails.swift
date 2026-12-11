import Foundation
import PolarKit
import SwiftUI

// MARK: - Rail Data Model

/// One title item displayed inside a `TVUniformRail` (and `TVBrowseStage`).
///
/// `badge` is preserved for source-data compatibility only and is intentionally never
/// rendered on poster artwork (real contextual badges live cleanly on `TVHeroBanner` and `TVBrowseStage`).
struct TVRailItem: Identifiable, Hashable, Sendable {
    let id: String
    let card: Card
    let resume: Resume?
    let kicker: String?
    let badge: String?
    let isAnime: Bool
    let rowID: String?
    let rowTitle: String?

    init(
        card: Card,
        resume: Resume? = nil,
        kicker: String? = nil,
        badge: String? = nil,
        isAnime: Bool = false,
        rowID: String? = nil,
        rowTitle: String? = nil,
        id: String? = nil
    ) {
        self.id = id ?? resume?.videoId ?? card.id
        self.card = card
        self.resume = resume
        self.kicker = kicker
        self.badge = badge
        self.isAnime = isAnime
        self.rowID = rowID
        self.rowTitle = rowTitle
    }
}

/// Uniform card aspect geometry for `TVUniformRail`.
enum TVRailCardStyle: Equatable, Sendable {
    /// 2:3 portrait poster (`214×321pt` — 7 full cards + 8th peeking across `1784pt`).
    case poster
    /// 16:9 widescreen card (`360×202pt` — 4 full cards + 5th peeking, used for Continue Watching).
    case landscape

    var cardSize: CGSize {
        switch self {
        case .poster: return TVTheme.posterSize
        case .landscape: return TVTheme.landscapeCardSize
        }
    }
}

// MARK: - Desktop TV Mode Pinned Preview Stage

/// Full-bleed pinned top showcase (`536pt` on browse tabs, `500pt` on Library) matching Polarity
/// Desktop TV Mode (`src/tv/TvStage.tsx`). Displays the currently focused card's feathered
/// widescreen backdrop, title logo, optional resume/anime kicker, formatted facts line, 2-line
/// synopsis, and real-data Polarity contextual badges — zero card resizing whiplash.
struct TVBrowseStage: View {
    let item: TVRailItem?
    var height: CGFloat = TVTheme.stageHeight

    @EnvironmentObject private var library: Library
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(item: TVRailItem?, height: CGFloat = TVTheme.stageHeight) {
        self.item = item
        self.height = height
    }

    private var resolvedCard: Card? {
        guard let item else { return nil }
        return library.resolvedCard(for: item.card)
    }

    private var info: TVEnrichedCardInfo? {
        guard let item else { return nil }
        return library.cachedInfo(for: item.card)
    }

    private var activeResume: Resume? {
        guard let item else { return nil }
        let candidate = item.resume ?? library.latestResume(for: item.card.id)
        guard let resume = candidate,
              resume.duration > 0,
              resume.position > 0,
              resume.progressFraction < library.watchedThresholdFraction else {
            return nil
        }
        return resume
    }

    private var isWatched: Bool {
        guard let item else { return false }
        if let resume = item.resume, resume.duration > 0,
           resume.progressFraction >= library.watchedThresholdFraction {
            return true
        }
        return library.isWatched(item.card.id)
    }

    private var stageKicker: String? {
        if let resume = activeResume {
            var parts: [String] = []
            if let s = resume.season, let e = resume.episode {
                parts.append(L10n.Media.seasonEpisode(season: Int(s), episode: Int(e)))
            }
            if let remaining = resume.tvRemainingText, !remaining.isEmpty {
                parts.append(remaining)
            }
            if !parts.isEmpty {
                return parts.joined(separator: " · ")
            }
        }
        if let kicker = item?.kicker?.trimmingCharacters(in: .whitespacesAndNewlines), !kicker.isEmpty {
            return kicker
        }
        return nil
    }

    private var synopsisText: String? {
        guard let raw = info?.description?.trimmingCharacters(in: .whitespacesAndNewlines).tvDecodingHTMLEntities,
              !raw.isEmpty else {
            return nil
        }
        return raw
    }

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Color.clear

            if let card = resolvedCard {
                // 1. Right-anchored widescreen backdrop with feathered leading & bottom masks
                TVArtworkImage(
                    url: card.background ?? card.poster,
                    fallbackURL: card.poster,
                    label: "",
                    maxPixelSize: 1600,
                    contentMode: .fill,
                    alignment: .top
                )
                .id(card.background ?? card.poster ?? card.id)
                .frame(width: 1380, height: height)
                .clipped()
                .mask {
                    LinearGradient(
                        stops: [
                            .init(color: .clear, location: 0.0),
                            .init(color: .black, location: 0.38),
                            .init(color: .black, location: 1.0),
                        ],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                }
                .mask {
                    LinearGradient(
                        stops: [
                            .init(color: .black, location: 0.0),
                            .init(color: .black, location: 0.56),
                            .init(color: .clear, location: 1.0),
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                }
                .transition(reduceMotion ? .identity : .opacity)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.28), value: card.id)

                // 2. Left directional vignette & bottom merge into rails canvas
                LinearGradient(
                    stops: [
                        .init(color: Color.black.opacity(0.84), location: 0.0),
                        .init(color: Color.black.opacity(0.58), location: 0.28),
                        .init(color: Color.black.opacity(0.18), location: 0.52),
                        .init(color: .clear, location: 0.70),
                    ],
                    startPoint: .leading,
                    endPoint: .trailing
                )

                LinearGradient(
                    stops: [
                        .init(color: .clear, location: 0.58),
                        .init(color: Color.black.opacity(0.55), location: 0.84),
                        .init(color: Color.black.opacity(0.92), location: 1.0),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )

                // 3. Bottom-leading editorial metadata block (no eyebrow)
                stageEditorial(for: card)
                    .id(card.id)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomLeading)
                    .padding(.leading, TVTheme.inset)
                    .padding(.bottom, 32)
                    .transition(reduceMotion ? .identity : .opacity)
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.22), value: card.id)

                // 4. Bottom-trailing contextual badges & resume progress
                stageTrailingAccessories(for: card)
                    .id("acc:\(card.id)")
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
                    .padding(.trailing, TVTheme.inset)
                    .padding(.bottom, 32)
                    .transition(reduceMotion ? .identity : .opacity)
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.22), value: card.id)
            }
        }
        .frame(maxWidth: .infinity)
        .frame(height: height)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func stageEditorial(for card: Card) -> some View {
        let facts = TVFactsFormatter.format(
            card: card,
            info: info,
            includeRating: library.settings.ratingsEnabled && library.settings.ratingsOnHero,
            includeWatched: isWatched
        )

        return VStack(alignment: .leading, spacing: 0) {
            PolarTitleLogo(
                logoURL: card.logo,
                backdropURL: card.background,
                title: card.name,
                spot: .hero,
                maxHeight: 108,
                alignment: .bottomLeading,
                fallbackFont: TVTheme.stageLogoFallbackFont
            )
            .frame(maxWidth: 480, maxHeight: 108, alignment: .bottomLeading)

            if let kicker = stageKicker {
                Spacer().frame(height: 10)
                Text(kicker)
                    .font(.polar(19, weight: .semibold, relativeTo: .callout))
                    .foregroundStyle(TVTheme.ink.opacity(0.92))
                    .lineLimit(1)
            }

            if !facts.parts.isEmpty || facts.certification != nil {
                Spacer().frame(height: stageKicker == nil ? 12 : 6)
                TVFactsLine(
                    parts: facts.parts,
                    certification: facts.certification,
                    font: TVTheme.stageFactsFont,
                    color: TVTheme.ink,
                    dotColor: TVTheme.ink.opacity(0.48),
                    showCC: facts.showCC,
                    plainCertification: true
                )
            }

            if let synopsisText {
                Spacer().frame(height: 10)
                Text(synopsisText)
                    .font(TVTheme.stageSynopsisFont)
                    .lineSpacing(5)
                    .foregroundStyle(TVTheme.ink.opacity(0.84))
                    .lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 720, alignment: .leading)
            }
        }
        .frame(width: 760, alignment: .leading)
    }

    private func stageTrailingAccessories(for card: Card) -> some View {
        VStack(alignment: .trailing, spacing: 12) {
            if let resume = activeResume {
                TVProgressBar(fraction: resume.progressFraction, height: 4)
                    .frame(width: 200)
            }

            TVContextualBadges(
                card: card,
                rowTitle: item?.rowTitle,
                rowID: item?.rowID,
                maxBadges: activeResume != nil ? 1 : 2,
                alignment: .trailing
            )
        }
    }
}

// MARK: - Dense Uniform Horizontal Rail (Desktop TV Mode Parity)

/// Non-expanding horizontal cinema shelf (`214×321pt` 2:3 posters or `360×202pt` 16:9 landscape
/// Continue Watching cards). Keeps 7+ posters (or 4+ landscape cards) visible simultaneously with
/// zero horizontal width resizing, crisp `1.06×` focus lift, 3pt outside white ring, specular gloss
/// sheen, and generous vertical/horizontal focus headroom so rings never clip.
struct TVUniformRail: View {
    let title: String
    let items: [TVRailItem]
    var cardStyle: TVRailCardStyle = .poster
    var isActiveRow: Bool = true
    var dimWhenInactive: Bool = false
    var showRemoveContinueWatching: Bool = false
    var onFocusWithin: (() -> Void)? = nil
    var onSelect: ((TVRailItem) -> Void)? = nil
    var onPlay: ((TVRailItem) -> Void)? = nil
    var onOpenDetail: ((TVRailItem) -> Void)? = nil
    var onOpenMenu: ((TVRailItem, CGRect) -> Void)? = nil
    var onFocusItem: ((TVRailItem) -> Void)? = nil

    @EnvironmentObject private var library: Library
    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @FocusState private var focusedID: String?
    @State private var rememberedID: String?
    @Namespace private var railScope

    init(
        title: String,
        items: [TVRailItem],
        cardStyle: TVRailCardStyle = .poster,
        isActiveRow: Bool = true,
        dimWhenInactive: Bool = false,
        showRemoveContinueWatching: Bool = false,
        onFocusWithin: (() -> Void)? = nil,
        onSelect: ((TVRailItem) -> Void)? = nil,
        onPlay: ((TVRailItem) -> Void)? = nil,
        onOpenDetail: ((TVRailItem) -> Void)? = nil,
        onOpenMenu: ((TVRailItem, CGRect) -> Void)? = nil,
        onFocusItem: ((TVRailItem) -> Void)? = nil
    ) {
        self.title = title
        self.items = items
        self.cardStyle = cardStyle
        self.isActiveRow = isActiveRow
        self.dimWhenInactive = dimWhenInactive
        self.showRemoveContinueWatching = showRemoveContinueWatching
        self.onFocusWithin = onFocusWithin
        self.onSelect = onSelect
        self.onPlay = onPlay
        self.onOpenDetail = onOpenDetail
        self.onOpenMenu = onOpenMenu
        self.onFocusItem = onFocusItem
    }

    var body: some View {
        ScrollViewReader { scrollProxy in
            VStack(alignment: .leading, spacing: 0) {
                TVSectionHeader(title: title, isActive: isActiveRow)
                    .frame(height: 30, alignment: .leading)
                    .padding(.horizontal, TVTheme.inset)

                ScrollView(.horizontal, showsIndicators: false) {
                    LazyHStack(alignment: .top, spacing: TVTheme.cardGap) {
                        ForEach(items) { item in
                            let isFocused = focusedID == item.id
                            let isPreferred = (rememberedID ?? items.first?.id) == item.id

                            TVUniformCard(
                                item: item,
                                enrichedInfo: library.cachedInfo(for: item.card),
                                cardStyle: cardStyle,
                                isFocused: isFocused,
                                watchedThreshold: library.watchedThresholdFraction,
                                onSelect: { handleSelect(item) },
                                onPlay: { handlePlay(item) },
                                onOpenMenu: onOpenMenu.map { openMenu in
                                    { rect in openMenu(item, rect) }
                                }
                            )
                            .focused($focusedID, equals: item.id)
                            .prefersDefaultFocus(isPreferred, in: railScope)
                            .id(item.id)
                        }
                    }
                    .padding(.horizontal, TVTheme.inset)
                    .padding(.top, 18)
                    .padding(.bottom, 22)
                }
                .scrollClipDisabled()
                .focusSection()
                .focusScope(railScope)
            }
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .opacity(dimWhenInactive && !isActiveRow ? 0.54 : 1.0)
            .animation(reduceMotion ? nil : TVTheme.focus, value: isActiveRow)
            .onChange(of: focusedID) { _, new in
                guard let new, let item = items.first(where: { $0.id == new }) else { return }
                rememberedID = new
                onFocusWithin?()
                onFocusItem?(item)
            }
            .onChange(of: router.titleStack.isEmpty) { _, isEmpty in
                if isEmpty {
                    restoreFocusIfMatching(router.returnFocusID, proxy: scrollProxy)
                }
            }
            .onChange(of: router.returnFocusID) { _, targetID in
                if router.titleStack.isEmpty {
                    restoreFocusIfMatching(targetID, proxy: scrollProxy)
                }
            }
            .onAppear {
                if router.titleStack.isEmpty {
                    restoreFocusIfMatching(router.returnFocusID, proxy: scrollProxy)
                }
            }
            .task(id: focusedID) {
                guard let id = focusedID,
                      let index = items.firstIndex(where: { $0.id == id }) else {
                    return
                }
                let item = items[index]
                if !reduceMotion {
                    try? await Task.sleep(nanoseconds: TVTheme.stageDwell)
                    guard !Task.isCancelled, focusedID == id else { return }
                }
                prefetchNeighbors(around: index)
                await library.enrichCardIfNeeded(item.card)
            }
        }
    }

    // MARK: - Helpers

    private func restoreFocusIfMatching(_ targetID: String?, proxy: ScrollViewProxy) {
        guard router.titleStack.isEmpty,
              let targetID,
              let item = items.first(where: { $0.id == targetID }) else { return }
        rememberedID = targetID
        onFocusWithin?()
        onFocusItem?(item)

        Task { @MainActor in
            await Task.yield()
            guard router.titleStack.isEmpty else { return }
            focusedID = targetID
            if reduceMotion {
                proxy.scrollTo(targetID, anchor: .center)
            } else {
                withAnimation(TVTheme.focus) {
                    proxy.scrollTo(targetID, anchor: .center)
                }
            }
        }
    }

    private func prefetchNeighbors(around index: Int) {
        let neighborIndices = [index + 1, index + 2, index - 1].filter { items.indices.contains($0) }
        let urls: [String] = neighborIndices.compactMap { idx in
            let card = library.resolvedCard(for: items[idx].card)
            let url = card.background ?? card.poster
            return url?.isEmpty == false ? url : nil
        }
        guard !urls.isEmpty else { return }
        Task.detached(priority: .utility) {
            for url in urls {
                _ = await ImagePipeline.shared.load(urlString: url, maxPixelSize: 1280)
            }
        }
    }

    private func handleSelect(_ item: TVRailItem) {
        if let onSelect {
            onSelect(item)
        } else if let onOpenDetail {
            onOpenDetail(item)
        } else {
            router.openDetail(library.resolvedCard(for: item.card), returnFocusID: item.id)
        }
    }

    private func handlePlay(_ item: TVRailItem) {
        if let onPlay {
            onPlay(item)
        } else {
            router.playCard(item.card, resume: item.resume, library: library)
        }
    }

    /// Standard card menu actions for presenting `TVOptionsMenu` from any rail card.
    @MainActor
    static func menuActions(
        for item: TVRailItem,
        library: Library,
        showRemoveContinueWatching: Bool = false,
        onPlay: @escaping () -> Void,
        onOpenDetail: @escaping () -> Void
    ) -> [TVMenuAction] {
        let resolved = library.resolvedCard(for: item.card)
        let isSaved = library.isSaved(resolved.id)
        let hasActiveResume = item.resume.map {
            $0.duration > 0 && $0.position > 0 && $0.progressFraction < library.watchedThresholdFraction
        } ?? false

        var actions: [TVMenuAction] = [
            TVMenuAction(
                id: "play",
                title: hasActiveResume ? L10n.Detail.resume : L10n.Detail.play,
                icon: hasActiveResume ? "arrow.counterclockwise" : "play.fill",
                action: onPlay
            ),
            TVMenuAction(
                id: "detail",
                title: PolarL10n.string("apple_player.tvMoreInfo", defaultValue: "More Info"),
                icon: "info.circle",
                action: onOpenDetail
            ),
            TVMenuAction(
                id: "library",
                title: isSaved ? L10n.AppleBrowse.removeFromMyList : L10n.Detail.addToList,
                icon: isSaved ? "checkmark" : "plus",
                action: { library.toggleSaved(card: resolved) }
            ),
        ]

        if showRemoveContinueWatching {
            actions.append(
                TVMenuAction(
                    id: "remove-cw",
                    title: L10n.AppleBrowse.removeFromContinueWatching,
                    icon: "xmark",
                    isDestructive: true,
                    action: { library.removeFromContinueWatching(metaId: resolved.id) }
                )
            )
        }

        return actions
    }
}

// MARK: - Uniform Rail Card

/// Uniform non-expanding card inside `TVUniformRail`:
/// - `.poster`: `214×321pt` 2:3 artwork (optional 4pt progress bar when resuming).
/// - `.landscape`: `360×202pt` 16:9 artwork with bottom scrim, title logo, and 4pt progress bar.
/// - Focus: `1.06×` lift + 3pt solid white outside ring + subtle `135°` specular gloss sheen + shadow.
struct TVUniformCard: View {
    let item: TVRailItem
    let enrichedInfo: TVEnrichedCardInfo?
    let cardStyle: TVRailCardStyle
    let isFocused: Bool
    let watchedThreshold: Double
    let onSelect: () -> Void
    let onPlay: () -> Void
    var onOpenMenu: ((CGRect) -> Void)? = nil

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var suppressSelectUntil: Date = .distantPast
    @State private var cardFrame: CGRect = .zero

    init(
        item: TVRailItem,
        enrichedInfo: TVEnrichedCardInfo?,
        cardStyle: TVRailCardStyle,
        isFocused: Bool,
        watchedThreshold: Double,
        onSelect: @escaping () -> Void,
        onPlay: @escaping () -> Void,
        onOpenMenu: ((CGRect) -> Void)? = nil
    ) {
        self.item = item
        self.enrichedInfo = enrichedInfo
        self.cardStyle = cardStyle
        self.isFocused = isFocused
        self.watchedThreshold = watchedThreshold
        self.onSelect = onSelect
        self.onPlay = onPlay
        self.onOpenMenu = onOpenMenu
    }

    private var resolvedCard: Card {
        guard let info = enrichedInfo else { return item.card }
        return Card(
            id: item.card.id,
            kind: item.card.kind,
            name: info.card.name.isEmpty ? item.card.name : info.card.name,
            poster: info.card.poster ?? item.card.poster,
            background: info.card.background ?? item.card.background,
            logo: info.card.logo ?? item.card.logo,
            releaseInfo: info.card.releaseInfo ?? item.card.releaseInfo,
            rating: info.resolvedRating ?? item.card.rating
        )
    }

    private var activeProgress: Double? {
        guard let resume = item.resume, resume.duration > 0, resume.position > 0 else { return nil }
        let fraction = resume.progressFraction
        return fraction < watchedThreshold ? fraction : nil
    }

    private var size: CGSize {
        cardStyle.cardSize
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: TVTheme.cardRadius, style: .continuous)

        Button {
            guard Date() >= suppressSelectUntil else { return }
            onSelect()
        } label: {
            ZStack(alignment: .bottomLeading) {
                switch cardStyle {
                case .poster:
                    posterContent
                case .landscape:
                    landscapeContent
                }

                // Subtle top-left specular sheen on focus (matching Desktop TV Mode)
                LinearGradient(
                    stops: [
                        .init(color: Color.white.opacity(0.15), location: 0.0),
                        .init(color: Color.white.opacity(0.04), location: 0.32),
                        .init(color: .clear, location: 0.56),
                    ],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
                .opacity(isFocused ? 1 : 0)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .allowsHitTesting(false)
            }
            .frame(width: size.width, height: size.height)
            .clipShape(shape)
        }
        .buttonStyle(TVArtworkButtonStyle(cornerRadius: TVTheme.cardRadius, lift: TVTheme.cardLift, showRing: true))
        .background(
            GeometryReader { proxy in
                let frame = proxy.frame(in: .global)
                Color.clear
                    .onAppear {
                        if frame.width > 0 && frame.height > 0 {
                            cardFrame = frame
                        }
                    }
                    .onChange(of: frame) { _, next in
                        if next.width > 0 && next.height > 0 {
                            cardFrame = next
                        }
                    }
            }
        )
        .onPlayPauseCommand(perform: onPlay)
        .simultaneousGesture(
            LongPressGesture(minimumDuration: 0.5)
                .onEnded { _ in
                    guard let onOpenMenu else { return }
                    suppressSelectUntil = Date().addingTimeInterval(0.35)
                    let fallback = CGRect(
                        x: TVTheme.inset,
                        y: TVTheme.railsTop + 48,
                        width: size.width,
                        height: size.height
                    )
                    onOpenMenu(cardFrame.width > 0 ? cardFrame : fallback)
                }
        )
        .zIndex(isFocused ? 5 : 0)
        .accessibilityLabel(resolvedCard.name)
    }

    @ViewBuilder
    private var posterContent: some View {
        TVArtworkImage(
            url: resolvedCard.poster ?? resolvedCard.background,
            fallbackURL: resolvedCard.background,
            label: resolvedCard.name,
            maxPixelSize: 480,
            contentMode: .fill
        )
        .frame(width: size.width, height: size.height)

        if let progress = activeProgress {
            VStack(spacing: 0) {
                Spacer(minLength: 0)
                LinearGradient(
                    colors: [.clear, Color.black.opacity(0.75)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 48)
            }
            .overlay(alignment: .bottom) {
                TVProgressBar(fraction: progress, height: 4)
                    .padding(.horizontal, 12)
                    .padding(.bottom, 10)
            }
        }
    }

    @ViewBuilder
    private var landscapeContent: some View {
        TVArtworkImage(
            url: resolvedCard.background ?? resolvedCard.poster,
            fallbackURL: resolvedCard.poster,
            label: resolvedCard.name,
            maxPixelSize: 720,
            contentMode: .fill
        )
        .frame(width: size.width, height: size.height)

        LinearGradient(
            stops: [
                .init(color: Color.black.opacity(0.82), location: 0.0),
                .init(color: Color.black.opacity(0.32), location: 0.44),
                .init(color: .clear, location: 0.72),
            ],
            startPoint: .bottom,
            endPoint: .top
        )

        PolarTitleLogo(
            logoURL: resolvedCard.logo,
            backdropURL: resolvedCard.background,
            title: resolvedCard.name,
            spot: .landscapeCard,
            maxHeight: 54,
            alignment: .bottomLeading,
            fallbackFont: .polar(20, weight: .bold, relativeTo: .callout)
        )
        .lineLimit(2)
        .frame(maxWidth: 224, maxHeight: 54, alignment: .bottomLeading)
        .padding(.leading, 18)
        .padding(.bottom, activeProgress != nil ? 26 : 16)

        if let progress = activeProgress {
            TVProgressBar(fraction: progress, height: 4)
                .padding(.horizontal, 18)
                .padding(.bottom, 12)
        }
    }
}

// MARK: - Compatibility Wrapper (`TVExpandingRail`)

/// Thin compatibility facade delegating to `TVUniformRail` (zero card expansion).
struct TVExpandingRail: View {
    let title: String
    let items: [TVRailItem]
    var isActivePage: Bool = true
    var showRemoveContinueWatching: Bool = false
    var onFocusWithin: (() -> Void)? = nil
    var onSelect: ((TVRailItem) -> Void)? = nil
    var onPlay: ((TVRailItem) -> Void)? = nil
    var onOpenDetail: ((TVRailItem) -> Void)? = nil
    var onOpenMenu: ((TVRailItem) -> Void)? = nil
    var onFocusItem: ((TVRailItem) -> Void)? = nil

    init(
        title: String,
        items: [TVRailItem],
        isActivePage: Bool = true,
        showRemoveContinueWatching: Bool = false,
        onFocusWithin: (() -> Void)? = nil,
        onSelect: ((TVRailItem) -> Void)? = nil,
        onPlay: ((TVRailItem) -> Void)? = nil,
        onOpenDetail: ((TVRailItem) -> Void)? = nil,
        onOpenMenu: ((TVRailItem) -> Void)? = nil,
        onFocusItem: ((TVRailItem) -> Void)? = nil
    ) {
        self.title = title
        self.items = items
        self.isActivePage = isActivePage
        self.showRemoveContinueWatching = showRemoveContinueWatching
        self.onFocusWithin = onFocusWithin
        self.onSelect = onSelect
        self.onPlay = onPlay
        self.onOpenDetail = onOpenDetail
        self.onOpenMenu = onOpenMenu
        self.onFocusItem = onFocusItem
    }

    var body: some View {
        TVUniformRail(
            title: title,
            items: items,
            cardStyle: showRemoveContinueWatching ? .landscape : .poster,
            isActiveRow: isActivePage,
            dimWhenInactive: true,
            showRemoveContinueWatching: showRemoveContinueWatching,
            onFocusWithin: onFocusWithin,
            onSelect: onSelect,
            onPlay: onPlay,
            onOpenDetail: onOpenDetail,
            onOpenMenu: onOpenMenu.map { openMenu in
                { item, _ in openMenu(item) }
            },
            onFocusItem: onFocusItem
        )
    }

    @MainActor
    static func menuActions(
        for item: TVRailItem,
        library: Library,
        showRemoveContinueWatching: Bool = false,
        onPlay: @escaping () -> Void,
        onOpenDetail: @escaping () -> Void
    ) -> [TVMenuAction] {
        TVUniformRail.menuActions(
            for: item,
            library: library,
            showRemoveContinueWatching: showRemoveContinueWatching,
            onPlay: onPlay,
            onOpenDetail: onOpenDetail
        )
    }
}

// MARK: - Non-Expanding Poster Tile, Rail & Grid (Search, Detail Panels & Playlists)

/// Borderless 2:3 poster tile for `TVPosterRail` and `TVPosterGrid`:
/// - Unfocused: pure artwork (or `fillRest` title tile when artwork is missing)
/// - Focused: `1.06` lift + 3pt white outside ring + specular sheen + shadow via `TVArtworkButtonStyle`,
///   and a 1-line `captionFont` title fading in 10pt below the poster edge.
private struct TVPosterTile: View {
    let card: Card
    let size: CGSize
    let isFocused: Bool
    let onSelect: () -> Void
    var onPlay: (() -> Void)? = nil
    var onOpenMenu: (() -> Void)? = nil

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var suppressSelectUntil: Date = .distantPast

    private var hasArtwork: Bool {
        (card.poster?.isEmpty == false) || (card.background?.isEmpty == false)
    }

    /// Positions the caption 10pt below the artwork edge (accounting for the 1.06 focus lift).
    private var captionTopOffset: CGFloat {
        let liftOverhang = (isFocused && !reduceMotion) ? (size.height * 0.03) : 0
        let settleShift: CGFloat = isFocused ? 0 : 4
        return size.height + liftOverhang + 10 + settleShift
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: TVTheme.cardRadius, style: .continuous)

        Button {
            guard Date() >= suppressSelectUntil else { return }
            onSelect()
        } label: {
            ZStack {
                if hasArtwork {
                    TVArtworkImage(
                        url: card.poster ?? card.background,
                        fallbackURL: card.background,
                        label: card.name,
                        maxPixelSize: 480,
                        contentMode: .fill
                    )
                } else {
                    ZStack {
                        TVTheme.fillRest
                        Text(card.name)
                            .font(.polar(22, weight: .semibold, relativeTo: .callout))
                            .foregroundStyle(TVTheme.ink3)
                            .multilineTextAlignment(.center)
                            .lineLimit(3)
                            .padding(18)
                    }
                }

                LinearGradient(
                    stops: [
                        .init(color: Color.white.opacity(0.15), location: 0.0),
                        .init(color: Color.white.opacity(0.04), location: 0.32),
                        .init(color: .clear, location: 0.56),
                    ],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
                .opacity(isFocused ? 1 : 0)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .allowsHitTesting(false)
            }
            .frame(width: size.width, height: size.height)
            .clipShape(shape)
        }
        .buttonStyle(TVArtworkButtonStyle(cornerRadius: TVTheme.cardRadius, lift: TVTheme.cardLift))
        .onPlayPauseCommand(perform: onPlay)
        .simultaneousGesture(
            LongPressGesture(minimumDuration: 0.5)
                .onEnded { _ in
                    guard let onOpenMenu else { return }
                    suppressSelectUntil = Date().addingTimeInterval(0.35)
                    onOpenMenu()
                }
        )
        .overlay(alignment: .top) {
            Text(card.name)
                .font(TVTheme.captionFont)
                .foregroundStyle(TVTheme.ink)
                .multilineTextAlignment(.center)
                .lineLimit(1)
                .shadow(color: Color.black.opacity(0.75), radius: 6, y: 1)
                .frame(width: size.width + 16)
                .offset(y: captionTopOffset)
                .opacity(isFocused ? 1 : 0)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        .zIndex(isFocused ? 5 : 0)
        .accessibilityLabel(card.name)
    }
}

/// Non-expanding horizontal 2:3 poster rail for panels such as More Like This (`214×321`, gap `22`).
struct TVPosterRail: View {
    let title: String?
    let cards: [Card]
    var posterSize: CGSize = TVTheme.posterSize
    var spacing: CGFloat = TVTheme.cardGap
    var horizontalInset: CGFloat = TVTheme.inset
    let onSelect: (Card) -> Void
    var onPlay: ((Card) -> Void)? = nil
    var onOpenMenu: ((Card) -> Void)? = nil
    var onFocusCard: ((Card) -> Void)? = nil

    @FocusState private var focusedID: String?
    @State private var rememberedID: String?
    @Namespace private var railScope

    init(
        title: String? = nil,
        cards: [Card],
        posterSize: CGSize = TVTheme.posterSize,
        spacing: CGFloat = TVTheme.cardGap,
        horizontalInset: CGFloat = TVTheme.inset,
        onSelect: @escaping (Card) -> Void,
        onPlay: ((Card) -> Void)? = nil,
        onOpenMenu: ((Card) -> Void)? = nil,
        onFocusCard: ((Card) -> Void)? = nil
    ) {
        self.title = title
        self.cards = cards
        self.posterSize = posterSize
        self.spacing = spacing
        self.horizontalInset = horizontalInset
        self.onSelect = onSelect
        self.onPlay = onPlay
        self.onOpenMenu = onOpenMenu
        self.onFocusCard = onFocusCard
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let title, !title.isEmpty {
                TVSectionHeader(title: title, isActive: focusedID != nil)
                    .padding(.horizontal, horizontalInset)
            }

            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: spacing) {
                    ForEach(cards, id: \.id) { card in
                        let isPreferred = (rememberedID ?? cards.first?.id) == card.id
                        TVPosterTile(
                            card: card,
                            size: posterSize,
                            isFocused: focusedID == card.id,
                            onSelect: { onSelect(card) },
                            onPlay: onPlay.map { play in { play(card) } },
                            onOpenMenu: onOpenMenu.map { openMenu in { openMenu(card) } }
                        )
                        .focused($focusedID, equals: card.id)
                        .prefersDefaultFocus(isPreferred, in: railScope)
                    }
                }
                .padding(.horizontal, horizontalInset)
                .padding(.top, 18)
                .padding(.bottom, 54)
            }
            .scrollClipDisabled()
            .focusSection()
            .focusScope(railScope)
        }
        .onChange(of: focusedID) { _, new in
            guard let new, let card = cards.first(where: { $0.id == new }) else { return }
            rememberedID = new
            onFocusCard?(card)
        }
    }
}

/// Non-expanding multi-column 2:3 poster grid for Search (`208×312`, 5 columns, gap `22` × `52`)
/// and full-width playlist/panel grids (`214×321`, 7 columns).
struct TVPosterGrid: View {
    static let searchPosterSize = CGSize(width: 208, height: 312)
    static let fullWidthPosterSize = TVTheme.posterSize

    let cards: [Card]
    var columns: Int = 5
    var posterSize: CGSize = TVPosterGrid.searchPosterSize
    var columnSpacing: CGFloat = 22
    var rowSpacing: CGFloat = 52
    let onSelect: (Card) -> Void
    var onPlay: ((Card) -> Void)? = nil
    var onOpenMenu: ((Card) -> Void)? = nil
    var onFocusCard: ((Card) -> Void)? = nil

    @FocusState private var focusedID: String?

    init(
        cards: [Card],
        columns: Int = 5,
        posterSize: CGSize = TVPosterGrid.searchPosterSize,
        columnSpacing: CGFloat = 22,
        rowSpacing: CGFloat = 52,
        onSelect: @escaping (Card) -> Void,
        onPlay: ((Card) -> Void)? = nil,
        onOpenMenu: ((Card) -> Void)? = nil,
        onFocusCard: ((Card) -> Void)? = nil
    ) {
        self.cards = cards
        self.columns = columns
        self.posterSize = posterSize
        self.columnSpacing = columnSpacing
        self.rowSpacing = rowSpacing
        self.onSelect = onSelect
        self.onPlay = onPlay
        self.onOpenMenu = onOpenMenu
        self.onFocusCard = onFocusCard
    }

    private var gridColumns: [GridItem] {
        Array(
            repeating: GridItem(.fixed(posterSize.width), spacing: columnSpacing, alignment: .top),
            count: max(1, columns)
        )
    }

    var body: some View {
        LazyVGrid(columns: gridColumns, alignment: .leading, spacing: rowSpacing) {
            ForEach(cards, id: \.id) { card in
                TVPosterTile(
                    card: card,
                    size: posterSize,
                    isFocused: focusedID == card.id,
                    onSelect: { onSelect(card) },
                    onPlay: onPlay.map { play in { play(card) } },
                    onOpenMenu: onOpenMenu.map { openMenu in { openMenu(card) } }
                )
                .focused($focusedID, equals: card.id)
            }
        }
        .padding(.top, 14)
        .padding(.bottom, 52)
        .focusSection()
        .onChange(of: focusedID) { _, new in
            guard let new, let card = cards.first(where: { $0.id == new }) else { return }
            onFocusCard?(card)
        }
    }
}
