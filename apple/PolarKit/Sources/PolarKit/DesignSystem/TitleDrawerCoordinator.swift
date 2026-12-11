import CoreImage
import PolarFFI
import SwiftUI
import UIKit

/// Where a view is on the screen, resolved lazily via lightweight UIKit anchor views (zero scroll-time
/// callbacks at 120Hz), and whether the title sheet is standing in for it. Only `hidden` is observed, so
/// hiding the tapped card redraws that one card, not every poster on the page.
@MainActor
@Observable
public final class ScreenFrameBox {
    @ObservationIgnored private var storedFrame: CGRect = .zero
    @ObservationIgnored private var storedArtFrame: CGRect = .zero
    #if os(iOS)
    @ObservationIgnored public weak var artAnchorView: UIView? {
        didSet {
            if artAnchorView != nil {
                hasArtAnchor = true
            }
        }
    }
    @ObservationIgnored public weak var containerAnchorView: UIView?
    @ObservationIgnored private var hasArtAnchor = false
    #endif
    @ObservationIgnored public var artRadius: CGFloat?
    /// Live decoded image currently displayed inside the card's `PolarImage` (non-observed),
    /// ensuring the Title Drawer always has the exact poster artwork even after `NSCache` eviction.
    @ObservationIgnored public var artImage: UIImage?
    /// The sheet is opening from or closing into this card: it's drawn by the sheet's poster meanwhile.
    public var hidden = false

    public init() {}

    /// The card's container frame in window (`.global`) coordinates, computed lazily on read.
    public var frame: CGRect {
        get {
            #if os(iOS)
            if let rect = Self.convertBounds(of: containerAnchorView, to: nil) {
                return rect
            }
            #endif
            return storedFrame
        }
        set {
            storedFrame = newValue
        }
    }

    /// The artwork inside a card (a poster above its caption), when the card marks it with `drawerArt`:
    /// the sheet grows out of and lands back on exactly the picture. Computed lazily on read.
    public var artFrame: CGRect {
        get {
            #if os(iOS)
            if let rect = Self.convertBounds(of: artAnchorView, to: nil) {
                return rect
            }
            #endif
            return storedArtFrame
        }
        set {
            storedArtFrame = newValue
        }
    }

    #if os(iOS)
    private var preferredAnchorView: UIView? {
        if let artAnchorView {
            return artAnchorView
        }
        return hasArtAnchor ? nil : containerAnchorView
    }
    #endif

    /// Whether the card's artwork anchor (or container anchor for full-bleed cards without `drawerArt`)
    /// is currently mounted in a window. Immediately becomes `false` when a lazy container recycles the cell.
    public var isArtMounted: Bool {
        #if os(iOS)
        preferredAnchorView?.window != nil
        #else
        (storedArtFrame.width > 1 && storedArtFrame.height > 1)
            || (storedFrame.width > 1 && storedFrame.height > 1)
        #endif
    }

