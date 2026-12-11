import Foundation
import PolarKit
import SwiftUI
import UIKit

// MARK: - Navigation Tabs, Routes & Router

/// Top-level sections in Polarity's floating Apple TV navigation bar.
enum TVTab: String, CaseIterable, Identifiable, Hashable, Sendable {
    case search
    case home
    case shows
    case movies
    case anime
    case myPolarity

    var id: String { rawValue }

    var title: String {
        switch self {
        case .search: return L10n.Nav.search
        case .home: return L10n.Nav.home
        case .shows: return L10n.Nav.shows
        case .movies: return L10n.Nav.movies
        case .anime: return L10n.Nav.anime
        case .myPolarity: return L10n.Nav.library
        }
    }

    var isBrowseFeed: Bool {
        switch self {
        case .home, .shows, .movies, .anime: return true
        case .search, .myPolarity: return false
        }
    }

    static func visibleTabs(animeEnabled: Bool) -> [TVTab] {
        if animeEnabled {
            return [.search, .home, .shows, .movies, .anime, .myPolarity]
        }
        return [.search, .home, .shows, .movies, .myPolarity]
    }
}

/// Focus target inside `TVTopNavBar` so Menu from scrolled feeds returns focus cleanly to the active tab.
enum TVTopNavFocus: Hashable, Sendable {
    case profile
    case tab(TVTab)
}

/// Route for pushing the Profile Switcher onto `NavigationStack`.
struct ProfilesPage: Hashable, Sendable {}

/// Route for pushing a single Playlist detail screen from `Library`.
struct PlaylistDetailPage: Hashable, Sendable {
    let playlistId: String
    let title: String
}

/// Unified typed route convenience for screens that prefer an enum over direct path values.
enum TVRoute: Hashable, Sendable {
    case detail(Card)
    case play(Playing)
    case account
    case profiles
    case search
    case licences
    case playlist(PlaylistDetailPage)
}

/// Shared navigation router injected via `@EnvironmentObject` across the tvOS app shell.
///
/// Title pages are presented as a full-screen overlay stack (`titleStack`) above the preserved
/// browse feed so opening and closing keep art continuity and exact card focus memory.
@MainActor
final class TVRouter: ObservableObject {
    @Published var path = NavigationPath()
    @Published var selectedTab: TVTab = .home
    /// Stacked title detail overlays (topmost entry is active; More Like This pushes onto this stack).
    @Published var titleStack: [Card] = []
    /// Originating focus identifier on the underlying feed so closing the title overlay restores focus.
    @Published var returnFocusID: String?
    /// Whether the active vertical page in the current browse feed is the hero banner.
    @Published var activeFeedPageIsHero: Bool = true
    /// Whether focus is currently inside `TVTopNavBar`.
    @Published var isTopNavFocused: Bool = false
    /// Incremented whenever Menu in a scrolled feed requests snapping back to the top page.
    @Published var scrollToTopToken: Int = 0
    /// Incremented whenever a child screen requests focus back on `TVTopNavBar`.
    @Published var focusTopNavToken: Int = 0
    /// Whether initial cold-launch focus has been placed on the Home hero Play button.
    var hasClaimedInitialHeroFocus: Bool = false
    /// Optional standalone playback target presented as a full-screen cover when invoked outside `path`.
    @Published var activePlayer: Playing?

    /// Topmost open title page card, if any.
    var activeTitleCard: Card? {
        titleStack.last
    }

    func push(_ route: TVRoute) {
        switch route {
        case let .detail(card):
            openDetail(card)
        case let .play(playing):
            openPlaying(playing)
        case .account:
            openAccount()
        case .profiles:
            openProfiles()
        case .search:
            openSearch()
        case .licences:
            openLicences()
        case let .playlist(page):
            path.append(page)
        }
    }

    func openDetail(_ card: Card, returnFocusID: String? = nil) {
        if titleStack.isEmpty {
            self.returnFocusID = returnFocusID
        }
        withAnimation(TVTheme.pageIn) {
            titleStack.append(card)
        }
    }

    func closeDetail() {
        guard !titleStack.isEmpty else { return }
        withAnimation(TVTheme.panelOut) {
            _ = titleStack.popLast()
        }
    }

    func closeAllDetails() {
        guard !titleStack.isEmpty else { return }
        withAnimation(TVTheme.panelOut) {
            titleStack.removeAll()
        }
    }

    func openPlaying(_ playing: Playing) {
        path.append(playing)
    }

    func openAccount() {
        closeAllDetails()
        path.append(AccountPage())
    }

    func openProfiles() {
        closeAllDetails()
        path.append(ProfilesPage())
    }

    func openLicences() {
        path.append(LicencesPage())
    }

    func openPlaylist(_ playlist: PlaylistRecord) {
        path.append(PlaylistDetailPage(playlistId: playlist.id, title: playlist.name))
    }

    func openSearch() {
        closeAllDetails()
        path = NavigationPath()
        selectedTab = .search
        activeFeedPageIsHero = false
    }

    func popToRoot() {
        closeAllDetails()
        activePlayer = nil
        hasClaimedInitialHeroFocus = false
        path = NavigationPath()
    }

    func returnToTopNav() {
        scrollToTopToken &+= 1
        focusTopNavToken &+= 1
    }

    /// Resolves the best Play/Resume target (movie or up-next episode) and opens Sources / playback.
    func playCard(_ card: Card, resume: Resume? = nil, library: Library) {
        Task {
            let playing = await library.resolvePlaying(for: card, resumeOverride: resume)
            openPlaying(playing)
        }
    }
}

private struct TVReturnToTopNavKey: EnvironmentKey {
    static let defaultValue: @MainActor @Sendable () -> Void = {}
}

private struct TVSelectTabKey: EnvironmentKey {
    static let defaultValue: @MainActor @Sendable (TVTab) -> Void = { _ in }
}

private struct TVFocusLayerDisabledKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Action called on Menu (`onExitCommand`) inside a root feed to scroll to top and focus `TVTopNavBar`.
    var tvReturnToTopNav: @MainActor @Sendable () -> Void {
        get { self[TVReturnToTopNavKey.self] }
        set { self[TVReturnToTopNavKey.self] = newValue }
    }

    /// Action called by child screens (e.g. Library empty state) to switch tabs with directional spring motion.
    var tvSelectTab: @MainActor @Sendable (TVTab) -> Void {
        get { self[TVSelectTabKey.self] }
        set { self[TVSelectTabKey.self] = newValue }
    }

    /// True when an enclosing layer is hidden behind an overlay (title page or modal panel)
    /// so custom button styles avoid visually dimming disabled focus layers.
    var tvIsFocusLayerDisabled: Bool {
        get { self[TVFocusLayerDisabledKey.self] }
        set { self[TVFocusLayerDisabledKey.self] = newValue }
    }
}

extension View {
    /// Isolates focus and hit-testing away from an obscured layer (underlying feed or inactive panel)
    /// without destroying view state or dimming its appearance.
    func focusDisabled(_ disabled: Bool = true) -> some View {
        self
            .disabled(disabled)
            .environment(\.tvIsFocusLayerDisabled, disabled)
            .allowsHitTesting(!disabled)
            .accessibilityHidden(disabled)
    }
}

