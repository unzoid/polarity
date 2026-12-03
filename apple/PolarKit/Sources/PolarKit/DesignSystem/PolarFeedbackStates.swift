import SwiftUI

/// Rich empty-state scene mirroring Polarity's desktop `EmptyScene` (`src/components/ui/EmptyScene.tsx`
/// + `src/styles/ui/empty-scene.css`): official isometric line-art SVG illustration, balanced title,
/// muted description, optional primary pill CTA, and optional secondary action.
public struct PolarEmptyState: View {
    private let art: PolarEmptyArtKind
    private let title: String
    private let message: String
    private let compact: Bool
    private let actionTitle: String?
    private let actionIcon: String?
    private let action: (() -> Void)?
    private let secondaryTitle: String?
    private let secondaryAction: (() -> Void)?

    public init(
        icon: String,
        title: String,
        message: String,
        compact: Bool = false,
        actionTitle: String? = nil,
        actionIcon: String? = nil,
        action: (() -> Void)? = nil,
        secondaryTitle: String? = nil,
        secondaryAction: (() -> Void)? = nil
    ) {
        self.art = PolarEmptyArtKind.from(icon: icon)
        self.title = title
        self.message = message
        self.compact = compact
        self.actionTitle = actionTitle
        self.actionIcon = actionIcon
        self.action = action
        self.secondaryTitle = secondaryTitle
        self.secondaryAction = secondaryAction
    }

    public init(
        art: PolarEmptyArtKind,
        title: String,
        message: String,
        compact: Bool = false,
        actionTitle: String? = nil,
        actionIcon: String? = nil,
        action: (() -> Void)? = nil,
        secondaryTitle: String? = nil,
        secondaryAction: (() -> Void)? = nil
    ) {
        self.art = art
        self.title = title
        self.message = message
        self.compact = compact
        self.actionTitle = actionTitle
        self.actionIcon = actionIcon
        self.action = action
        self.secondaryTitle = secondaryTitle
        self.secondaryAction = secondaryAction
    }

    public var body: some View {
        VStack(spacing: compact ? 14 : 20) {
            PolarEmptyArtView(kind: art, compact: compact)
                .padding(.bottom, compact ? 2 : 4)

            VStack(spacing: 6) {
                Text(title)
                    .font(.polar(compact ? .headline : .title3, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                    .multilineTextAlignment(.center)

                Text(message)
                    .font(.polar(compact ? .footnote : .subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 340)
            }

            if let actionTitle, let action {
                Button {
                    PolarHaptics.impact(.light)
                    action()
                } label: {
                    HStack(spacing: 7) {
                        if let actionIcon {
                            Image(systemName: actionIcon)
                                .font(.polar(.subheadline, weight: .semibold))
                        }
                        Text(actionTitle)
                    }
                }
                .buttonStyle(PolarPrimaryPillButtonStyle())
                .padding(.top, 2)
            }

            if let secondaryTitle, let secondaryAction {
                Button {
                    PolarHaptics.selection()
                    secondaryAction()
                } label: {
                    Text(secondaryTitle)
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .polarPressable()
            }
        }
        .frame(maxWidth: 420)
        .padding(.horizontal, PolarSpacing.lg)
        .padding(.vertical, compact ? PolarSpacing.md : PolarSpacing.xl)
        .frame(maxWidth: .infinity)
    }
}

/// Actionable error-state card/scene with clear recovery action, haptic feedback, and optional retry spinner.
public struct PolarErrorState: View {
    private let title: String
    private let message: String
    private let icon: String
    private let retryTitle: String
    private let isRetrying: Bool
    private let onRetry: (() -> Void)?
    private let secondaryTitle: String?
    private let secondaryAction: (() -> Void)?

    public init(
        title: String = "Something Went Wrong",
        message: String,
        icon: String = "exclamationmark.triangle.fill",
        retryTitle: String = "Try Again",
        isRetrying: Bool = false,
        onRetry: (() -> Void)? = nil,
        secondaryTitle: String? = nil,
        secondaryAction: (() -> Void)? = nil
    ) {
        self.title = title
        self.message = message
        self.icon = icon
        self.retryTitle = retryTitle
        self.isRetrying = isRetrying
        self.onRetry = onRetry
        self.secondaryTitle = secondaryTitle
        self.secondaryAction = secondaryAction
    }

    public var body: some View {
        VStack(spacing: 16) {
            ZStack {
                Circle()
                    .fill(PolarColors.danger.opacity(0.14))
                    .frame(width: 64, height: 64)
                    .overlay(
                        Circle()
                            .strokeBorder(PolarColors.danger.opacity(0.32), lineWidth: 1)
                    )
                Image(systemName: icon)
                    .font(.system(size: 26, weight: .semibold))
                    .foregroundStyle(PolarColors.danger)
            }
            .accessibilityHidden(true)

            VStack(spacing: 6) {
                Text(title)
                    .font(.polar(.title3, weight: .bold))
                    .foregroundStyle(PolarColors.ink)
                    .multilineTextAlignment(.center)

                Text(message)
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: 340)
            }

            if let onRetry {
                Button {
                    PolarHaptics.impact(.light)
                    onRetry()
                } label: {
                    HStack(spacing: 8) {
                        if isRetrying {
                            ProgressView()
                                .controlSize(.small)
                                .tint(PolarColors.pillInk)
                        } else {
                            Image(systemName: "arrow.clockwise")
                                .font(.polar(.subheadline, weight: .semibold))
                        }
                        Text(isRetrying ? "Retrying…" : retryTitle)
                    }
                }
                .buttonStyle(PolarPrimaryPillButtonStyle())
                .disabled(isRetrying)
                .padding(.top, 2)
            }

            if let secondaryTitle, let secondaryAction {
                Button {
                    PolarHaptics.selection()
                    secondaryAction()
                } label: {
                    Text(secondaryTitle)
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .polarPressable()
            }
        }
        .frame(maxWidth: 420)
        .padding(.horizontal, PolarSpacing.lg)
        .padding(.vertical, PolarSpacing.xl)
        .frame(maxWidth: .infinity)
    }
}

public typealias PolarEmptyScene = PolarEmptyState
public typealias PolarErrorView = PolarErrorState
