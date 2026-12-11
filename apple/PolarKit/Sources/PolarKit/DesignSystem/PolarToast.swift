import Observation
import SwiftUI
import UIKit

/// Visual tone for a floating toast / notice banner.
public enum PolarToastTone: Equatable, Sendable {
    case info
    case success
    case warning
    case error

    var icon: String {
        switch self {
        case .info: "info.circle.fill"
        case .success: "checkmark.circle.fill"
        case .warning: "exclamationmark.triangle.fill"
        case .error: "xmark.octagon.fill"
        }
    }

    var tint: Color {
        switch self {
        case .info: PolarColors.inkSecondary
        case .success: PolarColors.good
        case .warning: PolarColors.warning
        case .error: PolarColors.danger
        }
    }
}

/// A single transient banner/toast shown in `PolarToastOverlay`.
public struct PolarToastItem: Identifiable, @unchecked Sendable {
    public let id: UUID
    public let title: String?
    public let message: String
    public let tone: PolarToastTone
    public let icon: String?
    public let actionTitle: String?
    public let action: (@MainActor () -> Void)?
    public let duration: TimeInterval

    public var isRich: Bool {
        let hasTitle = !(title ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let hasAction = !(actionTitle ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && action != nil
        return hasTitle || hasAction
    }

    public init(
        id: UUID = UUID(),
        message: String,
        tone: PolarToastTone = .info,
        icon: String? = nil,
        actionTitle: String? = nil,
        action: (@MainActor () -> Void)? = nil,
        duration: TimeInterval = 3.2,
        title: String? = nil
    ) {
        self.id = id
        self.title = title
        self.message = message
        self.tone = tone
        self.icon = icon
        self.actionTitle = actionTitle
        self.action = action
        self.duration = duration
    }
}

/// App-wide observable toast presenter injected via `@Environment(\.polarToast)`.
@Observable
@MainActor
public final class PolarToastCenter {
    public private(set) var current: PolarToastItem?
    private var dismissTask: Task<Void, Never>?
    private var isInteractionPaused = false

    public init() {}

    public func show(
        _ message: String,
        tone: PolarToastTone = .info,
        icon: String? = nil,
        actionTitle: String? = nil,
        action: (@MainActor () -> Void)? = nil,
        duration: TimeInterval = 3.2,
        title: String? = nil
    ) {
        let item = PolarToastItem(
            message: message,
            tone: tone,
            icon: icon,
            actionTitle: actionTitle,
            action: action,
            duration: duration,
            title: title
        )
        present(item)
    }

    /// Convenience helper for Undo-capable toasts (e.g., Continue Watching removal or batch watched actions).
    public func showUndo(
        _ message: String,
        title: String? = nil,
        tone: PolarToastTone = .info,
        icon: String? = "arrow.uturn.backward.circle.fill",
        actionTitle: String = PolarL10n.string("apple_browse.undo", defaultValue: "Undo"),
        duration: TimeInterval = 6.5,
        onUndo: @escaping @MainActor () -> Void
    ) {
        show(
            message,
            tone: tone,
            icon: icon,
            actionTitle: actionTitle,
            action: onUndo,
            duration: duration,
            title: title
        )
    }

    public func present(_ item: PolarToastItem) {
        dismissTask?.cancel()
        dismissTask = nil
        isInteractionPaused = false
        current = item

        switch item.tone {
        case .success: PolarHaptics.success()
        case .warning: PolarHaptics.warning()
        case .error: PolarHaptics.error()
        case .info: PolarHaptics.impact(.soft, intensity: 0.7)
        }

        announcePolitely(item)
        scheduleAutoDismissIfNeeded(for: item)
    }

    /// Pauses or resumes auto-dismiss (for example while the user is dragging a toast).
    public func setInteractionPaused(_ paused: Bool) {
        guard isInteractionPaused != paused else { return }
        isInteractionPaused = paused
        if paused {
            dismissTask?.cancel()
            dismissTask = nil
        } else if let current {
            scheduleAutoDismissIfNeeded(for: current)
        }
    }

    public func dismiss() {
        dismissTask?.cancel()
        dismissTask = nil
        isInteractionPaused = false
        current = nil
    }

    private func announcePolitely(_ item: PolarToastItem) {
        var spokenParts: [String] = []
        if let title = item.title, !title.isEmpty {
            spokenParts.append(title)
        }
        spokenParts.append(item.message)
        if let actionTitle = item.actionTitle, !actionTitle.isEmpty, item.action != nil {
            spokenParts.append(
                PolarL10n.format("apple_browse.toastActionAvailable", defaultValue: "%1$@ available", actionTitle)
            )
        }
        let text = spokenParts.joined(separator: ". ")
        #if os(iOS)
        let announcement = NSAttributedString(
            string: text,
            attributes: [.accessibilitySpeechQueueAnnouncement: true]
        )
        UIAccessibility.post(notification: .announcement, argument: announcement)
        #else
        UIAccessibility.post(notification: .announcement, argument: text)
        #endif
    }

    private func scheduleAutoDismissIfNeeded(for item: PolarToastItem) {
        dismissTask?.cancel()
        dismissTask = nil
        guard !isInteractionPaused else { return }

        #if os(iOS)
        if UIAccessibility.isVoiceOverRunning {
            // Keep actionable toasts open until VoiceOver users explicitly act or dismiss;
            // give passive notices extra reading time so VoiceOver finishes speaking.
            if item.actionTitle != nil && item.action != nil {
                return
            }
            let extended = max(item.duration, 8.0)
            startDismissTimer(id: item.id, seconds: extended)
            return
        }
        #endif

        let wait = max(1.2, item.duration)
        startDismissTimer(id: item.id, seconds: wait)
    }

    private func startDismissTimer(id: UUID, seconds: TimeInterval) {
        dismissTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled else { return }
            if self?.current?.id == id {
                self?.current = nil
                self?.dismissTask = nil
            }
        }
    }
}

private struct PolarToastCenterKey: EnvironmentKey {
    static let defaultValue: PolarToastCenter? = nil
}

public extension EnvironmentValues {
    var polarToast: PolarToastCenter? {
        get { self[PolarToastCenterKey.self] }
        set { self[PolarToastCenterKey.self] = newValue }
    }
}

/// Floating bottom toast host positioned cleanly above the tab bar (or at sheet bottom when
/// `bottomClearance` is specified), with Liquid Glass on iOS 26+, 12pt rise entry, and swipe-down dismissal.
public struct PolarToastOverlay: View {
    @Bindable var center: PolarToastCenter
    private let bottomClearance: CGFloat?

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    #if !os(tvOS)
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    #endif
    @Environment(\.colorScheme) private var colorScheme

