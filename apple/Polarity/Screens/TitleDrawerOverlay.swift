import Foundation
import PolarKit
import SwiftUI
import UIKit

/// The title drawer / centered iPad dialog (`src/phone/TitleSheet.tsx` + `src/desk/TitleDialog.tsx`), natively.
///
/// On compact widths (iPhone), it grows out of the tapped poster into a sheet (preserving horizontal and bottom
/// safe areas in landscape so hardware cutouts never clip controls). On regular widths (iPad), it presents as
/// a centered `~850pt` cinema dialog (`PolarRadii.dialog` r28, crisp elevation shadow) over a dimmed backdrop.
/// Driven directly by Netflix-matched `PolarMotion.titleOpen`, `PolarMotion.titleOpenReveal`,
/// `PolarMotion.titleClose`, `PolarMotion.titleCloseInteractive`, and `PolarMotion.titleCloseFallback`.
struct TitleDrawerOverlay: View {
    @Bindable var drawer: TitleDrawerCoordinator
    @Bindable var model: AppModel
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.layoutDirection) private var appLayoutDirection
    @Environment(\.polarL10n) private var polarL10n

    @State private var phase: DrawerPhase = .opening
    @State private var openProgress: Double = 0
    @State private var openReveal: Double = 0
    @State private var closeProgress: Double = 0
    @State private var dragDy: CGFloat = 0
    @State private var crossedDismissThreshold = false
    @State private var built = false
    @State private var settled = false
    @State private var generation = 0
    @State private var closeSnapshot: SnapshotBox?
    @State private var pendingCloseVelocity: CGFloat?
    @State private var windowBox = WindowAnchorBox()
    @State private var poseTracker = LivePoseTracker()

    nonisolated static func restFrame(
        geoSize: CGSize,
        safeAreaInsets: EdgeInsets,
        isRegularWidth: Bool
    ) -> (screen: CGSize, rest: CGRect) {
        let screenWidth = max(0, geoSize.width + safeAreaInsets.leading + safeAreaInsets.trailing)
        let screenHeight = max(0, geoSize.height + safeAreaInsets.top + safeAreaInsets.bottom)
        let screen = CGSize(width: screenWidth, height: screenHeight)

        if isRegularWidth {
            let horizMargin = max(safeAreaInsets.leading, safeAreaInsets.trailing) + 32
            let availW = max(0, screenWidth - horizMargin * 2)
            let dialogW = min(availW, 850)
            let topPad = max(safeAreaInsets.top + 20, 36)
            let bottomPad = max(safeAreaInsets.bottom + 20, 36)
            let availH = max(0, screenHeight - topPad - bottomPad)
            let dialogH = min(availH, max(0, screenHeight * 0.90))
            let rest = CGRect(
                x: max(0, (screenWidth - dialogW) / 2),
                y: min(screenHeight, max(topPad, (screenHeight - dialogH) / 2)),
                width: max(0, dialogW),
                height: max(0, dialogH)
            )
            return (screen, rest)
        }

        // Preserve horizontal safe areas on compact landscape so Dynamic Island / notch never clips content.
        let hasHorizontalSafeArea = safeAreaInsets.leading > 0 || safeAreaInsets.trailing > 0
        let sheetX = hasHorizontalSafeArea ? max(0, safeAreaInsets.leading) : 0
        let sheetWidth = hasHorizontalSafeArea
            ? max(0, screenWidth - safeAreaInsets.leading - safeAreaInsets.trailing)
            : screenWidth
        let top = hasHorizontalSafeArea
            ? min(max(safeAreaInsets.top, 8) + 4, screenHeight)
            : min(max(safeAreaInsets.top, 20) + 4, screenHeight)
        let rest = CGRect(
            x: sheetX,
            y: top,
            width: max(0, sheetWidth),
            height: max(0, screenHeight - top)
        )
        return (screen, rest)
    }

    var body: some View {
        GeometryReader { geo in
            let isRegular = horizontalSizeClass == .regular && verticalSizeClass != .compact
            let layout = Self.restFrame(
                geoSize: geo.size,
                safeAreaInsets: geo.safeAreaInsets,
                isRegularWidth: isRegular
            )
            let screen = layout.screen
            let rest = layout.rest
            let _ = { poseTracker.latestRestHeight = rest.height }()
            let geoGlobal = geo.frame(in: .global)
            let overlayOrigin = CGPoint(
                x: geoGlobal.minX - geo.safeAreaInsets.leading,
                y: geoGlobal.minY - geo.safeAreaInsets.top
            )
            let liveOrigin = validOrigin(drawer.origin, in: screen)
            let bottomInset: CGFloat = isRegular ? 0 : max(0, geo.safeAreaInsets.bottom)

            pages(rest: rest, bottomInset: bottomInset)
                .environment(\.layoutDirection, appLayoutDirection)
                .modifier(DrawerMotion(
                    openProgress: openProgress,
                    openReveal: openReveal,
                    closeProgress: closeProgress,
                    dragDy: dragDy,
                    phase: phase,
                    origin: liveOrigin,
                    rest: rest,
                    screen: screen,
                    isRegular: isRegular,
                    reduceMotion: reduceMotion,
                    closeSnapshot: closeSnapshot,
                    windowBox: windowBox,
                    poseTracker: poseTracker,
                    onScrimTap: { drawer.requestClose() }
                ))
                .ignoresSafeArea()
                .allowsHitTesting(!phase.isClosing)
                .onAppear {
                    if drawer.isClosing {
                        beginClose(rest: rest, screen: screen, overlayOrigin: overlayOrigin, isRegular: isRegular)
                    } else {
                        begin()
                    }
                }
                .onChange(of: drawer.openCount) { _, _ in begin() }
                .onChange(of: drawer.stack.count) { oldCount, newCount in
                    if oldCount != newCount && newCount > 0 {
                        UIAccessibility.post(notification: .screenChanged, argument: nil)
                    }
                }
                .onChange(of: drawer.isClosing) { _, closing in
                    if closing {
                        beginClose(rest: rest, screen: screen, overlayOrigin: overlayOrigin, isRegular: isRegular)
                    }
                }
                .sensoryFeedback(.impact(flexibility: .soft), trigger: crossedDismissThreshold) { _, crossed in
                    crossed
                }
                .background(ModalAccessibilityIsolator())
                .accessibilityAddTraits(.isModal)
                .accessibilityAction(.escape) { handleEscape() }
                .onKeyPress(.escape) {
                    handleEscape()
                    return .handled
                }
        }
        .environment(\.layoutDirection, .leftToRight)
        .allowsHitTesting(!phase.isClosing)
    }

    private func handleEscape() {
        if drawer.canGoBack {
            drawer.pop()
        } else {
            drawer.requestClose()
        }
    }

    /// Resolves the live origin frame (surviving keyboard dismiss & rotation).
    /// Returns `nil` when multiple titles are stacked so closing Title B never morphs into Title A's poster.
    private func validOrigin(_ origin: TitleDrawerOrigin?, in screen: CGSize) -> ResolvedDrawerOrigin? {
        guard drawer.stack.count <= 1, let origin else { return nil }
        let liveRect = origin.box.flatMap {
            $0.artFrame.width > 1 ? $0.artFrame : ($0.frame.width > 1 ? $0.frame : nil)
        } ?? origin.frame
        let screenRect = CGRect(origin: .zero, size: screen)
        guard liveRect.width > 1, liveRect.height > 1, liveRect.intersects(screenRect) else {
            return nil
        }
        return ResolvedDrawerOrigin(origin: origin, rect: liveRect)
    }

    /// The titles in the stack, laid out at the sheet/dialog's own size. Built once, then only moved by motion.
    @ViewBuilder
    private func pages(rest: CGRect, bottomInset: CGFloat) -> some View {
        ZStack(alignment: .topLeading) {
            PolarColors.titlePage
            if built {
                ForEach(drawer.stack) { entry in
                    let isTop = entry.id == drawer.topEntry?.id
                    DrawerPage(
                        entry: entry,
                        isTop: isTop,
                        model: model,
                        canGoBack: drawer.canGoBack,
                        drawer: drawer,
                        bottomInset: bottomInset,
                        languageCode: polarL10n.activeCode,
                        onDragChanged: dragChanged,
                        onDragEnded: { dy, predicted in dragEnded(dy: dy, predicted: predicted) }
                    )
                    .equatable()
                    .opacity(isTop ? 1 : 0)
                    .allowsHitTesting(isTop)
                    .accessibilityHidden(!isTop)
                    .transition(reduceMotion ? .opacity.animation(PolarMotion.reduced) : .opacity.animation(.easeInOut(duration: 0.16)))
                }
            }
        }
        .frame(width: max(0, rest.width), height: max(0, rest.height), alignment: .topLeading)
        .environment(\.drawerSettled, settled)
        .allowsHitTesting(!phase.isClosing)
    }

    // MARK: Phases

    private func begin() {
        // Always dismiss any active keyboard (e.g. opened from Search) so it never covers the drawer.
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        let wasPreviouslyAnimated = openProgress != 0 || openReveal != 0 || closeProgress != 0
        generation += 1
        let mine = generation

        closeSnapshot = nil
        pendingCloseVelocity = nil
        dragDy = 0
        crossedDismissThreshold = false
        closeProgress = 0
        openProgress = 0
        openReveal = 0
        poseTracker.latestPose = nil
        poseTracker.latestOpenProgress = 0
        poseTracker.latestOpenReveal = 0
        built = true
        phase = .opening
        // Hide the source poster slot immediately so no duplicate card sits behind the expanding poster.
        if !reduceMotion, drawer.origin?.image != nil {
            drawer.origin?.box?.hidden = true
        }

        let launch: @MainActor @Sendable () -> Void = {
            guard mine == generation else { return }
            if reduceMotion {
                withAnimation(PolarMotion.reduced, completionCriteria: .removed) {
                    openProgress = 1
                    openReveal = 1
                } completion: {
                    guard mine == generation else { return }
                    completeOpen()
                }
            } else {
                withAnimation(PolarMotion.titleOpen) {
                    openProgress = 1
                }
                withAnimation(PolarMotion.titleOpenReveal, completionCriteria: .removed) {
                    openReveal = 1
                } completion: {
                    guard mine == generation else { return }
                    completeOpen()
                }
            }
        }

        if reduceMotion {
            settled = true
        } else {
            settled = false
        }

        // Fresh mount starts at openProgress/openReveal == 0, so dispatch immediately on the next
        // runloop turn (eliminating any 16ms frozen launch frame). When hot-replacing an already-open
        // drawer, give the reset-to-0 commit one frame so SwiftUI never coalesces 1 -> 0 -> 1.
        if wasPreviouslyAnimated {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.016, execute: launch)
        } else {
            DispatchQueue.main.async(execute: launch)
        }

        // Safe fallback guarantees `settled = true` even when animations are disabled (e.g. UI tests).
        let fallbackDelay: Double = reduceMotion ? 0.30 : 0.70
        DispatchQueue.main.asyncAfter(deadline: .now() + fallbackDelay) {
            guard mine == generation else { return }
            completeOpen()
        }
    }

    private func completeOpen() {
        guard phase == .opening else { return }
        phase = .open
        settled = true
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }

    private func beginClose(rest: CGRect, screen: CGSize, overlayOrigin: CGPoint, isRegular: Bool) {
        guard !phase.isClosing else { return }
        let liveOrigin = validOrigin(drawer.origin, in: screen)

        // Capture the exact on-screen live pose (including mid-open or mid-settle interruption) for zero-jump handoff.
        let now: DrawerMotion.Pose
        switch phase {
        case .open:
            now = DrawerMotion.restedPose(rest: rest, isRegular: isRegular)
        case .dragging:
            now = DrawerMotion.dragged(dragDy, rest: rest, isRegular: isRegular)
        case .opening, .settling:
            now = poseTracker.latestPose ?? DrawerMotion.pose(
                openProgress: openProgress,
                openReveal: openReveal,
                closeProgress: closeProgress,
                phase: phase,
                dragDy: dragDy,
                origin: liveOrigin,
                rest: rest,
                isRegular: isRegular,
                reduceMotion: reduceMotion,
                hasSnapshot: false
            )
        case .closing:
            return
        }

        let flickVelocity = pendingCloseVelocity
        pendingCloseVelocity = nil

        // Capture instant (<0.5ms) GPU IOSurface snapshot of the visible card in exact window coordinates
        // (using `overlayOrigin` so safeAreaInsets.top is never double-applied).
        let capturedSnapshot = windowBox.captureSnapshot(of: now.rect, overlayOrigin: overlayOrigin)

        if !reduceMotion, liveOrigin != nil {
            drawer.origin?.box?.hidden = true
        }

        let closeAnimation: Animation
        let safetyDelay: Double
        if reduceMotion {
            closeAnimation = PolarMotion.reduced
            safetyDelay = 0.30
        } else if let resolved = liveOrigin {
            if let vPtsPerSec = flickVelocity {
                let target = resolved.rect
                let dist = max(
                    180,
                    hypot(target.midX - now.rect.midX, target.midY - now.rect.midY)
                        + abs(now.rect.height - target.height) * 0.35
                )
                let maxVel: Double = (target.midY >= now.rect.midY) ? 4.5 : 1.8
                let initialVelocity = min(maxVel, Double(vPtsPerSec / dist) * 0.65)
                closeAnimation = PolarMotion.titleCloseInteractive(initialVelocity: initialVelocity)
            } else {
                closeAnimation = PolarMotion.titleClose
            }
            safetyDelay = 0.80
        } else {
            closeAnimation = PolarMotion.titleCloseFallback
            safetyDelay = 0.65
        }

        generation += 1
        let mine = generation
        closeSnapshot = capturedSnapshot
        phase = .closing(
            from: now.rect,
            radius: now.radius,
            bottomRadius: now.bottomRadius,
            scrim: now.scrim,
            contentOpacity: now.content
        )

        // `closeProgress` is monotonically 0 -> 1 (only reset to 0 when idle/closed or before a fresh open).
        withAnimation(closeAnimation, completionCriteria: .removed) {
            closeProgress = 1
        } completion: {
            guard mine == generation else { return }
            finishCloseAndReset()
        }

        // Safety timeout guard in case SwiftUI drops a completion callback on dismissal or disabled animations.
        DispatchQueue.main.asyncAfter(deadline: .now() + safetyDelay) {
            guard mine == generation, phase.isClosing else { return }
            finishCloseAndReset()
        }
    }

    private func finishCloseAndReset() {
        guard phase.isClosing || drawer.isClosing else { return }
        generation += 1
        closeSnapshot = nil
        pendingCloseVelocity = nil
        drawer.finishClose()
        phase = .open
        openProgress = 1
        openReveal = 1
        closeProgress = 0
        dragDy = 0
        crossedDismissThreshold = false
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }

    private var dragDismissThreshold: CGFloat {
        guard verticalSizeClass == .compact, poseTracker.latestRestHeight > 0 else { return 120 }
        return min(120, poseTracker.latestRestHeight * 0.22)
    }

    private func dragChanged(_ dy: CGFloat) {
        let threshold = dragDismissThreshold
        switch phase {
        case .open, .dragging, .settling:
            generation += 1
            phase = .dragging
            let clamped = max(0, dy)
            dragDy = clamped
            let crossed = clamped > threshold
            if crossed != crossedDismissThreshold {
                crossedDismissThreshold = crossed
            }
        case .opening where poseTracker.latestOpenProgress >= 0.80:
            generation += 1
            openProgress = 1
            openReveal = 1
            settled = true
            phase = .dragging
            let clamped = max(0, dy)
            dragDy = clamped
            let crossed = clamped > threshold
            if crossed != crossedDismissThreshold {
                crossedDismissThreshold = crossed
            }
        default:
            break
        }
    }

    private func dragEnded(dy: CGFloat, predicted: CGFloat) {
        guard phase == .dragging else { return }
        let flung = predicted - dy > 140
        if dy > dragDismissThreshold || (flung && dy > 24) {
            pendingCloseVelocity = max(0, predicted - dy) * 2.0
            drawer.requestClose()
            return
        }
        crossedDismissThreshold = false
        if reduceMotion || dragDy <= 0.01 {
            dragDy = 0
            phase = .open
            return
        }
        generation += 1
        let mine = generation
        phase = .settling
        withAnimation(PolarMotion.titleSettle, completionCriteria: .removed) {
            dragDy = 0
        } completion: {
            guard mine == generation else { return }
            phase = .open
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.50) {
            guard mine == generation, phase == .settling else { return }
            phase = .open
        }
    }
}

