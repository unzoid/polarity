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
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.layoutDirection) private var appLayoutDirection
    @Environment(\.polarL10n) private var polarL10n
    @Environment(\.polarToast) private var toastCenter

    @State private var phase: DrawerPhase = .opening
    @State private var openProgress: Double = 0
    @State private var openBase: Double = 0
    @State private var openTarget: Double = 1
    @State private var openReveal: Double = 0
    @State private var openRevealBase: Double = 0
    @State private var openRevealTarget: Double = 1
    @State private var closeProgress: Double = 0
    @State private var closeBase: Double = 0
    @State private var closeTarget: Double = 1
    @State private var detachFadeProgress: Double = 0
    @State private var detachFadeBase: Double = 0
    @State private var detachFadeTarget: Double = 1
    @State private var isDetachFadeActive = false
    @State private var isOpenRevealActive = false
    @State private var settleProgress: Double = 0
    @State private var settleBase: Double = 0
    @State private var settleTarget: Double = 1
    @State private var dragBlendProgress: Double = 0
    @State private var dragBlendBase: Double = 0
    @State private var dragBlendTarget: Double = 1
    @State private var interactiveDragDy: CGFloat = 0
    @State private var dragBaseDy: CGFloat = 0
    @State private var dragGestureStartDy: CGFloat = 0
    @State private var crossedDismissThreshold = false
    @State private var built = false
    @State private var settled = false
    @State private var hasMountedOverlay = false
    @State private var generation = 0
    @State private var closeSnapshot: SnapshotBox?
    @State private var pendingCloseVelocity: CGFloat?
    @State private var windowBox = WindowAnchorBox()
    @State private var poseTracker = LivePoseTracker()
    @State private var launchTask: Task<Void, Never>?
    @State private var openRevealDelayTask: Task<Void, Never>?
    @State private var openFallbackTask: Task<Void, Never>?
    @State private var closeSafetyTask: Task<Void, Never>?
    @State private var settleSafetyTask: Task<Void, Never>?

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
            let _ = {
                poseTracker.latestRest = rest
                poseTracker.latestRestHeight = rest.height
                poseTracker.latestIsRegular = isRegular
            }()
            let geoGlobal = geo.frame(in: .global)
            let overlayOrigin = CGPoint(
                x: geoGlobal.minX - geo.safeAreaInsets.leading,
                y: geoGlobal.minY - geo.safeAreaInsets.top
            )
            let canTrackOrigin = drawer.stack.count <= 1 && !drawer.isOriginDetached
            let bottomInset: CGFloat = isRegular ? 0 : max(0, geo.safeAreaInsets.bottom)

            pages(rest: rest, bottomInset: bottomInset)
                .environment(\.layoutDirection, appLayoutDirection)
                .modifier(DrawerMotion(
                    openProgress: openProgress,
                    openBase: openBase,
                    openTarget: openTarget,
                    openReveal: openReveal,
                    openRevealBase: openRevealBase,
                    openRevealTarget: openRevealTarget,
                    isOpenRevealActive: isOpenRevealActive,
                    closeProgress: closeProgress,
                    closeBase: closeBase,
                    closeTarget: closeTarget,
                    detachFadeProgress: detachFadeProgress,
                    detachFadeBase: detachFadeBase,
                    detachFadeTarget: detachFadeTarget,
                    isDetachFadeActive: isDetachFadeActive,
                    settleProgress: settleProgress,
                    settleBase: settleBase,
                    settleTarget: settleTarget,
                    dragBlendProgress: dragBlendProgress,
                    dragBlendBase: dragBlendBase,
                    dragBlendTarget: dragBlendTarget,
                    interactiveDragDy: interactiveDragDy,
                    phase: phase,
                    origin: drawer.origin,
                    canTrackOrigin: canTrackOrigin,
                    overlayOrigin: overlayOrigin,
                    rest: rest,
                    screen: screen,
                    isRegular: isRegular,
                    colorScheme: colorScheme,
                    reduceMotion: reduceMotion,
                    closeSnapshot: closeSnapshot,
                    windowBox: windowBox,
                    poseTracker: poseTracker,
                    onScrimTap: { drawer.requestClose() },
                    onCloseDetached: { triggerCloseDetach(rest: rest, isRegular: isRegular) }
                ))
                .ignoresSafeArea()
                .allowsHitTesting(!phase.isClosing)
                .onAppear {
                    hasMountedOverlay = true
                    if drawer.isClosing {
                        beginClose(rest: rest, screen: screen, overlayOrigin: overlayOrigin, isRegular: isRegular)
                    } else {
                        begin(immediate: false, rest: rest, isRegular: isRegular)
                    }
                }
                .onDisappear {
                    cancelAllTasks()
                }
                .onChange(of: drawer.openCount) { _, _ in
                    begin(immediate: hasMountedOverlay, rest: rest, isRegular: isRegular)
                }
                .onChange(of: drawer.stack.count) { oldCount, newCount in
                    if oldCount != newCount && newCount > 0 {
                        UIAccessibility.post(notification: .screenChanged, argument: nil)
                    }
                }
                .onChange(of: drawer.closingToken) { _, _ in
                    if drawer.isClosing {
                        beginClose(rest: rest, screen: screen, overlayOrigin: overlayOrigin, isRegular: isRegular)
                    }
                }
                .onChange(of: drawer.isClosing) { _, closing in
                    if closing {
                        beginClose(rest: rest, screen: screen, overlayOrigin: overlayOrigin, isRegular: isRegular)
                    }
                }
                .onChange(of: drawer.cancelCloseToken) { _, _ in
                    cancelCloseToOpen(rest: rest, isRegular: isRegular)
                }
                .onChange(of: drawer.originDetachToken) { _, _ in
                    if drawer.isOriginDetached && phase.isClosing {
                        triggerCloseDetach(rest: rest, isRegular: isRegular)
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

    /// Resolves the live origin rect in overlay-local coordinates right now.
    /// Returns `nil` when multiple titles are stacked so closing Title B never morphs into Title A's poster.
    private func resolveLiveOriginRect(
        forClose: Bool,
        screen: CGSize,
        overlayOrigin: CGPoint
    ) -> CGRect? {
        DrawerMotion.resolveLiveOriginRect(
            origin: drawer.origin,
            canTrackOrigin: drawer.stack.count <= 1 && !drawer.isOriginDetached,
            forClose: forClose,
            screen: screen,
            overlayOrigin: overlayOrigin,
            overlayView: windowBox.mountedOverlayView
        )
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
                    .animation(
                        reduceMotion
                            ? PolarMotion.reduced
                            : (isTop ? .easeOut(duration: 0.14) : .easeIn(duration: 0.18)),
                        value: isTop
                    )
                    .allowsHitTesting(isTop)
                    .accessibilityHidden(!isTop)
                    .transition(reduceMotion ? .opacity.animation(PolarMotion.reduced) : .opacity.animation(.easeOut(duration: 0.16)))
                }
            }
        }
        .frame(width: max(0, rest.width), height: max(0, rest.height), alignment: .topLeading)
        .environment(\.drawerSettled, settled)
        .allowsHitTesting(!phase.isClosing)
    }

    // MARK: Phases

    private func cancelAllTasks() {
        launchTask?.cancel()
        launchTask = nil
        openRevealDelayTask?.cancel()
        openRevealDelayTask = nil
        openFallbackTask?.cancel()
        openFallbackTask = nil
        closeSafetyTask?.cancel()
        closeSafetyTask = nil
        settleSafetyTask?.cancel()
        settleSafetyTask = nil
    }

    private func begin(immediate: Bool, rest: CGRect, isRegular: Bool) {
        let isResumingSameCard = phase.isClosing && drawer.lastOpenKind == .resumeFromClose
        cancelAllTasks()
        generation += 1
        let mine = generation

        pendingCloseVelocity = nil
        interactiveDragDy = 0
        dragBaseDy = 0
        dragGestureStartDy = 0
        crossedDismissThreshold = false
        isDetachFadeActive = false
        poseTracker.closeDetachLatch = nil
        poseTracker.detachAnimationScheduled = false
        built = true

        if isResumingSameCard {
            // Re-tapping the SAME card mid-close: seamlessly reverse from exact live pose without
            // wiping the GPU snapshot, tearing down `TitleDetailView`, or introducing any 16ms delay.
            let livePose = poseTracker.latestPose ?? DrawerMotion.restedPose(rest: rest, isRegular: isRegular)
            if reduceMotion {
                closeSnapshot = nil
            }
            if !reduceMotion, drawer.origin?.hasVisualBacking == true {
                drawer.origin?.box?.hidden = true
            }
            isOpenRevealActive = true
            settled = true
            phase = .resuming(from: livePose)

            let startOpen = poseTracker.latestOpenProgress
            let nextOpenTarget = floor(max(openProgress, startOpen)) + 1.0
            openBase = startOpen
            openTarget = nextOpenTarget

            let anim = reduceMotion ? PolarMotion.reduced : PolarMotion.titleOpen
            withAnimation(anim, completionCriteria: .removed) {
                openProgress = nextOpenTarget
            } completion: {
                guard mine == generation else { return }
                completeOpen()
            }

            scheduleOpenFallback(mine: mine, delayMs: reduceMotion ? 320 : 750)
            return
        }

        // Fresh open (either initial mount or switching to a different card mid-open/mid-close).
        closeSnapshot = nil
        poseTracker.latestPose = nil
        poseTracker.lastValidTargetRect = nil
        isOpenRevealActive = reduceMotion
        settled = reduceMotion
        phase = .opening

        // Hide the source poster slot immediately so no duplicate card sits behind the expanding poster.
        if !reduceMotion, drawer.origin?.image != nil {
            drawer.origin?.box?.hidden = true
        }

        let startOpen = immediate ? poseTracker.latestOpenProgress : openProgress
        let nextOpenTarget = immediate ? (floor(max(openProgress, startOpen)) + 1.0) : (startOpen + 1.0)
        openBase = startOpen
        openTarget = nextOpenTarget

        let startReveal = immediate ? poseTracker.latestOpenReveal : openReveal
        let nextRevealTarget = immediate ? (floor(max(openReveal, startReveal)) + 1.0) : (startReveal + 1.0)
        openRevealBase = startReveal
        openRevealTarget = nextRevealTarget

        let launch: @MainActor @Sendable () -> Void = {
            guard mine == generation else { return }
            if reduceMotion {
                isOpenRevealActive = true
                withAnimation(PolarMotion.reduced, completionCriteria: .removed) {
                    openProgress = nextOpenTarget
                    openReveal = nextRevealTarget
                } completion: {
                    guard mine == generation else { return }
                    completeOpen()
                }
            } else {
                withAnimation(PolarMotion.titleOpen) {
                    openProgress = nextOpenTarget
                }
                // Cancellable 180ms delay mirrors `PolarMotion.titleOpenReveal` exactly while
                // ensuring rapid Card A -> Card B switches cancel Card A's queued reveal cleanly.
                openRevealDelayTask?.cancel()
                openRevealDelayTask = Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(180))
                    guard !Task.isCancelled, mine == generation, phase == .opening else { return }
                    let liveReveal = poseTracker.latestOpenReveal
                    let revealTarget = floor(max(openReveal, liveReveal)) + 1.0
                    openRevealBase = liveReveal
                    openRevealTarget = revealTarget
                    isOpenRevealActive = true
                    withAnimation(
                        .timingCurve(0.35, 0.0, 0.65, 1.0, duration: 0.34),
                        completionCriteria: .removed
                    ) {
                        openReveal = revealTarget
                    } completion: {
                        guard mine == generation else { return }
                        completeOpen()
                    }
                }
            }
        }

        if immediate {
            // Layout is already committed: launch synchronously on the tap frame with zero 16ms delay.
            launch()
        } else {
            // Brand-new mount: yield one MainActor turn so SwiftUI commits the initial p=0 frame first.
            launchTask = Task { @MainActor in
                guard !Task.isCancelled, mine == generation else { return }
                launch()
            }
        }

        scheduleOpenFallback(mine: mine, delayMs: reduceMotion ? 320 : 750)
    }

    private func scheduleOpenFallback(mine: Int, delayMs: Int) {
        openFallbackTask?.cancel()
        openFallbackTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(delayMs))
            guard !Task.isCancelled, mine == generation else { return }
            completeOpen()
        }
    }

    private func cancelCloseToOpen(rest: CGRect, isRegular: Bool) {
        guard phase.isClosing else { return }
        cancelAllTasks()
        generation += 1
        let mine = generation

        let livePose = poseTracker.latestPose ?? DrawerMotion.restedPose(rest: rest, isRegular: isRegular)
        closeSnapshot = nil
        pendingCloseVelocity = nil
        isDetachFadeActive = false
        isOpenRevealActive = true
        poseTracker.closeDetachLatch = nil
        poseTracker.detachAnimationScheduled = false
        interactiveDragDy = 0
        dragBaseDy = 0
        dragGestureStartDy = 0
        crossedDismissThreshold = false
        settled = true
        phase = .resuming(from: livePose)

        let startOpen = poseTracker.latestOpenProgress
        let nextOpenTarget = floor(max(openProgress, startOpen)) + 1.0
        openBase = startOpen
        openTarget = nextOpenTarget

        let anim = reduceMotion ? PolarMotion.reduced : PolarMotion.titleOpen
        withAnimation(anim, completionCriteria: .removed) {
            openProgress = nextOpenTarget
        } completion: {
            guard mine == generation else { return }
            completeOpen()
        }

        scheduleOpenFallback(mine: mine, delayMs: reduceMotion ? 320 : 750)
    }

    private func completeOpen() {
        guard phase.isOpeningOrResuming else { return }
        openRevealDelayTask?.cancel()
        openRevealDelayTask = nil
        openFallbackTask?.cancel()
        openFallbackTask = nil
        closeSnapshot = nil
        isDetachFadeActive = false
        isOpenRevealActive = true
        poseTracker.closeDetachLatch = nil
        poseTracker.detachAnimationScheduled = false
        phase = .open
        settled = true
        UIAccessibility.post(notification: .screenChanged, argument: nil)
    }

    /// Starts a smooth, self-contained `0 -> 1` in-place detach dissolve (160ms `.easeOut`,
    /// 140ms under Reduce Motion) from the exact latest rendered pose whenever the source card
    /// scrolls off-screen, behind chrome, recycles, or the user switches tabs mid-close.
    /// Taking over close completion ensures zero opacity/scale pop even if detaching late (`normClose > 0.92`).
    private func triggerCloseDetach(rest: CGRect, isRegular: Bool) {
        guard phase.isClosing, !isDetachFadeActive else { return }

        if poseTracker.closeDetachLatch == nil {
            let anchorPose = poseTracker.latestPose ?? DrawerMotion.restedPose(rest: rest, isRegular: isRegular)
            let fallbackSize = poseTracker.lastValidTargetRect?.size
                ?? drawer.origin?.frame.size
                ?? CGSize(width: 120, height: 180)
            poseTracker.closeDetachLatch = LivePoseTracker.DetachLatch(
                startPose: anchorPose,
                posterSize: fallbackSize
            )
        }
        poseTracker.detachAnimationScheduled = true
        drawer.origin?.box?.hidden = false

        closeSafetyTask?.cancel()
        closeSafetyTask = nil
        generation += 1
        let mine = generation

        let liveDetach = poseTracker.latestDetachFadeProgress
        let nextDetachTarget = floor(max(detachFadeProgress, liveDetach)) + 1.0
        detachFadeBase = liveDetach
        detachFadeTarget = nextDetachTarget
        isDetachFadeActive = true

        let anim: Animation = reduceMotion ? PolarMotion.reduced : .easeOut(duration: 0.16)
        withAnimation(anim, completionCriteria: .removed) {
            detachFadeProgress = nextDetachTarget
        } completion: {
            guard mine == generation else { return }
            finishCloseAndReset()
        }

        closeSafetyTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(360))
            guard !Task.isCancelled, mine == generation, phase.isClosing else { return }
            finishCloseAndReset()
        }
    }

    private func beginClose(rest: CGRect, screen: CGSize, overlayOrigin: CGPoint, isRegular: Bool) {
        guard !phase.isClosing else { return }
        cancelAllTasks()

        let initialTarget = resolveLiveOriginRect(forClose: true, screen: screen, overlayOrigin: overlayOrigin)
        let hadOrigin = initialTarget != nil

        // Capture the exact on-screen live pose (including mid-open, mid-resume, or mid-settle) for zero-jump handoff.
        let now: DrawerMotion.Pose
        switch phase {
        case .open:
            now = DrawerMotion.restedPose(rest: rest, isRegular: isRegular)
        case .dragging:
            now = poseTracker.latestPose ?? DrawerMotion.dragged(interactiveDragDy, rest: rest, isRegular: isRegular)
        case .opening, .resuming, .settling:
            now = poseTracker.latestPose ?? DrawerMotion.restedPose(rest: rest, isRegular: isRegular)
        case .closing:
            return
        }

        let flickVelocity = pendingCloseVelocity
        pendingCloseVelocity = nil

        // Capture instant (<0.5ms) GPU IOSurface snapshot of the drawer's own isolated container UIView
        // (never the full UIWindow, so overlapping PolarToastOverlay banners never bake into the poster).
        // Skip capture if closing mid-open before detail content has started fading in; reuse an existing
        // resume snapshot if closing again immediately on frame 0 of a same-card reversal.
        let effectiveContentOpacity = max(now.content, now.resumeSnapshot)
        let capturedSnapshot: SnapshotBox?
        if now.content <= 0.02, now.resumeSnapshot > 0.02, let existing = closeSnapshot {
            capturedSnapshot = existing
        } else if effectiveContentOpacity > 0.02 {
            capturedSnapshot = windowBox.captureSnapshot(
                of: now.rect,
                overlayOrigin: overlayOrigin,
                hasActiveToast: toastCenter?.current != nil
            )
        } else {
            capturedSnapshot = nil
        }

        if !reduceMotion, let initialTarget {
            drawer.origin?.box?.hidden = true
            poseTracker.lastValidTargetRect = initialTarget
        } else {
            drawer.origin?.box?.hidden = false
            poseTracker.lastValidTargetRect = nil
        }
        isDetachFadeActive = false
        poseTracker.closeDetachLatch = nil
        poseTracker.detachAnimationScheduled = false

        let liveClose = poseTracker.latestCloseProgress
        let nextCloseTarget = floor(max(closeProgress, liveClose)) + 1.0
        let closeTravel = max(0.001, nextCloseTarget - liveClose)
        closeBase = liveClose
        closeTarget = nextCloseTarget

        let closeAnimation: Animation
        let safetyMs: Int
        if reduceMotion {
            closeAnimation = PolarMotion.reduced
            safetyMs = 350
        } else if let target = initialTarget {
            if let vPtsPerSec = flickVelocity {
                let dist = max(
                    180,
                    hypot(target.midX - now.rect.midX, target.midY - now.rect.midY)
                        + abs(now.rect.height - target.height) * 0.35
                )
                let maxVel: Double = (target.midY >= now.rect.midY) ? 4.5 : 1.8
                let initialVelocity = min(maxVel, Double(vPtsPerSec / dist) * 0.65)
                closeAnimation = PolarMotion.titleCloseInteractive(initialVelocity: initialVelocity * closeTravel)
            } else {
                closeAnimation = PolarMotion.titleClose
            }
            safetyMs = 950
        } else {
            closeAnimation = PolarMotion.titleCloseFallback
            safetyMs = 750
        }

        // Preserve exact blur level if closing mid-open while the poster ghost is visible.
        let initialSoft = now.ghost > 0.01 ? now.soft : 1.0

        generation += 1
        let mine = generation
        closeSnapshot = capturedSnapshot
        phase = .closing(
            from: now.rect,
            radius: now.radius,
            bottomRadius: now.bottomRadius,
            scrim: now.scrim,
            contentOpacity: effectiveContentOpacity,
            initialSoft: initialSoft,
            hadOrigin: hadOrigin
        )

        // Monotonic `closeBase -> nextCloseTarget` guarantees rapid close -> open -> close
        // never coalesces `1 -> 0 -> 1` and drops completion.
        withAnimation(closeAnimation, completionCriteria: .removed) {
            closeProgress = nextCloseTarget
        } completion: {
            guard mine == generation else { return }
            finishCloseAndReset()
        }

        // Cancellable safety guard in case SwiftUI drops a completion callback or animations are disabled.
        closeSafetyTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(safetyMs))
            guard !Task.isCancelled, mine == generation, phase.isClosing else { return }
            finishCloseAndReset()
        }
    }

    private func finishCloseAndReset() {
        guard phase.isClosing || drawer.isClosing else { return }
        cancelAllTasks()
        generation += 1
        closeSnapshot = nil
        pendingCloseVelocity = nil
        isDetachFadeActive = false
        poseTracker.closeDetachLatch = nil
        poseTracker.detachAnimationScheduled = false
        poseTracker.lastValidTargetRect = nil
        drawer.finishClose()
        phase = .open
        interactiveDragDy = 0
        dragBaseDy = 0
        dragGestureStartDy = 0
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
        case .open:
            openFallbackTask?.cancel()
            openFallbackTask = nil
            settleSafetyTask?.cancel()
            settleSafetyTask = nil
            generation += 1
            dragBaseDy = 0
            dragGestureStartDy = 0
            phase = .dragging(anchorPose: nil, anchorBaseDy: 0)
            let clamped = max(0, dy)
            interactiveDragDy = clamped
            updateDismissThresholdHaptic(for: clamped, threshold: threshold)

        case .dragging:
            let effectiveDy = max(0, dragBaseDy + (dy - dragGestureStartDy))
            interactiveDragDy = effectiveDy
            updateDismissThresholdHaptic(for: effectiveDy, threshold: threshold)

        case .settling(let fromDy):
            // Re-grabbing during spring-back: anchor onto the exact live interpolated offset
            // so the sheet tracks from where the finger caught it and never teleports upward.
            settleSafetyTask?.cancel()
            settleSafetyTask = nil
            generation += 1
            let caughtDy = max(0, poseTracker.latestDragDy > 0.001 ? poseTracker.latestDragDy : fromDy)
            dragBaseDy = caughtDy
            dragGestureStartDy = max(0, dy)
            phase = .dragging(anchorPose: nil, anchorBaseDy: 0)
            interactiveDragDy = caughtDy
            updateDismissThresholdHaptic(for: caughtDy, threshold: threshold)

        case .opening, .resuming:
            // Allow interactive pull-down at ANY open progress, anchored smoothly from live pose
            // via `anchorPose` + `dragBlendProgress` with `dragBaseDy = 0` so dismiss haptic and
            // threshold respond strictly to actual user drag delta & flick velocity.
            launchTask?.cancel()
            launchTask = nil
            openRevealDelayTask?.cancel()
            openRevealDelayTask = nil
            openFallbackTask?.cancel()
            openFallbackTask = nil
            generation += 1
            settled = true
            isOpenRevealActive = true
            closeSnapshot = nil

            let livePose = poseTracker.latestPose
            dragBaseDy = 0
            dragGestureStartDy = max(0, dy)
            interactiveDragDy = 0
            crossedDismissThreshold = false
            phase = .dragging(anchorPose: reduceMotion ? nil : livePose, anchorBaseDy: 0)

            if !reduceMotion, livePose != nil {
                let startBlend = poseTracker.latestDragBlendProgress
                let nextBlendTarget = floor(max(dragBlendProgress, startBlend)) + 1.0
                dragBlendBase = startBlend
                dragBlendTarget = nextBlendTarget
                withAnimation(PolarMotion.quick) {
                    dragBlendProgress = nextBlendTarget
                }
            }

        case .closing:
            break
        }
    }

    private func updateDismissThresholdHaptic(for effectiveDy: CGFloat, threshold: CGFloat) {
        let crossed = effectiveDy > threshold
        if crossed != crossedDismissThreshold {
            crossedDismissThreshold = crossed
        }
    }

    private func dragEnded(dy: CGFloat, predicted: CGFloat) {
        guard case .dragging(let anchorPose, _) = phase else { return }

        let isCancelledGesture = dy <= 0.001 && predicted <= 0.001
        if !isCancelledGesture {
            let effectiveDy = max(0, dragBaseDy + (dy - dragGestureStartDy))
            let effectivePredicted = max(0, dragBaseDy + (predicted - dragGestureStartDy))
            let flung = (predicted - dy) > 140
            if effectiveDy > dragDismissThreshold || (flung && effectiveDy > 24) {
                pendingCloseVelocity = max(0, effectivePredicted - effectiveDy) * 2.0
                drawer.requestClose()
                return
            }
        }

        crossedDismissThreshold = false
        let startDy = max(interactiveDragDy, 0)
        dragBaseDy = 0
        dragGestureStartDy = 0

        if reduceMotion {
            interactiveDragDy = 0
            phase = .open
            return
        }

        // If released immediately after grabbing mid-open before drag blend finished at dy ~= 0,
        // smoothly spring back from the live blended pose to `.open` rather than snapping.
        if startDy <= 0.01 {
            interactiveDragDy = 0
            if anchorPose != nil,
               poseTracker.latestDragBlend < 0.98,
               let livePose = poseTracker.latestPose {
                generation += 1
                let mine = generation
                phase = .resuming(from: livePose)
                let startOpen = poseTracker.latestOpenProgress
                let nextOpenTarget = floor(max(openProgress, startOpen)) + 1.0
                openBase = startOpen
                openTarget = nextOpenTarget
                withAnimation(PolarMotion.titleSettle, completionCriteria: .removed) {
                    openProgress = nextOpenTarget
                } completion: {
                    guard mine == generation else { return }
                    completeOpen()
                }
                scheduleOpenFallback(mine: mine, delayMs: 550)
            } else {
                phase = .open
            }
            return
        }

        generation += 1
        let mine = generation
        let liveSettle = poseTracker.latestSettleProgress
        let nextSettleTarget = floor(max(settleProgress, liveSettle)) + 1.0
        settleBase = liveSettle
        settleTarget = nextSettleTarget
        poseTracker.latestDragDy = startDy
        interactiveDragDy = 0
        phase = .settling(fromDy: startDy)

        withAnimation(PolarMotion.titleSettle, completionCriteria: .removed) {
            settleProgress = nextSettleTarget
        } completion: {
            guard mine == generation else { return }
            completeSettle()
        }

        settleSafetyTask?.cancel()
        settleSafetyTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(550))
            guard !Task.isCancelled, mine == generation, phase.isSettling else { return }
            completeSettle()
        }
    }

    private func completeSettle() {
        guard phase.isSettling else { return }
        settleSafetyTask?.cancel()
        settleSafetyTask = nil
        poseTracker.latestDragDy = 0
        phase = .open
    }
}

