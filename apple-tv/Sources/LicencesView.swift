import PolarKit
import SwiftUI

/// Account's link to the licences of the libraries in the app.
struct LicencesPage: Hashable, Sendable {}

/// Borderless dark cinema licences screen:
/// Displays bundled player licence files (`licenses/`, `BUNDLED.txt` first) and opens each
/// licence in a full-screen `TVPanel` reader.
struct LicencesView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private let player: [URL] = LicencesView.files(in: "licenses", first: "BUNDLED.txt")

    @State private var selectedFile: URL?
    @FocusState private var focusedFile: URL?

    private static let columnWidth: CGFloat = 1200
    private static let scrollInnerPadding: CGFloat = 20

    var body: some View {
        ZStack {
            TVTheme.canvas
                .ignoresSafeArea()

            VStack(alignment: .leading, spacing: 0) {
                topHeader

                ScrollView(.vertical, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(
                            PolarL10n.string(
                                "apple_player.tvLicencesPlayerSection",
                                defaultValue: "Player: libmpv and FFmpeg"
                            ).uppercased()
                        )
                        .font(TVTheme.eyebrowFont)
                        .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
                        .foregroundStyle(TVTheme.ink3)
                        .padding(.horizontal, 24)
                        .padding(.top, 6)
                        .padding(.bottom, 4)
                        .accessibilityAddTraits(.isHeader)

                        if player.isEmpty {
                            Text(
                                PolarL10n.string(
                                    "apple_player.tvLicencesNoneShort",
                                    defaultValue: "No bundled player licences."
                                )
                            )
                            .font(TVTheme.rowSubFont)
                            .foregroundStyle(TVTheme.ink3)
                            .padding(.horizontal, 24)
                            .padding(.vertical, 12)
                        } else {
                            ForEach(player, id: \.self) { file in
                                TVLicenceFileRow(
                                    title: file.deletingPathExtension().lastPathComponent,
                                    isFocused: focusedFile == file
                                ) {
                                    withAnimation(reduceMotion ? nil : TVTheme.panelIn) {
                                        selectedFile = file
                                    }
                                }
                                .focused($focusedFile, equals: file)
                            }
                        }

                        Text(
                            PolarL10n.string(
                                "apple_player.tvLicencesAppCoreSection",
                                defaultValue: "App Core"
                            ).uppercased()
                        )
                        .font(TVTheme.eyebrowFont)
                        .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
                        .foregroundStyle(TVTheme.ink3)
                        .padding(.horizontal, 24)
                        .padding(.top, 24)
                        .padding(.bottom, 4)
                        .accessibilityAddTraits(.isHeader)

                        HStack(spacing: 24) {
                            Text(
                                PolarL10n.string(
                                    "apple_player.tvLicencesAppCoreSection",
                                    defaultValue: "App Core"
                                )
                            )
                            .font(TVTheme.rowFont)
                            .foregroundStyle(TVTheme.ink2)

                            Spacer(minLength: 16)

                            Text(
                                PolarL10n.string(
                                    "apple_player.tvCoreEngineValue",
                                    defaultValue: "PolarKit & Rust Core"
                                )
                            )
                            .font(.polar(21, weight: .medium, relativeTo: .callout))
                            .foregroundStyle(TVTheme.ink3)
                        }
                        .padding(.horizontal, 24)
                        .padding(.vertical, 12)
                        .accessibilityElement(children: .combine)
                    }
                    .frame(width: Self.columnWidth, alignment: .leading)
                    .padding(.horizontal, Self.scrollInnerPadding)
                    .padding(.top, Self.scrollInnerPadding)
                    .frame(maxWidth: .infinity)
                }
                .contentMargins(.bottom, 64, for: .scrollContent)
                .scrollClipDisabled()
                .mask {
                    VStack(spacing: 0) {
                        LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                            .frame(height: 18)
                        Color.black
                        LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                            .frame(height: 24)
                    }
                }
                .focusSection()
            }
            .tvPanelBackdrop(isPresented: selectedFile != nil, reduceMotion: reduceMotion)

            if let file = selectedFile {
                TVPanel(onDismiss: {
                    closeReader(restoring: file)
                }) {
                    TVLicenceReaderPanel(file: file)
                }
                .transition(TVPanel<EmptyView>.transition(reduceMotion: reduceMotion))
                .zIndex(20)
            }
        }
        .ignoresSafeArea()
        .toolbar(.hidden, for: .navigationBar)
        .onAppear {
            if focusedFile == nil {
                focusedFile = player.first
            }
        }
        .onExitCommand(perform: selectedFile == nil ? { dismiss() } : nil)
    }

    private var topHeader: some View {
        HStack(alignment: .center, spacing: 16) {
            PolarFullLogo(height: 24, color: TVTheme.ink.opacity(0.90))
                .accessibilityHidden(true)

            Rectangle()
                .fill(Color.white.opacity(0.18))
                .frame(width: 1, height: 22)
                .accessibilityHidden(true)

            Text(L10n.Settings.title)
                .font(.polar(26, weight: .bold, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink)
                .lineLimit(1)

            Text("·")
                .font(.polar(24, weight: .medium, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink3)
                .accessibilityHidden(true)

            Text(PolarL10n.string("apple_player.tvLicences", defaultValue: "Licences"))
                .font(.polar(24, weight: .medium, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink2)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)

            Spacer(minLength: 0)
        }
        .padding(.horizontal, TVTheme.inset)
        .padding(.top, 52)
        .padding(.bottom, 16)
    }

    private func closeReader(restoring file: URL) {
        withAnimation(reduceMotion ? nil : TVTheme.panelOut) {
            selectedFile = nil
        }
        focusedFile = file
    }

    /// The files in one of the app's folders, `first` before the others.
    private static func files(in folder: String, first: String) -> [URL] {
        guard let url = Bundle.main.url(forResource: folder, withExtension: nil),
              let found = try? FileManager.default.contentsOfDirectory(at: url, includingPropertiesForKeys: nil)
        else { return [] }
        return found.sorted { (a: URL, b: URL) -> Bool in
            let aFirst: Bool = a.lastPathComponent == first
            let bFirst: Bool = b.lastPathComponent == first
            if aFirst != bFirst { return aFirst }
            return a.lastPathComponent.localizedStandardCompare(b.lastPathComponent) == .orderedAscending
        }
    }
}

private struct TVLicenceFileRow: View {
    let title: String
    let isFocused: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 24) {
                Text(title)
                    .font(TVTheme.rowFont)
                    .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                    .lineLimit(1)

                Spacer(minLength: 16)

                Image(systemName: "chevron.right")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle((isFocused ? TVTheme.focusInk : TVTheme.ink).opacity(0.5))
            }
        }
        .buttonStyle(
            TVRowButtonStyle(
                cornerRadius: 16,
                horizontalPadding: 24,
                verticalPadding: 14,
                minHeight: 62
            )
        )
    }
}