private struct ResolvedDrawerOrigin {
    let origin: TitleDrawerOrigin
    let rect: CGRect
}

enum DrawerPhase: Equatable {
    case opening
    case open
    case dragging
    /// Let go short of closing: animating `dragDy` directly back to `0`.
    case settling
    /// Going back into the poster (or down) from where the sheet was drawn.
    case closing(
        from: CGRect,
        radius: CGFloat,
        bottomRadius: CGFloat,
        scrim: Double,
        contentOpacity: Double
    )

    var isClosing: Bool {
        if case .closing = self { return true }
        return false
    }
}

/// Non-observed per-frame live pose holder so mid-open / mid-settle close handoffs
/// capture the exact interpolated on-screen frame without triggering SwiftUI re-renders.
@MainActor
private final class LivePoseTracker {
    var latestPose: DrawerMotion.Pose?
    var latestOpenProgress: Double = 0
    var latestOpenReveal: Double = 0
    var latestRestHeight: CGFloat = 0
}

/// Holds a `<0.5ms` GPU IOSurface snapshot captured from the active `UIWindow` on close start.
@MainActor
private final class SnapshotBox {
    let view: UIView
    let baseSize: CGSize
    let capturedSize: CGSize
    let offsetInCard: CGPoint

    init(view: UIView, baseSize: CGSize, capturedSize: CGSize, offsetInCard: CGPoint) {
        self.view = view
        self.baseSize = baseSize
        self.capturedSize = capturedSize
        self.offsetInCard = offsetInCard
    }
}

