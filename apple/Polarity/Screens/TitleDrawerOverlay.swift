import PolarKit
import SwiftUI
import UIKit

/// The phone's title sheet (`src/phone/TitleSheet.tsx` + `motion.ts`), natively.
///
/// It grows out of the poster that opened it and goes back into it, on crisp Netflix-iOS curves (a
/// critically damped spring, ω 18.5, in 380 ms; back with an exponential ease-out, τ 75 ms, over 340 ms), with
/// the web's fade schedule: the poster rides on top and fades off quickly, a neutral card stands in until the
/// title fades up over it, and the page behind dims and frosts.
///
/// What keeps it smooth: one animated clock (`DrawerMotion.clock`) drives every frame, and per frame only that
/// modifier's handful of transforms is recomputed. The title page is the modifier's `content`, laid out once at
/// the sheet's full size and only moved and scaled (never re-laid out, never rebuilt); the box is cut by a single
/// rounded mask; the poster's blur is a pre-softened copy crossfaded in, not a live filter. The title's page is
/// built a frame after the motion starts, and its tabs wait for the motion to end (`drawerSettled`).
struct TitleDrawerOverlay: View {
    @Bindable var drawer: TitleDrawerCoordinator
    @Bindable var model: AppModel
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.colorScheme) private var colorScheme

    @State private var phase: DrawerPhase = .open
    @State private var clock: Double = 0
    @State private var dragDy: CGFloat = 0
    @State private var crossedDismissThreshold = false
    @State private var built = false
    @State private var settled = true
    @State private var generation = 0

    nonisolated static func restFrame(
        geoSize: CGSize,
        safeAreaInsets: EdgeInsets,
        isRegularWidth: Bool
    ) -> (screen: CGSize, rest: CGRect) {
        let screenWidth = max(0, geoSize.width + safeAreaInsets.leading + safeAreaInsets.trailing)
        let screenHeight = max(0, geoSize.height + safeAreaInsets.top + safeAreaInsets.bottom)
        let screen = CGSize(width: screenWidth, height: screenHeight)
        let top = min(max(safeAreaInsets.top, 20) + 4, screenHeight)
        let sheetWidth = isRegularWidth ? max(0, min(screenWidth - 80, 680)) : screenWidth
        let rest = CGRect(
            x: max(0, (screenWidth - sheetWidth) / 2),
            y: top,
            width: max(0, sheetWidth),
            height: max(0, screenHeight - top)
        )
        return (screen, rest)
    }

    var body: some View {
        GeometryReader { geo in
            let layout = Self.restFrame(
                geoSize: geo.size,
                safeAreaInsets: geo.safeAreaInsets,
                isRegularWidth: horizontalSizeClass == .regular
            )
            let screen = layout.screen
            let rest = layout.rest
            let liveOrigin = validOrigin(drawer.origin, in: screen)

            pages(rest: rest)
                .modifier(DrawerMotion(
                    clock: clock,
                    phase: phase,
                    dragDy: dragDy,
                    origin: liveOrigin,
                    rest: rest,
                    screen: screen,
                    reduceMotion: reduceMotion,
                    reduceTransparency: reduceTransparency,
                    onScrimTap: { drawer.requestClose() }
                ))
                .ignoresSafeArea()
                .onAppear { begin() }
                .onChange(of: drawer.openCount) { _, _ in begin() }
                .onChange(of: drawer.isClosing) { _, closing in
                    if closing { beginClose(rest: rest, screen: screen) }
                }
                .sensoryFeedback(.impact(flexibility: .soft), trigger: crossedDismissThreshold) { _, crossed in
                    crossed
                }
                .background(ModalAccessibilityIsolator())
                .accessibilityAddTraits(.isModal)
                .accessibilityAction(.escape) { drawer.requestClose() }
        }
    }

    /// Ensures the origin frame is still visible on screen before animating back into it; otherwise slides down cleanly.
    private func validOrigin(_ origin: TitleDrawerOrigin?, in screen: CGSize) -> TitleDrawerOrigin? {
        guard let origin else { return nil }
        let frame = origin.box.flatMap { $0.artFrame.width > 1 ? $0.artFrame : ($0.frame.width > 1 ? $0.frame : nil) } ?? origin.frame
        let screenRect = CGRect(origin: .zero, size: screen)
        guard frame.width > 1, frame.height > 1, frame.intersects(screenRect) else {
            return nil
        }
        return origin
    }

    private var drawerSurface: Color {
        colorScheme == .light ? PolarColors.surface : PolarColors.canvas
    }

    /// The titles in the stack, laid out at the sheet's own size. Built once, then only moved by the motion.
    @ViewBuilder
    private func pages(rest: CGRect) -> some View {
        ZStack(alignment: .topLeading) {
            drawerSurface
            if built {
                ForEach(drawer.stack) { entry in
                    let isTop = entry.id == drawer.topEntry?.id
                    DrawerPage(
                        entry: entry,
                        isTop: isTop,
                        model: model,
                        canGoBack: drawer.canGoBack,
                        drawer: drawer,
                        onDragChanged: dragChanged,
                        onDragEnded: { dy, predicted in dragEnded(dy: dy, predicted: predicted, rest: rest) }
                    )
                    .equatable()
                    .opacity(isTop ? 1 : 0)
                    .allowsHitTesting(isTop)
                    .accessibilityHidden(!isTop)
                    .transition(.opacity.animation(.easeInOut(duration: 0.16)))
                }
            }
        }
        .frame(width: max(0, rest.width), height: max(0, rest.height), alignment: .topLeading)
        .environment(\.drawerSettled, settled)
        .allowsHitTesting(phase == .open || phase == .dragging)
    }

    // MARK: Phases

    private func run(_ ms: Double, then: @escaping () -> Void) {
        generation += 1
        let mine = generation
        clock = 0
        withAnimation(.linear(duration: ms / 1000)) {
            clock = ms
        } completion: {
            guard mine == generation else { return }
            then()
        }
    }

    private func begin() {
        // Always dismiss any active keyboard (e.g. opened from Search) so it never covers the drawer.
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
        dragDy = 0
        crossedDismissThreshold = false
        built = true
        if reduceMotion {
            generation += 1
            phase = .open
            settled = true
            return
        }
        settled = false
        generation += 1
        let mine = generation
        // This frame draws the poster where it is and builds the title (hidden); the motion starts on the next,
        // so a slow first frame delays its start rather than eating its first half.
        clock = 0
        phase = .opening
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.017) {
            guard mine == generation else { return }
            run(DrawerMotion.openMs) {
                phase = .open
                settled = true
            }
        }
    }

    private func beginClose(rest: CGRect, screen: CGSize) {
        // Close from wherever the sheet is drawn now (mid-open, or pulled down).
        let liveOrigin = validOrigin(drawer.origin, in: screen)
        let now = DrawerMotion.pose(clock: clock, phase: phase, dragDy: dragDy, origin: liveOrigin, rest: rest, reduceMotion: reduceMotion)
        if reduceMotion {
            generation += 1
            drawer.finishClose()
            return
        }
        if liveOrigin != nil {
            drawer.origin?.box?.hidden = true
        }
        phase = .closing(from: now.rect, radius: now.radius, scrim: now.scrim)
        run(DrawerMotion.closeMs) {
            drawer.finishClose()
            phase = .open
            clock = 0
            dragDy = 0
            crossedDismissThreshold = false
        }
    }

    private func dragChanged(_ dy: CGFloat) {
        switch phase {
        case .open, .dragging, .settling:
            generation += 1
            phase = .dragging
            let clamped = max(0, dy)
            dragDy = clamped
            let crossed = clamped > 120
            if crossed != crossedDismissThreshold {
                crossedDismissThreshold = crossed
            }
        default:
            break
        }
    }

    private func dragEnded(dy: CGFloat, predicted: CGFloat, rest: CGRect) {
        guard phase == .dragging else { return }
        let flung = predicted - dy > 140
        if dy > 120 || (flung && dy > 24) {
            drawer.requestClose()
            return
        }
        crossedDismissThreshold = false
        let from = dragDy
        phase = .settling(from: from)
        run(DrawerMotion.settleMs) {
            dragDy = 0
            phase = .open
        }
    }
}