private enum DrawerPhase: Equatable {
    case opening
    /// Re-tapping the same card mid-close (or `push` cancelling close): smoothly reverses from exact live pose.
    case resuming(from: DrawerMotion.Pose)
    case open
    /// Interactive pull-down drag (`anchorPose` smoothly blends grabs started mid-open with zero jump).
    case dragging(anchorPose: DrawerMotion.Pose?, anchorBaseDy: CGFloat)
    /// Let go short of closing: animating `settleProgress` smoothly from `fromDy` back to `0`.
    case settling(fromDy: CGFloat)
    /// Going back into the poster (or down) from where the sheet was drawn.
    case closing(
        from: CGRect,
        radius: CGFloat,
        bottomRadius: CGFloat,
        scrim: Double,
        contentOpacity: Double,
        initialSoft: Double,
        hadOrigin: Bool
    )

    var isClosing: Bool {
        if case .closing = self { return true }
        return false
    }

    var isResuming: Bool {
        if case .resuming = self { return true }
        return false
    }

    var isDragging: Bool {
        if case .dragging = self { return true }
        return false
    }

    var isSettling: Bool {
        if case .settling = self { return true }
        return false
    }

    var isOpeningOrResuming: Bool {
        switch self {
        case .opening, .resuming:
            return true
        default:
            return false
        }
    }
}

