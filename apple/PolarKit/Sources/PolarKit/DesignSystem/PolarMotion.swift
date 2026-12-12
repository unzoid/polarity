import SwiftUI
import UIKit

/// Polarity's motion curves and springs, aligned with the Polarity iOS Design Parity spec and
/// `src/lib/ui/motion.ts`: critically damped by default, crisp 180–340ms tactile timings, and
/// opacity-only `<= 160ms` fallbacks when Reduce Motion is enabled.
public enum PolarMotion {
    /// Default UI spring — critically damped, zero overshoot (`springs.ui`).
    public static let ui = Animation.spring(duration: 0.28, bounce: 0)
    /// Sheets opened by a button press (`springs.sheet`).
    public static let sheet = Animation.spring(duration: 0.30, bounce: 0)
    /// Bottom sheet traveling screen height (`springs.bottomSheet`).
    public static let bottomSheet = Animation.spring(duration: 0.35, bounce: 0)
    /// Profile sheet & stepped-back stage (`springs.profileSheet`, critically damped ω 20/s).
    public static let profileSheet = Animation.interpolatingSpring(mass: 1, stiffness: 400, damping: 40)
    /// A step settling into place with subtle overshoot (`springs.settle`).
    public static let settle = Animation.spring(duration: 0.30, bounce: 0.15)
    /// Drawer panel easing (`cubic-bezier(0.32, 0.72, 0, 1)`, 260ms).
    public static let drawer = Animation.timingCurve(0.32, 0.72, 0, 1, duration: 0.26)
    /// Tab / page panel cross-switch (critically damped spring: mass 1, stiffness 411, damping 40.55).
    public static let tabs = Animation.interpolatingSpring(mass: 1, stiffness: 411, damping: 40.55)
    /// Tactile button / card / chip press response (180ms critically damped spring).
    public static let press = Animation.spring(duration: 0.18, bounce: 0)

    /// Netflix-matched Title OPEN geometry curve (420ms, zero overshoot, RMSE 0.0062 across 4 captures).
    public static let titleOpen = Animation.timingCurve(0.20, 0.20, 0.22, 1.0, duration: 0.42)
    /// Title OPEN detail page opacity bloom — starts as blurred poster dissolves (~180ms),
    /// crosses 50% right as geometry settles (~350ms), finishes smoothly at ~520ms.
    public static let titleOpenReveal = Animation.timingCurve(0.35, 0.0, 0.65, 1.0, duration: 0.34).delay(0.18)
    /// Netflix-matched Title CLOSE critically-damped spring (zero bounce, ~440ms visual settle, RMSE 3.57px).
    public static let titleClose = Animation.spring(duration: 0.44, bounce: 0)
    /// Interactive swipe-down release close preserving downward flick momentum (zero bounce).
    public static func titleCloseInteractive(initialVelocity: Double) -> Animation {
        Animation.interpolatingSpring(duration: 0.44, bounce: 0, initialVelocity: initialVelocity)
    }
    /// Fallback close spring when no source card origin is on screen (nested stack or scrolled off-screen).
    public static let titleCloseFallback = Animation.spring(duration: 0.34, bounce: 0)
    /// Interactive swipe-down cancel snap-back spring (critically damped, zero overshoot).
    public static let titleSettle = Animation.spring(duration: 0.30, bounce: 0)
    /// Hero backdrop crossfade / settle (`0.95s`, scale `1.06 → 1`, `5%` x-shift).
    public static let heroArt = Animation.timingCurve(0.22, 1, 0.36, 1, duration: 0.95)
    /// Hero body entrance (`0.60s`, `0.18s` delay, `12pt` rise).
    public static let heroBody = Animation.timingCurve(0.22, 1, 0.36, 1, duration: 0.60).delay(0.18)
    /// Decoded artwork fade-in (`180ms`, within 150–220ms).
    public static let imageFade = Animation.easeOut(duration: 0.18)
    /// Toast opacity fade (`180ms`).
    public static let toastOpacity = Animation.easeOut(duration: 0.18)
    /// Toast 12pt vertical rise (`240ms`).
    public static let toastMove = Animation.timingCurve(0.23, 1, 0.32, 1, duration: 0.24)
    /// Reduce Motion opacity-only fallback (`140ms <= 160ms`).
    public static let reduced = Animation.easeOut(duration: 0.14)