    /// Returns the live artwork rect converted into `targetView` (or the anchor's window if `nil`),
    /// returning `nil` if the card is unmounted, hidden, clipped off-screen by an ancestor `UIScrollView`/clip
    /// container, or buried behind top/bottom navigation/tab chrome.
    public func liveArtRect(in targetView: UIView? = nil) -> CGRect? {
        #if os(iOS)
        guard let anchor = preferredAnchorView,
              let window = anchor.window,
              !anchor.isHidden,
              anchor.bounds.width > 1,
              anchor.bounds.height > 1
        else {
            return nil
        }

        let coordSpace: UIView? = (targetView?.window != nil) ? targetView : nil
        let rawRect = anchor.convert(anchor.bounds, to: coordSpace)
        guard rawRect.width > 1, rawRect.height > 1 else { return nil }

        let windowRect = window.convert(window.bounds, to: coordSpace)
        var clipRect = windowRect
        var maxScrollSafeTop = window.safeAreaInsets.top
        var maxScrollSafeBottom = window.safeAreaInsets.bottom
        var seenScrollView = false

        var current = anchor.superview
        while let ancestor = current {
            if ancestor.isHidden {
                return nil
            }
            // Reject fading/invisible ancestor containers (such as an outgoing tab's `fromView`
            // during `NetflixTabTransitionAnimator`), while preserving the card's own `.opacity(0)`
            // slot wrapper below its enclosing `UIScrollView` when `box.hidden == true`.
            if !hidden || seenScrollView || (ancestor.next is UIViewController) {
                if ancestor.alpha < 0.05 || (ancestor.layer.presentation()?.opacity ?? 1) < 0.05 {
                    return nil
                }
            }
            if ancestor.clipsToBounds {
                let ancestorRect = ancestor.convert(ancestor.bounds, to: coordSpace)
                clipRect = clipRect.intersection(ancestorRect)
                if clipRect.isNull || clipRect.isEmpty {
                    return nil
                }
            }
            if let scrollView = ancestor as? UIScrollView {
                seenScrollView = true
                if scrollView.bounds.height >= window.bounds.height * 0.45 {
                    let scrollRect = scrollView.convert(scrollView.bounds, to: coordSpace)
                    let effectiveTop = max(scrollView.safeAreaInsets.top, scrollView.adjustedContentInset.top)
                    let topFromWindow = (scrollRect.minY - windowRect.minY) + effectiveTop
                    maxScrollSafeTop = max(maxScrollSafeTop, topFromWindow)
                    maxScrollSafeBottom = max(maxScrollSafeBottom, scrollView.safeAreaInsets.bottom)
                }
            }
            if ancestor === window {
                break
            }
            current = ancestor.superview
        }

        let totalArea = rawRect.width * rawRect.height
        let visibleInClip = rawRect.intersection(clipRect)
        guard !visibleInClip.isNull,
              !visibleInClip.isEmpty,
              (visibleInClip.width * visibleInClip.height) / totalArea >= 0.20
        else {
            return nil
        }

        // Cap chrome insets so transient keyboard safe-area insets never falsely reject a visible card,
        // while catching cards scrolled underneath standard nav bars or the 118pt collapsing browse header
        // and bottom tab bars.
        let cappedTop = min(maxScrollSafeTop, window.safeAreaInsets.top + 128)
        let cappedBottom = min(maxScrollSafeBottom, window.safeAreaInsets.bottom + 64)
        let safeMinY = windowRect.minY + cappedTop
        let safeMaxY = windowRect.maxY - cappedBottom
        if safeMaxY > safeMinY + 40 {
            let safeBand = CGRect(
                x: windowRect.minX,
                y: safeMinY,
                width: windowRect.width,
                height: safeMaxY - safeMinY
            )
            let chromeClip = clipRect.intersection(safeBand)
            let visibleInChrome = rawRect.intersection(chromeClip)
            guard !visibleInChrome.isNull,
                  !visibleInChrome.isEmpty,
                  (visibleInChrome.width * visibleInChrome.height) / totalArea >= 0.15
            else {
                return nil
            }
        }

        return rawRect
        #else
        let rect = storedArtFrame.width > 1 ? storedArtFrame : storedFrame
        return (rect.width > 1 && rect.height > 1) ? rect : nil
        #endif
    }

    /// Returns the mounted artwork rect converted into `targetView` (or window if `nil`) without
    /// chrome-visibility filtering — useful on open when a user taps a card partially peeking at an edge.
    public func rawArtRect(in targetView: UIView? = nil) -> CGRect? {
        #if os(iOS)
        return Self.convertBounds(of: preferredAnchorView, to: targetView)
        #else
        let rect = storedArtFrame.width > 1 ? storedArtFrame : storedFrame
        return (rect.width > 1 && rect.height > 1) ? rect : nil
        #endif
    }