/// Non-observed per-frame live pose holder so mid-open / mid-settle / mid-close handoffs and
/// off-screen detach latches capture the exact interpolated on-screen frame without triggering re-renders.
@MainActor
private final class LivePoseTracker {
    struct DetachLatch {
        let startPose: DrawerMotion.Pose
        let posterSize: CGSize
    }

    var latestPose: DrawerMotion.Pose?
    var latestOpenProgress: Double = 0
    var latestOpenReveal: Double = 0
    var latestCloseProgress: Double = 0
    var latestDetachFadeProgress: Double = 0
    var latestSettleProgress: Double = 0
    var latestDragBlendProgress: Double = 0
    var latestDragBlend: Double = 1
    var latestDragDy: CGFloat = 0
    var latestRest: CGRect = .zero
    var latestRestHeight: CGFloat = 0
    var latestIsRegular: Bool = false
    var lastValidTargetRect: CGRect?
    var closeDetachLatch: DetachLatch?
    var detachAnimationScheduled = false
}

/// Holds a `<0.5ms` GPU IOSurface snapshot captured from the drawer's isolated container `UIView` on close start.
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

/// Anchors non-interactive views at the overlay root (exact local coordinate space for live card tracking)
/// and inside the live card container (for isolated GPU snapshots that never bake in `PolarToastOverlay`).
@MainActor
private final class WindowAnchorBox {
    weak var overlayAnchorView: UIView?
    weak var cardAnchorView: UIView?