    /// Creates a bottom toast host.
    /// - Parameters:
    ///   - center: Shared `PolarToastCenter`.
    ///   - bottomClearance: Extra bottom padding above the safe area. Leave `nil` for the root shell
    ///     (automatically clears the floating tab bar on compact widths and sits cleanly on regular widths),
    ///     or pass a smaller inset (e.g. `12`) when mounting inside a sheet or modal.
    public init(center: PolarToastCenter, bottomClearance: CGFloat? = nil) {
        self.center = center
        self.bottomClearance = bottomClearance
    }

    private var resolvedBottomPadding: CGFloat {
        if let bottomClearance {
            return max(0, bottomClearance)
        }
        #if os(tvOS)
        return 32
        #else
        return verticalSizeClass == .compact ? 54 : (horizontalSizeClass == .compact ? 68 : 20)
        #endif
    }

    public var body: some View {
        ZStack(alignment: .bottom) {
            if let toast = center.current {
                toastCard(toast)
                    .modifier(
                        ToastSwipeDismissModifier(
                            reduceMotion: reduceMotion,
                            onDragStateChanged: { active in
                                guard center.current?.id == toast.id else { return }
                                center.setInteractionPaused(active)
                            },
                            onDismiss: {
                                guard center.current?.id == toast.id else { return }
                                center.dismiss()
                            }
                        )
                    )
                    .padding(.horizontal, PolarSpacing.md)
                    .padding(.bottom, resolvedBottomPadding)
                    .id(toast.id)
                    .transition(.polarToast(reduced: reduceMotion))
            }
        }
        .frame(maxWidth: .infinity, alignment: .bottom)
        .allowsHitTesting(center.current != nil)
        .accessibilityHidden(center.current == nil)
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.toastMove, value: center.current?.id)
    }