    /// Captures a `<0.5ms` GPU IOSurface snapshot of the tapped card from its enclosing scroll container
    /// (strictly excluding floating top browse headers, bottom tab bars, and window-level toasts) so
    /// hero and horizontal cards dissolve smoothly out of and back into their vignette, logo, badges,
    /// progress bar, and CTA buttons without popping on the final frame.
    public func captureCardSnapshot() -> CardSurfaceSnapshot? {
        #if os(iOS)
        guard !hidden,
              let anchor = preferredAnchorView,
              let window = anchor.window,
              !anchor.isHidden,
              anchor.bounds.width > 10,
              anchor.bounds.height > 10
        else {
            return nil
        }

        let rootHostingView = window.rootViewController?.view
        var primaryScrollView: UIScrollView?
        var anyScrollView: UIScrollView?
        var fallbackVCView: UIView?

        var current = anchor.superview
        while let ancestor = current, ancestor !== window {
            if ancestor.isHidden || ancestor.alpha < 0.05 {
                return nil
            }
            if let sv = ancestor as? UIScrollView {
                anyScrollView = sv
                if sv.bounds.height >= window.bounds.height * 0.45 {
                    primaryScrollView = sv
                }
            } else if fallbackVCView == nil,
                      ancestor !== rootHostingView,
                      ancestor.next is UIViewController {
                fallbackVCView = ancestor
            }
            current = ancestor.superview
        }

        guard let container = primaryScrollView ?? anyScrollView ?? fallbackVCView,
              container.window === window,
              container.bounds.width > 10,
              container.bounds.height > 10
        else {
            return nil
        }

        // Prefer the live presentation-layer transform so a mid-press scaled card (`0.97x` / `0.985x`)
        // captures tight edge-to-edge card pixels with zero outer background fringe.
        let modelRect = anchor.convert(anchor.bounds, to: container)
        let baseRect: CGRect
        if let anchorPres = anchor.layer.presentation(),
           let containerPres = container.layer.presentation() {
            let presRect = anchorPres.convert(anchorPres.bounds, to: containerPres)
            if presRect.origin.x.isFinite,
               presRect.origin.y.isFinite,
               presRect.width > 10,
               presRect.height > 10,
               abs(presRect.width - modelRect.width) <= modelRect.width * 0.12,
               abs(presRect.height - modelRect.height) <= modelRect.height * 0.12 {
                baseRect = presRect
            } else {
                baseRect = modelRect
            }
        } else {
            baseRect = modelRect
        }

        guard baseRect.width > 10, baseRect.height > 10 else {
            return nil
        }

        // Intersect with the container viewport, window bounds, and any clipping ancestors between
        // the card and `container`. Reject horizontal or bottom clipping (which would chop logos,
        // buttons, or borders), while permitting modest top-edge scroll clipping on tall hero cards.
        let windowInContainer = container.convert(window.bounds, from: window)
        var clipRect = container.bounds.intersection(windowInContainer)
        var walker = anchor.superview
        while let ancestor = walker, ancestor !== container, ancestor !== window {
            if ancestor.clipsToBounds {
                let ancestorRect = ancestor.convert(ancestor.bounds, to: container)
                clipRect = clipRect.intersection(ancestorRect)
            }
            walker = ancestor.superview
        }

        let visible = baseRect.intersection(clipRect)
        guard !visible.isNull,
              !visible.isEmpty,
              visible.width >= baseRect.width * 0.45,
              visible.height >= baseRect.height * 0.65,
              visible.maxY >= baseRect.maxY - 2.5
        else {
            return nil
        }

        let captureRect = visible.standardized
        guard captureRect.width > 10,
              captureRect.height > 10,
              let snapshotView = container.resizableSnapshotView(
                  from: captureRect,
                  afterScreenUpdates: false,
                  withCapInsets: .zero
              )
        else {
            return nil
        }

        snapshotView.isUserInteractionEnabled = false
        return CardSurfaceSnapshot(
            view: snapshotView,
            baseSize: baseRect.size,
            capturedSize: captureRect.size,
            offsetInCard: CGPoint(
                x: captureRect.minX - baseRect.minX,
                y: captureRect.minY - baseRect.minY
            )
        )
        #else
        return nil
        #endif
    }