/// Anchors a zero-size non-interactive view at the overlay's top-leading origin to convert
/// overlay rects into `UIWindow` coordinates and capture instant GPU snapshots.
@MainActor
private final class WindowAnchorBox {
    weak var anchorView: UIView?

    private func activeWindow() -> UIWindow? {
        if let window = anchorView?.window {
            return window
        }
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let active = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        return active?.windows.first(where: \.isKeyWindow) ?? active?.windows.first
    }

    func captureSnapshot(of rectInOverlay: CGRect, overlayOrigin: CGPoint) -> SnapshotBox? {
        guard rectInOverlay.width > 10, rectInOverlay.height > 10,
              let window = activeWindow()
        else {
            return nil
        }

        let rectInWindow = rectInOverlay.offsetBy(dx: overlayOrigin.x, dy: overlayOrigin.y)
        let clamped = rectInWindow.intersection(window.bounds)
        guard !clamped.isNull, !clamped.isEmpty, clamped.width > 10, clamped.height > 10 else {
            return nil
        }

        guard let snapshotView = window.resizableSnapshotView(
            from: clamped,
            afterScreenUpdates: false,
            withCapInsets: .zero
        ) else {
            return nil
        }

        return SnapshotBox(
            view: snapshotView,
            baseSize: rectInOverlay.size,
            capturedSize: clamped.size,
            offsetInCard: CGPoint(
                x: clamped.minX - rectInWindow.minX,
                y: clamped.minY - rectInWindow.minY
            )
        )
    }
}

