import Foundation
import GameController
import Observation

/// Thread-safe teardown holder so `GameControllerMonitor.deinit` removes `NotificationCenter`
/// observers, cancels key-repeat tasks, and detaches `GCController` handlers cleanly under Swift 6.
private final class GameControllerCleanupState: @unchecked Sendable {
    private let lock = NSLock()
    private var connectObserver: NSObjectProtocol?
    private var disconnectObserver: NSObjectProtocol?
    private var repeatTask: Task<Void, Never>?
    private var hasAttachedHandlers = false

    func setObservers(connect: NSObjectProtocol?, disconnect: NSObjectProtocol?) {
        lock.lock()
        connectObserver = connect
        disconnectObserver = disconnect
        lock.unlock()
    }

    func setRepeatTask(_ task: Task<Void, Never>?) {
        lock.lock()
        let previous = repeatTask
        repeatTask = task
        lock.unlock()
        previous?.cancel()
    }

    func setAttachedHandlers(_ attached: Bool) {
        lock.lock()
        hasAttachedHandlers = attached
        lock.unlock()
    }

    func teardown(clearControllers: @escaping @MainActor @Sendable () -> Void) {
        lock.lock()
        let cObs = connectObserver
        let dObs = disconnectObserver
        let task = repeatTask
        let shouldClearControllers = hasAttachedHandlers
        connectObserver = nil
        disconnectObserver = nil
        repeatTask = nil
        hasAttachedHandlers = false
        lock.unlock()

        task?.cancel()
        if let cObs { NotificationCenter.default.removeObserver(cObs) }
        if let dObs { NotificationCenter.default.removeObserver(dObs) }
        guard shouldClearControllers else { return }
        if Thread.isMainThread {
            MainActor.assumeIsolated { clearControllers() }
        } else {
            DispatchQueue.main.async {
                MainActor.assumeIsolated { clearControllers() }
            }
        }
    }
}

/// Observes connected MFi / DualSense / Xbox / Switch Pro game controllers via Apple's
/// `GameController.framework` and translates button presses into playback actions.
@Observable
@MainActor
public final class GameControllerMonitor {
    public enum Action: Equatable, Sendable {
        case togglePause
        case seekBackward
        case seekForward
        case volumeUp
        case volumeDown
        case close
    }

    public private(set) var connectedNames: [String] = []
    public private(set) var detectedGlyphStyle: String = "xbox"
    public var isConnected: Bool { !connectedNames.isEmpty }
    public var onAction: ((Action) -> Void)?
    /// Fires with `(controllerName, connected)` on connect/disconnect when `controllerAlertsEnabled` is true.
    public var onConnectionChange: ((String, Bool) -> Void)?
    /// Fires when X / Square is pressed (skip active intro/recap/credits segment).
    public var onSkipIntro: (() -> Void)?
    /// Fires when Y / Triangle is pressed (open audio & subtitle tracks picker).
    public var onToggleTracks: (() -> Void)?
    /// Fires when Right Trigger (R2 / RT) is pressed (advance to next episode).
    public var onNextEpisode: (() -> Void)?

    private enum RepeatSource: Equatable {
        case button(Action)
        case stick
    }

    private let defaults: UserDefaults
    private let cleanup = GameControllerCleanupState()
    private var connectObserver: NSObjectProtocol?
    private var disconnectObserver: NSObjectProtocol?
    private var repeatTask: Task<Void, Never>? {
        didSet { cleanup.setRepeatTask(repeatTask) }
    }
    private var heldRepeatAction: Action?
    private var heldRepeatSource: RepeatSource?

    // Keys shared with `ControllerSettingsView` (`SettingsPagesView.swift`).
    private static let alertsKey = "polarity.prefs.controllerAlerts"
    private static let labelsKey = "polarity.prefs.padLabels"
    private static let hintsKey = "polarity.prefs.padHints"
    private static let stickKey = "polarity.prefs.padStick"
    private static let sensitivityKey = "polarity.prefs.padStickSensitivity"
    private static let repeatKey = "polarity.prefs.padRepeat"

    public var controllerAlertsEnabled: Bool {
        defaults.object(forKey: Self.alertsKey) as? Bool ?? true
    }