    #if os(iOS)
    private static func convertBounds(of anchor: UIView?, to targetView: UIView?) -> CGRect? {
        guard let anchor,
              anchor.window != nil,
              !anchor.isHidden,
              anchor.bounds.width > 1,
              anchor.bounds.height > 1
        else {
            return nil
        }
        let coordSpace: UIView? = (targetView?.window != nil) ? targetView : nil
        let rect = anchor.convert(anchor.bounds, to: coordSpace)
        return (rect.width > 1 && rect.height > 1) ? rect : nil
    }
    #endif
}

/// GPU IOSurface snapshot of a tapped card's full visual surface (poster/backdrop + vignette,
/// title logo, rating pills, progress bar, border, and CTA buttons).
public final class CardSurfaceSnapshot: @unchecked Sendable {
    #if os(iOS)
    public let view: UIView
    #endif
    public let baseSize: CGSize
    public let capturedSize: CGSize
    public let offsetInCard: CGPoint

    #if os(iOS)
    @MainActor
    public init(view: UIView, baseSize: CGSize, capturedSize: CGSize, offsetInCard: CGPoint = .zero) {
        self.view = view
        self.baseSize = baseSize
        self.capturedSize = capturedSize
        self.offsetInCard = offsetInCard
    }
    #else
    public init(baseSize: CGSize, capturedSize: CGSize, offsetInCard: CGPoint = .zero) {
        self.baseSize = baseSize
        self.capturedSize = capturedSize
        self.offsetInCard = offsetInCard
    }
    #endif
}

/// The poster softened for the sheet's motion, made off the main thread after the tap (the sheet crossfades to it
/// once it's there, instead of blurring a full-screen layer on every frame).
@MainActor
@Observable
public final class SoftenedArt {
    public private(set) var image: UIImage?

    init(from source: UIImage?) {
        guard let source else { return }
        Task.detached(priority: .userInitiated) { [weak self] in
            let soft = SoftenedArt.soften(source)
            await MainActor.run { self?.image = soft }
        }
    }

    private nonisolated static let ciContext: CIContext = {
        var options: [CIContextOption: Any] = [
            .cacheIntermediates: false,
            .workingFormat: CIFormat.BGRA8,
        ]
        #if targetEnvironment(simulator)
        options[.useSoftwareRenderer] = true
        #endif
        return CIContext(options: options)
    }()

    /// A small, heavily blurred copy: a 56 px-wide thumbnail through a Gaussian blur.
    nonisolated static func soften(_ image: UIImage) -> UIImage? {
        let width: CGFloat = 56
        let scale = width / max(image.size.width, 1)
        let size = CGSize(width: width, height: max(1, (image.size.height * scale).rounded()))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let small = UIGraphicsImageRenderer(size: size, format: format).image { _ in
            image.draw(in: CGRect(origin: .zero, size: size))
        }
        guard let input = CIImage(image: small) else { return nil }
        let blurred = input.clampedToExtent().applyingGaussianBlur(sigma: 3.4).cropped(to: input.extent)
        guard let cg = ciContext.createCGImage(blurred, from: input.extent) else { return nil }
        return UIImage(cgImage: cg)
    }

    /// Makes the shared context ahead of the first tap (its first use is slow).
    public nonisolated static func warmUp() {
        Task.detached(priority: .utility) { _ = ciContext.workingColorSpace }
    }
}

/// Where a title sheet grows from: the poster (or other art) a finger just tapped, in screen coordinates
/// (`src/phone/origin.ts`). The sheet opens out of it and closes back into it.
public struct TitleDrawerOrigin: @unchecked Sendable {
    public let frame: CGRect
    public let imageURL: String?
    /// The poster as the card already drew it, so the opening's first frame shows it (no loading flash).
    public let image: UIImage?
    public let softened: SoftenedArt
    /// Lightweight GPU IOSurface snapshot of the tapped card's full chrome (vignette, logo, buttons, progress bar).
    public let cardSnapshot: CardSurfaceSnapshot?
    public let cornerRadius: CGFloat
    /// The tapped card, hidden while the sheet lands back on it.
    public let box: ScreenFrameBox?

