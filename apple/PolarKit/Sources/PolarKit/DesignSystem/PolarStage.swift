#if os(iOS)
import QuartzCore
import SwiftUI
import UIKit

/// Shared layout geometry for the Startup Profile Selection wordmark so the cold-launch intro's
/// `δ` mark docks cleanly onto the exact center of the wordmark's `δ` glyph on every screen size.
public enum StartupPickerMetrics {
    public static let wordmarkHeight: CGFloat = 26
    public static let wordmarkTopInset: CGFloat = 24

    public static var wordmarkWidth: CGFloat {
        wordmarkHeight * PolarWordmark.aspectRatio
    }

    /// Whether the startup picker displays its top wordmark for the given bounds (hidden on compact landscape).
    public static func showsWordmark(in bounds: CGRect, isRegularWidth: Bool) -> Bool {
        isRegularWidth || bounds.height >= 480
    }

    /// Exact frame of the top centered `PolarWordmark` in window coordinates.
    public static func wordmarkFrame(in bounds: CGRect, safeArea: UIEdgeInsets) -> CGRect {
        let w = wordmarkWidth
        let h = wordmarkHeight
        let x = bounds.midX - w / 2
        let y = bounds.minY + safeArea.top + wordmarkTopInset
        return CGRect(x: x, y: y, width: w, height: h)
    }

    /// Exact center of the `δ` glyph inside the top centered `PolarWordmark` in window coordinates.
    public static func deltaGlyphCenter(in bounds: CGRect, safeArea: UIEdgeInsets) -> CGPoint {
        let wf = wordmarkFrame(in: bounds, safeArea: safeArea)
        let unit = PolarWordmark.deltaGlyphUnitRect
        return CGPoint(
            x: wf.minX + wf.width * unit.midX,
            y: wf.minY + wf.height * unit.midY
        )
    }
}

/// Process-lifetime coordinator for Polarity's one-shot cold-launch Core Animation intro.
@MainActor
public enum PolarLaunchIntro {
    public private(set) static var didRun = false
    public private(set) static weak var activeStage: PolarStageView?

    /// Claims the one-shot launch slot so warm resumes or secondary iPad scenes never replay the intro.
    public static func claimLaunchSlot() -> Bool {
        guard !didRun else { return false }
        didRun = true
        return true
    }

    static func registerActiveStage(_ stage: PolarStageView?) {
        activeStage = stage
    }

    /// Smoothly fast-forwards an in-flight launch intro (160ms fade) when interrupted by a deep link,
    /// notification route, app switch, or first touch.
    public static func fastForwardIfRunning(duration: CFTimeInterval = 0.16) {
        activeStage?.fastForward(duration: duration)
    }
}

/// Non-key overlay window hosting the profile-switch curtain above UIKit-presented sheets
/// (`ProfileSwitcherSheet`, `ProfilePinEntrySheet`) without stealing first responder or keyboard focus.
@MainActor
public final class PolarStageWindow: UIWindow {
    private final class StageRootViewController: UIViewController {
        var style: UIUserInterfaceStyle = .dark {
            didSet {
                setNeedsStatusBarAppearanceUpdate()
            }
        }

        override var preferredStatusBarStyle: UIStatusBarStyle {
            style == .light ? .darkContent : .lightContent
        }

        override func viewDidLoad() {
            super.viewDidLoad()
            view.backgroundColor = .clear
        }
    }

    public let stageView: PolarStageView
    private let rootController = StageRootViewController()

