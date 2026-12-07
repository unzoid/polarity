import PolarKit
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Settings → Account: sync status, active profile management, passphrase sealing/unlock,
/// TV/device code approval, Copy Setup from local profiles, Library Export, and Sign Out.
struct AccountSettingsView: View {
    @Bindable var model: AppModel

    @State private var showingPassphraseSet = false
    @State private var showingPassphraseUnlock = false
    @State private var confirmingRemovePassphrase = false
    @State private var showingApproveTv = false
    @State private var showingSignOutDialog = false
    @State private var showingLocalSignIn = false
    @State private var showingLocalProfileSwitcher = false
    @State private var showingImportPicker = false
    @State private var dismissedPlainNotice = false
    @State private var copyFeedback: String?
    @State private var syncFeedback: String?
    @State private var importFeedback: String?
    @State private var actionError: String?

    private var hasAnySavedKeys: Bool {
        let s = model.secretsStatus
        return s.hasTmdbKey || s.hasMdblistKey || s.hasOmdbKey || s.hasSeekrKey
    }

    var body: some View {
        List {
            if !model.accountStatus.signedIn {
                signedOutSection
                backupExportSection
            } else {
                if model.accountStatus.secretsMode == .plain && hasAnySavedKeys && !dismissedPlainNotice {
                    unencryptedKeysNoticeSection
                }
                signedInHeaderSection
                profilesSection
                securitySection
                copySetupSection
                devicesSection
                backupExportSection
                signOutSection
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Account")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $showingPassphraseSet) {
            PassphraseSheet(mode: .set, model: model)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(isPresented: $showingPassphraseUnlock) {
            PassphraseSheet(mode: .unlock, model: model)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(isPresented: $showingApproveTv) {
            ApproveTvCodeSheet(model: model, initialCode: model.pendingTvCode)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(isPresented: $showingLocalProfileSwitcher) {
            ProfileSwitcherSheet(model: model)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .fullScreenCover(isPresented: $showingLocalSignIn) {
            SignInSheetView(model: model)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .confirmationDialog(
            "Remove Sync Passphrase?",
            isPresented: $confirmingRemovePassphrase,
            titleVisibility: .visible
        ) {
            Button("Send Keys Without Passphrase", role: .destructive) {
                Task {
                    do {
                        try await model.removePassphrase()
                    } catch {
                        actionError = error.localizedDescription
                    }
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Your API keys and add-on links will sync in plain account storage protected by row-level security, and your other devices will drop the passphrase.")
        }
        .confirmationDialog(
            "Sign Out of Polarity?",
            isPresented: $showingSignOutDialog,
            titleVisibility: .visible
        ) {
            Button("Sync & Sign Out", role: .destructive) {
                Task { await model.signOut(flushFirst: true) }
            }
            Button("Sign Out Without Syncing", role: .destructive) {
                Task { await model.signOut(flushFirst: false) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This device's signed-out library, add-ons, and settings will be restored. Other signed-in devices stay signed in.")
        }
        .onAppear {
            if model.pendingTvCode != nil, model.accountStatus.signedIn {
                showingApproveTv = true
            }
        }
        .onChange(of: model.pendingTvCode) { _, code in
            if code != nil, model.accountStatus.signedIn {
                showingApproveTv = true
            }
        }
        .fileImporter(
            isPresented: $showingImportPicker,
            allowedContentTypes: [.json],
            allowsMultipleSelection: false
        ) { result in
            handleLibraryImport(result)
        }
    }

    // MARK: - Signed Out

    private var signedOutSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 10) {
                Label("Sync Across Your Devices", systemImage: "icloud.and.arrow.up")
                    .font(.polar(.headline))
                Text("Sign in to sync your Watchlist, Continue Watching, profiles, settings, and encrypted API keys across iPhone, iPad, Apple TV, and Desktop.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.secondary)
                Button {
                    showingLocalSignIn = true
                } label: {
                    Text("Sign In or Create Account")
                        .frame(maxWidth: .infinity)
                        .fontWeight(.semibold)
                }
                .buttonStyle(PolarPrimaryPillButtonStyle())
                .padding(.top, 4)
            }
            .padding(.vertical, 6)
        } footer: {
            Text("Polarity stores only your library IDs, playback positions, profiles, and settings — never show artwork or titles.")
        }
    }

    // MARK: - Unencrypted Keys Notice

    private var unencryptedKeysNoticeSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 8) {
                Label("Keys Sync Without a Passphrase", systemImage: "exclamationmark.shield.fill")
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(.orange)
                Text("This profile has API keys that currently sync under standard account storage. Add a passphrase to encrypt them end-to-end before upload.")
                    .font(.polar(.caption))
                    .foregroundStyle(.secondary)
                HStack(spacing: 10) {
                    Button("Set a Passphrase") {
                        showingPassphraseSet = true
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())

                    Button("Dismiss") {
                        dismissedPlainNotice = true
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                .padding(.top, 2)
            }
            .padding(.vertical, 4)
        }
    }

    // MARK: - Signed In Sections

    private var signedInHeaderSection: some View {
        Section {
            HStack(spacing: 14) {
                if let profile = model.activeProfile {
                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 50, showBorder: true)
                } else {
                    Image(systemName: "person.crop.circle.fill")
                        .font(.polar(46))
                        .foregroundStyle(PolarColors.ink)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(model.activeProfile?.name ?? "No Profile Selected")
                        .font(.polar(.headline))
                    if let email = model.accountStatus.email, !email.isEmpty {
                        Text(email)
                            .font(.polar(.subheadline))
                            .foregroundStyle(.secondary)
                    }
                    syncStatusLine
                }
            }
            .padding(.vertical, 4)

            Button {
                Task { await runManualSync() }
            } label: {
                HStack {
                    Label("Sync Now", systemImage: "arrow.triangle.2.circlepath")
                    Spacer()
                    if model.isSyncing {
                        ProgressView()
                    }
                }
            }
            .disabled(model.isSyncing || !model.accountStatus.configured || model.activeProfile == nil)

            if let syncFeedback {
                Label(syncFeedback, systemImage: "checkmark.circle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(.green)
            }

            if let err = model.accountError ?? actionError {
                Label(err, systemImage: "exclamationmark.triangle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(.orange)
            }

            if let problem = model.accountStatus.settingsProblem {
                Label(
                    problem == "too_large"
                        ? "This profile's settings document is too large to sync. Remove unused add-ons to resume settings sync."
                        : "The account server has not enabled profile settings sync yet.",
                    systemImage: "info.circle"
                )
                .font(.polar(.caption))
                .foregroundStyle(.secondary)
            }

            if let summary = model.lastSyncSummary, !summary.warnings.isEmpty {
                ForEach(summary.warnings, id: \.self) { warning in
                    Label(warning, systemImage: "exclamationmark.circle")
                        .font(.polar(.caption))
                        .foregroundStyle(.orange)
                }
            }
        } header: {
            Text("Account & Sync")
        }
    }

    @ViewBuilder
    private var syncStatusLine: some View {
        if model.isSyncing {
            Text("Syncing…")
                .font(.polar(.caption))
                .foregroundStyle(PolarColors.inkSecondary)
        } else if let ms = model.accountStatus.lastSyncedAtMs {
            let date = Date(timeIntervalSince1970: Double(ms) / 1000.0)
            Text("Synced \(date, style: .relative) ago")
                .font(.polar(.caption))
                .foregroundStyle(.secondary)
        } else {
            Text("Ready to sync")
                .font(.polar(.caption))
                .foregroundStyle(.secondary)
        }
    }

    private var profilesSection: some View {
        Section("Profiles (\(model.accountStatus.profiles.count))") {
            Button {
                showingLocalProfileSwitcher = true
            } label: {
                LabeledContent {
                    Text(model.activeProfile?.name ?? "Choose")
                        .foregroundStyle(.secondary)
                } label: {
                    Label("Switch or Manage Profiles", systemImage: "person.2")
                }
            }
        }
    }

    private var securitySection: some View {
        Section {
            LabeledContent {
                Text(secretsModeLabel)
                    .foregroundStyle(secretsModeColor)
                    .fontWeight(.medium)
            } label: {
                Label("Sync Encryption", systemImage: secretsModeIcon)
            }

            LabeledContent {
                Text(deviceVaultLabel)
                    .foregroundStyle(.secondary)
            } label: {
                Label("On This Device", systemImage: "iphone.gen3")
            }

            if model.accountStatus.secretsMode == .locked {
                Button {
                    showingPassphraseUnlock = true
                } label: {
                    Label("Enter Passphrase to Unlock", systemImage: "key.fill")
                        .fontWeight(.semibold)
                }
            } else {
                Button {
                    showingPassphraseSet = true
                } label: {
                    Label(
                        model.accountStatus.secretsMode == .sealed
                            ? "Change Sync Passphrase"
                            : "Protect With a Passphrase",
                        systemImage: "lock.shield"
                    )
                }

                if model.accountStatus.secretsMode == .sealed {
                    Button(role: .destructive) {
                        confirmingRemovePassphrase = true
                    } label: {
                        Label("Remove Sync Passphrase", systemImage: "lock.open")
                    }
                }
            }
        } header: {
            Text("Keys & Add-on Encryption")
        } footer: {
            switch model.accountStatus.secretsMode {
            case .plain:
                Text("By default your API keys and add-on links sync under account row-level security. Add a passphrase to seal them end-to-end with PBKDF2-SHA-256 and AES-256-GCM before upload.")
            case .sealed:
                Text("Sealed end-to-end with your passphrase (stored only in this device's Keychain). The server cannot read your API keys or add-on links.")
            case .locked:
                Text("This profile's API keys and add-on links are sealed with a passphrase this device does not have yet. Enter it above to decrypt them.")
            }
        }
    }

    private var deviceVaultLabel: String {
        switch model.secretsPlace {
        case .keychain: "iOS Keychain"
        case .file: "App Storage"
        case .unreadable: "Unavailable"
        }
    }

    private var secretsModeLabel: String {
        switch model.accountStatus.secretsMode {
        case .plain: "Standard"
        case .sealed: "Sealed"
        case .locked: "Locked"
        }
    }

    private var secretsModeIcon: String {
        switch model.accountStatus.secretsMode {
        case .plain: "key"
        case .sealed: "lock.fill"
        case .locked: "lock.trianglebadge.exclamationmark"
        }
    }

    private var secretsModeColor: Color {
        switch model.accountStatus.secretsMode {
        case .plain: .secondary
        case .sealed: .green
        case .locked: .orange
        }
    }

    @ViewBuilder
    private var copySetupSection: some View {
        let sources = model.setupSources()
        if !sources.isEmpty {
            Section {
                ForEach(sources, id: \.spaceId) { src in
                    Button {
                        Task { await runCopySetup(from: src) }
                    } label: {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Copy from \(src.label)")
                                    .foregroundStyle(.primary)
                                Text("\(src.addonCount) add-ons · \(src.keyCount) API keys")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                            }
                            Spacer()
                            Image(systemName: "doc.on.doc")
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                }
                if let copyFeedback {
                    Text(copyFeedback)
                        .font(.polar(.caption))
                        .foregroundStyle(.green)
                }
            } header: {
                Text("Copy Setup")
            } footer: {
                Text("Adds keys and add-ons saved on this device to the active profile and syncs them.")
            }
        }
    }

    private var devicesSection: some View {
        Section("Other Devices") {
            Button {
                showingApproveTv = true
            } label: {
                Label("Sign In a TV or Device", systemImage: "appletv")
            }
        }
    }

    private var backupExportSection: some View {
        Section {
            LabeledContent(
                "Saved Data",
                value: "\(model.library.count) library · \(model.watchHistory.count) history · \(model.playlists.count) playlists"
            )
            ShareLink(
                item: exportLibraryJSON(),
                subject: Text("Polarity Library Export"),
                message: Text("Exported Polarity library, watch history, and playlists (no API keys or credentials included).")
            ) {
                Label("Export Library & History (JSON)", systemImage: "square.and.arrow.up")
            }

            Button {
                importFeedback = nil
                actionError = nil
                showingImportPicker = true
            } label: {
                Label("Import Polarity Backup (JSON)", systemImage: "square.and.arrow.down")
            }

            if let importFeedback {
                Label(importFeedback, systemImage: "checkmark.circle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(.green)
            }

            if !model.accountStatus.signedIn, let actionError {
                Label(actionError, systemImage: "exclamationmark.triangle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(.orange)
            }
        } header: {
            Text("Data & Backup")
        } footer: {
            Text("Exports and restores your saved titles, watch history, and playlists as JSON. API keys, tokens, add-on links, and account emails are never included.")
        }
    }

    private var signOutSection: some View {
        Section {
            Button(role: .destructive) {
                showingSignOutDialog = true
            } label: {
                HStack {
                    Spacer()
                    Text("Sign Out")
                        .fontWeight(.semibold)
                    Spacer()
                }
            }
        }
    }

    private func runManualSync() async {
        syncFeedback = nil
        actionError = nil
        await model.syncNow()
        if model.accountError == nil {
            syncFeedback = "Synced with your Polarity account."
        }
    }

    private func runCopySetup(from source: SetupSourceInfo) async {
        copyFeedback = nil
        actionError = nil
        do {
            let missing = try await model.copySetup(fromSpaceId: source.spaceId)
            if missing.isEmpty {
                copyFeedback = "Copied setup from \(source.label)."
            } else {
                copyFeedback = "Copied setup (\(missing.count) add-on link(s) could not be reached)."
            }
        } catch {
            actionError = error.localizedDescription
        }
    }

    /// Generates a clean, strictly non-secret JSON export of the user's library, watch history, and playlists.
    private func exportLibraryJSON() -> String {
        if let exported = try? model.exportLibraryJSON() {
            return exported
        }
        return "{}"
    }

    private func handleLibraryImport(_ result: Result<[URL], Error>) {
        actionError = nil
        importFeedback = nil
        switch result {
        case let .success(urls):
            guard let url = urls.first else { return }
            let accessed = url.startAccessingSecurityScopedResource()
            defer {
                if accessed { url.stopAccessingSecurityScopedResource() }
            }
            do {
                let raw = try String(contentsOf: url, encoding: .utf8)
                let summary = try model.importLibraryJSON(raw)
                importFeedback = "Imported \(summary.library) library, \(summary.progress) history, and \(summary.playlists) playlist\(summary.playlists == 1 ? "" : "s")."
            } catch {
                actionError = error.localizedDescription
            }
        case let .failure(error):
            actionError = error.localizedDescription
        }
    }
}

// MARK: - Passphrase Setup / Unlock Sheet

private struct PassphraseSheet: View {
    enum Mode {
        case set
        case unlock
    }

    private enum Field {
        case passphrase
        case confirm
    }

    let mode: Mode
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var passphrase = ""
    @State private var confirm = ""
    @State private var reveal = false
    @State private var busy = false
    @State private var errorMessage: String?
    @FocusState private var focused: Field?

    private var mismatch: Bool {
        mode == .set && !confirm.isEmpty && passphrase.trimmingCharacters(in: .whitespacesAndNewlines) != confirm.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack {
                        Group {
                            if reveal {
                                TextField(
                                    mode == .unlock ? "Enter your passphrase" : "Choose a passphrase",
                                    text: $passphrase
                                )
                            } else {
                                SecureField(
                                    mode == .unlock ? "Enter your passphrase" : "Choose a passphrase",
                                    text: $passphrase
                                )
                            }
                        }
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused, equals: .passphrase)
                        .submitLabel(mode == .set ? .next : .done)
                        .onSubmit {
                            if mode == .set {
                                focused = .confirm
                            } else if canSubmit && !busy {
                                Task { await submit() }
                            }
                        }

                        Button {
                            reveal.toggle()
                        } label: {
                            Image(systemName: reveal ? "eye.slash" : "eye")
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(reveal ? "Hide passphrase" : "Show passphrase")
                    }

                    if mode == .set {
                        Group {
                            if reveal {
                                TextField("Confirm passphrase", text: $confirm)
                            } else {
                                SecureField("Confirm passphrase", text: $confirm)
                            }
                        }
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused, equals: .confirm)
                        .submitLabel(.done)
                        .onSubmit {
                            if canSubmit && !busy {
                                Task { await submit() }
                            }
                        }
                    }

                    if mismatch {
                        Text("Passphrases do not match.")
                            .font(.polar(.caption))
                            .foregroundStyle(.orange)
                    }
                } header: {
                    Text(mode == .unlock ? "Unlock Sealed Keys" : "End-to-End Passphrase")
                } footer: {
                    Text(
                        mode == .unlock
                            ? "Your passphrase stays on this device in the iOS Keychain and is never sent to Polarity's server."
                            : "Remember this passphrase — Polarity cannot recover it if lost. Keys and add-ons are sealed with 600,000-round PBKDF2-SHA-256 and AES-256-GCM."
                    )
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                }

                Section {
                    Button {
                        Task { await submit() }
                    } label: {
                        HStack {
                            Spacer()
                            if busy {
                                ProgressView()
                            } else {
                                Text(mode == .unlock ? "Unlock & Sync" : "Save Passphrase & Seal")
                                    .fontWeight(.semibold)
                            }
                            Spacer()
                        }
                    }
                    .disabled(busy || !canSubmit)
                }
            }
            .polarGroupedList()
            .navigationTitle(mode == .unlock ? "Unlock Keys" : "Sync Passphrase")
            .scrollDismissesKeyboard(.interactively)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .onAppear {
                focused = .passphrase
            }
        }
    }

    private var canSubmit: Bool {
        let p = passphrase.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !p.isEmpty else { return false }
        if mode == .set {
            return p == confirm.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return true
    }

    private func submit() async {
        busy = true
        errorMessage = nil
        do {
            switch mode {
            case .set:
                try await model.setPassphrase(passphrase)
            case .unlock:
                _ = try await model.unlockPassphrase(passphrase)
            }
            dismiss()
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }
}

// MARK: - Approve TV / Device Sign-In Sheet

private struct ApproveTvCodeSheet: View {
    @Bindable var model: AppModel
    let initialCode: String?
    @Environment(\.dismiss) private var dismiss

    @State private var codeInput = ""
    @State private var deviceName: String?
    @State private var busy = false
    @State private var doneMessage: String?
    @State private var errorMessage: String?
    @FocusState private var codeFocused: Bool

    private var typedInvalidCode: Bool {
        let stripped = codeInput.filter { $0.isLetter || $0.isNumber }
        return stripped.count >= 8 && !isValidTvSignInCode(typed: codeInput)
    }

    var body: some View {
        NavigationStack {
            Form {
                if let doneMessage {
                    Section {
                        Label(doneMessage, systemImage: "checkmark.circle.fill")
                            .foregroundStyle(.green)
                    }
                } else if let deviceName {
                    Section {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("Sign in on \(deviceName)?")
                                .font(.polar(.headline))
                            Text("Code: \(formatTvSignInCode(typed: codeInput))")
                                .font(.system(.subheadline, design: .monospaced))
                                .foregroundStyle(.secondary)
                            Text("The device receives its own session; signing out there won't sign out this device. Only approve a device in front of you.")
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 4)

                        Button {
                            Task { await respond(approve: true) }
                        } label: {
                            HStack {
                                Spacer()
                                if busy { ProgressView() } else { Text("Approve Sign-In").fontWeight(.semibold) }
                                Spacer()
                            }
                        }
                        .disabled(busy)

                        Button(role: .destructive) {
                            Task { await respond(approve: false) }
                        } label: {
                            HStack {
                                Spacer()
                                Text("Decline")
                                Spacer()
                            }
                        }
                        .disabled(busy)
                    }
                } else {
                    Section {
                        HStack {
                            TextField("ABCD-EFGH", text: $codeInput)
                                .font(.system(.title3, design: .monospaced).weight(.semibold))
                                .textInputAutocapitalization(.characters)
                                .autocorrectionDisabled()
                                .focused($codeFocused)
                                .submitLabel(.continue)
                                .onSubmit {
                                    if isValidTvSignInCode(typed: codeInput) && !busy {
                                        Task { await lookup() }
                                    }
                                }
                                .onChange(of: codeInput) { _, newValue in
                                    errorMessage = nil
                                    let formatted = formatTvSignInCode(typed: newValue)
                                    if formatted != newValue {
                                        codeInput = formatted
                                    }
                                }

                            if codeInput.isEmpty {
                                Button("Paste") {
                                    if let pasted = UIPasteboard.general.string {
                                        codeInput = formatTvSignInCode(typed: pasted)
                                    }
                                }
                                .font(.polar(.caption, weight: .semibold))
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                            }
                        }

                        if typedInvalidCode {
                            Text("That doesn't look like a valid device code. Check it and try again.")
                                .font(.polar(.caption))
                                .foregroundStyle(.orange)
                        }

                        Button {
                            Task { await lookup() }
                        } label: {
                            HStack {
                                Spacer()
                                if busy { ProgressView() } else { Text("Continue").fontWeight(.semibold) }
                                Spacer()
                            }
                        }
                        .disabled(busy || !isValidTvSignInCode(typed: codeInput))
                    } header: {
                        Text("Enter the 8-Character Code Shown on Your TV")
                    }
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                }
            }
            .polarGroupedList()
            .navigationTitle("Sign In a TV")
            .scrollDismissesKeyboard(.interactively)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(doneMessage == nil ? "Cancel" : "Done") {
                        model.pendingTvCode = nil
                        dismiss()
                    }
                    .foregroundStyle(PolarColors.ink)
                }
            }
            .onAppear {
                if let initialCode, codeInput.isEmpty {
                    codeInput = formatTvSignInCode(typed: initialCode)
                    if isValidTvSignInCode(typed: codeInput) {
                        Task { await lookup() }
                        return
                    }
                }
                codeFocused = true
            }
        }
    }

    private func lookup() async {
        busy = true
        errorMessage = nil
        do {
            deviceName = try await model.lookUpTvCode(codeInput)
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func respond(approve: Bool) async {
        busy = true
        errorMessage = nil
        do {
            try await model.answerTvCode(codeInput, approve: approve)
            model.pendingTvCode = nil
            doneMessage = approve ? "Approved — the device will sign in within a few seconds." : "Sign-in request declined."
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }
}