    /// True when the origin has either decoded artwork or a captured card surface snapshot to animate with.
    public var hasVisualBacking: Bool {
        image != nil || cardSnapshot != nil
    }

    @MainActor
    public init(frame: CGRect, imageURL: String?, image: UIImage? = nil, cornerRadius: CGFloat = PolarRadii.poster, box: ScreenFrameBox? = nil) {
        self.frame = frame
        self.imageURL = imageURL
        let art = image ?? box?.artImage ?? imageURL.flatMap { ImagePipeline.shared.cachedImageNow(for: $0) }
        self.image = art
        self.softened = SoftenedArt(from: art)
        self.cardSnapshot = box?.captureCardSnapshot()
        self.cornerRadius = cornerRadius
        self.box = box
    }
}

public struct TitleDrawerEntry: Identifiable, Equatable, Sendable {
    public let id: UUID
    public let card: Card
    /// AniList's side of an anime opened from the Anime tab: its score, studios, airing and characters.
    public let anime: AnimeCard?
    /// Optional episode deep-link target (e.g. from Calendar or Notifications).
    public let initialSeason: Int?
    public let initialEpisode: Int?
    public let initialVideoId: String?

    public init(
        id: UUID = UUID(),
        card: Card,
        anime: AnimeCard? = nil,
        initialSeason: Int? = nil,
        initialEpisode: Int? = nil,
        initialVideoId: String? = nil
    ) {
        self.id = id
        self.card = card
        self.anime = anime
        self.initialSeason = initialSeason
        self.initialEpisode = initialEpisode
        self.initialVideoId = initialVideoId
    }

    public static func == (a: Self, b: Self) -> Bool { a.id == b.id }
}

/// The title sheet stack (`src/phone/TitleSheet.tsx`): a title, and those opened from its More Like This.
/// The top one shows; the ones under it keep their place for Back.
@MainActor
@Observable
public final class TitleDrawerCoordinator {
    /// Distinguishes a brand-new / different-card open from re-tapping the same card mid-close
    /// so `TitleDrawerOverlay` can reverse seamlessly from its live closing pose.
    public enum OpenTransitionKind: Equatable, Sendable {
        case fresh
        case resumeFromClose
    }

    public private(set) var stack: [TitleDrawerEntry] = []
    public private(set) var origin: TitleDrawerOrigin?
    public var isClosing: Bool = false
    /// Bumped by every `open`, so a sheet replaced mid-motion starts its own motion again.
    public private(set) var openCount = 0
    /// Bumped by every `requestClose()`, giving overlays a monotonic close trigger.
    public private(set) var closingToken = 0
    /// Bumped when an in-flight close is cancelled (e.g. `push` during close) so the overlay reverses back open.
    public private(set) var cancelCloseToken = 0
    /// Bumped when the active close detaches from its source origin (e.g. tab switch during close).
    public private(set) var originDetachToken = 0
    /// True once `detachOriginForTabSwitch()` detaches an in-flight close from its source card.
    public private(set) var isOriginDetached: Bool = false
    /// Transition kind of the most recent `open(...)` call.
    public private(set) var lastOpenKind: OpenTransitionKind = .fresh

    public var isPresented: Bool { !stack.isEmpty }
    public var topEntry: TitleDrawerEntry? { stack.last }
    public var canGoBack: Bool { stack.count > 1 }

    public init() {}

    /// Dismisses any active iOS keyboard so it never covers the presented Title Drawer.
    private static func dismissKeyboard() {
        UIApplication.shared.sendAction(
            #selector(UIResponder.resignFirstResponder),
            to: nil,
            from: nil,
            for: nil
        )
    }