extension String {
    /// Decodes common HTML entities returned by upstream catalog metadata (e.g. `O&apos;Connell`).
    var tvDecodingHTMLEntities: String {
        guard contains("&") else { return self }
        return self
            .replacingOccurrences(of: "&apos;", with: "'")
            .replacingOccurrences(of: "&#39;", with: "'")
            .replacingOccurrences(of: "&#x27;", with: "'")
            .replacingOccurrences(of: "&quot;", with: "\"")
            .replacingOccurrences(of: "&lt;", with: "<")
            .replacingOccurrences(of: "&gt;", with: ">")
            .replacingOccurrences(of: "&nbsp;", with: " ")
            .replacingOccurrences(of: "&amp;", with: "&")
    }
}

// MARK: - Design Tokens (1920×1080 Cinema Grammar — Zero Chrome)

enum TVTheme {
    // MARK: Canvas & Surfaces (Fills Only)
    static let canvas = Color.black                                               // #000000
    static let cinema = Color(red: 10.0 / 255.0, green: 10.0 / 255.0, blue: 10.0 / 255.0) // #0A0A0A
    static let panelBase = Color(red: 11.0 / 255.0, green: 11.0 / 255.0, blue: 14.0 / 255.0).opacity(0.92)
    static let menuBase = Color(red: 28.0 / 255.0, green: 28.0 / 255.0, blue: 31.0 / 255.0).opacity(0.97)
    static let fillRest = Color.white.opacity(0.06)
    static let fillQuiet = Color.white.opacity(0.10)
    static let fillSelected = Color.white.opacity(0.16)
    static let fillHeroSecondary = Color.white.opacity(0.22)
    static let focusFill = Color(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0) // #F5F5F7
    static let focusInk = Color(red: 11.0 / 255.0, green: 11.0 / 255.0, blue: 11.0 / 255.0)    // #0B0B0B

    // MARK: Ink
    static let ink = Color(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0)      // #F5F5F7
    static let ink2 = Color.white.opacity(0.72)
    static let ink3 = Color.white.opacity(0.50)
    static let ink4 = Color.white.opacity(0.40)

    // MARK: Focus Ring (Artwork Only), Badges, Progress & Rating
    static let ringColor = Color.white
    static let ringWidth: CGFloat = 3
    static let progressTrack = Color.white.opacity(0.28)
    static let progressFill = Color.white
    static let ratingStar = ink

    /// Dark frosted surface for contextual badges (`#0E0E12@0.84`).
    static let badgeSurface = Color(red: 14.0 / 255.0, green: 14.0 / 255.0, blue: 18.0 / 255.0).opacity(0.84)
    /// Polarity core accent (`#5E5CE6`).
    static let polarityAccent = Color(red: 94.0 / 255.0, green: 92.0 / 255.0, blue: 230.0 / 255.0)
    /// Polarity indigo-violet-blue accent spectrum (`#4F7BFF → #5E5CE6 → #A47BFF`) for contextual badge glyphs.
    static let polarityBadgeGradient = LinearGradient(
        colors: [
            Color(red: 79.0 / 255.0, green: 123.0 / 255.0, blue: 255.0 / 255.0),
            Color(red: 94.0 / 255.0, green: 92.0 / 255.0, blue: 230.0 / 255.0),
            Color(red: 164.0 / 255.0, green: 123.0 / 255.0, blue: 255.0 / 255.0),
        ],
        startPoint: .topLeading,
        endPoint: .bottomTrailing
    )

    // MARK: Geometry (1920×1080 Cinema Scale)
    static let inset: CGFloat = 68
    static let navHeight: CGFloat = 108
    static let navCenterY: CGFloat = 54
    static let pageTop: CGFloat = 118
    static let heroSize = CGSize(width: 1784, height: 708)
    static let heroRadius: CGFloat = 20
    static let heroBorderWidth: CGFloat = 1.5
    static let stageHeight: CGFloat = 536
    static let railsTop: CGFloat = 532
    static let posterWidth: CGFloat = 214
    static let posterHeight: CGFloat = 321
    static let posterSize = CGSize(width: posterWidth, height: posterHeight)
    static let landscapeCardSize = CGSize(width: 360, height: 202)
    static let cardHeight: CGFloat = posterHeight
    static let wideWidth: CGFloat = landscapeCardSize.width
    static let cardGap: CGFloat = 22
    static let cardRadius: CGFloat = 12
    static let cardLift: CGFloat = 1.06
    static let posterRailPitch: CGFloat = 392
    static let landscapeRailPitch: CGFloat = 274
    static let railPitch: CGFloat = posterRailPitch
    static let heroPitch: CGFloat = 736
    static let metaBlockHeight: CGFloat = 110

    // MARK: Motion (Deterministic Ease-Out + iOS-Parity Tab Spring)
    static let glide = Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.34)
    static let expand = Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.30)
    static let focus = Animation.easeOut(duration: 0.16)
    static let reveal = Animation.timingCurve(0.33, 1, 0.68, 1, duration: 0.24)
    static let held = Animation.linear(duration: 0.10)
    static let heldThreshold: TimeInterval = 0.18
    static let dwell: UInt64 = 110_000_000
    static let stageDwell: UInt64 = 140_000_000
    static let stageHeldDwell: UInt64 = 240_000_000
    static let panelIn = Animation.easeOut(duration: 0.28)
    static let panelOut = Animation.easeOut(duration: 0.16)
    static let pageIn = Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.45)
    static let ambientAnimation = Animation.easeInOut(duration: 0.65)
    /// Critically-damped directional page-switch spring matching Polarity iOS (`PolarMotion.tabs`).
    static let tabSwap = PolarMotion.tabs
    /// Horizontal slide travel (`56pt` on 1920pt canvas) for directional tab transitions.
    static let tabSwapTravel: CGFloat = 56

    // MARK: Type Scale (Polarity Sans)
    static var navTabFont: Font { .polar(22, weight: .semibold, relativeTo: .headline) }
    static var railTitleFont: Font { .polar(24, weight: .bold, relativeTo: .title3) }
    static var heroKickerFont: Font { .polar(17, weight: .bold, relativeTo: .caption) }
    static var heroLogoFallbackFont: Font { .polar(54, weight: .bold, relativeTo: .largeTitle) }
    static var stageLogoFallbackFont: Font { .polar(44, weight: .bold, relativeTo: .largeTitle) }
    static var heroFactsFont: Font { .polar(22, weight: .semibold, relativeTo: .callout) }
    static var heroSynopsisFont: Font { .polar(23, weight: .regular, relativeTo: .body) }
    static var stageFactsFont: Font { .polar(20, weight: .semibold, relativeTo: .callout) }
    static var stageSynopsisFont: Font { .polar(21, weight: .regular, relativeTo: .body) }
    static var buttonFont: Font { .polar(24, weight: .semibold, relativeTo: .headline) }
    static var badgeFont: Font { .polar(19, weight: .semibold, relativeTo: .callout) }
    static var inlineFactsFont: Font { .polar(20, weight: .semibold, relativeTo: .callout) }
    static var inlineSynopsisFont: Font { .polar(21, weight: .regular, relativeTo: .callout) }
    static var cardFallbackTitleFont: Font { .polar(24, weight: .bold, relativeTo: .title3) }
    static var detailFactsFont: Font { .polar(22, weight: .medium, relativeTo: .callout) }
    static var detailSynopsisFont: Font { .polar(22, weight: .regular, relativeTo: .body) }
    static var detailCreditsFont: Font { .polar(19, weight: .regular, relativeTo: .callout) }
    static var actionFont: Font { .polar(22, weight: .semibold, relativeTo: .headline) }
    static var panelHeadingFont: Font { .polar(38, weight: .bold, relativeTo: .largeTitle) }
    static var panelSubFont: Font { .polar(20, weight: .regular, relativeTo: .callout) }
    static var eyebrowFont: Font { .polar(17, weight: .bold, relativeTo: .caption) }
    static var rowFont: Font { .polar(23, weight: .medium, relativeTo: .headline) }
    static var rowSubFont: Font { .polar(19, weight: .regular, relativeTo: .callout) }
    static var keyFont: Font { .polar(23, weight: .semibold, relativeTo: .headline) }
    static var captionFont: Font { .polar(19, weight: .semibold, relativeTo: .caption) }

    /// Localized uppercase media kicker (`SERIES`, `MOVIE`, `ANIME`).
    static func mediaEyebrowText(for kind: String, isAnime: Bool = false) -> String {
        if isAnime {
            return L10n.Anime.title.uppercased()
        }
        return (kind == "series" ? L10n.Media.series : L10n.Media.movie).uppercased()
    }

    static func mediaEyebrowText(for card: Card, isAnime: Bool = false) -> String {
        mediaEyebrowText(for: card.kind, isAnime: isAnime)
    }
}