private struct WindowAnchor: UIViewRepresentable {
    let box: WindowAnchorBox

    final class AnchorView: UIView {
        weak var box: WindowAnchorBox?

        override func didMoveToWindow() {
            super.didMoveToWindow()
            box?.anchorView = self
        }
    }

    func makeUIView(context: Context) -> AnchorView {
        let view = AnchorView(frame: .zero)
        view.backgroundColor = .clear
        view.isUserInteractionEnabled = false
        view.box = box
        box.anchorView = view
        return view
    }

    func updateUIView(_ uiView: AnchorView, context: Context) {
        uiView.box = box
        box.anchorView = uiView
    }
}

private struct SnapshotViewRepresentable: UIViewRepresentable {
    let snapshot: UIView

    final class ContainerView: UIView {
        weak var snapshotView: UIView?

        override func layoutSubviews() {
            super.layoutSubviews()
            if let snapshotView, snapshotView.frame != bounds {
                snapshotView.frame = bounds
            }
        }
    }

    func makeUIView(context: Context) -> ContainerView {
        let container = ContainerView()
        container.backgroundColor = .clear
        container.isUserInteractionEnabled = false
        container.clipsToBounds = false
        attach(snapshot, to: container)
        return container
    }

    func updateUIView(_ container: ContainerView, context: Context) {
        if container.snapshotView !== snapshot || snapshot.superview !== container {
            container.subviews.forEach { $0.removeFromSuperview() }
            attach(snapshot, to: container)
        }
        if container.bounds.size != .zero && snapshot.frame != container.bounds {
            snapshot.frame = container.bounds
        }
    }

    private func attach(_ view: UIView, to container: ContainerView) {
        view.removeFromSuperview()
        view.translatesAutoresizingMaskIntoConstraints = true
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.frame = container.bounds
        view.isUserInteractionEnabled = false
        container.addSubview(view)
        container.snapshotView = view
    }
}