    @ViewBuilder
    private func toastCard(_ toast: PolarToastItem) -> some View {
        if toast.isRich {
            richToastCard(toast)
        } else {
            singleLineToastCard(toast)
        }
    }

    private func singleLineToastCard(_ toast: PolarToastItem) -> some View {
        let shape = Capsule()
        return HStack(spacing: 10) {
            Image(systemName: toast.icon ?? toast.tone.icon)
                .font(.polar(17, weight: .semibold, relativeTo: .subheadline))
                .foregroundStyle(toast.tone.tint)
                .frame(width: 20, height: 20)
                .accessibilityHidden(true)

            Text(toast.message)
                .font(.polar(.subheadline, weight: .medium))
                .foregroundStyle(PolarColors.ink)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 44)
        .frame(maxWidth: 400)
        .modifier(ToastSurfaceModifier(shape: shape, reduceTransparency: reduceTransparency, colorScheme: colorScheme))
        .modifier(ToastAccessibilityModifier(toast: toast, onDismiss: { center.dismiss() }))
    }

    private func richToastCard(_ toast: PolarToastItem) -> some View {
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        let titleText = toast.title?.trimmingCharacters(in: .whitespacesAndNewlines)
        let hasTitle = !(titleText ?? "").isEmpty

        return VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: toast.icon ?? toast.tone.icon)
                    .font(.polar(18, weight: .semibold, relativeTo: .subheadline))
                    .foregroundStyle(toast.tone.tint)
                    .frame(width: 20, height: 20)
                    .padding(.top, 1)
                    .accessibilityHidden(true)

                VStack(alignment: .leading, spacing: 3) {
                    if hasTitle, let titleText {
                        Text(titleText)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .multilineTextAlignment(.leading)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    Text(toast.message)
                        .font(.polar(hasTitle ? .footnote : .subheadline, weight: hasTitle ? .regular : .medium))
                        .foregroundStyle(hasTitle ? PolarColors.inkSecondary : PolarColors.ink)
                        .lineLimit(4)
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                Button {
                    PolarHaptics.selection()
                    center.dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(12, weight: .bold, relativeTo: .caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(width: 28, height: 28)
                        .background(PolarColors.fill2, in: Circle())
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PolarIconPressStyle())
                .padding(-8)
                .accessibilityLabel(PolarL10n.string("apple_browse.dismiss", defaultValue: "Dismiss"))
            }

            if let actionTitle = toast.actionTitle, let action = toast.action {
                HStack(spacing: 0) {
                    Button {
                        PolarHaptics.impact(.light)
                        action()
                        center.dismiss()
                    } label: {
                        Text(actionTitle)
                            .font(.polar(.footnote, weight: .semibold))
                            .foregroundStyle(PolarColors.pillInk)
                            .padding(.horizontal, 14)
                            .frame(height: 32)
                            .background(PolarColors.pillLight, in: Capsule())
                            .padding(.vertical, 6)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PolarPressStyle())
                    .padding(.vertical, -6)
                }
                .padding(.leading, 30)
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 14)
        .padding(.vertical, 14)
        .frame(maxWidth: 400, alignment: .leading)
        .modifier(ToastSurfaceModifier(shape: shape, reduceTransparency: reduceTransparency, colorScheme: colorScheme))
        .modifier(ToastAccessibilityModifier(toast: toast, onDismiss: { center.dismiss() }))
    }
}

private struct ToastSurfaceModifier<S: InsettableShape>: ViewModifier {
    let shape: S
    let reduceTransparency: Bool
    let colorScheme: ColorScheme

    func body(content: Content) -> some View {
        #if os(iOS)
        if #available(iOS 26.0, *), !reduceTransparency {
            content
                .glassEffect(.regular, in: shape)
                .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.36 : 0.14), radius: 16, y: 6)
        } else {
            fallbackSurface(content)
        }
        #else
        fallbackSurface(content)
        #endif
    }

    private func fallbackSurface(_ content: Content) -> some View {
        content
            .background(PolarColors.surfaceElevated, in: shape)
            .overlay(shape.strokeBorder(PolarColors.glassEdge, lineWidth: 0.75))
            .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.44 : 0.16), radius: 18, y: 8)
    }
}