// MARK: - Directional Tab Swap Transition (iOS PolarMotion.tabs Parity)

extension AnyTransition {
    /// Directional horizontal slide (`±56pt`, RTL-aware) paired with simultaneous dual-alpha
    /// crossfade driven by `PolarMotion.tabs` (`mass: 1, stiffness: 411, damping: 40.55`).
    /// Collapses to `0.14s` opacity-only crossfade (`PolarMotion.reduced`) when Reduce Motion is active.
    static func tvTabSwap(
        insertionFrom edge: Edge,
        layoutDirection: LayoutDirection,
        reduceMotion: Bool
    ) -> AnyTransition {
        guard !reduceMotion else {
            return .opacity.animation(PolarMotion.reduced)
        }
        let rtlSign: CGFloat = layoutDirection == .rightToLeft ? -1 : 1
        let dir: CGFloat = (edge == .trailing ? 1 : -1) * rtlSign
        let travel = TVTheme.tabSwapTravel
        return .asymmetric(
            insertion: .opacity
                .combined(with: .offset(x: dir * travel))
                .animation(TVTheme.tabSwap),
            removal: .opacity
                .combined(with: .offset(x: -dir * travel))
                .animation(TVTheme.tabSwap)
        )
    }
}

// MARK: - Artwork Focus Ring (Sole Stroke Primitive in tvOS App)

/// 3pt solid white focus ring drawn **outside** artwork with 0pt gap plus focused elevation shadow.
/// Per the border law, this modifier is the sole stroke ring used across `apple-tv/Sources`.
struct TVFocusRing: ViewModifier {
    let isFocused: Bool
    let cornerRadius: CGFloat
    let lineWidth: CGFloat
    let shadow: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        content
            .overlay {
                if isFocused {
                    RoundedRectangle(cornerRadius: cornerRadius + lineWidth, style: .continuous)
                        .strokeBorder(TVTheme.ringColor, lineWidth: lineWidth)
                        .padding(-lineWidth)
                        .allowsHitTesting(false)
                }
            }
            .shadow(
                color: (isFocused && shadow) ? Color.black.opacity(0.60) : .clear,
                radius: 24,
                y: 14
            )
            .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
    }
}

extension View {
    /// Applies the 3pt solid white focus ring drawn outside artwork with optional focused elevation shadow.
    func tvFocusRing(
        _ isFocused: Bool,
        cornerRadius: CGFloat,
        lineWidth: CGFloat = TVTheme.ringWidth,
        shadow: Bool = true
    ) -> some View {
        modifier(
            TVFocusRing(
                isFocused: isFocused,
                cornerRadius: cornerRadius,
                lineWidth: lineWidth,
                shadow: shadow
            )
        )
    }
}

// MARK: - Custom Focus Button Styles (Zero System Focus Plate)

/// Artwork button style for cards, posters, avatars, and stills:
/// disables tvOS's system focus plate, draws `TVFocusRing` when focused, and applies optional lift.
struct TVArtworkButtonStyle: ButtonStyle {
    var cornerRadius: CGFloat = TVTheme.cardRadius
    var lift: CGFloat = 1.0
    var showRing: Bool = true

    func makeBody(configuration: Configuration) -> some View {
        ArtworkButtonBody(
            configuration: configuration,
            cornerRadius: cornerRadius,
            lift: lift,
            showRing: showRing
        )
    }

    private struct ArtworkButtonBody: View {
        let configuration: Configuration
        let cornerRadius: CGFloat
        let lift: CGFloat
        let showRing: Bool

        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .tvFocusRing(showRing && isFocused, cornerRadius: cornerRadius, shadow: showRing)
                .scaleEffect(
                    configuration.isPressed
                        ? 0.98
                        : (isFocused && !reduceMotion ? lift : 1.0)
                )
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.09), value: configuration.isPressed)
                .focusEffectDisabled()
        }
    }
}

// MARK: - Liquid Glass Hero Button Group & Style (tvOS 26+ with tvOS 17–25 Fallback)

/// Groups Hero Liquid Glass capsules in a `GlassEffectContainer` on tvOS 26+ so adjacent glass
/// buttons blend and respond cleanly as focus moves between them.
struct TVGlassButtonGroup<Content: View>: View {
    let spacing: CGFloat
    @ViewBuilder let content: () -> Content

    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    init(spacing: CGFloat = 16, @ViewBuilder content: @escaping () -> Content) {
        self.spacing = spacing
        self.content = content
    }

    var body: some View {
        if #available(tvOS 26.0, *), !reduceTransparency {
            GlassEffectContainer(spacing: spacing) {
                HStack(spacing: spacing) {
                    content()
                }
            }
        } else {
            HStack(spacing: spacing) {
                content()
            }
        }
    }
}

/// Real tvOS Liquid Glass capsule button style for Hero primary/secondary CTAs (`Play` & `More Info`):
/// - tvOS 26+: interactive `.glassEffect(.regular.interactive(), in: Capsule())` with luminous frosted-white
///   focused contrast (`#0B0B0B` ink) and translucent refractive resting glass (`#F5F5F7` ink).
/// - tvOS 17–25 & Reduce Transparency: crisp `.ultraThinMaterial` glass pill or solid high-contrast fallback.
struct TVLiquidGlassHeroButtonStyle: ButtonStyle {
    var height: CGFloat = 60
    var horizontalPadding: CGFloat = 30
    var anchor: UnitPoint = .center

