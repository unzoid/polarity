import SwiftUI
import UIKit

/// The app's motion tokens, mirroring `src/lib/ui/motion.ts` and Apple Fluid Interfaces springs:
/// critically damped by default; subtle bounce only when momentum carries into settlement.
public enum PolarMotion {
    /// Default UI spring — no overshoot (`springs.ui`).
    public static let ui = Animation.spring(duration: 0.4, bounce: 0)
    /// Sheets opened by a button press (`springs.sheet`).
    public static let sheet = Animation.spring(duration: 0.35, bounce: 0)
    /// Bottom sheet traveling screen height (`springs.bottomSheet`).
    public static let bottomSheet = Animation.spring(duration: 0.5, bounce: 0)
    /// Profile sheet & stepped-back stage (`springs.profileSheet`, critically damped ω 20/s).
    public static let profileSheet = Animation.interpolatingSpring(mass: 1, stiffness: 400, damping: 40)
    /// A step settling into place with subtle overshoot (`springs.settle`).
    public static let settle = Animation.spring(duration: 0.45, bounce: 0.15)
    /// Tab panel cross-switch (`springs.tabs`, critically damped 300ms — matches Netflix iOS).
    public static let tabs = Animation.spring(duration: 0.30, bounce: 0)
    /// Tactile button / card press response.
    public static let press = Animation.spring(duration: 0.22, bounce: 0)

    /// A selection moving (a tab's underline, a chosen pill).
    public static let snappy = Animation.spring(duration: 0.36, bounce: 0.14)
    /// Content coming in after a switch.
    public static let gentle = Animation.smooth(duration: 0.4)
    /// Small state changes (a chip turning on).
    public static let quick = Animation.spring(duration: 0.24, bounce: 0)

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
    /// Netflix-matched directional `±30pt` slide + simultaneous opacity crossfade on a critically
    /// damped 300ms spring (zero vertical motion, zero overshoot; pure fade when `reduced`).
    static func polarSwap(from edge: Edge, reduced: Bool) -> AnyTransition {
        guard !reduced else { return .opacity.animation(.easeOut(duration: 0.14)) }
        let travel: CGFloat = edge == .trailing ? 30 : -30
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(x: travel)).animation(PolarMotion.tabs),
            removal: .opacity.combined(with: .offset(x: -travel)).animation(PolarMotion.tabs)
        )
    }

    /// Clean in-place fade-in for arriving content (zero vertical jump inside lazy stacks).
    static func polarRise(reduced: Bool) -> AnyTransition {
        .opacity.animation(.easeOut(duration: reduced ? 0.12 : 0.18))
    }
}

// MARK: - Netflix-Exact 300ms Directional Slide + Dual-Alpha Tab Transition (iOS 17–27)

#if os(iOS)
/// Exact Netflix iOS tab transition measured frame-by-frame at 60fps:
/// - Directional horizontal slide `±30pt` (`fromView: 0 → -dir*30pt`, `toView: +dir*30pt → 0`)
/// - Simultaneous dual-alpha crossfade (`fromView: 1 → 0`, `toView: 0 → 1`) over OLED `#000000` / `#F4F4F6`
/// - Critically damped spring (`duration: 0.30s`, `bounce: 0.0`), zero vertical bounce, zero scale
/// - Safe mid-flight interruption via `finishImmediatelyIfRunning()` so rapid tab taps never drop frames.
private final class NetflixTabTransitionAnimator: NSObject, UIViewControllerAnimatedTransitioning {
    private let direction: CGFloat
    private let reduceMotion: Bool
    private let travel: CGFloat
    private var activeAnimator: UIViewPropertyAnimator?

    init(direction: CGFloat, reduceMotion: Bool, travel: CGFloat = 30) {
        self.direction = direction
        self.reduceMotion = reduceMotion
        self.travel = travel
        super.init()
    }

    func finishImmediatelyIfRunning() {
        guard let animator = activeAnimator, animator.state == .active else { return }
        animator.stopAnimation(false)
        animator.finishAnimation(at: .end)
    }

    func transitionDuration(using transitionContext: (any UIViewControllerContextTransitioning)?) -> TimeInterval {
        reduceMotion ? 0.14 : 0.30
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
        container.backgroundColor = UIColor { traits in
            traits.userInterfaceStyle == .light
                ? UIColor(red: 0.957, green: 0.957, blue: 0.965, alpha: 1) // #F4F4F6
                : .black                                                  // #000000 OLED
        }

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
        if !reduceMotion {
            toView.transform = CGAffineTransform(translationX: effectiveDir * travel, y: 0)
        }

        let animator: UIViewPropertyAnimator
        if reduceMotion {
            animator = UIViewPropertyAnimator(duration: 0.14, curve: .easeOut)
        } else {
            let spring = UISpringTimingParameters(duration: 0.30, bounce: 0.0)
            animator = UIViewPropertyAnimator(duration: 0.30, timingParameters: spring)
        }
        animator.isUserInteractionEnabled = true

        animator.addAnimations { [travel, reduceMotion] in
            fromView?.alpha = 0
            if !reduceMotion {
                fromView?.transform = CGAffineTransform(translationX: -effectiveDir * travel, y: 0)
            }
            toView.alpha = 1
            toView.transform = .identity
        }

        var didComplete = false
        animator.addCompletion { [weak self] _ in
            guard !didComplete else { return }
            didComplete = true
            let cancelled = transitionContext.transitionWasCancelled
            fromView?.transform = .identity
            fromView?.alpha = 1
            toView.transform = .identity
            container.clipsToBounds = previousClips
            if cancelled {
                toView.removeFromSuperview()
            } else {
                toView.alpha = 1
            }
            self?.activeAnimator = nil
            transitionContext.completeTransition(!cancelled)
        }

        activeAnimator = animator
        animator.startAnimation()
    }
}

