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
    /// Drawer & tab panel easing (`cubic-bezier(0.32, 0.72, 0, 1)`, 260ms).
    public static let drawer = Animation.timingCurve(0.32, 0.72, 0, 1, duration: 0.26)
    /// Tab panel cross-switch (`cubic-bezier(0.25, 0.1, 0.25, 1.0)`, 210ms — Netflix iOS 26 measured curve).
    public static let tabs = Animation.timingCurve(0.25, 0.1, 0.25, 1.0, duration: 0.21)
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
}

public extension AnyTransition {
    /// Directional `±30pt` slide + simultaneous opacity crossfade on `PolarMotion.tabs` (`210ms`,
    /// `cubic-bezier(0.25, 0.1, 0.25, 1.0)`), falling back to opacity-only `<= 160ms` when `reduced`.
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
/// Netflix iOS 26 page-to-page (tab-to-tab) transition animator for `UITabBarController`:
/// - Directional horizontal slide `±30pt` (`fromView: 0 → -effectiveDir * 30pt`, `toView: +effectiveDir * 30pt → 0`,
///   negated for RTL) + simultaneous dual-alpha crossfade (`fromView: 1 → 0`, `toView: 0 → 1`)
/// - `210ms` with `cubic-bezier(0.25, 0.1, 0.25, 1.0)`
/// - Opacity-only (`140ms`, `.easeOut`, `0pt` travel) when Reduce Motion, sidebar visibility, or unknown direction applies
/// - Uses an ephemeral backdrop view (never mutating `containerView.backgroundColor`) to preserve iOS 26 Liquid Glass sampling
/// - Supports synchronous interruption on rapid back-to-back tab taps without racing or leaving `alpha = 0` views
@MainActor
private final class NetflixTabTransitionAnimator: NSObject, UIViewControllerAnimatedTransitioning {
    private let direction: CGFloat
    private let opacityOnly: Bool
    private let travel: CGFloat
    private var activeAnimator: UIViewPropertyAnimator?
    private var activeCompletion: (@MainActor (Bool) -> Void)?

    init(direction: CGFloat, opacityOnly: Bool, travel: CGFloat = 30) {
        self.direction = direction
        self.opacityOnly = opacityOnly
        self.travel = travel
        super.init()
    }

    func finishImmediatelyIfRunning() {
        guard let animator = activeAnimator else { return }
        let completion = activeCompletion
        activeAnimator = nil
        activeCompletion = nil
        if animator.state == .active {
            animator.stopAnimation(true)
        }
        completion?(false)
    }