    /// A selection moving (a tab's underline, a chosen pill).
    public static let snappy = Animation.spring(duration: 0.26, bounce: 0.12)
    /// Content coming in after a switch.
    public static let gentle = Animation.smooth(duration: 0.32)
    /// Small state changes (a chip turning on).
    public static let quick = Animation.spring(duration: 0.18, bounce: 0)

    /// Returns `PolarMotion.reduced` (opacity-only `<= 160ms`) when Reduce Motion is active.
    public static func adaptive(_ animation: Animation, reduced: Bool) -> Animation {
        reduced ? Self.reduced : animation
    }

    /// The direction from one position in a list of choices to another.
    public static func edge<T: Equatable>(from old: T, to new: T, in order: [T]) -> Edge {
        let a = order.firstIndex(of: old) ?? 0
        let b = order.firstIndex(of: new) ?? 0
        return b >= a ? .trailing : .leading
    }

    /// Projected resting distance for a flick (`project` in `src/lib/ui/motion.ts`, Apple Designing Fluid Interfaces).
    /// Velocity is in points per second.
    public static func project(velocity: CGFloat, decelerationRate: CGFloat = 0.998) -> CGFloat {
        ((velocity / 1000.0) * decelerationRate) / (1.0 - decelerationRate)
    }

    /// Progressive resistance past a scroll/drag boundary (`rubberband` in `src/lib/ui/motion.ts`).
    public static func rubberband(overshoot: CGFloat, dimension: CGFloat, constant: CGFloat = 0.55) -> CGFloat {
        guard dimension > 0 else { return 0 }
        return (overshoot * dimension * constant) / (dimension + constant * abs(overshoot))
    }

    #if os(iOS)
    /// Render-server Core Animation timing tokens shared by Polarity's cold-launch intro and
    /// profile-switch curtain (`PolarStageView`), calibrated for zero-hitch 120Hz ProMotion playback.
    public enum Stage {
        public static let frameRate = CAFrameRateRange(minimum: 80, maximum: 120, preferred: 120)

        public static var emphasizedOut: CAMediaTimingFunction {
            CAMediaTimingFunction(controlPoints: 0.23, 1.0, 0.32, 1.0)
        }
        public static var heroOut: CAMediaTimingFunction {
            CAMediaTimingFunction(controlPoints: 0.22, 1.0, 0.36, 1.0)
        }
        public static var drawer: CAMediaTimingFunction {
            CAMediaTimingFunction(controlPoints: 0.32, 0.72, 0.0, 1.0)
        }
        public static var standard: CAMediaTimingFunction {
            CAMediaTimingFunction(controlPoints: 0.33, 0.0, 0.67, 1.0)
        }
        public static var reducedOut: CAMediaTimingFunction {
            CAMediaTimingFunction(name: .easeOut)
        }

        /// Critically damped settle (`ζ = 1.0, ω = 20`, 95% at ~240ms) matching `profileSheet`.
        public static let markSettle = (stiffness: 400.0, damping: 40.0)
        /// Critically damped travel (`ζ = 1.0, ω = 18.4`, 95% at ~260ms).
        public static let avatarTravel = (stiffness: 340.0, damping: 36.9)
        /// Subtle organic settle pop (`ζ = 0.705`, peaks +4.4% at ~240ms; scale channel only).
        public static let avatarPop = (stiffness: 340.0, damping: 26.0)
        /// Critically damped landing (`ζ = 1.0`, 95% at ~235ms) matching `tabs`.
        public static let land = (stiffness: 411.0, damping: 40.55)
    }
    #endif
}

