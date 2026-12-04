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
        case .info: PolarColors.ink
        case .success: PolarColors.good
        case .warning: PolarColors.warning
        case .error: PolarColors.danger
        }
    }
}

/// A single transient banner/toast shown in `PolarToastOverlay`.
public struct PolarToastItem: Identifiable, @unchecked Sendable {
    public let id: UUID
    public let message: String
    public let tone: PolarToastTone
    public let icon: String?
    public let actionTitle: String?
    public let action: (@MainActor () -> Void)?
    public let duration: TimeInterval

    public init(
        id: UUID = UUID(),
        message: String,
        tone: PolarToastTone = .info,
        icon: String? = nil,
        actionTitle: String? = nil,
        action: (@MainActor () -> Void)? = nil,
        duration: TimeInterval = 3.2
    ) {
        self.id = id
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

    public init() {}

    public func show(
        _ message: String,
        tone: PolarToastTone = .info,
        icon: String? = nil,
        actionTitle: String? = nil,
        action: (@MainActor () -> Void)? = nil,
        duration: TimeInterval = 3.2
    ) {
        let item = PolarToastItem(
            message: message,
            tone: tone,
            icon: icon,
            actionTitle: actionTitle,
            action: action,
            duration: duration
        )
        present(item)
    }

    public func present(_ item: PolarToastItem) {
        dismissTask?.cancel()
        current = item
        switch item.tone {
        case .success: PolarHaptics.success()
        case .warning: PolarHaptics.warning()
        case .error: PolarHaptics.error()
        case .info: PolarHaptics.impact(.soft, intensity: 0.7)
        }
        UIAccessibility.post(notification: .announcement, argument: item.message)

        let id = item.id
        let wait = max(1.2, item.duration)
        dismissTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(wait))
            guard !Task.isCancelled else { return }
            if self?.current?.id == id {
                self?.current = nil
            }
        }
    }

    public func dismiss() {
        dismissTask?.cancel()
        dismissTask = nil
        current = nil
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

/// Floating glass toast host pinned cleanly below the top safe area with swipe-up dismissal.
public struct PolarToastOverlay: View {
    @Bindable var center: PolarToastCenter
    @Environment(\.motionReduced) private var reduceMotion
    @State private var dragY: CGFloat = 0

    public init(center: PolarToastCenter) {
        self.center = center
    }

    public var body: some View {
        VStack {
            if let toast = center.current {
                toastCard(toast)
                    .modifier(ToastSwipeDismissModifier(dragY: $dragY, reduceMotion: reduceMotion) {
                        center.dismiss()
                    })
                    .transition(
                        reduceMotion
                            ? .opacity
                            : .move(edge: .top).combined(with: .opacity).combined(with: .scale(scale: 0.96))
                    )
            }
            Spacer()
        }
        .padding(.horizontal, PolarSpacing.md)
        .padding(.top, PolarSpacing.xs)
        .animation(reduceMotion ? .easeOut(duration: 0.18) : PolarMotion.ui, value: center.current?.id)
        .allowsHitTesting(center.current != nil)
    }

    private func toastCard(_ toast: PolarToastItem) -> some View {
        HStack(spacing: 10) {
            Image(systemName: toast.icon ?? toast.tone.icon)
                .font(.polar(.subheadline, weight: .semibold))
                .foregroundStyle(toast.tone.tint)

            Text(toast.message)
                .font(.polar(.subheadline, weight: .medium))
                .foregroundStyle(PolarColors.ink)
                .lineLimit(2)
                .multilineTextAlignment(.leading)

            if let actionTitle = toast.actionTitle, let action = toast.action {
                Spacer(minLength: 4)
                Button(actionTitle) {
                    action()
                    center.dismiss()
                }
                .font(.polar(.subheadline, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .padding(.horizontal, 8)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, toast.actionTitle != nil ? 4 : 12)
        .frame(maxWidth: 460, minHeight: 48, alignment: .leading)
        .polarGlass(in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .shadow(color: Color.black.opacity(0.22), radius: 16, y: 6)
        .modifier(ToastAccessibilityModifier(toast: toast, onDismiss: { center.dismiss() }))
    }
}

private struct ToastSwipeDismissModifier: ViewModifier {
    @Binding var dragY: CGFloat
    let reduceMotion: Bool
    let onDismiss: () -> Void

    func body(content: Content) -> some View {
        #if os(tvOS)
        content
        #else
        content
            .offset(y: min(0, dragY))
            .gesture(
                DragGesture(minimumDistance: 8)
                    .onChanged { value in
                        dragY = value.translation.height
                    }
                    .onEnded { value in
                        if value.translation.height < -24 || value.predictedEndTranslation.height < -48 {
                            withAnimation(reduceMotion ? .easeOut(duration: 0.16) : PolarMotion.quick) {
                                onDismiss()
                            }
                        }
                        withAnimation(reduceMotion ? nil : PolarMotion.quick) {
                            dragY = 0
                        }
                    }
            )
        #endif
    }
}

private struct ToastAccessibilityModifier: ViewModifier {
    let toast: PolarToastItem
    let onDismiss: () -> Void

    func body(content: Content) -> some View {
        if let actionTitle = toast.actionTitle, let action = toast.action {
            content
                .accessibilityElement(children: .contain)
                .accessibilityAction(named: actionTitle) {
                    action()
                    onDismiss()
                }
        } else {
            content
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isStaticText)
        }
    }
}
