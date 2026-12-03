import PolarKit
import SwiftUI
import UIKit

/// The timeline as Apple's own players draw it: a thin white line on a frosted track, no knob. A touch anywhere
/// on it swells the line and drags the time relative to where the finger started (so a touch never jumps the
/// picture); letting go seeks. The elapsed time sits under its start, the clock under its end.
struct PlayerScrubber: View {
    /// What the line shows: the playhead, or the scrub position while dragging.
    let position: Double
    let duration: Double
    /// One step for VoiceOver's swipe up/down (Settings → Playback → Double-Tap Seek).
    let step: Double
    /// The clock under the line's end (Settings → Playback → Time Display); a tap moves to the next.
    let trailing: String
    let onTrailingTap: () -> Void
    let onBegin: () -> Void
    let onChange: (Double) -> Void
    let onEnd: (Double) -> Void

    @Environment(\.motionReduced) private var reduceMotion
    @State private var dragOrigin: Double?
    @State private var active = false
    @State private var edgeBumps = 0
    @State private var atEdge = false
    @State private var scrubbed: Double = 0

    private var enabled: Bool { duration > 0 }
    private var fraction: Double { enabled ? min(max(position / duration, 0), 1) : 0 }

    var body: some View {
        VStack(spacing: 0) {
            GeometryReader { geo in
                let width = geo.size.width
                ZStack(alignment: .leading) {
                    Rectangle().fill(.white.opacity(active ? 0.34 : 0.26))
                    Rectangle()
                        .fill(.white)
                        .frame(width: width * fraction)
                }
                .frame(height: active ? 13 : 6)
                .background(.ultraThinMaterial.opacity(0.6))
                .clipShape(Capsule())
                .shadow(color: .black.opacity(active ? 0.3 : 0.15), radius: active ? 8 : 3, y: 1)
                .scaleEffect(x: active ? 1.025 : 1, anchor: .center)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .contentShape(Rectangle())
                .gesture(drag(width: width), including: enabled ? .all : .none)
            }
            .frame(height: 30)

            HStack {
                Text(PlaybackTimeFormat.clock(position))
                    .accessibilityHidden(true)
                Spacer(minLength: 8)
                Button(action: onTrailingTap) {
                    Text(trailing)
                        .lineLimit(1)
                        .frame(minHeight: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(trailing). Change what the clock shows")
            }
            .font(.polar(12, weight: .semibold).monospacedDigit())
            .foregroundStyle(.white.opacity(active ? 0.95 : 0.7))
            .padding(.horizontal, 2)
            .padding(.top, -6)
        }
        .animation(reduceMotion ? nil : .spring(duration: 0.32, bounce: 0.22), value: active)
        .sensoryFeedback(.impact(weight: .light, intensity: 0.6), trigger: edgeBumps)
        .sensoryFeedback(.selection, trigger: active) { _, now in now }
        .opacity(enabled ? 1 : 0.5)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Playback position")
        .accessibilityValue("\(PlaybackTimeFormat.clock(position)), \(trailing)")
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: onEnd(min(duration, position + step))
            case .decrement: onEnd(max(0, position - step))
            @unknown default: break
            }
        }
        .accessibilityAction(named: "Change what the clock shows", onTrailingTap)
    }

    private func drag(width: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { value in
                if dragOrigin == nil {
                    dragOrigin = position
                    scrubbed = position
                    active = true
                    onBegin()
                }
                guard let origin = dragOrigin, width > 0 else { return }
                let raw = origin + Double(value.translation.width / width) * duration
                let next = min(max(raw, 0), duration)
                let edge = raw <= 0 || raw >= duration
                if edge && !atEdge { edgeBumps += 1 }
                atEdge = edge
                scrubbed = next
                onChange(next)
            }
            .onEnded { _ in
                active = false
                dragOrigin = nil
                atEdge = false
                onEnd(scrubbed)
            }
    }
}
