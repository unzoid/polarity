import CoreImage
import PolarFFI
import SwiftUI
import UIKit

/// Where a view is on the screen, kept without re-rendering it (a row scrolling moves every card in it each
/// frame), and whether the title sheet is standing in for it. Only `hidden` is observed, so hiding the tapped card
/// redraws that one card, not every poster on the page.
@MainActor
@Observable
public final class ScreenFrameBox {
    @ObservationIgnored public var frame: CGRect = .zero
    /// The artwork inside a card (a poster above its caption), when the card marks it with `drawerArt`: the
    /// sheet grows out of and lands back on exactly the picture.
    @ObservationIgnored public var artFrame: CGRect = .zero
    @ObservationIgnored public var artRadius: CGFloat?
    /// The sheet is closing into this card: it's drawn by the sheet's poster meanwhile.
    public var hidden = false
    public init() {}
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

    /// A small, heavily blurred copy: a 72 px-wide thumbnail through a Gaussian blur.
    nonisolated static func soften(_ image: UIImage) -> UIImage? {
        let width: CGFloat = 72
        let scale = width / max(image.size.width, 1)
        let size = CGSize(width: width, height: max(1, (image.size.height * scale).rounded()))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let small = UIGraphicsImageRenderer(size: size, format: format).image { _ in
            image.draw(in: CGRect(origin: .zero, size: size))
        }
        guard let input = CIImage(image: small) else { return nil }
        let blurred = input.clampedToExtent().applyingGaussianBlur(sigma: 3.2).cropped(to: input.extent)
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
    public let cornerRadius: CGFloat
    /// The tapped card, hidden while the sheet lands back on it.
    public let box: ScreenFrameBox?

    @MainActor
    public init(frame: CGRect, imageURL: String?, image: UIImage? = nil, cornerRadius: CGFloat = 10, box: ScreenFrameBox? = nil) {
        self.frame = frame
        self.imageURL = imageURL
        let art = image ?? imageURL.flatMap { ImagePipeline.shared.cachedImageNow(for: $0) }
        self.image = art
        self.softened = SoftenedArt(from: art)
        self.cornerRadius = cornerRadius
        self.box = box
    }
}

public struct TitleDrawerEntry: Identifiable, Equatable, Sendable {
    public let id: UUID
    public let card: Card
    /// AniList's side of an anime opened from the Anime tab: its score, studios, airing and characters.
    public let anime: AnimeCard?

    public init(id: UUID = UUID(), card: Card, anime: AnimeCard? = nil) {
        self.id = id
        self.card = card
        self.anime = anime
    }

    public static func == (a: Self, b: Self) -> Bool { a.id == b.id }
}

/// The title sheet stack (`src/phone/TitleSheet.tsx`): a title, and those opened from its More Like This.
/// The top one shows; the ones under it keep their place for Back.
@MainActor
@Observable
public final class TitleDrawerCoordinator {
    public private(set) var stack: [TitleDrawerEntry] = []
    public private(set) var origin: TitleDrawerOrigin?
    public var isClosing: Bool = false
    /// Bumped by every `open`, so a sheet replaced mid-motion starts its own motion again.
    public private(set) var openCount = 0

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

    /// Opens a fresh sheet growing out of the tapped card.
    public func open(card: Card, anime: AnimeCard? = nil, origin: TitleDrawerOrigin? = nil) {
        Self.dismissKeyboard()
        self.origin?.box?.hidden = false
        isClosing = false
        self.origin = origin
        stack = [TitleDrawerEntry(card: card, anime: anime)]
        openCount += 1
    }

    /// A related title inside the open sheet (More Like This).
    public func push(card: Card, anime: AnimeCard? = nil) {
        Self.dismissKeyboard()
        guard !stack.isEmpty else {
            open(card: card, anime: anime)
            return
        }
        stack.append(TitleDrawerEntry(card: card, anime: anime))
    }

    /// Back to the title under this one, or closes at the first.
    public func pop() {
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
    }

    /// The close has landed: the poster shows again and the stack goes.
    public func finishClose() {
        origin?.box?.hidden = false
        stack.removeAll()
        origin = nil
        isClosing = false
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

private struct DrawerArtMarker: ViewModifier {
    let radius: CGFloat
    @Environment(\.drawerArtBox) private var box

    func body(content: Content) -> some View {
        if let box {
            content.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: {
                box.artFrame = $0
                box.artRadius = radius
            }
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

    /// Notes this view's screen frame into `box` (read when it's tapped).
    func trackScreenFrame(_ box: ScreenFrameBox) -> some View {
        onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { box.frame = $0 }
    }
}

/// A poster's press: it gives a little under the finger, as Netflix's do.
public struct PosterPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduceMotion
    public init() {}
    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.965 : 1)
            .animation(reduceMotion ? nil : .spring(duration: 0.22, bounce: 0), value: configuration.isPressed)
    }
}

/// Any poster or card that opens a title: notes where it is so the sheet grows out of it and closes back into
/// it, and hides while the sheet lands back on it.
public struct TitleDrawerButton<Label: View>: View {
    let card: Card
    let anime: AnimeCard?
    let imageURL: String?
    let cornerRadius: CGFloat
    @ViewBuilder let label: () -> Label

    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarCardStyle) private var cardStyle
    @State private var box = ScreenFrameBox()

    public init(
        card: Card,
        anime: AnimeCard? = nil,
        imageURL: String? = nil,
        cornerRadius: CGFloat = 10,
        @ViewBuilder label: @escaping () -> Label
    ) {
        self.card = card
        self.anime = anime
        self.imageURL = imageURL
        self.cornerRadius = cornerRadius
        self.label = label
    }

    private var accessibilitySummary: String {
        var parts = [card.name]
        if let year = card.releaseInfo, !year.isEmpty {
            parts.append(year)
        }
        if cardStyle.ratingsShown, let rating = card.rating, !rating.isEmpty {
            parts.append("Rated \(rating)")
        }
        return parts.joined(separator: ", ")
    }

    public var body: some View {
        Button {
            PolarHaptics.impact(.light, intensity: 0.65)
            let frame = box.artFrame.width > 1 ? box.artFrame : box.frame
            let origin = frame.width > 1 && frame.height > 1
                ? TitleDrawerOrigin(
                    frame: frame,
                    imageURL: imageURL ?? card.poster ?? card.background,
                    cornerRadius: box.artFrame.width > 1 ? (box.artRadius ?? cornerRadius) : cornerRadius,
                    box: box
                )
                : nil
            drawer?.open(card: card, anime: anime, origin: origin)
        } label: {
            label()
                .environment(\.drawerArtBox, box)
                .trackScreenFrame(box)
        }
        .buttonStyle(PosterPressStyle())
        .accessibilityLabel(accessibilitySummary)
        .opacity(box.hidden ? 0 : 1)
    }
}
