import PolarKit
import SwiftUI

/// Signing in: a code to approve on a phone or computer, in Settings → Account → Sign in a TV.
struct SignInView: View {
    @EnvironmentObject private var account: Account

    var body: some View {
        VStack(spacing: 40) {
            Text(PolarL10n.string("apple_player.tvSignInTitle", defaultValue: "Sign in to Polarity")).font(.title2).bold()
            switch account.state {
            case let .waiting(code, expires):
                Text(
                    PolarL10n.string(
                        "apple_player.tvSignInCodeInstructions",
                        defaultValue: "On your phone or computer, open Polarity, go to Settings → Account → Sign in a TV, and enter this code:"
                    )
                )
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 1100)
                Text(code)
                    .font(.system(size: 96, weight: .bold, design: .monospaced))
                    .environment(\.layoutDirection, .leftToRight)
                    .accessibilityLabel(code.map(String.init).joined(separator: " "))
                Text(
                    PolarL10n.format(
                        "apple_player.tvCodeWorksUntil",
                        defaultValue: "The code works until %1$@.",
                        expires.formatted(Date.FormatStyle(date: .omitted, time: .shortened, locale: PolarL10n.shared.locale))
                    )
                )
                    .foregroundStyle(.secondary)
                Button(PolarL10n.string("apple_player.tvGetNewCode", defaultValue: "Get a New Code")) { account.signIn() }
            case .requesting:
                ProgressView()
                Text(PolarL10n.string("apple_player.tvGettingCode", defaultValue: "Getting a code…")).foregroundStyle(.secondary)
            default:
                Text(
                    PolarL10n.string(
                        "apple_player.tvAccountBenefits",
                        defaultValue: "Your account brings your library, watch history, add-ons, and keys to this Apple TV."
                    )
                )
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 1100)
                if case let .signedOut(problem?) = account.state {
                    Text(problem).foregroundStyle(.orange).multilineTextAlignment(.center).frame(maxWidth: 1100)
                }
                Button(PolarL10n.string("apple_player.tvSignInWithCode", defaultValue: "Sign In with a Code")) { account.signIn() }
            }
            Button(PolarL10n.string("apple_player.notNow", defaultValue: "Not Now")) { account.skip() }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
        }
        .padding(.vertical, 24)
        .focusSection()
    }
}

private struct PinTarget: Identifiable {
    let profile: AccountProfile
    var id: String { profile.id }
}

/// Who's watching: one card per profile using PolarKit's shared avatar palette.
struct ProfilesView: View {
    let profiles: [AccountProfile]
    @EnvironmentObject private var account: Account
    @State private var pinTarget: PinTarget?

    var body: some View {
        VStack(spacing: 48) {
            Text(L10n.Profile.whoIsWatching).font(.title2).bold()
            if let notice = account.notice {
                Text(notice)
                    .font(.callout)
                    .foregroundStyle(.orange)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 1100)
            }
            ScrollView(.horizontal) {
                HStack(spacing: 60) {
                    ForEach(profiles, id: \.id) { profile in
                        Button {
                            if profile.hasPin {
                                pinTarget = PinTarget(profile: profile)
                            } else {
                                Task { await account.choose(profile) }
                            }
                        } label: {
                            VStack(spacing: 20) {
                                ZStack(alignment: .bottomTrailing) {
                                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 200)
                                    if profile.hasPin {
                                        Image(systemName: "lock.circle.fill")
                                            .font(.title2)
                                            .foregroundStyle(.white, .orange)
                                    }
                                }
                                Text(profile.name).font(.headline).lineLimit(1).frame(maxWidth: 260)
                                if let limit = profile.viewingLimit {
                                    Text(
                                        limit == 10 && profile.hideUnrated
                                            ? PolarL10n.string("apple_player.tvKidsRating10Plus", defaultValue: "Kids · 10+")
                                            : PolarL10n.format("apple_player.tvAgesPlus", defaultValue: "Ages %1$lld+", Int64(limit))
                                    )
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                            }
                            .padding(20)
                        }
                        .buttonStyle(.card)
                        .disabled(account.busy)
                    }
                }
                .padding(.horizontal, 60)
                .padding(.vertical, 40)
            }
            .scrollClipDisabled()
            .focusSection()
            if account.busy {
                ProgressView()
            } else if account.canCancelProfileChoice {
                Button(L10n.Common.cancel) { account.cancelProfileChoice() }
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 24)
        .onExitCommand(perform: account.canCancelProfileChoice ? { account.cancelProfileChoice() } : nil)
        .sheet(item: $pinTarget) { target in
            ProfilePinSheet(profile: target.profile) { verifiedPin in
                pinTarget = nil
                Task { await account.choose(target.profile, pin: verifiedPin) }
            }
        }
    }
}

