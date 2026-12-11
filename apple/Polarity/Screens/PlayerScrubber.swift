import PolarKit
import SwiftUI
import UIKit

/// Polarity video timeline: a 5pt track (swelling to 8pt while scrubbing inside a 44pt hit area)
/// with buffered range, chapter notches, accent-tinted intro/recap bands, `#F5F5F7` played fill +
/// `×1.25` scaling thumb knob, bottom-anchored floating Seekr preview bubble, and an independently
/// accessible trailing timecode button.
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
    @State private var measuredBubbleWidth: CGFloat = 0
    @State private var lastChapterIndex: Int?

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
            speedLabel = PolarL10n.string("apple_player.fineScrubbing", defaultValue: "Fine Scrubbing")
        } else if absY > 52 {
            sensitivity = 0.5
            speedLabel = PolarL10n.string("apple_player.halfSpeedScrubbing", defaultValue: "Half-Speed Scrubbing")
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
                let trackHeight: CGFloat = active ? 8 : 5
                let baseKnobSize: CGFloat = 14
                let activeKnobScale: CGFloat = active ? 1.25 : 1.0
                let knobHalf = (baseKnobSize * activeKnobScale) / 2
                let knobX = min(max(knobHalf, width * CGFloat(fraction)), max(knobHalf, width - knobHalf))

                ZStack(alignment: .leading) {
                    // Track bar (5pt rest -> 8pt scrubbing)
                    ZStack(alignment: .leading) {
                        // Base unplayed track (white .22)
                        Rectangle().fill(Color.white.opacity(0.22))

                        // Buffered range indicator (white .28)
                        if bufferedFraction > 0 {
                            Rectangle()
                                .fill(Color.white.opacity(0.28))
                                .frame(width: width * CGFloat(bufferedFraction))
                        }

                        // Skip segment highlights (intro/recap in accent @ 48%)
                        if enabled, let segments {
                            segmentBands(segments: segments, width: width)
                        }

                        // Played progress fill (#F5F5F7)
                        Rectangle()
                            .fill(PolarColors.progress)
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

                    // Circular thumb knob riding the played fill's end (scales ×1.25 while scrubbing)
                    if enabled {
                        Circle()
                            .fill(PolarColors.progress)
                            .frame(width: baseKnobSize, height: baseKnobSize)
                            .scaleEffect(activeKnobScale)
                            .shadow(color: .black.opacity(0.45), radius: active ? 6 : 3, y: 1)
                            .position(x: knobX, y: geo.size.height / 2)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .bottomLeading) {
                    if active, enabled {
                        scrubPreviewBubble(width: width)
                            .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.92, anchor: .bottom)))
                            .allowsHitTesting(false)
                    }
                }
                .contentShape(Rectangle())
                .gesture(drag(width: width), including: enabled ? .all : .none)
            }
            .frame(height: 44)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(PolarL10n.string("apple_player.a11yPlaybackPosition", defaultValue: "Playback position"))
            .accessibilityValue("\(PlaybackTimeFormat.clock(position)), \(trailing)")
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: onEnd(min(duration, position + step))
                case .decrement: onEnd(max(0, position - step))
                @unknown default: break
                }
            }
            .accessibilityAction(
                named: PolarL10n.string("apple_player.a11yChangeClock", defaultValue: "Change what the clock shows"),
                onTrailingTap
            )

            Button(action: onTrailingTap) {
                Text(trailing)
                    .font(.polar(12.5, weight: .medium).monospacedDigit())
                    .foregroundStyle(.white.opacity(0.92))
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .frame(minWidth: 42, minHeight: 44, alignment: .trailing)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(trailing)
            .accessibilityHint(
                PolarL10n.string("apple_player.a11yDoubleTapChangeClock", defaultValue: "Double tap to change what the clock shows")
            )
            .accessibilityAddTraits(.isButton)
        }
        // Pin media timeline, buffered track, chapters, drag coordinates, and timecodes to LTR so RTL never mirrors playback time.
        .environment(\.layoutDirection, .leftToRight)
        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui, value: active)
        .sensoryFeedback(.impact(weight: .light, intensity: 0.6), trigger: edgeBumps)
        .sensoryFeedback(.selection, trigger: active) { _, now in now }
        .opacity(enabled ? 1 : 0.5)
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
            ("recap", segments.recap, accentColor.opacity(0.48)),
            ("intro", segments.intro, accentColor.opacity(0.48)),
            ("outro", segments.outro, Color.white.opacity(0.36)),
            ("post", segments.postCredits, accentColor.opacity(0.38)),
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
        let maxBubbleW: CGFloat = min(220, max(160, width))
        let fallbackW: CGFloat = hasThumb ? 164 : (activeContextLabel != nil ? min(200, maxBubbleW) : 84)
        let effectiveW = min(max(measuredBubbleWidth > 1 ? measuredBubbleWidth : fallbackW, hasThumb ? 160 : 68), maxBubbleW)
        let rawX = CGFloat(fraction) * width - effectiveW / 2
        let clampedX = min(max(0, rawX), max(0, width - effectiveW))
        let labelCorner: CGFloat = scrubSpeedLabel == nil ? 14 : 12

        return VStack(spacing: 6) {
            if let cue = activeCue {
                SpriteThumbnailView(cue: cue, adjacentSheets: adjacentSheetURLs(for: cue))
                    .frame(width: 160, height: 90)
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Color.white.opacity(0.24), lineWidth: 1)
                    )
                    .background {
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(Color.black.opacity(0.88))
                            .shadow(color: .black.opacity(0.6), radius: 10, y: 4)
                    }
            }

            VStack(spacing: 2) {
                HStack(spacing: 5) {
                    Text(PlaybackTimeFormat.clock(position))
                        .font(.polar(12.5, weight: .bold).monospacedDigit())
                        .foregroundStyle(.white)
                        .fixedSize(horizontal: true, vertical: false)
                    if let ctx = activeContextLabel {
                        Text("·")
                            .foregroundStyle(.white.opacity(0.5))
                            .fixedSize(horizontal: true, vertical: false)
                        Text(ctx)
                            .font(.polar(11.5, weight: .medium))
                            .foregroundStyle(.white.opacity(0.88))
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }
                if let speedLabel = scrubSpeedLabel {
                    Text(speedLabel)
                        .font(.polar(10, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.72))
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                }
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 5)
            .background {
                ZStack {
                    RoundedRectangle(cornerRadius: labelCorner, style: .continuous).fill(.ultraThinMaterial)
                    RoundedRectangle(cornerRadius: labelCorner, style: .continuous).fill(Color.black.opacity(0.58))
                }
            }
            .overlay(
                RoundedRectangle(cornerRadius: labelCorner, style: .continuous)
                    .strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75)
            )
        }
        .frame(maxWidth: maxBubbleW)
        .fixedSize(horizontal: false, vertical: true)
        .background {
            GeometryReader { bubbleGeo in
                Color.clear.preference(key: ScrubberBubbleWidthKey.self, value: bubbleGeo.size.width)
            }
        }
        .onPreferenceChange(ScrubberBubbleWidthKey.self) { newWidth in
            if abs(newWidth - measuredBubbleWidth) > 0.5 {
                measuredBubbleWidth = newWidth
            }
        }
        // Bottom-anchored above the 44pt track box so 1-line, 2-line fine-scrub, and thumbnail bubbles
        // always grow upward and never collide with the track or scaled knob.
        .offset(x: clampedX, y: -42)
    }

    private func adjacentSheetURLs(for cue: SeekCue) -> [String] {
        guard let track = seekPreviews else { return [] }
        var ordered: [String] = []
        var seen = Set<String>()
        for entry in track.cues where !entry.sheet.isEmpty && seen.insert(entry.sheet).inserted {
            ordered.append(entry.sheet)
        }
        guard let idx = ordered.firstIndex(of: cue.sheet) else { return [] }
        var neighbors: [String] = []
        if idx + 1 < ordered.count { neighbors.append(ordered[idx + 1]) }
        if idx > 0 { neighbors.append(ordered[idx - 1]) }
        return neighbors
    }

    private func segmentLabel(at seconds: Double) -> String? {
        guard let segments else { return nil }
        if let s = segments.recap, seconds >= s.start, seconds < s.end {
            return PolarL10n.string("apple_player.segmentRecap", defaultValue: "Recap")
        }
        if let s = segments.intro, seconds >= s.start, seconds < s.end {
            return PolarL10n.string("apple_player.segmentIntro", defaultValue: "Intro")
        }
        if let s = segments.postCredits, seconds >= s.start, seconds < s.end {
            return PolarL10n.string("apple_player.segmentPostCredits", defaultValue: "Post-Credits")
        }
        if let s = segments.outro, seconds >= s.start, seconds < s.end {
            return PolarL10n.string("apple_player.segmentCredits", defaultValue: "Credits")
        }
        return nil
    }

    private func chapterIndex(at seconds: Double) -> Int? {
        guard !chapters.isEmpty else { return nil }
        var idx: Int?
        for (i, chapter) in chapters.enumerated() {
            if chapter.time <= seconds {
                idx = i
            } else {
                break
            }
        }
        return idx
    }

    private func cancelActiveScrub() {
        active = false
        dragOrigin = nil
        lastTranslationX = nil
        atEdge = false
        scrubSpeedLabel = nil
        lastChapterIndex = nil
        PolarHaptics.endGesture()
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
                    lastChapterIndex = chapterIndex(at: startPos)
                    active = true
                    PolarHaptics.prepareSelection()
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
                let nextChapter = chapterIndex(at: stepResult.position)
                if nextChapter != lastChapterIndex, lastChapterIndex != nil {
                    PolarHaptics.selection()
                }
                lastChapterIndex = nextChapter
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
                lastChapterIndex = nil
                PolarHaptics.endGesture()
                onEnd(finalPos)
            }
    }
}