    func transitionDuration(using transitionContext: (any UIViewControllerContextTransitioning)?) -> TimeInterval {
        opacityOnly ? 0.14 : 0.21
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
        container.clipsToBounds = true

        // Ephemeral backdrop avoids mutating `containerView.backgroundColor`, preserving iOS 26 Liquid Glass
        // backdrop sampling under the floating tab bar and `.tabViewBottomAccessory`.
        let backdropView = UIView(frame: container.bounds)
        backdropView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        backdropView.isUserInteractionEnabled = false
        backdropView.backgroundColor = UIColor { traits in
            traits.userInterfaceStyle == .light
                ? UIColor(red: 0.957, green: 0.957, blue: 0.965, alpha: 1) // #F4F4F6
                : UIColor(red: 0.039, green: 0.039, blue: 0.039, alpha: 1) // #0A0A0A
        }
        container.insertSubview(backdropView, at: 0)

        let isRTL = UIView.userInterfaceLayoutDirection(for: container.semanticContentAttribute) == .rightToLeft
        let effectiveDir: CGFloat = isRTL ? -direction : direction

        // Clear any stale animations and lay out cold tabs before applying transform (prevents frame-0 pop).
        fromView?.layer.removeAllAnimations()
        toView.layer.removeAllAnimations()
        fromView?.transform = .identity
        fromView?.alpha = 1
        toView.transform = .identity

        let finalFrame = transitionContext.finalFrame(for: toVC)
        toView.frame = finalFrame.isEmpty ? container.bounds : finalFrame
        container.addSubview(toView)
        toView.layoutIfNeeded()

        toView.alpha = 0
        if !opacityOnly {
            toView.transform = CGAffineTransform(translationX: effectiveDir * travel, y: 0)
        }

        let animator: UIViewPropertyAnimator
        if opacityOnly {
            animator = UIViewPropertyAnimator(duration: 0.14, curve: .easeOut)
        } else {
            let timing = UICubicTimingParameters(
                controlPoint1: CGPoint(x: 0.25, y: 0.1),
                controlPoint2: CGPoint(x: 0.25, y: 1.0)
            )
            animator = UIViewPropertyAnimator(duration: 0.21, timingParameters: timing)
        }
        animator.isUserInteractionEnabled = true

        let slideOutX = -effectiveDir * travel
        let shouldSlide = !opacityOnly
        animator.addAnimations {
            fromView?.alpha = 0
            if shouldSlide {
                fromView?.transform = CGAffineTransform(translationX: slideOutX, y: 0)
            }
            toView.alpha = 1
            toView.transform = .identity
        }

        var didComplete = false
        let finish: @MainActor (Bool) -> Void = { [weak self] cancelled in
            guard !didComplete else { return }
            didComplete = true
            backdropView.removeFromSuperview()
            fromView?.layer.removeAllAnimations()
            toView.layer.removeAllAnimations()
            fromView?.transform = .identity
            fromView?.alpha = 1
            toView.transform = .identity
            toView.alpha = 1
            container.clipsToBounds = previousClips
            if cancelled {
                toView.removeFromSuperview()
            }
            self?.activeAnimator = nil
            self?.activeCompletion = nil
            transitionContext.completeTransition(!cancelled)
        }

        animator.addCompletion { _ in
            finish(transitionContext.transitionWasCancelled)
        }

        activeAnimator = animator
        activeCompletion = finish
        animator.startAnimation()
    }
}

/// Forwarding `UITabBarControllerDelegate` proxy for iOS 17–26+ that preserves SwiftUI's internal tab delegate
/// (via full ObjC forwarding) while supplying Netflix's 210ms directional slide + dual-alpha crossfade animator
/// and bypassing `.role(.search)` (`UISearchTab`) transitions so iOS 26 Liquid Glass search morphing is untouched.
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

        // Bypass UISearchTab (.role(.search)) transitions so iOS 26's native Liquid Glass search orb <-> search bar
        // morph runs completely undisturbed.
        if #available(iOS 18.0, *) {
            if isSearchTabController(fromVC)
                || isSearchTabController(toVC)
                || tabBarController.selectedTab is UISearchTab
            {
                inFlightAnimator?.finishImmediatelyIfRunning()
                inFlightAnimator = nil
                return originalDelegate?.tabBarController?(
                    tabBarController,
                    animationControllerForTransitionFrom: fromVC,
                    to: toVC
                )
            }
        }

        inFlightAnimator?.finishImmediatelyIfRunning()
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
            || UIAccessibility.isReduceMotionEnabled
            || sidebarVisible
            || !hasDirection

        let animator = NetflixTabTransitionAnimator(
            direction: direction,
            opacityOnly: opacityOnly
        )
        inFlightAnimator = animator
        return animator
    }

    @available(iOS 18.0, *)
    private func isSearchTabController(_ vc: UIViewController) -> Bool {
        if vc.tab is UISearchTab || vc is UISearchContainerViewController {
            return true
        }
        return vc.children.contains { child in
            child.tab is UISearchTab || child is UISearchContainerViewController
        }
    }

    /// Resolves tab index without ever touching `UITab.viewController` (which would eagerly instantiate lazy tabs).
    private func visualIndex(of vc: UIViewController, in tbc: UITabBarController) -> Int? {
        if #available(iOS 18.0, *), !tbc.tabs.isEmpty {
            if let tab = vc.tab, let idx = tbc.tabs.firstIndex(where: { $0 === tab }) {
                return idx
            }
            for child in vc.children {
                if let tab = child.tab, let idx = tbc.tabs.firstIndex(where: { $0 === tab }) {
                    return idx
                }
            }
            return nil
        }
        if let idx = tbc.viewControllers?.firstIndex(of: vc) {
            return idx
        }
        return tbc.children.firstIndex(of: vc)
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
    /// Installs Netflix's iOS 26 page-to-page transition (`210ms`, `cubic-bezier(0.25, 0.1, 0.25, 1.0)`,
    /// `±30pt` directional slide + simultaneous dual-alpha crossfade) on iOS 17–26+ `UITabBarController`s,
    /// bypassing `.role(.search)` tabs so Liquid Glass search morphing remains untouched. No-op on tvOS.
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