public extension AnyTransition {
    /// Directional `±30pt` slide + simultaneous opacity crossfade on `PolarMotion.tabs`
    /// (critically-damped spring: mass 1, stiffness 411, damping 40.55), falling back to
    /// opacity-only `<= 160ms` when `reduced`.
    static func polarSwap(from edge: Edge, reduced: Bool) -> AnyTransition {
        guard !reduced else { return .opacity.animation(PolarMotion.reduced) }
        let travel: CGFloat = edge == .trailing ? 30 : -30
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(x: travel)).animation(PolarMotion.tabs),
            removal: .opacity.combined(with: .offset(x: -travel)).animation(PolarMotion.tabs)
        )
    }

    /// Clean in-place fade-in for arriving content (zero vertical jump inside lazy stacks).
    static func polarRise(reduced: Bool) -> AnyTransition {
        .opacity.animation(reduced ? PolarMotion.reduced : PolarMotion.imageFade)
    }

    /// Bottom toast 12pt rise (`240ms`) + opacity (`180ms`), collapsing to opacity-only `<= 160ms` when `reduced`.
    static func polarToast(reduced: Bool) -> AnyTransition {
        guard !reduced else { return .opacity.animation(PolarMotion.reduced) }
        return .asymmetric(
            insertion: .opacity.animation(PolarMotion.toastOpacity)
                .combined(with: .offset(y: 12).animation(PolarMotion.toastMove)),
            removal: .opacity.animation(PolarMotion.toastOpacity)
                .combined(with: .offset(y: 12).animation(PolarMotion.toastMove))
        )
    }
}

// MARK: - Directional Slide + Dual-Alpha Tab Transition (iOS 17–26+)

#if os(iOS)
/// Directional horizontal slide + simultaneous crossfade animator for `UITabBarController`:
/// - Horizontal slide `±30pt` (`dy = 0`, `scale = 1.0`, `blur = 0`; RTL-mirrored):
///   higher-index moves `fromView: 0 → -30pt`, `toView: +30pt → 0` (reversed for lower-index)
/// - Unified critically-damped physics spring (`mass: 1.0`, `stiffness: 411.0`, `damping: 40.55`,
///   `response ≈ 0.31s`, visual settle `~350–365ms`) driving translation and dual-alpha crossfade
///   together with `allowsGroupOpacity = true` on both transitioning layers to avoid sublayer
///   occlusion darkening at midpoint
/// - 0ms gap, 100% simultaneous overlap, incoming view composited above outgoing over pure
///   dark (`#000000`) / system light canvas (ephemeral subview preserves Liquid Glass sampling)
/// - Opacity-only (`140ms`, `.easeOut`, `0pt` travel) when Reduce Motion, sidebar visibility,
///   or unknown direction applies
/// - Interruptible at 120Hz: mid-flight rapid switches capture live `layer.presentation()` `tx`
///   and `alpha` for seamless spring handoff without snapping views back to rest
@MainActor
private final class NetflixTabTransitionAnimator: NSObject, UIViewControllerAnimatedTransitioning {
    struct CapturedViewState {
        let tx: CGFloat
        let alpha: CGFloat
    }

    private static let springMass: CGFloat = 1.0
    private static let springStiffness: CGFloat = 411.0
    private static let springDamping: CGFloat = 40.55
    private static let visualSettleDuration: TimeInterval = 0.35
    private static let reducedMotionDuration: TimeInterval = 0.14

    private let direction: CGFloat
    private let opacityOnly: Bool
    private let travel: CGFloat
    private let handoffStates: [ObjectIdentifier: CapturedViewState]

    private var activeAnimator: UIViewPropertyAnimator?
    private var activeCompletion: (@MainActor (Bool) -> Void)?
    private weak var activeFromView: UIView?
    private weak var activeToView: UIView?
    private var initialFromState = CapturedViewState(tx: 0, alpha: 1)
    private var initialToState = CapturedViewState(tx: 0, alpha: 0)