/// Every frame of the sheet/dialog motion, driven by monotonic independent channels
/// `(openProgress, openReveal, closeProgress, dragDy)` via SwiftUI's `Animatable`.
private struct DrawerMotion: ViewModifier, Animatable {
    var openProgress: Double
    var openReveal: Double
    var closeProgress: Double
    var dragDy: CGFloat
    let phase: DrawerPhase
    let origin: ResolvedDrawerOrigin?
    let rest: CGRect
    let screen: CGSize
    let isRegular: Bool
    let reduceMotion: Bool
    let closeSnapshot: SnapshotBox?
    let windowBox: WindowAnchorBox
    let poseTracker: LivePoseTracker
    let onScrimTap: () -> Void

    nonisolated var animatableData: AnimatablePair<AnimatablePair<Double, Double>, AnimatablePair<Double, Double>> {
        get {
            AnimatablePair(
                AnimatablePair(openProgress, openReveal),
                AnimatablePair(closeProgress, Double(dragDy))
            )
        }
        set {
            openProgress = newValue.first.first
            openReveal = newValue.first.second
            closeProgress = newValue.second.first
            dragDy = CGFloat(newValue.second.second)
        }
    }

    static let compactSheetRadius: CGFloat = 15

    static func targetDim(isRegular: Bool) -> Double {
        isRegular ? 0.72 : 1.0
    }

    struct Pose {
        var rect: CGRect
        var radius: CGFloat
        var bottomRadius: CGFloat
        var scrim: Double
        var content: Double
        var surface: Double
        var ghost: Double
        /// How far the poster has gone over to its softened copy (0 sharp, 1 soft).
        var soft: Double
    }

    func body(content: Content) -> some View {
        let p = Self.pose(
            openProgress: openProgress,
            openReveal: openReveal,
            closeProgress: closeProgress,
            phase: phase,
            dragDy: dragDy,
            origin: origin,
            rest: rest,
            isRegular: isRegular,
            reduceMotion: reduceMotion,
            hasSnapshot: closeSnapshot != nil
        )
        let _ = {
            poseTracker.latestPose = p
            poseTracker.latestOpenProgress = openProgress
            poseTracker.latestOpenReveal = openReveal
            poseTracker.latestRestHeight = rest.height
        }()

        let isClosing = phase.isClosing
        let useSnapshot = isClosing && closeSnapshot != nil
        let targetDim = Self.targetDim(isRegular: isRegular)
        let scrimFraction = min(1, max(0, p.scrim / max(targetDim, 0.0001)))
        let s = p.rect.width / max(rest.width, 1)

        let restTopRadius: CGFloat = isRegular ? PolarRadii.dialog : Self.compactSheetRadius
        let restBottomRadius: CGFloat = isRegular ? PolarRadii.dialog : 0
        let cardShape = UnevenRoundedRectangle(
            topLeadingRadius: p.radius,
            bottomLeadingRadius: p.bottomRadius,
            bottomTrailingRadius: p.bottomRadius,
            topTrailingRadius: p.radius,
            style: .continuous
        )
        let restCardShape = UnevenRoundedRectangle(
            topLeadingRadius: restTopRadius,
            bottomLeadingRadius: restBottomRadius,
            bottomTrailingRadius: restBottomRadius,
            topTrailingRadius: restTopRadius,
            style: .continuous
        )

        let liveRect = useSnapshot ? rest : p.rect
        let liveShape = useSnapshot ? restCardShape : cardShape
        let liveScale = useSnapshot ? 1 : s

        ZStack(alignment: .topLeading) {
            WindowAnchor(box: windowBox)
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)

            // Pure black OLED dimming scrim — zero full-screen animated material blur.
            Color.black
                .opacity(min(1, max(0, p.scrim)))
                .frame(width: screen.width, height: screen.height)
                .contentShape(Rectangle())
                .onTapGesture(perform: onScrimTap)
                .allowsHitTesting(!isClosing)
                .accessibilityHidden(true)

            // Crisp lightweight iPad centered dialog elevation shadow faded cleanly by scrimFraction.
            if isRegular, scrimFraction > 0.01, p.rect.width > 1, p.rect.height > 1 {
                cardShape
                    .fill(PolarColors.titlePage)
                    .frame(width: p.rect.width, height: p.rect.height)
                    .shadow(color: Color.black.opacity(0.55), radius: 28, x: 0, y: 18)
                    .opacity(scrimFraction)
                    .offset(x: p.rect.minX, y: p.rect.minY)
                    .allowsHitTesting(false)
            }

            // Live drawer card container (keeps `content` structural identity constant across phases;
            // frozen & culled at opacity 0 during snapshot-driven close so the live tree does 0 work per frame).
            ZStack(alignment: .topLeading) {
                if !useSnapshot {
                    if isClosing {
                        // Live fallback close (when window snapshot unavailable): poster behind fading content.
                        if p.ghost > 0.001, let resolved = origin, let image = resolved.origin.image {
                            ghost(image, soft: resolved.origin.softened.image, pose: p, poster: resolved.rect)
                                .allowsHitTesting(false)
                        } else if p.content > 0.001 {
                            PolarColors.titlePage
                                .frame(width: max(1, liveRect.width), height: max(1, liveRect.height))
                                .opacity(p.content)
                                .allowsHitTesting(false)
                        }
                    } else if p.surface > 0.001 {
                        // Opening: solid card base behind blooming content so Home never bleeds through.
                        PolarColors.titlePage
                            .frame(width: max(1, liveRect.width), height: max(1, liveRect.height))
                            .opacity(p.surface)
                            .allowsHitTesting(false)
                    }
                }

                content
                    .scaleEffect(liveScale, anchor: .topLeading)
                    .opacity(useSnapshot ? 0 : p.content)
                    .allowsHitTesting(!useSnapshot && !isClosing)

                // Opening poster ghost on top of blooming content (dissolves cleanly 155ms -> 215ms).
                if !useSnapshot, !isClosing, p.ghost > 0.001, let resolved = origin, let image = resolved.origin.image {
                    ghost(image, soft: resolved.origin.softened.image, pose: p, poster: resolved.rect)
                        .allowsHitTesting(false)
                }
            }
            .frame(width: max(1, liveRect.width), height: max(1, liveRect.height), alignment: .topLeading)
            .clipShape(liveShape)
            .overlay {
                if !useSnapshot, isRegular, scrimFraction > 0.01, liveRect.width > 1, liveRect.height > 1 {
                    liveShape
                        .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.5)
                        .opacity(scrimFraction)
                        .allowsHitTesting(false)
                }
            }
            .offset(x: liveRect.minX, y: liveRect.minY)
            .opacity(useSnapshot ? 0 : 1)
            .allowsHitTesting(!useSnapshot && !isClosing)