enum DrawerPhase: Equatable {
    case opening
    case open
    case dragging
    /// Let go short of closing: back up from `from`.
    case settling(from: CGFloat)
    /// Going back into the poster (or down) from where the sheet was drawn.
    case closing(from: CGRect, radius: CGFloat, scrim: Double)
}

/// Every frame of the sheet's motion, from one clock (ms into the current phase). SwiftUI animates `clock`
/// linearly and evaluates only this modifier's body each frame; the curves are applied here, as the web samples
/// them into keyframes.
private struct DrawerMotion: ViewModifier, Animatable {
    var clock: Double
    let phase: DrawerPhase
    let dragDy: CGFloat
    let origin: TitleDrawerOrigin?
    let rest: CGRect
    let screen: CGSize
    let reduceMotion: Bool
    let reduceTransparency: Bool
    let onScrimTap: () -> Void

    nonisolated var animatableData: Double {
        get { clock }
        set { clock = newValue }
    }

    static let openOmega = 18.5
    static let openMs = 380.0
    static let closeTau = 75.0
    static let closeMs = 340.0
    static let settleMs = 240.0
    static let dim = 0.8
    static let sheetRadius: CGFloat = 14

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
        let p = Self.pose(clock: clock, phase: phase, dragDy: dragDy, origin: origin, rest: rest, reduceMotion: reduceMotion)
        let s = p.rect.width / max(rest.width, 1)
        let frosted = min(1, p.scrim / Self.dim)

