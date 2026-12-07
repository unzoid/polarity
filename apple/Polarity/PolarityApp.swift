import Foundation
import PolarKit
import SwiftUI

@main
struct PolarityApp: App {
    // Set by XCTest only when Polarity.app hosts unit tests (PolarityTests); UI tests run in a separate runner process.
    private static let isUnitTesting =
        ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil

    @State private var model: AppModel?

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

    var body: some Scene {
        WindowGroup {
            if let model {
                let _ = PolarColors.applyAccent(model.settings.accentColor)
                let _ = PolarFont.applyFontPreference(model.settings.uiFont)
                AppShellView(model: model)
                    .font(.polar(.body))
                    .polarityPreferences(model.settings)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
                    .onOpenURL { url in
                        model.handleDeepLink(url)
                    }
            } else {
                Color.clear
            }
        }
        .commands {
            CommandMenu("Navigate") {
                Button("Home") { model?.selectedTab = .home }
                    .keyboardShortcut("1", modifiers: .command)
                Button("Discover") { model?.selectedTab = .discover }
                    .keyboardShortcut("2", modifiers: .command)
                Button("Anime") { model?.selectedTab = .anime }
                    .keyboardShortcut("3", modifiers: .command)
                Button("Library") { model?.selectedTab = .library }
                    .keyboardShortcut("4", modifiers: .command)
                Button("Search") { model?.selectedTab = .search }
                    .keyboardShortcut("f", modifiers: .command)
                Divider()
                Button("Switch Profile") { model?.showingProfileSwitcher = true }
                    .keyboardShortcut("u", modifiers: [.command, .shift])
                Button("Watch Party") { model?.showingWatchParty = true }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
                Button("Settings") { model?.showingSettings = true }
                    .keyboardShortcut(",", modifiers: .command)
            }
        }
    }
}