    func makeBody(configuration: Configuration) -> some View {
        LiquidGlassHeroButtonBody(
            configuration: configuration,
            height: height,
            horizontalPadding: horizontalPadding,
            anchor: anchor
        )
    }

    private struct LiquidGlassHeroButtonBody: View {
        let configuration: Configuration
        let height: CGFloat
        let horizontalPadding: CGFloat
        let anchor: UnitPoint

        @Environment(\.isFocused) private var isFocused
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.tvIsFocusLayerDisabled) private var isFocusLayerDisabled
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

        var body: some View {
            let showDisabled = !isEnabled && !isFocusLayerDisabled

            let base = configuration.label
                .font(TVTheme.buttonFont)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
                .shadow(color: .clear, radius: 0)
                .padding(.horizontal, horizontalPadding)
                .frame(minHeight: height, maxHeight: height, alignment: .center)

            applyGlassSurface(base)
                .opacity(showDisabled ? 0.40 : 1.0)
                .scaleEffect(
                    configuration.isPressed
                        ? 0.97
                        : (isFocused && !reduceMotion ? 1.04 : 1.0),
                    anchor: anchor
                )
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .animation(reduceMotion ? nil : .easeOut(duration: 0.09), value: configuration.isPressed)
                .focusEffectDisabled()
        }

        @ViewBuilder
        private func applyGlassSurface<V: View>(_ content: V) -> some View {
            if #available(tvOS 26.0, *), !reduceTransparency {
                if isFocused {
                    content
                        .foregroundStyle(TVTheme.focusInk)
                        .glassEffect(
                            .regular.tint(Color.white.opacity(0.86)).interactive(),
                            in: Capsule()
                        )
                } else {
                    content
                        .foregroundStyle(TVTheme.ink)
                        .glassEffect(
                            .regular.tint(Color.white.opacity(0.10)).interactive(),
                            in: Capsule()
                        )
                }
            } else {
                content
                    .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                    .background {
                        if isFocused {
                            Capsule().fill(TVTheme.focusFill)
                        } else if reduceTransparency {
                            Capsule()
                                .fill(Color(white: 0.16).opacity(0.94))
                                .overlay(Capsule().strokeBorder(Color.white.opacity(0.24), lineWidth: 1))
                        } else {
                            Capsule()
                                .fill(.ultraThinMaterial)
                                .overlay(Capsule().fill(Color.white.opacity(0.12)))
                                .overlay(Capsule().strokeBorder(Color.white.opacity(0.24), lineWidth: 0.75))
                        }
                    }
            }
        }
    }
}

/// Visual role for fill-swap capsule pills (`TVTopNavBar`, `TitleView` action stack, dialogs).
enum TVPillButtonKind: Equatable, Sendable {
    case heroPrimary
    case heroSecondary
    case action
    case tab(selected: Bool)
}

/// Fill-swap borderless capsule button style for hero CTAs, detail actions, and floating nav tabs.
struct TVPillButtonStyle: ButtonStyle {
    var kind: TVPillButtonKind
    var minWidth: CGFloat? = nil
    var height: CGFloat? = nil
    var anchor: UnitPoint = .center

    func makeBody(configuration: Configuration) -> some View {
        PillButtonBody(
            configuration: configuration,
            kind: kind,
            minWidth: minWidth,
            height: height,
            anchor: anchor
        )
    }

    private struct PillButtonBody: View {
        let configuration: Configuration
        let kind: TVPillButtonKind
        let minWidth: CGFloat?
        let height: CGFloat?
        let anchor: UnitPoint

        @Environment(\.isFocused) private var isFocused
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.tvIsFocusLayerDisabled) private var isFocusLayerDisabled
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        private var resolvedHeight: CGFloat {
            if let height { return height }
            switch kind {
            case .heroPrimary, .heroSecondary: return 60
            case .action: return 54
            case .tab: return 48
            }
        }

        private var isSquareIconTab: Bool {
            if case .tab = kind, let minWidth, minWidth == resolvedHeight {
                return true
            }
            return false
        }

        private var resolvedMinWidth: CGFloat? {
            if let minWidth { return minWidth }
            if case .action = kind { return 360 }
            return nil
        }

        private var resolvedFont: Font {
            switch kind {
            case .heroPrimary, .heroSecondary: return TVTheme.buttonFont
            case .action: return TVTheme.actionFont
            case .tab: return TVTheme.navTabFont
            }
        }

        private var fill: Color {
            if isFocused {
                return TVTheme.focusFill
            }
            switch kind {
            case .heroPrimary, .heroSecondary:
                return TVTheme.fillHeroSecondary
            case .action:
                return .clear
            case let .tab(selected):
                return selected ? TVTheme.fillSelected : .clear
            }
        }

        private var foreground: Color {
            if isFocused {
                return TVTheme.focusInk
            }
            switch kind {
            case .heroPrimary, .heroSecondary:
                return TVTheme.ink
            case .action:
                return TVTheme.ink2
            case let .tab(selected):
                return selected ? TVTheme.ink : TVTheme.ink2
            }
        }

        private var focusScale: CGFloat {
            switch kind {
            case .heroPrimary, .heroSecondary: return 1.04
            case .action: return 1.03
            case .tab: return 1.05
            }
        }

        private var leadingPadding: CGFloat {
            if isSquareIconTab { return 0 }
            switch kind {
            case .heroPrimary, .heroSecondary: return 30
            case .action: return anchor == .leading ? 16 : 24
            case .tab: return 22
            }
        }

        private var trailingPadding: CGFloat {
            if isSquareIconTab { return 0 }
            switch kind {
            case .heroPrimary, .heroSecondary: return 30
            case .action: return 24
            case .tab: return 22
            }
        }

        private var contentAlignment: Alignment {
            if case .action = kind, anchor == .leading {
                return .leading
            }
            return .center
        }

        var body: some View {
            let showDisabled = !isEnabled && !isFocusLayerDisabled

            configuration.label
                .font(resolvedFont)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
                .foregroundStyle(foreground)
                .shadow(color: .clear, radius: 0)
                .padding(.leading, leadingPadding)
                .padding(.trailing, trailingPadding)
                .frame(
                    minWidth: isSquareIconTab ? resolvedHeight : resolvedMinWidth,
                    minHeight: resolvedHeight,
                    maxHeight: resolvedHeight,
                    alignment: contentAlignment
                )
                .background(Capsule().fill(fill))
                .opacity(showDisabled ? 0.40 : 1.0)
                .scaleEffect(
                    configuration.isPressed
                        ? 0.97
                        : (isFocused && !reduceMotion ? focusScale : 1.0),
                    anchor: anchor
                )
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .animation(reduceMotion ? nil : TVTheme.focus, value: kind)
                .focusEffectDisabled()
        }
    }
}

