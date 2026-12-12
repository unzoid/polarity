import QuartzCore
import SwiftUI
import UIKit

// MARK: - Coordinate Space & Source Frame Capture

/// Shared named coordinate space constant retained for API compatibility.
/// Source and bin stage frames are captured directly in `.global` screen coordinates so
/// full-window portals align pixel-for-pixel across navigation bars, safe areas, and split views.
public enum PolarTrashCoordinateSpace {
    public static let name = "polarTrashRoot"
}

/// Collects live artwork frames for selectable cards/rows in `.global` coordinates.
public struct PolarTrashFramesPreferenceKey: PreferenceKey {
    public static let defaultValue: [String: CGRect] = [:]

    public static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
        value.merge(nextValue(), uniquingKeysWith: { _, latest in latest })
    }
}

#if os(iOS)
/// Zero-overhead lazy registry mapping active selectable item IDs to weak anchor `UIView`s.
/// Runs zero layout/geometry callbacks during 120Hz scrolling; rects are converted to `.global`
/// window coordinates lazily ONLY when `PolarTrashFrameStore.frames` or `.rect(for:)` is read.
@MainActor
private final class PolarTrashSourceRegistry {
    static let shared = PolarTrashSourceRegistry()

    private struct Entry {
        let token: ObjectIdentifier
        weak var view: UIView?
    }

    private var entriesByID: [String: [Entry]] = [:]

    func register(id: String, view: UIView) {
        let token = ObjectIdentifier(view)
        var list = entriesByID[id] ?? []
        list.removeAll { $0.view == nil || $0.token == token }
        list.append(Entry(token: token, view: view))
        entriesByID[id] = list
    }

    func unregister(id: String, token: ObjectIdentifier) {
        guard var list = entriesByID[id] else { return }
        list.removeAll { $0.view == nil || $0.token == token }
        if list.isEmpty {
            entriesByID.removeValue(forKey: id)
        } else {
            entriesByID[id] = list
        }
    }

    func rect(for id: String) -> CGRect? {
        guard var list = entriesByID[id] else { return nil }
        list.removeAll { $0.view == nil }
        if list.isEmpty {
            entriesByID.removeValue(forKey: id)
            return nil
        }
        entriesByID[id] = list
        return bestRect(in: list)
    }

    func liveFrames() -> [String: CGRect] {
        var result: [String: CGRect] = [:]
        var pruned: [(String, [Entry])] = []
        var emptyKeys: [String] = []
        for (id, list) in entriesByID {
            let liveList = list.filter { $0.view != nil }
            if liveList.isEmpty {
                emptyKeys.append(id)
            } else {
                if liveList.count != list.count {
                    pruned.append((id, liveList))
                }
                if let rect = bestRect(in: liveList) {
                    result[id] = rect
                }
            }
        }
        for (id, liveList) in pruned {
            entriesByID[id] = liveList
        }
        for key in emptyKeys {
            entriesByID.removeValue(forKey: key)
        }
        return result
    }

    private func bestRect(in list: [Entry]) -> CGRect? {
        var fallback: CGRect?
        for entry in list.reversed() {
            guard let view = entry.view,
                  let window = view.window,
                  !view.isHidden,
                  view.bounds.width > 1,
                  view.bounds.height > 1
            else {
                continue
            }

            var hasHiddenAncestor = false
            var current = view.superview
            while let ancestor = current {
                if ancestor.isHidden {
                    hasHiddenAncestor = true
                    break
                }
                if ancestor === window {
                    break
                }
                current = ancestor.superview
            }
            if hasHiddenAncestor { continue }

            let globalRect = view.convert(view.bounds, to: nil)
            guard globalRect.width > 1, globalRect.height > 1 else { continue }
            if globalRect.intersects(window.bounds) {
                return globalRect
            }
            if fallback == nil {
                fallback = globalRect
            }
        }
        return fallback
    }
}

private struct PolarTrashSourceAnchor: UIViewRepresentable {
    let id: String

    final class SourceAnchorView: UIView {
        var registeredID: String?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            guard let registeredID else { return }
            if window != nil {
                PolarTrashSourceRegistry.shared.register(id: registeredID, view: self)
            } else {
                PolarTrashSourceRegistry.shared.unregister(id: registeredID, token: ObjectIdentifier(self))
            }
        }
    }

    func makeUIView(context: Context) -> SourceAnchorView {
        let view = SourceAnchorView(frame: .zero)
        view.backgroundColor = .clear
        view.isOpaque = false
        view.isUserInteractionEnabled = false
        view.registeredID = id
        PolarTrashSourceRegistry.shared.register(id: id, view: view)
        return view
    }

    func updateUIView(_ uiView: SourceAnchorView, context: Context) {
        if uiView.registeredID != id {
            if let oldID = uiView.registeredID {
                PolarTrashSourceRegistry.shared.unregister(id: oldID, token: ObjectIdentifier(uiView))
            }
            uiView.registeredID = id
        }
        if uiView.window != nil {
            PolarTrashSourceRegistry.shared.register(id: id, view: uiView)
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: SourceAnchorView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: .zero)
    }

    static func dismantleUIView(_ uiView: SourceAnchorView, coordinator: ()) {
        if let oldID = uiView.registeredID {
            PolarTrashSourceRegistry.shared.unregister(id: oldID, token: ObjectIdentifier(uiView))
            uiView.registeredID = nil
        }
    }
}
#endif

/// Non-observable frame cache so reading card coordinates triggers zero SwiftUI body invalidations
/// and zero scroll-time layout callbacks at 120Hz.
@MainActor
public final class PolarTrashFrameStore {
    private var storedFrames: [String: CGRect] = [:]

    /// Lazily resolves live `.global` frames for mounted selectable cards on iOS, merged over any
    /// explicitly stored fallback frames.
    public var frames: [String: CGRect] {
        get {
            #if os(iOS)
            let live = PolarTrashSourceRegistry.shared.liveFrames()
            if storedFrames.isEmpty {
                return live
            }
            return storedFrames.merging(live, uniquingKeysWith: { _, latest in latest })
            #else
            return storedFrames
            #endif
        }
        set {
            storedFrames = newValue
        }
    }

    public init() {}

    public func update(_ next: [String: CGRect]) {
        storedFrames = next
    }

    public func rect(for id: String) -> CGRect {
        #if os(iOS)
        if let live = PolarTrashSourceRegistry.shared.rect(for: id) {
            return live
        }
        #endif
        return storedFrames[id] ?? .zero
    }
}

/// Records a selectable card or thumbnail's live `CGRect` in `.global` screen coordinates via a
/// zero-overhead weak `UIView` anchor on iOS (evaluated lazily on trash trigger).
public struct PolarTrashSourceModifier: ViewModifier {
    public let id: String
    public let active: Bool

    public init(id: String, active: Bool = true) {
        self.id = id
        self.active = active
    }

    public func body(content: Content) -> some View {
        if active {
            #if os(iOS)
            content.background(
                PolarTrashSourceAnchor(id: id)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            )
            #else
            content.background {
                GeometryReader { proxy in
                    Color.clear.preference(
                        key: PolarTrashFramesPreferenceKey.self,
                        value: [id: proxy.frame(in: .global)]
                    )
                }
                .allowsHitTesting(false)
            }
            #endif
        } else {
            content
        }
    }
}

/// Matches `.selectable[data-trash-away]` (`trash.css:8-9`):
/// - Flown cards snap immediately to `opacity: 0` (no transition) as their flying clones launch.
/// - Additional selected cards beyond the first 3 fade smoothly (`220ms`) to `opacity: 0`.
public struct PolarTrashItemVisibilityModifier: ViewModifier {
    public let id: String
    public let flownIDs: Set<String>
    public let fadedIDs: Set<String>

    @Environment(\.motionReduced) private var reduceMotion
    @State private var wasFlown = false

    public init(id: String, flownIDs: Set<String>, fadedIDs: Set<String>) {
        self.id = id
        self.flownIDs = flownIDs
        self.fadedIDs = fadedIDs
    }

    public func body(content: Content) -> some View {
        let isFlown = flownIDs.contains(id)
        let isFaded = fadedIDs.contains(id)
        let disableAnim = isFlown || wasFlown || reduceMotion
        content
            .opacity(isFlown || isFaded ? 0 : 1)
            .transaction { tx in
                if disableAnim {
                    tx.animation = nil
                } else {
                    tx.animation = .timingCurve(0.23, 1, 0.32, 1, duration: 0.22)
                }
            }
            .onChange(of: isFlown) { oldValue, newValue in
                if newValue {
                    wasFlown = true
                } else if oldValue {
                    Task { @MainActor in
                        wasFlown = false
                    }
                }
            }
    }
}

public extension View {
    /// Registers this artwork frame as a launch origin for `PolarTrashConfirmOverlay`.
    func polarTrashSource(id: String, active: Bool = true) -> some View {
        modifier(PolarTrashSourceModifier(id: id, active: active))
    }

    /// Hides the source tile while its clone is flying into the trash bin (`data-trash-away`).
    func polarTrashItemVisibility(
        id: String,
        flownIDs: Set<String>,
        fadedIDs: Set<String>
    ) -> some View {
        modifier(PolarTrashItemVisibilityModifier(id: id, flownIDs: flownIDs, fadedIDs: fadedIDs))
    }
}

// MARK: - Selection Visual Micro-Polish (Checkmark Badge + Floating Glass Select Bar)

/// Crisp 24pt circular selection badge matching `.select-check` in `src/styles/trash.css`.
public struct PolarSelectCheckBadge: View {
    public let selected: Bool

    @Environment(\.polarAccent) private var accent
    @Environment(\.polarAccentHex) private var accentHex
    @Environment(\.motionReduced) private var reduceMotion

    public init(selected: Bool) {
        self.selected = selected
    }

    public var body: some View {
        let checkInk = PolarColors.accentForeground(forHex: accentHex)
        ZStack {
            Circle()
                .fill(selected ? accent : Color.black.opacity(0.48))
            Circle()
                .strokeBorder(Color.white.opacity(0.92), lineWidth: 1.5)
            Image(systemName: "checkmark")
                .font(.system(size: 11.5, weight: .bold))
                .foregroundStyle(checkInk)
                .scaleEffect(selected || reduceMotion ? 1.0 : 0.78)
                .opacity(selected ? 1.0 : 0.0)
        }
        .frame(width: 24, height: 24)
        .shadow(color: Color.black.opacity(0.35), radius: 3, x: 0, y: 1)
        .animation(
            reduceMotion ? nil : .timingCurve(0.23, 1, 0.32, 1, duration: 0.18),
            value: selected
        )
        .accessibilityHidden(true)
    }
}

/// Floating bottom glass selection bar (`Back`, `Select All / Deselect All`, `Remove / Delete` with live
/// accent count pill) matching `.select-bar` in `src/styles/trash.css` + `Trash.tsx:198-208`.
public struct PolarTrashSelectBar: View {
    public let selectedCount: Int
    public let allSelected: Bool
    public let hasItems: Bool
    public let verb: String
    public let singularNoun: String
    public let pluralNoun: String
    public let isPaused: Bool
    public let onBack: () -> Void
    public let onToggleAll: () -> Void
    public let onDelete: () -> Void