            // Lightweight GPU IOSurface closing card: ONLY poster backing + single texture snapshot.
            if let snap = closeSnapshot, isClosing {
                let snapScale = p.rect.width / max(snap.baseSize.width, 1)
                let bottomUncapturedHeight = max(0, snap.baseSize.height - snap.offsetInCard.y - snap.capturedSize.height)

                ZStack(alignment: .topLeading) {
                    if p.ghost > 0.001, let resolved = origin, let image = resolved.origin.image {
                        ghost(image, soft: resolved.origin.softened.image, pose: p, poster: resolved.rect)
                    } else if p.content > 0.001 {
                        PolarColors.titlePage
                            .frame(width: max(1, p.rect.width), height: max(1, p.rect.height))
                            .opacity(p.content)
                    }

                    if p.content > 0.001 {
                        SnapshotViewRepresentable(snapshot: snap.view)
                            .frame(
                                width: max(1, snap.capturedSize.width),
                                height: max(1, snap.capturedSize.height),
                                alignment: .topLeading
                            )
                            .scaleEffect(snapScale, anchor: .topLeading)
                            .offset(
                                x: snap.offsetInCard.x * snapScale,
                                y: snap.offsetInCard.y * snapScale
                            )
                            .opacity(p.content)

                        if bottomUncapturedHeight > 0.5 {
                            PolarColors.titlePage
                                .frame(
                                    width: max(1, snap.baseSize.width * snapScale),
                                    height: bottomUncapturedHeight * snapScale
                                )
                                .offset(y: (snap.offsetInCard.y + snap.capturedSize.height) * snapScale)
                                .opacity(p.content)
                        }
                    }
                }
                .frame(width: max(1, p.rect.width), height: max(1, p.rect.height), alignment: .topLeading)
                .clipShape(cardShape)
                .overlay {
                    if isRegular, scrimFraction > 0.01, p.rect.width > 1, p.rect.height > 1 {
                        cardShape
                            .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.5)
                            .opacity(scrimFraction)
                    }
                }
                .offset(x: p.rect.minX, y: p.rect.minY)
                .allowsHitTesting(false)
            }
        }
        .frame(width: screen.width, height: screen.height, alignment: .topLeading)
        .allowsHitTesting(!isClosing)
    }

    /// The poster covering the card (aspect-filled, centred in card-local coordinates), its softened copy
    /// crossfading in/out cleanly without per-frame layout.
    @ViewBuilder
    private func ghost(_ image: UIImage, soft: UIImage?, pose p: Pose, poster: CGRect) -> some View {
        let g = max(p.rect.width / max(poster.width, 1), p.rect.height / max(poster.height, 1))
        let dx = p.rect.width / 2 - poster.width / 2
        let dy = p.rect.height / 2 - poster.height / 2
        ZStack {
            Image(uiImage: image)
                .resizable()
                .scaledToFill()
                .frame(width: poster.width, height: poster.height)
                .clipped()
            if let soft, p.soft > 0.001 {
                Image(uiImage: soft)
                    .resizable()
                    .interpolation(.medium)
                    .scaledToFill()
                    .frame(width: poster.width, height: poster.height)
                    .clipped()
                    .opacity(p.soft)
            }
        }
        .scaleEffect(g)
        .offset(x: dx, y: dy)
        .opacity(p.ghost)
    }

    // MARK: Curves

    /// Linear between `t0` and `t1` in `0...1`, held before and after.
    static func ramp(_ t: Double, _ t0: Double, _ t1: Double, _ from: Double, _ to: Double) -> Double {
        if t <= t0 { return from }
        if t >= t1 { return to }
        return from + (to - from) * (t - t0) / (t1 - t0)
    }

    /// Cubic C¹ Hermite smoothstep between `t0` and `t1`.
    static func smoothstep(_ t: Double, _ t0: Double, _ t1: Double) -> Double {
        let u = min(1, max(0, (t - t0) / max(0.0001, t1 - t0)))
        return u * u * (3 - 2 * u)
    }

    static func restedPose(rest: CGRect, isRegular: Bool) -> Pose {
        let restTopRadius: CGFloat = isRegular ? PolarRadii.dialog : compactSheetRadius
        let restBottomRadius: CGFloat = isRegular ? PolarRadii.dialog : 0
        return Pose(
            rect: rest,
            radius: restTopRadius,
            bottomRadius: restBottomRadius,
            scrim: targetDim(isRegular: isRegular),
            content: 1,
            surface: 0,
            ghost: 0,
            soft: 0
        )
    }

    static func pose(
        openProgress rawOpen: Double,
        openReveal rawReveal: Double,
        closeProgress rawClose: Double,
        phase: DrawerPhase,
        dragDy: CGFloat,
        origin: ResolvedDrawerOrigin?,
        rest: CGRect,
        isRegular: Bool,
        reduceMotion: Bool,
        hasSnapshot: Bool
    ) -> Pose {
        let targetDim = targetDim(isRegular: isRegular)
        let restTopRadius: CGFloat = isRegular ? PolarRadii.dialog : compactSheetRadius
        let rested = restedPose(rest: rest, isRegular: isRegular)

        switch phase {
        case .open:
            return rested

        case .opening:
            let p = min(1, max(0, rawOpen))
            let r = min(1, max(0, rawReveal))
            if reduceMotion {
                var pose = rested
                pose.scrim = p * targetDim
                pose.content = p
                pose.surface = p
                return pose
            }
            guard let resolved = origin else {
                var pose = rested
                if isRegular {
                    let scale = 0.94 + 0.06 * p
                    let w = rest.width * scale
                    let h = rest.height * scale
                    pose.rect = CGRect(
                        x: rest.midX - w / 2,
                        y: rest.midY - h / 2 + CGFloat(1 - p) * 24,
                        width: max(1, w),
                        height: max(1, h)
                    )
                } else {
                    pose.rect = rest.offsetBy(dx: 0, dy: CGFloat(1 - p) * rest.height)
                    pose.bottomRadius = p >= 0.999 ? 0 : restTopRadius
                }
                pose.scrim = ramp(p, 0.00, 0.86, 0.0, targetDim)
                pose.content = ramp(p, 0.0, 0.45, 0.0, 1.0)
                pose.surface = 1.0
                return pose
            }
            let cornerRadius = lerp(resolved.origin.cornerRadius, restTopRadius, p)
            let bottomRadius = isRegular ? cornerRadius : (p >= 0.999 ? 0 : cornerRadius)
            return Pose(
                rect: lerp(resolved.rect, rest, p),
                radius: cornerRadius,
                bottomRadius: bottomRadius,
                scrim: ramp(p, 0.00, 0.86, 0.0, targetDim),
                content: r,
                surface: 1.0,
                ghost: resolved.origin.image != nil ? ramp(p, 0.70, 0.85, 1.0, 0.0) : 0.0,
                soft: ramp(p, 0.14, 0.58, 0.0, 1.0)
            )

        case .dragging, .settling:
            return dragged(dragDy, rest: rest, isRegular: isRegular)

        case .closing(let from, let fromRadius, let fromBottomRadius, let fromScrim, let fromContentOpacity):
            let p = min(1, max(0, rawClose))
            let baseContent = hasSnapshot ? 1.0 : fromContentOpacity
            if reduceMotion {
                var pose = rested
                pose.rect = from
                pose.radius = fromRadius
                pose.bottomRadius = fromBottomRadius
                pose.scrim = fromScrim * (1 - p)
                pose.content = baseContent * (1 - p)
                pose.surface = 0
                pose.ghost = 0
                pose.soft = 0
                return pose
            }
            if let resolved = origin {
                let target = resolved.rect
                let cx = lerp(from.midX, target.midX, p)
                let cy = lerp(from.midY, target.midY, p)

                // Adaptive inward detach: scale leads translation on [x] tap, smoothly attenuated after drag.
                let dragScale = from.width / max(rest.width, 1)
                let detachBudget = min(1.0, max(0.0, Double((dragScale - 0.88) / 0.12)))
                let detach = Foundation.tanh(p / 0.08)
                let aW = 0.03 + 0.11 * detachBudget
                let aH = 0.11 * detachBudget
                let pW = p + (1 - p) * aW * detach
                let pH = p + (1 - p) * aH * detach
                let w = max(1, lerp(from.width, target.width, pW))
                let h = max(1, lerp(from.height, target.height, pH))
                let rect = CGRect(x: cx - w / 2, y: cy - h / 2, width: w, height: h)

                let targetRadius = resolved.origin.cornerRadius
                let topRadius = lerp(fromRadius, targetRadius, pW)
                let bottomRadius = fromBottomRadius < fromRadius - 0.5
                    ? lerp(fromBottomRadius, topRadius, smoothstep(p, 0.0, 0.14))
                    : lerp(fromBottomRadius, targetRadius, pW)

                let hasPoster = resolved.origin.image != nil
                return Pose(
                    rect: rect,
                    radius: topRadius,
                    bottomRadius: bottomRadius,
                    scrim: fromScrim * (1 - smoothstep(p, 0.0, 0.76)),
                    content: baseContent * (1 - smoothstep(p, 0.28, 0.86)),
                    surface: 0.0,
                    ghost: hasPoster ? 1.0 : 0.0,
                    soft: 1 - smoothstep(p, 0.48, 0.90)
                )
            }

            // Fallback close (no source card on screen: nested stack or scrolled off-screen).
            var pose = rested
            if isRegular {
                let scale = 1 - 0.06 * p
                let w = from.width * scale
                let h = from.height * scale
                pose.rect = CGRect(
                    x: from.midX - w / 2,
                    y: from.midY - h / 2 + CGFloat(p) * 32,
                    width: max(1, w),
                    height: max(1, h)
                )
                pose.radius = fromRadius
                pose.bottomRadius = fromBottomRadius
                pose.content = baseContent * (1 - smoothstep(p, 0.0, 0.85))
            } else {
                let lift = from.minY - rest.minY
                pose.rect = CGRect(
                    x: from.minX,
                    y: rest.minY + lerp(lift, rest.height + 40, p),
                    width: from.width,
                    height: from.height
                )
                pose.radius = fromRadius
                pose.bottomRadius = fromBottomRadius < fromRadius - 0.5
                    ? lerp(fromBottomRadius, fromRadius, smoothstep(p, 0.0, 0.14))
                    : fromBottomRadius
                pose.content = baseContent * (1 - smoothstep(p, 0.25, 0.95))
            }
            pose.scrim = fromScrim * (1 - smoothstep(p, 0.0, 0.85))
            pose.surface = 0
            pose.ghost = 0
            pose.soft = 0
            return pose
        }
    }

    /// The sheet under a finger `dy` down: following it at 0.62, shrinking toward the middle.
    static func dragged(_ dy: CGFloat, rest: CGRect, isRegular: Bool) -> Pose {
        let clampedDy = max(0, dy)
        let s = 1 - 0.2 * min(1, clampedDy / 420)
        let away = Double(min(1, clampedDy / 260))
        let w = rest.width * s
        let h = rest.height * s
        let radius: CGFloat = isRegular ? PolarRadii.dialog : compactSheetRadius
        let bottomRadius: CGFloat = isRegular
            ? radius
            : (clampedDy > 0.5 ? radius * min(1, clampedDy / 24) : 0)
        return Pose(
            rect: CGRect(x: rest.minX + (rest.width - w) / 2, y: rest.minY + clampedDy * 0.62, width: w, height: h),
            radius: radius,
            bottomRadius: bottomRadius,
            scrim: targetDim(isRegular: isRegular) * (1 - 0.85 * away),
            content: 1,
            surface: 0,
            ghost: 0,
            soft: 0
        )
    }

    private static func lerp(_ a: CGFloat, _ b: CGFloat, _ t: Double) -> CGFloat {
        a + (b - a) * CGFloat(t)
    }

    private static func lerp(_ a: CGRect, _ b: CGRect, _ t: Double) -> CGRect {
        CGRect(
            x: lerp(a.minX, b.minX, t),
            y: lerp(a.minY, b.minY, t),
            width: max(lerp(a.width, b.width, t), 1),
            height: max(lerp(a.height, b.height, t), 1)
        )
    }
}