/// Borderless fill-swap row style for Settings, Sources, Seasons, Options menus, and text lists.
struct TVRowButtonStyle: ButtonStyle {
    var cornerRadius: CGFloat = 16
    var horizontalPadding: CGFloat = 24
    var verticalPadding: CGFloat = 14
    var minHeight: CGFloat? = 64
    var unfocusedFill: Color = .clear
    var focusedFill: Color = TVTheme.focusFill
    var focusedInk: Color = TVTheme.focusInk
    var scaleOnFocus: CGFloat = 1.0

    func makeBody(configuration: Configuration) -> some View {
        RowButtonBody(
            configuration: configuration,
            cornerRadius: cornerRadius,
            horizontalPadding: horizontalPadding,
            verticalPadding: verticalPadding,
            minHeight: minHeight,
            unfocusedFill: unfocusedFill,
            focusedFill: focusedFill,
            focusedInk: focusedInk,
            scaleOnFocus: scaleOnFocus
        )
    }

    private struct RowButtonBody: View {
        let configuration: Configuration
        let cornerRadius: CGFloat
        let horizontalPadding: CGFloat
        let verticalPadding: CGFloat
        let minHeight: CGFloat?
        let unfocusedFill: Color
        let focusedFill: Color
        let focusedInk: Color
        let scaleOnFocus: CGFloat

        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .foregroundStyle(isFocused ? focusedInk : TVTheme.ink)
                .padding(.horizontal, horizontalPadding)
                .padding(.vertical, verticalPadding)
                .frame(maxWidth: .infinity, minHeight: minHeight, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .fill(isFocused ? focusedFill : unfocusedFill)
                )
                .scaleEffect(
                    configuration.isPressed
                        ? 0.99
                        : (isFocused && !reduceMotion ? scaleOnFocus : 1.0)
                )
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .focusEffectDisabled()
        }
    }
}

/// Borderless fill-swap key button style for `TVKeyboard`.
struct TVKeyButtonStyle: ButtonStyle {
    var cornerRadius: CGFloat = 12

    func makeBody(configuration: Configuration) -> some View {
        KeyButtonBody(configuration: configuration, cornerRadius: cornerRadius)
    }

    private struct KeyButtonBody: View {
        let configuration: Configuration
        let cornerRadius: CGFloat

        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .font(TVTheme.keyFont)
                .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink2)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .fill(isFocused ? TVTheme.focusFill : TVTheme.fillQuiet)
                )
                .scaleEffect(
                    configuration.isPressed
                        ? 0.95
                        : (isFocused && !reduceMotion ? 1.08 : 1.0)
                )
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .focusEffectDisabled()
        }
    }
}

// MARK: - Facts Line & Cinema Metadata Formatter

/// Renders deduplicated cinema metadata facts separated by ` • ` with crisp plain-text age
/// certification (`Action • 2022 • 6 Seasons • 16+ • [CC]`) and optional subtitles glyph.
struct TVFactsLine: View {
    let parts: [String]
    let certification: String?
    let font: Font
    let color: Color
    let dotColor: Color
    let showCC: Bool
    let plainCertification: Bool

    init(
        parts: [String],
        certification: String? = nil,
        font: Font = TVTheme.heroFactsFont,
        color: Color = TVTheme.ink,
        dotColor: Color = TVTheme.ink.opacity(0.48),
        showCC: Bool = false,
        plainCertification: Bool = true
    ) {
        self.parts = parts
        self.certification = certification
        self.font = font
        self.color = color
        self.dotColor = dotColor
        self.showCC = showCC
        self.plainCertification = plainCertification
    }

    private enum Token: Identifiable {
        case text(String)
        case cert(String)
        case cc

        var id: String {
            switch self {
            case let .text(value): return "t:\(value.lowercased())"
            case let .cert(value): return "c:\(value.lowercased())"
            case .cc: return "cc"
            }
        }
    }

    private var resolvedTokens: [Token] {
        let cleanCert = certification?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .nilIfEmpty

        var seen: Set<String> = []
        if let cleanCert {
            seen.insert(cleanCert.lowercased())
        }

        var cleanedParts: [String] = []
        cleanedParts.reserveCapacity(parts.count)
        for raw in parts {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { continue }
            let key = trimmed.lowercased()
            guard seen.insert(key).inserted else { continue }
            cleanedParts.append(trimmed)
        }

        var tokens = cleanedParts.map { Token.text($0) }
        if let cleanCert {
            if let ratingIndex = cleanedParts.firstIndex(where: { $0.hasPrefix("★") }) {
                tokens.insert(.cert(cleanCert), at: ratingIndex)
            } else {
                tokens.append(.cert(cleanCert))
            }
        }
        if showCC && !tokens.isEmpty {
            tokens.append(.cc)
        }
        return tokens
    }

    var body: some View {
        let tokens = resolvedTokens
        if !tokens.isEmpty {
            HStack(alignment: .center, spacing: 10) {
                ForEach(Array(tokens.enumerated()), id: \.element.id) { index, token in
                    if index > 0 {
                        Text("•")
                            .font(font)
                            .foregroundStyle(dotColor)
                            .fixedSize(horizontal: true, vertical: false)
                    }
                    switch token {
                    case let .text(value):
                        Text(value)
                            .font(font)
                            .foregroundStyle(color)
                            .lineLimit(1)
                    case let .cert(value):
                        if plainCertification {
                            Text(value)
                                .font(font)
                                .foregroundStyle(color)
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                        } else {
                            Text(value)
                                .font(.polar(18, weight: .bold, relativeTo: .caption))
                                .foregroundStyle(color)
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 2)
                                .background(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .fill(Color.white.opacity(0.18))
                                )
                        }
                    case .cc:
                        Image(systemName: "captions.bubble")
                            .font(.system(size: 19, weight: .medium))
                            .foregroundStyle(color)
                            .accessibilityLabel(L10n.Player.subtitles)
                    }
                }
            }
            .accessibilityElement(children: .combine)
        }
    }
}

/// Shared formatter for crisp `Genre • Year • Seasons/Runtime • Age • [★ Rating] • [CC]` facts lines
/// across `TVHeroBanner` and `TVBrowseStage`.
enum TVFactsFormatter {
    struct Output: Equatable, Sendable {
        let parts: [String]
        let certification: String?
        let showCC: Bool
    }

