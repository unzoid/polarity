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
    public var onAction: ((Action) -> Void)?

    private var connectObserver: NSObjectProtocol?
    private var disconnectObserver: NSObjectProtocol?

    public init() {}

    public func start() {
        stop()
        refreshControllers()
        connectObserver = NotificationCenter.default.addObserver(
            forName: .GCControllerDidConnect,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.refreshControllers()
            }
        }
        disconnectObserver = NotificationCenter.default.addObserver(
            forName: .GCControllerDidDisconnect,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.refreshControllers()
            }
        }
    }

    public func stop() {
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

    private func attachHandlers(to controller: GCController) {
        if let gp = controller.extendedGamepad {
            gp.buttonA.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.togglePause) }
            }
            gp.buttonMenu.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.togglePause) }
            }
            gp.buttonB.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.close) }
            }
            gp.leftShoulder.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.seekBackward) }
            }
            gp.rightShoulder.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.seekForward) }
            }
            gp.dpad.left.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.seekBackward) }
            }
            gp.dpad.right.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.seekForward) }
            }
            gp.dpad.up.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.volumeUp) }
            }
            gp.dpad.down.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.volumeDown) }
            }
        } else if let micro = controller.microGamepad {
            micro.buttonA.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.togglePause) }
            }
            micro.buttonX.pressedChangedHandler = { [weak self] _, _, pressed in
                guard pressed else { return }
                Task { @MainActor in self?.onAction?(.close) }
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
        controller.microGamepad?.buttonA.pressedChangedHandler = nil
        controller.microGamepad?.buttonX.pressedChangedHandler = nil
    }
}
