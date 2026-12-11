import PolarFFI
import PolarKit
import QuartzCore
import SwiftUI
import UIKit

/// Coordinates Polarity's render-server-driven profile-switch curtain across `ProfileSwitcherSheet`,
/// `ProfilePinEntrySheet`, and `StartupProfilePickerView`, landing the switched avatar cleanly into
/// the active browse tab's header avatar anchor.
@MainActor
@Observable
final class ProfileSwitchCoordinator {
    struct SourceAnchor {
        let frame: CGRect
        let cornerRatio: CGFloat
    }

    private(set) var isActive = false
    /// Profile ID whose source tile avatar is currently handed off to the stage curtain (`opacity 0` on tile).
    private(set) var handoffProfileID: String?
    /// Live global frames of top-right browse header profile avatars keyed by tab.
    @ObservationIgnored private var headerAvatarFrames: [AppTab: CGRect] = [:]
    @ObservationIgnored private var avatarImages: [String: UIImage] = [:]
    @ObservationIgnored private var avatarImageCacheKey: String = ""
    @ObservationIgnored private var activeWindow: PolarStageWindow?
    @ObservationIgnored private var switchTask: Task<Void, Never>?

    func registerHeaderAvatarFrame(_ frame: CGRect?, for tab: AppTab) {
        if let frame, frame.width > 4, frame.height > 4 {
            headerAvatarFrames[tab] = frame
        } else {
            headerAvatarFrames.removeValue(forKey: tab)
        }
    }

    func headerAvatarFrame(for tab: AppTab) -> CGRect? {
        headerAvatarFrames[tab]
    }

    /// Pre-renders square avatar bitmaps at the stage's resting size so taps start the curtain with zero hitch.
    func prewarm(
        profiles: [(id: String, name: String, avatar: String)],
        scheme: ColorScheme,
        scale: CGFloat,
        isRegularWidth: Bool
    ) {
        let effectiveScale = scale > 0 ? scale : 3.0
        let side: CGFloat = isRegularWidth ? 128 : 104
        let cacheKey = "\(scheme == .light ? "L" : "D"):\(Int(side)):\(Int(effectiveScale))"
        if avatarImageCacheKey != cacheKey {
            avatarImages.removeAll(keepingCapacity: true)
            avatarImageCacheKey = cacheKey
        }
        for profile in profiles {
            let entryKey = "\(profile.id)|\(profile.avatar)|\(profile.name)"
            if avatarImages[entryKey] != nil { continue }
            if let img = renderSquareAvatar(
                avatarID: profile.avatar,
                name: profile.name,
                side: side,
                scheme: scheme,
                scale: effectiveScale
            ) {
                avatarImages[entryKey] = img
            }
        }
    }

    private func cachedOrRenderedAvatar(
        id: String,
        name: String,
        avatar: String,
        side: CGFloat,
        scheme: ColorScheme,
        scale: CGFloat
    ) -> UIImage? {
        let entryKey = "\(id)|\(avatar)|\(name)"
        if let existing = avatarImages[entryKey] {
            return existing
        }
        let img = renderSquareAvatar(
            avatarID: avatar,
            name: name,
            side: side,
            scheme: scheme,
            scale: scale
        )
        if let img {
            avatarImages[entryKey] = img
        }
        return img
    }

    private func renderSquareAvatar(
        avatarID: String,
        name: String,
        side: CGFloat,
        scheme: ColorScheme,
        scale: CGFloat
    ) -> UIImage? {
        let view = ProfileAvatarView(
            avatarID: avatarID,
            name: name,
            size: side,
            showBorder: false,
            cornerRadius: 0
        )
        .frame(width: side, height: side)
        .environment(\.colorScheme, scheme)

        let renderer = ImageRenderer(content: view)
        renderer.scale = scale
        renderer.proposedSize = ProposedViewSize(width: side, height: side)
        return renderer.uiImage
    }