    public var padLabels: String {
        defaults.string(forKey: Self.labelsKey) ?? "auto"
    }

    /// Resolved button-glyph family (`"playstation"`, `"nintendo"`, or `"xbox"`), honoring
    /// `"auto"` ("Match Controller") via connected `GCController` auto-detection.
    public var effectivePadLabels: String {
        let configured = padLabels.lowercased()
        switch configured {
        case "playstation", "nintendo", "xbox":
            return configured
        default:
            return detectedGlyphStyle
        }
    }

    /// Auto-detected glyph family (`"playstation"`, `"nintendo"`, or `"xbox"`) for currently connected
    /// controllers, preferring the first extended gamepad when multiple controllers are paired.
    public static var detectedGlyphStyle: String {
        let controllers = GCController.controllers()
        if let primary = controllers.first(where: { $0.extendedGamepad != nil }) ?? controllers.first {
            return glyphStyle(for: primary)
        }
        return "xbox"
    }

    /// Classifies a connected `GCController` into `"playstation"`, `"nintendo"`, or `"xbox"` using
    /// GameController gamepad subclasses, SF Symbol button hints, product category, and vendor name.
    public static func glyphStyle(for controller: GCController) -> String {
        if controller.extendedGamepad is GCDualSenseGamepad
            || controller.extendedGamepad is GCDualShockGamepad
            || controller.physicalInputProfile is GCDualSenseGamepad
            || controller.physicalInputProfile is GCDualShockGamepad {
            return "playstation"
        }
        if let symbol = controller.extendedGamepad?.buttonA.sfSymbolsName?.lowercased(),
           symbol.contains("xmark") {
            return "playstation"
        }
        return glyphStyle(
            vendorName: controller.vendorName,
            productCategory: controller.productCategory
        )
    }

    /// Pure metadata classifier mapping controller vendor/category text to `"playstation"`,
    /// `"nintendo"`, or `"xbox"`.
    public nonisolated static func glyphStyle(vendorName: String?, productCategory: String) -> String {
        let haystack = "\(vendorName ?? "") \(productCategory)".lowercased()
        if haystack.contains("dualsense")
            || haystack.contains("dualshock")
            || haystack.contains("playstation")
            || haystack.contains("sony")
            || haystack.contains("ps4")
            || haystack.contains("ps5") {
            return "playstation"
        }
        if haystack.contains("nintendo")
            || haystack.contains("joy-con")
            || haystack.contains("joycon")
            || haystack.contains("switch")
            || haystack.contains("pro controller") {
            return "nintendo"
        }
        return "xbox"
    }

    public var padHintsEnabled: Bool {
        defaults.object(forKey: Self.hintsKey) as? Bool ?? true
    }

    public var leftStickEnabled: Bool {
        defaults.object(forKey: Self.stickKey) as? Bool ?? true
    }

    public var stickDeadzone: Float {
        switch defaults.string(forKey: Self.sensitivityKey) ?? "normal" {
        case "low": 0.72
        case "high": 0.28
        default: 0.50
        }
    }

