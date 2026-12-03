import PolarKit
import SwiftUI

/// Backwards-compatible alias keeping callers working while presenting Polarity's
/// full-screen blurred-glass `SourcesOverlayView`.
typealias SourcePickerView = SourcesOverlayView

/// Polarity's signature blurred-glass cardless Sources overlay (`src/phone/SourcesOverlay.tsx`):
/// translucent pill filter chips at top, full-width cardless 3-column source rows cleanly aligned
/// underneath with crisp outlined micro-badges, and a floating 58pt round white close button at foot.
struct SourcesOverlayView: View {
    enum OverlaySubView {
        case list
        case addon
        case filters
    }

    let request: SourceSheetRequest
    @Bindable var model: AppModel
    var currentSourceURL: String? = nil
    var onSelectSource: ((Source) -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    @State private var subView: OverlaySubView = .list
    @State private var response: ScoredSourcesResponse?
    @State private var loading = true
    @State private var filter = SourceFilterState()
    @State private var expandedSections: Set<String> = []
    @State private var autoStarted = false
    @State private var activePlayback: PlaybackSessionRequest?
    @State private var downloadMessage: String?

    private var allSources: [ScoredSourceItem] { response?.sources ?? [] }

    private var facets: SourceFacets {
        SourceFacets(items: allSources, filter: filter)
    }

    private var filteredSources: [ScoredSourceItem] {
        filter.apply(to: allSources)
    }

    private var activeSecondaryCount: Int { filter.secondaryCount }

    var body: some View {
        ZStack {
            // Full-screen dark blurred glass backdrop
            Group {
                if reduceTransparency {
                    Color.black.opacity(0.94)
                } else {
                    Rectangle()
                        .fill(.ultraThinMaterial)
                        .overlay(Color.black.opacity(0.76))
                }
            }
            .ignoresSafeArea()

            VStack(spacing: 0) {
                switch subView {
                case .list:
                    mainListContent
                case .addon:
                    addonPickerContent
                case .filters:
                    filtersPickerContent
                }
            }

            // Floating 58pt round white Close / Done button at foot
            VStack {
                Spacer()
                Button {
                    if subView != .list {
                        withAnimation(.easeOut(duration: 0.18)) {
                            subView = .list
                        }
                    } else {
                        dismiss()
                    }
                } label: {
                    Image(systemName: subView == .filters ? "checkmark" : "xmark")
                        .font(.polar(22, weight: .semibold))
                        .foregroundStyle(.black)
                        .frame(width: 58, height: 58)
                        .background(Color.white, in: Circle())
                        .shadow(color: .black.opacity(0.4), radius: 16, y: 6)
                }
                .buttonStyle(.plain)
                .padding(.bottom, 26)
                .accessibilityLabel(subView == .filters ? "Done" : subView == .addon ? "Back to sources" : "Close")
            }
        }
        .presentationBackground(.clear)
        .preferredColorScheme(.dark)
        .fullScreenCover(item: $activePlayback, onDismiss: {
            // Started by itself: closing the player closes the list it never showed, too.
            if autoStarted { dismiss() }
        }) { playback in
            PlayerView(request: playback, model: model)
        }
        .task(id: request.id) {
            filter.sort = SourceFilterState.sort(fromSetting: model.settings.sourceSort)
            filter.hideNonMatching = model.settings.sourceFiltersHide
            await loadSources()
            // Settings → Sources → Auto-Pick: the best match plays as soon as the sources are in.
            if request.autoStart, activePlayback == nil, !autoStarted,
               let best = (response?.sources ?? []).first(where: { !$0.source.otherEpisode }) {
                autoStarted = true
                select(best.source)
            }
        }
    }

    // MARK: Main Sources List

    @ViewBuilder
    private var mainListContent: some View {
        VStack(spacing: 4) {
            Text("Sources")
                .font(.polar(20, weight: .bold))
                .tracking(-0.3)
                .foregroundStyle(.white)

            Text(request.subtitle ?? request.card.name)
                .font(.polar(13, weight: .medium))
                .foregroundStyle(.white.opacity(0.5))
                .lineLimit(1)
                .frame(maxWidth: 320)

            if let response, !response.sources.isEmpty {
                filterControls
                    .padding(.top, 12)
            }
        }
        .padding(.horizontal, 20)
        .padding(.top, 18)
        .padding(.bottom, 6)

        if loading && response == nil {
            loadingSkeletons
        } else if let response, response.asked.isEmpty {
            emptyStateView(
                message: "Install a stream add-on in Settings → Add-ons to load playable sources for this title.",
                primaryTitle: "Manage Add-ons",
                primaryIcon: "puzzlepiece.extension"
            ) {
                dismiss()
                model.showingSettings = true
            }
        } else if filteredSources.isEmpty {
            emptyStateView(
                message: filter.isActive
                    ? "No sources match these filters."
                    : "Installed add-ons returned no playable HTTP streams for this video.",
                primaryTitle: filter.isActive ? "Clear Filters" : "Try Again",
                primaryIcon: filter.isActive ? "line.3.horizontal.decrease.circle" : "arrow.clockwise"
            ) {
                if filter.isActive {
                    withAnimation(.easeOut(duration: 0.18)) { filter = SourceFilterState() }
                } else {
                    Task { await loadSources() }
                }
            }
        } else {
            let mainRows = filteredSources.filter { !$0.source.otherEpisode }
            let otherEpRows = filteredSources.filter { $0.source.otherEpisode }
            let showBest = filter.sort == .best && !mainRows.isEmpty
            let bestItem = showBest ? mainRows.first : nil
            let moreItems = showBest ? Array(mainRows.dropFirst()) : mainRows

            ScrollView(showsIndicators: false) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if let downloadMessage {
                        Label(downloadMessage, systemImage: "arrow.down.circle.fill")
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(.green)
                            .padding(.vertical, 8)
                    }

                    if let bestItem {
                        sectionKicker("Best Match")
                        CardlessSourceRow(
                            item: bestItem,
                            featured: true,
                            isCurrent: bestItem.source.url == currentSourceURL,
                            showDownload: onSelectSource == nil,
                            onPick: { select(bestItem.source) },
                            onDownload: { startDownload(bestItem.source) }
                        )
                    }

                    if !moreItems.isEmpty {
                        sectionKicker(showBest ? "More Sources" : "All Sources")
                        ForEach(Array(moreItems.enumerated()), id: \.offset) { idx, item in
                            if idx > 0 {
                                rowHairline
                            }
                            CardlessSourceRow(
                                item: item,
                                featured: false,
                                isCurrent: item.source.url == currentSourceURL,
                                showDownload: onSelectSource == nil,
                                onPick: { select(item.source) },
                                onDownload: { startDownload(item.source) }
                            )
                        }
                    }

                    if !otherEpRows.isEmpty {
                        sectionKicker("Other Episodes")
                        ForEach(Array(otherEpRows.enumerated()), id: \.offset) { idx, item in
                            if idx > 0 {
                                rowHairline
                            }
                            CardlessSourceRow(
                                item: item,
                                featured: false,
                                isCurrent: item.source.url == currentSourceURL,
                                showDownload: onSelectSource == nil,
                                onPick: { select(item.source) },
                                onDownload: { startDownload(item.source) }
                            )
                        }
                    }

                    if let response {
                        VStack(spacing: 4) {
                            Text("Asked \(response.asked.count) add-on\(response.asked.count == 1 ? "" : "s")")
                                .font(.polar(.caption))
                                .foregroundStyle(.white.opacity(0.42))
                            if !response.failed.isEmpty {
                                Label("No response from \(response.failed.joined(separator: ", "))", systemImage: "exclamationmark.circle")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.white.opacity(0.38))
                            }
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.top, 18)
                    }
                }
                .frame(maxWidth: 440)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 20)
                .padding(.top, 12)
                .padding(.bottom, 124)
            }
            .mask(
                LinearGradient(
                    stops: [
                        .init(color: .clear, location: 0.0),
                        .init(color: .black, location: 0.03),
                        .init(color: .black, location: 0.84),
                        .init(color: .clear, location: 1.0),
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )
        }
    }

    private var filterControls: some View {
        let f = facets
        let addonName = filter.addon
        return VStack(spacing: 8) {
            // Equal-width quality pills: All and the resolutions these sources come in.
            if f.resolutions.count > 1 || filter.resolution != .all {
                HStack(spacing: 6) {
                    qualityPill("All", selected: filter.resolution == .all) { filter.resolution = .all }
                    ForEach(f.resolutions) { opt in
                        let res = SourceFilterState.ResolutionFilter(rawValue: opt.key) ?? .all
                        qualityPill(opt.label, selected: filter.resolution == res, dim: opt.count == 0) {
                            filter.resolution = filter.resolution == res ? .all : res
                        }
                    }
                }
            }

            HStack(spacing: 8) {
                if f.addons.count > 1 {
                    Button {
                        withAnimation(.easeOut(duration: 0.18)) { subView = .addon }
                    } label: {
                        HStack {
                            Image(systemName: "puzzlepiece.extension")
                                .font(.polar(12, weight: .semibold))
                            Text(addonName ?? "All add-ons")
                                .lineLimit(1)
                            Spacer(minLength: 4)
                            Image(systemName: "chevron.down")
                                .font(.polar(11, weight: .bold))
                        }
                        .font(.polar(14, weight: .semibold))
                        .foregroundStyle(addonName != nil ? .white : .white.opacity(0.84))
                        .padding(.horizontal, 14)
                        .frame(maxWidth: .infinity)
                        .frame(height: 34)
                        .background(addonName != nil ? Color.white.opacity(0.20) : Color.white.opacity(0.10), in: Capsule())
                    }
                    .buttonStyle(.plain)
                }

                Button {
                    withAnimation(.easeOut(duration: 0.18)) { subView = .filters }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "line.3.horizontal.decrease")
                            .font(.polar(13, weight: .semibold))
                        Text("Filters")
                        if activeSecondaryCount > 0 {
                            Text("\(activeSecondaryCount)")
                                .font(.polar(11, weight: .bold).monospacedDigit())
                                .foregroundStyle(.black)
                                .padding(.horizontal, 5.5)
                                .frame(height: 18)
                                .background(Color.white, in: Capsule())
                        }
                    }
                    .font(.polar(14, weight: .semibold))
                    .foregroundStyle(activeSecondaryCount > 0 ? .white : .white.opacity(0.84))
                    .frame(maxWidth: .infinity)
                    .frame(height: 34)
                    .background(activeSecondaryCount > 0 ? Color.white.opacity(0.20) : Color.white.opacity(0.10), in: Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(activeSecondaryCount > 0 ? "Filters, \(activeSecondaryCount) on" : "Filters")
            }

            // What narrows the list besides the picture, each with its own undo (`ph-src-active`).
            let active = activeChips
            if !active.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(active, id: \.key) { chip in
                            Button {
                                withAnimation(.easeOut(duration: 0.16)) { chip.clear() }
                            } label: {
                                HStack(spacing: 5) {
                                    Text(chip.label)
                                    Image(systemName: "xmark")
                                        .font(.polar(9, weight: .heavy))
                                }
                                .font(.polar(12.5, weight: .semibold))
                                .foregroundStyle(.white)
                                .padding(.horizontal, 10)
                                .frame(height: 28)
                                .background(Color.white.opacity(0.16), in: Capsule())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Remove filter \(chip.label)")
                        }
                    }
                }
            }
        }
        .frame(maxWidth: 440)
        .animation(.easeOut(duration: 0.16), value: filter)
    }

    private struct ActiveChip {
        let key: String
        let label: String
        let clear: () -> Void
    }

    private var activeChips: [ActiveChip] {
        var out: [ActiveChip] = []
        if let lang = filter.language {
            out.append(ActiveChip(key: "lang", label: SourceFilterState.languageLabel(lang)) { filter.language = nil })
        }
        if let origin = filter.origin {
            out.append(ActiveChip(key: "origin", label: origin) { filter.origin = nil })
        }
        if let size = filter.size {
            out.append(ActiveChip(key: "size", label: size.label) { filter.size = nil })
        }
        for (key, label) in SourceFilterState.tagLabels where filter.tags.contains(key) {
            out.append(ActiveChip(key: "tag:\(key)", label: label) { filter.tags.remove(key) })
        }
        if filter.exactEpisode {
            out.append(ActiveChip(key: "exact", label: "This episode only") { filter.exactEpisode = false })
        }
        if filter.sort != .best {
            out.append(ActiveChip(key: "sort", label: filter.sort.rawValue) { filter.sort = .best })
        }
        return out
    }

    private func qualityPill(_ label: String, selected: Bool, dim: Bool = false, action: @escaping () -> Void) -> some View {
        Button {
            withAnimation(.easeOut(duration: 0.16)) { action() }
        } label: {
            Text(label)
                .font(.polar(14, weight: selected ? .bold : .semibold))
                .foregroundStyle(selected ? .black : .white.opacity(dim ? 0.4 : 0.76))
                .frame(maxWidth: .infinity)
                .frame(height: 34)
                .background(selected ? Color.white : Color.white.opacity(0.10), in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    // MARK: Add-on Sub-View

    private var addonPickerContent: some View {
        VStack(spacing: 0) {
            Text("Add-on")
                .font(.polar(20, weight: .bold))
                .foregroundStyle(.white)
                .padding(.top, 22)
                .padding(.bottom, 16)

            ScrollView(showsIndicators: false) {
                VStack(spacing: 6) {
                    addonOptionButton(label: "All add-ons", count: nil, selected: filter.addon == nil) {
                        filter.addon = nil
                        withAnimation(.easeOut(duration: 0.18)) { subView = .list }
                    }
                    ForEach(facets.addons) { item in
                        addonOptionButton(label: item.label, count: item.count, selected: filter.addon == item.key) {
                            filter.addon = filter.addon == item.key ? nil : item.key
                            withAnimation(.easeOut(duration: 0.18)) { subView = .list }
                        }
                    }
                }
                .padding(.top, 24)
                .padding(.bottom, 130)
            }
        }
    }

    private func addonOptionButton(label: String, count: Int?, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(label)
                    .font(.polar(selected ? 22 : 18, weight: selected ? .bold : .medium))
                    .foregroundStyle(selected ? .white : .white.opacity(0.58))
                if let count {
                    Text("\(count)")
                        .font(.polar(selected ? 14 : 13, weight: .medium).monospacedDigit())
                        .foregroundStyle(.white.opacity(selected ? 0.55 : 0.34))
                }
            }
            .padding(.vertical, 12)
            .padding(.horizontal, 24)
        }
        .buttonStyle(.plain)
    }

    // MARK: Filters Sub-View

    private var filtersPickerContent: some View {
        let f = facets
        return VStack(spacing: 0) {
            ZStack {
                VStack(spacing: 4) {
                    Text("Filters")
                        .font(.polar(20, weight: .bold))
                        .foregroundStyle(.white)
                    Text("\(filteredSources.count) matching source\(filteredSources.count == 1 ? "" : "s")")
                        .font(.polar(13, weight: .medium).monospacedDigit())
                        .foregroundStyle(.white.opacity(0.5))
                        .contentTransition(.numericText())
                }
                if activeSecondaryCount > 0 {
                    HStack {
                        Spacer()
                        Button("Reset") {
                            withAnimation(.easeOut(duration: 0.16)) {
                                let keepRes = filter.resolution
                                let keepAddon = filter.addon
                                filter = SourceFilterState()
                                filter.resolution = keepRes
                                filter.addon = keepAddon
                            }
                        }
                        .font(.polar(.subheadline, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.7))
                    }
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 20)
            .padding(.bottom, 16)

            ScrollView(showsIndicators: false) {
                VStack(alignment: .leading, spacing: 24) {
                    filterSection("Sort", options: SourceFilterState.Sort.allCases.map { ($0.rawValue, $0.rawValue, nil as Int?) }, isOn: { filter.sort.rawValue == $0 }) { key in
                        filter.sort = SourceFilterState.Sort(rawValue: key) ?? .best
                    }

                    if f.languages.count > 1 {
                        filterSection("Audio", options: [("", "Any", nil)] + f.languages.map { ($0.key, $0.label, $0.count) }, isOn: { ($0.isEmpty && filter.language == nil) || filter.language == $0 }) { key in
                            filter.language = key.isEmpty || filter.language == key ? nil : key
                        }
                    }

                    if f.origins.count > 1 {
                        filterSection("Source", options: [("", "Any", nil)] + f.origins.map { ($0.key, $0.label, $0.count) }, isOn: { ($0.isEmpty && filter.origin == nil) || filter.origin == $0 }) { key in
                            filter.origin = key.isEmpty || filter.origin == key ? nil : key
                        }
                    }

                    if f.maxGB > 2 {
                        let presets = SourceFilterState.sizePresets.filter { $0.low < f.maxGB }
                        filterSection("Size", options: [("", "Any size", nil)] + presets.map { ($0.label, $0.label, nil) }, isOn: { ($0.isEmpty && filter.size == nil) || filter.size?.label == $0 }) { key in
                            let preset = presets.first { $0.label == key }
                            filter.size = preset == nil || filter.size == preset ? nil : preset
                        }
                    }

                    if !f.tags.isEmpty {
                        filterSection("Features", options: f.tags.map { ($0.key, $0.label, filter.tags.contains($0.key) ? nil : $0.count) }, isOn: { filter.tags.contains($0) }) { key in
                            if filter.tags.contains(key) { filter.tags.remove(key) } else { filter.tags.insert(key) }
                        }
                    }

                    if allSources.contains(where: { $0.source.otherEpisode }) {
                        filterSection("Episode", options: [("exact", "This episode only", nil)], isOn: { _ in filter.exactEpisode }) { _ in
                            filter.exactEpisode.toggle()
                        }
                    }
                }
                .frame(maxWidth: 440, alignment: .leading)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 20)
                .padding(.top, 12)
                .padding(.bottom, 130)
            }
        }
    }

    /// A section of chips, folded behind "Show all" past eight (`FILTER_FOLD`), the chosen ones always shown.
    private func filterSection(
        _ label: String,
        options: [(key: String, label: String, count: Int?)],
        isOn: @escaping (String) -> Bool,
        pick: @escaping (String) -> Void
    ) -> some View {
        let fold = 8
        let expanded = expandedSections.contains(label)
        let shown = expanded || options.count <= fold + 1 ? options : options.enumerated().filter { $0.offset < fold || isOn($0.element.key) }.map(\.element)
        return VStack(alignment: .leading, spacing: 10) {
            sectionKicker(label)
            FlowLayout(spacing: 8) {
                ForEach(shown, id: \.key) { opt in
                    filterChip(opt.label, count: opt.count, active: isOn(opt.key)) {
                        withAnimation(.easeOut(duration: 0.16)) { pick(opt.key) }
                    }
                }
                if options.count > fold + 1 {
                    Button(expanded ? "Show less" : "Show all \(options.count)") {
                        withAnimation(.easeOut(duration: 0.2)) {
                            if expanded { expandedSections.remove(label) } else { expandedSections.insert(label) }
                        }
                    }
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(.white.opacity(0.6))
                    .frame(height: 34)
                }
            }
        }
    }

    private func filterChip(_ label: String, count: Int? = nil, active: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Text(label)
                if let count {
                    Text("\(count)")
                        .font(.polar(12, weight: .medium).monospacedDigit())
                        .foregroundStyle(active ? Color.black.opacity(0.55) : .white.opacity(0.42))
                }
            }
            .font(.polar(14, weight: active ? .bold : .semibold))
            .foregroundStyle(active ? .black : .white.opacity(count == 0 ? 0.4 : 0.8))
            .padding(.horizontal, 14)
            .frame(height: 34)
            .background(active ? Color.white : Color.white.opacity(0.10), in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    // MARK: Skeletons, Empty States & Helpers

    private var loadingSkeletons: some View {
        VStack(spacing: 0) {
            ForEach(0..<5, id: \.self) { i in
                HStack(spacing: 12) {
                    Circle()
                        .fill(Color.white.opacity(0.09))
                        .frame(width: 18, height: 18)
                    VStack(alignment: .leading, spacing: 7) {
                        Capsule()
                            .fill(Color.white.opacity(i == 0 ? 0.16 : 0.10))
                            .frame(width: i == 0 ? 170 : 130, height: i == 0 ? 16 : 14)
                        Capsule()
                            .fill(Color.white.opacity(0.06))
                            .frame(width: i == 0 ? 250 : 210, height: 11)
                    }
                    Spacer()
                    Capsule()
                        .fill(Color.white.opacity(0.08))
                        .frame(width: 46, height: 13)
                }
                .frame(minHeight: 62)
                .padding(.horizontal, 20)
            }
            Spacer()
        }
        .frame(maxWidth: 440)
        .padding(.top, 20)
    }

    private func emptyStateView(message: String, primaryTitle: String, primaryIcon: String, action: @escaping () -> Void) -> some View {
        VStack(spacing: 16) {
            Spacer()
            Text(message)
                .font(.polar(15))
                .foregroundStyle(.white.opacity(0.64))
                .multilineTextAlignment(.center)
                .frame(maxWidth: 280)

            Button(action: action) {
                Label(primaryTitle, systemImage: primaryIcon)
                    .font(.polar(15, weight: .semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
            }
            .buttonStyle(.plain)
            Spacer()
            Spacer()
        }
        .padding(.horizontal, 24)
    }

    private func sectionKicker(_ title: String) -> some View {
        Text(title.uppercased())
            .font(.polar(11, weight: .semibold))
            .tracking(0.9)
            .foregroundStyle(.white.opacity(0.42))
            .padding(.top, 18)
            .padding(.bottom, 6)
    }

    private var rowHairline: some View {
        Rectangle()
            .fill(Color.white.opacity(0.08))
            .frame(height: 0.75)
            .padding(.leading, 28)
    }

    private func select(_ source: Source) {
        if let onSelectSource {
            onSelectSource(source)
            dismiss()
        } else {
            activePlayback = PlaybackSessionRequest(
                card: request.card,
                videoId: request.videoId,
                subtitle: request.subtitle,
                season: request.season,
                episode: request.episode,
                episodeTitle: request.episodeTitle,
                source: source,
                resumeAt: request.resumeAt,
                episodes: request.episodes,
                isAnime: request.isAnime
            )
        }
    }

    private func startDownload(_ source: Source) {
        do {
            _ = try model.startDownload(source: source, request: request)
            downloadMessage = "Started download — check Library → Downloads."
        } catch {
            downloadMessage = error.localizedDescription
        }
    }

    private func loadSources() async {
        guard let client = model.client else { return }
        loading = true
        response = await client.sources(
            kind: request.card.kind,
            videoId: request.videoId,
            device: model.currentDeviceCapabilities(),
            runtimeSec: request.runtimeSec,
            connectionMbps: nil
        )
        loading = false
    }

    static func parseSizeLabel(_ source: Source) -> String? {
        let combined = "\(source.label) \(source.text)"
        let pattern = #"(\d+(?:\.\d+)?)\s*(GB|MB|GiB|MiB)"#
        guard let regex = try? NSRegularExpression(pattern: pattern, options: .caseInsensitive),
              let match = regex.firstMatch(in: combined, range: NSRange(combined.startIndex..., in: combined)),
              let range = Range(match.range, in: combined) else {
            return nil
        }
        return String(combined[range]).replacingOccurrences(of: "GiB", with: "GB").replacingOccurrences(of: "MiB", with: "MB")
    }

    static func parseSizeGB(_ source: Source) -> Double? {
        guard let label = parseSizeLabel(source) else { return nil }
        let upper = label.uppercased()
        let num = Double(upper.components(separatedBy: CharacterSet(charactersIn: "0123456789.").inverted).joined()) ?? 0
        if upper.contains("MB") { return num / 1024.0 }
        return num
    }
}

/// Cardless 3-column source row mirroring `.ph-src-row` in `sources-overlay.css`:
/// `[lead icon] [title + crisp outlined micro-badges + detail + match reason] [size + download]`.
private struct CardlessSourceRow: View {
    let item: ScoredSourceItem
    let featured: Bool
    let isCurrent: Bool
    let showDownload: Bool
    let onPick: () -> Void
    let onDownload: () -> Void

    /// The row's name (its resolution) and crisp micro-badges (`sourceBadges` in sources.ts), from what the
    /// core's ranker read off the source rather than guessed from its text.
    private var cleanTitleAndBadges: (title: String, badges: [(label: String, highlight: Bool, bad: Bool)]) {
        let q = item.quality
        let title: String = {
            switch q.resolution {
            case 2160: return "4K"
            case .some(let r): return "\(r)p"
            case .none: return item.source.label.isEmpty ? item.source.addon : item.source.label.components(separatedBy: " · ").first ?? item.source.label
            }
        }()
        let has = Set(SourceFilterState.tagsOf(q))
        var out: [(String, Bool, Bool)] = []
        if has.contains("dv") { out.append(("DV", true, false)) }
        if has.contains("hdr10+") { out.append(("HDR10+", true, false)) } else if !has.contains("dv") && has.contains("hdr") { out.append(("HDR", true, false)) }
        if has.contains("atmos") { out.append(("Atmos", false, false)) } else if has.contains("truehd") { out.append(("TrueHD", false, false)) } else if has.contains("dts:x") { out.append(("DTS:X", false, false)) } else if has.contains("dts-hd") { out.append(("DTS-HD", false, false)) }
        if has.contains("7.1") { out.append(("7.1", false, false)) } else if has.contains("5.1") { out.append(("5.1", false, false)) }
        if has.contains("av1") { out.append(("AV1", false, false)) } else if has.contains("hevc") { out.append(("HEVC", false, false)) }
        if has.contains("remux") { out.append(("Remux", false, false)) }
        if has.contains("imax") { out.append(("IMAX", false, false)) }
        if q.lowQualitySource { out.append(("CAM", false, true)) }
        return (title, Array(out.prefix(5)))
    }

    private var sizeText: String? {
        if let bytes = item.quality.sizeBytes, bytes > 0 {
            let gb = Double(bytes) / 1e9
            return gb >= 1 ? String(format: gb >= 10 ? "%.0f GB" : "%.1f GB", gb) : String(format: "%.0f MB", Double(bytes) / 1e6)
        }
        return SourcesOverlayView.parseSizeLabel(item.source)
    }

    var body: some View {
        let sizeText = self.sizeText
        let parsed = cleanTitleAndBadges
        let titleText = parsed.title
        let badges = parsed.badges
        let detailText: String = {
            var parts: [String] = []
            if isCurrent { parts.append("Playing") }
            if !item.source.addon.isEmpty {
                parts.append(item.source.addon)
            }
            let firstLine = item.source.text
                .components(separatedBy: .newlines)
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .first { !$0.isEmpty }
            if let firstLine, firstLine != item.source.addon { parts.append(firstLine) }
            if let origin = item.quality.source, !parts.contains(where: { $0.contains(origin) }) { parts.append(origin) }
            let langs = item.quality.languages.filter { $0 != "en" }
            if !langs.isEmpty { parts.append(langs.prefix(2).map(SourceFilterState.languageLabel).joined(separator: ", ")) }
            return parts.joined(separator: " · ")
        }()

        HStack(spacing: 10) {
            Button(action: onPick) {
                HStack(spacing: 10) {
                    // Lead icon column (18pt fixed)
                    Group {
                        if isCurrent {
                            Image(systemName: "checkmark")
                                .font(.polar(13, weight: .bold))
                                .foregroundStyle(.white)
                        } else if featured {
                            Image(systemName: "bolt.fill")
                                .font(.polar(13))
                                .foregroundStyle(.white)
                        } else {
                            Color.clear
                        }
                    }
                    .frame(width: 18)

                    // Center text + crisp outlined micro-badges
                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 6) {
                            Text(titleText)
                                .font(.polar(featured ? 17 : 16, weight: (featured || isCurrent) ? .bold : .semibold))
                                .tracking(-0.2)
                                .foregroundStyle(featured || isCurrent ? .white : .white.opacity(0.9))
                                .lineLimit(1)

                            ForEach(badges, id: \.label) { badge in
                                Text(badge.label)
                                    .font(.polar(10.5, weight: .semibold))
                                    .tracking(0.2)
                                    .foregroundStyle(
                                        badge.bad ? Color(red: 1, green: 0.42, blue: 0.37)
                                            : badge.highlight ? .white
                                            : .white.opacity(0.76)
                                    )
                                    .padding(.horizontal, 5)
                                    .frame(height: 18)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .strokeBorder(
                                                badge.bad ? Color(red: 1, green: 0.42, blue: 0.37).opacity(0.5)
                                                    : badge.highlight ? Color.white.opacity(0.38)
                                                    : Color.white.opacity(0.24),
                                                lineWidth: 0.9
                                            )
                                    )
                            }
                        }

                        if !detailText.isEmpty {
                            Text(detailText)
                                .font(.polar(13, weight: .medium))
                                .foregroundStyle(.white.opacity(featured ? 0.62 : 0.5))
                                .lineLimit(1)
                        }

                        if featured && !item.reasons.isEmpty {
                            Text(item.reasons.prefix(3).joined(separator: " · "))
                                .font(.polar(12, weight: .medium))
                                .foregroundStyle(.white.opacity(0.44))
                                .lineLimit(1)
                        }
                    }

                    Spacer(minLength: 4)

                    if let sizeText {
                        Text(sizeText)
                            .font(.polar(13.5, weight: .semibold).monospacedDigit())
                            .foregroundStyle(featured ? .white : .white.opacity(0.72))
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showDownload {
                Button(action: onDownload) {
                    Image(systemName: "arrow.down.to.line")
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(.white.opacity(0.62))
                        .frame(width: 32, height: 32)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Download Source")
            }
        }
        .padding(.vertical, featured ? 13 : 12)
    }
}
