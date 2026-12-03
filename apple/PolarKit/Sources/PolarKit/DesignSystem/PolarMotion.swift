import SwiftUI

/// The app's small motions, in one place so they feel like one hand made them: quick, springy without
/// overshooting much, and only a few points of travel.
public enum PolarMotion {
    /// A selection moving (a tab's underline, a chosen pill).
    public static let snappy = Animation.spring(duration: 0.36, bounce: 0.14)
    /// Content coming in after a switch.
    public static let gentle = Animation.smooth(duration: 0.4)
    /// Small state changes (a chip turning on).
    public static let quick = Animation.spring(duration: 0.24, bounce: 0)

    /// The direction from one position in a list of choices to another.
    public static func edge<T: Equatable>(from old: T, to new: T, in order: [T]) -> Edge {
        let a = order.firstIndex(of: old) ?? 0
        let b = order.firstIndex(of: new) ?? 0
        return b >= a ? .trailing : .leading
    }
}

public extension AnyTransition {
    /// Content replaced by its neighbour (a tab, a season, a section): the new one slides in a little from the
    /// side it's coming from while the old one fades quickly the other way.
    static func polarSwap(from edge: Edge, reduced: Bool) -> AnyTransition {
        guard !reduced else { return .opacity.animation(.easeOut(duration: 0.18)) }
        let travel: CGFloat = edge == .trailing ? 26 : -26
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(x: travel)),
            removal: .opacity.combined(with: .offset(x: -travel * 0.5)).animation(.easeOut(duration: 0.14))
        )
    }

    /// A section arriving on a page: it rises a few points as it fades in.
    static func polarRise(reduced: Bool) -> AnyTransition {
        guard !reduced else { return .opacity }
        return .opacity.combined(with: .offset(y: 14))
    }
}

private struct EntranceValues {
    var opacity: Double = 1
    var y: CGFloat = 0
}

/// A tab's content settling in each time the tab is chosen (as Netflix's pages do): it lifts a few points as it
/// comes up from a dim.
private struct TabEntranceModifier: ViewModifier {
    let selected: Bool
    @Environment(\.motionReduced) private var reduced
    @State private var entries = 0

    func body(content: Content) -> some View {
        content
            .keyframeAnimator(initialValue: EntranceValues(), trigger: entries) { view, value in
                view
                    .opacity(value.opacity)
                    .offset(y: value.y)
            } keyframes: { _ in
                KeyframeTrack(\.opacity) {
                    MoveKeyframe(reduced ? 0.6 : 0.4)
                    CubicKeyframe(1, duration: reduced ? 0.18 : 0.26)
                }
                KeyframeTrack(\.y) {
                    MoveKeyframe(reduced ? 0 : 10)
                    SpringKeyframe(0, duration: 0.42, spring: .smooth(duration: 0.42))
                }
            }
            .onChange(of: selected) { _, now in
                if now { entries += 1 }
            }
    }
}

public extension View {
    /// Plays the tab entrance each time `selected` turns true.
    func polarTabEntrance(selected: Bool) -> some View {
        modifier(TabEntranceModifier(selected: selected))
    }

    /// A press that gives a little under the finger and dims: for text buttons and pills.
    func polarPressable() -> some View {
        buttonStyle(PolarPressStyle())
    }
}

/// A light press for pills and text buttons: a little smaller and dimmer while held.
public struct PolarPressStyle: ButtonStyle {
    @Environment(\.motionReduced) private var reduced
    public init() {}
    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.72 : 1)
            .scaleEffect(configuration.isPressed && !reduced ? 0.95 : 1)
            .animation(.spring(duration: 0.2, bounce: 0), value: configuration.isPressed)
    }
}