        ZStack(alignment: .topLeading) {
            // The page behind: dimmed and frosted as the sheet comes up.
            Group {
                if reduceTransparency {
                    Color.black.opacity(min(0.92, p.scrim * 1.05))
                } else {
                    Rectangle()
                        .fill(.ultraThinMaterial)
                        .opacity(frosted)
                        .overlay(Color.black.opacity(p.scrim * 0.86))
                }
            }
            .frame(width: screen.width, height: screen.height)
            .contentShape(Rectangle())
            .onTapGesture(perform: onScrimTap)
            .accessibilityHidden(true)

            ZStack(alignment: .topLeading) {
                // The title, at its own size, scaled uniformly to the box's width from its top.
                content
                    .scaleEffect(s, anchor: .topLeading)
                    .offset(x: p.rect.minX, y: p.rect.minY)
                    .opacity(p.content)

                // Netflix's neutral card that the poster turns into before the title is there.
                if p.surface > 0.001 {
                    Color(UIColor { traits in
                        traits.userInterfaceStyle == .light
                            ? UIColor(red: 0.902, green: 0.902, blue: 0.922, alpha: 1)
                            : UIColor(red: 0.039, green: 0.039, blue: 0.047, alpha: 1)
                    })
                        .opacity(p.surface)
                        .frame(width: p.rect.width, height: p.rect.height)
                        .offset(x: p.rect.minX, y: p.rect.minY)
                        .allowsHitTesting(false)
                }

                if p.ghost > 0.001, let origin, let image = origin.image {
                    ghost(image, soft: origin.softened.image, pose: p, poster: origin.frame)
                        .allowsHitTesting(false)
                }
            }
            .frame(width: screen.width, height: screen.height, alignment: .topLeading)
            .mask(alignment: .topLeading) {
                UnevenRoundedRectangle(
                    topLeadingRadius: p.radius,
                    bottomLeadingRadius: p.bottomRadius,
                    bottomTrailingRadius: p.bottomRadius,
                    topTrailingRadius: p.radius,
                    style: .continuous
                )
                .frame(width: p.rect.width, height: p.rect.height)
                .offset(x: p.rect.minX, y: p.rect.minY)
            }
        }
        .frame(width: screen.width, height: screen.height, alignment: .topLeading)
    }

    /// The poster covering the box (aspect-filled, centred), its softened copy crossfading in as it grows.
    /// Drawn at the poster's own size and scaled, so nothing is laid out again per frame.
    @ViewBuilder
    private func ghost(_ image: UIImage, soft: UIImage?, pose p: Pose, poster: CGRect) -> some View {
        let g = max(p.rect.width / max(poster.width, 1), p.rect.height / max(poster.height, 1))
        let dx = p.rect.midX - poster.width / 2
        let dy = p.rect.midY - poster.height / 2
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

    /// A critically damped spring released from rest, `t` in ms.
    static func spring(_ t: Double) -> Double {
        let u = openOmega * t / 1000
        return t >= openMs ? 1 : 1 - (1 + u) * exp(-u)
    }

    /// The close's ease-out, normalised to land on 1 at `closeMs`.
    static func easeOut(_ t: Double) -> Double {
        t >= closeMs ? 1 : (1 - exp(-t / closeTau)) / (1 - exp(-closeMs / closeTau))
    }

    /// Linear between `t0` and `t1` ms, held before and after.
    static func ramp(_ t: Double, _ t0: Double, _ t1: Double, _ from: Double, _ to: Double) -> Double {
        if t <= t0 { return from }
        if t >= t1 { return to }
        return from + (to - from) * (t - t0) / (t1 - t0)
    }

    static func pose(clock t: Double, phase: DrawerPhase, dragDy: CGFloat, origin: TitleDrawerOrigin?, rest: CGRect, reduceMotion: Bool) -> Pose {
        let rested = Pose(rect: rest, radius: sheetRadius, bottomRadius: 0, scrim: dim, content: 1, surface: 0, ghost: 0, soft: 0)
        switch phase {
        case .open:
            return rested

        case .opening:
            let p = spring(t)
            guard let origin, !reduceMotion else {
                var pose = rested
                pose.rect = rest.offsetBy(dx: 0, dy: reduceMotion ? 0 : (1 - p) * rest.height)
                pose.scrim = reduceMotion ? dim : p * dim
                pose.content = reduceMotion ? 1 : ramp(t, 0, 160, 0, 1)
                return pose
            }
            return Pose(
                rect: lerp(origin.frame, rest, p),
                radius: lerp(origin.cornerRadius, sheetRadius, p),
                bottomRadius: lerp(origin.cornerRadius, 0, p),
                scrim: min(dim, p * 1.3),
                content: ramp(t, 150, 330, 0, 1),
                surface: ramp(t, 200, 360, 1, 0),
                ghost: origin.image != nil ? ramp(t, 90, 200, 1, 0) : 0,
                soft: ramp(t, 25, 140, 0, 1)
            )

        case .dragging:
            return dragged(dragDy, rest: rest)

        case .settling(let from):
            let k = min(1, t / settleMs)
            // ease-out quint, as the web's cubic-bezier(0.23, 1, 0.32, 1) settles
            return dragged(from * CGFloat(pow(1 - k, 5)), rest: rest)

        case .closing(let from, let fromRadius, let fromScrim):
            let p = easeOut(t)
            if let origin, !reduceMotion {
                return Pose(
                    rect: lerp(from, origin.frame, p),
                    radius: lerp(fromRadius, origin.cornerRadius, p),
                    bottomRadius: lerp(0, origin.cornerRadius, p),
                    scrim: ramp(t, 0, 170, fromScrim, 0),
                    content: ramp(t, 0, 110, 1, 0),
                    surface: ramp(t, 0, 95, 0, 1),
                    ghost: origin.image != nil ? ramp(t, 30, 130, 0, 1) : 0,
                    soft: ramp(t, 50, 240, 1, 0)
                )
            }
            var pose = rested
            let lift = from.minY - rest.minY
            pose.rect = CGRect(x: from.minX, y: rest.minY + lerp(lift, rest.height + 40, p), width: from.width, height: from.height)
            pose.scrim = fromScrim * (1 - p)
            return pose
        }
    }

    /// The sheet under a finger `dy` down: following it at 0.62, shrinking toward the middle (web: `apply`).
    private static func dragged(_ dy: CGFloat, rest: CGRect) -> Pose {
        let s = 1 - 0.2 * min(1, dy / 420)
        let away = Double(min(1, dy / 260))
        let w = rest.width * s
        let h = rest.height * s
        return Pose(
            rect: CGRect(x: rest.minX + (rest.width - w) / 2, y: rest.minY + dy * 0.62, width: w, height: h),
            radius: sheetRadius,
            bottomRadius: dy > 0 ? sheetRadius : 0,
            scrim: dim * (1 - 0.85 * away),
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

/// Marks the drawer's UIKit container `accessibilityViewIsModal = true` so VoiceOver cannot reach
/// the underlying `UITabBarController` while the sheet is open, restoring prior values on teardown (`APPLE-31`).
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
            let targets = [superview, superview?.superview].compactMap { $0 }
            for target in targets {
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

/// One title in the sheet. Equatable on what it shows, so nothing around it builds the title again.
private struct DrawerPage: View, Equatable {
    let entry: TitleDrawerEntry
    let isTop: Bool
    @Bindable var model: AppModel
    let canGoBack: Bool
    let drawer: TitleDrawerCoordinator
    let onDragChanged: (CGFloat) -> Void
    let onDragEnded: (CGFloat, CGFloat) -> Void

    nonisolated static func == (a: Self, b: Self) -> Bool {
        a.entry.id == b.entry.id && a.isTop == b.isTop && a.canGoBack == b.canGoBack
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
            onDragEnded: onDragEnded
        )
    }
}