    @Environment(\.polarAccent) private var accent
    @Environment(\.polarAccentHex) private var accentHex
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.layoutDirection) private var layoutDirection

    public init(
        selectedCount: Int,
        allSelected: Bool,
        hasItems: Bool = true,
        verb: String = L10n.Common.remove,
        singularNoun: String = PolarL10n.string("apple_browse.trashTitleSingular", defaultValue: "title"),
        pluralNoun: String = PolarL10n.string("apple_browse.trashTitlePlural", defaultValue: "titles"),
        isPaused: Bool = false,
        onBack: @escaping () -> Void,
        onToggleAll: @escaping () -> Void,
        onDelete: @escaping () -> Void
    ) {
        self.selectedCount = selectedCount
        self.allSelected = allSelected
        self.hasItems = hasItems
        self.verb = verb
        self.singularNoun = singularNoun
        self.pluralNoun = pluralNoun
        self.isPaused = isPaused
        self.onBack = onBack
        self.onToggleAll = onToggleAll
        self.onDelete = onDelete
    }

    private var activeNoun: String {
        selectedCount == 1 ? singularNoun : pluralNoun
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: 22, style: .continuous)
        let keyShape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        let disabled = selectedCount == 0
        let countInk = PolarColors.accentForeground(forHex: accentHex)
        let badgeOffsetX: CGFloat = layoutDirection == .rightToLeft ? -9 : 9

        HStack(spacing: 6) {
            Button(action: onBack) {
                VStack(spacing: 4) {
                    Image(systemName: "arrow.backward")
                        .font(.system(size: 19, weight: .medium))
                    Text(L10n.Common.back)
                        .font(.polar(13, weight: .medium, relativeTo: .caption))
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
                .foregroundStyle(PolarColors.inkSecondary)
                .padding(.horizontal, 6)
                .padding(.vertical, 8)
                .frame(minWidth: 88, maxWidth: 118, minHeight: 62)
                .background(PolarColors.fill2, in: keyShape)
                .contentShape(keyShape)
            }
            .buttonStyle(PolarPressStyle(scale: 0.95, pressedOpacity: 0.85))
            .accessibilityLabel(PolarL10n.string("apple_browse.exitSelection", defaultValue: "Exit selection"))

            Button(action: onToggleAll) {
                VStack(spacing: 4) {
                    Image(systemName: allSelected ? "checkmark.circle.fill" : "checkmark.circle")
                        .font(.system(size: 19, weight: .medium))
                    Text(
                        allSelected
                            ? PolarL10n.string("apple_browse.deselectAll", defaultValue: "Deselect All")
                            : PolarL10n.string("apple_browse.selectAll", defaultValue: "Select All")
                    )
                        .font(.polar(13, weight: .medium, relativeTo: .caption))
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
                .foregroundStyle(allSelected ? PolarColors.ink : PolarColors.inkSecondary)
                .padding(.horizontal, 6)
                .padding(.vertical, 8)
                .frame(minWidth: 96, maxWidth: 128, minHeight: 62)
                .background(PolarColors.fill2, in: keyShape)
                .contentShape(keyShape)
            }
            .buttonStyle(PolarPressStyle(scale: 0.95, pressedOpacity: 0.85))
            .disabled(!hasItems)
            .opacity(hasItems ? 1 : 0.45)
            .accessibilityLabel(
                allSelected
                    ? PolarL10n.format("apple_browse.a11yDeselectAllItems", defaultValue: "Deselect all %1$@", pluralNoun)
                    : PolarL10n.format("apple_browse.a11ySelectAllItems", defaultValue: "Select all %1$@", pluralNoun)
            )

            Button(action: onDelete) {
                VStack(spacing: 4) {
                    ZStack(alignment: .topTrailing) {
                        Image(systemName: "trash")
                            .font(.system(size: 19, weight: .medium))
                            .frame(width: 24, height: 22)

                        if selectedCount > 0 {
                            Text(PolarL10n.shared.formatNumber(selectedCount))
                                .font(.polar(11, weight: .bold, relativeTo: .caption2).monospacedDigit())
                                .foregroundStyle(countInk)
                                .padding(.horizontal, 5)
                                .frame(minWidth: 17, minHeight: 17)
                                .background(accent, in: Capsule())
                                .overlay(
                                    Capsule()
                                        .strokeBorder(PolarColors.canvas.opacity(0.90), lineWidth: 1.5)
                                )
                                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                                .offset(x: badgeOffsetX, y: -5)
                                .id(selectedCount)
                                .transition(
                                    reduceMotion
                                        ? .identity
                                        : .scale(scale: 0.6).combined(with: .opacity)
                                )
                        }
                    }
                    Text(verb)
                        .font(.polar(13, weight: .medium, relativeTo: .caption))
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
                .foregroundStyle(disabled ? PolarColors.inkTertiary : PolarColors.ink)
                .padding(.horizontal, 6)
                .padding(.vertical, 8)
                .frame(minWidth: 88, maxWidth: 118, minHeight: 62)
                .background(PolarColors.fill2, in: keyShape)
                .contentShape(keyShape)
            }
            .buttonStyle(PolarPressStyle(scale: 0.95, pressedOpacity: 0.85))
            .disabled(disabled)
            .opacity(disabled ? 0.45 : 1)
            .accessibilityLabel(
                PolarL10n.format(
                    "apple_browse.a11yTrashActionCount",
                    defaultValue: "%1$@ %2$lld %3$@",
                    verb,
                    Int64(selectedCount),
                    activeNoun
                )
            )
        }
        .padding(6)
        .polarGlass(in: shape)
        .shadow(color: Color.black.opacity(0.22), radius: 14, x: 0, y: 6)
        .opacity(isPaused ? 0 : 1)
        .offset(y: isPaused && !reduceMotion ? 8 : 0)
        .allowsHitTesting(!isPaused)
        .animation(
            reduceMotion ? PolarMotion.reduced : .timingCurve(0.23, 1, 0.32, 1, duration: 0.16),
            value: isPaused
        )
        .animation(
            reduceMotion ? nil : .spring(duration: 0.28, bounce: 0.36),
            value: selectedCount
        )
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }
}

// MARK: - Payload & Confirmation Request

/// Descriptor of a card/mosaic that launches from `sourceRect` into the 3D frosted glass trash bin.
public struct PolarTrashCardPayload: Identifiable, Hashable, Sendable {
    public let id: String
    public let title: String
    /// 0 URLs renders an editorial fallback tile; 1 URL renders a poster/still; 2–4 URLs renders a 2×2 playlist mosaic.
    public let posterURLs: [String]
    /// Captured artwork frame in `.global` screen coordinates.
    public let sourceRect: CGRect
    /// Visual corner radius of the source artwork.
    public let cornerRadius: CGFloat
    /// Aspect ratio (`width / height`) used if `sourceRect` is empty (e.g., scrolled offscreen).
    public let fallbackAspectRatio: CGFloat
    /// SF Symbol shown if `posterURLs` is empty.
    public let placeholderIcon: String
    /// True for 2×2 playlist cover collages so empty playlists render the 4-cell placeholder mosaic.
    public let isPlaylistMosaic: Bool

    public init(
        id: String,
        title: String,
        posterURLs: [String],
        sourceRect: CGRect,
        cornerRadius: CGFloat = PolarRadii.poster,
        fallbackAspectRatio: CGFloat = 2.0 / 3.0,
        placeholderIcon: String = "film",
        isPlaylistMosaic: Bool = false
    ) {
        self.id = id
        self.title = title
        self.posterURLs = posterURLs.filter { !$0.isEmpty }
        self.sourceRect = sourceRect
        self.cornerRadius = cornerRadius
        self.fallbackAspectRatio = fallbackAspectRatio
        self.placeholderIcon = placeholderIcon
        self.isPlaylistMosaic = isPlaylistMosaic
    }

    public func hash(into hasher: inout Hasher) {
        hasher.combine(id)
        hasher.combine(title)
        hasher.combine(posterURLs)
        hasher.combine(sourceRect.origin.x)
        hasher.combine(sourceRect.origin.y)
        hasher.combine(sourceRect.size.width)
        hasher.combine(sourceRect.size.height)
        hasher.combine(cornerRadius)
        hasher.combine(fallbackAspectRatio)
        hasher.combine(placeholderIcon)
        hasher.combine(isPlaylistMosaic)
    }

    /// Selects up to 3 payloads to fly into the bin, prioritizing items currently visible on screen
    /// so the parabolic launch arc visibly lifts cards from the user's viewport.
    public static func selectFlownCards(from all: [PolarTrashCardPayload], maxCount: Int = 3) -> [PolarTrashCardPayload] {
        guard all.count > maxCount else { return all }
        let visible = all.filter { $0.sourceRect.width > 4 && $0.sourceRect.height > 4 && $0.sourceRect.maxY > 0 }
        if visible.count >= maxCount {
            return Array(visible.prefix(maxCount))
        }
        var chosen = visible
        let chosenIDs = Set(chosen.map(\.id))
        for item in all where !chosenIDs.contains(item.id) {
            chosen.append(item)
            if chosen.count == maxCount { break }
        }
        return chosen
    }
}

/// Request object driving `.polarTrashPresenter(request:)`.
public struct PolarTrashConfirmationRequest: Identifiable {
    public let id: UUID
    public let cards: [PolarTrashCardPayload]
    public let title: String
    public let body: String
    public let note: String?
    public let actionTitle: String
    public let onConfirm: @MainActor () -> Void
    public let onFinished: @MainActor (_ confirmed: Bool) -> Void

    public init(
        id: UUID = UUID(),
        cards: [PolarTrashCardPayload],
        title: String,
        body: String,
        note: String? = nil,
        actionTitle: String,
        onConfirm: @escaping @MainActor () -> Void,
        onFinished: @escaping @MainActor (_ confirmed: Bool) -> Void
    ) {
        self.id = id
        self.cards = Array(cards.prefix(3))
        self.title = title
        self.body = body
        self.note = note
        self.actionTitle = actionTitle
        self.onConfirm = onConfirm
        self.onFinished = onFinished
    }
}

// MARK: - 3D Frosted Glass Trash Bin Geometry & Palette

private enum PolarTrashBinGeometry {
    static let viewBox = CGSize(width: 176, height: 196)
    static let rimY: CGFloat = 14
    static let floorY: CGFloat = 182
    static let cardWidth: CGFloat = 104
    static let aboveRimFraction: CGFloat = 0.44

    // Exact SVG paths from `src/components/library/Trash.tsx:398-431`
    nonisolated(unsafe) static let frontBodyCGPath: CGPath = PolarSVGPath.cgPath(
        from: "M2 14 A86 12 0 0 0 174 14 L159.6 166 C158.8 177 152.5 182.6 142 184 Q88 191 34 184 C23.5 182.6 17.2 177 16.4 166 Z"
    )
    nonisolated(unsafe) static let backRimCGPath: CGPath = PolarSVGPath.cgPath(
        from: "M2 14 A86 12 0 0 1 174 14"
    )
    nonisolated(unsafe) static let frontRimCGPath: CGPath = PolarSVGPath.cgPath(
        from: "M2 14 A86 12 0 0 0 174 14"
    )
    nonisolated(unsafe) static let underLipCGPath: CGPath = PolarSVGPath.cgPath(
        from: "M3.5 16.6 A84.5 11.4 0 0 0 172.5 16.6"
    )
}

/// Exact SVG front wall silhouette of Polarity's 3D frosted glass trash bin (`176×196` viewBox).
public struct PolarTrashBinFrontShape: Shape {
    public init() {}

    public func path(in rect: CGRect) -> Path {
        PolarSVGPath.path(
            from: PolarTrashBinGeometry.frontBodyCGPath,
            in: rect,
            viewBox: PolarTrashBinGeometry.viewBox
        )
    }
}

private struct PolarTrashArcShape: Shape {
    enum Kind: Sendable {
        case backRim
        case frontRim
        case underLip
    }

    let kind: Kind

    func path(in rect: CGRect) -> Path {
        let raw: CGPath = switch kind {
        case .backRim: PolarTrashBinGeometry.backRimCGPath
        case .frontRim: PolarTrashBinGeometry.frontRimCGPath
        case .underLip: PolarTrashBinGeometry.underLipCGPath
        }
        return PolarSVGPath.path(from: raw, in: rect, viewBox: PolarTrashBinGeometry.viewBox)
    }
}

/// Clips sinking cards strictly inside the frosted glass bin cylinder during confirm while keeping
/// the area above the rim open and preserving stable SwiftUI view identity when disabled.
private struct PolarTrashBinSinkClipShape: Shape {
    let enabled: Bool
    let stageRect: CGRect
    let binScale: CGSize

    func path(in rect: CGRect) -> Path {
        guard enabled, stageRect.width > 1, stageRect.height > 1 else {
            return Path(rect.insetBy(dx: -500, dy: -500))
        }

        let sx = stageRect.width / PolarTrashBinGeometry.viewBox.width
        let sy = stageRect.height / PolarTrashBinGeometry.viewBox.height
        let anchorX = stageRect.midX
        let anchorY = stageRect.maxY

        func pt(_ vx: CGFloat, _ vy: CGFloat) -> CGPoint {
            let ux = stageRect.minX + vx * sx
            let uy = stageRect.minY + vy * sy
            return CGPoint(
                x: anchorX + (ux - anchorX) * binScale.width,
                y: anchorY + (uy - anchorY) * binScale.height
            )
        }

        let rimRight = pt(174, 14)
        let rimLeft = pt(2, 14)
        let topY = min(-400, rect.minY - 400)
        let leftEdge = min(-300, rect.minX - 300)
        let rightEdge = max(rect.maxX + 300, stageRect.maxX + 300)

        var path = Path()
        path.move(to: CGPoint(x: leftEdge, y: topY))
        path.addLine(to: CGPoint(x: rightEdge, y: topY))
        path.addLine(to: CGPoint(x: rightEdge, y: rimRight.y))
        path.addLine(to: rimRight)
        path.addLine(to: pt(159.6, 166))
        path.addCurve(
            to: pt(142, 184),
            control1: pt(158.8, 177),
            control2: pt(152.5, 182.6)
        )
        path.addQuadCurve(
            to: pt(34, 184),
            control: pt(88, 190)
        )
        path.addCurve(
            to: pt(16.4, 166),
            control1: pt(23.5, 182.6),
            control2: pt(17.2, 177)
        )
        path.addLine(to: rimLeft)
        path.addLine(to: CGPoint(x: leftEdge, y: rimLeft.y))
        path.closeSubpath()
        return path
    }
}

private struct PolarTrashBinPalette {
    let body: Color
    let light: Color
    let clear: Color
    let side: Color
    let underLip: Color
    let foot: Color
    let edge: Color
    let lip: Color
    let inFar: Color
    let inNear: Color
    let floor: Color

    static func resolved(for scheme: ColorScheme) -> PolarTrashBinPalette {
        if scheme == .light {
            return PolarTrashBinPalette(
                body: Color(red: 1, green: 1, blue: 1, opacity: 0.72),
                light: Color(red: 1, green: 1, blue: 1, opacity: 0.85),
                clear: Color(red: 1, green: 1, blue: 1, opacity: 0),
                side: Color(red: 150 / 255, green: 160 / 255, blue: 180 / 255, opacity: 0.30),
                underLip: Color(red: 130 / 255, green: 140 / 255, blue: 160 / 255, opacity: 0.22),
                foot: Color(red: 150 / 255, green: 160 / 255, blue: 180 / 255, opacity: 0.20),
                edge: Color(red: 140 / 255, green: 150 / 255, blue: 170 / 255, opacity: 0.18),
                lip: Color.white,
                inFar: Color(red: 150 / 255, green: 160 / 255, blue: 178 / 255, opacity: 0.55),
                inNear: Color(red: 222 / 255, green: 226 / 255, blue: 234 / 255, opacity: 0.60),
                floor: Color(red: 70 / 255, green: 80 / 255, blue: 100 / 255, opacity: 0.28)
            )
        }
        return PolarTrashBinPalette(
            body: Color(red: 228 / 255, green: 232 / 255, blue: 242 / 255, opacity: 0.14),
            light: Color(red: 1, green: 1, blue: 1, opacity: 0.16),
            clear: Color(red: 1, green: 1, blue: 1, opacity: 0),
            side: Color(red: 0, green: 0, blue: 0, opacity: 0.26),
            underLip: Color(red: 0, green: 0, blue: 0, opacity: 0.30),
            foot: Color(red: 0, green: 0, blue: 0, opacity: 0.22),
            edge: Color(red: 1, green: 1, blue: 1, opacity: 0.12),
            lip: Color(red: 1, green: 1, blue: 1, opacity: 0.62),
            inFar: Color(red: 1, green: 1, blue: 1, opacity: 0.04),
            inNear: Color(red: 1, green: 1, blue: 1, opacity: 0.13),
            floor: Color(red: 0, green: 0, blue: 0, opacity: 0.70)
        )
    }
}

/// Layer 1 (`zIndex: 2`): Soft elliptical floor shadow, interior mouth gradient oval, and back rim arc.
public struct PolarTrashBinBackLayer: View {
    @Environment(\.colorScheme) private var colorScheme
    private let binSize: CGSize

    public init() {
        self.binSize = PolarTrashBinGeometry.viewBox
    }

    init(size: CGSize) {
        self.binSize = size
    }

    public var body: some View {
        let palette = PolarTrashBinPalette.resolved(for: colorScheme)
        GeometryReader { geo in
            let sx = geo.size.width / PolarTrashBinGeometry.viewBox.width
            let sy = geo.size.height / PolarTrashBinGeometry.viewBox.height

            ZStack {
                Ellipse()
                    .fill(palette.floor)
                    .frame(width: 124 * sx, height: 10 * sy)
                    .blur(radius: 6 * sx)
                    .position(x: 88 * sx, y: 189 * sy)

                Ellipse()
                    .fill(
                        LinearGradient(
                            colors: [palette.inFar, palette.inNear],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    )
                    .frame(width: 172 * sx, height: 24 * sy)
                    .position(x: 88 * sx, y: 14 * sy)

                PolarTrashArcShape(kind: .backRim)
                    .stroke(palette.lip, lineWidth: 2.25 * sx)
            }
        }
        .frame(width: binSize.width, height: binSize.height)
    }
}

/// Layer 3 (`zIndex: 4`): Translucent frosted glass front wall sitting ABOVE the cards layer so the
/// bottom half of the fanned cards visibly sits inside and behind frosted glass.
public struct PolarTrashBinFrontLayer: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    private let binSize: CGSize

    public init() {
        self.binSize = PolarTrashBinGeometry.viewBox
    }

    init(size: CGSize) {
        self.binSize = size
    }

    public var body: some View {
        let palette = PolarTrashBinPalette.resolved(for: colorScheme)
        let frontShape = PolarTrashBinFrontShape()

        GeometryReader { geo in
            let sx = geo.size.width / PolarTrashBinGeometry.viewBox.width

            ZStack {
                ZStack {
                    if reduceTransparency {
                        frontShape.fill(PolarColors.surfaceElevated.opacity(0.90))
                    } else {
                        frontShape.fill(.ultraThinMaterial)
                    }

                    frontShape.fill(palette.body)

                    frontShape.fill(
                        LinearGradient(
                            stops: [
                                .init(color: palette.side, location: 0.00),
                                .init(color: palette.clear, location: 0.16),
                                .init(color: palette.light, location: 0.38),
                                .init(color: palette.clear, location: 0.62),
                                .init(color: palette.clear, location: 0.86),
                                .init(color: palette.side, location: 1.00),
                            ],
                            startPoint: UnitPoint(x: 2.0 / 176.0, y: 0.5),
                            endPoint: UnitPoint(x: 174.0 / 176.0, y: 0.5)
                        )
                    )

                    frontShape.fill(
                        LinearGradient(
                            stops: [
                                .init(color: palette.underLip, location: 0.00),
                                .init(color: palette.clear, location: 0.09),
                                .init(color: palette.clear, location: 0.72),
                                .init(color: palette.foot, location: 1.00),
                            ],
                            startPoint: UnitPoint(x: 0.5, y: 14.0 / 196.0),
                            endPoint: UnitPoint(x: 0.5, y: 187.5 / 196.0)
                        )
                    )

                    frontShape.stroke(palette.edge, lineWidth: 1.0 * sx)

                    PolarTrashArcShape(kind: .underLip)
                        .stroke(palette.underLip, lineWidth: 2.0 * sx)
                }
                .clipShape(frontShape)

                PolarTrashArcShape(kind: .frontRim)
                    .stroke(
                        palette.lip,
                        style: StrokeStyle(lineWidth: 2.75 * sx, lineCap: .round)
                    )
            }
        }
        .frame(width: binSize.width, height: binSize.height)
    }
}

/// Standalone 3D frosted glass trash bin stage (`176×196`) sandwiching custom content between back and front walls.
public struct PolarTrashBinStage<Content: View>: View {
    @ViewBuilder private let content: () -> Content

    public init(@ViewBuilder content: @escaping () -> Content) {
        self.content = content
    }

    public var body: some View {
        ZStack {
            PolarTrashBinBackLayer()
                .zIndex(2)
            content()
                .zIndex(3)
            PolarTrashBinFrontLayer()
                .zIndex(4)
        }
        .frame(width: PolarTrashBinGeometry.viewBox.width, height: PolarTrashBinGeometry.viewBox.height)
    }
}

public extension PolarTrashBinStage where Content == EmptyView {
    init() {
        self.content = { EmptyView() }
    }
}

// MARK: - Flying Card Artwork Renderer

private struct PolarTrashFlyingCardView: View {
    let payload: PolarTrashCardPayload
    let size: CGSize
    let cornerRadius: CGFloat
    let badgeOpacity: Double
    let shadowOpacity: Double

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let urls = Array(payload.posterURLs.prefix(4))
        let gap: CGFloat = 1
        let halfW = max(1, (size.width - gap) / 2)
        let halfH = max(1, (size.height - gap) / 2)

        ZStack(alignment: .topTrailing) {
            Group {
                if urls.isEmpty {
                    emptyArtwork(gap: gap)
                } else if urls.count == 1 {
                    PolarImage(url: urls[0], maxPixelSize: 420)
                        .frame(width: size.width, height: size.height)
                        .clipped()
                } else if urls.count == 2 {
                    HStack(spacing: gap) {
                        PolarImage(url: urls[0], maxPixelSize: 280)
                            .frame(width: halfW, height: size.height)
                            .clipped()
                        PolarImage(url: urls[1], maxPixelSize: 280)
                            .frame(width: halfW, height: size.height)
                            .clipped()
                    }
                } else if urls.count == 3 {
                    HStack(spacing: gap) {
                        PolarImage(url: urls[0], maxPixelSize: 280)
                            .frame(width: halfW, height: size.height)
                            .clipped()
                        VStack(spacing: gap) {
                            PolarImage(url: urls[1], maxPixelSize: 240)
                                .frame(width: halfW, height: halfH)
                                .clipped()
                            PolarImage(url: urls[2], maxPixelSize: 240)
                                .frame(width: halfW, height: halfH)
                                .clipped()
                        }
                    }
                } else {
                    VStack(spacing: gap) {
                        HStack(spacing: gap) {
                            PolarImage(url: urls[0], maxPixelSize: 240)
                                .frame(width: halfW, height: halfH)
                                .clipped()
                            PolarImage(url: urls[1], maxPixelSize: 240)
                                .frame(width: halfW, height: halfH)
                                .clipped()
                        }
                        HStack(spacing: gap) {
                            PolarImage(url: urls[2], maxPixelSize: 240)
                                .frame(width: halfW, height: halfH)
                                .clipped()
                            PolarImage(url: urls[3], maxPixelSize: 240)
                                .frame(width: halfW, height: halfH)
                                .clipped()
                        }
                    }
                }
            }
            .frame(width: size.width, height: size.height)
            .clipShape(shape)
            .overlay(shape.strokeBorder(PolarColors.hairline, lineWidth: 0.75))

            PolarSelectCheckBadge(selected: true)
                .scaleEffect(0.86)
                .padding(6)
                .opacity(badgeOpacity)
        }
        .frame(width: size.width, height: size.height)
        .shadow(color: Color.black.opacity(0.25 * shadowOpacity), radius: 1.5, x: 0, y: 1)
        .shadow(color: Color.black.opacity(0.30 * shadowOpacity), radius: 12, x: 0, y: 10)
    }

    private func emptyArtwork(gap: CGFloat) -> some View {
        ZStack {
            LinearGradient(
                colors: [PolarColors.surfaceElevated, PolarColors.surface],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )
            if payload.isPlaylistMosaic {
                VStack(spacing: gap) {
                    HStack(spacing: gap) {
                        PolarColors.fill1
                        PolarColors.fill2
                    }
                    HStack(spacing: gap) {
                        PolarColors.fill2
                        PolarColors.fill1
                    }
                }
            }
            VStack(spacing: 6) {
                Image(systemName: payload.placeholderIcon)
                    .font(.system(size: min(size.width, size.height) * 0.28, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                if !payload.title.isEmpty {
                    Text(payload.title)
                        .font(.polar(11, weight: .semibold, relativeTo: .caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .multilineTextAlignment(.center)
                        .lineLimit(2)
                        .padding(.horizontal, 8)
                }
            }
        }
    }
}

// MARK: - Analytical Physics & Easing (`Trash.tsx:241-365`)

private enum PolarTrashPhysics {
    struct FanSlot: Sendable {
        let dx: CGFloat
        let dy: CGFloat
        let angleDegrees: Double
    }

    // Exact fan slots from `Trash.tsx:241`: front-most card is index 0, painted on top.
    static let fan: [FanSlot] = [
        FanSlot(dx: -2, dy: 0, angleDegrees: -2.5),
        FanSlot(dx: 26, dy: -10, angleDegrees: 8.0),
        FanSlot(dx: -26, dy: -5, angleDegrees: -9.0),
    ]

    static let flyOmega: Double = 15.0
    static let flyDuration: Double = 0.620
    static let flyDelays: [Double] = [0.0, 0.040, 0.070]
    static let sinkDuration: Double = 0.400
    static let sinkDelays: [Double] = [0.070, 0.035, 0.0]
    static let cancelCardDuration: Double = 0.380
    static let cancelBadgeFadeFraction: Double = 0.55
    static let cancelChromeDuration: Double = 0.340
    static let squishDelay: Double = 0.300
    static let squishDuration: Double = 0.420
    static let confirmCommitAt: Double = 0.540
    static let exitAt: Double = 0.560
    static let exitDuration: Double = 0.300
    static let finalFrameBufferMs: Int = 20
    static let quietFadeDuration: Double = 0.150
    static let quietCardInDuration: Double = 0.200
    static let quietCardSinkDuration: Double = 0.160
    static let quietExitAt: Double = 0.180

    private static let springEndValue: Double = {
        let u = flyOmega * flyDuration
        return 1.0 - (1.0 + u) * exp(-u)
    }()

    /// Critically-damped spring `p(t) = 1 - (1 + ωt)e^(-ωt)` (`ω = 15`), normalized cleanly at `620ms`.
    static func flySpring(_ elapsedSeconds: Double) -> Double {
        if elapsedSeconds <= 0 { return 0 }
        if elapsedSeconds >= flyDuration { return 1 }
        let u = flyOmega * elapsedSeconds
        let raw = 1.0 - (1.0 + u) * exp(-u)
        return min(1.0, max(0.0, raw / springEndValue))
    }

    /// Evaluates a CSS `cubic-bezier(x1, y1, x2, y2)` easing curve at normalized time `t ∈ [0, 1]`.
    static func cubicBezier(x1: Double, y1: Double, x2: Double, y2: Double, t rawT: Double) -> Double {
        let t = min(1.0, max(0.0, rawT))
        if t <= 0 { return 0 }
        if t >= 1 { return 1 }

        let cx = 3.0 * x1
        let bx = 3.0 * (x2 - x1) - cx
        let ax = 1.0 - cx - bx

        let cy = 3.0 * y1
        let by = 3.0 * (y2 - y1) - cy
        let ay = 1.0 - cy - by

        func sampleX(_ u: Double) -> Double { ((ax * u + bx) * u + cx) * u }
        func sampleY(_ u: Double) -> Double { ((ay * u + by) * u + cy) * u }
        func derivX(_ u: Double) -> Double { (3.0 * ax * u + 2.0 * bx) * u + cx }

        var u = t
        for _ in 0..<6 {
            let err = sampleX(u) - t
            if abs(err) < 1e-6 { return sampleY(u) }
            let d = derivX(u)
            if abs(d) < 1e-6 { break }
            u = min(1.0, max(0.0, u - err / d))
        }

        var lo = 0.0
        var hi = 1.0
        u = t
        for _ in 0..<10 {
            let x = sampleX(u)
            if abs(x - t) < 1e-6 { break }
            if x < t { lo = u } else { hi = u }
            u = 0.5 * (lo + hi)
        }
        return sampleY(u)
    }

    static func easeOut(_ t: Double) -> Double {
        cubicBezier(x1: 0.23, y1: 1.0, x2: 0.32, y2: 1.0, t: t)
    }

    static func cancelCardEase(_ t: Double) -> Double {
        cubicBezier(x1: 0.32, y1: 0.72, x2: 0.0, y2: 1.0, t: t)
    }

    static func leaveEase(_ t: Double) -> Double {
        cubicBezier(x1: 0.4, y1: 0.0, x2: 0.2, y2: 1.0, t: t)
    }

    static func sinkEase(_ t: Double) -> Double {
        cubicBezier(x1: 0.5, y1: 0.0, x2: 0.75, y2: 0.0, t: t)
    }

    static func cssEaseOut(_ t: Double) -> Double {
        cubicBezier(x1: 0.0, y1: 0.0, x2: 0.58, y2: 1.0, t: t)
    }

    /// Juicy bin landing squish (`Trash.tsx:361`):
    /// `none → scale(1.035, 0.955) @ 0.30 → scale(0.99, 1.01) @ 0.65 → none @ 1.0`.
    static func binSquishScale(confirmElapsed: Double) -> CGSize {
        let local = confirmElapsed - squishDelay
        guard local > 0, local < squishDuration else { return CGSize(width: 1, height: 1) }
        let u = cssEaseOut(local / squishDuration)
        let sx: CGFloat
        let sy: CGFloat
        if u <= 0.30 {
            let p = u / 0.30
            sx = lerp(1.0, 1.035, p)
            sy = lerp(1.0, 0.955, p)
        } else if u <= 0.65 {
            let p = (u - 0.30) / 0.35
            sx = lerp(1.035, 0.99, p)
            sy = lerp(0.955, 1.01, p)
        } else {
            let p = (u - 0.65) / 0.35
            sx = lerp(0.99, 1.0, p)
            sy = lerp(1.01, 1.0, p)
        }
        return CGSize(width: sx, height: sy)
    }

    static func lerp(_ a: CGFloat, _ b: CGFloat, _ t: Double) -> CGFloat {
        a + (b - a) * CGFloat(t)
    }

    static func lerp(_ a: Double, _ b: Double, _ t: Double) -> Double {
        a + (b - a) * t
    }
}

// MARK: - Trash Confirmation Overlay (`TrashConfirm` in `Trash.tsx`)

/// Full-screen trash-throw confirmation experience porting `src/components/library/Trash.tsx` + `trash.css`:
/// - Up to 3 selected cards launch along a parabolic critically-damped spring arc from their exact on-screen
///   `.global` frames into a 3-layer 3D frosted glass trash bin (back -> cards -> translucent frosted front wall).
/// - Cancel snapshots every card's exact mid-flight pose and glides it pixel-for-pixel back to its `.global`
///   source rect while dissolving chrome, scrim, badge, and bin in sync.
/// - Confirm clips the sinking cards strictly inside the frosted glass bin cylinder, triggers the bottom-anchored
///   squish bounce + haptics, commits `onConfirm()` behind the solid scrim, and fades out smoothly.
public struct PolarTrashConfirmOverlay: View {
    public let cards: [PolarTrashCardPayload]
    public let title: String
    public let bodyText: String
    public let note: String?
    public let actionTitle: String
    public let usesGlobalCoordinates: Bool
    public let initialSafeAreaInsets: EdgeInsets
    public let onConfirm: @MainActor () -> Void
    public let onFinished: @MainActor (_ confirmed: Bool) -> Void

    @Environment(\.motionReduced) private var reduceMotion

    @State private var phase: Phase = .open
    @State private var openStartTime: CFTimeInterval?
    @State private var openSettled = false
    @State private var phaseStartTime: CFTimeInterval = 0
    @State private var stageGlobalRect: CGRect = .zero
    @State private var safeAreaInsets: EdgeInsets
    @State private var layoutBox = LayoutMetricsBox()
    @State private var frozenCards: [Int: CardPose] = [:]
    @State private var frozenChrome = ChromeState.hidden
    @State private var settleTask: Task<Void, Never>?
    @State private var phaseTask: Task<Void, Never>?
    @State private var hasCompleted = false

    @MainActor
    private final class LayoutMetricsBox {
        var overlayGlobalFrame: CGRect = .zero
        var stageGlobalRect: CGRect = .zero
    }

    private enum Phase {
        case open
        case cancelling
        case confirming
    }

    private struct CardPose {
        var center: CGPoint
        var size: CGSize
        var angle: Double
        var opacity: Double
        var badgeOpacity: Double
        var shadowOpacity: Double
    }

    private struct ChromeElementState {
        var opacity: Double
        var offsetY: CGFloat
        var blur: CGFloat
    }

    private struct ChromeState {
        var scrimOpacity: Double
        var head: ChromeElementState
        var actions: ChromeElementState
        var note: ChromeElementState
        var binOpacity: Double
        var binScale: CGSize

        static let hidden = ChromeState(
            scrimOpacity: 0,
            head: ChromeElementState(opacity: 0, offsetY: 10, blur: 8),
            actions: ChromeElementState(opacity: 0, offsetY: 10, blur: 8),
            note: ChromeElementState(opacity: 0, offsetY: 10, blur: 8),
            binOpacity: 0,
            binScale: CGSize(width: 0.9, height: 0.9)
        )
    }

    private struct CardMetrics {
        let homeCenter: CGPoint
        let homeSize: CGSize
        let restCenter: CGPoint
        let restTop: CGFloat
        let cardSize: CGSize
        let cornerRadius: CGFloat
        let restAngle: Double
        let hasValidSource: Bool
    }

    public init(
        cards: [PolarTrashCardPayload],
        title: String,
        body: String,
        note: String? = nil,
        actionTitle: String,
        usesGlobalCoordinates: Bool = true,
        initialSafeAreaInsets: EdgeInsets = EdgeInsets(),
        onConfirm: @escaping @MainActor () -> Void,
        onFinished: @escaping @MainActor (_ confirmed: Bool) -> Void
    ) {
        self.cards = Array(cards.prefix(3))
        self.title = title
        self.bodyText = body
        self.note = note
        self.actionTitle = actionTitle
        self.usesGlobalCoordinates = usesGlobalCoordinates
        self.initialSafeAreaInsets = initialSafeAreaInsets
        self.onConfirm = onConfirm
        self.onFinished = onFinished
        _safeAreaInsets = State(initialValue: initialSafeAreaInsets)
    }

    private var quiet: Bool {
        reduceMotion
    }

    public var body: some View {
        ZStack {
            // Invisible safe-area reader inside the safe area bounds so rotation/split-view updates cleanly.
            Color.clear
                .allowsHitTesting(false)
                .onGeometryChange(for: EdgeInsets.self) { proxy in
                    proxy.safeAreaInsets
                } action: { insets in
                    safeAreaInsets = insets
                }

            GeometryReader { fullGeo in
                let overlayGlobalFrame = fullGeo.frame(in: .global)
                let containerSize = fullGeo.size
                let isCompactHeight = containerSize.height <= 680
                let isPhoneLandscape = containerSize.height < 500 && containerSize.width > containerSize.height
                let localStageRect = resolveLocalStageRect(
                    stageGlobal: stageGlobalRect,
                    overlayGlobal: overlayGlobalFrame
                )

                TimelineView(.animation(paused: shouldPauseTimeline)) { timeline in
                    let _ = timeline.date
                    let now = CACurrentMediaTime()
                    let chrome = evaluateChrome(at: now)
                    let binCenter = CGPoint(x: localStageRect.midX, y: localStageRect.midY)
                    let binReady = localStageRect.width > 1 && openStartTime != nil
                    let isConfirmDismissed = phase == .confirming && isConfirmExitComplete(at: now)

                    ZStack {
                        // Layer 0: Scrim (`--bg @ 92%`)
                        PolarColors.canvas
                            .opacity(0.92 * chrome.scrimOpacity)
                            .ignoresSafeArea()
                            .zIndex(0)

                        // Layer 1: Sheet header, bin stage spacer, action buttons, bottom note
                        sheetContent(
                            chrome: chrome,
                            isCompactHeight: isCompactHeight,
                            isPhoneLandscape: isPhoneLandscape,
                            containerSize: containerSize
                        )
                        .zIndex(1)

                        // Layer 2: Back of 3D trash bin (floor shadow, interior mouth oval, back rim)
                        if binReady {
                            PolarTrashBinBackLayer(size: localStageRect.size)
                                .scaleEffect(chrome.binScale, anchor: .bottom)
                                .opacity(chrome.binOpacity)
                                .position(binCenter)
                                .allowsHitTesting(false)
                                .zIndex(2)
                        }

                        // Layer 3: Up to 3 flying cards (painted back-to-front so index 0 sits in front)
                        if binReady {
                            ZStack {
                                ForEach(Array(cards.enumerated().reversed()), id: \.element.id) { idx, payload in
                                    let metrics = computeMetrics(
                                        for: payload,
                                        index: idx,
                                        localStageRect: localStageRect,
                                        overlayGlobalFrame: overlayGlobalFrame
                                    )
                                    let pose = evaluateCardPose(
                                        index: idx,
                                        metrics: metrics,
                                        localStageRect: localStageRect,
                                        at: now
                                    )
                                    let scaleX = max(0.01, pose.size.width / max(1, metrics.cardSize.width))
                                    let scaleY = max(0.01, pose.size.height / max(1, metrics.cardSize.height))
                                    PolarTrashFlyingCardView(
                                        payload: payload,
                                        size: metrics.cardSize,
                                        cornerRadius: metrics.cornerRadius,
                                        badgeOpacity: pose.badgeOpacity,
                                        shadowOpacity: pose.shadowOpacity
                                    )
                                    .scaleEffect(x: scaleX, y: scaleY)
                                    .rotationEffect(.degrees(pose.angle))
                                    .opacity(pose.opacity)
                                    .position(pose.center)
                                }
                            }
                            .frame(width: containerSize.width, height: containerSize.height)
                            .clipShape(
                                PolarTrashBinSinkClipShape(
                                    enabled: phase == .confirming,
                                    stageRect: localStageRect,
                                    binScale: chrome.binScale
                                )
                            )
                            .allowsHitTesting(false)
                            .zIndex(3)
                        }

                        // Layer 4: Frosted translucent front glass wall sitting ABOVE the cards
                        if binReady {
                            PolarTrashBinFrontLayer(size: localStageRect.size)
                                .scaleEffect(chrome.binScale, anchor: .bottom)
                                .opacity(chrome.binOpacity)
                                .position(binCenter)
                                .allowsHitTesting(false)
                                .zIndex(4)
                        }
                    }
                    .frame(width: containerSize.width, height: containerSize.height)
                    .opacity(isConfirmDismissed ? 0 : 1)
                }
                .onGeometryChange(for: CGRect.self) { proxy in
                    proxy.frame(in: .global)
                } action: { frame in
                    layoutBox.overlayGlobalFrame = frame
                }
            }
            .ignoresSafeArea()
        }
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) {
            triggerCancel()
        }
        #if os(iOS)
        .onKeyPress(.escape) {
            triggerCancel()
            return .handled
        }
        #endif
        .onAppear {
            #if os(iOS)
            PolarHaptics.prepareImpact(.medium)
            PolarHaptics.prepareNotification()
            #endif
        }
        .onDisappear {
            settleTask?.cancel()
            settleTask = nil
            phaseTask?.cancel()
            phaseTask = nil
            #if os(iOS)
            PolarHaptics.endGesture()
            #endif
        }
    }

    private var shouldPauseTimeline: Bool {
        phase == .open && openSettled
    }

    private func resolveLocalStageRect(stageGlobal: CGRect, overlayGlobal: CGRect) -> CGRect {
        guard stageGlobal.width > 1, stageGlobal.height > 1 else { return .zero }
        return stageGlobal.offsetBy(dx: -overlayGlobal.minX, dy: -overlayGlobal.minY)
    }

    private func isConfirmExitComplete(at now: CFTimeInterval) -> Bool {
        let elapsed = max(0, now - phaseStartTime)
        let exitEnd = quiet
            ? (PolarTrashPhysics.quietExitAt + PolarTrashPhysics.quietFadeDuration)
            : (PolarTrashPhysics.exitAt + PolarTrashPhysics.exitDuration)
        return elapsed >= exitEnd
    }

    @ViewBuilder
    private func sheetContent(
        chrome: ChromeState,
        isCompactHeight: Bool,
        isPhoneLandscape: Bool,
        containerSize: CGSize
    ) -> some View {
        if isPhoneLandscape {
            let stageScale: CGFloat = min(0.84, max(0.70, (containerSize.height - 96) / 350))
            let stageSize = CGSize(
                width: PolarTrashBinGeometry.viewBox.width * stageScale,
                height: PolarTrashBinGeometry.viewBox.height * stageScale
            )
            let cardOverhangTop = ceil(58 * stageScale)
            let leadingPad = max(24, safeAreaInsets.leading + 16)
            let trailingPad = max(24, safeAreaInsets.trailing + 16)
            let topPad = max(14, safeAreaInsets.top + 10)
            let bottomPad = max(14, safeAreaInsets.bottom + 10)

            HStack(alignment: .center, spacing: 24) {
                binStagePlaceholder(size: stageSize)
                    .padding(.top, cardOverhangTop)
                    .padding(.horizontal, 14)

                ViewThatFits(in: .vertical) {
                    landscapeDetailsColumn(chrome: chrome)

                    ScrollView(.vertical, showsIndicators: false) {
                        landscapeDetailsColumn(chrome: chrome)
                            .padding(.vertical, 4)
                    }
                }
            }
            .padding(.leading, leadingPad)
            .padding(.trailing, trailingPad)
            .padding(.top, topPad)
            .padding(.bottom, bottomPad)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            let stageTopSpacing: CGFloat = isCompactHeight ? 72 : 92
            let stageBottomSpacing: CGFloat = isCompactHeight ? 18 : 36
            let bottomPad: CGFloat = max(isCompactHeight ? 44 : 76, safeAreaInsets.bottom + 42)
            let topPad: CGFloat = max(24, safeAreaInsets.top + 12)
            let noteBottomPad: CGFloat = max(24, safeAreaInsets.bottom + 12)

            ViewThatFits(in: .vertical) {
                VStack(spacing: 0) {
                    Spacer(minLength: 0)

                    VStack(spacing: 0) {
                        portraitHeader(chrome: chrome)

                        binStagePlaceholder(size: PolarTrashBinGeometry.viewBox)
                            .padding(.top, stageTopSpacing)
                            .padding(.bottom, stageBottomSpacing)

                        actionButtons(chrome: chrome, primaryHeight: 48, cancelHeight: 44)
                            .frame(maxWidth: 320)
                    }

                    Spacer(minLength: note?.isEmpty == false ? 16 : 0)

                    if let note, !note.isEmpty {
                        Text(note)
                            .font(.polar(12, weight: .regular, relativeTo: .caption))
                            .lineSpacing(2)
                            .foregroundStyle(PolarColors.inkTertiary)
                            .multilineTextAlignment(.center)
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: 340)
                            .opacity(chrome.note.opacity)
                            .offset(y: chrome.note.offsetY)
                            .blur(radius: chrome.note.blur)
                            .allowsHitTesting(false)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, topPad)
                .padding(.bottom, noteBottomPad)
                .frame(maxWidth: .infinity)

                ScrollView(.vertical, showsIndicators: false) {
                    VStack(spacing: 0) {
                        portraitHeader(chrome: chrome)

                        binStagePlaceholder(size: PolarTrashBinGeometry.viewBox)
                            .padding(.top, stageTopSpacing)
                            .padding(.bottom, stageBottomSpacing)

                        actionButtons(chrome: chrome, primaryHeight: 48, cancelHeight: 44)
                            .frame(maxWidth: 320)

                        if let note, !note.isEmpty {
                            Text(note)
                                .font(.polar(12, weight: .regular, relativeTo: .caption))
                                .lineSpacing(2)
                                .foregroundStyle(PolarColors.inkTertiary)
                                .multilineTextAlignment(.center)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: 340)
                                .padding(.top, 20)
                                .opacity(chrome.note.opacity)
                                .offset(y: chrome.note.offsetY)
                                .blur(radius: chrome.note.blur)
                                .allowsHitTesting(false)
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.top, topPad)
                    .padding(.bottom, max(bottomPad, noteBottomPad + 16))
                    .frame(maxWidth: .infinity, minHeight: containerSize.height)
                }
            }
            .frame(width: containerSize.width, height: containerSize.height)
        }
    }

    private func landscapeDetailsColumn(chrome: ChromeState) -> some View {
        VStack(alignment: .center, spacing: 12) {
            VStack(spacing: 6) {
                HStack(spacing: 8) {
                    Image(systemName: "trash")
                        .font(.system(size: 18, weight: .medium))
                        .foregroundStyle(PolarColors.danger)
                        .accessibilityHidden(true)

                    Text(title)
                        .font(.polar(20, weight: .bold, relativeTo: .title3))
                        .tracking(PolarL10n.isArabicScriptActive ? 0 : -0.3)
                        .foregroundStyle(PolarColors.ink)
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                }

                Text(bodyText)
                    .font(.polar(14, weight: .regular, relativeTo: .subheadline))
                    .lineSpacing(2)
                    .foregroundStyle(PolarColors.inkSecondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: 340)
            .opacity(chrome.head.opacity)
            .offset(y: chrome.head.offsetY)
            .blur(radius: chrome.head.blur)

            actionButtons(chrome: chrome, primaryHeight: 44, cancelHeight: 44)
                .frame(maxWidth: 320)

            if let note, !note.isEmpty {
                Text(note)
                    .font(.polar(12, weight: .regular, relativeTo: .caption))
                    .lineSpacing(2)
                    .foregroundStyle(PolarColors.inkTertiary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 340)
                    .opacity(chrome.note.opacity)
                    .offset(y: chrome.note.offsetY)
                    .blur(radius: chrome.note.blur)
                    .allowsHitTesting(false)
            }
        }
    }

    private func portraitHeader(chrome: ChromeState) -> some View {
        VStack(spacing: 8) {
            Image(systemName: "trash")
                .font(.system(size: 22, weight: .medium))
                .foregroundStyle(PolarColors.danger)
                .padding(.bottom, 4)
                .accessibilityHidden(true)

            Text(title)
                .font(.polar(22, weight: .bold, relativeTo: .title2))
                .tracking(PolarL10n.isArabicScriptActive ? 0 : -0.33)
                .foregroundStyle(PolarColors.ink)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)

            Text(bodyText)
                .font(.polar(15, weight: .regular, relativeTo: .subheadline))
                .lineSpacing(3)
                .foregroundStyle(PolarColors.inkSecondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: 340)
        .opacity(chrome.head.opacity)
        .offset(y: chrome.head.offsetY)
        .blur(radius: chrome.head.blur)
    }

    private func binStagePlaceholder(size: CGSize) -> some View {
        Color.clear
            .frame(width: size.width, height: size.height)
            .onGeometryChange(for: CGRect.self) { proxy in
                proxy.frame(in: .global)
            } action: { rect in
                guard rect.width > 1, rect.height > 1 else { return }
                stageGlobalRect = rect
                layoutBox.stageGlobalRect = rect
                if openStartTime == nil {
                    let now = CACurrentMediaTime()
                    openStartTime = now
                    phaseStartTime = now
                    let settleMs = quiet ? 280 : 760
                    settleTask?.cancel()
                    settleTask = Task { @MainActor in
                        try? await Task.sleep(for: .milliseconds(settleMs))
                        guard !Task.isCancelled, phase == .open else { return }
                        openSettled = true
                    }
                }
            }
    }

    private func actionButtons(chrome: ChromeState, primaryHeight: CGFloat, cancelHeight: CGFloat) -> some View {
        VStack(spacing: 6) {
            Button {
                triggerConfirm()
            } label: {
                Text(actionTitle)
                    .font(.polar(16, weight: .semibold, relativeTo: .body))
                    .foregroundStyle(.white)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 18)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, minHeight: primaryHeight)
                    .background(PolarColors.danger, in: Capsule())
                    .contentShape(Capsule())
            }
            .buttonStyle(PolarPressStyle(scale: 0.97, pressedOpacity: 0.90))

            Button {
                triggerCancel()
            } label: {
                Text(L10n.Common.cancel)
                    .font(.polar(15, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 18)
                    .padding(.vertical, 10)
                    .frame(maxWidth: .infinity, minHeight: cancelHeight)
                    .contentShape(Capsule())
            }
            .buttonStyle(PolarPressStyle(scale: 0.97, pressedOpacity: 0.72))
        }
        .opacity(chrome.actions.opacity)
        .offset(y: chrome.actions.offsetY)
        .blur(radius: chrome.actions.blur)
        .allowsHitTesting(phase == .open)
    }

    // MARK: - Phase Transitions

    private func captureSnapshot(at now: CFTimeInterval) {
        let activeStageGlobal = layoutBox.stageGlobalRect.width > 1 ? layoutBox.stageGlobalRect : stageGlobalRect
        let activeOverlayGlobal: CGRect = if layoutBox.overlayGlobalFrame.width > 1 {
            layoutBox.overlayGlobalFrame
        } else {
            CGRect(
                x: 0,
                y: 0,
                width: max(activeStageGlobal.maxX * 2, 390),
                height: max(activeStageGlobal.maxY * 2, 844)
            )
        }
        let localStageRect = resolveLocalStageRect(
            stageGlobal: activeStageGlobal,
            overlayGlobal: activeOverlayGlobal
        )

        frozenChrome = evaluateChrome(at: now)
        var captured: [Int: CardPose] = [:]
        for (idx, payload) in cards.enumerated() {
            let metrics = computeMetrics(
                for: payload,
                index: idx,
                localStageRect: localStageRect,
                overlayGlobalFrame: activeOverlayGlobal
            )
            captured[idx] = evaluateCardPose(
                index: idx,
                metrics: metrics,
                localStageRect: localStageRect,
                at: now
            )
        }
        frozenCards = captured
    }

    private func triggerCancel() {
        guard phase == .open, !hasCompleted else { return }
        settleTask?.cancel()
        settleTask = nil
        openSettled = false
        let now = CACurrentMediaTime()
        captureSnapshot(at: now)
        phaseStartTime = now
        phase = .cancelling

        let waitMs = quiet
            ? Int((PolarTrashPhysics.quietFadeDuration * 1000).rounded()) + PolarTrashPhysics.finalFrameBufferMs
            : Int((PolarTrashPhysics.cancelCardDuration * 1000).rounded()) + PolarTrashPhysics.finalFrameBufferMs
        phaseTask?.cancel()
        phaseTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(waitMs))
            guard !Task.isCancelled else { return }
            completeOnce(confirmed: false)
        }
    }

    private func triggerConfirm() {
        guard phase == .open, !hasCompleted else { return }
        settleTask?.cancel()
        settleTask = nil
        openSettled = false
        let now = CACurrentMediaTime()
        captureSnapshot(at: now)
        phaseStartTime = now
        phase = .confirming

        let reduced = quiet
        phaseTask?.cancel()
        phaseTask = Task { @MainActor in
            if reduced {
                let commitMs = Int((PolarTrashPhysics.quietExitAt * 1000).rounded())
                try? await Task.sleep(for: .milliseconds(commitMs))
                guard !Task.isCancelled else { return }
                PolarHaptics.success()
                onConfirm()
                let fadeMs = Int((PolarTrashPhysics.quietFadeDuration * 1000).rounded()) + PolarTrashPhysics.finalFrameBufferMs
                try? await Task.sleep(for: .milliseconds(fadeMs))
                guard !Task.isCancelled else { return }
                completeOnce(confirmed: true)
            } else {
                let squishMs = Int((PolarTrashPhysics.squishDelay * 1000).rounded())
                try? await Task.sleep(for: .milliseconds(squishMs))
                guard !Task.isCancelled else { return }
                PolarHaptics.impact(.medium)

                let commitDeltaMs = max(0, Int(((PolarTrashPhysics.confirmCommitAt - PolarTrashPhysics.squishDelay) * 1000).rounded()))
                try? await Task.sleep(for: .milliseconds(commitDeltaMs))
                guard !Task.isCancelled else { return }
                // Commit mutation while scrim is still solid (opacity 1.0) so deleted items never flash.
                PolarHaptics.success()
                onConfirm()

                let remainingMs = Int((((PolarTrashPhysics.exitAt + PolarTrashPhysics.exitDuration) - PolarTrashPhysics.confirmCommitAt) * 1000).rounded())
                    + PolarTrashPhysics.finalFrameBufferMs
                try? await Task.sleep(for: .milliseconds(max(16, remainingMs)))
                guard !Task.isCancelled else { return }
                completeOnce(confirmed: true)
            }
        }
    }

    private func completeOnce(confirmed: Bool) {
        guard !hasCompleted else { return }
        hasCompleted = true
        onFinished(confirmed)
    }

    // MARK: - Analytical Evaluators

    private func computeMetrics(
        for payload: PolarTrashCardPayload,
        index: Int,
        localStageRect: CGRect,
        overlayGlobalFrame: CGRect
    ) -> CardMetrics {
        let fan = PolarTrashPhysics.fan[min(index, PolarTrashPhysics.fan.count - 1)]
        let b = max(0.5, localStageRect.width / PolarTrashBinGeometry.viewBox.width)
        let cx = localStageRect.midX
        let rimY = localStageRect.minY + PolarTrashBinGeometry.rimY * b
        let cardW = PolarTrashBinGeometry.cardWidth * b
        let overlaySize = overlayGlobalFrame.size

        let localSource: CGRect = if usesGlobalCoordinates {
            payload.sourceRect.offsetBy(dx: -overlayGlobalFrame.minX, dy: -overlayGlobalFrame.minY)
        } else {
            payload.sourceRect
        }

        let hasValidSource = localSource.width > 4
            && localSource.height > 4
            && localSource.maxY > -180
            && localSource.minY < overlaySize.height + 180

        let cardH: CGFloat
        let homeSize: CGSize
        let homeCenter: CGPoint
        let resolvedRadius: CGFloat

        if hasValidSource {
            let rawAspect = localSource.height / localSource.width
            let clampedAspect = min(max(rawAspect, 0.52), 1.65)
            cardH = cardW * clampedAspect
            let k = cardW / localSource.width
            homeSize = localSource.size
            homeCenter = CGPoint(x: localSource.midX, y: localSource.midY)
            resolvedRadius = min(15, max(5, payload.cornerRadius * k))
        } else {
            let safeAspect = max(0.55, payload.fallbackAspectRatio)
            cardH = min(cardW * 1.65, max(cardW * 0.52, cardW / safeAspect))
            homeSize = CGSize(width: cardW * 0.84, height: cardH * 0.84)
            homeCenter = CGPoint(
                x: cx + fan.dx * b * 1.35,
                y: min(overlaySize.height - 60, localStageRect.maxY + 130)
            )
            resolvedRadius = min(14, max(6, payload.cornerRadius))
        }

        let fanDx = fan.dx * b
        let fanDy = fan.dy * b
        let restLeft = cx - cardW / 2.0 + fanDx
        let restTop = rimY - PolarTrashBinGeometry.aboveRimFraction * cardH + fanDy
        let restCenter = CGPoint(x: restLeft + cardW / 2.0, y: restTop + cardH / 2.0)

        return CardMetrics(
            homeCenter: homeCenter,
            homeSize: homeSize,
            restCenter: restCenter,
            restTop: restTop,
            cardSize: CGSize(width: cardW, height: cardH),
            cornerRadius: resolvedRadius,
            restAngle: fan.angleDegrees,
            hasValidSource: hasValidSource
        )
    }

    private func evaluateOpenChromeElement(elapsed: Double, delay: Double) -> ChromeElementState {
        let dur = quiet ? PolarTrashPhysics.quietFadeDuration : 0.40
        let d = quiet ? 0.0 : delay
        let raw = (elapsed - d) / dur
        let p = PolarTrashPhysics.easeOut(raw)
        return ChromeElementState(
            opacity: p,
            offsetY: quiet ? 0 : CGFloat(10.0 * (1.0 - p)),
            blur: quiet ? 0 : CGFloat(8.0 * (1.0 - p))
        )
    }

    private func evaluateChrome(at now: CFTimeInterval) -> ChromeState {
        guard let openStart = openStartTime else { return .hidden }

        switch phase {
        case .open:
            let elapsed = max(0, now - openStart)
            let scrimDur = quiet ? PolarTrashPhysics.quietFadeDuration : 0.30
            let scrimP = PolarTrashPhysics.easeOut(elapsed / scrimDur)
            let binDur = quiet ? PolarTrashPhysics.quietFadeDuration : 0.40
            let binDelay = quiet ? 0.0 : 0.14
            let binP = PolarTrashPhysics.easeOut((elapsed - binDelay) / binDur)
            let binS: CGFloat = quiet ? 1.0 : PolarTrashPhysics.lerp(0.9, 1.0, binP)
            return ChromeState(
                scrimOpacity: scrimP,
                head: evaluateOpenChromeElement(elapsed: elapsed, delay: 0.06),
                actions: evaluateOpenChromeElement(elapsed: elapsed, delay: 0.11),
                note: evaluateOpenChromeElement(elapsed: elapsed, delay: 0.16),
                binOpacity: binP,
                binScale: CGSize(width: binS, height: binS)
            )

        case .cancelling:
            let elapsed = max(0, now - phaseStartTime)
            let dur = quiet ? PolarTrashPhysics.quietFadeDuration : PolarTrashPhysics.cancelChromeDuration
            let p = PolarTrashPhysics.leaveEase(elapsed / dur)
            return dissolveChrome(from: frozenChrome, progress: p, binSquish: CGSize(width: 1, height: 1))

        case .confirming:
            let elapsed = max(0, now - phaseStartTime)
            let squish = quiet ? CGSize(width: 1, height: 1) : PolarTrashPhysics.binSquishScale(confirmElapsed: elapsed)
            let exitStart = quiet ? PolarTrashPhysics.quietExitAt : PolarTrashPhysics.exitAt
            let exitDur = quiet ? PolarTrashPhysics.quietFadeDuration : PolarTrashPhysics.exitDuration

            if elapsed <= exitStart {
                // Keep finishing any entrance fade cleanly while applying the landing squish bounce.
                let openElapsed = max(0, now - openStart)
                let scrimP = PolarTrashPhysics.easeOut(openElapsed / (quiet ? 0.15 : 0.30))
                let binP = PolarTrashPhysics.easeOut((openElapsed - (quiet ? 0 : 0.14)) / (quiet ? 0.15 : 0.40))
                let baseS: CGFloat = quiet ? 1.0 : PolarTrashPhysics.lerp(0.9, 1.0, binP)
                return ChromeState(
                    scrimOpacity: scrimP,
                    head: evaluateOpenChromeElement(elapsed: openElapsed, delay: 0.06),
                    actions: evaluateOpenChromeElement(elapsed: openElapsed, delay: 0.11),
                    note: evaluateOpenChromeElement(elapsed: openElapsed, delay: 0.16),
                    binOpacity: binP,
                    binScale: CGSize(width: baseS * squish.width, height: baseS * squish.height)
                )
            }

            let exitP = PolarTrashPhysics.leaveEase((elapsed - exitStart) / exitDur)
            let base = ChromeState(
                scrimOpacity: 1,
                head: ChromeElementState(opacity: 1, offsetY: 0, blur: 0),
                actions: ChromeElementState(opacity: 1, offsetY: 0, blur: 0),
                note: ChromeElementState(opacity: 1, offsetY: 0, blur: 0),
                binOpacity: 1,
                binScale: CGSize(width: 1, height: 1)
            )
            return dissolveChrome(from: base, progress: exitP, binSquish: squish)
        }
    }

    private func dissolveChrome(from start: ChromeState, progress p: Double, binSquish: CGSize) -> ChromeState {
        let clampedP = min(1.0, max(0.0, p))
        let keep = 1.0 - clampedP
        let extraBlur: CGFloat = quiet ? 0 : CGFloat(6.0 * clampedP)
        let exitScale: CGFloat = quiet ? 1.0 : PolarTrashPhysics.lerp(1.0, 0.94, clampedP)
        return ChromeState(
            scrimOpacity: start.scrimOpacity * keep,
            head: ChromeElementState(
                opacity: start.head.opacity * keep,
                offsetY: start.head.offsetY,
                blur: start.head.blur + extraBlur
            ),
            actions: ChromeElementState(
                opacity: start.actions.opacity * keep,
                offsetY: start.actions.offsetY,
                blur: start.actions.blur + extraBlur
            ),
            note: ChromeElementState(
                opacity: start.note.opacity * keep,
                offsetY: start.note.offsetY,
                blur: start.note.blur + extraBlur
            ),
            binOpacity: start.binOpacity * keep,
            binScale: CGSize(
                width: start.binScale.width * exitScale * binSquish.width,
                height: start.binScale.height * exitScale * binSquish.height
            )
        )
    }

    private func evaluateCardPose(
        index: Int,
        metrics: CardMetrics,
        localStageRect: CGRect,
        at now: CFTimeInterval
    ) -> CardPose {
        guard let openStart = openStartTime else {
            return CardPose(
                center: metrics.homeCenter,
                size: metrics.homeSize,
                angle: 0,
                opacity: 0,
                badgeOpacity: 0,
                shadowOpacity: 0
            )
        }

        switch phase {
        case .open:
            let elapsed = max(0, now - openStart)
            if quiet {
                let p = min(1.0, elapsed / PolarTrashPhysics.quietCardInDuration)
                return CardPose(
                    center: metrics.restCenter,
                    size: metrics.cardSize,
                    angle: metrics.restAngle,
                    opacity: p,
                    badgeOpacity: p,
                    shadowOpacity: p
                )
            }
            let delay = PolarTrashPhysics.flyDelays[min(index, PolarTrashPhysics.flyDelays.count - 1)]
            let localT = max(0, elapsed - delay)
            let p = PolarTrashPhysics.flySpring(localT)
            let lift = CGFloat(28.0 * 4.0 * p * (1.0 - p))
            let opacity: Double = metrics.hasValidSource ? 1.0 : min(1.0, localT / 0.12)
            let badgeP = min(1.0, p / 0.30)
            return CardPose(
                center: CGPoint(
                    x: PolarTrashPhysics.lerp(metrics.homeCenter.x, metrics.restCenter.x, p),
                    y: PolarTrashPhysics.lerp(metrics.homeCenter.y, metrics.restCenter.y, p) - lift
                ),
                size: CGSize(
                    width: PolarTrashPhysics.lerp(metrics.homeSize.width, metrics.cardSize.width, p),
                    height: PolarTrashPhysics.lerp(metrics.homeSize.height, metrics.cardSize.height, p)
                ),
                angle: metrics.restAngle * p,
                opacity: opacity,
                badgeOpacity: badgeP,
                shadowOpacity: p
            )

        case .cancelling:
            let start = frozenCards[index] ?? CardPose(
                center: metrics.restCenter,
                size: metrics.cardSize,
                angle: metrics.restAngle,
                opacity: 1.0,
                badgeOpacity: 1.0,
                shadowOpacity: 1.0
            )
            let elapsed = max(0, now - phaseStartTime)
            if quiet {
                let p = min(1.0, elapsed / PolarTrashPhysics.quietFadeDuration)
                return CardPose(
                    center: start.center,
                    size: start.size,
                    angle: start.angle,
                    opacity: start.opacity * (1.0 - p),
                    badgeOpacity: start.badgeOpacity * (1.0 - p),
                    shadowOpacity: start.shadowOpacity * (1.0 - p)
                )
            }
            let rawT = min(1.0, max(0.0, elapsed / PolarTrashPhysics.cancelCardDuration))
            let p = PolarTrashPhysics.cancelCardEase(rawT)
            let badgeFadeP = PolarTrashPhysics.leaveEase(min(1.0, rawT / PolarTrashPhysics.cancelBadgeFadeFraction))
            return CardPose(
                center: CGPoint(
                    x: PolarTrashPhysics.lerp(start.center.x, metrics.homeCenter.x, p),
                    y: PolarTrashPhysics.lerp(start.center.y, metrics.homeCenter.y, p)
                ),
                size: CGSize(
                    width: PolarTrashPhysics.lerp(start.size.width, metrics.homeSize.width, p),
                    height: PolarTrashPhysics.lerp(start.size.height, metrics.homeSize.height, p)
                ),
                angle: PolarTrashPhysics.lerp(start.angle, 0.0, p),
                opacity: metrics.hasValidSource ? 1.0 : PolarTrashPhysics.lerp(start.opacity, 0.0, p),
                badgeOpacity: start.badgeOpacity * (1.0 - badgeFadeP),
                shadowOpacity: start.shadowOpacity * (1.0 - p)
            )

        case .confirming:
            let start = frozenCards[index] ?? CardPose(
                center: metrics.restCenter,
                size: metrics.cardSize,
                angle: metrics.restAngle,
                opacity: 1.0,
                badgeOpacity: 1.0,
                shadowOpacity: 1.0
            )
            let elapsed = max(0, now - phaseStartTime)
            if quiet {
                let p = min(1.0, elapsed / PolarTrashPhysics.quietCardSinkDuration)
                return CardPose(
                    center: start.center,
                    size: start.size,
                    angle: start.angle,
                    opacity: start.opacity * (1.0 - p),
                    badgeOpacity: start.badgeOpacity * (1.0 - p),
                    shadowOpacity: start.shadowOpacity * (1.0 - p)
                )
            }
            let delay = PolarTrashPhysics.sinkDelays[min(index, PolarTrashPhysics.sinkDelays.count - 1)]
            let raw = min(1.0, max(0.0, (elapsed - delay) / PolarTrashPhysics.sinkDuration))
            let p = PolarTrashPhysics.sinkEase(raw)
            let b = max(0.5, localStageRect.width / PolarTrashBinGeometry.viewBox.width)
            let targetSize = CGSize(width: metrics.cardSize.width * 0.90, height: metrics.cardSize.height * 0.90)
            let floorY = localStageRect.minY + PolarTrashBinGeometry.floorY * b
            let targetCenter = CGPoint(
                x: localStageRect.midX,
                y: floorY + targetSize.height * 0.15
            )
            let opacity: Double = if p <= 0.48 {
                PolarTrashPhysics.lerp(start.opacity, 1.0, p / 0.48)
            } else {
                PolarTrashPhysics.lerp(1.0, 0.0, min(1.0, (p - 0.48) / 0.48))
            }
            let badgeOpacity = start.badgeOpacity * (1.0 - min(1.0, p / 0.65))
            return CardPose(
                center: CGPoint(
                    x: PolarTrashPhysics.lerp(start.center.x, targetCenter.x, p),
                    y: PolarTrashPhysics.lerp(start.center.y, targetCenter.y, p)
                ),
                size: CGSize(
                    width: PolarTrashPhysics.lerp(start.size.width, targetSize.width, p),
                    height: PolarTrashPhysics.lerp(start.size.height, targetSize.height, p)
                ),
                angle: PolarTrashPhysics.lerp(start.angle, 0.0, p),
                opacity: opacity,
                badgeOpacity: badgeOpacity,
                shadowOpacity: start.shadowOpacity * (1.0 - p)
            )
        }
    }
}

// MARK: - Full-Window Portal Presenter (Covers Navigation Bar & Tab Bar Cleanly on iOS)

#if os(iOS)
private struct PolarTrashPortalEnvironment: Equatable {
    let colorScheme: ColorScheme
    let polarAccent: Color
    let polarAccentHex: String
    let motionReduced: Bool
    let polarFontFamily: PolarFontFamily
    let dynamicTypeSize: DynamicTypeSize
    let locale: Locale
    let layoutDirection: LayoutDirection
    let activeLanguageCode: String
}

private final class PolarTrashAnchorView: UIView {
    var onWindowChange: ((UIWindow?) -> Void)?

    override func didMoveToWindow() {
        super.didMoveToWindow()
        onWindowChange?(window)
    }
}

private struct PolarTrashPortalRootView: View {
    let request: PolarTrashConfirmationRequest
    let initialSafeAreaInsets: EdgeInsets
    let environmentValues: PolarTrashPortalEnvironment

    var body: some View {
        PolarTrashConfirmOverlay(
            cards: request.cards,
            title: request.title,
            body: request.body,
            note: request.note,
            actionTitle: request.actionTitle,
            usesGlobalCoordinates: true,
            initialSafeAreaInsets: initialSafeAreaInsets,
            onConfirm: request.onConfirm,
            onFinished: request.onFinished
        )
        .environment(\.colorScheme, environmentValues.colorScheme)
        .environment(\.polarAccent, environmentValues.polarAccent)
        .environment(\.polarAccentHex, environmentValues.polarAccentHex)
        .environment(\.motionReduced, environmentValues.motionReduced)
        .environment(\.polarFontFamily, environmentValues.polarFontFamily)
        .environment(\.dynamicTypeSize, environmentValues.dynamicTypeSize)
        .environment(\.locale, environmentValues.locale)
        .environment(\.layoutDirection, environmentValues.layoutDirection)
        .environment(\.polarL10n, PolarL10n.shared)
    }
}

private struct PolarTrashWindowPortal: UIViewRepresentable {
    let request: PolarTrashConfirmationRequest
    let environmentValues: PolarTrashPortalEnvironment

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> PolarTrashAnchorView {
        let anchor = PolarTrashAnchorView(frame: .zero)
        anchor.backgroundColor = .clear
        anchor.isUserInteractionEnabled = false
        let coordinator = context.coordinator
        anchor.onWindowChange = { [weak coordinator] window in
            coordinator?.attachIfNeeded(to: window)
        }
        return anchor
    }

    func updateUIView(_ uiView: PolarTrashAnchorView, context: Context) {
        context.coordinator.update(
            request: request,
            environmentValues: environmentValues,
            window: uiView.window
        )
    }

    static func dismantleUIView(_ uiView: PolarTrashAnchorView, coordinator: Coordinator) {
        uiView.onWindowChange = nil
        coordinator.teardown()
    }

    @MainActor
    final class Coordinator {
        private var overlayWindow: UIWindow?
        private var hostController: UIHostingController<PolarTrashPortalRootView>?
        private weak var hostWindow: UIWindow?
        private var currentRequest: PolarTrashConfirmationRequest?
        private var currentRequestID: UUID?
        private var lastEnvironment: PolarTrashPortalEnvironment?

        func update(
            request: PolarTrashConfirmationRequest,
            environmentValues: PolarTrashPortalEnvironment,
            window: UIWindow?
        ) {
            if currentRequestID == request.id, let host = hostController {
                currentRequest = request
                if lastEnvironment != environmentValues {
                    lastEnvironment = environmentValues
                    let insets = safeAreaInsets(for: window ?? hostWindow, layoutDirection: environmentValues.layoutDirection)
                    host.rootView = PolarTrashPortalRootView(
                        request: request,
                        initialSafeAreaInsets: insets,
                        environmentValues: environmentValues
                    )
                    overlayWindow?.overrideUserInterfaceStyle =
                        environmentValues.colorScheme == .dark ? .dark : .light
                }
                if let window, overlayWindow == nil, host.view.superview !== window {
                    present(host: host, environmentValues: environmentValues, from: window)
                }
                return
            }

            teardown()
            currentRequest = request
            currentRequestID = request.id
            lastEnvironment = environmentValues
            if let window {
                let host = makeHost(
                    request: request,
                    environmentValues: environmentValues,
                    window: window
                )
                hostController = host
                present(host: host, environmentValues: environmentValues, from: window)
            }
        }

        func attachIfNeeded(to window: UIWindow?) {
            guard let request = currentRequest, let env = lastEnvironment else { return }
            if let window {
                if let host = hostController {
                    if overlayWindow == nil && host.view.superview !== window {
                        present(host: host, environmentValues: env, from: window)
                    }
                } else {
                    let host = makeHost(request: request, environmentValues: env, window: window)
                    hostController = host
                    present(host: host, environmentValues: env, from: window)
                }
            } else {
                teardownWindowOnly()
            }
        }

        private func safeAreaInsets(for window: UIWindow?, layoutDirection: LayoutDirection) -> EdgeInsets {
            guard let raw = window?.safeAreaInsets else { return EdgeInsets() }
            let isRTL = layoutDirection == .rightToLeft
            return EdgeInsets(
                top: raw.top,
                leading: isRTL ? raw.right : raw.left,
                bottom: raw.bottom,
                trailing: isRTL ? raw.left : raw.right
            )
        }

        private func makeHost(
            request: PolarTrashConfirmationRequest,
            environmentValues: PolarTrashPortalEnvironment,
            window: UIWindow
        ) -> UIHostingController<PolarTrashPortalRootView> {
            let rootView = PolarTrashPortalRootView(
                request: request,
                initialSafeAreaInsets: safeAreaInsets(for: window, layoutDirection: environmentValues.layoutDirection),
                environmentValues: environmentValues
            )
            let host = UIHostingController(rootView: rootView)
            host.view.backgroundColor = .clear
            host.view.isOpaque = false
            host.view.accessibilityViewIsModal = true
            return host
        }

        private func present(
            host: UIHostingController<PolarTrashPortalRootView>,
            environmentValues: PolarTrashPortalEnvironment,
            from window: UIWindow
        ) {
            hostWindow = window
            if let scene = window.windowScene {
                let portal = UIWindow(windowScene: scene)
                portal.frame = window.bounds
                portal.windowLevel = UIWindow.Level.normal + 1
                portal.backgroundColor = .clear
                portal.isOpaque = false
                portal.overrideUserInterfaceStyle =
                    environmentValues.colorScheme == .dark ? .dark : .light
                portal.rootViewController = host
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                portal.isHidden = false
                CATransaction.commit()
                overlayWindow = portal
            } else {
                host.view.frame = window.bounds
                host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
                if host.view.superview !== window {
                    host.view.removeFromSuperview()
                    window.addSubview(host.view)
                } else {
                    window.bringSubviewToFront(host.view)
                }
            }
            UIAccessibility.post(notification: .screenChanged, argument: host.view)
        }

        private func teardownWindowOnly() {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            if let portal = overlayWindow {
                let wasKey = portal.isKeyWindow
                portal.alpha = 0
                portal.isHidden = true
                portal.rootViewController = nil
                overlayWindow = nil
                if wasKey {
                    hostWindow?.makeKey()
                }
            } else if let host = hostController {
                host.view.alpha = 0
                host.view.isHidden = true
                host.view.removeFromSuperview()
            }
            CATransaction.commit()
        }

        func teardown() {
            teardownWindowOnly()
            hostController = nil
            hostWindow = nil
            currentRequest = nil
            currentRequestID = nil
            lastEnvironment = nil
        }
    }
}
#endif

/// Presents `PolarTrashConfirmOverlay` above the navigation bar and tab bar in a full-screen portal
/// `UIWindow` on iOS using exact `.global` coordinates. Falls back to an in-place overlay on tvOS.
public struct PolarTrashPresenterModifier: ViewModifier {
    @Binding public var request: PolarTrashConfirmationRequest?

    #if os(iOS)
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.polarAccent) private var polarAccent
    @Environment(\.polarAccentHex) private var polarAccentHex
    @Environment(\.motionReduced) private var motionReduced
    @Environment(\.polarFontFamily) private var polarFontFamily
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.locale) private var locale
    @Environment(\.layoutDirection) private var layoutDirection
    @Environment(\.polarL10n) private var polarL10n
    #endif

    public init(request: Binding<PolarTrashConfirmationRequest?>) {
        _request = request
    }

    public func body(content: Content) -> some View {
        #if os(iOS)
        content
            .background {
                if let activeRequest = request {
                    PolarTrashWindowPortal(
                        request: activeRequest,
                        environmentValues: PolarTrashPortalEnvironment(
                            colorScheme: colorScheme,
                            polarAccent: polarAccent,
                            polarAccentHex: polarAccentHex,
                            motionReduced: motionReduced,
                            polarFontFamily: polarFontFamily,
                            dynamicTypeSize: dynamicTypeSize,
                            locale: locale,
                            layoutDirection: layoutDirection,
                            activeLanguageCode: polarL10n.activeCode
                        )
                    )
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                }
            }
        #else
        content.overlay {
            if let activeRequest = request {
                PolarTrashConfirmOverlay(
                    cards: activeRequest.cards,
                    title: activeRequest.title,
                    body: activeRequest.body,
                    note: activeRequest.note,
                    actionTitle: activeRequest.actionTitle,
                    usesGlobalCoordinates: true,
                    onConfirm: activeRequest.onConfirm,
                    onFinished: activeRequest.onFinished
                )
            }
        }
        #endif
    }
}

public extension View {
    /// Attaches the full-screen trash-throw confirmation portal.
    func polarTrashPresenter(request: Binding<PolarTrashConfirmationRequest?>) -> some View {
        modifier(PolarTrashPresenterModifier(request: request))
    }
}