    var mountedOverlayView: UIView? {
        guard let view = overlayAnchorView, view.window != nil else { return nil }
        return view
    }

    private func activeWindow() -> UIWindow? {
        if let window = overlayAnchorView?.window ?? cardAnchorView?.window {
            return window
        }
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let active = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        return active?.windows.first(where: \.isKeyWindow) ?? active?.windows.first
    }

    /// Locates the drawer's own hosting container `UIView` strictly below `window.rootViewController?.view`,
    /// isolating snapshots from sibling `PolarToastOverlay` banners (`zIndex(90)`) and other window overlays.
    private func snapshotContainer(in window: UIWindow) -> (view: UIView, isIsolated: Bool)? {
        let rootHostingView = window.rootViewController?.view

        for anchor in [cardAnchorView, overlayAnchorView].compactMap({ $0 }) where anchor.window === window {
            var current = anchor.superview
            var bestIsolated: UIView?
            while let candidate = current, candidate !== window, candidate !== rootHostingView {
                if !candidate.isHidden,
                   candidate.bounds.width > 10,
                   candidate.bounds.height > 10,
                   candidate.subviews.count > 1 || (candidate.layer.sublayers?.count ?? 0) > 1 {
                    bestIsolated = candidate
                }
                current = candidate.superview
            }
            if let bestIsolated {
                return (bestIsolated, true)
            }
        }

        if let rootHostingView, rootHostingView.window === window {
            return (rootHostingView, false)
        }
        return nil
    }