    /// Runs the full switch-in -> local readiness hold -> under-cover mutation -> header-landing reveal ritual.
    func begin(
        profileID: String,
        profileName: String,
        avatarID: String,
        model: AppModel,
        source: SourceAnchor?,
        importLocal: Bool,
        pin: String?,
        scheme: ColorScheme,
        reduced: Bool,
        displayScale: CGFloat,
        isRegularWidth: Bool,
        targetTab: @escaping @MainActor () -> AppTab,
        underCover: @escaping @MainActor () -> Void,
        failed: @escaping @MainActor (String) -> Void
    ) {
        guard !isActive else { return }
        guard let windowScene = Self.activeWindowScene() else {
            // Fallback when no UIWindowScene is available (e.g. headless preview/test): perform switch directly.
            Task { @MainActor in
                do {
                    if profileID != model.accountStatus.activeProfileId {
                        try await model.selectProfile(id: profileID, importLocal: importLocal, pin: pin, awaitSync: false)
                    }
                    underCover()
                } catch {
                    failed(CoreDiagnostics.redact(error.localizedDescription))
                }
            }
            return
        }

        isActive = true
        PolarHaptics.selection()

        let appStyle: UIUserInterfaceStyle = scheme == .light ? .light : .dark
        let stageWindow = PolarStageWindow(windowScene: windowScene, appStyle: appStyle)
        activeWindow = stageWindow

        let side: CGFloat = isRegularWidth ? 128 : 104
        let effectiveScale = displayScale > 0 ? displayScale : windowScene.screen.scale
        let avatarImage = cachedOrRenderedAvatar(
            id: profileID,
            name: profileName,
            avatar: avatarID,
            side: side,
            scheme: scheme,
            scale: effectiveScale
        )
        let loadingCaption = PolarL10n.string("apple_launch.loadingProfile", defaultValue: "Loading profile…")

        let stageSource: PolarStageView.ProfileSwitchSource? = source.map {
            PolarStageView.ProfileSwitchSource(frame: $0.frame, cornerRatio: $0.cornerRatio)
        }

        // Same-frame handoff: present stage & commit avatar layer BEFORE hiding the tile avatar.
        stageWindow.present()
        stageWindow.stageView.runSwitchIn(
            avatarImage: avatarImage,
            profileName: profileName,
            loadingCaption: loadingCaption,
            source: stageSource,
            reduced: reduced,
            appStyle: appStyle
        )
        if !reduced {
            handoffProfileID = profileID
        }

        let announcement = PolarL10n.format(
            "apple_launch.switchingToProfile",
            defaultValue: "Switching to %1$@",
            profileName
        )
        UIAccessibility.post(notification: .announcement, argument: announcement)

        let minHoldMs: Int = reduced ? 260 : 320
        switchTask?.cancel()
        switchTask = Task { @MainActor [weak self, stageWindow] in
            guard let self else { return }

            let slowHoldTask = Task { @MainActor [weak stageWindow] in
                try? await Task.sleep(for: .milliseconds(900))
                guard !Task.isCancelled else { return }
                stageWindow?.stageView.showSlowLoadHold()
            }

            let minHoldTask = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(minHoldMs))
            }

            let outcome = await Self.performProfileSwitchWork(
                profileID: profileID,
                model: model,
                importLocal: importLocal,
                pin: pin
            )

            slowHoldTask.cancel()

