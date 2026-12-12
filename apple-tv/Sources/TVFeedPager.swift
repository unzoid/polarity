import SwiftUI

/// Discrete vertical page identifier (kept for compatibility with `TVFeedPager`).
enum FeedPage: Hashable, Sendable {
    case hero
    case rail(String)

    var isHero: Bool {
        if case .hero = self { return true }
        return false
    }
}

// MARK: - Two-Mode Desktop TV Browse Container (Hero Showcase <-> Pinned Stage + Uniform Rails)

/// Root browse feed container implementing Polarity's two-mode living-room browse architecture:
/// - **State A (`hasHero && isHeroMode`):** Framed `1784×708pt` Hero showcase at top (`y = 118..826`)
///   with Row 0's heading and uniform posters peeking cleanly below (`y = 850..1080`).
/// - **State B (`!isHeroMode` or `!hasHero`):** Pinned full-bleed `TVBrowseStage` at top (`y = 0..536pt`)
///   updating smoothly with the focused card, paired with dense uniform non-expanding `TVUniformRail`
///   shelves scrolling underneath (`y = 532..1080pt`) with the next row always visibly peeking.
///
/// Both states share the exact same underlying `ScrollView` and rail identities so pressing Down
/// from Hero into Row 0 preserves continuous focus without dropping or recreating rows.
struct TVBrowseFeedContainer<HeroContent: View, RailsContent: View>: View {
    let hasHero: Bool
    var stageHeight: CGFloat = TVTheme.stageHeight
    let stagedItem: TVRailItem?
    @Binding var isHeroMode: Bool
    @Binding var activeRowID: String?
    let firstRowID: String?
    var scrollToTopToken: Int = 0
    var onReturnToHero: () -> Void = {}
    @ViewBuilder let hero: () -> HeroContent
    @ViewBuilder let rails: () -> RailsContent

    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var heroReturnFocused: Bool
    @State private var lastRowMove: Date = .distantPast

    init(
        hasHero: Bool,
        stageHeight: CGFloat = TVTheme.stageHeight,
        stagedItem: TVRailItem?,
        isHeroMode: Binding<Bool>,
        activeRowID: Binding<String?>,
        firstRowID: String?,
        scrollToTopToken: Int = 0,
        onReturnToHero: @escaping () -> Void = {},
        @ViewBuilder hero: @escaping () -> HeroContent,
        @ViewBuilder rails: @escaping () -> RailsContent
    ) {
        self.hasHero = hasHero
        self.stageHeight = stageHeight
        self.stagedItem = stagedItem
        self._isHeroMode = isHeroMode
        self._activeRowID = activeRowID
        self.firstRowID = firstRowID
        self.scrollToTopToken = scrollToTopToken
        self.onReturnToHero = onReturnToHero
        self.hero = hero
        self.rails = rails
    }

    private var showingHero: Bool {
        hasHero && isHeroMode
    }

    private var railsTopOffset: CGFloat {
        if showingHero {
            return TVTheme.pageTop + TVTheme.heroSize.height + 24
        }
        return stageHeight - 4
    }

    private var showHeroReturnAnchor: Bool {
        guard hasHero, !isHeroMode, router.titleStack.isEmpty else { return false }
        return activeRowID == nil || activeRowID == firstRowID
    }

    private var modeAnimation: Animation {
        reduceMotion ? .easeOut(duration: 0.15) : TVTheme.glide
    }