private struct ScrubberBubbleWidthKey: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        let next = nextValue()
        if next > 0 { value = next }
    }
}

/// Renders a single cropped tile from a Seekr preview sprite sheet using full-resolution decoding
/// so sprite sheets exceeding 4096px preserve exact `cue.x/y/w/h` pixel coordinates.
/// Sheet loading is keyed strictly on `cue.sheet` (not tile coordinates) so scrubbing across tiles
/// never cancels an in-flight HTTP sheet download, while individual tiles crop synchronously.
private struct SpriteThumbnailView: View {
    let cue: SeekCue
    var adjacentSheets: [String] = []

    @State private var loadedSheetURL: String?
    @State private var loadedSheetImage: UIImage?

    private var activeSheetImage: UIImage? {
        if loadedSheetURL == cue.sheet, let loadedSheetImage {
            return loadedSheetImage
        }
        return ImagePipeline.shared.cachedFullResolutionImageNow(for: cue.sheet)
    }

    private var croppedTileImage: UIImage? {
        guard let cg = activeSheetImage?.cgImage else { return nil }
        let cropRect = CGRect(
            x: Int(cue.x),
            y: Int(cue.y),
            width: Int(cue.w),
            height: Int(cue.h)
        )
        let bounded = cropRect.intersection(CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
        guard !bounded.isEmpty, let cropped = cg.cropping(to: bounded) else { return nil }
        return UIImage(cgImage: cropped)
    }

    var body: some View {
        ZStack {
            Color.black.opacity(0.88)
            if let tileImage = croppedTileImage {
                Image(uiImage: tileImage)
                    .resizable()
                    .scaledToFill()
            } else {
                ProgressView()
                    .tint(.white.opacity(0.7))
                    .scaleEffect(0.75)
            }
        }
        .task(id: cue.sheet) {
            let targetSheet = cue.sheet
            if loadedSheetURL != targetSheet {
                let cached = ImagePipeline.shared.cachedFullResolutionImageNow(for: targetSheet)
                loadedSheetImage = cached
                loadedSheetURL = cached != nil ? targetSheet : nil
            }
            if loadedSheetURL != targetSheet || loadedSheetImage == nil {
                let fetched = await ImagePipeline.shared.loadFullResolution(urlString: targetSheet)
                guard !Task.isCancelled else { return }
                if let fetched {
                    loadedSheetImage = fetched
                    loadedSheetURL = targetSheet
                } else {
                    loadedSheetImage = nil
                    loadedSheetURL = nil
                }
            }
            if !adjacentSheets.isEmpty, !Task.isCancelled {
                await ImagePipeline.shared.prefetchFullResolution(urls: adjacentSheets, replaceExisting: true)
            }
        }
    }
}

/// Cached `@MainActor` short-time formatter for the scrubber's "Ends at" mode so clock ticks
/// never reallocate `Date.FormatStyle` or `DateFormatter` instances.
@MainActor
private enum PlayerClockFormatter {
    private static var cachedLocaleIdentifier: String?
    private static let endsAtFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateStyle = .none
        formatter.timeStyle = .short
        return formatter
    }()