/// 4-digit PIN entry sheet for locked profiles on Apple TV.
private struct ProfilePinSheet: View {
    let profile: AccountProfile
    let onVerified: (String) -> Void

    @EnvironmentObject private var account: Account
    @Environment(\.dismiss) private var dismiss
    @State private var digits = ""
    @State private var verifying = false
    @State private var errorMessage: String?
    @State private var verifyTask: Task<Void, Never>?

    private let rows: [[String]] = [
        ["1", "2", "3"],
        ["4", "5", "6"],
        ["7", "8", "9"],
        ["cancel", "0", "delete"],
    ]

    var body: some View {
        VStack(spacing: 32) {
            VStack(spacing: 16) {
                ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 96, showBorder: true)
                Text(L10n.Profile.Pin.enter(name: profile.name)).font(.title2).bold()
                Text(PolarL10n.string("apple_player.tvPinLockedSubtitle", defaultValue: "This profile is locked with a 4-digit PIN."))
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 24) {
                ForEach(0..<4, id: \.self) { index in
                    let filled = index < digits.count
                    Circle()
                        .fill(filled ? Color.primary : Color.secondary.opacity(0.25))
                        .frame(width: 24, height: 24)
                        .overlay {
                            Circle().stroke(errorMessage != nil ? Color.orange : Color.secondary.opacity(0.6), lineWidth: 2)
                        }
                }
            }
            .environment(\.layoutDirection, .leftToRight)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(
                PolarL10n.format("apple_player.tvPinDigitsEntered", defaultValue: "%1$lld of 4 digits entered", Int64(digits.count))
            )

            if verifying {
                ProgressView()
            } else if let errorMessage {
                Text(errorMessage).foregroundStyle(.orange)
            } else {
                Text(" ")
            }

            VStack(spacing: 20) {
                ForEach(rows, id: \.self) { row in
                    HStack(spacing: 24) {
                        ForEach(row, id: \.self) { key in
                            keypadButton(for: key)
                        }
                    }
                }
            }
            .environment(\.layoutDirection, .leftToRight)
            .disabled(verifying || account.busy)
            .focusSection()
        }
        .padding(48)
        .onDisappear { verifyTask?.cancel() }
    }

    @ViewBuilder
    private func keypadButton(for key: String) -> some View {
        if key == "cancel" {
            Button(L10n.Common.cancel, role: .cancel) { dismiss() }
                .frame(width: 160, height: 76)
        } else if key == "delete" {
            Button {
                if !digits.isEmpty {
                    digits.removeLast()
                    errorMessage = nil
                }
            } label: {
                Image(systemName: "delete.left")
                    .font(.title3)
                    .frame(width: 160, height: 76)
            }
            .disabled(digits.isEmpty)
            .accessibilityLabel(PolarL10n.string("apple_player.a11yDeleteDigit", defaultValue: "Delete Digit"))
        } else {
            Button {
                appendDigit(key)
            } label: {
                Text(key)
                    .font(.title2.monospacedDigit())
                    .frame(width: 160, height: 76)
            }
        }
    }

    private func appendDigit(_ digit: String) {
        guard digits.count < 4, !verifying else { return }
        errorMessage = nil
        digits.append(digit)
        guard digits.count == 4 else { return }
        let candidate = digits
        verifying = true
        verifyTask?.cancel()
        verifyTask = Task {
            let valid = await account.verifyProfilePin(profileId: profile.id, pin: candidate)
            guard !Task.isCancelled else { return }
            if valid {
                onVerified(candidate)
            } else {
                errorMessage = PolarL10n.string("apple_player.tvIncorrectPinTryAgain", defaultValue: "Incorrect PIN. Try again.")
                digits = ""
                verifying = false
            }
        }
    }
}

/// Account, from Home: who's watching, sync status, passphrase unlock, profile switching, and signing out.
struct AccountView: View {
    @EnvironmentObject private var account: Account
    @EnvironmentObject private var library: Library
    @State private var showingUnlock = false
    @State private var passphrase = ""
    @State private var unlockError: String?
    @State private var unlocking = false

    private var systemDefaultLanguageLabel: String {
        let resolved = PolarL10n.resolveCode(for: "")
        let name = PolarInterfaceLanguage.language(for: resolved)?.nativeName ?? "English"
        return L10n.Settings.DisplayLanguage.systemDefaultWithName(language: name)
    }