    /// Opens a fresh sheet growing out of the tapped card, optionally focusing a specific episode.
    /// If the exact same card/origin is tapped mid-close, flags `.resumeFromClose` and preserves its
    /// hidden source slot so the overlay smoothly reverses back to `.open` without teleporting.
    public func open(
        card: Card,
        anime: AnimeCard? = nil,
        origin: TitleDrawerOrigin? = nil,
        initialSeason: Int? = nil,
        initialEpisode: Int? = nil,
        initialVideoId: String? = nil
    ) {
        Self.dismissKeyboard()

        let previousOrigin = self.origin
        let sameOrigin: Bool
        if let prevBox = previousOrigin?.box, let nextBox = origin?.box {
            sameOrigin = prevBox === nextBox
        } else if previousOrigin?.box == nil && origin?.box == nil {
            sameOrigin = stack.count == 1
                && stack.last?.card.id == card.id
                && stack.last?.card.kind == card.kind
        } else {
            sameOrigin = false
        }

        let sameTarget = stack.count == 1
            && stack.last?.card.id == card.id
            && stack.last?.card.kind == card.kind
            && stack.last?.initialSeason == initialSeason
            && stack.last?.initialEpisode == initialEpisode
            && stack.last?.initialVideoId == initialVideoId

        let resumingSameCard = isClosing && sameOrigin && sameTarget

        if resumingSameCard {
            isClosing = false
            isOriginDetached = false
            // Keep existing origin and stack entry intact so `TitleDetailView` preserves its
            // loaded metadata, episodes, and scroll position with zero teardown flash.
            if previousOrigin?.hasVisualBacking == true {
                self.origin = previousOrigin
            } else {
                self.origin = origin ?? previousOrigin
            }
            lastOpenKind = .resumeFromClose
        } else {
            if let prevBox = previousOrigin?.box, prevBox !== origin?.box {
                prevBox.hidden = false
            }
            isClosing = false
            isOriginDetached = false
            self.origin = origin
            lastOpenKind = .fresh
            stack = [
                TitleDrawerEntry(
                    card: card,
                    anime: anime,
                    initialSeason: initialSeason,
                    initialEpisode: initialEpisode,
                    initialVideoId: initialVideoId
                ),
            ]
        }
        openCount += 1
    }

    /// A related title inside the open sheet (More Like This).
    /// If a close is currently in flight, cleanly cancels the close so the newly pushed title
    /// is never wiped out by `finishClose()`.
    public func push(
        card: Card,
        anime: AnimeCard? = nil,
        initialSeason: Int? = nil,
        initialEpisode: Int? = nil,
        initialVideoId: String? = nil
    ) {
        Self.dismissKeyboard()
        guard !stack.isEmpty else {
            open(
                card: card,
                anime: anime,
                initialSeason: initialSeason,
                initialEpisode: initialEpisode,
                initialVideoId: initialVideoId
            )
            return
        }
        if isClosing {
            isClosing = false
            isOriginDetached = false
            origin?.box?.hidden = false
            cancelCloseToken += 1
        }
        stack.append(
            TitleDrawerEntry(
                card: card,
                anime: anime,
                initialSeason: initialSeason,
                initialEpisode: initialEpisode,
                initialVideoId: initialVideoId
            )
        )
    }

    /// Back to the title under this one, or closes at the first.
    public func pop() {
        guard !isClosing else { return }
        if stack.count > 1 {
            stack.removeLast()
        } else {
            requestClose()
        }
    }

    /// Starts the close back into the poster (or down off the screen).
    public func requestClose() {
        guard !stack.isEmpty, !isClosing else { return }
        isClosing = true
        closingToken += 1
    }