/// Forwarding `UITabBarControllerDelegate` proxy that preserves SwiftUI's internal tab selection
/// delegate while supplying Netflix's 300ms directional slide + dual-alpha crossfade animator.
private final class NetflixTabCrossfadeProxy: NSObject, UITabBarControllerDelegate {
    nonisolated(unsafe) weak var originalDelegate: (any UITabBarControllerDelegate)?
    var reduceMotion: Bool = false
    private weak var inFlightAnimator: NetflixTabTransitionAnimator?

    func tabBarController(
        _ tabBarController: UITabBarController,
        animationControllerForTransitionFrom fromVC: UIViewController,
        to toVC: UIViewController
    ) -> (any UIViewControllerAnimatedTransitioning)? {
        guard fromVC !== toVC else { return nil }
        inFlightAnimator?.finishImmediatelyIfRunning()

        let fromIdx = visualIndex(of: fromVC, in: tabBarController)
        let toIdx = visualIndex(of: toVC, in: tabBarController)
        let direction: CGFloat = toIdx >= fromIdx ? 1 : -1

        var sidebarVisible = false
        if #available(iOS 18.0, *) {
            sidebarVisible = !tabBarController.sidebar.isHidden
        }

        let animator = NetflixTabTransitionAnimator(
            direction: direction,
            reduceMotion: reduceMotion || sidebarVisible
        )
        inFlightAnimator = animator
        return animator
    }

    private func visualIndex(of vc: UIViewController, in tbc: UITabBarController) -> Int {
        if #available(iOS 18.0, *) {
            if let idx = tbc.tabs.firstIndex(where: { $0.viewController === vc }) {
                return idx
            }
        }
        if let idx = tbc.viewControllers?.firstIndex(of: vc) {
            return idx
        }
        return tbc.children.firstIndex(of: vc) ?? 0
    }

    nonisolated override func responds(to aSelector: Selector!) -> Bool {
        if aSelector == #selector(UITabBarControllerDelegate.tabBarController(_:animationControllerForTransitionFrom:to:)) {
            return true
        }
        if super.responds(to: aSelector) {
            return true
        }
        return originalDelegate?.responds(to: aSelector) ?? false
    }

    nonisolated override func forwardingTarget(for aSelector: Selector!) -> Any? {
        if let original = originalDelegate, original.responds(to: aSelector) {
            return original
        }
        return super.forwardingTarget(for: aSelector)
    }
}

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
        let newProxy = NetflixTabCrossfadeProxy()
        newProxy.originalDelegate = tbc.delegate
        newProxy.reduceMotion = reduceMotion
        proxy = newProxy
        attachedTabBarController = tbc
        tbc.delegate = newProxy
    }

    func detach() {
        if let tbc = attachedTabBarController, tbc.delegate === proxy {
            tbc.delegate = proxy?.originalDelegate
        }
        attachedTabBarController = nil
        proxy = nil
    }

    private func locateTabBarController() -> UITabBarController? {
        if let tbc = tabBarController { return tbc }
        var cursor = parent
        while let current = cursor {
            if let tbc = current as? UITabBarController { return tbc }
            cursor = current.parent
        }
        guard let root = view.window?.rootViewController else { return nil }
        return Self.findTabBarController(in: root)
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
    /// Installs Netflix's exact 300ms critically damped `±30pt` directional slide + dual-alpha crossfade
    /// on the enclosing `UITabBarController` (pure fade in iPad sidebar mode or when `reduceMotion` is true;
    /// no-op on tvOS).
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

    /// A press that gives a little under the finger and dims: for text buttons and pills.
    func polarPressable() -> some View {
        buttonStyle(PolarPressStyle())
    }

    /// A crisp tactile card press style with subtle scale and optional highlight.
    func polarCardPressable(scale: CGFloat = 0.965) -> some View {
        buttonStyle(PolarCardPressStyle(scale: scale))
    }
}

/// A light press for pills and text buttons: a little smaller and dimmer while held.
public struct PolarPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduced
    public init() {}
    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.72 : 1)
            .scaleEffect(configuration.isPressed && !reduced ? 0.95 : 1)
            .animation(reduced ? nil : .spring(duration: 0.2, bounce: 0), value: configuration.isPressed)
    }
}

/// Tactile press spring for interactive cards & list rows (respects Reduce Motion).
public struct PolarCardPressStyle: ButtonStyle {
    private let scale: CGFloat
    @Environment(\.motionReduced) private var reduced

    public init(scale: CGFloat = 0.965) {
        self.scale = scale
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed && !reduced ? scale : 1)
            .opacity(configuration.isPressed ? 0.92 : 1)
            .animation(reduced ? nil : PolarMotion.press, value: configuration.isPressed)
    }
}