/// Full-screen borderless licence reader panel inside `TVPanel`.
/// Each paragraph is a borderless row so the remote scrolls cleanly through long notices.
private struct TVLicenceReaderPanel: View {
    let file: URL

    @FocusState private var focusedParagraph: Int?

    private static let columnWidth: CGFloat = 1240
    private static let scrollInnerPadding: CGFloat = 20

    private var paragraphs: [String] {
        let text = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
        let chunks = text
            .components(separatedBy: "\n\n")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        return chunks
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 6) {
                Text(
                    PolarL10n.string("apple_player.tvLicences", defaultValue: "Licences").uppercased()
                )
                .font(TVTheme.eyebrowFont)
                .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
                .foregroundStyle(TVTheme.ink3)

                Text(file.lastPathComponent)
                    .font(TVTheme.panelHeadingFont)
                    .tracking(-0.75)
                    .foregroundStyle(TVTheme.ink)
                    .lineLimit(1)
                    .accessibilityAddTraits(.isHeader)
            }
            .frame(width: Self.columnWidth, alignment: .leading)
            .padding(.horizontal, Self.scrollInnerPadding)
            .padding(.top, 64)
            .padding(.bottom, 16)
            .frame(maxWidth: .infinity)

            ScrollView(.vertical, showsIndicators: false) {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(Array(paragraphs.enumerated()), id: \.offset) { index, paragraph in
                        Button {} label: {
                            Text(paragraph)
                                .font(.system(size: 19, weight: .regular, design: .monospaced))
                                .foregroundStyle(focusedParagraph == index ? TVTheme.ink : TVTheme.ink2)
                                .lineSpacing(6)
                                .multilineTextAlignment(.leading)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .buttonStyle(
                            TVRowButtonStyle(
                                cornerRadius: 14,
                                horizontalPadding: 22,
                                verticalPadding: 12,
                                minHeight: nil,
                                unfocusedFill: .clear,
                                focusedFill: TVTheme.fillRest,
                                focusedInk: TVTheme.ink
                            )
                        )
                        .focused($focusedParagraph, equals: index)
                    }
                }
                .frame(width: Self.columnWidth, alignment: .leading)
                .padding(.horizontal, Self.scrollInnerPadding)
                .padding(.top, Self.scrollInnerPadding)
                .frame(maxWidth: .infinity)
            }
            .contentMargins(.bottom, 64, for: .scrollContent)
            .scrollClipDisabled()
            .mask {
                VStack(spacing: 0) {
                    LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                        .frame(height: 18)
                    Color.black
                    LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                        .frame(height: 24)
                }
            }
        }
        .onAppear {
            if focusedParagraph == nil, !paragraphs.isEmpty {
                focusedParagraph = 0
            }
        }
    }
}