    public var repeatIntervalSeconds: Double {
        switch defaults.string(forKey: Self.repeatKey) ?? "normal" {
        case "slow": 0.42
        case "fast": 0.14
        default: 0.26
        }
    }

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.detectedGlyphStyle = Self.detectedGlyphStyle
    }

    deinit {
        cleanup.teardown {
            for controller in GCController.controllers() {
                GameControllerMonitor.clearHandlers(on: controller)
            }
        }
    }

    public func refresh() {
        refreshControllers()
    }

    public func start() {
        stop()
        refreshControllers()
        connectObserver = NotificationCenter.default.addObserver(
            forName: .GCControllerDidConnect,
            object: nil,
            queue: .main
        ) { [weak self] note in
            let name = (note.object as? GCController)?.vendorName ?? "Game Controller"
            Task { @MainActor in
                guard let self else { return }
                self.refreshControllers()
                if self.controllerAlertsEnabled {
                    self.onConnectionChange?(name, true)
                }
            }
        }
        disconnectObserver = NotificationCenter.default.addObserver(
            forName: .GCControllerDidDisconnect,
            object: nil,
            queue: .main
        ) { [weak self] note in
            let name = (note.object as? GCController)?.vendorName ?? "Game Controller"
            Task { @MainActor in
                guard let self else { return }
                self.refreshControllers()
                if self.controllerAlertsEnabled {
                    self.onConnectionChange?(name, false)
                }
            }
        }
        cleanup.setObservers(connect: connectObserver, disconnect: disconnectObserver)
    }

    public func stop() {
        stopRepeating()
        if let connectObserver { NotificationCenter.default.removeObserver(connectObserver) }
        if let disconnectObserver { NotificationCenter.default.removeObserver(disconnectObserver) }
        connectObserver = nil
        disconnectObserver = nil
        cleanup.setObservers(connect: nil, disconnect: nil)
        cleanup.setAttachedHandlers(false)
        for controller in GCController.controllers() {
            Self.clearHandlers(on: controller)
        }
    }

    private func refreshControllers() {
        let all = GCController.controllers()
        connectedNames = all.map { $0.vendorName ?? "Game Controller" }
        detectedGlyphStyle = Self.detectedGlyphStyle
        cleanup.setAttachedHandlers(!all.isEmpty)
        for controller in all {
            attachHandlers(to: controller)
        }
    }

    private func beginRepeating(_ action: Action, source: RepeatSource) {
        if heldRepeatAction == action, heldRepeatSource == source, repeatTask != nil { return }
        stopRepeating()
        heldRepeatAction = action
        heldRepeatSource = source
        onAction?(action)
        let interval = repeatIntervalSeconds
        repeatTask = Task { [weak self] in
            // Initial hold delay slightly longer than subsequent repeats, scaled by `padRepeat`.
            try? await Task.sleep(for: .seconds(interval * 1.45))
            while !Task.isCancelled {
                guard let self, self.heldRepeatAction == action, self.heldRepeatSource == source else { break }
                self.onAction?(action)
                try? await Task.sleep(for: .seconds(self.repeatIntervalSeconds))
            }
        }
    }

    private func stopRepeating(ifMatching source: RepeatSource? = nil) {
        if let source, heldRepeatSource != source { return }
        repeatTask?.cancel()
        repeatTask = nil
        heldRepeatAction = nil
        heldRepeatSource = nil
    }

    private func attachHandlers(to controller: GCController) {
        controller.handlerQueue = .main
        Self.installHandlers(
            on: controller,
            onDiscrete: { [weak self] action in
                Task { @MainActor in self?.onAction?(action) }
            },
            onHold: { [weak self] action, pressed in
                Task { @MainActor in
                    guard let self else { return }
                    if pressed {
                        self.beginRepeating(action, source: .button(action))
                    } else {
                        self.stopRepeating(ifMatching: .button(action))
                    }
                }
            },
            onStick: { [weak self] xValue, yValue in
                Task { @MainActor in
                    guard let self else { return }
                    guard self.leftStickEnabled else {
                        self.stopRepeating(ifMatching: .stick)
                        return
                    }
                    let threshold = self.stickDeadzone
                    if abs(xValue) >= abs(yValue) {
                        if xValue <= -threshold {
                            self.beginRepeating(.seekBackward, source: .stick)
                        } else if xValue >= threshold {
                            self.beginRepeating(.seekForward, source: .stick)
                        } else {
                            self.stopRepeating(ifMatching: .stick)
                        }
                    } else {
                        if yValue >= threshold {
                            self.beginRepeating(.volumeUp, source: .stick)
                        } else if yValue <= -threshold {
                            self.beginRepeating(.volumeDown, source: .stick)
                        } else {
                            self.stopRepeating(ifMatching: .stick)
                        }
                    }
                }
            },
            onSkipIntro: { [weak self] in
                Task { @MainActor in self?.onSkipIntro?() }
            },
            onToggleTracks: { [weak self] in
                Task { @MainActor in self?.onToggleTracks?() }
            },
            onNextEpisode: { [weak self] in
                Task { @MainActor in self?.onNextEpisode?() }
            }
        )
    }

    /// Registers Objective-C `GCController` input blocks outside `@MainActor` isolation so Swift 6
    /// never injects a main-actor assertion into GameController callbacks.
    private nonisolated static func installHandlers(
        on controller: GCController,
        onDiscrete: @escaping @Sendable (Action) -> Void,
        onHold: @escaping @Sendable (Action, Bool) -> Void,
        onStick: @escaping @Sendable (Float, Float) -> Void,
        onSkipIntro: @escaping @Sendable () -> Void,
        onToggleTracks: @escaping @Sendable () -> Void,
        onNextEpisode: @escaping @Sendable () -> Void
    ) {
        if let gp = controller.extendedGamepad {
            gp.buttonA.pressedChangedHandler = { _, _, pressed in
                if pressed { onDiscrete(.togglePause) }
            }
            gp.buttonMenu.pressedChangedHandler = { _, _, pressed in
                if pressed { onDiscrete(.togglePause) }
            }
            gp.buttonB.pressedChangedHandler = { _, _, pressed in
                if pressed { onDiscrete(.close) }
            }
            gp.buttonX.pressedChangedHandler = { _, _, pressed in
                if pressed { onSkipIntro() }
            }
            gp.buttonY.pressedChangedHandler = { _, _, pressed in
                if pressed { onToggleTracks() }
            }
            gp.rightTrigger.pressedChangedHandler = { _, _, pressed in
                if pressed { onNextEpisode() }
            }
            gp.leftShoulder.pressedChangedHandler = { _, _, pressed in
                onHold(.seekBackward, pressed)
            }
            gp.rightShoulder.pressedChangedHandler = { _, _, pressed in
                onHold(.seekForward, pressed)
            }
            gp.dpad.left.pressedChangedHandler = { _, _, pressed in
                onHold(.seekBackward, pressed)
            }
            gp.dpad.right.pressedChangedHandler = { _, _, pressed in
                onHold(.seekForward, pressed)
            }
            gp.dpad.up.pressedChangedHandler = { _, _, pressed in
                onHold(.volumeUp, pressed)
            }
            gp.dpad.down.pressedChangedHandler = { _, _, pressed in
                onHold(.volumeDown, pressed)
            }
            gp.leftThumbstick.valueChangedHandler = { _, xValue, yValue in
                onStick(xValue, yValue)
            }
        } else if let micro = controller.microGamepad {
            micro.buttonA.pressedChangedHandler = { _, _, pressed in
                if pressed { onDiscrete(.togglePause) }
            }
            micro.buttonX.pressedChangedHandler = { _, _, pressed in
                if pressed { onDiscrete(.close) }
            }
            micro.dpad.left.pressedChangedHandler = { _, _, pressed in
                onHold(.seekBackward, pressed)
            }
            micro.dpad.right.pressedChangedHandler = { _, _, pressed in
                onHold(.seekForward, pressed)
            }
            micro.dpad.up.pressedChangedHandler = { _, _, pressed in
                onHold(.volumeUp, pressed)
            }
            micro.dpad.down.pressedChangedHandler = { _, _, pressed in
                onHold(.volumeDown, pressed)
            }
        }
    }

    private nonisolated static func clearHandlers(on controller: GCController) {
        controller.extendedGamepad?.buttonA.pressedChangedHandler = nil
        controller.extendedGamepad?.buttonMenu.pressedChangedHandler = nil
        controller.extendedGamepad?.buttonB.pressedChangedHandler = nil
        controller.extendedGamepad?.buttonX.pressedChangedHandler = nil
        controller.extendedGamepad?.buttonY.pressedChangedHandler = nil
        controller.extendedGamepad?.rightTrigger.pressedChangedHandler = nil
        controller.extendedGamepad?.leftShoulder.pressedChangedHandler = nil
        controller.extendedGamepad?.rightShoulder.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.left.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.right.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.up.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.down.pressedChangedHandler = nil
        controller.extendedGamepad?.leftThumbstick.valueChangedHandler = nil
        controller.microGamepad?.buttonA.pressedChangedHandler = nil
        controller.microGamepad?.buttonX.pressedChangedHandler = nil
        controller.microGamepad?.dpad.left.pressedChangedHandler = nil
        controller.microGamepad?.dpad.right.pressedChangedHandler = nil
        controller.microGamepad?.dpad.up.pressedChangedHandler = nil
        controller.microGamepad?.dpad.down.pressedChangedHandler = nil
    }
}