    /// Cleans dangling trailing dashes in release strings (`"2022–"` -> `"2022"`, keeping `"2017–2024"`).
    static func cleanYear(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "-–—"))
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    @MainActor
    static func format(
        card: Card,
        info: TVEnrichedCardInfo?,
        includeRating: Bool,
        includeWatched: Bool = false
    ) -> Output {
        var parts: [String] = []
        var seen: Set<String> = []
        let certification = info?.certification
        if let certification {
            seen.insert(certification.lowercased())
        }

        func appendUnique(_ raw: String?) {
            guard let raw else { return }
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return }
            let key = trimmed.lowercased()
            guard seen.insert(key).inserted else { return }
            parts.append(trimmed)
        }

        // 1. Single primary genre
        if let genre = info?.primaryGenre {
            appendUnique(genre)
        }

        // 2. Clean release year / span
        appendUnique(cleanYear(info?.card.releaseInfo ?? card.releaseInfo))

        // 3. Seasons / episodes / runtime
        if let seasonCount = info?.seasonCount, seasonCount > 0 {
            appendUnique(L10n.Media.seasons(count: seasonCount))
        } else if let episodeCount = info?.episodeCount, episodeCount > 0, card.kind == "series" {
            appendUnique(L10n.Media.episodes(count: episodeCount))
        } else {
            appendUnique(info?.runtime)
        }

        // 4. Optional plain star rating
        if includeRating {
            if let formatted = info?.formattedRating {
                appendUnique(formatted)
            } else if let rating = card.rating?.trimmingCharacters(in: .whitespacesAndNewlines), !rating.isEmpty {
                let clean = rating.replacingOccurrences(of: "★", with: "").trimmingCharacters(in: .whitespacesAndNewlines)
                if !clean.isEmpty {
                    appendUnique("★ \(clean)")
                }
            }
        }

        // 5. Optional Watched indicator (stage/library context)
        if includeWatched {
            appendUnique(L10n.AppleDetail.watched)
        }

        let hasContent = !parts.isEmpty || certification != nil
        return Output(
            parts: parts,
            certification: certification,
            showCC: hasContent
        )
    }
}

// MARK: - Polarity-Colored Contextual Badges (Real Data Only)

/// Real-data contextual badge types rendered at bottom-right of `TVHeroBanner` and `TVBrowseStage`.
enum TVContextBadgeKind: Identifiable, Equatable, Sendable {
    case newSeason
    case top10(rank: Int, categoryLabel: String)
    case recommended

    var id: String {
        switch self {
        case .newSeason: return "new-season"
        case let .top10(rank, category): return "top10:\(rank):\(category)"
        case .recommended: return "recommended"
        }
    }
}

/// Crisp dark frosted pill badge (`#0E0E12@0.84`, `r = 10`) accented exclusively with Polarity's
/// `#4F7BFF → #5E5CE6 → #A47BFF` gradient.
struct TVContextBadge: View {
    let kind: TVContextBadgeKind

    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)

        let labelContent = HStack(spacing: 10) {
            badgeGlyph
            Text(badgeText)
                .font(TVTheme.badgeFont)
                .foregroundStyle(TVTheme.ink)
                .lineLimit(1)
        }
        .padding(.horizontal, 14)
        .frame(height: 44)

        Group {
            if #available(tvOS 26.0, *), !reduceTransparency {
                labelContent
                    .glassEffect(
                        .regular.tint(TVTheme.badgeSurface),
                        in: shape
                    )
            } else {
                labelContent
                    .background(shape.fill(TVTheme.badgeSurface))
                    .overlay(
                        shape.strokeBorder(Color.white.opacity(0.10), lineWidth: 0.75)
                    )
            }
        }
        .accessibilityElement(children: .combine)
    }

    private var badgeText: String {
        switch kind {
        case .newSeason:
            return PolarL10n.string("apple_player.tvBadgeNewSeason", defaultValue: "New Season")
        case let .top10(rank, categoryLabel):
            return PolarL10n.format(
                "apple_player.tvBadgeTop10In",
                defaultValue: "#%1$lld in %2$@",
                Int64(rank),
                categoryLabel
            )
        case .recommended:
            return PolarL10n.string(
                "apple_player.tvBadgeRecommended",
                defaultValue: "We think you'll love this!"
            )
        }
    }

    @ViewBuilder
    private var badgeGlyph: some View {
        switch kind {
        case .newSeason:
            Image(systemName: "megaphone.fill")
                .font(.system(size: 20, weight: .bold))
                .foregroundStyle(TVTheme.polarityBadgeGradient)

        case .top10:
            VStack(spacing: -2) {
                Text("TOP")
                    .font(.polar(8.5, weight: .heavy))
                    .tracking(0.3)
                Text("10")
                    .font(.polar(12.5, weight: .heavy))
                    .monospacedDigit()
            }
            .foregroundStyle(Color.white)
            .frame(width: 28, height: 28)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(TVTheme.polarityBadgeGradient)
            )

        case .recommended:
            ZStack {
                Image(systemName: "hand.thumbsup.fill")
                    .font(.system(size: 15, weight: .semibold))
                    .foregroundStyle(TVTheme.polarityBadgeGradient)
                    .offset(x: 5, y: -3)

                Image(systemName: "hand.thumbsup.fill")
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(TVTheme.ink)
                    .shadow(color: Color.black.opacity(0.65), radius: 2, x: 0, y: 1)
                    .offset(x: -3, y: 2)
            }
            .frame(width: 28, height: 24)
        }
    }
}

/// Evaluates real `Library` signals for a card and renders at most `maxBadges` Polarity-colored
/// `TVContextBadge` pills in priority order (`New Season`, `TOP 10`, `We think you'll love this!`).
struct TVContextualBadges: View {
    let card: Card
    var rowTitle: String? = nil
    var rowID: String? = nil
    var maxBadges: Int = 2
    var alignment: HorizontalAlignment = .trailing

    @EnvironmentObject private var library: Library

    private var activeBadges: [TVContextBadgeKind] {
        guard maxBadges > 0 else { return [] }
        var badges: [TVContextBadgeKind] = []
        badges.reserveCapacity(maxBadges)

        if library.hasNewSeason(for: card) {
            badges.append(.newSeason)
        }
        if badges.count < maxBadges, let top = library.top10Rank(for: card.id) {
            badges.append(.top10(rank: top.rank, categoryLabel: top.categoryLabel))
        }
        if badges.count < maxBadges,
           library.isRecommendedFromLastWatched(card, inRow: rowTitle, rowID: rowID) {
            badges.append(.recommended)
        }
        return badges
    }

    var body: some View {
        let badges = activeBadges
        if !badges.isEmpty {
            VStack(alignment: alignment, spacing: 10) {
                ForEach(badges) { badge in
                    TVContextBadge(kind: badge)
                }
            }
            .allowsHitTesting(false)
        }
    }
}

private extension String {
    var nilIfEmpty: String? {
        isEmpty ? nil : self
    }
}

// MARK: - Artwork Cache & Desaturated Top-Only Ambient Wash

extension ArtTint {
    /// Dominant artwork tint clamped in HSB (`saturation <= 0.55`, `brightness <= 0.45`)
    /// so the top-only wash stays calm over pure black `#000000`.
    var tvDesaturatedColor: Color {
        Self.tvClampHSB(red: glowRed, green: glowGreen, blue: glowBlue)
    }

    static func tvClampHSB(red: Double, green: Double, blue: Double) -> Color {
        let uiColor = UIColor(red: red, green: green, blue: blue, alpha: 1.0)
        var h: CGFloat = 0
        var s: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 1
        if uiColor.getHue(&h, saturation: &s, brightness: &b, alpha: &a) {
            return Color(
                hue: Double(h),
                saturation: min(Double(s), 0.55),
                brightness: min(Double(b), 0.45)
            )
        }
        return Color(red: red, green: green, blue: blue)
    }
}