    /// Detaches an in-flight close from its source card (e.g. on tab switch while closing),
    /// restoring the source card's visibility and signaling `TitleDrawerOverlay` to dissolve
    /// smoothly in place over the newly selected tab instead of tracking the outgoing tab.
    public func detachOriginForTabSwitch() {
        origin?.box?.hidden = false
        guard isClosing, !isOriginDetached else { return }
        isOriginDetached = true
        originDetachToken += 1
    }

    /// The close has landed: the poster shows again and the stack goes.
    public func finishClose() {
        origin?.box?.hidden = false
        stack.removeAll()
        origin = nil
        isClosing = false
        isOriginDetached = false
        lastOpenKind = .fresh
    }
}

private struct TitleDrawerEnvironmentKey: EnvironmentKey {
    static let defaultValue: TitleDrawerCoordinator? = nil
}

public extension EnvironmentValues {
    var titleDrawer: TitleDrawerCoordinator? {
        get { self[TitleDrawerEnvironmentKey.self] }
        set { self[TitleDrawerEnvironmentKey.self] = newValue }
    }
}

private struct DrawerSettledKey: EnvironmentKey {
    static let defaultValue = true
}

public extension EnvironmentValues {
    /// Whether the title sheet has finished coming in (`sheetSettled.ts`): until then a title builds only what
    /// shows at its top, and the tab's content (most of the page) comes after.
    var drawerSettled: Bool {
        get { self[DrawerSettledKey.self] }
        set { self[DrawerSettledKey.self] = newValue }
    }
}

private struct DrawerArtBoxKey: EnvironmentKey {
    static let defaultValue: ScreenFrameBox? = nil
}

extension EnvironmentValues {
    var drawerArtBox: ScreenFrameBox? {
        get { self[DrawerArtBoxKey.self] }
        set { self[DrawerArtBoxKey.self] = newValue }
    }
}

#if os(iOS)
/// Zero-overhead `UIViewRepresentable` anchor that registers a weak `UIView` reference on `ScreenFrameBox`
/// without firing any scroll-time MainActor callbacks at 120Hz.
private struct DrawerAnchorView: UIViewRepresentable {
    let box: ScreenFrameBox
    let isArt: Bool
    let cornerRadius: CGFloat?

    final class AnchorUIView: UIView {
        weak var box: ScreenFrameBox?
        var isArt: Bool = false
        var cornerRadius: CGFloat?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil {
                attach()
            }
        }

        func attach() {
            guard let box else { return }
            if isArt {
                box.artAnchorView = self
                if let cornerRadius {
                    box.artRadius = cornerRadius
                }
            } else {
                box.containerAnchorView = self
            }
        }

        func detach() {
            guard let box else { return }
            if isArt {
                if box.artAnchorView === self {
                    box.artAnchorView = nil
                }
            } else {
                if box.containerAnchorView === self {
                    box.containerAnchorView = nil
                }
            }
        }
    }

    func makeUIView(context: Context) -> AnchorUIView {
        let view = AnchorUIView(frame: .zero)
        view.backgroundColor = .clear
        view.isOpaque = false
        view.isUserInteractionEnabled = false
        view.box = box
        view.isArt = isArt
        view.cornerRadius = cornerRadius
        view.attach()
        return view
    }

    func updateUIView(_ uiView: AnchorUIView, context: Context) {
        let boxChanged = uiView.box !== box
        let configChanged = uiView.isArt != isArt || uiView.cornerRadius != cornerRadius
        if boxChanged {
            uiView.detach()
            uiView.box = box
        }
        if boxChanged || configChanged {
            uiView.isArt = isArt
            uiView.cornerRadius = cornerRadius
            uiView.attach()
        } else if isArt ? (box.artAnchorView !== uiView) : (box.containerAnchorView !== uiView) {
            uiView.attach()
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: AnchorUIView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: .zero)
    }

    static func dismantleUIView(_ uiView: AnchorUIView, coordinator: ()) {
        uiView.detach()
    }
}
#endif

private struct DrawerArtMarker: ViewModifier {
    let radius: CGFloat
    @Environment(\.drawerArtBox) private var box