    init(
        direction: CGFloat,
        opacityOnly: Bool,
        travel: CGFloat = 30,
        handoffStates: [ObjectIdentifier: CapturedViewState] = [:]
    ) {
        self.direction = direction
        self.opacityOnly = opacityOnly
        self.travel = travel
        self.handoffStates = handoffStates
        super.init()
    }

    /// Captures live presentation transforms and opacities of both transitioning views before
    /// finishing the current transition synchronously so the next transition launches smoothly
    /// from the exact on-screen frame without snapping.
    func interruptForHandoff() -> [ObjectIdentifier: CapturedViewState] {
        guard activeAnimator != nil else {
            return [:]
        }
        var snapshot: [ObjectIdentifier: CapturedViewState] = [:]
        if let fromView = activeFromView {
            snapshot[ObjectIdentifier(fromView)] = Self.capturePresentationState(
                of: fromView,
                fallback: initialFromState
            )
        }
        if let toView = activeToView {
            snapshot[ObjectIdentifier(toView)] = Self.capturePresentationState(
                of: toView,
                fallback: initialToState
            )
        }
        finishImmediatelyIfRunning()
        return snapshot
    }

    func finishImmediatelyIfRunning() {
        guard let animator = activeAnimator else { return }

        let completion = activeCompletion
        activeAnimator = nil
        activeCompletion = nil
        activeFromView = nil
        activeToView = nil

        Self.stopAnimatorImmediately(animator)
        completion?(false)
    }

    private static func stopAnimatorImmediately(_ animator: UIViewPropertyAnimator) {
        switch animator.state {
        case .active:
            animator.stopAnimation(true)
        case .stopped:
            animator.finishAnimation(at: .current)
        case .inactive:
            break
        @unknown default:
            animator.stopAnimation(true)
        }
    }

    private static func capturePresentationState(
        of view: UIView,
        fallback: CapturedViewState
    ) -> CapturedViewState {
        if let presentation = view.layer.presentation() {
            let tx = presentation.transform.m41
            let alpha = CGFloat(presentation.opacity)
            return CapturedViewState(
                tx: tx.isFinite ? tx : fallback.tx,
                alpha: alpha.isFinite ? min(max(alpha, 0), 1) : fallback.alpha
            )
        }
        return fallback
    }

    func transitionDuration(using transitionContext: (any UIViewControllerContextTransitioning)?) -> TimeInterval {
        opacityOnly ? Self.reducedMotionDuration : Self.visualSettleDuration
    }