/// Thin tvOS facade over `PolarKit`'s shared `ImagePipeline` and `ArtTintExtractor`.
enum TVArtworkCache {
    static func hasCachedImage(for urlString: String?) -> Bool {
        guard let urlString, !urlString.isEmpty else { return false }
        return ImagePipeline.shared.cachedImageNow(for: urlString) != nil
    }

    static func cachedImage(for urlString: String?, sizes: [Int] = [1600, 1200, 960, 640, 480, 320]) -> UIImage? {
        guard let urlString, !urlString.isEmpty else { return nil }
        return ImagePipeline.shared.cachedImageNow(for: urlString, sizes: sizes)
    }

    static func prefetch(urls: [String], maxPixelSize: Int = 640) {
        let cleaned = urls.filter { !$0.isEmpty }
        guard !cleaned.isEmpty else { return }
        Task.detached(priority: .utility) {
            for url in cleaned.prefix(8) {
                _ = await ImagePipeline.shared.load(urlString: url, maxPixelSize: maxPixelSize)
            }
        }
    }

    static func dominantTint(for urlString: String?) async -> ArtTint {
        await ArtTintExtractor.shared.tint(for: urlString) ?? .obsidianFallback
    }
}

/// Pure `#000000` canvas with a faint top-only desaturated ambient wash (never full-screen).
/// - `washOpacity = 0.20` on the hero page
/// - `washOpacity = 0.08` when a rail page or Search is active
/// - `washOpacity = 0.0` on Settings / Profiles
struct TVAmbientBackground: View {
    let tint: ArtTint
    let washOpacity: Double

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(tint: ArtTint = .obsidianFallback, washOpacity: Double = 0.20) {
        self.tint = tint
        self.washOpacity = washOpacity
    }