            switch outcome {
            case let .failed(message):
                minHoldTask.cancel()
                self.handoffProfileID = nil
                PolarHaptics.error()
                stageWindow.stageView.runSwitchAbort { [weak self, weak stageWindow] in
                    stageWindow?.tearDown()
                    if self?.activeWindow === stageWindow {
                        self?.activeWindow = nil
                    }
                    self?.isActive = false
                    failed(message)
                }

            case .ready, .timedOut:
                await minHoldTask.value
                // Synchronously tear down any UIKit-presented sheets (ProfileSwitcherSheet / ProfilePinEntrySheet)
                // and await UIKit's completion callback beneath the opaque curtain so not even a single
                // 8ms frame of the outgoing sheet ever peeks through when the veil lifts onto Home.
                await Self.dismissPresentedModalsImmediately(in: windowScene, excluding: stageWindow)
                UIView.performWithoutAnimation {
                    var tx = Transaction()
                    tx.disablesAnimations = true
                    withTransaction(tx) {
                        underCover()
                    }
                }
                await Self.dismissPresentedModalsImmediately(in: windowScene, excluding: stageWindow)
                // Wait 2 display-link ticks so SwiftUI commits the newly active profile's first frame
                // and updates the destination header avatar anchor before lifting the veil.
                await DisplayLinkTicks.wait(count: 2)

                let destTab = targetTab()
                let anchorFrame = self.headerAvatarFrame(for: destTab)
                let stageTarget: PolarStageView.ProfileSwitchTarget? = anchorFrame.map {
                    PolarStageView.ProfileSwitchTarget(frame: $0, cornerRatio: 6.0 / 28.0)
                }
                PolarHaptics.impact(.soft, intensity: 0.7)
                stageWindow.stageView.runSwitchReveal(
                    target: stageTarget,
                    reduced: reduced
                ) { [weak self, weak stageWindow] in
                    stageWindow?.tearDown()
                    if self?.activeWindow === stageWindow {
                        self?.activeWindow = nil
                    }
                    self?.handoffProfileID = nil
                    self?.isActive = false
                    UIAccessibility.post(notification: .screenChanged, argument: nil)
                }
            }
        }
    }

    private enum SwitchWorkResult: Sendable {
        case ready
        case timedOut
        case failed(String)
    }

    private static func performProfileSwitchWork(
        profileID: String,
        model: AppModel,
        importLocal: Bool,
        pin: String?
    ) async -> SwitchWorkResult {
        await withCheckedContinuation { continuation in
            final class ResumeGuard: @unchecked Sendable {
                private var resumed = false
                func claim() -> Bool {
                    guard !resumed else { return false }
                    resumed = true
                    return true
                }
            }
            let guardBox = ResumeGuard()

            let work = Task { @MainActor in
                var waitTicks = 0
                while model.client == nil && model.startError == nil && waitTicks < 400 {
                    try? await Task.sleep(for: .milliseconds(25))
                    if Task.isCancelled { return }
                    waitTicks += 1
                }
                guard model.client != nil else {
                    let msg = model.startError
                        ?? PolarL10n.string("apple_settings.coreUnavailable", defaultValue: "Core is unavailable.")
                    if guardBox.claim() {
                        continuation.resume(returning: .failed(CoreDiagnostics.redact(msg)))
                    }
                    return
                }
                if profileID == model.accountStatus.activeProfileId {
                    if guardBox.claim() {
                        continuation.resume(returning: .ready)
                    }
                    return
                }
                do {
                    try await model.selectProfile(
                        id: profileID,
                        importLocal: importLocal,
                        pin: pin,
                        awaitSync: false
                    )
                    if guardBox.claim() {
                        continuation.resume(returning: .ready)
                    }
                } catch {
                    if guardBox.claim() {
                        continuation.resume(returning: .failed(CoreDiagnostics.redact(error.localizedDescription)))
                    }
                }
            }

            Task { @MainActor in
                try? await Task.sleep(for: .seconds(10))
                if guardBox.claim() {
                    work.cancel()
                    continuation.resume(returning: .timedOut)
                }
            }
        }
    }

    private static func activeWindowScene() -> UIWindowScene? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    }

    private static func dismissPresentedModalsImmediately(
        in scene: UIWindowScene,
        excluding stageWindow: UIWindow
    ) async {
        let presenters: [UIViewController] = scene.windows
            .filter { $0 !== stageWindow }
            .compactMap { window -> UIViewController? in
                var current = window.rootViewController
                while let vc = current {
                    if vc.presentedViewController != nil {
                        return vc
                    }
                    current = vc.children.first(where: { $0.presentedViewController != nil })
                }
                return nil
            }
        for presenter in presenters where presenter.presentedViewController != nil {
            await withCheckedContinuation { continuation in
                presenter.dismiss(animated: false) {
                    continuation.resume()
                }
            }
        }
    }
}

// MARK: - Environment & Header Anchor Modifier

private struct ProfileSwitchCoordinatorKey: EnvironmentKey {
    static let defaultValue: ProfileSwitchCoordinator? = nil
}

extension EnvironmentValues {
    var profileSwitchCoordinator: ProfileSwitchCoordinator? {
        get { self[ProfileSwitchCoordinatorKey.self] }
        set { self[ProfileSwitchCoordinatorKey.self] = newValue }
    }
}

private struct ProfileAvatarAnchorModifier: ViewModifier {
    let tab: AppTab
    @Environment(\.profileSwitchCoordinator) private var coordinator

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { rect in
                coordinator?.registerHeaderAvatarFrame(rect, for: tab)
            }
            .onDisappear {
                coordinator?.registerHeaderAvatarFrame(nil, for: tab)
            }
    }
}

extension View {
    /// Registers this browse-header profile avatar as the landing target for `ProfileSwitchCoordinator`.
    func polarProfileAvatarAnchor(for tab: AppTab) -> some View {
        modifier(ProfileAvatarAnchorModifier(tab: tab))
    }
}

// MARK: - DisplayLink Tick Waiter

@MainActor
private enum DisplayLinkTicks {
    static func wait(count: Int) async {
        guard count > 0 else { return }
        await withCheckedContinuation { continuation in
            let waiter = Waiter(remaining: count) {
                continuation.resume()
            }
            waiter.start()
        }
    }

    @MainActor
    private final class Waiter: NSObject {
        private var remaining: Int
        private var onDone: (() -> Void)?
        private var link: CADisplayLink?
        private var retainedSelf: Waiter?

        init(remaining: Int, onDone: @escaping () -> Void) {
            self.remaining = remaining
            self.onDone = onDone
            super.init()
        }

        func start() {
            retainedSelf = self
            let dl = CADisplayLink(target: self, selector: #selector(tick))
            dl.preferredFrameRateRange = PolarMotion.Stage.frameRate
            dl.add(to: .main, forMode: .common)
            link = dl
        }

        @objc private func tick() {
            remaining -= 1
            if remaining <= 0 {
                link?.invalidate()
                link = nil
                let cb = onDone
                onDone = nil
                retainedSelf = nil
                cb?()
            }
        }
    }
}