    func animateTransition(using transitionContext: any UIViewControllerContextTransitioning) {
        guard let toVC = transitionContext.viewController(forKey: .to),
              let toView = transitionContext.view(forKey: .to) else {
            transitionContext.completeTransition(false)
            return
        }
        let fromView = transitionContext.view(forKey: .from)
        let container = transitionContext.containerView
        let previousClips = container.clipsToBounds
        let previousFromGroupOpacity = fromView?.layer.allowsGroupOpacity
        let previousToGroupOpacity = toView.layer.allowsGroupOpacity

        let isRTL = UIView.userInterfaceLayoutDirection(for: container.semanticContentAttribute) == .rightToLeft
        let effectiveDir: CGFloat = isRTL ? -direction : direction
        let shouldSlide = !opacityOnly

        let startFromState: CapturedViewState
        if let fromView, let captured = handoffStates[ObjectIdentifier(fromView)] {
            startFromState = CapturedViewState(
                tx: shouldSlide ? captured.tx : 0,
                alpha: captured.alpha
            )
        } else {
            startFromState = CapturedViewState(tx: 0, alpha: 1)
        }

        let startToState: CapturedViewState
        if let captured = handoffStates[ObjectIdentifier(toView)] {
            startToState = CapturedViewState(
                tx: shouldSlide ? captured.tx : 0,
                alpha: captured.alpha
            )
        } else {
            startToState = CapturedViewState(
                tx: shouldSlide ? effectiveDir * travel : 0,
                alpha: 0
            )
        }

        initialFromState = startFromState
        initialToState = startToState
        activeFromView = fromView
        activeToView = toView

        let finalFrame = transitionContext.finalFrame(for: toVC)
        let targetFrame = finalFrame.isEmpty ? container.bounds : finalFrame

        // Ephemeral canvas subview matches pure dark (#000000) / light system canvas without
        // mutating `containerView.backgroundColor`, preserving floating tab bar backdrop sampling.
        let canvasView = UIView(frame: container.bounds)
        canvasView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        canvasView.isUserInteractionEnabled = false
        canvasView.backgroundColor = UIColor { traits in
            traits.userInterfaceStyle == .light ? .systemBackground : .black
        }

        UIView.performWithoutAnimation {
            CATransaction.begin()
            CATransaction.setDisableActions(true)

            container.clipsToBounds = true
            container.insertSubview(canvasView, at: 0)

            fromView?.layer.removeAllAnimations()
            toView.layer.removeAllAnimations()

            // Composite each tab page as an atomic opacity group during the crossfade so nested
            // hosting/background sublayers do not compound occlusion and dip midpoint brightness.
            fromView?.layer.allowsGroupOpacity = true
            toView.layer.allowsGroupOpacity = true

            // Reset transform before inspecting/updating frame; skip redundant layout passes
            // when the incoming view already matches its target size.
            toView.transform = .identity
            let previousSize = toView.bounds.size
            if !toView.frame.equalTo(targetFrame) {
                toView.frame = targetFrame
            }

            // Composite incoming view strictly above outgoing view for simultaneous crossfade.
            container.addSubview(toView)

            if previousSize != targetFrame.size {
                toView.layoutIfNeeded()
            }

            if let fromView {
                fromView.alpha = startFromState.alpha
                fromView.transform = startFromState.tx == 0
                    ? .identity
                    : CGAffineTransform(translationX: startFromState.tx, y: 0)
            }

            toView.alpha = startToState.alpha
            toView.transform = startToState.tx == 0
                ? .identity
                : CGAffineTransform(translationX: startToState.tx, y: 0)

            CATransaction.commit()
        }

        let primaryAnimator: UIViewPropertyAnimator
        if opacityOnly {
            primaryAnimator = UIViewPropertyAnimator(duration: Self.reducedMotionDuration, curve: .easeOut)
            primaryAnimator.isUserInteractionEnabled = true
            primaryAnimator.isInterruptible = true
            primaryAnimator.addAnimations {
                fromView?.alpha = 0
                toView.alpha = 1
            }
        } else {
            let primarySpring = UISpringTimingParameters(
                mass: Self.springMass,
                stiffness: Self.springStiffness,
                damping: Self.springDamping,
                initialVelocity: .zero
            )
            primaryAnimator = UIViewPropertyAnimator(duration: 0, timingParameters: primarySpring)
            primaryAnimator.isUserInteractionEnabled = true
            primaryAnimator.isInterruptible = true

            let slideOutX = -effectiveDir * travel
            primaryAnimator.addAnimations {
                fromView?.transform = CGAffineTransform(translationX: slideOutX, y: 0)
                fromView?.alpha = 0
                toView.transform = .identity
                toView.alpha = 1
            }
        }

        var didComplete = false
        let finish: @MainActor (Bool) -> Void = { [weak self] cancelled in
            guard !didComplete else { return }
            didComplete = true

            UIView.performWithoutAnimation {
                CATransaction.begin()
                CATransaction.setDisableActions(true)

                canvasView.removeFromSuperview()
                fromView?.layer.removeAllAnimations()
                toView.layer.removeAllAnimations()
                if let fromView, let previousFromGroupOpacity {
                    fromView.layer.allowsGroupOpacity = previousFromGroupOpacity
                }
                toView.layer.allowsGroupOpacity = previousToGroupOpacity
                fromView?.transform = .identity
                fromView?.alpha = 1
                toView.transform = .identity
                toView.alpha = 1
                container.clipsToBounds = previousClips
                if cancelled {
                    toView.removeFromSuperview()
                }

                CATransaction.commit()
            }

            self?.activeAnimator = nil
            self?.activeCompletion = nil
            self?.activeFromView = nil
            self?.activeToView = nil
            transitionContext.completeTransition(!cancelled)
        }

        primaryAnimator.addCompletion { _ in
            finish(transitionContext.transitionWasCancelled)
        }

        activeAnimator = primaryAnimator
        activeCompletion = finish
        primaryAnimator.startAnimation()
    }
}