    public init(windowScene: UIWindowScene, appStyle: UIUserInterfaceStyle) {
        self.stageView = PolarStageView(frame: windowScene.coordinateSpace.bounds)
        super.init(windowScene: windowScene)
        windowLevel = .normal + 1
        backgroundColor = .clear
        isOpaque = false
        overrideUserInterfaceStyle = appStyle
        rootController.style = appStyle
        rootViewController = rootController
        accessibilityViewIsModal = true

        stageView.frame = rootController.view.bounds
        stageView.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        stageView.blocksTouches = true
        rootController.view.addSubview(stageView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    public func present() {
        isHidden = false
    }

    public func tearDown() {
        accessibilityViewIsModal = false
        stageView.removeFromSuperview()
        isHidden = true
        windowScene = nil
    }
}

/// Render-server-driven Core Animation stage hosting Polarity's cold-launch intro and
/// profile-switch curtain at 120Hz with zero main-thread frame stepping.
@MainActor
public final class PolarStageView: UIView {
    public enum LaunchBranch {
        case main
        case picker(deltaTarget: CGPoint, wordmarkHeight: CGFloat)
    }

    public struct ProfileSwitchSource {
        public let frame: CGRect
        public let cornerRatio: CGFloat

        public init(frame: CGRect, cornerRatio: CGFloat) {
            self.frame = frame
            self.cornerRatio = cornerRatio
        }
    }

    public struct ProfileSwitchTarget {
        public let frame: CGRect
        public let cornerRatio: CGFloat

        public init(frame: CGRect, cornerRatio: CGFloat) {
            self.frame = frame
            self.cornerRatio = cornerRatio
        }
    }

    // Layer hierarchy (back to front):
    // veilLayer { backdropLayer, horizonLayer, hazeLayer } -> markLayer -> avatarLayer -> nameLayer -> captionLayer
    public let veilLayer = CALayer()
    public let backdropLayer = CALayer()
    public let horizonLayer = CAGradientLayer()
    public let hazeLayer = CAGradientLayer()
    public let markLayer = CAShapeLayer()
    public let avatarLayer = CALayer()
    public let nameLayer = CALayer()
    public let captionLayer = CALayer()

    private let nameLabel = UILabel()
    private let captionLabel = UILabel()

    public var blocksTouches: Bool = false

    private var isLaunchStage = false
    private var isFinishing = false
    private var lastBoundsSize: CGSize = .zero
    private var launchCompletion: (@MainActor () -> Void)?
    private var activeDelegates: [CAAnimationCompletionDelegate] = []

    // Profile switch state preserved between switch-in and reveal
    private var currentStageAvatarSide: CGFloat = 104
    private var currentAppStyle: UIUserInterfaceStyle = .dark
    private var currentReducedMotion: Bool = false

    public override init(frame: CGRect) {
        super.init(frame: frame)
        backgroundColor = .clear
        isOpaque = false
        accessibilityElementsHidden = true
        setupLayers()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    public override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        if isLaunchStage, !isFinishing, event?.type == .touches {
            fastForward(duration: 0.16)
        }
        return blocksTouches ? self : nil
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        let size = bounds.size
        guard size.width > 1, size.height > 1 else { return }
        if isLaunchStage && lastBoundsSize != .zero && lastBoundsSize != size {
            // Rotation or iPad Split View resize mid-intro: smoothly fast-forward instead of snapping geometry.
            fastForward(duration: 0.16)
        }
        lastBoundsSize = size
    }

    private func setupLayers() {
        veilLayer.masksToBounds = true
        veilLayer.addSublayer(backdropLayer)
        veilLayer.addSublayer(horizonLayer)
        veilLayer.addSublayer(hazeLayer)
        layer.addSublayer(veilLayer)

        markLayer.fillRule = .evenOdd
        markLayer.opacity = 0
        layer.addSublayer(markLayer)

        avatarLayer.cornerCurve = .continuous
        avatarLayer.masksToBounds = true
        avatarLayer.contentsGravity = .resizeAspectFill
        avatarLayer.opacity = 0
        layer.addSublayer(avatarLayer)

        nameLabel.textAlignment = .center
        nameLabel.numberOfLines = 1
        nameLabel.lineBreakMode = .byTruncatingTail
        nameLabel.backgroundColor = .clear
        nameLayer.addSublayer(nameLabel.layer)
        nameLayer.opacity = 0
        layer.addSublayer(nameLayer)

        captionLabel.textAlignment = .center
        captionLabel.numberOfLines = 1
        captionLabel.lineBreakMode = .byTruncatingTail
        captionLabel.backgroundColor = .clear
        captionLayer.addSublayer(captionLabel.layer)
        captionLayer.opacity = 0
        layer.addSublayer(captionLayer)
    }

    // MARK: - Appearance Helpers

    private static func canvasCGColor(for style: UIUserInterfaceStyle) -> CGColor {
        if style == .light {
            UIColor(red: 244.0 / 255.0, green: 244.0 / 255.0, blue: 246.0 / 255.0, alpha: 1.0).cgColor
        } else {
            UIColor(red: 10.0 / 255.0, green: 10.0 / 255.0, blue: 10.0 / 255.0, alpha: 1.0).cgColor
        }
    }

    private static func markCGColor(for style: UIUserInterfaceStyle) -> CGColor {
        if style == .light {
            UIColor(red: 29.0 / 255.0, green: 29.0 / 255.0, blue: 31.0 / 255.0, alpha: 0.88).cgColor
        } else {
            UIColor(red: 245.0 / 255.0, green: 245.0 / 255.0, blue: 247.0 / 255.0, alpha: 1.0).cgColor
        }
    }

    private static func inkUIColor(for style: UIUserInterfaceStyle) -> UIColor {
        let traits = UITraitCollection(userInterfaceStyle: style)
        return UIColor(PolarColors.ink).resolvedColor(with: traits)
    }

    private static func inkTertiaryUIColor(for style: UIUserInterfaceStyle) -> UIColor {
        let traits = UITraitCollection(userInterfaceStyle: style)
        return UIColor(PolarColors.inkTertiary).resolvedColor(with: traits)
    }

    private static func resolvedCGColor(_ color: Color, style: UIUserInterfaceStyle) -> CGColor {
        let traits = UITraitCollection(userInterfaceStyle: style)
        return UIColor(color).resolvedColor(with: traits).cgColor
    }

    private func configureVeilGeometryAndColors(
        appStyle: UIUserInterfaceStyle,
        initialBackdropStyle: UIUserInterfaceStyle
    ) {
        let w = max(bounds.width, 1)
        let h = max(bounds.height, 1)
        let scale = window?.windowScene?.screen.scale ?? traitCollection.displayScale
        let effectiveScale = scale > 0 ? scale : 3.0
        let scheme: ColorScheme = appStyle == .light ? .light : .dark

        CATransaction.begin()
        CATransaction.setDisableActions(true)

        veilLayer.frame = bounds
        backdropLayer.frame = bounds
        backdropLayer.backgroundColor = Self.canvasCGColor(for: initialBackdropStyle)

        // Extend horizon 10% below the bottom edge so rising from +0.06·H never exposes bare canvas.
        horizonLayer.frame = CGRect(x: 0, y: 0, width: w, height: h * 1.10)
        horizonLayer.contentsScale = effectiveScale
        horizonLayer.type = .axial
        horizonLayer.startPoint = CGPoint(x: 0.5, y: 1.0)
        horizonLayer.endPoint = CGPoint(x: 0.5, y: 0.0)
        let stops = PolarHorizonGlow.horizonStops(for: scheme, intensity: PolarHorizonGlow.stageIntensity)
        horizonLayer.colors = stops.map { Self.resolvedCGColor($0.color, style: appStyle) }
        horizonLayer.locations = stops.map { NSNumber(value: Double($0.location) / 1.10) }

        // Radial sky haze (#7EA6FF) matching PolarHorizonGlow center (0.88, -0.08), radius 0.56·max(W, H).
        let hazeRadius = max(w, h) * 0.56
        let hazeCenter = CGPoint(x: w * 0.88, y: -h * 0.08)
        hazeLayer.frame = CGRect(
            x: hazeCenter.x - hazeRadius,
            y: hazeCenter.y - hazeRadius,
            width: hazeRadius * 2,
            height: hazeRadius * 2
        )
        hazeLayer.contentsScale = effectiveScale
        hazeLayer.type = .radial
        hazeLayer.startPoint = CGPoint(x: 0.5, y: 0.5)
        hazeLayer.endPoint = CGPoint(x: 1.0, y: 1.0)
        let peakHaze = PolarHorizonGlow.skyHazeOpacity(for: scheme, intensity: PolarHorizonGlow.stageIntensity)
        let hazeBase = UIColor(red: 126.0 / 255.0, green: 166.0 / 255.0, blue: 255.0 / 255.0, alpha: 1.0)
        hazeLayer.colors = [
            hazeBase.withAlphaComponent(peakHaze).cgColor,
            hazeBase.withAlphaComponent(peakHaze * 0.45).cgColor,
            hazeBase.withAlphaComponent(0).cgColor,
        ]
        hazeLayer.locations = [0.0, 0.48, 1.0]

        CATransaction.commit()
    }

    // MARK: - Animation Builders

    private func makeBasic(
        keyPath: String,
        from: Any,
        to: Any,
        beginTime: CFTimeInterval = 0,
        duration: CFTimeInterval,
        timing: CAMediaTimingFunction
    ) -> CABasicAnimation {
        let anim = CABasicAnimation(keyPath: keyPath)
        anim.fromValue = from
        anim.toValue = to
        anim.beginTime = beginTime
        anim.duration = duration
        anim.timingFunction = timing
        anim.fillMode = .backwards
        anim.preferredFrameRateRange = PolarMotion.Stage.frameRate
        return anim
    }

    private func makeSpring(
        keyPath: String,
        from: Any,
        to: Any,
        beginTime: CFTimeInterval = 0,
        stiffness: Double,
        damping: Double
    ) -> CASpringAnimation {
        let anim = CASpringAnimation(keyPath: keyPath)
        anim.fromValue = from
        anim.toValue = to
        anim.mass = 1.0
        anim.stiffness = CGFloat(stiffness)
        anim.damping = CGFloat(damping)
        anim.beginTime = beginTime
        anim.duration = anim.settlingDuration
        anim.fillMode = .backwards
        anim.preferredFrameRateRange = PolarMotion.Stage.frameRate
        return anim
    }

    private func makeGroup(
        animations: [CAAnimation],
        duration: CFTimeInterval,
        completion: (@MainActor () -> Void)? = nil
    ) -> CAAnimationGroup {
        let group = CAAnimationGroup()
        group.animations = animations
        group.beginTime = 0
        group.duration = duration
        group.fillMode = .backwards
        group.isRemovedOnCompletion = true
        group.preferredFrameRateRange = PolarMotion.Stage.frameRate
        if let completion {
            let delegate = CAAnimationCompletionDelegate { [weak self] del, finished in
                self?.activeDelegates.removeAll { $0 === del }
                if finished {
                    completion()
                }
            }
            activeDelegates.append(delegate)
            group.delegate = delegate
        }
        return group
    }

    // MARK: - Cold-Launch Intro (§2)

    public func runLaunch(
        branch: LaunchBranch,
        reduced: Bool,
        launchStyle: UIUserInterfaceStyle,
        appStyle: UIUserInterfaceStyle,
        hostWindow: UIWindow,
        completion: (@MainActor () -> Void)? = nil
    ) {
        isLaunchStage = true
        isFinishing = false
        blocksTouches = false
        lastBoundsSize = bounds.size
        launchCompletion = completion
        currentAppStyle = appStyle
        currentReducedMotion = reduced

        PolarLaunchIntro.registerActiveStage(self)

        let scale = hostWindow.windowScene?.screen.scale ?? traitCollection.displayScale
        let effectiveScale = scale > 0 ? scale : 3.0
        let isRegular = traitCollection.horizontalSizeClass == .regular
        let markSide: CGFloat = isRegular ? 96 : 72
        let center = CGPoint(x: bounds.midX, y: bounds.midY)

        configureVeilGeometryAndColors(appStyle: appStyle, initialBackdropStyle: launchStyle)

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.opacity = 1
        veilLayer.opacity = 1
        horizonLayer.opacity = 0
        hazeLayer.opacity = 0
        avatarLayer.opacity = 0
        nameLayer.opacity = 0
        captionLayer.opacity = 0

        markLayer.bounds = CGRect(origin: .zero, size: CGSize(width: markSide, height: markSide))
        markLayer.position = center
        markLayer.path = PolarBrandMarkShape.cgPath(in: markLayer.bounds)
        markLayer.fillColor = Self.markCGColor(for: appStyle)
        markLayer.contentsScale = effectiveScale
        markLayer.opacity = 0
        markLayer.transform = CATransform3DIdentity
        CATransaction.commit()

        let startColor = Self.canvasCGColor(for: launchStyle)
        let endColor = Self.canvasCGColor(for: appStyle)
        let colorsDiffer = launchStyle != appStyle

        if reduced {
            // Reduce Motion cold-launch: 0-140ms fade in, 200-340ms fade out (total 340ms).
            let total: CFTimeInterval = 0.34
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            backdropLayer.backgroundColor = endColor
            markLayer.opacity = 1
            horizonLayer.opacity = 1
            hazeLayer.opacity = 1
            layer.opacity = 0
            CATransaction.commit()

            if colorsDiffer {
                let bgAnim = makeBasic(
                    keyPath: "backgroundColor",
                    from: startColor,
                    to: endColor,
                    beginTime: 0,
                    duration: 0.14,
                    timing: PolarMotion.Stage.reducedOut
                )
                backdropLayer.add(makeGroup(animations: [bgAnim], duration: 0.14), forKey: "launch.bg")
            }

            let fadeIn = makeBasic(
                keyPath: "opacity",
                from: 0.0,
                to: 1.0,
                beginTime: 0,
                duration: 0.14,
                timing: PolarMotion.Stage.reducedOut
            )
            markLayer.add(makeGroup(animations: [fadeIn], duration: total), forKey: "launch.mark")
            horizonLayer.add(makeGroup(animations: [fadeIn], duration: total), forKey: "launch.horizon")
            hazeLayer.add(makeGroup(animations: [fadeIn], duration: total), forKey: "launch.haze")

            let stageFadeOut = makeBasic(
                keyPath: "opacity",
                from: 1.0,
                to: 0.0,
                beginTime: 0.20,
                duration: 0.14,
                timing: PolarMotion.Stage.reducedOut
            )
            let stageGroup = makeGroup(animations: [stageFadeOut], duration: total) { [weak self] in
                self?.finishLaunchStage()
            }
            layer.add(stageGroup, forKey: "launch.stage")
            return
        }

        // Standard 120Hz Core Animation launch timelines (A: 620ms main app, B: 660ms startup picker).
        let h = max(bounds.height, 1)
        let totalDuration: CFTimeInterval
        switch branch {
        case .main:
            totalDuration = 0.62
        case .picker:
            totalDuration = 0.66
        }

        // 1. Backdrop launch-color -> app-canvas bridge (0-240ms, only if system != app scheme).
        if colorsDiffer {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            backdropLayer.backgroundColor = endColor
            CATransaction.commit()
            let bgAnim = makeBasic(
                keyPath: "backgroundColor",
                from: startColor,
                to: endColor,
                beginTime: 0,
                duration: 0.24,
                timing: PolarMotion.Stage.emphasizedOut
            )
            backdropLayer.add(makeGroup(animations: [bgAnim], duration: 0.24), forKey: "launch.bg")
        }

        // 2. Horizon + sky haze rise (80-380ms) + Timeline A exit translation (380-620ms).
        let horizonInOpacity = makeBasic(
            keyPath: "opacity",
            from: 0.0,
            to: 1.0,
            beginTime: 0.08,
            duration: 0.30,
            timing: PolarMotion.Stage.heroOut
        )
        horizonInOpacity.fillMode = .both

        let horizonTranslationAnim: CAAnimation
        let finalHorizonY: CGFloat
        if case .main = branch {
            let kf = CAKeyframeAnimation(keyPath: "transform.translation.y")
            kf.values = [Double(h * 0.06), Double(h * 0.06), 0.0, Double(h * 0.04)]
            kf.keyTimes = [
                0.0,
                NSNumber(value: 0.08 / totalDuration),
                NSNumber(value: 0.38 / totalDuration),
                1.0,
            ]
            kf.timingFunctions = [
                CAMediaTimingFunction(name: .linear),
                PolarMotion.Stage.heroOut,
                PolarMotion.Stage.drawer,
            ]
            kf.beginTime = 0
            kf.duration = totalDuration
            kf.fillMode = .both
            kf.preferredFrameRateRange = PolarMotion.Stage.frameRate
            horizonTranslationAnim = kf
            finalHorizonY = h * 0.04
        } else {
            // Timeline B: horizon stays locked to match StartupProfilePickerView's PolarHorizonGlow pixel-for-pixel.
            let rise = makeBasic(
                keyPath: "transform.translation.y",
                from: Double(h * 0.06),
                to: 0.0,
                beginTime: 0.08,
                duration: 0.30,
                timing: PolarMotion.Stage.heroOut
            )
            rise.fillMode = .both
            horizonTranslationAnim = rise
            finalHorizonY = 0
        }

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        horizonLayer.opacity = 1
        horizonLayer.transform = CATransform3DMakeTranslation(0, finalHorizonY, 0)
        hazeLayer.opacity = 1
        CATransaction.commit()

        horizonLayer.add(
            makeGroup(animations: [horizonInOpacity, horizonTranslationAnim], duration: totalDuration),
            forKey: "launch.horizon"
        )
        hazeLayer.add(makeGroup(animations: [horizonInOpacity], duration: totalDuration), forKey: "launch.haze")

        // 3. Veil fade-out (Timeline A: 400-620ms; Timeline B: 420-640ms).
        let veilFadeStart: CFTimeInterval = {
            if case .picker = branch { return 0.42 }
            return 0.40
        }()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        veilLayer.opacity = 0
        CATransaction.commit()
        let veilFade = makeBasic(
            keyPath: "opacity",
            from: 1.0,
            to: 0.0,
            beginTime: veilFadeStart,
            duration: 0.22,
            timing: PolarMotion.Stage.emphasizedOut
        )
        veilFade.fillMode = .both
        veilLayer.add(makeGroup(animations: [veilFade], duration: totalDuration), forKey: "launch.veil")

        // 4. Delta mark reveal (40-280ms) + branch exit (360ms+).
        // Entrance scale finishes cleanly at 360ms (`fillMode = .backwards`); exit scale uses `.forwards`
        // so it stays dormant before 360ms and takes over seamlessly from 1.0 without overriding entrance.
        let markInScale = makeSpring(
            keyPath: "transform.scale",
            from: 0.88,
            to: 1.0,
            beginTime: 0.04,
            stiffness: PolarMotion.Stage.markSettle.stiffness,
            damping: PolarMotion.Stage.markSettle.damping
        )
        markInScale.duration = 0.32
        markInScale.fillMode = .backwards

        switch branch {
        case .main:
            let markOpacity = CAKeyframeAnimation(keyPath: "opacity")
            markOpacity.values = [0.0, 0.0, 1.0, 1.0, 0.0, 0.0]
            markOpacity.keyTimes = [
                0.0,
                NSNumber(value: 0.04 / totalDuration),
                NSNumber(value: 0.26 / totalDuration),
                NSNumber(value: 0.36 / totalDuration),
                NSNumber(value: 0.56 / totalDuration),
                1.0,
            ]
            markOpacity.timingFunctions = [
                CAMediaTimingFunction(name: .linear),
                PolarMotion.Stage.emphasizedOut,
                CAMediaTimingFunction(name: .linear),
                PolarMotion.Stage.standard,
                CAMediaTimingFunction(name: .linear),
            ]
            markOpacity.beginTime = 0
            markOpacity.duration = totalDuration
            markOpacity.fillMode = .both
            markOpacity.preferredFrameRateRange = PolarMotion.Stage.frameRate

            let markOutScale = makeBasic(
                keyPath: "transform.scale",
                from: 1.0,
                to: 1.16,
                beginTime: 0.36,
                duration: 0.26,
                timing: PolarMotion.Stage.drawer
            )
            markOutScale.fillMode = .forwards

            CATransaction.begin()
            CATransaction.setDisableActions(true)
            markLayer.opacity = 0
            markLayer.transform = CATransform3DMakeScale(1.16, 1.16, 1)
            CATransaction.commit()

            let markGroup = makeGroup(
                animations: [markOpacity, markInScale, markOutScale],
                duration: totalDuration
            ) { [weak self] in
                self?.finishLaunchStage()
            }
            markLayer.add(markGroup, forKey: "launch.mark")

        case let .picker(deltaTarget, wordmarkHeight):
            let markOpacity = CAKeyframeAnimation(keyPath: "opacity")
            markOpacity.values = [0.0, 0.0, 1.0, 1.0, 0.0]
            markOpacity.keyTimes = [
                0.0,
                NSNumber(value: 0.04 / totalDuration),
                NSNumber(value: 0.26 / totalDuration),
                NSNumber(value: 0.54 / totalDuration),
                1.0,
            ]
            markOpacity.timingFunctions = [
                CAMediaTimingFunction(name: .linear),
                PolarMotion.Stage.emphasizedOut,
                CAMediaTimingFunction(name: .linear),
                PolarMotion.Stage.standard,
            ]
            markOpacity.beginTime = 0
            markOpacity.duration = totalDuration
            markOpacity.fillMode = .both
            markOpacity.preferredFrameRateRange = PolarMotion.Stage.frameRate

            let targetScale = Double(wordmarkHeight / max(markSide, 1))
            let flyPos = makeSpring(
                keyPath: "position",
                from: NSValue(cgPoint: center),
                to: NSValue(cgPoint: deltaTarget),
                beginTime: 0.36,
                stiffness: PolarMotion.Stage.avatarTravel.stiffness,
                damping: PolarMotion.Stage.avatarTravel.damping
            )
            flyPos.fillMode = .both

            let flyScale = makeSpring(
                keyPath: "transform.scale",
                from: 1.0,
                to: targetScale,
                beginTime: 0.36,
                stiffness: PolarMotion.Stage.avatarTravel.stiffness,
                damping: PolarMotion.Stage.avatarTravel.damping
            )
            flyScale.fillMode = .forwards

            CATransaction.begin()
            CATransaction.setDisableActions(true)
            markLayer.position = deltaTarget
            markLayer.transform = CATransform3DMakeScale(CGFloat(targetScale), CGFloat(targetScale), 1)
            markLayer.opacity = 0
            CATransaction.commit()

            let markGroup = makeGroup(
                animations: [markOpacity, markInScale, flyPos, flyScale],
                duration: totalDuration
            ) { [weak self] in
                self?.finishLaunchStage()
            }
            markLayer.add(markGroup, forKey: "launch.mark")
        }
    }

    /// Smoothly interrupts an in-flight launch intro from its live presentation state.
    public func fastForward(duration: CFTimeInterval = 0.16) {
        guard isLaunchStage, !isFinishing else { return }
        isFinishing = true

        let currentStageOpacity = layer.presentation()?.opacity ?? layer.opacity
        let currentVeilOpacity = veilLayer.presentation()?.opacity ?? veilLayer.opacity
        let currentMarkOpacity = markLayer.presentation()?.opacity ?? markLayer.opacity
        let currentMarkTransform = markLayer.presentation()?.transform ?? markLayer.transform
        let currentMarkPosition = markLayer.presentation()?.position ?? markLayer.position
        let currentHorizonOpacity = horizonLayer.presentation()?.opacity ?? horizonLayer.opacity
        let currentHorizonTransform = horizonLayer.presentation()?.transform ?? horizonLayer.transform
        let currentHazeOpacity = hazeLayer.presentation()?.opacity ?? hazeLayer.opacity
        let currentBackdropColor = backdropLayer.presentation()?.backgroundColor ?? backdropLayer.backgroundColor

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.removeAllAnimations()
        veilLayer.removeAllAnimations()
        backdropLayer.removeAllAnimations()
        horizonLayer.removeAllAnimations()
        hazeLayer.removeAllAnimations()
        markLayer.removeAllAnimations()

        veilLayer.opacity = currentVeilOpacity
        backdropLayer.backgroundColor = currentBackdropColor
        horizonLayer.opacity = currentHorizonOpacity
        horizonLayer.transform = currentHorizonTransform
        hazeLayer.opacity = currentHazeOpacity
        markLayer.opacity = currentMarkOpacity
        markLayer.transform = currentMarkTransform
        markLayer.position = currentMarkPosition
        layer.opacity = 0
        CATransaction.commit()

        guard currentStageOpacity > 0.01 else {
            finishLaunchStage()
            return
        }

        let fade = makeBasic(
            keyPath: "opacity",
            from: Double(currentStageOpacity),
            to: 0.0,
            beginTime: 0,
            duration: duration,
            timing: PolarMotion.Stage.emphasizedOut
        )
        let group = makeGroup(animations: [fade], duration: duration) { [weak self] in
            self?.finishLaunchStage()
        }
        layer.add(group, forKey: "launch.fastForward")
    }

    private func finishLaunchStage() {
        if PolarLaunchIntro.activeStage === self {
            PolarLaunchIntro.registerActiveStage(nil)
        }
        let cb = launchCompletion
        launchCompletion = nil
        isLaunchStage = false
        removeFromSuperview()
        cb?()
    }

    // MARK: - Profile Switch Curtain (§3)

    public func runSwitchIn(
        avatarImage: UIImage?,
        profileName: String,
        loadingCaption: String,
        source: ProfileSwitchSource?,
        reduced: Bool,
        appStyle: UIUserInterfaceStyle
    ) {
        isLaunchStage = false
        isFinishing = false
        currentAppStyle = appStyle
        currentReducedMotion = reduced

        let w = max(bounds.width, 1)
        let h = max(bounds.height, 1)
        let scale = window?.windowScene?.screen.scale ?? traitCollection.displayScale
        let effectiveScale = scale > 0 ? scale : 3.0
        let isRegular = traitCollection.horizontalSizeClass == .regular
        let stageAvatarSide: CGFloat = isRegular ? 128 : 104
        currentStageAvatarSide = stageAvatarSide
        let restCenter = CGPoint(x: bounds.midX, y: bounds.midY - 28)
        let restRadius = stageAvatarSide * 0.1875

        configureVeilGeometryAndColors(appStyle: appStyle, initialBackdropStyle: appStyle)

        // Configure name & caption UILabels with Polarity Sans Dynamic Type (name capped at 34pt).
        nameLabel.text = profileName
        nameLabel.font = PolarFont.uiFont(size: 22, weight: .bold, relativeTo: .title2, maximumPointSize: 34)
        nameLabel.textColor = Self.inkUIColor(for: appStyle)
        let maxNameWidth = min(max(w - 64, 160), 320)
        let nameSize = nameLabel.sizeThatFits(CGSize(width: maxNameWidth, height: 60))
        let nameFrame = CGRect(
            x: (w - maxNameWidth) / 2,
            y: restCenter.y + stageAvatarSide / 2 + 16,
            width: maxNameWidth,
            height: ceil(nameSize.height)
        )

        captionLabel.text = loadingCaption
        captionLabel.font = PolarFont.uiFont(size: 13, weight: .medium, relativeTo: .footnote, maximumPointSize: 20)
        captionLabel.textColor = Self.inkTertiaryUIColor(for: appStyle)
        let captionSize = captionLabel.sizeThatFits(CGSize(width: maxNameWidth, height: 32))
        let captionFrame = CGRect(
            x: (w - maxNameWidth) / 2,
            y: nameFrame.maxY + 8,
            width: maxNameWidth,
            height: ceil(captionSize.height)
        )

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.opacity = 1
        markLayer.opacity = 0
        veilLayer.opacity = 1
        horizonLayer.opacity = 1
        horizonLayer.transform = CATransform3DIdentity
        hazeLayer.opacity = 1

        avatarLayer.bounds = CGRect(origin: .zero, size: CGSize(width: stageAvatarSide, height: stageAvatarSide))
        avatarLayer.position = restCenter
        avatarLayer.cornerRadius = restRadius
        avatarLayer.contents = avatarImage?.cgImage
        avatarLayer.contentsScale = effectiveScale
        avatarLayer.opacity = 1
        avatarLayer.transform = CATransform3DIdentity

        nameLayer.frame = nameFrame
        nameLabel.frame = nameLayer.bounds
        nameLabel.layer.contentsScale = effectiveScale
        nameLayer.opacity = 1
        nameLayer.transform = CATransform3DIdentity

        captionLayer.frame = captionFrame
        captionLabel.frame = captionLayer.bounds
        captionLabel.layer.contentsScale = effectiveScale
        captionLayer.opacity = 0
        captionLayer.transform = CATransform3DIdentity
        CATransaction.commit()

        if reduced {
            // Reduce Motion switch-in: 0-140ms fade in together, no flight.
            let fadeIn = makeBasic(
                keyPath: "opacity",
                from: 0.0,
                to: 1.0,
                beginTime: 0,
                duration: 0.14,
                timing: PolarMotion.Stage.reducedOut
            )
            veilLayer.add(makeGroup(animations: [fadeIn], duration: 0.14), forKey: "switch.in.veil")
            avatarLayer.add(makeGroup(animations: [fadeIn], duration: 0.14), forKey: "switch.in.avatar")
            nameLayer.add(makeGroup(animations: [fadeIn], duration: 0.14), forKey: "switch.in.name")
            return
        }

        // Standard 120Hz switch-in timeline (§3.4).
        let veilFade = makeBasic(
            keyPath: "opacity",
            from: 0.0,
            to: 1.0,
            beginTime: 0,
            duration: 0.20,
            timing: PolarMotion.Stage.emphasizedOut
        )
        veilLayer.add(makeGroup(animations: [veilFade], duration: 0.20), forKey: "switch.in.veil")

        let horizonRise = makeBasic(
            keyPath: "transform.translation.y",
            from: Double(h * 0.06),
            to: 0.0,
            beginTime: 0,
            duration: 0.32,
            timing: PolarMotion.Stage.heroOut
        )
        horizonLayer.add(makeGroup(animations: [horizonRise], duration: 0.32), forKey: "switch.in.horizon")

        if let source,
           source.frame.width > 4,
           source.frame.height > 4,
           bounds.insetBy(dx: -40, dy: -40).intersects(source.frame) {
            let sourceSide = max(source.frame.width, source.frame.height)
            let startScale = Double(sourceSide / stageAvatarSide)
            let startRadius = Double(source.cornerRatio * stageAvatarSide)
            let startCenter = CGPoint(x: source.frame.midX, y: source.frame.midY)

            let posSpring = makeSpring(
                keyPath: "position",
                from: NSValue(cgPoint: startCenter),
                to: NSValue(cgPoint: restCenter),
                beginTime: 0,
                stiffness: PolarMotion.Stage.avatarTravel.stiffness,
                damping: PolarMotion.Stage.avatarTravel.damping
            )
            let scaleSpring = makeSpring(
                keyPath: "transform.scale",
                from: startScale,
                to: 1.0,
                beginTime: 0,
                stiffness: PolarMotion.Stage.avatarPop.stiffness,
                damping: PolarMotion.Stage.avatarPop.damping
            )
            let radiusSpring = makeSpring(
                keyPath: "cornerRadius",
                from: startRadius,
                to: Double(restRadius),
                beginTime: 0,
                stiffness: PolarMotion.Stage.avatarTravel.stiffness,
                damping: PolarMotion.Stage.avatarTravel.damping
            )
            let maxDur = max(posSpring.duration, max(scaleSpring.duration, radiusSpring.duration))
            avatarLayer.add(
                makeGroup(animations: [posSpring, scaleSpring, radiusSpring], duration: maxDur),
                forKey: "switch.in.avatar"
            )
        } else {
            let scaleSpring = makeSpring(
                keyPath: "transform.scale",
                from: 0.86,
                to: 1.0,
                beginTime: 0,
                stiffness: PolarMotion.Stage.markSettle.stiffness,
                damping: PolarMotion.Stage.markSettle.damping
            )
            let fadeIn = makeBasic(
                keyPath: "opacity",
                from: 0.0,
                to: 1.0,
                beginTime: 0,
                duration: 0.20,
                timing: PolarMotion.Stage.emphasizedOut
            )
            avatarLayer.add(
                makeGroup(animations: [scaleSpring, fadeIn], duration: max(scaleSpring.duration, 0.20)),
                forKey: "switch.in.avatar"
            )
        }

        let nameFade = makeBasic(
            keyPath: "opacity",
            from: 0.0,
            to: 1.0,
            beginTime: 0.10,
            duration: 0.20,
            timing: PolarMotion.Stage.emphasizedOut
        )
        let nameRise = makeBasic(
            keyPath: "transform.translation.y",
            from: 8.0,
            to: 0.0,
            beginTime: 0.10,
            duration: 0.20,
            timing: PolarMotion.Stage.emphasizedOut
        )
        nameLayer.add(makeGroup(animations: [nameFade, nameRise], duration: 0.30), forKey: "switch.in.name")
    }

    /// Shows `"Loading profile…"` and (when motion is enabled) starts a calm caption breath after 900ms.
    public func showSlowLoadHold() {
        guard !isFinishing else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        captionLayer.opacity = 1
        CATransaction.commit()
        let captionFade = makeBasic(
            keyPath: "opacity",
            from: 0.0,
            to: 1.0,
            beginTime: 0,
            duration: 0.24,
            timing: PolarMotion.Stage.emphasizedOut
        )
        captionLayer.add(makeGroup(animations: [captionFade], duration: 0.24), forKey: "switch.hold.caption")

        if !currentReducedMotion {
            let breathe = CABasicAnimation(keyPath: "opacity")
            breathe.fromValue = 1.0
            breathe.toValue = 0.62
            breathe.beginTime = captionLayer.convertTime(CACurrentMediaTime(), from: nil) + 0.24
            breathe.duration = 1.2
            breathe.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            breathe.autoreverses = true
            breathe.repeatCount = .greatestFiniteMagnitude
            breathe.preferredFrameRateRange = PolarMotion.Stage.frameRate
            captionLayer.add(breathe, forKey: "switch.hold.breathe")
        }
    }

    /// Reveals the newly loaded profile (§3.6), flying the avatar cleanly into the header avatar slot when present.
    public func runSwitchReveal(
        target: ProfileSwitchTarget?,
        reduced: Bool,
        completion: @escaping @MainActor () -> Void
    ) {
        guard !isFinishing else { return }
        isFinishing = true

        // Snapshot live presentation state across all layers for seamless mid-flight handoff.
        let veilOpacity = veilLayer.presentation()?.opacity ?? veilLayer.opacity
        let horizonTransform = horizonLayer.presentation()?.transform ?? horizonLayer.transform
        let nameOpacity = nameLayer.presentation()?.opacity ?? nameLayer.opacity
        let nameTy = CGFloat(nameLayer.presentation()?.transform.m42 ?? nameLayer.transform.m42)
        let captionOpacity = captionLayer.presentation()?.opacity ?? captionLayer.opacity
        let avatarPos = avatarLayer.presentation()?.position ?? avatarLayer.position
        let avatarScale = CGFloat(avatarLayer.presentation()?.transform.m11 ?? avatarLayer.transform.m11)
        let avatarRadius = avatarLayer.presentation()?.cornerRadius ?? avatarLayer.cornerRadius
        let avatarOpacity = avatarLayer.presentation()?.opacity ?? avatarLayer.opacity

        if reduced {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            layer.removeAllAnimations()
            veilLayer.removeAllAnimations()
            avatarLayer.removeAllAnimations()
            nameLayer.removeAllAnimations()
            captionLayer.removeAllAnimations()
            veilLayer.opacity = veilOpacity
            avatarLayer.opacity = avatarOpacity
            nameLayer.opacity = nameOpacity
            captionLayer.opacity = captionOpacity
            layer.opacity = 0
            CATransaction.commit()

            let fadeOut = makeBasic(
                keyPath: "opacity",
                from: 1.0,
                to: 0.0,
                beginTime: 0,
                duration: 0.14,
                timing: PolarMotion.Stage.reducedOut
            )
            let group = makeGroup(animations: [fadeOut], duration: 0.14, completion: completion)
            layer.add(group, forKey: "switch.reveal.reduced")
            return
        }

        let h = max(bounds.height, 1)
        let hasAnchor: Bool = {
            guard let target,
                  target.frame.width > 4,
                  target.frame.height > 4,
                  bounds.insetBy(dx: -8, dy: -8).intersects(target.frame) else {
                return false
            }
            return true
        }()
        let totalDuration: CFTimeInterval = hasAnchor ? 0.34 : 0.24

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        veilLayer.removeAllAnimations()
        horizonLayer.removeAllAnimations()
        nameLayer.removeAllAnimations()
        captionLayer.removeAllAnimations()
        avatarLayer.removeAllAnimations()

        veilLayer.opacity = 0
        horizonLayer.transform = CATransform3DMakeTranslation(0, h * 0.04, 0)
        nameLayer.opacity = 0
        nameLayer.transform = CATransform3DMakeTranslation(0, -6, 0)
        captionLayer.opacity = 0
        captionLayer.transform = CATransform3DMakeTranslation(0, -6, 0)
        CATransaction.commit()

        let veilFade = makeBasic(
            keyPath: "opacity",
            from: Double(veilOpacity),
            to: 0.0,
            beginTime: 0,
            duration: 0.24,
            timing: PolarMotion.Stage.emphasizedOut
        )
        veilLayer.add(makeGroup(animations: [veilFade], duration: 0.24), forKey: "switch.reveal.veil")

        let horizonSlide = makeBasic(
            keyPath: "transform.translation.y",
            from: Double(horizonTransform.m42),
            to: Double(h * 0.04),
            beginTime: 0,
            duration: 0.26,
            timing: PolarMotion.Stage.drawer
        )
        horizonLayer.add(makeGroup(animations: [horizonSlide], duration: 0.26), forKey: "switch.reveal.horizon")

        let nameFade = makeBasic(
            keyPath: "opacity",
            from: Double(nameOpacity),
            to: 0.0,
            beginTime: 0,
            duration: 0.14,
            timing: PolarMotion.Stage.standard
        )
        let nameLift = makeBasic(
            keyPath: "transform.translation.y",
            from: Double(nameTy),
            to: -6.0,
            beginTime: 0,
            duration: 0.14,
            timing: PolarMotion.Stage.standard
        )
        nameLayer.add(makeGroup(animations: [nameFade, nameLift], duration: 0.14), forKey: "switch.reveal.name")

        if captionOpacity > 0.01 {
            let capFade = makeBasic(
                keyPath: "opacity",
                from: Double(captionOpacity),
                to: 0.0,
                beginTime: 0,
                duration: 0.14,
                timing: PolarMotion.Stage.standard
            )
            let capLift = makeBasic(
                keyPath: "transform.translation.y",
                from: 0.0,
                to: -6.0,
                beginTime: 0,
                duration: 0.14,
                timing: PolarMotion.Stage.standard
            )
            captionLayer.add(makeGroup(animations: [capFade, capLift], duration: 0.14), forKey: "switch.reveal.caption")
        }

        if hasAnchor, let target {
            let targetCenter = CGPoint(x: target.frame.midX, y: target.frame.midY)
            let targetSide = max(target.frame.width, target.frame.height)
            let targetScale = Double(targetSide / max(currentStageAvatarSide, 1))
            let targetRadius = Double(target.cornerRatio * currentStageAvatarSide)

            CATransaction.begin()
            CATransaction.setDisableActions(true)
            avatarLayer.position = targetCenter
            avatarLayer.transform = CATransform3DMakeScale(CGFloat(targetScale), CGFloat(targetScale), 1)
            avatarLayer.cornerRadius = CGFloat(targetRadius)
            avatarLayer.opacity = 0
            CATransaction.commit()

            let posSpring = makeSpring(
                keyPath: "position",
                from: NSValue(cgPoint: avatarPos),
                to: NSValue(cgPoint: targetCenter),
                beginTime: 0,
                stiffness: PolarMotion.Stage.land.stiffness,
                damping: PolarMotion.Stage.land.damping
            )
            let scaleSpring = makeSpring(
                keyPath: "transform.scale",
                from: Double(avatarScale > 0.01 ? avatarScale : 1.0),
                to: targetScale,
                beginTime: 0,
                stiffness: PolarMotion.Stage.land.stiffness,
                damping: PolarMotion.Stage.land.damping
            )
            let radiusSpring = makeSpring(
                keyPath: "cornerRadius",
                from: Double(avatarRadius),
                to: targetRadius,
                beginTime: 0,
                stiffness: PolarMotion.Stage.land.stiffness,
                damping: PolarMotion.Stage.land.damping
            )
            let handoffFade = makeBasic(
                keyPath: "opacity",
                from: Double(avatarOpacity),
                to: 0.0,
                beginTime: 0.24,
                duration: 0.08,
                timing: CAMediaTimingFunction(name: .linear)
            )
            let group = makeGroup(
                animations: [posSpring, scaleSpring, radiusSpring, handoffFade],
                duration: totalDuration,
                completion: completion
            )
            avatarLayer.add(group, forKey: "switch.reveal.avatar")
        } else {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            avatarLayer.transform = CATransform3DMakeScale(1.08, 1.08, 1)
            avatarLayer.opacity = 0
            CATransaction.commit()

            let avatarExpand = makeBasic(
                keyPath: "transform.scale",
                from: Double(avatarScale > 0.01 ? avatarScale : 1.0),
                to: 1.08,
                beginTime: 0,
                duration: 0.20,
                timing: PolarMotion.Stage.drawer
            )
            let avatarFade = makeBasic(
                keyPath: "opacity",
                from: Double(avatarOpacity),
                to: 0.0,
                beginTime: 0,
                duration: 0.20,
                timing: PolarMotion.Stage.standard
            )
            let group = makeGroup(
                animations: [avatarExpand, avatarFade],
                duration: totalDuration,
                completion: completion
            )
            avatarLayer.add(group, forKey: "switch.reveal.avatar")
        }
    }

    /// Aborts a profile switch cleanly when `selectProfile` throws, fading all stage layers out over 160ms.
    public func runSwitchAbort(completion: @escaping @MainActor () -> Void) {
        guard !isFinishing else { return }
        isFinishing = true

        let stageOpacity = layer.presentation()?.opacity ?? layer.opacity
        let veilOpacity = veilLayer.presentation()?.opacity ?? veilLayer.opacity
        let avatarOpacity = avatarLayer.presentation()?.opacity ?? avatarLayer.opacity
        let avatarPos = avatarLayer.presentation()?.position ?? avatarLayer.position
        let avatarTransform = avatarLayer.presentation()?.transform ?? avatarLayer.transform
        let avatarRadius = avatarLayer.presentation()?.cornerRadius ?? avatarLayer.cornerRadius
        let nameOpacity = nameLayer.presentation()?.opacity ?? nameLayer.opacity
        let captionOpacity = captionLayer.presentation()?.opacity ?? captionLayer.opacity

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.removeAllAnimations()
        veilLayer.removeAllAnimations()
        horizonLayer.removeAllAnimations()
        avatarLayer.removeAllAnimations()
        nameLayer.removeAllAnimations()
        captionLayer.removeAllAnimations()

        veilLayer.opacity = veilOpacity
        avatarLayer.opacity = avatarOpacity
        avatarLayer.position = avatarPos
        avatarLayer.transform = avatarTransform
        avatarLayer.cornerRadius = avatarRadius
        nameLayer.opacity = nameOpacity
        captionLayer.opacity = captionOpacity
        layer.opacity = 0
        CATransaction.commit()

        let fade = makeBasic(
            keyPath: "opacity",
            from: Double(stageOpacity),
            to: 0.0,
            beginTime: 0,
            duration: 0.16,
            timing: PolarMotion.Stage.standard
        )
        let group = makeGroup(animations: [fade], duration: 0.16, completion: completion)
        layer.add(group, forKey: "switch.abort")
    }
}

// MARK: - Private Helpers

private final class CAAnimationCompletionDelegate: NSObject, CAAnimationDelegate, @unchecked Sendable {
    private let onComplete: @MainActor (CAAnimationCompletionDelegate, Bool) -> Void
    private var didFire = false

    init(onComplete: @escaping @MainActor (CAAnimationCompletionDelegate, Bool) -> Void) {
        self.onComplete = onComplete
        super.init()
    }

    func animationDidStop(_ anim: CAAnimation, finished flag: Bool) {
        let callback = onComplete
        Task { @MainActor in
            guard !self.didFire else { return }
            self.didFire = true
            callback(self, flag)
        }
    }
}
#endif
