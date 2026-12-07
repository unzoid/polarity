import Foundation
import GameController
import Observation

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
    public var isConnected: Bool { !connectedNames.isEmpty }
    public var onAction: ((Action) -> Void)?
    /// Fires with `(controllerName, connected)` on connect/disconnect when `controllerAlertsEnabled` is true.
    public var onConnectionChange: ((String, Bool) -> Void)?

    private enum RepeatSource: Equatable {
        case button(Action)
        case stick
    }

    private let defaults: UserDefaults
    private var connectObserver: NSObjectProtocol?
    private var disconnectObserver: NSObjectProtocol?
    private var repeatTask: Task<Void, Never>?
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
    }

    public func stop() {
        stopRepeating()
        if let connectObserver { NotificationCenter.default.removeObserver(connectObserver) }
        if let disconnectObserver { NotificationCenter.default.removeObserver(disconnectObserver) }
        connectObserver = nil
        disconnectObserver = nil
        for controller in GCController.controllers() {
            clearHandlers(on: controller)
        }
    }

    private func refreshControllers() {
        let all = GCController.controllers()
        connectedNames = all.map { $0.vendorName ?? "Game Controller" }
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
            }
        )
    }

    /// Registers Objective-C `GCController` input blocks outside `@MainActor` isolation so Swift 6
    /// never injects a main-actor assertion into GameController callbacks.
    private nonisolated static func installHandlers(
        on controller: GCController,
        onDiscrete: @escaping @Sendable (Action) -> Void,
        onHold: @escaping @Sendable (Action, Bool) -> Void,
        onStick: @escaping @Sendable (Float, Float) -> Void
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
        }
    }

    private func clearHandlers(on controller: GCController) {
        controller.extendedGamepad?.buttonA.pressedChangedHandler = nil
        controller.extendedGamepad?.buttonMenu.pressedChangedHandler = nil
        controller.extendedGamepad?.buttonB.pressedChangedHandler = nil
        controller.extendedGamepad?.leftShoulder.pressedChangedHandler = nil
        controller.extendedGamepad?.rightShoulder.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.left.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.right.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.up.pressedChangedHandler = nil
        controller.extendedGamepad?.dpad.down.pressedChangedHandler = nil
        controller.extendedGamepad?.leftThumbstick.valueChangedHandler = nil
        controller.microGamepad?.buttonA.pressedChangedHandler = nil
        controller.microGamepad?.buttonX.pressedChangedHandler = nil
    }
}