/// Forwarding `UITabBarControllerDelegate` proxy for iOS 17–26+ that preserves SwiftUI's internal tab delegate
/// (via full ObjC forwarding) while supplying the critically-damped directional slide + crossfade animator
/// uniformly across all tabs.
@MainActor
private final class NetflixTabCrossfadeProxy: NSObject, UITabBarControllerDelegate {
    private nonisolated static let animationControllerSelector = #selector(
        UITabBarControllerDelegate.tabBarController(_:animationControllerForTransitionFrom:to:)
    )

    nonisolated(unsafe) weak var originalDelegate: (any UITabBarControllerDelegate)?
    var reduceMotion: Bool = false
    private weak var inFlightAnimator: NetflixTabTransitionAnimator?

    func finishInFlightIfNeeded() {
        inFlightAnimator?.finishImmediatelyIfRunning()
        inFlightAnimator = nil
    }

    func tabBarController(
        _ tabBarController: UITabBarController,
        animationControllerForTransitionFrom fromVC: UIViewController,
        to toVC: UIViewController
    ) -> (any UIViewControllerAnimatedTransitioning)? {
        guard fromVC !== toVC else { return nil }

        let handoffStates = inFlightAnimator?.interruptForHandoff() ?? [:]
        inFlightAnimator = nil

        let fromIdx = visualIndex(of: fromVC, in: tabBarController)
        let toIdx = visualIndex(of: toVC, in: tabBarController)
        let hasDirection: Bool
        let direction: CGFloat
        if let fromIdx, let toIdx, fromIdx != toIdx {
            hasDirection = true
            direction = toIdx > fromIdx ? 1 : -1
        } else {
            hasDirection = false
            direction = 0
        }

        var sidebarVisible = false
        if #available(iOS 18.0, *) {
            sidebarVisible = !tabBarController.sidebar.isHidden
        }

        let opacityOnly = reduceMotion
            || sidebarVisible
            || !hasDirection

        let animator = NetflixTabTransitionAnimator(
            direction: direction,
            opacityOnly: opacityOnly,
            handoffStates: handoffStates
        )
        inFlightAnimator = animator
        return animator
    }

    /// Resolves tab index without ever touching `UITab.viewController` (which would eagerly instantiate lazy tabs).
    private func visualIndex(of vc: UIViewController, in tbc: UITabBarController) -> Int? {
        if #available(iOS 18.0, *), !tbc.tabs.isEmpty {
            if let idx = tabIndexByTree(of: vc, in: tbc.tabs) {
                return idx
            }
            if isSearchTabController(vc),
               let idx = tbc.tabs.firstIndex(where: { $0 is UISearchTab })
            {
                return idx
            }
            return nil
        }
        if let idx = tbc.viewControllers?.firstIndex(of: vc) {
            return idx
        }
        return tbc.children.firstIndex(of: vc)
    }

    @available(iOS 18.0, *)
    private func tabIndexByTree(of vc: UIViewController, in tabs: [UITab]) -> Int? {
        if let tab = vc.tab, let idx = tabs.firstIndex(where: { $0 === tab }) {
            return idx
        }
        for child in vc.children {
            if let idx = tabIndexByTree(of: child, in: tabs) {
                return idx
            }
        }
        return nil
    }

    @available(iOS 18.0, *)
    private func isSearchTabController(_ vc: UIViewController) -> Bool {
        if vc.tab is UISearchTab || vc is UISearchContainerViewController {
            return true
        }
        return vc.children.contains { isSearchTabController($0) }
    }

    nonisolated override func responds(to aSelector: Selector!) -> Bool {
        guard let aSelector else { return false }
        if aSelector == Self.animationControllerSelector {
            return true
        }
        if super.responds(to: aSelector) {
            return true
        }
        if let original = originalDelegate, original !== self {
            return original.responds(to: aSelector)
        }
        return false
    }

    nonisolated override func conforms(to aProtocol: Protocol) -> Bool {
        if super.conforms(to: aProtocol) {
            return true
        }
        if let original = originalDelegate, original !== self {
            return original.conforms(to: aProtocol)
        }
        return false
    }

    nonisolated override func forwardingTarget(for aSelector: Selector!) -> Any? {
        guard let aSelector else { return super.forwardingTarget(for: aSelector) }
        if aSelector == Self.animationControllerSelector {
            return nil
        }
        if let original = originalDelegate, original !== self, original.responds(to: aSelector) {
            return original
        }
        return super.forwardingTarget(for: aSelector)
    }
}