#if !os(tvOS)
/// Non-observed live drag offset holder so re-grabbing a toast mid snap-back captures its
/// exact interpolated on-screen offset without triggering extra SwiftUI invalidations.
@MainActor
private final class LiveToastOffsetTracker {
    var currentRawY: CGFloat = 0
}

private struct LiveToastOffsetModifier: ViewModifier, Animatable {
    var rawDragY: CGFloat
    let tracker: LiveToastOffsetTracker

    nonisolated var animatableData: CGFloat {
        get { rawDragY }
        set { rawDragY = newValue }
    }

    private static func visualOffset(for rawY: CGFloat) -> CGFloat {
        rawY >= 0 ? rawY : PolarMotion.rubberband(overshoot: rawY, dimension: 80) * 0.25
    }

    func body(content: Content) -> some View {
        tracker.currentRawY = rawDragY
        return content.offset(y: Self.visualOffset(for: rawDragY))
    }
}
#endif

private struct ToastSwipeDismissModifier: ViewModifier {
    let reduceMotion: Bool
    let onDragStateChanged: (Bool) -> Void
    let onDismiss: () -> Void

    #if !os(tvOS)
    @State private var dragY: CGFloat = 0
    @State private var dragStartOffset: CGFloat?
    @State private var isDismissing: Bool = false
    @State private var offsetTracker = LiveToastOffsetTracker()
    @GestureState private var isGestureActive: Bool = false
    #endif

    func body(content: Content) -> some View {
        #if os(tvOS)
        content
        #else
        content
            .modifier(LiveToastOffsetModifier(rawDragY: dragY, tracker: offsetTracker))
            .allowsHitTesting(!isDismissing)
            .gesture(
                DragGesture(minimumDistance: 8)
                    .updating($isGestureActive) { _, state, _ in
                        state = true
                    }
                    .onChanged { value in
                        guard !isDismissing else { return }
                        let anchor: CGFloat
                        if let existingAnchor = dragStartOffset {
                            anchor = existingAnchor
                        } else {
                            anchor = offsetTracker.currentRawY
                            dragStartOffset = anchor
                            onDragStateChanged(true)
                        }
                        var transaction = Transaction()
                        transaction.animation = nil
                        transaction.disablesAnimations = true
                        withTransaction(transaction) {
                            dragY = anchor + value.translation.height
                        }
                    }
                    .onEnded { value in
                        guard !isDismissing else { return }
                        let anchor = dragStartOffset ?? offsetTracker.currentRawY
                        dragStartOffset = nil
                        let finalY = anchor + value.translation.height
                        let predictedY = anchor + value.predictedEndTranslation.height

                        if finalY > 24 || predictedY > 48 {
                            isDismissing = true
                            onDragStateChanged(false)
                            // Slide monotonically downward from the live drag offset while the
                            // removal transition fades out rather than bouncing back toward y = 0.
                            let exitOffset = reduceMotion
                                ? finalY
                                : max(finalY + 18, min(predictedY, finalY + 48))
                            withAnimation(reduceMotion ? PolarMotion.reduced : PolarMotion.quick) {
                                dragY = exitOffset
                                onDismiss()
                            }
                        } else {
                            onDragStateChanged(false)
                            withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                                dragY = 0
                            }
                        }
                    }
            )
            .onChange(of: isGestureActive) { _, active in
                guard !active, !isDismissing, dragStartOffset != nil else { return }
                dragStartOffset = nil
                onDragStateChanged(false)
                withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                    dragY = 0
                }
            }
            .onDisappear {
                if dragStartOffset != nil {
                    dragStartOffset = nil
                    onDragStateChanged(false)
                }
            }
        #endif
    }
}

private struct ToastAccessibilityModifier: ViewModifier {
    let toast: PolarToastItem
    let onDismiss: () -> Void

    func body(content: Content) -> some View {
        if toast.isRich {
            content
                .accessibilityElement(children: .contain)
                .accessibilityAction(.escape) {
                    onDismiss()
                }
        } else {
            content
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isStaticText)
                .accessibilityAction(.escape) {
                    onDismiss()
                }
        }
    }
}
