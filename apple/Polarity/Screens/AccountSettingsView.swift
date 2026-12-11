import PolarFFI
import PolarKit
import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Settings → Account: sync status, active profile management, Guardian PIN ManageGate,
/// passphrase encryption/unlock, TV/device code approval, Copy Setup from local profiles,
/// lazy JSON Library Backup export/import, and Sign Out.
struct AccountSettingsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarL10n) private var polarL10n
    @Environment(\.polarAccent) private var accent

    @AppStorage("polarity.account.dismissedPlainNotice.v1") private var dismissedPlainNoticeFingerprint = ""

    @State private var showingPassphraseSet = false
    @State private var showingPassphraseUnlock = false
    @State private var confirmingRemovePassphrase = false
    @State private var showingApproveTv = false
    @State private var showingSignOutDialog = false
    @State private var showingLocalSignIn = false
    @State private var showingLocalProfileSwitcher = false
    @State private var showingImportPicker = false
    @State private var pendingGuardRequest: AccountGuardRequest?
    @State private var deferredVerifiedGuardAction: AccountGuardAction?
    @State private var copyFeedback: String?
    @State private var syncFeedback: String?
    @State private var importFeedback: String?
    @State private var importError: String?
    @State private var actionError: String?

    private enum AccountGuardAction {
        case signOut
        case setPassphrase
        case unlockPassphrase
        case removePassphrase
        case approveTv
        case importBackup
        case copySetup(SetupSourceInfo)

        var title: String {
            switch self {
            case .signOut: PolarL10n.string("apple_settings.verifyPinSignOutTitle", defaultValue: "Verify PIN to Sign Out")
            case .setPassphrase: PolarL10n.string("apple_settings.verifyPinSetPassphraseTitle", defaultValue: "Verify PIN for Passphrase")
            case .unlockPassphrase: PolarL10n.string("apple_settings.verifyPinUnlockKeysTitle", defaultValue: "Verify PIN to Unlock Keys")
            case .removePassphrase: PolarL10n.string("apple_settings.verifyPinRemovePassphraseTitle", defaultValue: "Verify PIN to Remove Passphrase")
            case .approveTv: PolarL10n.string("apple_settings.verifyPinApproveDeviceTitle", defaultValue: "Verify PIN to Approve Device")
            case .importBackup: PolarL10n.string("apple_settings.verifyPinImportBackupTitle", defaultValue: "Verify PIN to Import Backup")
            case .copySetup: PolarL10n.string("apple_settings.verifyPinCopySetupTitle", defaultValue: "Verify PIN to Copy Setup")
            }
        }

        func subtitle(guardianName: String) -> String {
            switch self {
            case .signOut:
                return PolarL10n.format("apple_settings.verifyPinSignOutSubtitle", defaultValue: "Enter %1$@'s PIN to sign out of this account.", guardianName)
            case .setPassphrase:
                return PolarL10n.format("apple_settings.verifyPinSetPassphraseSubtitle", defaultValue: "Enter %1$@'s PIN to change sync encryption.", guardianName)
            case .unlockPassphrase:
                return PolarL10n.format("apple_settings.verifyPinUnlockKeysSubtitle", defaultValue: "Enter %1$@'s PIN to unlock encrypted keys.", guardianName)
            case .removePassphrase:
                return PolarL10n.format("apple_settings.verifyPinRemovePassphraseSubtitle", defaultValue: "Enter %1$@'s PIN to remove the sync passphrase.", guardianName)
            case .approveTv:
                return PolarL10n.format("apple_settings.verifyPinApproveDeviceSubtitle", defaultValue: "Enter %1$@'s PIN to approve another device.", guardianName)
            case .importBackup:
                return PolarL10n.format("apple_settings.verifyPinImportBackupSubtitle", defaultValue: "Enter %1$@'s PIN to import a backup file.", guardianName)
            case let .copySetup(source):
                return PolarL10n.format("apple_settings.verifyPinCopySetupSubtitle", defaultValue: "Enter %1$@'s PIN to copy setup from %2$@.", guardianName, source.label)
            }
        }
    }

    private struct AccountGuardRequest: Identifiable {
        let id = UUID()
        let action: AccountGuardAction
        let guardProfile: AccountProfile
    }

    private struct ExposedSecretsSummary {
        let apiKeyCount: Int
        let keyedAddonCount: Int
        let fingerprint: String

        var totalCount: Int { apiKeyCount + keyedAddonCount }

        var descriptionText: String {
            if apiKeyCount > 0 && keyedAddonCount == 0 {
                return PolarL10n.format(
                    "apple_settings.exposedApiKeysNotice",
                    defaultValue: apiKeyCount == 1
                        ? "This profile has %1$lld API key that currently syncs under standard account storage. Add a passphrase to encrypt it end-to-end before upload."
                        : "This profile has %1$lld API keys that currently sync under standard account storage. Add a passphrase to encrypt them end-to-end before upload.",
                    Int64(apiKeyCount)
                )
            }
            if apiKeyCount == 0 && keyedAddonCount > 0 {
                return PolarL10n.format(
                    "apple_settings.exposedKeyedAddonsNotice",
                    defaultValue: keyedAddonCount == 1
                        ? "This profile has %1$lld keyed add-on link that currently syncs under standard account storage. Add a passphrase to encrypt it end-to-end before upload."
                        : "This profile has %1$lld keyed add-on links that currently sync under standard account storage. Add a passphrase to encrypt them end-to-end before upload.",
                    Int64(keyedAddonCount)
                )
            }
            return PolarL10n.format(
                "apple_settings.exposedSecretsBothNotice",
                defaultValue: totalCount == 1
                    ? "This profile has %1$lld API key or keyed add-on link that currently syncs under standard account storage. Add a passphrase to encrypt it end-to-end before upload."
                    : "This profile has API keys and keyed add-on links (%1$lld total) that currently sync under standard account storage. Add a passphrase to encrypt them end-to-end before upload.",
                Int64(totalCount)
            )
        }
    }

    private var isRestrictedProfile: Bool {
        model.activeProfile?.viewingLimit != nil
    }

    private var guardianProfile: AccountProfile? {
        ProfileGuardPolicy.guardProfileForAccountManage(
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        )
    }

    private var exposedSecrets: ExposedSecretsSummary {
        let s = model.secretsStatus
        var apiKeyFlags: [String] = []
        if s.hasTmdbKey { apiKeyFlags.append("tmdb") }
        if s.hasMdblistKey { apiKeyFlags.append("mdblist") }
        if s.hasOmdbKey { apiKeyFlags.append("omdb") }
        if s.hasSeekrKey { apiKeyFlags.append("seekr") }

        let keyedAddonIDs = model.addons
            .filter { Self.addonLinkLooksKeyed($0.manifestUrl) }
            .map(\.id)
            .sorted()

        let profileId = model.accountStatus.activeProfileId ?? "local"
        let fp = "\(profileId)|k:\(apiKeyFlags.joined(separator: ","))|a:\(keyedAddonIDs.joined(separator: ","))"
        return ExposedSecretsSummary(
            apiKeyCount: apiKeyFlags.count,
            keyedAddonCount: keyedAddonIDs.count,
            fingerprint: fp
        )
    }

    private var shouldShowPlainSyncNotice: Bool {
        guard model.accountStatus.signedIn,
              model.accountStatus.secretsMode == .plain else {
            return false
        }
        let exposed = exposedSecrets
        return exposed.totalCount > 0 && dismissedPlainNoticeFingerprint != exposed.fingerprint
    }

    private var backupExportFile: PolarityBackupExportFile {
        let appModel = model
        return PolarityBackupExportFile(filename: Self.makeBackupFilename()) {
            let json = try appModel.exportLibraryJSON()
            return Data(json.utf8)
        }
    }

    var body: some View {
        List {
            if !model.accountStatus.signedIn {
                signedOutSection
                backupExportSection
            } else {
                if isRestrictedProfile {
                    restrictedProfileNoticeSection
                }
                if shouldShowPlainSyncNotice {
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
        .id(polarL10n.layoutDirection)
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle(L10n.Settings.Section.account)
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $showingPassphraseSet) {
            PassphraseSheet(mode: .set, model: model)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(isPresented: $showingPassphraseUnlock) {
            PassphraseSheet(mode: .unlock, model: model)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(isPresented: $showingApproveTv) {
            ApproveTvCodeSheet(model: model, initialCode: model.pendingTvCode)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(isPresented: $showingLocalProfileSwitcher) {
            ProfileSwitcherSheet(model: model)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .fullScreenCover(isPresented: $showingLocalSignIn) {
            SignInSheetView(model: model)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .sheet(item: $pendingGuardRequest, onDismiss: {
            guard let verifiedAction = deferredVerifiedGuardAction else { return }
            deferredVerifiedGuardAction = nil
            executeAction(verifiedAction)
        }) { request in
            ProfilePinEntrySheet(
                profile: request.guardProfile,
                model: model,
                title: request.action.title,
                subtitle: request.action.subtitle(guardianName: request.guardProfile.name),
                onVerified: { _ in
                    deferredVerifiedGuardAction = request.action
                    pendingGuardRequest = nil
                }
            )
            .polarPreferences(model.appearancePreferences)
            .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
            .tint(PolarColors.ink)
        }
        .confirmationDialog(
            PolarL10n.string("apple_settings.removePassphraseConfirmTitle", defaultValue: "Remove Sync Passphrase?"),
            isPresented: $confirmingRemovePassphrase,
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_settings.syncKeysWithoutPassphraseAction", defaultValue: "Sync Keys Without Passphrase"), role: .destructive) {
                Task {
                    do {
                        try await model.removePassphrase()
                    } catch {
                        actionError = CoreDiagnostics.redact(error.localizedDescription)
                    }
                }
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(PolarL10n.string("apple_settings.removePassphraseConfirmMessage", defaultValue: "Your API keys and add-on links will sync in standard account storage protected by row-level security, and your other devices will drop the passphrase."))
        }
        .confirmationDialog(
            PolarL10n.string("apple_settings.signOutConfirmTitle", defaultValue: "Sign Out of Polarity?"),
            isPresented: $showingSignOutDialog,
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_settings.syncAndSignOutAction", defaultValue: "Sync & Sign Out"), role: .destructive) {
                Task { await model.signOut(flushFirst: true) }
            }
            Button(PolarL10n.string("apple_settings.signOutWithoutSyncingAction", defaultValue: "Sign Out Without Syncing"), role: .destructive) {
                Task { await model.signOut(flushFirst: false) }
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(PolarL10n.string("apple_settings.signOutAccountConfirmMessage", defaultValue: "This device's signed-out library, add-ons, and settings will be restored. Other signed-in devices stay signed in."))
        }
        .onAppear {
            if model.pendingTvCode != nil, model.accountStatus.signedIn {
                performGuarded(.approveTv)
            }
        }
        .onChange(of: model.pendingTvCode) { _, code in
            if code != nil, model.accountStatus.signedIn {
                performGuarded(.approveTv)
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

    // MARK: - ManageGate Helper

    private func performGuarded(_ action: AccountGuardAction) {
        if let guardian = guardianProfile {
            pendingGuardRequest = AccountGuardRequest(action: action, guardProfile: guardian)
        } else {
            executeAction(action)
        }
    }

    private func executeAction(_ action: AccountGuardAction) {
        switch action {
        case .signOut:
            showingSignOutDialog = true
        case .setPassphrase:
            showingPassphraseSet = true
        case .unlockPassphrase:
            showingPassphraseUnlock = true
        case .removePassphrase:
            confirmingRemovePassphrase = true
        case .approveTv:
            showingApproveTv = true
        case .importBackup:
            importFeedback = nil
            importError = nil
            showingImportPicker = true
        case let .copySetup(source):
            Task { await runCopySetup(from: source) }
        }
    }

    // MARK: - Signed Out

    private var signedOutSection: some View {
        Section {
            VStack(alignment: .leading, spacing: 12) {
                PolarNoticeCard(
                    icon: "icloud.and.arrow.up",
                    title: PolarL10n.string("apple_settings.syncAcrossDevicesTitle", defaultValue: "Sync Across Your Devices"),
                    message: PolarL10n.string("apple_settings.syncAcrossDevicesMessage", defaultValue: "Sync My List, progress and profiles across iPhone, iPad, Apple TV, and Desktop."),
                    tint: PolarColors.ink
                )

                Button {
                    showingLocalSignIn = true
                } label: {
                    Text(PolarL10n.string("apple_settings.signInOrCreateAccount", defaultValue: "Sign In or Create Account"))
                        .frame(maxWidth: .infinity)
                        .fontWeight(.semibold)
                }
                .buttonStyle(PolarPrimaryPillButtonStyle())
            }
            .padding(.vertical, 6)
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.polarityAccount", defaultValue: "Polarity Account"))
        } footer: {
            Text(PolarL10n.string("apple_settings.signedOutPrivacyFooter", defaultValue: "Polarity stores only your library IDs, playback positions, profiles, and settings — never show artwork or titles."))
        }
        .polarGroupedRow()
    }

    // MARK: - Restricted Profile ManageGate Notice

    private var restrictedProfileNoticeSection: some View {
        Section {
            PolarNoticeCard(
                icon: "lock.shield.fill",
                title: PolarL10n.string("apple_settings.viewingLimitActive", defaultValue: "Viewing Limit Active"),
                message: guardianProfile.map {
                    PolarL10n.format(
                        "apple_settings.accountGuardianNoticeMessage",
                        defaultValue: "Enter %1$@'s PIN to sign out, change sync encryption, approve another device, or import backups.",
                        $0.name
                    )
                } ?? PolarL10n.string("apple_settings.accountRestrictedNoGuardianMessage", defaultValue: "This profile has a viewing limit. Set a 4-digit PIN on an unrestricted profile to lock account changes."),
                tint: PolarColors.ink
            )
            .padding(.vertical, 4)
        }
        .polarGroupedRow()
    }

    // MARK: - Unencrypted Keys & Keyed Add-ons Notice

    private var unencryptedKeysNoticeSection: some View {
        let exposed = exposedSecrets
        return Section {
            VStack(alignment: .leading, spacing: 10) {
                PolarNoticeCard(
                    icon: "exclamationmark.shield.fill",
                    title: PolarL10n.string("apple_settings.keysSyncWithoutPassphraseTitle", defaultValue: "Keys Sync Without a Passphrase"),
                    message: exposed.descriptionText,
                    tint: PolarColors.warning
                )

                HStack(spacing: 10) {
                    Button(PolarL10n.string("apple_settings.setPassphraseAction", defaultValue: "Set a Passphrase")) {
                        performGuarded(.setPassphrase)
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())

                    Button(PolarL10n.string("apple_settings.dismissAction", defaultValue: "Dismiss")) {
                        dismissedPlainNoticeFingerprint = exposed.fingerprint
                    }
                    .font(.polar(.subheadline, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 44)
                    .background(PolarColors.fill2, in: Capsule())
                    .buttonStyle(.plain)
                }
            }
            .padding(.vertical, 4)
        }
        .polarGroupedRow()
    }

    // MARK: - Signed In Sections

    private var signedInHeaderSection: some View {
        Section {
            HStack(spacing: 14) {
                if let profile = model.activeProfile {
                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 50, showBorder: false)
                } else {
                    Image(systemName: "person.crop.circle.fill")
                        .font(.polar(46))
                        .foregroundStyle(PolarColors.ink)
                }
                VStack(alignment: .leading, spacing: 3) {
                    Text(model.activeProfile?.name ?? PolarL10n.string("apple_settings.noProfileSelected", defaultValue: "No Profile Selected"))
                        .font(.polar(.headline))
                        .foregroundStyle(PolarColors.ink)
                    if let email = model.accountStatus.email, !email.isEmpty {
                        Text(email)
                            .font(.polar(.subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    syncStatusLine
                }
            }
            .padding(.vertical, 4)

            Button {
                Task { await runManualSync() }
            } label: {
                HStack(spacing: 12) {
                    PolarMonochromeIconTile("arrow.triangle.2.circlepath")
                    Text(L10n.Account.syncNow)
                        .foregroundStyle(PolarColors.ink)
                    Spacer()
                    if model.isSyncing {
                        ProgressView()
                            .tint(PolarColors.ink)
                    }
                }
            }
            .disabled(model.isSyncing || !model.accountStatus.configured || model.activeProfile == nil)

            if let syncFeedback {
                Label(syncFeedback, systemImage: "checkmark.circle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.good)
            }

            if let err = model.accountError ?? actionError {
                Label(Self.userFacingSyncMessage(for: err), systemImage: "exclamationmark.triangle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.warning)
            }

            if let problem = model.accountStatus.settingsProblem {
                PolarNoticeCard(
                    icon: "info.circle",
                    message: problem == "too_large"
                        ? PolarL10n.string("apple_settings.settingsDocTooLargeMessage", defaultValue: "This profile's settings document is too large to sync. Remove unused add-ons to resume settings sync.")
                        : PolarL10n.string("apple_settings.settingsSyncServerDisabledMessage", defaultValue: "The account server has not enabled profile settings sync yet.")
                )
                .padding(.vertical, 2)
            }

            if let summary = model.lastSyncSummary, !summary.warnings.isEmpty {
                ForEach(Self.userFacingSyncWarnings(summary.warnings), id: \.self) { warning in
                    Label(warning, systemImage: "exclamationmark.circle")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.warning)
                }
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.accountAndSyncHeader", defaultValue: "Account & Sync"))
        }
        .polarGroupedRow()
    }

    @ViewBuilder
    private var syncStatusLine: some View {
        if model.isSyncing {
            Text(PolarL10n.string("apple_settings.syncingStatus", defaultValue: "Syncing…"))
                .font(.polar(.caption))
                .foregroundStyle(PolarColors.inkSecondary)
        } else if let ms = model.accountStatus.lastSyncedAtMs {
            TimelineView(.periodic(from: .now, by: 30)) { context in
                Text(Self.formatSyncTimestamp(ms: ms, now: context.date))
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        } else {
            Text(PolarL10n.string("apple_settings.syncMyListProgressProfiles", defaultValue: "Sync My List, progress and profiles"))
                .font(.polar(.caption))
                .foregroundStyle(PolarColors.inkSecondary)
        }
    }

    private var profilesSection: some View {
        Section {
            Button {
                showingLocalProfileSwitcher = true
            } label: {
                HStack(spacing: 12) {
                    PolarMonochromeIconTile("person.2")
                    Text(PolarL10n.string("apple_settings.switchOrManageProfiles", defaultValue: "Switch or Manage Profiles"))
                        .foregroundStyle(PolarColors.ink)
                    Spacer()
                    Text(model.activeProfile?.name ?? PolarL10n.string("apple_settings.chooseProfileAction", defaultValue: "Choose"))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }

            Toggle(isOn: Binding(
                get: { model.chooseProfileOnLaunch },
                set: { newValue in
                    PolarHaptics.selection()
                    model.chooseProfileOnLaunch = newValue
                }
            )) {
                HStack(spacing: 12) {
                    PolarMonochromeIconTile("person.crop.rectangle.stack")
                    Text(PolarL10n.string("apple_settings.chooseProfileOnLaunch", defaultValue: "Choose Profile on Launch"))
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .tint(accent)
            .accessibilityIdentifier("settings.account.chooseProfileOnLaunch")
        } header: {
            PolarGroupedSectionHeader(
                PolarL10n.format("apple_settings.profilesCountHeader", defaultValue: "Profiles (%1$lld)", Int64(model.accountStatus.profiles.count))
            )
        } footer: {
            Text(
                PolarL10n.string(
                    "apple_settings.chooseProfileOnLaunchFooter",
                    defaultValue: "Show your profiles each time Polarity opens. When off, Polarity opens to the last profile used on this device."
                )
            )
            .font(.polar(.footnote))
            .foregroundStyle(PolarColors.inkSecondary)
        }
        .polarGroupedRow()
    }

    private var securitySection: some View {
        Section {
            HStack(spacing: 12) {
                PolarMonochromeIconTile(secretsModeIcon)
                Text(PolarL10n.string("apple_settings.syncEncryptionLabel", defaultValue: "Sync Encryption"))
                    .foregroundStyle(PolarColors.ink)
                Spacer()
                Text(secretsModeLabel)
                    .foregroundStyle(secretsModeColor)
                    .fontWeight(.medium)
            }

            HStack(spacing: 12) {
                PolarMonochromeIconTile("iphone.gen3")
                Text(PolarL10n.string("apple_settings.onThisDeviceLabel", defaultValue: "On This Device"))
                    .foregroundStyle(PolarColors.ink)
                Spacer()
                Text(deviceVaultLabel)
                    .foregroundStyle(PolarColors.inkSecondary)
            }

            if model.accountStatus.secretsMode == .locked {
                Button {
                    performGuarded(.unlockPassphrase)
                } label: {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("key.fill")
                        Text(PolarL10n.string("apple_settings.enterPassphraseToUnlock", defaultValue: "Enter Passphrase to Unlock"))
                            .fontWeight(.semibold)
                            .foregroundStyle(PolarColors.ink)
                    }
                }
            } else {
                Button {
                    performGuarded(.setPassphrase)
                } label: {
                    HStack(spacing: 12) {
                        PolarMonochromeIconTile("lock.shield")
                        Text(
                            model.accountStatus.secretsMode == .sealed
                                ? PolarL10n.string("apple_settings.changeSyncPassphraseAction", defaultValue: "Change Sync Passphrase")
                                : PolarL10n.string("apple_settings.protectWithPassphraseAction", defaultValue: "Protect With a Passphrase")
                        )
                        .foregroundStyle(PolarColors.ink)
                    }
                }

                if model.accountStatus.secretsMode == .sealed {
                    Button(role: .destructive) {
                        performGuarded(.removePassphrase)
                    } label: {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("lock.open", tint: PolarColors.danger)
                            Text(PolarL10n.string("apple_settings.removeSyncPassphraseAction", defaultValue: "Remove Sync Passphrase"))
                        }
                    }
                }
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.keysAddonEncryptionHeader", defaultValue: "Keys & Add-on Encryption"))
        } footer: {
            switch model.accountStatus.secretsMode {
            case .plain:
                Text(PolarL10n.string("apple_settings.encryptionPlainFooter", defaultValue: "By default your API keys and add-on links sync under account row-level security. Add a passphrase to encrypt them end-to-end with PBKDF2-SHA-256 and AES-256-GCM before upload."))
            case .sealed:
                Text(PolarL10n.string("apple_settings.encryptionSealedFooter", defaultValue: "Encrypted end-to-end with your passphrase (stored only in this device's Keychain). The server cannot read your API keys or add-on links."))
            case .locked:
                Text(PolarL10n.string("apple_settings.encryptionLockedFooter", defaultValue: "This profile's API keys and add-on links are encrypted with a passphrase this device does not have yet. Enter it above to decrypt them."))
            }
        }
        .polarGroupedRow()
    }

    private var deviceVaultLabel: String {
        switch model.secretsPlace {
        case .keychain: PolarL10n.string("apple_settings.vaultIosKeychain", defaultValue: "iOS Keychain")
        case .file: PolarL10n.string("apple_settings.vaultAppStorage", defaultValue: "App Storage")
        case .unreadable: PolarL10n.string("apple_settings.vaultUnavailable", defaultValue: "Unavailable")
        }
    }

    private var secretsModeLabel: String {
        switch model.accountStatus.secretsMode {
        case .plain: PolarL10n.string("apple_settings.cardSizeStandard", defaultValue: "Standard")
        case .sealed: PolarL10n.string("apple_settings.encryptionStatusEncrypted", defaultValue: "Encrypted")
        case .locked: PolarL10n.string("apple_settings.encryptionStatusLocked", defaultValue: "Locked")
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
        case .plain: PolarColors.inkSecondary
        case .sealed: PolarColors.good
        case .locked: PolarColors.warning
        }
    }

    @ViewBuilder
    private var copySetupSection: some View {
        let sources = model.setupSources()
        if !sources.isEmpty {
            Section {
                ForEach(sources, id: \.spaceId) { src in
                    Button {
                        performGuarded(.copySetup(src))
                    } label: {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("doc.on.doc")
                            VStack(alignment: .leading, spacing: 2) {
                                Text(PolarL10n.format("apple_settings.copyFromSourceAction", defaultValue: "Copy from %1$@", src.label))
                                    .foregroundStyle(PolarColors.ink)
                                let addonsLabel = PolarL10n.format(
                                    "apple_settings.addonCountLabel",
                                    defaultValue: src.addonCount == 1 ? "%1$lld add-on" : "%1$lld add-ons",
                                    Int64(src.addonCount)
                                )
                                let keysLabel = PolarL10n.format(
                                    "apple_settings.apiKeyCountLabel",
                                    defaultValue: src.keyCount == 1 ? "%1$lld API key" : "%1$lld API keys",
                                    Int64(src.keyCount)
                                )
                                Text(PolarL10n.format("apple_settings.middleDotPair", defaultValue: "%1$@ · %2$@", addonsLabel, keysLabel))
                                    .font(.polar(.caption).monospacedDigit())
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                            Spacer()
                        }
                    }
                }
                if let copyFeedback {
                    Label(copyFeedback, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.good)
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_settings.copySetupHeader", defaultValue: "Copy Setup"))
            } footer: {
                Text(PolarL10n.string("apple_settings.copySetupFooter", defaultValue: "Adds keys and add-ons saved on this device to the active profile and syncs them."))
            }
            .polarGroupedRow()
        }
    }

    private var devicesSection: some View {
        Section {
            Button {
                performGuarded(.approveTv)
            } label: {
                HStack(spacing: 12) {
                    PolarMonochromeIconTile("appletv")
                    Text(PolarL10n.string("apple_settings.signInTvOrDevice", defaultValue: "Sign In a TV or Device"))
                        .foregroundStyle(PolarColors.ink)
                }
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.otherDevicesHeader", defaultValue: "Other Devices"))
        }
        .polarGroupedRow()
    }

    private var backupExportSection: some View {
        let exportFile = backupExportFile
        return Section {
            HStack(spacing: 12) {
                PolarMonochromeIconTile("externaldrive")
                VStack(alignment: .leading, spacing: 2) {
                    Text(PolarL10n.string("apple_settings.savedDataLabel", defaultValue: "Saved Data"))
                        .foregroundStyle(PolarColors.ink)
                    Text(
                        PolarL10n.format(
                            "apple_settings.savedDataSummary",
                            defaultValue: "%1$lld My List · %2$lld history · %3$lld playlists",
                            Int64(model.library.count),
                            Int64(model.watchHistory.count),
                            Int64(model.playlists.count)
                        )
                    )
                        .font(.polar(.caption).monospacedDigit())
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }

            ShareLink(
                item: exportFile,
                subject: Text(PolarL10n.string("apple_settings.backupShareSubject", defaultValue: "Polarity Library Backup")),
                message: Text(PolarL10n.string("apple_settings.backupShareMessage", defaultValue: "Exported Polarity My List, watch history, and playlists (no API keys or credentials included).")),
                preview: SharePreview(exportFile.filename, image: Image(systemName: "doc.text"))
            ) {
                HStack(spacing: 12) {
                    PolarMonochromeIconTile("square.and.arrow.up")
                    Text(PolarL10n.string("apple_settings.exportLibraryJsonAction", defaultValue: "Export Library & History (JSON)"))
                        .foregroundStyle(PolarColors.ink)
                }
            }

            Button {
                performGuarded(.importBackup)
            } label: {
                HStack(spacing: 12) {
                    PolarMonochromeIconTile("square.and.arrow.down")
                    Text(PolarL10n.string("apple_settings.importBackupJsonAction", defaultValue: "Import Polarity Backup (JSON)"))
                        .foregroundStyle(PolarColors.ink)
                }
            }

            if let importFeedback {
                Label(importFeedback, systemImage: "checkmark.circle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.good)
            }

            if let importError {
                Label(importError, systemImage: "exclamationmark.triangle.fill")
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.danger)
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_settings.dataBackupHeader", defaultValue: "Data & Backup"))
        } footer: {
            Text(PolarL10n.string("apple_settings.dataBackupFooter", defaultValue: "Exports and restores your My List, watch history, and playlists as a .json file. API keys, tokens, add-on links, and account emails are never included."))
        }
        .polarGroupedRow()
    }

    private var signOutSection: some View {
        Section {
            Button(role: .destructive) {
                performGuarded(.signOut)
            } label: {
                HStack {
                    Spacer()
                    Text(L10n.Account.signOut)
                        .fontWeight(.semibold)
                    Spacer()
                }
            }
        }
        .polarGroupedRow()
    }

    // MARK: - Actions & Formatters

    private func runManualSync() async {
        syncFeedback = nil
        actionError = nil
        await model.syncNow()
        if model.accountError == nil {
            PolarHaptics.success()
            syncFeedback = PolarL10n.string("apple_settings.syncedWithAccountNotice", defaultValue: "Synced with your Polarity account.")
        }
    }

    private func runCopySetup(from source: SetupSourceInfo) async {
        copyFeedback = nil
        actionError = nil
        do {
            let missing = try await model.copySetup(fromSpaceId: source.spaceId)
            PolarHaptics.success()
            if missing.isEmpty {
                copyFeedback = PolarL10n.format("apple_settings.copiedSetupFromNotice", defaultValue: "Copied setup from %1$@.", source.label)
            } else {
                copyFeedback = PolarL10n.format(
                    "apple_settings.copiedSetupMissingAddons",
                    defaultValue: missing.count == 1
                        ? "Copied setup (%1$lld add-on link could not be reached)."
                        : "Copied setup (%1$lld add-on links could not be reached).",
                    Int64(missing.count)
                )
            }
        } catch {
            actionError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func handleLibraryImport(_ result: Result<[URL], Error>) {
        importError = nil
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
                PolarHaptics.success()
                let playlistsText = PolarL10n.format(
                    "apple_settings.playlistCountLabel",
                    defaultValue: summary.playlists == 1 ? "%1$lld playlist" : "%1$lld playlists",
                    Int64(summary.playlists)
                )
                importFeedback = PolarL10n.format(
                    "apple_settings.importedBackupSummary",
                    defaultValue: "Imported %1$lld My List, %2$lld history, and %3$@.",
                    Int64(summary.library),
                    Int64(summary.progress),
                    playlistsText
                )
            } catch {
                PolarHaptics.error()
                importError = CoreDiagnostics.redact(error.localizedDescription)
            }
        case let .failure(error):
            PolarHaptics.error()
            importError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    /// Heuristic matching `linkHasKey` on desktop: path segments before `/manifest.json` or query items
    /// often encode per-user config or API keys.
    private static func addonLinkLooksKeyed(_ manifestUrl: String) -> Bool {
        guard let comps = URLComponents(string: manifestUrl) else { return false }
        if let items = comps.queryItems, !items.isEmpty { return true }
        let segments = comps.path.split(separator: "/").map(String.init)
        if segments.count >= 2 && segments.last == "manifest.json" {
            return segments.dropLast().contains { $0.count >= 16 || $0.contains("=") || $0.contains("|") }
        }
        return false
    }

    @MainActor
    private static func makeBackupFilename(now: Date = Date()) -> String {
        let comps = Calendar(identifier: .gregorian).dateComponents([.year, .month, .day], from: now)
        let stamp = String(format: "%04d-%02d-%02d", comps.year ?? 1970, comps.month ?? 1, comps.day ?? 1)
        return "polarity-backup-\(stamp).json"
    }

    @MainActor
    private static func formatSyncTimestamp(ms: UInt64, now: Date) -> String {
        let syncedDate = Date(timeIntervalSince1970: Double(ms) / 1000.0)
        let elapsed = max(0, now.timeIntervalSince(syncedDate))
        if elapsed < 30 {
            return PolarL10n.string("apple_settings.syncedJustNow", defaultValue: "Synced · Just now")
        }
        let relative = PolarL10n.shared.formatRelativeDate(syncedDate, relativeTo: now)
        return PolarL10n.format("apple_settings.syncedRelative", defaultValue: "Synced · %1$@", relative)
    }

    /// Maps raw Postgres/PostgREST/SQL backend sync errors into concise, user-friendly copy for
    /// the visible Account Settings banner while keeping raw technical warnings intact on
    /// `model.lastSyncSummary` / `model.accountError` for Diagnostics.
    @MainActor
    private static func userFacingSyncWarnings(_ warnings: [String]) -> [String] {
        var seen: Set<String> = []
        var result: [String] = []
        for raw in warnings {
            let clean = userFacingSyncMessage(for: raw)
            if !clean.isEmpty, seen.insert(clean).inserted {
                result.append(clean)
            }
        }
        return result
    }

    @MainActor
    private static func userFacingSyncMessage(for raw: String) -> String {
        let redacted = CoreDiagnostics.redact(raw).trimmingCharacters(in: .whitespacesAndNewlines)
        guard !redacted.isEmpty else { return redacted }
        let lower = redacted.lowercased()
        let sqlMarkers = [
            "on conflict",
            "unique or exclusion constraint",
            "exclusion constraint",
            "unique constraint",
            "foreign key constraint",
            "violates ",
            "row-level security",
            "schema cache",
            "relation \"",
            "column \"",
            "syntax error",
            "duplicate key",
            "null value in column",
            "permission denied for",
            "operator does not exist",
            "pgrst",
            "sqlstate",
            "postgres",
            "postgrest",
            "42p10",
            "42703",
            "23505",
            "23503",
            "42501",
        ]
        if sqlMarkers.contains(where: { lower.contains($0) }) {
            if lower.contains("playlist") {
                return PolarL10n.string(
                    "apple_settings.playlistSyncUploadUnavailable",
                    defaultValue: "Some playlist sync changes couldn't be uploaded right now. Try syncing again later."
                )
            }
            return PolarL10n.string(
                "apple_settings.syncChangesUploadUnavailable",
                defaultValue: "Some sync changes couldn't be uploaded right now. Try syncing again later."
            )
        }
        return redacted
    }
}

// MARK: - Lazy `.json` Transferable Backup File

private struct PolarityBackupExportFile: Transferable, Sendable {
    let filename: String
    let generateData: @MainActor @Sendable () throws -> Data

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(exportedContentType: .json) { item in
            let data = try await item.generateData()
            let dir = FileManager.default.temporaryDirectory
                .appendingPathComponent("PolarityExports", isDirectory: true)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let url = dir.appendingPathComponent(item.filename)
            try data.write(to: url, options: .atomic)
            return SentTransferredFile(url)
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
    @Environment(\.polarL10n) private var polarL10n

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
                                    mode == .unlock
                                        ? PolarL10n.string("apple_settings.enterPassphrasePlaceholder", defaultValue: "Enter your passphrase")
                                        : PolarL10n.string("apple_settings.choosePassphrasePlaceholder", defaultValue: "Choose a passphrase"),
                                    text: $passphrase
                                )
                            } else {
                                SecureField(
                                    mode == .unlock
                                        ? PolarL10n.string("apple_settings.enterPassphrasePlaceholder", defaultValue: "Enter your passphrase")
                                        : PolarL10n.string("apple_settings.choosePassphrasePlaceholder", defaultValue: "Choose a passphrase"),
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
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(width: 44, height: 32)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(
                            reveal
                                ? PolarL10n.string("apple_settings.hidePassphraseAccessibility", defaultValue: "Hide passphrase")
                                : PolarL10n.string("apple_settings.showPassphraseAccessibility", defaultValue: "Show passphrase")
                        )
                    }

                    if mode == .set {
                        Group {
                            if reveal {
                                TextField(PolarL10n.string("apple_settings.confirmPassphrasePlaceholder", defaultValue: "Confirm passphrase"), text: $confirm)
                            } else {
                                SecureField(PolarL10n.string("apple_settings.confirmPassphrasePlaceholder", defaultValue: "Confirm passphrase"), text: $confirm)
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
                        Text(PolarL10n.string("apple_settings.passphrasesDoNotMatch", defaultValue: "Passphrases do not match."))
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.warning)
                    }
                } header: {
                    PolarGroupedSectionHeader(
                        mode == .unlock
                            ? PolarL10n.string("apple_settings.unlockEncryptedKeysHeader", defaultValue: "Unlock Encrypted Keys")
                            : PolarL10n.string("apple_settings.endToEndPassphraseHeader", defaultValue: "End-to-End Passphrase")
                    )
                } footer: {
                    Text(
                        mode == .unlock
                            ? PolarL10n.string("apple_settings.unlockPassphraseFooter", defaultValue: "Your passphrase stays on this device in the iOS Keychain and is never sent to Polarity's server.")
                            : PolarL10n.string("apple_settings.setPassphraseFooter", defaultValue: "Remember this passphrase — Polarity cannot recover it if lost. Keys and add-ons are encrypted with 600,000-round PBKDF2-SHA-256 and AES-256-GCM.")
                    )
                }
                .polarGroupedRow()

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.danger)
                    }
                    .polarGroupedRow()
                }

                Section {
                    Button {
                        Task { await submit() }
                    } label: {
                        HStack {
                            Spacer()
                            if busy {
                                ProgressView()
                                    .tint(PolarColors.ink)
                            } else {
                                Text(
                                    mode == .unlock
                                        ? PolarL10n.string("apple_settings.unlockAndSyncAction", defaultValue: "Unlock & Sync")
                                        : PolarL10n.string("apple_settings.savePassphraseEncryptAction", defaultValue: "Save Passphrase & Encrypt")
                                )
                                    .fontWeight(.semibold)
                            }
                            Spacer()
                        }
                    }
                    .disabled(busy || !canSubmit)
                }
                .polarGroupedRow()
            }
            .polarGroupedList()
            .id(polarL10n.layoutDirection)
            .navigationTitle(
                mode == .unlock
                    ? PolarL10n.string("apple_settings.unlockKeysTitle", defaultValue: "Unlock Keys")
                    : PolarL10n.string("apple_settings.syncPassphraseTitle", defaultValue: "Sync Passphrase")
            )
            .scrollDismissesKeyboard(.interactively)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.Common.cancel) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .onAppear {
                focused = .passphrase
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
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
            PolarHaptics.success()
            dismiss()
        } catch {
            PolarHaptics.error()
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }
}

// MARK: - Approve TV / Device Sign-In Sheet

private struct ApproveTvCodeSheet: View {
    @Bindable var model: AppModel
    let initialCode: String?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarL10n) private var polarL10n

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
                            .foregroundStyle(PolarColors.good)
                    }
                    .polarGroupedRow()
                } else if let deviceName {
                    Section {
                        VStack(alignment: .leading, spacing: 8) {
                            Text(PolarL10n.format("apple_settings.signInOnDevicePrompt", defaultValue: "Sign in on %1$@?", deviceName))
                                .font(.polar(.headline))
                                .foregroundStyle(PolarColors.ink)
                            Text(PolarL10n.format("apple_settings.deviceCodeLabel", defaultValue: "Code: %1$@", formatTvSignInCode(typed: codeInput)))
                                .font(.system(.subheadline, design: .monospaced))
                                .foregroundStyle(PolarColors.inkSecondary)
                            Text(PolarL10n.string("apple_settings.approveDeviceDisclaimer", defaultValue: "The device receives its own session; signing out there won't sign out this device. Only approve a device in front of you."))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        .padding(.vertical, 4)

                        Button {
                            Task { await respond(approve: true) }
                        } label: {
                            HStack {
                                Spacer()
                                if busy {
                                    ProgressView().tint(PolarColors.pillInk)
                                } else {
                                    Text(PolarL10n.string("apple_settings.approveSignInAction", defaultValue: "Approve Sign-In")).fontWeight(.semibold)
                                }
                                Spacer()
                            }
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle())
                        .disabled(busy)

                        Button(role: .destructive) {
                            Task { await respond(approve: false) }
                        } label: {
                            HStack {
                                Spacer()
                                Text(PolarL10n.string("apple_settings.declineAction", defaultValue: "Decline"))
                                Spacer()
                            }
                        }
                        .disabled(busy)
                    }
                    .polarGroupedRow()
                } else {
                    Section {
                        HStack {
                            TextField("ABCD-EFGH", text: $codeInput)
                                .font(.system(.title3, design: .monospaced).weight(.semibold))
                                .environment(\.layoutDirection, .leftToRight)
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
                                PolarPasteButton(title: PolarL10n.string("apple_settings.paste", defaultValue: "Paste")) {
                                    if let pasted = UIPasteboard.general.string {
                                        codeInput = formatTvSignInCode(typed: pasted)
                                    }
                                }
                            }
                        }

                        if typedInvalidCode {
                            Text(PolarL10n.string("apple_settings.invalidDeviceCodeHint", defaultValue: "That doesn't look like a valid device code. Check it and try again."))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.warning)
                        }

                        Button {
                            Task { await lookup() }
                        } label: {
                            HStack {
                                Spacer()
                                if busy {
                                    ProgressView().tint(PolarColors.ink)
                                } else {
                                    Text(L10n.Common.continue).fontWeight(.semibold)
                                }
                                Spacer()
                            }
                        }
                        .disabled(busy || !isValidTvSignInCode(typed: codeInput))
                    } header: {
                        PolarGroupedSectionHeader(PolarL10n.string("apple_settings.enterTvCodeHeader", defaultValue: "Enter the 8-Character Code Shown on Your TV"))
                    }
                    .polarGroupedRow()
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.danger)
                    }
                    .polarGroupedRow()
                }
            }
            .polarGroupedList()
            .id(polarL10n.layoutDirection)
            .navigationTitle(PolarL10n.string("apple_settings.signInTvTitle", defaultValue: "Sign In a TV"))
            .scrollDismissesKeyboard(.interactively)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(doneMessage == nil ? L10n.Common.cancel : L10n.Common.done) {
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
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
    }

    private func lookup() async {
        busy = true
        errorMessage = nil
        do {
            deviceName = try await model.lookUpTvCode(codeInput)
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }

    private func respond(approve: Bool) async {
        busy = true
        errorMessage = nil
        do {
            try await model.answerTvCode(codeInput, approve: approve)
            model.pendingTvCode = nil
            PolarHaptics.success()
            doneMessage = approve
                ? PolarL10n.string("apple_settings.tvSignInApprovedNotice", defaultValue: "Approved — the device will sign in within a few seconds.")
                : PolarL10n.string("apple_settings.tvSignInDeclinedNotice", defaultValue: "Sign-in request declined.")
        } catch {
            PolarHaptics.error()
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }
}