@MainActor
private final class NetflixTabCrossfadeHostController: UIViewController {
    var reduceMotion: Bool = false {
        didSet { proxy?.reduceMotion = reduceMotion }
    }

    private var proxy: NetflixTabCrossfadeProxy?
    private weak var attachedTabBarController: UITabBarController?

    override func loadView() {
        let v = UIView()
        v.backgroundColor = .clear
        v.isUserInteractionEnabled = false
        view = v
    }

    override func didMove(toParent parent: UIViewController?) {
        super.didMove(toParent: parent)
        attachIfNeeded()
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        attachIfNeeded()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        attachIfNeeded()
        DispatchQueue.main.async { [weak self] in
            self?.attachIfNeeded()
        }
    }

    func attachIfNeeded() {
        guard let tbc = locateTabBarController() else { return }
        if attachedTabBarController === tbc, tbc.delegate === proxy {
            proxy?.reduceMotion = reduceMotion
            return
        }
        if let existing = tbc.delegate as? NetflixTabCrossfadeProxy {
            existing.reduceMotion = reduceMotion
            proxy = existing
            attachedTabBarController = tbc
            return
        }
        let currentDelegate = tbc.delegate
        let newProxy = NetflixTabCrossfadeProxy()
        newProxy.originalDelegate = currentDelegate
        newProxy.reduceMotion = reduceMotion
        proxy = newProxy
        attachedTabBarController = tbc
        // Assign after setting `originalDelegate` so UIKit caches selector availability via `responds(to:)`.
        tbc.delegate = newProxy
    }

    func detach() {
        proxy?.finishInFlightIfNeeded()
        if let tbc = attachedTabBarController, tbc.delegate === proxy {
            tbc.delegate = proxy?.originalDelegate
        }
        attachedTabBarController = nil
        proxy = nil
    }

    private func locateTabBarController() -> UITabBarController? {
        if let tbc = tabBarController { return tbc }
        var cursor = parent
        var topParent: UIViewController?
        while let current = cursor {
            if let tbc = current as? UITabBarController { return tbc }
            topParent = current
            cursor = current.parent
        }
        if let root = view.window?.rootViewController,
           let found = Self.findTabBarController(in: root)
        {
            return found
        }
        if let topParent {
            return Self.findTabBarController(in: topParent)
        }
        return nil
    }

    private static func findTabBarController(in root: UIViewController) -> UITabBarController? {
        if let tbc = root as? UITabBarController { return tbc }
        for child in root.children {
            if let found = findTabBarController(in: child) { return found }
        }
        return nil
    }
}

private struct NetflixTabCrossfadeHook<Selection: Equatable>: UIViewControllerRepresentable {
    let selection: Selection
    let reduceMotion: Bool

    func makeUIViewController(context: Context) -> NetflixTabCrossfadeHostController {
        let controller = NetflixTabCrossfadeHostController()
        controller.reduceMotion = reduceMotion
        return controller
    }