    var body: some View {
        let washColor = tint.tvDesaturatedColor

        ZStack {
            TVTheme.canvas

            if washOpacity > 0 {
                RadialGradient(
                    colors: [washColor.opacity(washOpacity), .clear],
                    center: UnitPoint(x: 0.5, y: -0.15),
                    startRadius: 0,
                    endRadius: 1100
                )

                LinearGradient(
                    stops: [
                        .init(color: washColor.opacity(washOpacity * 0.6), location: 0.0),
                        .init(color: .clear, location: 0.45),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(reduceMotion ? nil : TVTheme.ambientAnimation, value: tint)
        .animation(reduceMotion ? nil : TVTheme.glide, value: washOpacity)
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

// MARK: - Shared Artwork, Eyebrow, Progress, Headers & Empty States

/// Fast cached artwork view backed by `PolarKit`'s `ImagePipeline`.
/// Paints synchronously on the first frame whenever cached (for zero-flash art continuity),
/// respects `alignment` (e.g. `.top` on hero/detail backdrops), and fades in over 0.6s on load.
struct TVArtworkImage: View {
    let url: String?
    var fallbackURL: String? = nil
    var label: String = ""
    var maxPixelSize: Int = 600
    var contentMode: ContentMode = .fill
    var alignment: Alignment = .center
    var placeholderIcon: String = "film"

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var image: UIImage?
    @State private var loadedURL: String?
    @State private var loadedPixelTier: Int = 0
    @State private var failed = false

    private let primaryURL: String?
    private let secondaryURL: String?

    init(
        url: String?,
        fallbackURL: String? = nil,
        label: String = "",
        maxPixelSize: Int = 600,
        contentMode: ContentMode = .fill,
        alignment: Alignment = .center,
        placeholderIcon: String = "film"
    ) {
        self.url = url
        self.fallbackURL = fallbackURL
        self.label = label
        self.maxPixelSize = maxPixelSize
        self.contentMode = contentMode
        self.alignment = alignment
        self.placeholderIcon = placeholderIcon

        let cleanedPrimary = url?.trimmingCharacters(in: .whitespacesAndNewlines).nilIfEmpty
        let cleanedFallback = fallbackURL?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .nilIfEmpty
            .flatMap { $0 == cleanedPrimary ? nil : $0 }
        self.primaryURL = cleanedPrimary
        self.secondaryURL = cleanedFallback

        let targetTier = ImagePipeline.canonicalPixelSize(maxPixelSize)
        let candidate = cleanedPrimary.flatMap { ImagePipeline.shared.isKnownMissing($0) ? nil : $0 }
            ?? cleanedFallback
            ?? cleanedPrimary
        if let candidate {
            let exactSizes = Self.lookupSizes(for: targetTier)
            if let exact = ImagePipeline.shared.cachedImageNow(for: candidate, sizes: exactSizes) {
                _image = State(initialValue: exact)
                _loadedURL = State(initialValue: candidate)
                _loadedPixelTier = State(initialValue: targetTier)
            } else if let preview = ImagePipeline.shared.cachedImageNow(
                for: candidate,
                sizes: [1600, 1200, 960, 640, 480, 320]
            ) {
                // Paint lower-res cached frame immediately; `.task` upgrades cleanly to `targetTier`.
                _image = State(initialValue: preview)
                _loadedURL = State(initialValue: candidate)
                _loadedPixelTier = State(initialValue: 0)
            }
        }
    }

    private static func lookupSizes(for canonicalTarget: Int) -> [Int] {
        var sizes: [Int] = [canonicalTarget]
        for bucket in ImagePipeline.canonicalSizes where bucket > canonicalTarget {
            sizes.append(bucket)
        }
        return sizes
    }

    private var candidateURLs: [String] {
        var urls: [String] = []
        if let primaryURL { urls.append(primaryURL) }
        if let secondaryURL { urls.append(secondaryURL) }
        return urls
    }

    private var taskKey: String {
        "\(primaryURL ?? "")|\(secondaryURL ?? "")|\(ImagePipeline.canonicalPixelSize(maxPixelSize))"
    }

    var body: some View {
        let isMatchingCurrent = loadedURL != nil && (loadedURL == primaryURL || loadedURL == secondaryURL)
        let displayed = isMatchingCurrent ? image : nil

        TVTheme.fillRest
            .overlay(alignment: alignment) {
                if let displayed {
                    Image(uiImage: displayed)
                        .resizable()
                        .aspectRatio(contentMode: contentMode)
                        .transition(reduceMotion ? .identity : .opacity)
                } else if failed || candidateURLs.isEmpty {
                    fallbackTile
                }
            }
            .clipped()
            .task(id: taskKey) {
                let urls = candidateURLs
                let targetTier = ImagePipeline.canonicalPixelSize(maxPixelSize)
                guard !urls.isEmpty else {
                    image = nil
                    loadedURL = nil
                    loadedPixelTier = 0
                    failed = true
                    return
                }

                let preferred = urls.first { !ImagePipeline.shared.isKnownMissing($0) } ?? urls[0]
                if loadedURL == preferred, image != nil, loadedPixelTier >= targetTier {
                    failed = false
                    return
                }

                if loadedURL != primaryURL && loadedURL != secondaryURL {
                    if let cachedPreview = ImagePipeline.shared.cachedImageNow(
                        for: preferred,
                        sizes: Self.lookupSizes(for: targetTier)
                    ) {
                        image = cachedPreview
                        loadedURL = preferred
                        loadedPixelTier = targetTier
                        failed = false
                        return
                    } else if let preview = ImagePipeline.shared.cachedImageNow(
                        for: preferred,
                        sizes: [1600, 1200, 960, 640, 480, 320]
                    ) {
                        image = preview
                        loadedURL = preferred
                        loadedPixelTier = 0
                        failed = false
                    } else {
                        image = nil
                        loadedURL = nil
                        loadedPixelTier = 0
                    }
                }

                failed = false
                for candidate in urls {
                    if ImagePipeline.shared.isKnownMissing(candidate) { continue }

                    if let exact = ImagePipeline.shared.cachedImageNow(
                        for: candidate,
                        sizes: Self.lookupSizes(for: targetTier)
                    ) {
                        guard !Task.isCancelled else { return }
                        let hadImage = (image != nil)
                        if !reduceMotion && !hadImage {
                            withAnimation(.easeOut(duration: 0.6)) {
                                image = exact
                                loadedURL = candidate
                                loadedPixelTier = targetTier
                                failed = false
                            }
                        } else {
                            image = exact
                            loadedURL = candidate
                            loadedPixelTier = targetTier
                            failed = false
                        }
                        return
                    }

                    if let fetched = await ImagePipeline.shared.load(urlString: candidate, maxPixelSize: maxPixelSize) {
                        guard !Task.isCancelled else { return }
                        if reduceMotion {
                            image = fetched
                            loadedURL = candidate
                            loadedPixelTier = targetTier
                            failed = false
                        } else {
                            withAnimation(.easeOut(duration: 0.6)) {
                                image = fetched
                                loadedURL = candidate
                                loadedPixelTier = targetTier
                                failed = false
                            }
                        }
                        return
                    }
                    guard !Task.isCancelled else { return }
                }

                if !Task.isCancelled && image == nil {
                    failed = true
                }
            }
    }

    private var fallbackTile: some View {
        ZStack {
            TVTheme.fillRest
            if !label.isEmpty {
                Text(label)
                    .font(.polar(24, weight: .semibold, relativeTo: .callout))
                    .foregroundStyle(TVTheme.ink3)
                    .multilineTextAlignment(.center)
                    .lineLimit(3)
                    .padding(20)
            } else {
                Image(systemName: placeholderIcon)
                    .font(.system(size: 32, weight: .medium))
                    .foregroundStyle(TVTheme.ink3)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Crisp 4pt horizontal watch-progress bar (left-to-right even in RTL locales).
struct TVProgressBar: View {
    let fraction: Double
    var height: CGFloat = 4

    private var clamped: Double {
        min(max(fraction, 0), 1)
    }

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(TVTheme.progressTrack)
                Capsule()
                    .fill(TVTheme.progressFill)
                    .frame(width: max(height, geo.size.width * CGFloat(clamped)))
            }
        }
        .frame(height: height)
        .environment(\.layoutDirection, .leftToRight)
        .accessibilityValue("\(Int((clamped * 100).rounded()))%")
    }
}

/// Minimal rail/section heading (30pt bold, active `ink` / inactive `ink4`, zero count badges).
struct TVSectionHeader: View {
    let title: String
    var isActive: Bool = true

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Text(title)
            .font(TVTheme.railTitleFont)
            .foregroundStyle(isActive ? TVTheme.ink : TVTheme.ink4)
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .animation(reduceMotion ? nil : TVTheme.focus, value: isActive)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Text-only centered cinema empty or error state with optional brand mark / icon and single pill CTA.
struct TVEmptyStateView: View {
    var icon: String? = nil
    var showBrandMark: Bool = false
    let title: String
    let message: String
    var actionTitle: String? = nil
    var action: (() -> Void)? = nil

    var body: some View {
        VStack(spacing: 24) {
            if showBrandMark {
                PolarBrandMark(size: 64, color: TVTheme.ink3)
            } else if let icon {
                Image(systemName: icon)
                    .font(.system(size: 56, weight: .light))
                    .foregroundStyle(TVTheme.ink3)
            }

            Text(title)
                .font(.polar(34, weight: .bold, relativeTo: .title2))
                .foregroundStyle(TVTheme.ink)
                .multilineTextAlignment(.center)

            Text(message)
                .font(TVTheme.panelSubFont)
                .foregroundStyle(TVTheme.ink2)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 960)

            if let actionTitle, let action {
                Button(actionTitle, action: action)
                    .buttonStyle(TVPillButtonStyle(kind: .heroPrimary, anchor: .center))
                    .padding(.top, 8)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 64)
        .padding(.horizontal, TVTheme.inset)
        .focusSection()
    }
}

// MARK: - Playlist Detail Destination

/// Full-screen borderless playlist detail screen pushed from `Library`.
struct TVPlaylistDetailView: View {
    let page: PlaylistDetailPage

    @EnvironmentObject private var library: Library
    @EnvironmentObject private var router: TVRouter

    private var playlist: PlaylistRecord? {
        library.playlist(id: page.playlistId)
    }

    private var cards: [Card] {
        (playlist?.items ?? []).map { library.resolvedCard(for: $0.asCard) }
    }

    var body: some View {
        ZStack {
            TVAmbientBackground(tint: library.ambientTint, washOpacity: 0.08)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 28) {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(playlist?.name ?? page.title)
                            .font(TVTheme.panelHeadingFont)
                            .tracking(-0.75)
                            .foregroundStyle(TVTheme.ink)
                            .lineLimit(1)

                        Text(
                            PolarL10n.format(
                                "apple_player.tvTitleCount",
                                defaultValue: "%1$lld titles",
                                Int64(cards.count)
                            )
                        )
                        .font(TVTheme.panelSubFont)
                        .foregroundStyle(TVTheme.ink2)
                    }
                    .padding(.top, TVTheme.pageTop)

                    if cards.isEmpty {
                        TVEmptyStateView(
                            showBrandMark: true,
                            title: L10n.AppleLibrary.playlistsCollectionEmptyTitle,
                            message: L10n.AppleLibrary.playlistsCollectionEmptyMessage
                        )
                    } else {
                        TVPosterGrid(
                            cards: cards,
                            columns: 7,
                            posterSize: TVTheme.posterSize,
                            columnSpacing: 24,
                            rowSpacing: 54,
                            onSelect: { card in
                                router.openDetail(card, returnFocusID: card.id)
                            },
                            onPlay: { card in
                                router.playCard(card, library: library)
                            },
                            onFocusCard: { card in
                                library.updateAmbientTint(for: card, immediate: false)
                            }
                        )
                        .padding(.bottom, 80)
                    }
                }
                .padding(.horizontal, TVTheme.inset)
            }
            .scrollClipDisabled()
        }
        .ignoresSafeArea()
        .onAppear {
            library.refreshLocalState()
            if let first = cards.first {
                library.updateAmbientTint(for: first, immediate: true)
            }
        }
    }
}