    var body: some View {
        List {
            if let problem = library.storageProblem {
                Section {
                    Text(
                        PolarL10n.format(
                            "apple_player.tvStorageProblemNotice",
                            defaultValue: "Watch progress couldn't be read (%1$@), so it won't be saved to disk this run.",
                            problem
                        )
                    )
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }
            switch account.state {
            case let .watching(profile?):
                Section {
                    HStack(spacing: 20) {
                        ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 64)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(PolarL10n.format("apple_player.tvWatchingAs", defaultValue: "Watching as %1$@", profile.name))
                            if let email = library.client?.accountStatus().email {
                                Text(email).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                    if let notice = account.notice {
                        Text(notice).font(.caption).foregroundStyle(.secondary)
                    }
                }
                Section {
                    if account.secretsLocked {
                        Button(PolarL10n.string("apple_player.tvUnlockSyncPassphrase", defaultValue: "Unlock Sync Passphrase")) {
                            passphrase = ""
                            unlockError = nil
                            showingUnlock = true
                        }
                        .disabled(account.busy || account.syncing)
                    }
                    Button(
                        account.syncing
                            ? PolarL10n.string("apple_player.tvSyncing", defaultValue: "Syncing…")
                            : L10n.Account.syncNow
                    ) {
                        Task { await account.syncNow() }
                    }
                    .disabled(account.syncing || account.busy)
                    Button(L10n.Profile.switchProfile) { Task { await account.switchProfile() } }
                        .disabled(account.busy)
                    Button(
                        PolarL10n.string("apple_player.tvSignOutThisDevice", defaultValue: "Sign Out of This Apple TV"),
                        role: .destructive
                    ) { Task { await account.signOut() } }
                        .disabled(account.busy)
                }
            case .unavailable:
                Text(
                    PolarL10n.string(
                        "apple_player.tvAccountUnavailable",
                        defaultValue: "This build of Polarity has no account server, so it can't sign in. Home shows the standard rows."
                    )
                )
            default:
                if let notice = account.notice {
                    Text(notice).font(.caption).foregroundStyle(.secondary)
                }
                if account.signedIn {
                    Button(L10n.Profile.switchProfile) { Task { await account.switchProfile() } }
                        .disabled(account.busy)
                    Button(
                        PolarL10n.string("apple_player.tvSignOutThisDevice", defaultValue: "Sign Out of This Apple TV"),
                        role: .destructive
                    ) { Task { await account.signOut() } }
                        .disabled(account.busy)
                } else {
                    Button(L10n.Account.signIn) { account.showSignIn() }
                        .disabled(account.busy)
                }
            }
            Section {
                Picker(
                    L10n.Settings.DisplayLanguage.title,
                    selection: Binding(
                        get: { library.settings.displayLanguage },
                        set: { library.setDisplayLanguage($0) }
                    )
                ) {
                    Text(systemDefaultLanguageLabel).tag("")
                    ForEach(PolarInterfaceLanguage.supported) { language in
                        Text(language.nativeName).tag(language.code)
                    }
                }
            } header: {
                Text(L10n.Settings.DisplayLanguage.title)
            } footer: {
                Text(L10n.Settings.DisplayLanguage.caption)
            }
            Section {
                NavigationLink(PolarL10n.string("apple_player.tvLicences", defaultValue: "Licences"), value: LicencesPage())
            }
        }
        .navigationTitle(L10n.Settings.Section.account)
        .onAppear {
            account.refreshSecretsStatus()
            library.refreshSettings()
        }
        .sheet(isPresented: $showingUnlock) {
            VStack(spacing: 32) {
                Text(PolarL10n.string("apple_player.tvUnlockSyncPassphrase", defaultValue: "Unlock Sync Passphrase")).font(.title2).bold()
                Text(
                    PolarL10n.string(
                        "apple_player.tvUnlockPassphraseInstructions",
                        defaultValue: "Enter your Polarity sync passphrase to unlock this profile's add-ons and API keys on Apple TV."
                    )
                )
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 900)
                SecureField(PolarL10n.string("apple_player.tvPassphrasePlaceholder", defaultValue: "Passphrase"), text: $passphrase)
                    .frame(maxWidth: 600)
                    .disabled(unlocking || account.busy)
                if let unlockError {
                    Text(unlockError).foregroundStyle(.orange)
                }
                HStack(spacing: 32) {
                    Button(L10n.Common.cancel, role: .cancel) { showingUnlock = false }
                        .disabled(unlocking)
                    Button(
                        unlocking
                            ? PolarL10n.string("apple_player.tvUnlocking", defaultValue: "Unlocking…")
                            : PolarL10n.string("apple_player.unlock", defaultValue: "Unlock")
                    ) {
                        guard !unlocking, !account.busy, !account.syncing else { return }
                        unlocking = true
                        unlockError = nil
                        Task {
                            defer { unlocking = false }
                            do {
                                try await account.unlockPassphrase(passphrase)
                                showingUnlock = false
                            } catch {
                                unlockError = Account.describe(error)
                            }
                        }
                    }
                    .disabled(unlocking || account.busy || account.syncing || passphrase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .padding(48)
        }
    }
}
