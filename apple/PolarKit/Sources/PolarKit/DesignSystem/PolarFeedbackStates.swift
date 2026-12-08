import SwiftUI

/// Native loading indicator tinted in Polarity's adaptive monochrome ink (`PolarColors.ink`).
public struct PolarSpinner: View {
    private let controlSize: ControlSize
    private let label: String?

    public init(controlSize: ControlSize = .regular, label: String? = nil) {
        self.controlSize = controlSize
        self.label = label
    }

    public var body: some View {
        VStack(spacing: 10) {
            ProgressView()
                .controlSize(controlSize)
                .tint(PolarColors.ink)
            if let label, !label.isEmpty {
                Text(label)
                    .font(.polar(.footnote, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .multilineTextAlignment(.center)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(label ?? L10n.Common.loading)
    }
}

/// Rich empty-state scene mirroring Polarity's desktop `EmptyScene` (`src/components/ui/EmptyScene.tsx`
/// + `src/styles/ui/empty-scene.css`): official isometric line-art SVG illustration, 20pt Bold heading,
/// 15pt muted description, monochrome white/black primary pill CTA, and optional secondary action.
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
                    .font(.polar(compact ? 17 : 20, weight: .bold, relativeTo: compact ? .headline : .title3))
                    .tracking(PolarL10n.isArabicScriptActive ? 0 : (compact ? -0.1 : -0.3))
                    .foregroundStyle(PolarColors.ink)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)

                Text(message)
                    .font(.polar(compact ? 14 : 15, weight: .regular, relativeTo: compact ? .footnote : .subheadline))
                    .lineSpacing(3)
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

/// Actionable error-state view with a 28pt glyph, 17pt SemiBold title, `CoreDiagnostics.redact`-sanitized
/// message, and a monochrome grey "Try Again" pill button.
public struct PolarErrorState: View {
    private let title: String?
    private let message: String
    private let icon: String
    private let retryTitle: String?
    private let isRetrying: Bool
    private let onRetry: (() -> Void)?
    private let secondaryTitle: String?
    private let secondaryAction: (() -> Void)?
    private let compact: Bool

    @ScaledMetric(relativeTo: .title2) private var glyphSize: CGFloat = 28

    public init(
        title: String? = nil,
        message: String,
        icon: String = "exclamationmark.triangle.fill",
        retryTitle: String? = nil,
        isRetrying: Bool = false,
        onRetry: (() -> Void)? = nil,
        secondaryTitle: String? = nil,
        secondaryAction: (() -> Void)? = nil,
        compact: Bool = false
    ) {
        self.title = title
        self.message = message
        self.icon = icon
        self.retryTitle = retryTitle
        self.isRetrying = isRetrying
        self.onRetry = onRetry
        self.secondaryTitle = secondaryTitle
        self.secondaryAction = secondaryAction
        self.compact = compact
    }

    private var sanitizedMessage: String {
        CoreDiagnostics.redact(message)
    }

    public var body: some View {
        let resolvedTitle = title ?? L10n.Errors.generic
        let resolvedRetryTitle = retryTitle ?? PolarL10n.string("apple_browse.tryAgain", defaultValue: "Try Again")

        VStack(spacing: compact ? 12 : 16) {
            Image(systemName: icon)
                .font(.system(size: compact ? min(glyphSize, 26) : min(glyphSize, 40), weight: .semibold))
                .foregroundStyle(PolarColors.inkSecondary)
                .accessibilityHidden(true)

            VStack(spacing: 6) {
                Text(resolvedTitle)
                    .font(.polar(17, weight: .semibold, relativeTo: .headline))
                    .foregroundStyle(PolarColors.ink)
                    .multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)

                Text(sanitizedMessage)
                    .font(.polar(compact ? 14 : 15, weight: .regular, relativeTo: .subheadline))
                    .lineSpacing(3)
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
                                .tint(PolarColors.ink)
                        } else {
                            Image(systemName: "arrow.clockwise")
                                .font(.polar(.subheadline, weight: .semibold))
                        }
                        Text(
                            isRetrying
                                ? PolarL10n.string("apple_browse.retrying", defaultValue: "Retrying…")
                                : resolvedRetryTitle
                        )
                    }
                }
                .buttonStyle(PolarSecondaryRetryPillStyle())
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
        .padding(.vertical, compact ? PolarSpacing.md : PolarSpacing.xl)
        .frame(maxWidth: .infinity)
    }
}

/// Monochrome grey retry pill (`PolarColors.fill3` + hairline) matching Polarity's error state spec.
private struct PolarSecondaryRetryPillStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduced

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.polar(.subheadline, weight: .semibold))
            .foregroundStyle(PolarColors.ink)
            .padding(.horizontal, 20)
            .padding(.vertical, 11)
            .frame(minHeight: 44)
            .background(PolarColors.fill3, in: Capsule())
            .overlay(Capsule().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
            .scaleEffect(!reduced && configuration.isPressed ? 0.97 : 1.0)
            .opacity(configuration.isPressed ? 0.84 : 1.0)
            .animation(reduced ? PolarMotion.reduced : PolarMotion.press, value: configuration.isPressed)
    }
}

public typealias PolarEmptyScene = PolarEmptyState
public typealias PolarErrorView = PolarErrorState

/// Clean, well-proportioned inline Paste pill button that avoids SwiftUI `List`/`Form` `Label`
/// icon inflation (keeping the clipboard icon crisp and centered with comfortable pill breathing room).
public struct PolarPasteButton: View {
    public let title: String
    public let compact: Bool
    public let accessibilityLabelText: String
    public let action: () -> Void

    public init(
        title: String = PolarL10n.string("apple_browse.paste", defaultValue: "Paste"),
        compact: Bool = false,
        accessibilityLabel: String? = nil,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.compact = compact
        self.accessibilityLabelText = accessibilityLabel ?? title
        self.action = action
    }

    public var body: some View {
        Button {
            PolarHaptics.selection()
            action()
        } label: {
            Group {
                if compact {
                    Image(systemName: "doc.on.clipboard")
                        .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: 34, height: 34)
                        .background(PolarColors.fill3, in: Circle())
                } else {
                    HStack(spacing: 5) {
                        Image(systemName: "doc.on.clipboard")
                            .font(.polar(12, weight: .semibold, relativeTo: .caption))
                        Text(title)
                            .font(.polar(13, weight: .semibold, relativeTo: .footnote))
                            .lineLimit(1)
                    }
                    .foregroundStyle(PolarColors.ink)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(PolarColors.fill3, in: Capsule())
                    .fixedSize()
                }
            }
            .frame(minWidth: 44, minHeight: 36)
            .contentShape(Rectangle())
        }
        .buttonStyle(PolarPressStyle())
        .accessibilityLabel(accessibilityLabelText)
    }
}
