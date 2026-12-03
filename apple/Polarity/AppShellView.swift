import PolarKit
import SwiftUI

/// Root native iOS & iPadOS shell with a system `TabView` (sidebar-adaptable on iPadOS 18+),
/// independent `NavigationStack` per tab, and Polarity's global Netflix-style animated Title Drawer.
struct AppShellView: View {
    @Bindable var model: AppModel
    @State private var drawer = TitleDrawerCoordinator()

    var body: some View {
        ZStack {
            Group {
                if let error = model.startError {
                    ContentUnavailableView(
                        "Polarity Couldn't Start",
                        systemImage: "exclamationmark.triangle",
                        description: Text(error)
                    )
                    .background(PolarColors.canvas.ignoresSafeArea())
                } else if #available(iOS 18.0, *) {
                    modernTabView
                } else {
                    legacyTabView
                }
            }

            if drawer.isPresented {
                TitleDrawerOverlay(drawer: drawer, model: model)
                    .zIndex(50)
            }
        }
        .environment(\.titleDrawer, drawer)
        .sheet(isPresented: $model.showingSettings) {
            SettingsView(model: model)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
        }
        .sheet(isPresented: $model.showingProfileSwitcher) {
            ProfileSwitcherSheet(model: model)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
        }
        .fullScreenCover(isPresented: $model.showingSignIn) {
            SignInSheetView(model: model)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
        }
        .sheet(isPresented: $model.showingWatchParty) {
            WatchPartySheetView(model: model)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
        }
    }

    @available(iOS 18.0, *)
    private var modernTabView: some View {
        TabView(selection: $model.selectedTab) {
            Tab("Home", systemImage: "house.fill", value: AppTab.home) {
                tabStack(.home) { HomeView(model: model) }
            }
            Tab("Discover", systemImage: "square.grid.2x2.fill", value: AppTab.discover) {
                tabStack(.discover) { DiscoverView(model: model) }
            }
            Tab("Anime", systemImage: "sparkles", value: AppTab.anime) {
                tabStack(.anime) { AnimeHubView(model: model) }
            }
            Tab("Library", systemImage: "bookmark.fill", value: AppTab.library) {
                tabStack(.library) { LibraryView(model: model) }
            }
            Tab("Search", systemImage: "magnifyingglass", value: AppTab.search, role: .search) {
                tabStack(.search) { SearchView(model: model) }
            }
        }
        .tabViewStyle(.sidebarAdaptable)
        .sensoryFeedback(.selection, trigger: model.selectedTab)
    }

    private var legacyTabView: some View {
        TabView(selection: $model.selectedTab) {
            tabStack(.home) { HomeView(model: model) }
                .tabItem { Label("Home", systemImage: "house.fill") }
                .tag(AppTab.home)

            tabStack(.discover) { DiscoverView(model: model) }
                .tabItem { Label("Discover", systemImage: "square.grid.2x2.fill") }
                .tag(AppTab.discover)

            tabStack(.anime) { AnimeHubView(model: model) }
                .tabItem { Label("Anime", systemImage: "sparkles") }
                .tag(AppTab.anime)

            tabStack(.library) { LibraryView(model: model) }
                .tabItem { Label("Library", systemImage: "bookmark.fill") }
                .tag(AppTab.library)

            tabStack(.search) { SearchView(model: model) }
                .tabItem { Label("Search", systemImage: "magnifyingglass") }
                .tag(AppTab.search)
        }
    }

    @ViewBuilder
    private func tabStack<Content: View>(_ tab: AppTab, @ViewBuilder root: () -> Content) -> some View {
        NavigationStack {
            root()
                .navigationDestination(for: Card.self) { card in
                    TitleDetailView(card: card, model: model)
                }
                .navigationDestination(for: CatalogDestination.self) { dest in
                    CatalogGridView(destination: dest, model: model)
                }
                .navigationDestination(for: PlaylistRecord.self) { playlist in
                    PlaylistDetailView(playlistId: playlist.id, model: model)
                }
        }
        .polarTabEntrance(selected: model.selectedTab == tab)
    }
}
