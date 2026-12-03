import PolarKit
import SwiftUI

@main
struct PolarityApp: App {
    @State private var model = AppModel()

    init() {
        // Polarity Sans, everywhere (SwiftUI text through `.polar`, UIKit bars through their appearance).
        PolarFont.register()
        // The title sheet softens the tapped poster with Core Image; its first context is slow to make.
        SoftenedArt.warmUp()
    }

    var body: some Scene {
        WindowGroup {
            AppShellView(model: model)
                .font(.polar(.body))
                .polarPreferences(model.settings)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(model.settings.resolvedAccentColor)
                .onOpenURL { url in
                    model.handleDeepLink(url)
                }
        }
        .commands {
            CommandMenu("Navigate") {
                Button("Home") { model.selectedTab = .home }
                    .keyboardShortcut("1", modifiers: .command)
                Button("Discover") { model.selectedTab = .discover }
                    .keyboardShortcut("2", modifiers: .command)
                Button("Anime") { model.selectedTab = .anime }
                    .keyboardShortcut("3", modifiers: .command)
                Button("Library") { model.selectedTab = .library }
                    .keyboardShortcut("4", modifiers: .command)
                Button("Search") { model.selectedTab = .search }
                    .keyboardShortcut("f", modifiers: .command)
                Divider()
                Button("Watch Party") { model.showingWatchParty = true }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
                Button("Settings") { model.showingSettings = true }
                    .keyboardShortcut(",", modifiers: .command)
            }
        }
    }
}