/// Marks the drawer's immediate UIKit container `accessibilityViewIsModal = true` so VoiceOver cannot reach
/// the underlying `UITabBarController` while the sheet is open, without touching higher ancestors that host
/// `PolarToastOverlay` (`#19` P1.7).
private struct ModalAccessibilityIsolator: UIViewRepresentable {
    final class IsolatorView: UIView {
        private struct SavedModalState {
            weak var view: UIView?
            let previous: Bool
        }

        private var savedAncestors: [SavedModalState] = []

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil {
                applyModalIsolation()
            } else {
                restoreModalIsolation()
            }
        }

        override func willMove(toWindow newWindow: UIWindow?) {
            if newWindow == nil {
                restoreModalIsolation()
            }
            super.willMove(toWindow: newWindow)
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            if window != nil {
                applyModalIsolation()
            }
        }

        func applyModalIsolation() {
            accessibilityViewIsModal = true
            if let target = superview {
                if !savedAncestors.contains(where: { $0.view === target }) {
                    savedAncestors.append(SavedModalState(view: target, previous: target.accessibilityViewIsModal))
                }
                target.accessibilityViewIsModal = true
            }
        }

        func restoreModalIsolation() {
            accessibilityViewIsModal = false
            for entry in savedAncestors {
                entry.view?.accessibilityViewIsModal = entry.previous
            }
            savedAncestors.removeAll()
        }
    }

    func makeUIView(context: Context) -> IsolatorView {
        let v = IsolatorView()
        v.isUserInteractionEnabled = false
        v.backgroundColor = .clear
        v.accessibilityViewIsModal = true
        return v
    }

    func updateUIView(_ uiView: IsolatorView, context: Context) {
        if uiView.window != nil {
            uiView.applyModalIsolation()
        }
    }

    static func dismantleUIView(_ uiView: IsolatorView, coordinator: ()) {
        uiView.restoreModalIsolation()
    }
}

