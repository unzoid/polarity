import Observation
import SwiftUI
#if os(iOS)
import UIKit
#endif

/// Isolated per-screen scroll chrome state (`washScrollY` and `headerFill`) read only by
/// leaf backdrop and header subviews so 120Hz scroll updates never invalidate root browse screens.
@MainActor
@Observable
public final class BrowseScrollChromeState {
    public var washScrollY: CGFloat = 0
    public var headerFill: Double = 0

    public init() {}
}

public extension View {
    /// Disables UIKit's ~150ms `delaysContentTouches` press delay on enclosing or target
    /// `UIScrollView`s while keeping `canCancelContentTouches = true` so pans still cancel
    /// smoothly into scrolling. Works whether attached inside a `ScrollView`'s content or
    /// directly on a `ScrollView`. Zero-cost no-op on non-iOS platforms (e.g. tvOS).
    func polarImmediateScrollTouches() -> some View {
        #if os(iOS)
        overlay(
            ScrollViewTouchOptimizerRepresentable()
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        )
        #else
        self
        #endif
    }
}

#if os(iOS)
private struct ScrollViewTouchOptimizerRepresentable: UIViewRepresentable {
    func makeUIView(context: Context) -> ScrollViewTouchProbeView {
        ScrollViewTouchProbeView()
    }

    func updateUIView(_ uiView: ScrollViewTouchProbeView, context: Context) {
        uiView.configureIfNeeded()
    }
}

/// Zero-overhead hidden probe view that locates the target or enclosing `UIScrollView`(s)
/// once upon mounting and sets `delaysContentTouches = false` and `canCancelContentTouches = true`.
/// Uses zero `onGeometryChange` hooks and zero per-frame polling.
private final class ScrollViewTouchProbeView: UIView {
    private weak var lastTargetScrollView: UIScrollView?
    private weak var lastEnclosingScrollView: UIScrollView?
    private var scheduledDeferredRetry = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        isHidden = true
        isUserInteractionEnabled = false
        backgroundColor = .clear
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard window != nil else { return }
        scheduledDeferredRetry = false
        let foundTarget = applyTouchSettings()
        if !foundTarget {
            scheduleOneShotDeferredRetry()
        }
    }

    func configureIfNeeded() {
        guard window != nil else { return }
        if let target = lastTargetScrollView,
           target.window != nil,
           !target.delaysContentTouches,
           target.canCancelContentTouches {
            if let enclosing = lastEnclosingScrollView,
               enclosing.window != nil,
               (enclosing.delaysContentTouches || !enclosing.canCancelContentTouches) {
                Self.configure(enclosing)
            }
            return
        }
        if let enclosing = lastEnclosingScrollView,
           lastTargetScrollView == nil,
           enclosing.window != nil,
           !enclosing.delaysContentTouches,
           enclosing.canCancelContentTouches {
            return
        }
        _ = applyTouchSettings()
    }

    private func scheduleOneShotDeferredRetry() {
        guard !scheduledDeferredRetry else { return }
        scheduledDeferredRetry = true
        DispatchQueue.main.async { [weak self] in
            guard let self, self.window != nil else { return }
            _ = self.applyTouchSettings()
        }
    }

    /// Locates and configures target/enclosing scroll views. Returns `true` when a sibling
    /// target scroll view was directly located (so no deferred post-mount retry is needed).
    @discardableResult
    private func applyTouchSettings() -> Bool {
        var foundTarget = false
        var foundEnclosing = false

        // 1. When attached directly ON a `ScrollView` via `.overlay`, the `HostingScrollView`
        //    is typically the immediately preceding sibling (or wrapped inside it) in the
        //    shared SwiftUI container (which may itself be an outer `UIScrollView`). Climb
        //    through thin single-child representable wrappers without crossing out of any
        //    enclosing `UIScrollView`.
        var anchor: UIView = self
        for _ in 0 ..< 3 {
            guard let parent = anchor.superview,
                  !(parent is UIScrollView),
                  parent.subviews.count == 1 else {
                break
            }
            anchor = parent
        }

        if let container = anchor.superview,
           let anchorIndex = container.subviews.firstIndex(where: { $0 === anchor }) {
            let siblings = container.subviews
            if anchorIndex > 0,
               let target = configureScrollViews(in: siblings[anchorIndex - 1], maxDepth: 5) {
                lastTargetScrollView = target
                foundTarget = true
            }
            if !foundTarget,
               anchorIndex + 1 < siblings.count,
               let target = configureScrollViews(in: siblings[anchorIndex + 1], maxDepth: 5) {
                lastTargetScrollView = target
                foundTarget = true
            }
            if !foundTarget, !anchor.bounds.isEmpty {
                let anchorFrame = anchor.frame
                for sibling in siblings where sibling !== anchor {
                    if sibling.frame.intersects(anchorFrame),
                       let target = configureScrollViews(in: sibling, maxDepth: 4) {
                        lastTargetScrollView = target
                        foundTarget = true
                        break
                    }
                }
            }
        }

        // 2. Always walk up superviews to configure enclosing `UIScrollView`(s). This handles
        //    both `.polarImmediateScrollTouches()` placed INSIDE a `ScrollView`'s content and
        //    nested horizontal `ScrollView`s inside an outer vertical `ScrollView` (where the
        //    outer scroll view would otherwise still delay touches by ~150ms).
        var current = superview
        while let candidate = current {
            if let scrollView = candidate as? UIScrollView, !(scrollView is UITextView) {
                Self.configure(scrollView)
                if !foundEnclosing {
                    lastEnclosingScrollView = scrollView
                    foundEnclosing = true
                }
            }
            current = candidate.superview
        }

        return foundTarget
    }

    private func configureScrollViews(in root: UIView, maxDepth: Int) -> UIScrollView? {
        if let scrollView = root as? UIScrollView, !(scrollView is UITextView) {
            Self.configure(scrollView)
            return scrollView
        }
        guard maxDepth > 0 else { return nil }
        var firstFound: UIScrollView?
        for subview in root.subviews {
            if let found = configureScrollViews(in: subview, maxDepth: maxDepth - 1), firstFound == nil {
                firstFound = found
            }
        }
        return firstFound
    }

    private static func configure(_ scrollView: UIScrollView) {
        if scrollView.delaysContentTouches {
            scrollView.delaysContentTouches = false
        }
        if !scrollView.canCancelContentTouches {
            scrollView.canCancelContentTouches = true
        }
    }
}
#endif