    func captureSnapshot(
        of rectInOverlay: CGRect,
        overlayOrigin: CGPoint,
        hasActiveToast: Bool
    ) -> SnapshotBox? {
        guard rectInOverlay.width > 10,
              rectInOverlay.height > 10,
              let window = activeWindow(),
              let containerInfo = snapshotContainer(in: window)
        else {
            return nil
        }

        // If SwiftUI flattened the drawer directly into the root hosting view while a toast banner
        // is visible, fall back to live close so the toast never bakes into the shrinking poster.
        if !containerInfo.isIsolated && hasActiveToast {
            return nil
        }

        let targetContainer = containerInfo.view
        let rectInTarget: CGRect
        if let overlayView = mountedOverlayView, overlayView.window === window {
            rectInTarget = overlayView.convert(rectInOverlay, to: targetContainer)
        } else {
            let rectInWindow = rectInOverlay.offsetBy(dx: overlayOrigin.x, dy: overlayOrigin.y)
            rectInTarget = targetContainer.convert(rectInWindow, from: window)
        }

        let windowInTarget = targetContainer.convert(window.bounds, from: window)
        let clamped = rectInTarget
            .intersection(targetContainer.bounds)
            .intersection(windowInTarget)
        guard !clamped.isNull, !clamped.isEmpty, clamped.width > 10, clamped.height > 10 else {
            return nil
        }

        guard let snapshotView = targetContainer.resizableSnapshotView(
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
                x: clamped.minX - rectInTarget.minX,
                y: clamped.minY - rectInTarget.minY
            )
        )
    }
}

private struct OverlayAnchor: UIViewRepresentable {
    enum Role {
        case overlayRoot
        case cardContent
    }

    let box: WindowAnchorBox
    let role: Role

    final class AnchorView: UIView {
        weak var box: WindowAnchorBox?
        var role: Role = .overlayRoot

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil {
                attach()
            }
        }

        func attach() {
            guard let box else { return }
            switch role {
            case .overlayRoot:
                box.overlayAnchorView = self
            case .cardContent:
                box.cardAnchorView = self
            }
        }

