import PolarKit
import SwiftUI
import UIKit

/// Netflix-styled single-row video timeline: a slim 4pt track (swelling to 7pt while scrubbing) with buffered
/// range, chapter notches, skip segment bands, accent-colored played fill + circular thumb knob, floating Seekr
/// preview bubble while dragging, and a single inline tappable remaining timecode on the right.
struct PlayerScrubber: View {
    /// What the bar shows: the playhead, or the scrub position while dragging.
    let position: Double
    let duration: Double
    /// Buffered demuxer/cache end in seconds.
    var buffered: Double = 0
    /// Intro / recap / credits / post-credits spans shown on the track and scrub label.
    var segments: SkipSegments? = nil
    /// Container chapters shown as tick marks on the track and titles while scrubbing.
    var chapters: [PlaybackChapter] = []
    /// Optional Seekr thumbnail sprite track for floating scrub previews.
    var seekPreviews: SeekPreviewTrack? = nil
    /// User preference toggle (`settings.seekPreviews`).
    var showPreviews: Bool = true
    /// One step for VoiceOver's swipe up/down (Settings → Playback → Double-Tap Seek).
    let step: Double
    /// Inline clock to the right of the timeline (Settings → Playback → Time Display); a tap cycles modes.
    let trailing: String
    let onTrailingTap: () -> Void
    let onBegin: () -> Void
    let onChange: (Double) -> Void
    let onEnd: (Double) -> Void
    var onCancel: (() -> Void)? = nil

    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarAccent) private var accentColor
    @Environment(\.scenePhase) private var scenePhase
    @GestureState private var isGestureActive = false
    @State private var dragOrigin: Double?
    @State private var lastTranslationX: CGFloat?
    @State private var active = false
    @State private var edgeBumps = 0
    @State private var atEdge = false
    @State private var scrubbed: Double = 0
    @State private var scrubSpeedLabel: String?

    /// Pure incremental scrubbing step (`APPLE-14`) so changing vertical fine-scrub sensitivity
    /// never rescales cumulative horizontal travel and snaps the playhead backward.
    static func nextScrubPosition(
        current: Double,
        deltaX: CGFloat,
        absY: CGFloat,
        width: CGFloat,
        duration: Double
    ) -> (position: Double, hitEdge: Bool, speedLabel: String?) {
        guard width > 0, duration > 0 else { return (0, false, nil) }
        let sensitivity: Double
        let speedLabel: String?
        if absY > 110 {
            sensitivity = 0.25
            speedLabel = "Fine Scrubbing"
        } else if absY > 52 {
            sensitivity = 0.5
            speedLabel = "Half-Speed Scrubbing"
        } else {
            sensitivity = 1.0
            speedLabel = nil
        }
        let raw = current + Double(deltaX / width) * duration * sensitivity
        let next = min(max(raw, 0), duration)
        let edge = raw <= 0 || raw >= duration
        return (next, edge, speedLabel)
    }

    private var enabled: Bool { duration > 0 }
    private var fraction: Double { enabled ? min(max(position / duration, 0), 1) : 0 }
    private var bufferedFraction: Double {
        guard enabled else { return 0 }
        return min(max(max(buffered, position) / duration, 0), 1)
    }

    private var activeCue: SeekCue? {
        guard active, showPreviews, let track = seekPreviews else { return nil }
        return SeekPreviewLookup.nearestCue(in: track, at: position, duration: duration)
    }

    private var activeContextLabel: String? {
        if let seg = segmentLabel(at: position) { return seg }
        return PlaybackChapter.title(at: position, in: chapters)
    }

    var body: some View {
        HStack(alignment: .center, spacing: 14) {
            GeometryReader { geo in
                let width = max(1, geo.size.width)
                let trackHeight: CGFloat = active ? 7 : 4
                let knobSize: CGFloat = active ? 18 : 14
                let knobX = min(max(knobSize / 2, width * CGFloat(fraction)), max(knobSize / 2, width - knobSize / 2))

                ZStack(alignment: .leading) {
                    // Slim track bar
                    ZStack(alignment: .leading) {
                        // Base unplayed track
                        Rectangle().fill(Color.white.opacity(0.28))

                        // Buffered range indicator
                        if bufferedFraction > 0 {
                            Rectangle()
                                .fill(Color.white.opacity(0.42))
                                .frame(width: width * CGFloat(bufferedFraction))
                        }

                        // Skip segment highlights (subtle monochrome bands)
                        if enabled, let segments {
                            segmentBands(segments: segments, width: width)
                        }

                        // Played progress fill (accent color)
                        Rectangle()
                            .fill(accentColor)
                            .frame(width: width * CGFloat(fraction))

                        // Chapter tick marks
                        if enabled, !chapters.isEmpty {
                            ForEach(chapters) { chapter in
                                if chapter.time > 0.5 && chapter.time < duration - 0.5 {
                                    let x = CGFloat(chapter.time / duration) * width
                                    Rectangle()
                                        .fill(Color.black.opacity(0.65))
                                        .frame(width: 2)
                                        .offset(x: max(0, min(width - 2, x - 1)))
                                }
                            }
                        }
                    }
                    .frame(height: trackHeight)
                    .clipShape(Capsule())

                    // Circular thumb knob riding the played fill's end
                    if enabled {
                        Circle()
                            .fill(accentColor)
                            .frame(width: knobSize, height: knobSize)
                            .shadow(color: .black.opacity(0.45), radius: active ? 6 : 3, y: 1)
                            .position(x: knobX, y: geo.size.height / 2)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .topLeading) {
                    if active, enabled {
                        scrubPreviewBubble(width: width)
                            .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.92, anchor: .bottom)))
                            .allowsHitTesting(false)
                    }
                }
                .contentShape(Rectangle())
                .gesture(drag(width: width), including: enabled ? .all : .none)
            }
            .frame(height: 36)

            Button(action: onTrailingTap) {
                Text(trailing)
                    .font(.polar(13.5, weight: .medium).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.92))
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .frame(minWidth: 42, minHeight: 44, alignment: .trailing)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(trailing). Change what the clock shows")
        }
        .animation(reduceMotion ? nil : .spring(duration: 0.28, bounce: 0.18), value: active)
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
        .onChange(of: isGestureActive) { _, isActive in
            if !isActive && active {
                cancelActiveScrub()
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active && active {
                cancelActiveScrub()
            }
        }
    }

    @ViewBuilder
    private func segmentBands(segments: SkipSegments, width: CGFloat) -> some View {
        let spans: [(String, SkipSpan?, Color)] = [
            ("recap", segments.recap, Color.white.opacity(0.45)),
            ("intro", segments.intro, Color.white.opacity(0.55)),
            ("outro", segments.outro, Color.white.opacity(0.40)),
            ("post", segments.postCredits, Color.white.opacity(0.45)),
        ]
        ForEach(spans, id: \.0) { _, span, color in
            if let span {
                let s = max(0, span.start)
                let e = min(duration, span.end)
                if e > s {
                    Rectangle()
                        .fill(color)
                        .frame(width: max(2, CGFloat((e - s) / duration) * width))
                        .offset(x: CGFloat(s / duration) * width)
                }
            }
        }
    }

    private func scrubPreviewBubble(width: CGFloat) -> some View {
        let hasThumb = activeCue != nil
        let bubbleW: CGFloat = hasThumb ? 164 : 136
        let rawX = CGFloat(fraction) * width - bubbleW / 2
        let clampedX = min(max(0, rawX), max(0, width - bubbleW))
        let verticalOffset: CGFloat = hasThumb ? -136 : -54

        return VStack(spacing: 5) {
            if let cue = activeCue {
                SpriteThumbnailView(cue: cue)
                    .frame(width: 160, height: 90)
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Color.white.opacity(0.24), lineWidth: 1)
                    )
                    .shadow(color: .black.opacity(0.6), radius: 10, y: 4)
            }

            VStack(spacing: 2) {
                HStack(spacing: 5) {
                    Text(PlaybackTimeFormat.clock(position))
                        .font(.polar(12.5, weight: .bold).monospacedDigit())
                        .foregroundStyle(.white)
                    if let ctx = activeContextLabel {
                        Text("·")
                            .foregroundStyle(.white.opacity(0.5))
                        Text(ctx)
                            .font(.polar(11.5, weight: .medium))
                            .foregroundStyle(.white.opacity(0.85))
                            .lineLimit(1)
                    }
                }
                if let speedLabel = scrubSpeedLabel {
                    Text(speedLabel)
                        .font(.polar(10, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.65))
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background {
                ZStack {
                    Capsule().fill(.ultraThinMaterial)
                    Capsule().fill(Color.black.opacity(0.55))
                }
            }
            .overlay(Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75))
        }
        .frame(width: bubbleW)
        .offset(x: clampedX, y: verticalOffset)
    }

    private func segmentLabel(at seconds: Double) -> String? {
        guard let segments else { return nil }
        if let s = segments.recap, seconds >= s.start, seconds < s.end { return "Recap" }
        if let s = segments.intro, seconds >= s.start, seconds < s.end { return "Intro" }
        if let s = segments.postCredits, seconds >= s.start, seconds < s.end { return "Post-Credits" }
        if let s = segments.outro, seconds >= s.start, seconds < s.end { return "Credits" }
        return nil
    }

    private func cancelActiveScrub() {
        active = false
        dragOrigin = nil
        lastTranslationX = nil
        atEdge = false
        scrubSpeedLabel = nil
        if let onCancel {
            onCancel()
        } else {
            onEnd(scrubbed)
        }
    }

    private func drag(width: CGFloat) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .updating($isGestureActive) { _, state, _ in
                state = true
            }
            .onChanged { value in
                if dragOrigin == nil {
                    let initialFrac = min(max(Double(value.startLocation.x / width), 0), 1)
                    let startPos = initialFrac * duration
                    dragOrigin = startPos
                    lastTranslationX = 0
                    scrubbed = startPos
                    active = true
                    onBegin()
                }
                guard dragOrigin != nil, width > 0 else { return }
                let prevX = lastTranslationX ?? 0
                let deltaX = value.translation.width - prevX
                lastTranslationX = value.translation.width
                let stepResult = Self.nextScrubPosition(
                    current: scrubbed,
                    deltaX: deltaX,
                    absY: abs(value.translation.height),
                    width: width,
                    duration: duration
                )
                scrubSpeedLabel = stepResult.speedLabel
                if stepResult.hitEdge && !atEdge { edgeBumps += 1 }
                atEdge = stepResult.hitEdge
                scrubbed = stepResult.position
                onChange(stepResult.position)
            }
            .onEnded { _ in
                let finalPos = scrubbed
                active = false
                dragOrigin = nil
                lastTranslationX = nil
                atEdge = false
                scrubSpeedLabel = nil
                onEnd(finalPos)
            }
    }
}