    func updateUIViewController(_ uiViewController: NetflixTabCrossfadeHostController, context: Context) {
        _ = selection
        uiViewController.reduceMotion = reduceMotion
        uiViewController.attachIfNeeded()
    }

    static func dismantleUIViewController(_ uiViewController: NetflixTabCrossfadeHostController, coordinator: ()) {
        uiViewController.detach()
    }
}
#endif

public extension View {
    /// Installs the interruptible critically-damped page-to-page transition (`±30pt` directional
    /// slide + simultaneous crossfade, `mass: 1.0`, `stiffness: 411.0`, `damping: 40.55`) across
    /// all tabs on iOS 17–26+ `UITabBarController`s. No-op on tvOS.
    @ViewBuilder
    func polarNetflixTabCrossfade<Selection: Equatable>(selection: Selection, reduceMotion: Bool) -> some View {
        #if os(iOS)
        background(
            NetflixTabCrossfadeHook(selection: selection, reduceMotion: reduceMotion)
                .frame(width: 0, height: 0)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        )
        #else
        self
        #endif
    }

    func polarNetflixTabCrossfade(reduceMotion: Bool) -> some View {
        polarNetflixTabCrossfade(selection: 0, reduceMotion: reduceMotion)
    }

    /// Standard tactile press feedback (`0.18s` spring, scale `0.97`; opacity-only under Reduce Motion).
    func polarPressable() -> some View {
        buttonStyle(PolarPressStyle())
    }

    /// Icon button press feedback (`0.18s` spring, scale `0.92`, opacity `0.72`; opacity-only under Reduce Motion).
    func polarIconPressable() -> some View {
        buttonStyle(PolarIconPressStyle())
    }

    /// Chip press feedback (`0.18s` spring, scale `0.96`; opacity-only under Reduce Motion).
    func polarChipPressable() -> some View {
        buttonStyle(PolarChipPressStyle())
    }

    /// Tactile card press style with subtle scale (`0.97` default; opacity-only under Reduce Motion).
    func polarCardPressable(scale: CGFloat = 0.97) -> some View {
        buttonStyle(PolarCardPressStyle(scale: scale))
    }
}

/// Standard press for text buttons and pills (`0.18s` spring, scale `0.97`).
public struct PolarPressStyle: ButtonStyle {
    private let scale: CGFloat
    private let pressedOpacity: Double
    @Environment(\.motionReduced) private var reduced

    public init(scale: CGFloat = 0.97, pressedOpacity: Double = 0.84) {
        self.scale = scale
        self.pressedOpacity = pressedOpacity
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? pressedOpacity : 1)
            .scaleEffect(configuration.isPressed && !reduced ? scale : 1)
            .animation(reduced ? PolarMotion.reduced : PolarMotion.press, value: configuration.isPressed)
    }
}

/// Tactile press for bare icon buttons (`0.18s` spring, scale `0.92`, opacity `0.72`).
public struct PolarIconPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduced

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.72 : 1)
            .scaleEffect(configuration.isPressed && !reduced ? 0.92 : 1)
            .animation(reduced ? PolarMotion.reduced : PolarMotion.press, value: configuration.isPressed)
    }
}

/// Tactile press for filter and scope chips (`0.18s` spring, scale `0.96`).
public struct PolarChipPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduced

    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.86 : 1)
            .scaleEffect(configuration.isPressed && !reduced ? 0.96 : 1)
            .animation(reduced ? PolarMotion.reduced : PolarMotion.press, value: configuration.isPressed)
    }
}

/// Tactile press spring for interactive cards & list rows (`0.18s` spring, scale `0.97`).
public struct PolarCardPressStyle: ButtonStyle {
    private let scale: CGFloat
    @Environment(\.motionReduced) private var reduced

    public init(scale: CGFloat = 0.97) {
        self.scale = scale
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduced ? scale : 1)
            .opacity(configuration.isPressed ? 0.92 : 1)
            .animation(reduced ? PolarMotion.reduced : PolarMotion.press, value: configuration.isPressed)
    }
}