        func detach() {
            guard let box else { return }
            switch role {
            case .overlayRoot:
                if box.overlayAnchorView === self { box.overlayAnchorView = nil }
            case .cardContent:
                if box.cardAnchorView === self { box.cardAnchorView = nil }
            }
        }
    }

    func makeUIView(context: Context) -> AnchorView {
        let view = AnchorView(frame: .zero)
        view.backgroundColor = .clear
        view.isOpaque = false
        view.isUserInteractionEnabled = false
        view.box = box
        view.role = role
        view.attach()
        return view
    }

    func updateUIView(_ uiView: AnchorView, context: Context) {
        if uiView.box !== box || uiView.role != role {
            uiView.detach()
            uiView.box = box
            uiView.role = role
            uiView.attach()
        } else if uiView.window != nil {
            switch role {
            case .overlayRoot:
                if box.overlayAnchorView !== uiView { box.overlayAnchorView = uiView }
            case .cardContent:
                if box.cardAnchorView !== uiView { box.cardAnchorView = uiView }
            }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: AnchorView, context: Context) -> CGSize? {
        proposal.replacingUnspecifiedDimensions(by: .zero)
    }

    static func dismantleUIView(_ uiView: AnchorView, coordinator: ()) {
        uiView.detach()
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
/// `(openProgress, openReveal, closeProgress, settleProgress, dragBlendProgress)` via SwiftUI's `Animatable`,
/// reading live card coordinates from `ScreenFrameBox` on every animation frame during exit.
private struct DrawerMotion: ViewModifier, Animatable {
    var openProgress: Double
    let openBase: Double
    let openTarget: Double
    var openReveal: Double
    let openRevealBase: Double
    let openRevealTarget: Double
    let isOpenRevealActive: Bool
    var closeProgress: Double
    let closeBase: Double
    let closeTarget: Double
    var detachFadeProgress: Double
    let detachFadeBase: Double
    let detachFadeTarget: Double
    let isDetachFadeActive: Bool
    var settleProgress: Double
    let settleBase: Double
    let settleTarget: Double
    var dragBlendProgress: Double
    let dragBlendBase: Double
    let dragBlendTarget: Double
    let interactiveDragDy: CGFloat
    let phase: DrawerPhase
    let origin: TitleDrawerOrigin?
    let canTrackOrigin: Bool
    let overlayOrigin: CGPoint
    let rest: CGRect
    let screen: CGSize
    let isRegular: Bool
    let colorScheme: ColorScheme
    let reduceMotion: Bool
    let closeSnapshot: SnapshotBox?
    let windowBox: WindowAnchorBox
    let poseTracker: LivePoseTracker
    let onScrimTap: () -> Void
    let onCloseDetached: @MainActor @Sendable () -> Void

    nonisolated var animatableData: AnimatablePair<
        AnimatablePair<Double, Double>,
        AnimatablePair<AnimatablePair<Double, Double>, AnimatablePair<Double, Double>>
    > {
        get {
            AnimatablePair(
                AnimatablePair(openProgress, openReveal),
                AnimatablePair(
                    AnimatablePair(closeProgress, detachFadeProgress),
                    AnimatablePair(settleProgress, dragBlendProgress)
                )
            )
        }
        set {
            openProgress = newValue.first.first
            openReveal = newValue.first.second
            closeProgress = newValue.second.first.first
            detachFadeProgress = newValue.second.first.second
            settleProgress = newValue.second.second.first
            dragBlendProgress = newValue.second.second.second
        }
    }

    static let compactSheetRadius: CGFloat = 15

    static func targetDim(isRegular: Bool) -> Double {
        isRegular ? 0.72 : 1.0
    }

    struct Pose: Equatable {
        var rect: CGRect
        var radius: CGFloat
        var bottomRadius: CGFloat
        var scrim: Double
        var content: Double
        var surface: Double
        var ghost: Double
        /// How far the poster has gone over to its softened copy (0 sharp, 1 soft).
        var soft: Double
        /// Snapshot crossfade opacity while reversing mid-close back into `.open`.
        var resumeSnapshot: Double = 0
    }

    static func normalized(_ value: Double, _ base: Double, _ target: Double) -> Double {
        let span = target - base
        guard abs(span) > 0.0001 else { return 1 }
        return min(1, max(0, (value - base) / span))
    }

    /// Queries the live origin rect directly in overlay-local coordinates on every animation frame.
    @MainActor
    static func resolveLiveOriginRect(
        origin: TitleDrawerOrigin?,
        canTrackOrigin: Bool,
        forClose: Bool,
        screen: CGSize,
        overlayOrigin: CGPoint,
        overlayView: UIView?
    ) -> CGRect? {
        guard canTrackOrigin, let origin else { return nil }
        let screenRect = CGRect(origin: .zero, size: screen)

        if let box = origin.box {
            if let overlayView, overlayView.window != nil {
                if let live = box.liveArtRect(in: overlayView) {
                    return live
                }
                if !forClose, let raw = box.rawArtRect(in: overlayView), raw.intersects(screenRect) {
                    return raw
                }
                return nil
            }
            if let liveGlobal = box.liveArtRect(in: nil) {
                let local = liveGlobal.offsetBy(dx: -overlayOrigin.x, dy: -overlayOrigin.y)
                return local.intersects(screenRect) ? local : nil
            }
            if !forClose, let rawGlobal = box.rawArtRect(in: nil) {
                let local = rawGlobal.offsetBy(dx: -overlayOrigin.x, dy: -overlayOrigin.y)
                return local.intersects(screenRect) ? local : nil
            }
            return nil
        }

        // Static origin without ScreenFrameBox.
        let local: CGRect
        if let overlayView, overlayView.window != nil {
            local = overlayView.convert(origin.frame, from: nil)
        } else {
            local = origin.frame.offsetBy(dx: -overlayOrigin.x, dy: -overlayOrigin.y)
        }
        guard local.width > 1, local.height > 1, local.intersects(screenRect) else {
            return nil
        }
        return local
    }

    /// Evaluates the live frame outside SwiftUI's implicit `@ViewBuilder` on `body(content:)`,
    /// reading live card coordinates at 120Hz, handling off-screen detach latching, and updating `poseTracker`.
    @MainActor
    private func evaluateFrame() -> (pose: Pose, posterSize: CGSize) {
        let overlayView = windowBox.mountedOverlayView
        let normOpen = Self.normalized(openProgress, openBase, openTarget)
        let normReveal = isOpenRevealActive ? Self.normalized(openReveal, openRevealBase, openRevealTarget) : 0.0
        let normClose = Self.normalized(closeProgress, closeBase, closeTarget)
        let normDetach = isDetachFadeActive
            ? Self.normalized(detachFadeProgress, detachFadeBase, detachFadeTarget)
            : 0.0
        let normSettle = Self.normalized(settleProgress, settleBase, settleTarget)
        let normDragBlend = Self.normalized(dragBlendProgress, dragBlendBase, dragBlendTarget)

        // Read live card coordinates on every frame during opening & closing so the flying poster
        // continuously tracks the scrolling source card at 120Hz (and detects off-screen/recycled cards).
        let liveOriginRect: CGRect?
        let posterSize: CGSize
        switch phase {
        case .opening:
            let rect = Self.resolveLiveOriginRect(
                origin: origin,
                canTrackOrigin: canTrackOrigin,
                forClose: false,
                screen: screen,
                overlayOrigin: overlayOrigin,
                overlayView: overlayView
            )
            liveOriginRect = rect
            if let rect {
                poseTracker.lastValidTargetRect = rect
                posterSize = rect.size
            } else {
                posterSize = origin?.frame.size ?? CGSize(width: 120, height: 180)
            }

        case .closing(_, _, _, _, _, _, let hadOrigin):
            if hadOrigin && !reduceMotion {
                if let latch = poseTracker.closeDetachLatch {
                    liveOriginRect = nil
                    posterSize = latch.posterSize
                } else if let live = Self.resolveLiveOriginRect(
                    origin: origin,
                    canTrackOrigin: canTrackOrigin,
                    forClose: true,
                    screen: screen,
                    overlayOrigin: overlayOrigin,
                    overlayView: overlayView
                ) {
                    liveOriginRect = live
                    poseTracker.lastValidTargetRect = live
                    posterSize = live.size
                } else {
                    // Source card scrolled off-screen, behind chrome, switched tabs, or got recycled mid-close:
                    // latch from exact latest pose at u=0 and trigger the dedicated 0->1 smooth dissolve.
                    let anchorPose = poseTracker.latestPose ?? Self.restedPose(rest: rest, isRegular: isRegular)
                    let fallbackSize = poseTracker.lastValidTargetRect?.size
                        ?? origin?.frame.size
                        ?? CGSize(width: 120, height: 180)
                    poseTracker.closeDetachLatch = LivePoseTracker.DetachLatch(
                        startPose: anchorPose,
                        posterSize: fallbackSize
                    )
                    if !poseTracker.detachAnimationScheduled {
                        poseTracker.detachAnimationScheduled = true
                        let detachCallback = onCloseDetached
                        Task { @MainActor in
                            detachCallback()
                        }
                    }
                    liveOriginRect = nil
                    posterSize = fallbackSize
                }
            } else {
                liveOriginRect = nil
                posterSize = poseTracker.lastValidTargetRect?.size
                    ?? origin?.frame.size
                    ?? CGSize(width: 120, height: 180)
            }

        case .resuming, .dragging:
            liveOriginRect = nil
            posterSize = poseTracker.lastValidTargetRect?.size
                ?? origin?.frame.size
                ?? CGSize(width: 120, height: 180)

        case .open, .settling:
            liveOriginRect = nil
            posterSize = origin?.frame.size ?? CGSize(width: 120, height: 180)
        }

        let p = Self.pose(
            openProgress: normOpen,
            openReveal: normReveal,
            closeProgress: normClose,
            detachFadeProgress: normDetach,
            settleProgress: normSettle,
            dragBlend: normDragBlend,
            interactiveDragDy: interactiveDragDy,
            phase: phase,
            origin: origin,
            liveOriginRect: liveOriginRect,
            detachLatch: poseTracker.closeDetachLatch,
            rest: rest,
            isRegular: isRegular,
            reduceMotion: reduceMotion,
            hasSnapshot: closeSnapshot != nil
        )

        poseTracker.latestPose = p
        poseTracker.latestOpenProgress = openProgress
        poseTracker.latestOpenReveal = openReveal
        poseTracker.latestCloseProgress = closeProgress
        poseTracker.latestDetachFadeProgress = detachFadeProgress
        poseTracker.latestSettleProgress = settleProgress
        poseTracker.latestDragBlendProgress = dragBlendProgress
        poseTracker.latestDragBlend = normDragBlend
        if case .settling(let fromDy) = phase {
            poseTracker.latestDragDy = fromDy * CGFloat(1 - normSettle)
        } else if case .dragging = phase {
            poseTracker.latestDragDy = interactiveDragDy
        } else {
            poseTracker.latestDragDy = 0
        }
        poseTracker.latestRest = rest
        poseTracker.latestRestHeight = rest.height
        poseTracker.latestIsRegular = isRegular

        return (p, posterSize)
    }

    func body(content: Content) -> some View {
        let frame = evaluateFrame()
        let p = frame.pose
        let posterSize = frame.posterSize

        let isClosing = phase.isClosing
        let useSnapshot = isClosing && closeSnapshot != nil
        let isResuming = phase.isResuming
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
            OverlayAnchor(box: windowBox, role: .overlayRoot)
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)

            // Pure black OLED dimming scrim in Dark Mode; adaptive translucent sheet dimming in Light Mode
            // so black status-bar glyphs stay crisp and legible above the rounded drawer corners.
            let scrimOpacity = colorScheme == .light
                ? (scrimFraction * 0.32)
                : min(1, max(0, p.scrim))
            Color.black
                .opacity(scrimOpacity)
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
                    .shadow(color: Color.black.opacity(colorScheme == .light ? 0.24 : 0.55), radius: 28, x: 0, y: 18)
                    .opacity(scrimFraction)
                    .offset(x: p.rect.minX, y: p.rect.minY)
                    .allowsHitTesting(false)
            }

            // Live drawer card container (keeps `content` structural identity constant across phases;
            // frozen & culled at opacity 0 during snapshot-driven close so the live tree does 0 work per frame).
            ZStack(alignment: .topLeading) {
                OverlayAnchor(box: windowBox, role: .cardContent)
                    .frame(width: 0, height: 0)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)

                if !useSnapshot {
                    if isClosing {
                        // Live fallback close (when container snapshot unavailable): poster behind fading content.
                        if p.ghost > 0.001, let origin, origin.hasVisualBacking {
                            ghost(
                                origin.image,
                                soft: origin.softened.image,
                                cardSnapshot: origin.cardSnapshot,
                                pose: p,
                                posterSize: posterSize
                            )
                            .allowsHitTesting(false)
                        } else if p.content > 0.001 {
                            PolarColors.titlePage
                                .frame(width: max(1, liveRect.width), height: max(1, liveRect.height))
                                .opacity(p.content)
                                .allowsHitTesting(false)
                        }
                    } else if isResuming {
                        // Mid-close reversal back to open: match exact closing Z-order (ghost -> snapshot)
                        // behind the blooming live content for a zero-seam handoff.
                        if p.surface > 0.001 {
                            PolarColors.titlePage
                                .frame(width: max(1, liveRect.width), height: max(1, liveRect.height))
                                .opacity(p.surface)
                                .allowsHitTesting(false)
                        }
                        if p.ghost > 0.001, let origin, origin.hasVisualBacking {
                            ghost(
                                origin.image,
                                soft: origin.softened.image,
                                cardSnapshot: origin.cardSnapshot,
                                pose: p,
                                posterSize: posterSize
                            )
                            .allowsHitTesting(false)
                        }
                        if let snap = closeSnapshot, p.resumeSnapshot > 0.001 {
                            snapshotLayer(snap: snap, cardRect: p.rect, opacity: p.resumeSnapshot)
                                .allowsHitTesting(false)
                        }
                    } else if p.surface > 0.001 {
                        // Opening / mid-open drag blend: solid card base behind blooming content.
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

                // Opening (or mid-open drag) poster ghost on top of blooming content (dissolves cleanly 155ms -> 215ms).
                if !useSnapshot, !isClosing, !isResuming, p.ghost > 0.001, let origin, origin.hasVisualBacking {
                    ghost(
                        origin.image,
                        soft: origin.softened.image,
                        cardSnapshot: origin.cardSnapshot,
                        pose: p,
                        posterSize: posterSize
                    )
                    .allowsHitTesting(false)
                }
            }
            .frame(width: max(1, liveRect.width), height: max(1, liveRect.height), alignment: .topLeading)
            .clipShape(liveShape)
            .overlay {
                if !useSnapshot, (isRegular || colorScheme == .light), scrimFraction > 0.01, liveRect.width > 1, liveRect.height > 1 {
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
                ZStack(alignment: .topLeading) {
                    if p.ghost > 0.001, let origin, origin.hasVisualBacking {
                        ghost(
                            origin.image,
                            soft: origin.softened.image,
                            cardSnapshot: origin.cardSnapshot,
                            pose: p,
                            posterSize: posterSize
                        )
                    } else if p.content > 0.001 {
                        PolarColors.titlePage
                            .frame(width: max(1, p.rect.width), height: max(1, p.rect.height))
                            .opacity(p.content)
                    }

                    if p.content > 0.001 {
                        snapshotLayer(snap: snap, cardRect: p.rect, opacity: p.content)
                    }
                }
                .frame(width: max(1, p.rect.width), height: max(1, p.rect.height), alignment: .topLeading)
                .clipShape(cardShape)
                .overlay {
                    if (isRegular || colorScheme == .light), scrimFraction > 0.01, p.rect.width > 1, p.rect.height > 1 {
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

    @ViewBuilder
    private func snapshotLayer(snap: SnapshotBox, cardRect: CGRect, opacity: Double) -> some View {
        let snapScale = cardRect.width / max(snap.baseSize.width, 1)
        let bottomUncapturedHeight = max(0, snap.baseSize.height - snap.offsetInCard.y - snap.capturedSize.height)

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
            .opacity(opacity)

        if bottomUncapturedHeight > 0.5 {
            PolarColors.titlePage
                .frame(
                    width: max(1, snap.baseSize.width * snapScale),
                    height: bottomUncapturedHeight * snapScale
                )
                .offset(y: (snap.offsetInCard.y + snap.capturedSize.height) * snapScale)
                .opacity(opacity)
        }
    }

    /// Unified card ghost backing: renders the tapped card's GPU surface snapshot (`cardSnapshot`,
    /// containing poster/backdrop + vignette, logo, badges, buttons, progress bar) at the exact same
    /// aspect-filled, centered transform as `origin.image` and `origin.softened`.
    /// When fully captured (unclipped), `cardSnapshot` acts as the single sharp poster+chrome surface
    /// beneath the Gaussian `soft` veil so two separate posters can never appear or double-expose.
    /// When partially clipped (e.g. a peeking shelf card or top-scrolled hero), `origin.image` fills
    /// the clipped edge at the identical aspect-fill scale & center underneath the feathered slice.
    @ViewBuilder
    private func ghost(
        _ image: UIImage?,
        soft: UIImage?,
        cardSnapshot: CardSurfaceSnapshot?,
        pose p: Pose,
        posterSize: CGSize
    ) -> some View {
        let rectW = max(p.rect.width, 1)
        let rectH = max(p.rect.height, 1)
        let pw = max(posterSize.width, 1)
        let ph = max(posterSize.height, 1)
        let g = max(rectW / pw, rectH / ph)
        let dx = rectW / 2 - pw / 2
        let dy = rectH / 2 - ph / 2

        let snapFullyCaptured: Bool = {
            guard let snap = cardSnapshot else { return false }
            let clippedLeft = max(0, snap.offsetInCard.x)
            let clippedTop = max(0, snap.offsetInCard.y)
            let clippedRight = max(0, snap.baseSize.width - snap.offsetInCard.x - snap.capturedSize.width)
            let clippedBottom = max(0, snap.baseSize.height - snap.offsetInCard.y - snap.capturedSize.height)
            return clippedLeft <= 1.5 && clippedTop <= 1.5 && clippedRight <= 1.5 && clippedBottom <= 1.5
        }()

        ZStack(alignment: .topLeading) {
            if let image, !snapFullyCaptured {
                Image(uiImage: image)
                    .resizable()
                    .scaledToFill()
                    .frame(width: pw, height: ph)
                    .clipped()
                    .scaleEffect(g)
                    .offset(x: dx, y: dy)
            }

            if let cardSnapshot {
                cardSurfaceLayer(snap: cardSnapshot, pose: p, hasFallbackImage: image != nil)
            }

            if let soft, p.soft > 0.001 {
                Image(uiImage: soft)
                    .resizable()
                    .interpolation(.medium)
                    .scaledToFill()
                    .frame(width: pw, height: ph)
                    .clipped()
                    .scaleEffect(g)
                    .offset(x: dx, y: dy)
                    .opacity(p.soft)
            }
        }
        .frame(width: rectW, height: rectH, alignment: .topLeading)
        .opacity(p.ghost)
    }

    @ViewBuilder
    private func cardSurfaceLayer(snap: CardSurfaceSnapshot, pose p: Pose, hasFallbackImage: Bool) -> some View {
        let cw = max(snap.baseSize.width, 1)
        let ch = max(snap.baseSize.height, 1)
        let rectW = max(p.rect.width, 1)
        let rectH = max(p.rect.height, 1)
        let g = max(rectW / cw, rectH / ch)
        let originX = (rectW - cw * g) / 2
        let originY = (rectH - ch * g) / 2

        let clippedLeft = max(0, snap.offsetInCard.x)
        let clippedTop = max(0, snap.offsetInCard.y)
        let clippedRight = max(0, cw - snap.offsetInCard.x - snap.capturedSize.width)
        let clippedBottom = max(0, ch - snap.offsetInCard.y - snap.capturedSize.height)

        let topFeather: CGFloat = (hasFallbackImage && clippedTop > 1.5) ? 0.14 : 0.0
        let bottomFeather: CGFloat = (hasFallbackImage && clippedBottom > 1.5) ? 0.14 : 0.0
        let leadingFeather: CGFloat = (hasFallbackImage && clippedLeft > 1.5) ? 0.14 : 0.0
        let trailingFeather: CGFloat = (hasFallbackImage && clippedRight > 1.5) ? 0.14 : 0.0

        let snapshotView = SnapshotViewRepresentable(snapshot: snap.view)
            .frame(
                width: max(1, snap.capturedSize.width),
                height: max(1, snap.capturedSize.height),
                alignment: .topLeading
            )

        Group {
            if topFeather > 0 || bottomFeather > 0 || leadingFeather > 0 || trailingFeather > 0 {
                snapshotView
                    .mask {
                        if topFeather > 0 || bottomFeather > 0 {
                            LinearGradient(
                                stops: [
                                    .init(color: topFeather > 0 ? .clear : .black, location: 0.0),
                                    .init(color: .black, location: topFeather),
                                    .init(color: .black, location: 1.0 - bottomFeather),
                                    .init(color: bottomFeather > 0 ? .clear : .black, location: 1.0),
                                ],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        } else {
                            Color.black
                        }
                    }
                    .mask {
                        if leadingFeather > 0 || trailingFeather > 0 {
                            LinearGradient(
                                stops: [
                                    .init(color: leadingFeather > 0 ? .clear : .black, location: 0.0),
                                    .init(color: .black, location: leadingFeather),
                                    .init(color: .black, location: 1.0 - trailingFeather),
                                    .init(color: trailingFeather > 0 ? .clear : .black, location: 1.0),
                                ],
                                startPoint: .leading,
                                endPoint: .trailing
                            )
                        } else {
                            Color.black
                        }
                    }
            } else {
                snapshotView
            }
        }
        .scaleEffect(g, anchor: .topLeading)
        .offset(
            x: originX + snap.offsetInCard.x * g,
            y: originY + snap.offsetInCard.y * g
        )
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
            soft: 0,
            resumeSnapshot: 0
        )
    }

    @MainActor
    static func pose(
        openProgress rawOpen: Double,
        openReveal rawReveal: Double,
        closeProgress rawClose: Double,
        detachFadeProgress rawDetachFade: Double,
        settleProgress rawSettle: Double,
        dragBlend rawDragBlend: Double,
        interactiveDragDy: CGFloat,
        phase: DrawerPhase,
        origin: TitleDrawerOrigin?,
        liveOriginRect: CGRect?,
        detachLatch: LivePoseTracker.DetachLatch?,
        rest: CGRect,
        isRegular: Bool,
        reduceMotion: Bool,
        hasSnapshot: Bool
    ) -> Pose {
        let targetDim = targetDim(isRegular: isRegular)
        let restTopRadius: CGFloat = isRegular ? PolarRadii.dialog : compactSheetRadius
        let restBottomRadius: CGFloat = isRegular ? PolarRadii.dialog : 0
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
            guard let origin, let originRect = liveOriginRect else {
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
            let cornerRadius = lerp(origin.cornerRadius, restTopRadius, p)
            let bottomRadius = isRegular ? cornerRadius : (p >= 0.999 ? 0 : cornerRadius)
            return Pose(
                rect: lerp(originRect, rest, p),
                radius: cornerRadius,
                bottomRadius: bottomRadius,
                scrim: ramp(p, 0.00, 0.86, 0.0, targetDim),
                content: r,
                surface: 1.0,
                ghost: origin.hasVisualBacking ? ramp(p, 0.70, 0.85, 1.0, 0.0) : 0.0,
                soft: ramp(p, 0.14, 0.58, 0.0, 1.0),
                resumeSnapshot: 0
            )

        case .resuming(let from):
            let p = min(1, max(0, rawOpen))
            if reduceMotion {
                var pose = rested
                pose.scrim = lerpDouble(from.scrim, targetDim, p)
                pose.content = lerpDouble(from.content, 1.0, p)
                pose.surface = pose.content
                return pose
            }
            let rect = lerp(from.rect, rest, p)
            let radius = lerp(from.radius, restTopRadius, p)
            let bottomRadius = isRegular
                ? lerp(from.bottomRadius, restBottomRadius, p)
                : (p >= 0.999 ? 0 : lerp(from.bottomRadius, 0, p))
            let scrim = lerpDouble(from.scrim, targetDim, ramp(p, 0.0, 0.75, 0.0, 1.0))
            let ghostOpacity = from.ghost * (1.0 - smoothstep(p, 0.45, 0.85))
            let softLevel = lerpDouble(from.soft, 1.0, smoothstep(p, 0.0, 0.40))
            let resumeSnapOpacity = hasSnapshot ? from.content * (1.0 - smoothstep(p, 0.50, 0.85)) : 0.0
            let liveContentOpacity = hasSnapshot
                ? smoothstep(p, 0.12, 0.62)
                : lerpDouble(from.content, 1.0, smoothstep(p, 0.0, 0.55))
            return Pose(
                rect: rect,
                radius: radius,
                bottomRadius: bottomRadius,
                scrim: scrim,
                content: liveContentOpacity,
                surface: max(liveContentOpacity, resumeSnapOpacity),
                ghost: ghostOpacity,
                soft: softLevel,
                resumeSnapshot: resumeSnapOpacity
            )

        case .dragging(let anchorPose, let anchorBaseDy):
            let draggedPose = dragged(interactiveDragDy, rest: rest, isRegular: isRegular)
            guard let anchor = anchorPose else {
                return draggedPose
            }
            let b = min(1, max(0, rawDragBlend))
            if b >= 0.999 {
                return draggedPose
            }
            let extraDy = (interactiveDragDy - anchorBaseDy) * 0.62
            let shiftedRect = anchor.rect.offsetBy(dx: 0, dy: extraDy)
            return Pose(
                rect: lerp(shiftedRect, draggedPose.rect, b),
                radius: lerp(anchor.radius, draggedPose.radius, b),
                bottomRadius: lerp(anchor.bottomRadius, draggedPose.bottomRadius, b),
                scrim: lerpDouble(anchor.scrim, draggedPose.scrim, b),
                content: lerpDouble(anchor.content, draggedPose.content, b),
                surface: lerpDouble(anchor.surface, draggedPose.surface, b),
                ghost: lerpDouble(anchor.ghost, draggedPose.ghost, b),
                soft: lerpDouble(anchor.soft, draggedPose.soft, b),
                resumeSnapshot: 0
            )

        case .settling(let fromDy):
            let p = min(1, max(0, rawSettle))
            let currentDy = fromDy * CGFloat(1 - p)
            return dragged(currentDy, rest: rest, isRegular: isRegular)

        case .closing(
            let from,
            let fromRadius,
            let fromBottomRadius,
            let fromScrim,
            let fromContentOpacity,
            let initialSoft,
            let hadOrigin
        ):
            let p = min(1, max(0, rawClose))
            let baseContent = hasSnapshot ? 1.0 : fromContentOpacity
            if reduceMotion {
                let keep = 1 - (detachLatch != nil ? min(1, max(0, rawDetachFade)) : p)
                let anchor = detachLatch?.startPose
                var pose = rested
                pose.rect = anchor?.rect ?? from
                pose.radius = anchor?.radius ?? fromRadius
                pose.bottomRadius = anchor?.bottomRadius ?? fromBottomRadius
                pose.scrim = (anchor?.scrim ?? fromScrim) * keep
                pose.content = (anchor?.content ?? baseContent) * keep
                pose.surface = 0
                pose.ghost = 0
                pose.soft = 0
                return pose
            }

            // Smooth in-place dissolve driven strictly 0 -> 1 on a dedicated 160ms detach channel
            // whenever the source card scrolls off-screen, behind chrome, switches tabs, or recycles
            // mid-close (zero frame-1 opacity/scale pop even if detaching late in the close tail).
            if let latch = detachLatch {
                let u = min(1.0, max(0.0, rawDetachFade))
                let eased = smoothstep(u, 0.0, 1.0)
                let scale = 1.0 - 0.14 * eased
                let w = max(1, latch.startPose.rect.width * CGFloat(scale))
                let h = max(1, latch.startPose.rect.height * CGFloat(scale))
                let rect = CGRect(
                    x: latch.startPose.rect.midX - w / 2,
                    y: latch.startPose.rect.midY - h / 2,
                    width: w,
                    height: h
                )
                let keep = 1.0 - eased
                return Pose(
                    rect: rect,
                    radius: latch.startPose.radius,
                    bottomRadius: latch.startPose.bottomRadius,
                    scrim: latch.startPose.scrim * keep,
                    content: latch.startPose.content * keep,
                    surface: 0,
                    ghost: latch.startPose.ghost * keep,
                    soft: latch.startPose.soft,
                    resumeSnapshot: 0
                )
            }

            if hadOrigin, let origin, let target = liveOriginRect {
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

                let targetRadius = origin.cornerRadius
                let topRadius = lerp(fromRadius, targetRadius, pW)
                let bottomRadius = fromBottomRadius < fromRadius - 0.5
                    ? lerp(fromBottomRadius, topRadius, smoothstep(p, 0.0, 0.14))
                    : lerp(fromBottomRadius, targetRadius, pW)

                let hasGhostArt = origin.hasVisualBacking
                return Pose(
                    rect: rect,
                    radius: topRadius,
                    bottomRadius: bottomRadius,
                    scrim: fromScrim * (1 - smoothstep(p, 0.0, 0.76)),
                    content: baseContent * (1 - smoothstep(p, 0.24, 0.82)),
                    surface: 0.0,
                    ghost: hasGhostArt ? 1.0 : 0.0,
                    soft: initialSoft * (1 - smoothstep(p, 0.42, 0.86)),
                    resumeSnapshot: 0
                )
            }

            // Fallback close (no source card on screen when close started: nested stack or already off-screen).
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
            soft: 0,
            resumeSnapshot: 0
        )
    }

    private static func lerp(_ a: CGFloat, _ b: CGFloat, _ t: Double) -> CGFloat {
        a + (b - a) * CGFloat(t)
    }

    private static func lerpDouble(_ a: Double, _ b: Double, _ t: Double) -> Double {
        a + (b - a) * t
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
