import PolarKit
import SwiftUI
import UIKit

// MARK: - Languages

/// The languages the settings offer, as ISO 639-1 codes the other apps also save (`PREFERRED_LANGUAGES`).
enum SettingsLanguages {
    static let preferred = [
        "en", "es", "fr", "de", "it", "pt", "pt-BR", "nl", "sv", "da", "no", "fi", "pl", "cs", "sk", "hu", "ro", "bg",
        "hr", "sr", "sl", "el", "tr", "ru", "uk", "ar", "he", "fa", "hi", "th", "vi", "id", "ms", "ja", "ko", "zh",
    ]

    static func name(_ code: String) -> String {
        Locale.current.localizedString(forIdentifier: code)?.capitalized(with: .current) ?? code
    }

    /// "Default"/"Off" first, then the languages (and the saved one, if it isn't listed).
    static func choices(current: String, none: String) -> [(String, String)] {
        let own = current == "same" || current == "original" ? "" : current
        let codes = !own.isEmpty && !preferred.contains(own) ? [own] + preferred : preferred
        return [("", none)] + codes.map { ($0, name($0)) }
    }
}

// MARK: - Playback Settings

struct PlaybackSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()

    private let seekSteps = [5, 10, 15, 30]
    private let speeds: [Double] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0]

    var body: some View {
        Form {
            Section("Up Next & Autoplay") {
                Toggle("Autoplay Next Episode", isOn: binding(\.autoplayNext))
                Stepper("Countdown: \(draft.autoplayCountdown)s", value: binding(\.autoplayCountdown), in: 3...30)
                Picker("Next Up Prompt", selection: binding(\.nextUpTiming)) {
                    Text("At Credits").tag("credits")
                    Text("End of Episode").tag("end")
                }
                Stepper(
                    draft.stillWatchingAfter == 0
                        ? "Still Watching: Off"
                        : "Still Watching: After \(draft.stillWatchingAfter) episodes",
                    value: binding(\.stillWatchingAfter),
                    in: 0...10
                )
            }

            Section("Skip & Resume") {
                Toggle("Auto-Skip Intros", isOn: binding(\.autoSkip))
                Toggle("Auto-Skip Recaps", isOn: binding(\.autoSkipRecaps))
                Toggle("Resume Where I Left Off", isOn: binding(\.resumePlayback))
                Stepper("Resume Rewind: \(draft.resumeRewind)s", value: binding(\.resumeRewind), in: 0...30, step: 5)
                Stepper("Mark Watched at \(draft.watchedThreshold)%", value: binding(\.watchedThreshold), in: 70...98, step: 2)
            }

            Section("Player Controls & Speed") {
                Picker("Double-Tap Seek", selection: binding(\.seekStep)) {
                    ForEach(seekSteps, id: \.self) { step in
                        Text("\(step) seconds").tag(step)
                    }
                }
                Stepper("Auto-Hide Controls: \(draft.controlsHideSecs)s", value: binding(\.controlsHideSecs), in: 2...10)
                Picker("Time Display", selection: binding(\.timeDisplay)) {
                    Text("Time Left").tag("remaining")
                    Text("Elapsed / Total").tag("elapsed")
                    Text("Ends At").tag("endsAt")
                }
                Toggle("Remember Playback Speed", isOn: binding(\.rememberSpeed))
                Picker("Default Speed", selection: binding(\.playbackSpeed)) {
                    ForEach(speeds, id: \.self) { sp in
                        Text(String(format: "%.2g×", sp)).tag(sp)
                    }
                }
            }
        }
        .navigationTitle("Playback")
        .onAppear { draft = model.settings }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Subtitles Settings

struct SubtitlesSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()

    private var fonts: [(String, String)] { SubtitleStyleOptions.fonts(current: draft.subtitleFont) }
    private let colors = SubtitleStyleOptions.colors
    private let outlineColors = SubtitleStyleOptions.outlineColors

    /// Audio's list: Default, Original language, then the languages.
    private var audioChoices: [(String, String)] {
        let all = SettingsLanguages.choices(current: draft.audioLanguage, none: "Default")
        return [all[0], ("original", "Original Language")] + all.dropFirst()
    }

    /// A colour list that also shows a saved colour it doesn't name.
    private func withCurrent(_ list: [(String, String)], _ current: String) -> [(String, String)] {
        list.contains { $0.0.caseInsensitiveCompare(current) == .orderedSame } ? list : list + [(current, current)]
    }

    var body: some View {
        Form {
            Section("Preferred Languages") {
                Picker("Default Audio", selection: binding(\.audioLanguage)) {
                    ForEach(audioChoices, id: \.0) { code, name in
                        Text(name).tag(code)
                    }
                }
                Picker("Default Subtitles", selection: binding(\.subtitleLanguage)) {
                    ForEach(SettingsLanguages.choices(current: draft.subtitleLanguage, none: "Off"), id: \.0) { code, name in
                        Text(name).tag(code)
                    }
                }
                Picker("Show Subtitles", selection: binding(\.subtitleMode)) {
                    Text("Always").tag("always")
                    Text("Only for Foreign Audio").tag("foreign")
                }
                .disabled(draft.subtitleLanguage.isEmpty)
            }

            Section {
                Stepper("Size: \(draft.subtitleSize)%", value: binding(\.subtitleSize), in: 60...180, step: 10)
                Stepper("Vertical Lift: \(draft.subtitleRaise)%", value: binding(\.subtitleRaise), in: 0...40, step: 5)
                Picker("Color", selection: binding(\.subtitleColor)) {
                    ForEach(withCurrent(colors, draft.subtitleColor), id: \.0) { hex, name in
                        Text(name).tag(hex)
                    }
                }
                Stepper("Text Opacity: \(draft.subtitleOpacity)%", value: binding(\.subtitleOpacity), in: 30...100, step: 10)
                Picker("Outline", selection: binding(\.subtitleOutline)) {
                    Text("None").tag("none")
                    Text("Thin").tag("thin")
                    Text("Medium").tag("medium")
                    Text("Thick").tag("thick")
                }
                if draft.subtitleOutline != "none" {
                    Picker("Outline Color", selection: binding(\.subtitleOutlineColor)) {
                        ForEach(withCurrent(outlineColors, draft.subtitleOutlineColor), id: \.0) { hex, name in
                            Text(name).tag(hex)
                        }
                    }
                }
                Stepper("Background Box: \(draft.subtitleBackground)%", value: binding(\.subtitleBackground), in: 0...100, step: 10)
                Picker("Font", selection: binding(\.subtitleFont)) {
                    ForEach(fonts, id: \.0) { font, label in
                        Text(label).tag(font)
                    }
                }
                Toggle("Keep Styled Subtitles' Own Font", isOn: binding(\.subtitleFontFromSubtitles))
            } header: {
                Text("Appearance")
            } footer: {
                Text("The font applies to plain subtitles, and to styled (ASS/SSA) ones when they don't keep their own. OpenDyslexic is licensed under the SIL Open Font License 1.1 (see About & Credits).")
            }
        }
        .navigationTitle("Subtitles")
        .onAppear { draft = model.settings }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Sources Settings

struct SourcesSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()

    var body: some View {
        Form {
            Section("Selection & Ranking") {
                Toggle("Auto-Pick Best Match Source", isOn: binding(\.autoPickSource))
                Picker("Sort Sources By", selection: binding(\.sourceSort)) {
                    Text("Best Match").tag("best")
                    Text("Highest Quality").tag("quality")
                    Text("Largest File").tag("sizeDesc")
                    Text("Smallest File").tag("sizeAsc")
                }
                Toggle("Prefer This Device's Screen Resolution", isOn: binding(\.preferScreenResolution))
            }

            Section("Quality & Size Guardrails") {
                Picker("Max Resolution", selection: binding(\.maxResolution)) {
                    Text("No Limit (4K+)").tag(0)
                    Text("2160p (4K)").tag(2160)
                    Text("1080p (Full HD)").tag(1080)
                    Text("720p (HD)").tag(720)
                }
                Stepper(
                    draft.maxMovieSizeGb == 0 ? "Max Movie Size: No Limit" : String(format: "Max Movie Size: %.0f GB", draft.maxMovieSizeGb),
                    value: binding(\.maxMovieSizeGb),
                    in: 0...100,
                    step: 5
                )
                Stepper(
                    draft.maxEpisodeSizeGb == 0 ? "Max Episode Size: No Limit" : String(format: "Max Episode Size: %.0f GB", draft.maxEpisodeSizeGb),
                    value: binding(\.maxEpisodeSizeGb),
                    in: 0...40,
                    step: 2
                )
                Toggle("Hide CAM / Telesync Releases", isOn: binding(\.hideCam))
            }

            Section {
                Toggle("Filters Hide Other Sources", isOn: binding(\.sourceFiltersHide))
            } footer: {
                Text("When off, the filters in the source list sort matching sources first instead of hiding the rest.")
            }

            Section {
                TextField("e.g. 3D, sample, hardcoded", text: binding(\.excludeKeywords))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
            } header: {
                Text("Exclude Keywords")
            } footer: {
                Text("Comma-separated words to demote or hide when ranking stream results.")
            }
        }
        .navigationTitle("Sources")
        .onAppear { draft = model.settings }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Anime Settings

struct AnimeSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()

    /// Audio: Same as other titles, Original language, the usual anime languages, Default, then the rest.
    private var audioChoices: [(String, String)] {
        let pinned = ["ja", "en", "zh", "ko"]
        let all = SettingsLanguages.choices(current: draft.animeAudioLanguage, none: "Default")
        return [("same", "Same as Other Titles"), ("original", "Original Language")]
            + pinned.map { ($0, SettingsLanguages.name($0)) }
            + [all[0]]
            + all.dropFirst().filter { !pinned.contains($0.0) }
    }

    private var subtitleChoices: [(String, String)] {
        [("same", "Same as Other Titles")] + SettingsLanguages.choices(current: draft.animeSubtitleLanguage, none: "Off")
    }

    var body: some View {
        Form {
            Section("Anime Audio & Subtitles") {
                Picker("Anime Audio", selection: binding(\.animeAudioLanguage)) {
                    ForEach(audioChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }
                Picker("Anime Subtitles", selection: binding(\.animeSubtitleLanguage)) {
                    ForEach(subtitleChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }
            }

            Section {
                EmptyView()
            } header: {
                Text("Discovery")
            } footer: {
                Text("Anime Hub uses AniList, Fribb/anime-lists, Jikan, and AniSkip for franchise grouping, filler/recap badges, and OP/ED skip markers.")
            }
        }
        .navigationTitle("Anime")
        .onAppear { draft = model.settings }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Services & API Keys Settings

struct ServicesSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()
    @State private var tmdbKey = ""
    @State private var mdblistKey = ""
    @State private var omdbKey = ""
    @State private var seekrKey = ""
    @State private var savedNotice = false

    private let languages = ["en-US", "en-GB", "fr-FR", "de-DE", "es-ES", "it-IT", "pt-BR", "ja-JP", "ko-KR"]

    var body: some View {
        Form {
            Section {
                Toggle("Enable TMDB Index", isOn: binding(\.tmdbEnabled))
                SecureField("TMDB API Key (optional)", text: $tmdbKey)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                Picker("Metadata Language", selection: binding(\.language)) {
                    ForEach(languages, id: \.self) { lang in
                        Text(lang).tag(lang)
                    }
                }
            } header: {
                Text("TMDB (Active: \(model.indexSource))")
            } footer: {
                Text("API keys are stored securely in the iOS Keychain vault and never written in plaintext.")
            }

            Section("Ratings & Seek Previews Keys") {
                SecureField("MDBList API Key (optional)", text: $mdblistKey)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                SecureField("OMDb API Key (optional)", text: $omdbKey)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                SecureField("Seekr API Key (optional)", text: $seekrKey)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()

                Button("Save API Keys to Keychain") {
                    var overrides: [String: String?] = [:]
                    if !tmdbKey.isEmpty { overrides["tmdbKey"] = tmdbKey }
                    if !mdblistKey.isEmpty { overrides["mdblistKey"] = mdblistKey }
                    if !omdbKey.isEmpty { overrides["omdbKey"] = omdbKey }
                    if !seekrKey.isEmpty { overrides["seekrKey"] = seekrKey }
                    model.saveSettings(draft, secretOverrides: overrides)
                    tmdbKey = ""
                    mdblistKey = ""
                    omdbKey = ""
                    seekrKey = ""
                    savedNotice = true
                }
                .fontWeight(.semibold)
            }

            if savedNotice {
                Section {
                    Label("API keys saved to Keychain — active index: \(model.indexSource)", systemImage: "checkmark.circle.fill")
                        .foregroundStyle(.green)
                }
            }

            Section("Ratings Display") {
                Toggle("Show Title Ratings", isOn: binding(\.ratingsEnabled))
                Toggle("Show Ratings on Hero Banners", isOn: binding(\.ratingsOnHero))
                if draft.ratingsEnabled {
                    Toggle("IMDb", isOn: binding(\.ratingsImdb))
                    Toggle("TMDB", isOn: binding(\.ratingsTmdb))
                    Toggle("Rotten Tomatoes", isOn: binding(\.ratingsRottenTomatoes))
                    Toggle("Metacritic", isOn: binding(\.ratingsMetacritic))
                    Toggle("Trakt", isOn: binding(\.ratingsTrakt))
                    Toggle("Letterboxd", isOn: binding(\.ratingsLetterboxd))
                    Toggle("Audience Score", isOn: binding(\.ratingsAudience))
                    Toggle("MyAnimeList", isOn: binding(\.ratingsMal))
                }
            }
        }
        .navigationTitle("Services & Keys")
        .onAppear { draft = model.settings }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Appearance Settings

struct AppearanceSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()

    private let accents: [(String, String)] = [
        ("#7C6BFF", "Violet"),
        ("#0A84FF", "Blue"),
        ("#30D158", "Emerald"),
        ("#FF9F0A", "Amber"),
        ("#FF375F", "Rose"),
        ("#64D2FF", "Cyan"),
    ]

    var body: some View {
        Form {
            Section("Theme & Accent") {
                Picker("Appearance", selection: binding(\.colorScheme)) {
                    Text("Dark").tag("dark")
                    Text("Light").tag("light")
                    Text("System").tag("system")
                }
                .pickerStyle(.segmented)

                HStack(spacing: 12) {
                    ForEach(accents, id: \.0) { hex, name in
                        let selected = draft.accentColor.caseInsensitiveCompare(hex) == .orderedSame
                        Button {
                            draft.accentColor = hex
                            model.saveSettings(draft)
                        } label: {
                            Circle()
                                .fill(Color(polarHex: hex))
                                .frame(width: 30, height: 30)
                                .overlay(
                                    Circle()
                                        .strokeBorder(Color.white, lineWidth: selected ? 2.5 : 0)
                                )
                                .accessibilityLabel(name)
                                .accessibilityAddTraits(selected ? .isSelected : [])
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.vertical, 4)
            }

            Section("Cards & Layout") {
                Picker("Poster Card Size", selection: binding(\.cardSize)) {
                    Text("Compact").tag("small")
                    Text("Standard").tag("medium")
                    Text("Large").tag("large")
                }
                Picker("Episode Layout", selection: binding(\.episodeLayout)) {
                    Text("Row").tag("row")
                    Text("List").tag("list")
                    Text("Grid (Long Seasons)").tag("grid")
                }
                Toggle("Show Card Titles", isOn: binding(\.showCardTitles))
                Toggle("Show Card Years & Details", isOn: binding(\.showCardDetails))
                Toggle("Show Card Ratings", isOn: binding(\.showCardRatings))
                Toggle("Color-Code Rating Badges", isOn: binding(\.ratingColors))
            }

            Section("Accessibility") {
                Picker("Reduce Motion", selection: binding(\.reduceMotion)) {
                    Text("Follow iOS Setting").tag("system")
                    Text("Always Reduce").tag("on")
                    Text("Full Motion").tag("off")
                }
            }
        }
        .navigationTitle("Appearance")
        .onAppear { draft = model.settings }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Browsing Settings

struct BrowsingSettingsView: View {
    @Bindable var model: AppModel
    @State private var draft = PolarSettingsDocument()

    var body: some View {
        Form {
            Section("Home & Navigation") {
                Picker("Start Page", selection: binding(\.startPage)) {
                    Text("Home").tag("home")
                    Text("Movies").tag("movies")
                    Text("Shows").tag("series")
                    Text("Anime").tag("anime")
                    Text("Library").tag("library")
                    if draft.startPage == "discover" { Text("Discover").tag("discover") }
                }
                Toggle("Show Continue Watching", isOn: binding(\.showContinueWatching))
                Toggle("Hero Banner Autoplay", isOn: binding(\.heroAutoplay))
                Toggle("Show Release Calendar", isOn: binding(\.showCalendar))
            }

            Section("Spoiler Protection") {
                Toggle("Blur / Hide Episode Thumbnails", isOn: binding(\.hideEpisodeThumbs))
                Toggle("Hide Episode Descriptions", isOn: binding(\.hideEpisodeDescriptions))
            }
        }
        .navigationTitle("Browsing")
        .onAppear { draft = model.settings }
    }

    private func binding<T>(_ keyPath: WritableKeyPath<PolarSettingsDocument, T>) -> Binding<T> {
        Binding(
            get: { draft[keyPath: keyPath] },
            set: { newValue in
                draft[keyPath: keyPath] = newValue
                model.saveSettings(draft)
            }
        )
    }
}

// MARK: - Advanced Settings (Cache Clearing & Redacted Log Export)

struct AdvancedSettingsView: View {
    @Bindable var model: AppModel
    @State private var diagnostics = SmokeDiagnostics()
    @State private var cacheBytes: UInt64 = 0
    @State private var clearing = false
    @State private var notice: String?

    var body: some View {
        List {
            if let notice {
                Section {
                    Label(notice, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            }

            Section {
                LabeledContent(
                    "Cached Metadata & Artwork",
                    value: ByteCountFormatter.string(fromByteCount: Int64(cacheBytes), countStyle: .file)
                )
                Button(role: .destructive) {
                    Task { await clearCache() }
                } label: {
                    HStack {
                        Label("Clear Cache", systemImage: "trash")
                        Spacer()
                        if clearing { ProgressView() }
                    }
                }
                .disabled(clearing)
            } header: {
                Text("Cache")
            } footer: {
                Text("Clears temporary artwork and catalog caches. Your library, watch progress, accounts, and offline downloads are never removed.")
            }

            Section {
                Button {
                    UIPasteboard.general.string = model.redactedSupportDetails()
                    notice = "Redacted diagnostics copied to clipboard."
                } label: {
                    Label("Copy Redacted Support Details", systemImage: "doc.on.doc")
                }

                ShareLink(item: model.redactedSupportDetails()) {
                    Label("Export Redacted Diagnostics", systemImage: "square.and.arrow.up")
                }

                NavigationLink(destination: SmokeView(diagnostics: diagnostics)) {
                    Label("Core & Player Diagnostics", systemImage: "cpu")
                }
            } header: {
                Text("Diagnostics")
            } footer: {
                Text("Exported details are strictly redacted: API keys, tokens, add-on URLs, emails, and file paths are never included.")
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Advanced")
        .onAppear { cacheBytes = model.cacheSizeBytes() }
    }

    private func clearCache() async {
        clearing = true
        let freed = await model.clearAllCaches()
        cacheBytes = model.cacheSizeBytes()
        let formatted = ByteCountFormatter.string(fromByteCount: Int64(freed), countStyle: .file)
        notice = "Cleared cache (\(formatted) reclaimed)."
        clearing = false
    }
}

// MARK: - About & Credits (Licensing per docs/licensing.md)

struct BundledLicenseDocument: Identifiable, Hashable {
    let id: String
    let title: String
    let content: String
}

struct AboutCreditsView: View {
    private let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.22.0"
    private let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
    @State private var bundledLicenses: [BundledLicenseDocument] = []
    @State private var selectedLicense: BundledLicenseDocument?

    private let dataCredits: [(name: String, url: String?, use: String)] = [
        ("TMDB", "https://www.themoviedb.org", "Catalogs, search, details, episodes, images, and trailers with your TMDB key. This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB."),
        ("Cinemeta (Stremio)", "https://www.stremio.com", "Catalogs and details without a TMDB key, and artwork."),
        ("IMDb", "https://www.imdb.com", "Title IDs, trailers, and cast photos."),
        ("AniList", "https://anilist.co", "Anime catalogs, details, and seasons."),
        ("Fribb/anime-lists & ani.zip", "https://github.com/Fribb/anime-lists", "Cross-service anime ID mapping and episode metadata."),
        ("TheTVDB", "https://thetvdb.com", "Anime episode titles, stills, and artwork via ani.zip."),
        ("MyAnimeList & Jikan", "https://myanimelist.net", "Anime lists (when linked) and filler/recap metadata."),
        ("Trakt", "https://trakt.tv", "History, watchlist, scrobbling, and ratings when linked. Polarity is not endorsed or certified by Trakt."),
        ("Simkl", "https://simkl.com", "Lists, history, scrobbling, and ratings when linked. The Simkl mark is a trademark of Simkl, shown unchanged from the file its API rules provide (api.simkl.org/api-rules); Polarity is not endorsed by Simkl."),
        ("Anime Filler List", "https://www.animefillerlist.com", "Filler episodes when Jikan has none."),
        ("AniSkip & IntroDB", "https://introdb.app", "Opening, ending, intro, recap, and credits skip timestamps."),
        ("MDBList & OMDb", "https://mdblist.com", "Multi-source ratings and awards with your API keys."),
        ("Seekr", "https://seekr.tv", "Seek preview thumbnails with your Seekr key."),
        ("OpenSubtitles", "https://www.opensubtitles.com", "Public subtitle search."),
        ("Wikidata & static-retrieval-mrl-en-v1", "https://www.wikidata.org", "CC0 title metadata and Apache-2.0 embeddings powering local offline natural-language search."),
    ]

    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Polarity for iOS & iPadOS")
                        .font(.polar(.title3, weight: .bold))
                    Text("Version \(version) (\(build))")
                        .font(.polar(.subheadline))
                        .foregroundStyle(.secondary)
                    Text("Polarity is a media player and library for content you are entitled to watch. It ships no third-party stream add-ons and hosts no media.")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                        .padding(.top, 2)
                }
                .padding(.vertical, 4)
            }

            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Polarity — MIT License")
                        .font(.polar(.subheadline, weight: .semibold))
                    Text("UniFFI Rust/Swift Bindings — Mozilla Public License 2.0 (MPL-2.0)")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                    Text("OpenDyslexic Subtitle Font — SIL Open Font License 1.1 (OFL-1.1)")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                    Text("libmpv, FFmpeg, libplacebo & FriBidi — GNU LGPLv2.1 or later (linked dynamically as separate frameworks so each may be relinked from the published source archive Sources-Polarity-\(version)-iOS-mpv.tar.xz). Static permissive components: dav1d (BSD-2-Clause), libass (ISC), FreeType (FTL), HarfBuzz (MIT).")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                }
                .padding(.vertical, 4)

                if bundledLicenses.isEmpty {
                    Text("No bundled libmpv framework licence files detected in this fallback build (AVPlayer mode).")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(bundledLicenses) { doc in
                        Button {
                            selectedLicense = doc
                        } label: {
                            HStack {
                                Label(doc.title, systemImage: "doc.text")
                                    .font(.polar(.subheadline))
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.tertiary)
                            }
                        }
                        .foregroundStyle(.primary)
                    }
                }
            } header: {
                Text("Open-Source Licenses & LGPL Notice")
            }

            Section("Data Sources & Third-Party Credits") {
                ForEach(dataCredits, id: \.name) { credit in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack {
                            Text(credit.name)
                                .font(.polar(.subheadline, weight: .semibold))
                            Spacer()
                            if let urlStr = credit.url, let url = URL(string: urlStr) {
                                Link("Site", destination: url)
                                    .font(.polar(.caption))
                            }
                        }
                        Text(credit.use)
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 2)
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("About & Credits")
        .onAppear { loadBundledMpvLicenses() }
        .sheet(item: $selectedLicense) { doc in
            NavigationStack {
                ScrollView {
                    Text(doc.content)
                        .font(.system(.caption, design: .monospaced))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding()
                }
                .navigationTitle(doc.title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Done") { selectedLicense = nil }
                    }
                }
            }
            .preferredColorScheme(.dark)
        }
    }

    private func loadBundledMpvLicenses() {
        guard bundledLicenses.isEmpty else { return }
        guard let dir = Bundle.main.resourceURL?.appendingPathComponent("licenses/mpv", isDirectory: true) else {
            return
        }
        let fm = FileManager.default
        guard let files = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) else {
            return
        }
        bundledLicenses = files
            .filter { !$0.hasDirectoryPath }
            .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
            .compactMap { url in
                guard let content = try? String(contentsOf: url, encoding: .utf8) else { return nil }
                return BundledLicenseDocument(id: url.lastPathComponent, title: url.lastPathComponent, content: content)
            }
    }
}