    static func endsAtLabel(remainingSeconds: Double, speed: Double) -> String {
        let locale = PolarL10n.shared.locale
        if cachedLocaleIdentifier != locale.identifier {
            cachedLocaleIdentifier = locale.identifier
            endsAtFormatter.locale = locale
        }
        let end = Date().addingTimeInterval(remainingSeconds / max(speed, 0.1))
        return L10n.Player.endsAt(time: endsAtFormatter.string(from: end))
    }
}

/// Leaf timeline container isolating `PlayerClockState` (`position`, `duration`, `bufferedPosition`)
/// and live scrub-drag position from `PlayerView.body` so playback ticks and 120Hz scrubbing only
/// invalidate the scrubber row.
struct PlayerTimelineBar: View {
    let clock: PlayerClockState
    let segments: SkipSegments?
    let chapters: [PlaybackChapter]
    let seekPreviews: SeekPreviewTrack?
    let showPreviews: Bool
    let step: Double
    let timeDisplay: String
    let effectiveSpeed: Double
    let isScrubbingActive: Bool
    let overridePosition: Double?
    let onTrailingTap: () -> Void
    let onScrubBegin: (Double) -> Void
    let onScrubPreview: (Double) -> Void
    let onScrubEnd: (Double) -> Void
    let onScrubCancel: () -> Void