    var body: some View {
        ScrollViewReader { proxy in
            ZStack(alignment: .top) {
                stageLayer
                heroLayer
                heroReturnAnchorLayer
                railsScrollLayer
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .ignoresSafeArea()
            .onAppear {
                router.activeFeedPageIsHero = showingHero
            }
            .onChange(of: showingHero) { _, isHero in
                handleShowingHeroChange(isHero, proxy: proxy)
            }
            .onChange(of: activeRowID) { _, nextRow in
                handleActiveRowChange(nextRow, proxy: proxy)
            }
            .onChange(of: router.titleStack.isEmpty) { _, isEmpty in
                handleTitleStackClosed(isEmpty, proxy: proxy)
            }
            .onChange(of: scrollToTopToken) { _, _ in
                handleScrollToTop(proxy: proxy)
            }
        }
    }

    private var stageLayer: some View {
        TVBrowseStage(item: stagedItem, height: stageHeight)
            .opacity(showingHero ? 0 : 1)
            .animation(modeAnimation, value: showingHero)
            .allowsHitTesting(false)
    }

    @ViewBuilder
    private var heroLayer: some View {
        if hasHero {
            hero()
                .padding(.top, TVTheme.pageTop)
                .opacity(showingHero ? 1 : 0)
                .offset(y: (showingHero || reduceMotion) ? 0 : -40)
                .animation(modeAnimation, value: showingHero)
                .focusDisabled(!showingHero)
                .allowsHitTesting(showingHero)
        }
    }

    @ViewBuilder
    private var heroReturnAnchorLayer: some View {
        if showHeroReturnAnchor {
            Button(action: triggerReturnToHero) {
                Color.clear
                    .frame(maxWidth: .infinity, minHeight: 18, maxHeight: 18)
            }
            .buttonStyle(.plain)
            .focusEffectDisabled()
            .focused($heroReturnFocused)
            .padding(.horizontal, TVTheme.inset)
            .padding(.top, max(TVTheme.navHeight + 8, stageHeight - 22))
            .accessibilityHidden(true)
            .onChange(of: heroReturnFocused) { _, focused in
                if focused {
                    triggerReturnToHero()
                }
            }
        }
    }

    private var railsScrollLayer: some View {
        ScrollView(.vertical, showsIndicators: false) {
            LazyVStack(alignment: .leading, spacing: 0) {
                rails()
            }
        }
        .contentMargins(.top, showingHero ? 0 : 14, for: .scrollContent)
        .contentMargins(.bottom, 180, for: .scrollContent)
        .scrollClipDisabled()
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .mask(alignment: .top) {
            railsTopMask
        }
        .padding(.top, railsTopOffset)
        .animation(modeAnimation, value: showingHero)
    }

    @ViewBuilder
    private var railsTopMask: some View {
        if showingHero {
            Color.black
        } else {
            VStack(spacing: 0) {
                LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                    .frame(height: 14)
                Color.black
            }
        }
    }

    private func handleShowingHeroChange(_ isHero: Bool, proxy: ScrollViewProxy) {
        router.activeFeedPageIsHero = isHero
        if isHero, let firstRowID {
            withAnimation(modeAnimation) {
                proxy.scrollTo(firstRowID, anchor: .top)
            }
        }
    }

    private func handleActiveRowChange(_ nextRow: String?, proxy: ScrollViewProxy) {
        guard !showingHero, let nextRow else { return }
        let now = Date()
        let isHeld = now.timeIntervalSince(lastRowMove) < TVTheme.heldThreshold
        lastRowMove = now

        let animation: Animation = if reduceMotion {
            .easeOut(duration: 0.15)
        } else if isHeld {
            TVTheme.held
        } else {
            TVTheme.glide
        }
        withAnimation(animation) {
            proxy.scrollTo(nextRow, anchor: .top)
        }
    }

    private func handleTitleStackClosed(_ isEmpty: Bool, proxy: ScrollViewProxy) {
        guard isEmpty, !showingHero, let target = activeRowID else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(160))
            guard router.titleStack.isEmpty, !showingHero else { return }
            withAnimation(reduceMotion ? nil : TVTheme.focus) {
                proxy.scrollTo(target, anchor: .top)
            }
        }
    }

    private func handleScrollToTop(proxy: ScrollViewProxy) {
        if hasHero {
            withAnimation(modeAnimation) {
                isHeroMode = true
                activeRowID = nil
            }
            router.activeFeedPageIsHero = true
            if let firstRowID {
                withAnimation(modeAnimation) {
                    proxy.scrollTo(firstRowID, anchor: .top)
                }
            }
        } else {
            router.activeFeedPageIsHero = false
            if let firstRowID {
                activeRowID = firstRowID
                withAnimation(modeAnimation) {
                    proxy.scrollTo(firstRowID, anchor: .top)
                }
            }
        }
    }

    private func triggerReturnToHero() {
        heroReturnFocused = false
        withAnimation(reduceMotion ? .easeOut(duration: 0.15) : TVTheme.glide) {
            isHeroMode = true
            activeRowID = nil
        }
        router.activeFeedPageIsHero = true
        onReturnToHero()
    }
}

extension TVBrowseFeedContainer where HeroContent == EmptyView {
    /// Stage-only convenience initializer for hero-less screens such as Library.
    init(
        stageHeight: CGFloat = 500,
        stagedItem: TVRailItem?,
        activeRowID: Binding<String?>,
        firstRowID: String?,
        scrollToTopToken: Int = 0,
        @ViewBuilder rails: @escaping () -> RailsContent
    ) {
        self.hasHero = false
        self.stageHeight = stageHeight
        self.stagedItem = stagedItem
        self._isHeroMode = .constant(false)
        self._activeRowID = activeRowID
        self.firstRowID = firstRowID
        self.scrollToTopToken = scrollToTopToken
        self.onReturnToHero = {}
        self.hero = { EmptyView() }
        self.rails = rails
    }
}

// MARK: - Legacy Compatibility Pager (`TVFeedPager`)

