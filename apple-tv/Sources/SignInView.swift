import PolarKit
import SwiftUI

/// Signing in: a code to approve on a phone or computer, in Settings → Account → Sign in a TV.
struct SignInView: View {
    @EnvironmentObject private var account: Account

    var body: some View {
        VStack(spacing: 40) {
            Text("Sign in to Polarity").font(.title2).bold()
            switch account.state {
            case let .waiting(code, expires):
                Text("On your phone or computer, open Polarity, go to Settings → Account → Sign in a TV, and enter this code:")
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 1100)
                Text(code)
                    .font(.system(size: 96, weight: .bold, design: .monospaced))
                    .accessibilityLabel(code.map(String.init).joined(separator: " "))
                Text("The code works until \(expires.formatted(date: .omitted, time: .shortened)).")
                    .foregroundStyle(.secondary)
                Button("Get a New Code") { account.signIn() }
            case .requesting:
                ProgressView()
                Text("Getting a code…").foregroundStyle(.secondary)
            default:
                Text("Your account brings your library, watch history, add-ons, and keys to this Apple TV.")
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 1100)
                if case let .signedOut(problem?) = account.state {
                    Text(problem).foregroundStyle(.orange).multilineTextAlignment(.center).frame(maxWidth: 1100)
                }
                Button("Sign In with a Code") { account.signIn() }
            }
            Button("Not Now") { account.skip() }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
        }
        .padding(.vertical, 24)
        .focusSection()
    }
}

/// Who's watching: one card per profile using PolarKit's shared avatar palette.
struct ProfilesView: View {
    let profiles: [AccountProfile]
    @EnvironmentObject private var account: Account

    var body: some View {
        VStack(spacing: 60) {
            Text("Who's watching?").font(.title2).bold()
            HStack(spacing: 60) {
                ForEach(profiles, id: \.id) { profile in
                    Button {
                        Task { await account.choose(profile) }
                    } label: {
                        VStack(spacing: 20) {
                            ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 200)
                            Text(profile.name).font(.headline).lineLimit(1).frame(maxWidth: 260)
                        }
                        .padding(20)
                    }
                    .buttonStyle(.card)
                }
            }
            .focusSection()
        }
        .padding(.vertical, 24)
    }
}

/// Account, from Home: who's watching, sync status, passphrase unlock, profile switching, and signing out.
struct AccountView: View {
    @EnvironmentObject private var account: Account
    @EnvironmentObject private var library: Library
    @State private var showingUnlock = false
    @State private var passphrase = ""
    @State private var unlockError: String?

    var body: some View {
        List {
            if let problem = library.storageProblem {
                Section {
                    Text("Watch progress couldn't be read (\(problem)), so it won't be saved to disk this run.")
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
                            Text("Watching as \(profile.name)")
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
                        Button("Unlock Sync Passphrase") {
                            passphrase = ""
                            unlockError = nil
                            showingUnlock = true
                        }
                    }
                    Button(account.syncing ? "Syncing…" : "Sync Now") {
                        Task { await account.syncNow() }
                    }
                    .disabled(account.syncing)
                    Button("Switch Profile") { Task { await account.switchProfile() } }
                    Button("Sign Out of This Apple TV", role: .destructive) { Task { await account.signOut() } }
                }
            case .unavailable:
                Text("This build of Polarity has no account server, so it can't sign in. Home shows the standard rows.")
            default:
                if let notice = account.notice {
                    Text(notice).font(.caption).foregroundStyle(.secondary)
                }
                if account.signedIn {
                    Button("Switch Profile") { Task { await account.switchProfile() } }
                    Button("Sign Out of This Apple TV", role: .destructive) { Task { await account.signOut() } }
                } else {
                    Button("Sign In") { account.showSignIn() }
                }
            }
            Section {
                NavigationLink("Licences", value: LicencesPage())
            }
        }
        .navigationTitle("Account")
        .sheet(isPresented: $showingUnlock) {
            VStack(spacing: 32) {
                Text("Unlock Sync Passphrase").font(.title2).bold()
                Text("Enter your Polarity sync passphrase to unlock this profile's add-ons and API keys on Apple TV.")
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 900)
                SecureField("Passphrase", text: $passphrase)
                    .frame(maxWidth: 600)
                if let unlockError {
                    Text(unlockError).foregroundStyle(.orange)
                }
                HStack(spacing: 32) {
                    Button("Cancel", role: .cancel) { showingUnlock = false }
                    Button("Unlock") {
                        Task {
                            do {
                                try await account.unlockPassphrase(passphrase)
                                showingUnlock = false
                            } catch {
                                unlockError = Account.describe(error)
                            }
                        }
                    }
                    .disabled(passphrase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .padding(48)
        }
    }
}