    @State private var isLocalScrubbing = false
    @State private var localScrubPosition: Double = 0
    @State private var lastPreviewTime: Double = 0
    @State private var lastPreviewAt: ContinuousClock.Instant = .now

    private var displayedPosition: Double {
        if let overridePosition { return overridePosition }
        return isLocalScrubbing ? localScrubPosition : clock.position
    }

    private var trailingClock: String {
        let dur = clock.duration
        let pos = displayedPosition
        let remaining = max(0, dur - pos)
        switch timeDisplay {
        case "elapsed", "total":
            return "\(PlaybackTimeFormat.clock(pos)) / \(PlaybackTimeFormat.clock(dur))"
        case "endsAt":
            guard dur > 0 else { return PlaybackTimeFormat.clock(remaining) }
            return PlayerClockFormatter.endsAtLabel(remainingSeconds: remaining, speed: effectiveSpeed)
        default:
            return PlaybackTimeFormat.clock(remaining)
        }
    }

    var body: some View {
        let dur = clock.duration
        let clampedPos = min(max(displayedPosition, 0), max(dur, 0))
        PlayerScrubber(
            position: clampedPos,
            duration: dur,
            buffered: clock.bufferedPosition,
            segments: segments,
            chapters: chapters,
            seekPreviews: seekPreviews,
            showPreviews: showPreviews,
            step: step,
            trailing: trailingClock,
            onTrailingTap: onTrailingTap,
            onBegin: {
                let startPos = clock.position
                localScrubPosition = startPos
                lastPreviewTime = startPos
                lastPreviewAt = .now
                isLocalScrubbing = true
                onScrubBegin(startPos)
            },
            onChange: { target in
                localScrubPosition = target
                // Fallback live keyframe preview when Seekr thumbnail sprites aren't available.
                if seekPreviews == nil || !showPreviews {
                    let now = ContinuousClock.now
                    if now - lastPreviewAt >= .milliseconds(220),
                       abs(target - lastPreviewTime) >= 1.5 {
                        lastPreviewAt = now
                        lastPreviewTime = target
                        onScrubPreview(target)
                    }
                }
            },
            onEnd: { target in
                localScrubPosition = target
                isLocalScrubbing = false
                onScrubEnd(target)
            },
            onCancel: {
                isLocalScrubbing = false
                onScrubCancel()
            }
        )
        .onChange(of: isScrubbingActive) { _, active in
            if !active && isLocalScrubbing {
                isLocalScrubbing = false
            }
        }
    }
}
