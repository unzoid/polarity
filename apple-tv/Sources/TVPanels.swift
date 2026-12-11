import Foundation
import PolarKit
import SwiftUI

// MARK: - Full-Screen Cinema Panel

/// Full-screen dark cinema overlay layer (`#0B0B0E@0.92`, borderless, no card frame)
/// matching Polarity's desktop TV mode secondary surfaces (Episodes, Sources, Details,
/// More Like This, Trailers & Extras, Playlists, Name).
struct TVPanel<Content: View>: View {
    let onDismiss: (() -> Void)?
    @ViewBuilder let content: () -> Content

    @Namespace private var panelScope

    init(
        onDismiss: (() -> Void)? = nil,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.onDismiss = onDismiss
        self.content = content
    }

    /// Standard §5.4 panel insertion (`panelIn`, `0.28s`) and removal (`panelOut`, `0.16s` + `0.985` scale).
    static func transition(reduceMotion: Bool) -> AnyTransition {
        if reduceMotion {
            return .opacity.animation(.easeOut(duration: 0.15))
        }
        return .asymmetric(
            insertion: .opacity.animation(TVTheme.panelIn),
            removal: .opacity
                .combined(with: .scale(scale: 0.985))
                .animation(TVTheme.panelOut)
        )
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            TVTheme.panelBase
                .ignoresSafeArea()

            content()
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .ignoresSafeArea()
        .focusSection()
        .focusScope(panelScope)
        .onExitCommand(perform: onDismiss)
    }
}

extension View {
    /// Applies the §5.4 blurred backdrop & focus isolation to the underlying page whenever a `TVPanel` is active.
    func tvPanelBackdrop(isPresented: Bool, reduceMotion: Bool = false) -> some View {
        self
            .blur(radius: isPresented ? 16 : 0)
            .saturation(isPresented ? 1.2 : 1.0)
            .focusDisabled(isPresented)
            .animation(reduceMotion ? nil : (isPresented ? TVTheme.panelIn : TVTheme.panelOut), value: isPresented)
    }
}

// MARK: - Panel Header

/// Standard full-screen panel header positioned at `x = 68`, top `116` (`panelHeadingFont` + 8 + `panelSubFont`),
/// leaving 28pt of vertical breathing room before panel body content.
struct TVPanelHeader<Trailing: View>: View {
    let title: String
    var subtitle: String? = nil
    @ViewBuilder let trailing: () -> Trailing

    init(
        title: String,
        subtitle: String? = nil,
        @ViewBuilder trailing: @escaping () -> Trailing
    ) {
        self.title = title
        self.subtitle = subtitle
        self.trailing = trailing
    }

    var body: some View {
        HStack(alignment: .bottom, spacing: 24) {
            VStack(alignment: .leading, spacing: 6) {
                Text(title)
                    .font(TVTheme.panelHeadingFont)
                    .tracking(-0.75)
                    .foregroundStyle(TVTheme.ink)
                    .lineLimit(2)

                if let subtitle, !subtitle.isEmpty {
                    Text(subtitle)
                        .font(TVTheme.panelSubFont)
                        .foregroundStyle(TVTheme.ink2)
                        .lineLimit(2)
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)

            Spacer(minLength: 16)

            trailing()
        }
        .padding(.horizontal, TVTheme.inset)
        .padding(.top, 116)
        .padding(.bottom, 28)
    }
}

extension TVPanelHeader where Trailing == EmptyView {
    init(title: String, subtitle: String? = nil) {
        self.title = title
        self.subtitle = subtitle
        self.trailing = { EmptyView() }
    }
}

// MARK: - Panel Stack

/// Uniquely identified entry inside a `TVPanelStack` so consecutive panels of the same
/// enum case animate independently and keep clean focus boundaries.
struct TVPanelEntry<Panel>: Identifiable {
    let id: UUID
    let panel: Panel

    init(id: UUID = UUID(), panel: Panel) {
        self.id = id
        self.panel = panel
    }
}

extension TVPanelEntry: Equatable where Panel: Equatable {}
extension TVPanelEntry: Hashable where Panel: Hashable {}
extension TVPanelEntry: Sendable where Panel: Sendable {}

/// Value-type panel stack state supporting desktop TV mode's `push`, `pop`, and `swap` semantics.
struct TVPanelStackState<Panel> {
    var entries: [TVPanelEntry<Panel>] = []

    init(_ initial: [TVPanelEntry<Panel>] = []) {
        self.entries = initial
    }

    var isEmpty: Bool {
        entries.isEmpty
    }

    var isPresented: Bool {
        !entries.isEmpty
    }

    var top: Panel? {
        entries.last?.panel
    }

    mutating func push(_ panel: Panel) {
        entries.append(TVPanelEntry(panel: panel))
    }

    @discardableResult
    mutating func pop() -> Panel? {
        guard !entries.isEmpty else { return nil }
        return entries.removeLast().panel
    }

