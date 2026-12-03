import PolarKit
import SwiftUI

/// Settings → Account: sync status, active profile management, passphrase sealing/unlock,
/// TV/device code approval, Copy Setup from local profiles, and Sign Out.
struct AccountSettingsView: View {
    @Bindable var model: AppModel

    @State private var showingPassphraseSet = false
    @State private var showingPassphraseUnlock = false
    @State private var confirmingRemovePassphrase = false
    @State private var showingApproveTv = false
    @State private var showingSignOutDialog = false
    @State private var copyFeedback: String?
    @State private var actionError: String?

    var body: some View {
        List {
            if !model.accountStatus.signedIn {
                signedOutSection
            } else {
                signedInHeaderSection
                profilesSection
                securitySection
                copySetupSection
                devicesSection
                signOutSection
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Account")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $showingPassphraseSet) {
            PassphraseSheet(mode: .set, model: model)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
        }
        .sheet(isPresented: $showingPassphraseUnlock) {
            PassphraseSheet(mode: .unlock, model: model)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
        }
        .sheet(isPresented: $showingApproveTv) {
            ApproveTvCodeSheet(model: model, initialCode: model.pendingTvCode)
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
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
                    model.showingSignIn = true
                } label: {
                    Text("Sign In or Create Account")
                        .frame(maxWidth: .infinity)
                        .fontWeight(.semibold)
                }
                .buttonStyle(.borderedProminent)
                .padding(.top, 4)
            }
            .padding(.vertical, 6)
        } footer: {
            Text("Polarity stores only your library IDs, playback positions, profiles, and settings — never show artwork or titles.")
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
                        .foregroundStyle(PolarColors.accent)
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
                Task { await model.syncNow() }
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

            if let err = model.accountError ?? actionError {
                Label(err, systemImage: "exclamationmark.triangle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(.orange)
            }

            if let problem = model.accountStatus.settingsProblem {
                Label(
                    problem == "too_large"
                        ? "This profile's settings document is too large to sync."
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
                .foregroundStyle(PolarColors.accent)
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
                model.showingProfileSwitcher = true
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
                Label("API Keys & Add-ons", systemImage: secretsModeIcon)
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
                                .foregroundStyle(PolarColors.accent)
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
}

// MARK: - Passphrase Setup / Unlock Sheet

private struct PassphraseSheet: View {
    enum Mode {
        case set
        case unlock
    }

    let mode: Mode
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var passphrase = ""
    @State private var confirm = ""
    @State private var busy = false
    @State private var errorMessage: String?

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    SecureField(
                        mode == .unlock ? "Enter your passphrase" : "Choose a passphrase",
                        text: $passphrase
                    )
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()

                    if mode == .set {
                        SecureField("Confirm passphrase", text: $confirm)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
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
            .navigationTitle(mode == .unlock ? "Unlock Keys" : "Sync Passphrase")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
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
                            Text("The device receives its own session; signing out there won't sign out this device.")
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
                        TextField("ABCD-EFGH", text: $codeInput)
                            .font(.system(.title3, design: .monospaced).weight(.semibold))
                            .textInputAutocapitalization(.characters)
                            .autocorrectionDisabled()
                            .onChange(of: codeInput) { _, newValue in
                                let formatted = formatTvSignInCode(typed: newValue)
                                if formatted != newValue {
                                    codeInput = formatted
                                }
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
            .navigationTitle("Sign In a TV")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(doneMessage == nil ? "Cancel" : "Done") {
                        model.pendingTvCode = nil
                        dismiss()
                    }
                }
            }
            .onAppear {
                if let initialCode, codeInput.isEmpty {
                    codeInput = formatTvSignInCode(typed: initialCode)
                    if isValidTvSignInCode(typed: codeInput) {
                        Task { await lookup() }
                    }
                }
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