    func body(content: Content) -> some View {
        if let box {
            #if os(iOS)
            content.background(
                DrawerAnchorView(box: box, isArt: true, cornerRadius: radius)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            )
            #else
            content.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: {
                box.artFrame = $0
                box.artRadius = radius
            }
            #endif
        } else {
            content
        }
    }
}

public extension View {
    /// Marks this view as a card's artwork: a title sheet opened from the card grows out of it.
    func drawerArt(cornerRadius: CGFloat) -> some View {
        modifier(DrawerArtMarker(radius: cornerRadius))
    }

    /// Notes this view's screen frame into `box` (resolved lazily on tap & during active close).
    func trackScreenFrame(_ box: ScreenFrameBox) -> some View {
        #if os(iOS)
        background(
            DrawerAnchorView(box: box, isArt: false, cornerRadius: nil)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        )
        #else
        onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { box.frame = $0 }
        #endif
    }
}

/// A poster's press: it gives a little under the finger (0.18s spring at scale 0.97).
public struct PosterPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduceMotion
    public init() {}
    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1)
            .animation(reduceMotion ? nil : .spring(duration: 0.18, bounce: 0), value: configuration.isPressed)
    }
}

/// Any poster or card that opens a title: notes where it is so the sheet grows out of it and closes back into
/// it, and hides while the sheet lands back on it.
/// Preserves the child card's own VoiceOver accessibility label unless an explicit override is supplied.
public struct TitleDrawerButton<Label: View>: View {
    let card: Card
    let anime: AnimeCard?
    let imageURL: String?
    let cornerRadius: CGFloat
    let initialSeason: Int?
    let initialEpisode: Int?
    let initialVideoId: String?
    let customAccessibilityLabel: String?
    let onOpen: (() -> Void)?
    @ViewBuilder let label: () -> Label

    @Environment(\.titleDrawer) private var drawer
    @State private var box = ScreenFrameBox()

    public init(
        card: Card,
        anime: AnimeCard? = nil,
        imageURL: String? = nil,
        cornerRadius: CGFloat = PolarRadii.poster,
        initialSeason: Int? = nil,
        initialEpisode: Int? = nil,
        initialVideoId: String? = nil,
        accessibilityLabel: String? = nil,
        onOpen: (() -> Void)? = nil,
        @ViewBuilder label: @escaping () -> Label
    ) {
        self.card = card
        self.anime = anime
        self.imageURL = imageURL
        self.cornerRadius = cornerRadius
        self.initialSeason = initialSeason
        self.initialEpisode = initialEpisode
        self.initialVideoId = initialVideoId
        self.customAccessibilityLabel = accessibilityLabel
        self.onOpen = onOpen
        self.label = label
    }

    public var body: some View {
        Button {
            PolarHaptics.impact(.light, intensity: 0.65)
            onOpen?()
            let artRect = box.artFrame
            let frame = artRect.width > 1 ? artRect : box.frame
            let origin = frame.width > 1 && frame.height > 1
                ? TitleDrawerOrigin(
                    frame: frame,
                    imageURL: imageURL ?? card.poster ?? card.background,
                    cornerRadius: artRect.width > 1 ? (box.artRadius ?? cornerRadius) : cornerRadius,
                    box: box
                )
                : nil
            drawer?.open(
                card: card,
                anime: anime,
                origin: origin,
                initialSeason: initialSeason,
                initialEpisode: initialEpisode,
                initialVideoId: initialVideoId
            )
        } label: {
            label()
                .environment(\.drawerArtBox, box)
                .trackScreenFrame(box)
        }
        .buttonStyle(PosterPressStyle())
        .modifier(OptionalAccessibilityLabelModifier(label: customAccessibilityLabel))
        .opacity(box.hidden ? 0 : 1)
    }
}

private struct OptionalAccessibilityLabelModifier: ViewModifier {
    let label: String?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let label {
            content.accessibilityLabel(label)
        } else {
            content
        }
    }
}
