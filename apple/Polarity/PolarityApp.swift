import Foundation
import MediaPlayer
import PolarKit
import SwiftUI
import UIKit

@main
struct PolarityApp: App {
    // Set by XCTest only when Polarity.app hosts unit tests (PolarityTests); UI tests run in a separate runner process.
    private static let isUnitTesting =
        ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil

    @State private var model: AppModel?
    private let backgroundTask = SceneBackgroundTaskHolder()
    @Environment(\.scenePhase) private var scenePhase

    init() {
        if Self.isUnitTesting {
            _model = State(initialValue: nil)
            return
        }
        _model = State(initialValue: AppModel())
        // Polarity Sans & OpenDyslexic registered before first frame (SwiftUI through `.polar`, UIKit through appearance).
        PolarFont.register()
        // The title sheet softens the tapped poster with Core Image; its first context is slow to make.
        SoftenedArt.warmUp()
    }

    private var isPlayingBackgroundAudio: Bool {
        guard let info = MPNowPlayingInfoCenter.default().nowPlayingInfo,
              let rate = info[MPNowPlayingInfoPropertyPlaybackRate] as? Double else {
            return false
        }
        return rate > 0
    }

    var body: some Scene {
        WindowGroup {
            if let model {
                AppShellView(model: model)
                    .polarPreferences(model.appearancePreferences)
                    .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                    .onOpenURL { url in
                        PolarLaunchIntro.fastForwardIfRunning()
                        model.handleDeepLink(url)
                    }
                    .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { userActivity in
                        if let url = userActivity.webpageURL {
                            PolarLaunchIntro.fastForwardIfRunning()
                            model.handleDeepLink(url)
                        }
                    }
                    .onChange(of: scenePhase) { _, nextPhase in
                        switch nextPhase {
                        case .active:
                            backgroundTask.end()
                            model.handleSceneDidBecomeActive()
                        case .inactive:
                            PolarLaunchIntro.fastForwardIfRunning()
                            model.flushPendingSettingsWrite()
                        case .background:
                            backgroundTask.begin(name: "PolarityBackgroundFlush", maxDuration: .seconds(4))
                            model.handleSceneDidEnterBackground(isPlayingAudio: isPlayingBackgroundAudio)
                        @unknown default:
                            break
                        }
                    }
            } else {
                Color.clear
            }
        }
        .commands {
            CommandGroup(replacing: .appSettings) {
                Button(L10n.Nav.settings) { model?.showingSettings = true }
                    .keyboardShortcut(",", modifiers: .command)
            }
            CommandMenu(PolarL10n.string("apple_browse.menuNavigate", defaultValue: "Navigate")) {
                Button(L10n.Nav.home) { model?.selectedTab = .home }
                    .keyboardShortcut("1", modifiers: .command)
                Button(L10n.Nav.discover) { model?.selectedTab = .discover }
                    .keyboardShortcut("2", modifiers: .command)
                Button(L10n.Nav.anime) { model?.selectedTab = .anime }
                    .keyboardShortcut("3", modifiers: .command)
                Button(L10n.Nav.library) { model?.selectedTab = .library }
                    .keyboardShortcut("4", modifiers: .command)
                Button(L10n.Nav.search) { model?.selectedTab = .search }
                    .keyboardShortcut("f", modifiers: .command)
                Divider()
                Button(L10n.Profile.switchProfile) { model?.showingProfileSwitcher = true }
                    .keyboardShortcut("u", modifiers: [.command, .shift])
                Button(L10n.Social.watchParty) { model?.showingWatchParty = true }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
            }
        }
    }
}

/// Manages a short UIKit background assertion cleanly under Swift 6 strict concurrency
/// so flushed sync writes can complete when the user backgrounds Polarity.
@MainActor
private final class SceneBackgroundTaskHolder {
    private var taskID: UIBackgroundTaskIdentifier = .invalid
    private var timeoutTask: Task<Void, Never>?

    func begin(name: String, maxDuration: Duration) {
        end()
        let id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in
            Task { @MainActor in
                self?.end()
            }
        }
        guard id != .invalid else { return }
        taskID = id
        timeoutTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: maxDuration)
            guard !Task.isCancelled else { return }
            self?.end()
        }
    }

    func end() {
        timeoutTask?.cancel()
        timeoutTask = nil
        guard taskID != .invalid else { return }
        let current = taskID
        taskID = .invalid
        UIApplication.shared.endBackgroundTask(current)
    }
}