/// One title in the sheet/dialog. Equatable on what it shows, so nothing around it builds the title again.
private struct DrawerPage: View, Equatable {
    let entry: TitleDrawerEntry
    let isTop: Bool
    @Bindable var model: AppModel
    let canGoBack: Bool
    let drawer: TitleDrawerCoordinator
    let bottomInset: CGFloat
    let languageCode: String
    let onDragChanged: (CGFloat) -> Void
    let onDragEnded: (CGFloat, CGFloat) -> Void

    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.entry.id == b.entry.id
            && a.isTop == b.isTop
            && a.canGoBack == b.canGoBack
            && a.languageCode == b.languageCode
            && abs(a.bottomInset - b.bottomInset) < 0.5
    }

    var body: some View {
        TitleDetailView(
            card: entry.card,
            anime: entry.anime,
            model: model,
            inDrawer: true,
            isTop: isTop,
            onClose: { drawer.requestClose() },
            onBack: canGoBack && isTop ? { drawer.pop() } : nil,
            onDragChanged: onDragChanged,
            onDragEnded: onDragEnded,
            initialSeason: entry.initialSeason,
            initialEpisode: entry.initialEpisode,
            initialVideoId: entry.initialVideoId,
            drawerBottomInset: bottomInset
        )
    }
}