/// Legacy vertical page container retained for source compatibility; primary browse tabs and
/// Library now use `TVBrowseFeedContainer` with `TVBrowseStage` + `TVUniformRail`.
struct TVFeedPager<Content: View>: View {
    private let externalActivePage: Binding<FeedPage>?
    private let resetPage: FeedPage
    private let scrollToTopToken: Int
    private let content: (_ activePage: FeedPage, _ activate: @escaping (FeedPage) -> Void) -> Content

    @EnvironmentObject private var router: TVRouter
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var internalActivePage: FeedPage
    @State private var scrolledPage: FeedPage?
    @State private var lastPageMove: Date = .distantPast

    init(
        activePage: Binding<FeedPage>,
        resetPage: FeedPage? = nil,
        scrollToTopToken: Int = 0,
        @ViewBuilder content: @escaping (_ activePage: FeedPage, _ activate: @escaping (FeedPage) -> Void) -> Content
    ) {
        self.externalActivePage = activePage
        self.resetPage = resetPage ?? activePage.wrappedValue
        self.scrollToTopToken = scrollToTopToken
        self.content = content
        _internalActivePage = State(initialValue: activePage.wrappedValue)
        _scrolledPage = State(initialValue: activePage.wrappedValue)
    }

    init(
        initialPage: FeedPage = .hero,
        scrollToTopToken: Int = 0,
        @ViewBuilder content: @escaping (_ activePage: FeedPage, _ activate: @escaping (FeedPage) -> Void) -> Content
    ) {
        self.externalActivePage = nil
        self.resetPage = initialPage
        self.scrollToTopToken = scrollToTopToken
        self.content = content
        _internalActivePage = State(initialValue: initialPage)
        _scrolledPage = State(initialValue: initialPage)
    }

    private var currentPage: FeedPage {
        externalActivePage?.wrappedValue ?? internalActivePage
    }

    private func setActivePage(_ page: FeedPage) {
        if let externalActivePage {
            if externalActivePage.wrappedValue != page {
                externalActivePage.wrappedValue = page
            }
        } else if internalActivePage != page {
            internalActivePage = page
        }
        if scrolledPage != page {
            snapScroll(to: page)
        }
    }

    private func snapScroll(to page: FeedPage) {
        let now = Date()
        let isHeld = now.timeIntervalSince(lastPageMove) < TVTheme.heldThreshold
        lastPageMove = now

        router.activeFeedPageIsHero = page.isHero

        let animation: Animation = if reduceMotion {
            .easeOut(duration: 0.15)
        } else if isHeld {
            TVTheme.held
        } else {
            TVTheme.glide
        }

        withAnimation(animation) {
            scrolledPage = page
        }
    }

    var body: some View {
        let bottomSnapMargin = max(0, 1080 - TVTheme.pageTop - TVTheme.railPitch)

        ScrollViewReader { proxy in
            ScrollView(.vertical, showsIndicators: false) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    content(currentPage, setActivePage)
                }
                .scrollTargetLayout()
            }
            .contentMargins(.top, TVTheme.pageTop, for: .scrollContent)
            .contentMargins(.bottom, bottomSnapMargin, for: .scrollContent)
            .scrollPosition(id: $scrolledPage, anchor: .top)
            .scrollClipDisabled()
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .ignoresSafeArea()
            .mask(alignment: .top) {
                VStack(spacing: 0) {
                    Color.clear
                        .frame(height: TVTheme.navHeight - 10)
                    LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                        .frame(height: 20)
                    Color.black
                }
                .ignoresSafeArea()
            }
            .onAppear {
                scrolledPage = currentPage
                router.activeFeedPageIsHero = currentPage.isHero
            }
            .onChange(of: currentPage) { _, next in
                snapScroll(to: next)
                withAnimation(reduceMotion ? .easeOut(duration: 0.15) : TVTheme.glide) {
                    proxy.scrollTo(next, anchor: .top)
                }
            }
            .onChange(of: router.titleStack.isEmpty) { _, isEmpty in
                guard isEmpty else { return }
                let target = currentPage
                Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(180))
                    guard router.titleStack.isEmpty else { return }
                    scrolledPage = target
                    withAnimation(reduceMotion ? nil : TVTheme.focus) {
                        proxy.scrollTo(target, anchor: .top)
                    }
                }
            }
            .onChange(of: scrollToTopToken) { _, _ in
                if let externalActivePage {
                    externalActivePage.wrappedValue = resetPage
                } else {
                    internalActivePage = resetPage
                }
                router.activeFeedPageIsHero = resetPage.isHero
                withAnimation(reduceMotion ? .easeOut(duration: 0.15) : TVTheme.glide) {
                    scrolledPage = resetPage
                    proxy.scrollTo(resetPage, anchor: .top)
                }
            }
        }
    }
}

extension View {
    func tvFeedPage(_ page: FeedPage) -> some View {
        self
            .frame(height: page.isHero ? TVTheme.heroPitch : TVTheme.railPitch, alignment: .top)
            .id(page)
    }
}
