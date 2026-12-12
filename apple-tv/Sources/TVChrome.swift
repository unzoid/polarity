import PolarKit
import SwiftUI

/// Floating top cinema navigation bar:
/// - Height `108pt` (`centerY = 54`), horizontal inset `68pt`, overlaid on content (`zIndex(10)`).
/// - Leading (`x = 68`): bare `46×46` flat `ProfileAvatarView` (`r = 10`, 3pt focus ring on focus) + bare chevron.
/// - Center (`x = 960`): free-floating text tabs + circular Search icon (`48pt` height) with fill-swap focus.
/// - Trailing (`x = 1852`): non-focusable full Polarity wordmark (`PolarFullLogo`, `height: 28pt`).
struct TVTopNavBar: View {
    @Binding var selectedTab: TVTab
    var navFocus: FocusState<TVTopNavFocus?>.Binding
    let showAnimeTab: Bool
    var isOverHero: Bool = true
    let profileAvatarID: String?
    let profileName: String
    let showStatusDot: Bool
    let onOpenAccount: () -> Void
    let onSelectTab: (TVTab) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var navScope

    private var tabs: [TVTab] {
        TVTab.visibleTabs(animeEnabled: showAnimeTab)
    }

    var body: some View {
        ZStack(alignment: .top) {
            // Adaptive top scrim (height 168): completely clear over Hero, soft darkening over stage/rails.
            LinearGradient(
                stops: [
                    .init(color: Color.black.opacity(isOverHero ? 0.0 : 0.78), location: 0.0),
                    .init(color: Color.black.opacity(isOverHero ? 0.0 : 0.42), location: 0.55),
                    .init(color: .clear, location: 1.0),
                ],
                startPoint: .top,
                endPoint: .bottom
            )
            .frame(height: 168)
            .frame(maxWidth: .infinity)
            .ignoresSafeArea(edges: [.top, .horizontal])
            .allowsHitTesting(false)
            .animation(reduceMotion ? nil : TVTheme.glide, value: isOverHero)

            ZStack {
                centerTabs

                HStack(spacing: 24) {
                    profileTrigger
                    Spacer(minLength: 0)
                    PolarFullLogo(height: 28, color: TVTheme.ink.opacity(0.92))
                        .accessibilityHidden(true)
                }
            }
            .padding(.horizontal, TVTheme.inset)
            .frame(height: TVTheme.navHeight)
        }
        .focusSection()
        .focusScope(navScope)
        .onExitCommand(
            perform: selectedTab != .home
                ? {
                    navFocus.wrappedValue = .tab(.home)
                    onSelectTab(.home)
                }
                : nil
        )
    }

    private var profileTrigger: some View {
        let focused = navFocus.wrappedValue == .profile

        return Button(action: onOpenAccount) {
            HStack(spacing: 8) {
                ZStack(alignment: .topTrailing) {
                    ProfileAvatarView(
                        avatarID: profileAvatarID,
                        name: profileName,
                        size: 46,
                        showBorder: false,
                        cornerRadius: 10
                    )
                    .tvFocusRing(focused, cornerRadius: 10)
                    .scaleEffect(focused && !reduceMotion ? 1.08 : 1.0)
                    .animation(reduceMotion ? nil : TVTheme.focus, value: focused)

                    if showStatusDot {
                        Circle()
                            .fill(PolarColors.warning)
                            .frame(width: 11, height: 11)
                            .shadow(color: .black, radius: 2)
                            .offset(x: 4, y: -4)
                    }
                }

                Image(systemName: "chevron.down")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(focused ? TVTheme.ink : TVTheme.ink3)
                    .animation(reduceMotion ? nil : TVTheme.focus, value: focused)
            }
        }
        .buttonStyle(TVArtworkButtonStyle(cornerRadius: 10, lift: 1.0, showRing: false))
        .focused(navFocus, equals: .profile)
        .accessibilityLabel(profileName)
    }

    private var centerTabs: some View {
        HStack(spacing: 6) {
            ForEach(tabs) { tab in
                navTabButton(for: tab)
            }
        }
    }

    private func navTabButton(for tab: TVTab) -> some View {
        let isSelected = selectedTab == tab

        return Button {
            onSelectTab(tab)
        } label: {
            if tab == .search {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 21, weight: .semibold))
            } else {
                Text(tab.title)
            }
        }
        .buttonStyle(
            TVPillButtonStyle(
                kind: .tab(selected: isSelected),
                minWidth: tab == .search ? 48 : nil,
                height: 48
            )
        )
        .focused(navFocus, equals: .tab(tab))
        .prefersDefaultFocus(isSelected, in: navScope)
        .accessibilityLabel(tab.title)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}