    /// Replaces the topmost panel (or pushes if empty), matching desktop `OptionsMenu` → panel transitions.
    mutating func swap(_ panel: Panel) {
        if !entries.isEmpty {
            entries.removeLast()
        }
        entries.append(TVPanelEntry(panel: panel))
    }

    mutating func popAll() {
        entries.removeAll()
    }

    mutating func removeAll(where predicate: (Panel) -> Bool) {
        entries.removeAll { predicate($0.panel) }
    }
}

extension TVPanelStackState: Equatable where Panel: Equatable {}
extension TVPanelStackState: Sendable where Panel: Sendable {}

/// Action handle passed into `TVPanelStack` builders for pushing, popping, or swapping panels.
@MainActor
struct TVPanelStackActions<Panel> {
    let push: (Panel) -> Void
    let pop: () -> Void
    let swap: (Panel) -> Void
    let popAll: () -> Void
}

/// Layered full-screen panel stack with automatic focus isolation on underlying panels,
/// `Menu` (`onExitCommand`) pop behavior, and §5.4 `panelIn` / `panelOut` transitions.
struct TVPanelStack<Panel, PanelContent: View>: View {
    @Binding var state: TVPanelStackState<Panel>
    var onEmpty: (() -> Void)? = nil
    @ViewBuilder let panelContent: (Panel, TVPanelStackActions<Panel>) -> PanelContent

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(
        state: Binding<TVPanelStackState<Panel>>,
        onEmpty: (() -> Void)? = nil,
        @ViewBuilder content: @escaping (Panel, TVPanelStackActions<Panel>) -> PanelContent
    ) {
        self._state = state
        self.onEmpty = onEmpty
        self.panelContent = content
    }

    init(
        state: Binding<TVPanelStackState<Panel>>,
        onEmpty: (() -> Void)? = nil,
        @ViewBuilder content: @escaping (Panel) -> PanelContent
    ) {
        self._state = state
        self.onEmpty = onEmpty
        self.panelContent = { panel, _ in content(panel) }
    }

    private var actions: TVPanelStackActions<Panel> {
        TVPanelStackActions(
            push: { panel in
                if reduceMotion {
                    state.push(panel)
                } else {
                    withAnimation(TVTheme.panelIn) {
                        state.push(panel)
                    }
                }
            },
            pop: {
                let wasLast = state.entries.count == 1
                if reduceMotion {
                    _ = state.pop()
                } else {
                    withAnimation(TVTheme.panelOut) {
                        _ = state.pop()
                    }
                }
                if wasLast {
                    onEmpty?()
                }
            },
            swap: { panel in
                if reduceMotion {
                    state.swap(panel)
                } else {
                    withAnimation(TVTheme.panelIn) {
                        state.swap(panel)
                    }
                }
            },
            popAll: {
                let hadEntries = !state.isEmpty
                if reduceMotion {
                    state.popAll()
                } else {
                    withAnimation(TVTheme.panelOut) {
                        state.popAll()
                    }
                }
                if hadEntries {
                    onEmpty?()
                }
            }
        )
    }