/// Renders a single cropped tile from a Seekr preview sprite sheet using `ImagePipeline`.
private struct SpriteThumbnailView: View {
    let cue: SeekCue

    @State private var tileImage: UIImage?
    @State private var loadedKey: String?

    private var cueKey: String {
        "\(cue.sheet)|\(cue.x)|\(cue.y)|\(cue.w)|\(cue.h)"
    }

    var body: some View {
        ZStack {
            Color.black.opacity(0.88)
            if let tileImage {
                Image(uiImage: tileImage)
                    .resizable()
                    .scaledToFill()
            } else {
                ProgressView()
                    .tint(.white.opacity(0.7))
                    .scaleEffect(0.75)
            }
        }
        .task(id: cueKey) {
            let key = cueKey
            if loadedKey == key, tileImage != nil { return }
            guard let sheet = await ImagePipeline.shared.load(urlString: cue.sheet, maxPixelSize: 4096),
                  !Task.isCancelled,
                  let cg = sheet.cgImage
            else { return }
            let cropRect = CGRect(
                x: Int(cue.x),
                y: Int(cue.y),
                width: Int(cue.w),
                height: Int(cue.h)
            )
            let bounded = cropRect.intersection(CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
            if !bounded.isEmpty, let cropped = cg.cropping(to: bounded) {
                tileImage = UIImage(cgImage: cropped)
                loadedKey = key
            }
        }
    }
}