    var body: some View {
        ZStack {
            ForEach(Array(state.entries.enumerated()), id: \.element.id) { index, entry in
                let isTop = index == state.entries.count - 1
                panelContent(entry.panel, actions)
                    .focusDisabled(!isTop)
                    .zIndex(Double(index + 1))
                    .transition(TVPanel<EmptyView>.transition(reduceMotion: reduceMotion))
                    .onExitCommand(perform: isTop ? { actions.pop() } : nil)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .ignoresSafeArea()
    }
}

// MARK: - Options Menu (Replaces System Context Menus)

/// Single actionable row inside a `TVOptionsMenu`.
struct TVMenuAction: Identifiable {
    let id: String
    let title: String
    let icon: String?
    let isDestructive: Bool
    let isDisabled: Bool
    let action: () -> Void

    init(
        id: String = UUID().uuidString,
        title: String,
        icon: String? = nil,
        isDestructive: Bool = false,
        isDisabled: Bool = false,
        action: @escaping () -> Void
    ) {
        self.id = id
        self.title = title
        self.icon = icon
        self.isDestructive = isDestructive
        self.isDisabled = isDisabled
        self.action = action
    }
}

/// Anchored borderless tvOS options menu (`480pt` wide, `menuBase` `#1C1C1F@0.97`, radius `24`,
/// padding `10`) over a full-screen `black@0.45` dim layer. Replaces system context menus everywhere.
struct TVOptionsMenu: View {
    static let menuWidth: CGFloat = 480
    static let edgeMargin: CGFloat = 24
    static let anchorGap: CGFloat = 24

    /// Default anchor rectangle corresponding to a docked expanded card in `TVExpandingRail`.
    static let expandedRailCardAnchor = CGRect(
        x: TVTheme.inset,
        y: 208,
        width: TVTheme.wideWidth,
        height: TVTheme.cardHeight
    )

    let title: String
    var subtitle: String? = nil
    let actions: [TVMenuAction]
    var anchorRect: CGRect? = nil
    let onDismiss: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var focusedActionID: String?
    @State private var measuredHeight: CGFloat = 320
    @Namespace private var menuScope

    init(
        title: String,
        subtitle: String? = nil,
        actions: [TVMenuAction],
        anchorRect: CGRect? = nil,
        onDismiss: @escaping () -> Void
    ) {
        self.title = title
        self.subtitle = subtitle
        self.actions = actions
        self.anchorRect = anchorRect
        self.onDismiss = onDismiss
    }

    static func transition(reduceMotion: Bool) -> AnyTransition {
        if reduceMotion {
            return .opacity.animation(.easeOut(duration: 0.15))
        }
        return .opacity
            .combined(with: .scale(scale: 0.97))
            .animation(TVTheme.focus)
    }

    private var firstEnabledID: String? {
        actions.first(where: { !$0.isDisabled })?.id
    }

    var body: some View {
        GeometryReader { proxy in
            let position = resolvedOrigin(in: proxy.size)

            ZStack(alignment: .topLeading) {
                Color.black.opacity(0.45)
                    .ignoresSafeArea()

                menuCard
                    .offset(x: position.x, y: position.y)
            }
            .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
        }
        .ignoresSafeArea()
        .focusSection()
        .focusScope(menuScope)
        .defaultFocus($focusedActionID, firstEnabledID)
        .onAppear {
            if focusedActionID == nil {
                focusedActionID = firstEnabledID
            }
        }
        .task(id: firstEnabledID) {
            try? await Task.sleep(for: .milliseconds(50))
            if focusedActionID == nil {
                focusedActionID = firstEnabledID
            }
        }
        .onExitCommand(perform: onDismiss)
        .accessibilityAddTraits(.isModal)
    }

    private var menuCard: some View {
        VStack(alignment: .leading, spacing: 4) {
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                    .font(.polar(20, weight: .semibold, relativeTo: .callout))
                    .foregroundStyle(TVTheme.ink3)
                    .lineLimit(1)

                if let subtitle, !subtitle.isEmpty {
                    Text(subtitle)
                        .font(.polar(18, weight: .regular, relativeTo: .footnote))
                        .foregroundStyle(TVTheme.ink4)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)

            ForEach(actions) { item in
                let isFocused = focusedActionID == item.id
                let restingTint: Color = item.isDestructive ? PolarColors.danger : TVTheme.ink2

                Button {
                    onDismiss()
                    item.action()
                } label: {
                    HStack(spacing: 16) {
                        Text(item.title)
                            .font(.polar(22, weight: .semibold, relativeTo: .headline))
                            .foregroundStyle(isFocused ? TVTheme.focusInk : restingTint)
                            .lineLimit(1)

                        Spacer(minLength: 12)

                        if let icon = item.icon {
                            Image(systemName: icon)
                                .font(.system(size: 21, weight: .semibold))
                                .foregroundStyle(isFocused ? TVTheme.focusInk : restingTint)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(
                    TVRowButtonStyle(
                        cornerRadius: 14,
                        horizontalPadding: 16,
                        verticalPadding: 10,
                        minHeight: 54
                    )
                )
                .disabled(item.isDisabled)
                .opacity(item.isDisabled ? 0.4 : 1.0)
                .focused($focusedActionID, equals: item.id)
                .prefersDefaultFocus(item.id == firstEnabledID, in: menuScope)
            }
        }
        .padding(10)
        .frame(width: Self.menuWidth, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 24, style: .continuous)
                .fill(TVTheme.menuBase)
        )
        .shadow(color: Color.black.opacity(0.55), radius: 36, y: 18)
        .background(
            GeometryReader { cardProxy in
                Color.clear
                    .onAppear {
                        measuredHeight = cardProxy.size.height
                    }
                    .onChange(of: cardProxy.size.height) { _, height in
                        if height > 0 {
                            measuredHeight = height
                        }
                    }
            }
        )
    }

    private func resolvedOrigin(in container: CGSize) -> CGPoint {
        let edge = Self.edgeMargin
        let maxX = max(edge, container.width - Self.menuWidth - edge)
        let maxY = max(edge, container.height - measuredHeight - edge)

        guard let anchor = anchorRect else {
            return CGPoint(
                x: max(edge, (container.width - Self.menuWidth) * 0.5),
                y: max(edge, (container.height - measuredHeight) * 0.5)
            )
        }

        let preferredRightX = anchor.maxX + Self.anchorGap
        let chosenX: CGFloat
        if preferredRightX + Self.menuWidth <= container.width - edge {
            chosenX = preferredRightX
        } else {
            let fallbackLeftX = anchor.minX - Self.anchorGap - Self.menuWidth
            chosenX = fallbackLeftX >= edge ? fallbackLeftX : preferredRightX
        }

        let preferredY = anchor.minY - 8
        return CGPoint(
            x: min(max(chosenX, edge), maxX),
            y: min(max(preferredY, edge), maxY)
        )
    }
}
