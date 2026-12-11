import PolarFFI
import PolarKit
import SwiftUI

/// Native Profiles menu sheet, 4-digit PIN gate, Manage Profiles mode, and Edit Profile flow
/// driven by Rust `PolarClient` profiles and `avatarOptions()`.
struct ProfileSwitcherSheet: View {
    @Bindable var model: AppModel
    /// When `true` (e.g. post-sign-in handoff), PIN-locked profiles always require PIN verification
    /// even if the core pre-selected `profiles.first`, preventing silent PIN bypass.
    var postSignInSelection: Bool = false
    /// Optional completion hook invoked when profile selection completes (falls back to `dismiss()`).
    var onCompleted: (() -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.displayScale) private var displayScale
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n
    @Environment(\.profileSwitchCoordinator) private var switchCoordinator
    @Environment(\.titleDrawer) private var drawer

    @State private var managing = false
    @State private var editingProfile: AccountProfile?
    @State private var creatingProfile = false
    @State private var showingWatchParty = false
    @State private var pinGate: PinGateRequest?
    @State private var deferredPinGate: VerifiedPinGate?
    @State private var profileToDelete: AccountProfile?
    @State private var confirmingSignOut = false
    @State private var importLocalOnSwitch = false
    @State private var busy = false
    @State private var errorMessage: String?
    @State private var feedbackCount = 0
    @State private var postSignInPinVerified = false
    @State private var tileAvatarFrames: [String: CGRect] = [:]

    private struct VerifiedPinGate {
        let request: PinGateRequest
        let pin: String
    }

    private struct PinGateRequest: Identifiable {
        enum Purpose: Hashable {
            case switchTo
            case edit
            case delete
            case create
            case signOut
        }
        /// The profile whose PIN must be verified (the target itself, or a PIN-locked guardian for restricted/new profiles).
        let guardProfile: AccountProfile
        let targetProfile: AccountProfile?
        let purpose: Purpose

        var id: String { "\(guardProfile.id):\(targetProfile?.id ?? "new"):\(purpose)" }

        var title: String {
            switch purpose {
            case .switchTo: PolarL10n.string("apple_settings.profileLockTitle", defaultValue: "Profile Lock")
            case .edit: PolarL10n.string("apple_settings.verifyPinEditTitle", defaultValue: "Verify PIN to Edit")
            case .delete: PolarL10n.string("apple_settings.verifyPinDeleteTitle", defaultValue: "Verify PIN to Delete")
            case .create: PolarL10n.string("apple_settings.verifyPinCreateTitle", defaultValue: "Verify PIN to Add Profile")
            case .signOut: PolarL10n.string("apple_settings.verifyPinSignOutTitle", defaultValue: "Verify PIN to Sign Out")
            }
        }

        var subtitle: String {
            let targetName = targetProfile?.name ?? PolarL10n.string("apple_settings.thisProfile", defaultValue: "this profile")
            let isGuardian = targetProfile == nil || guardProfile.id != targetProfile?.id
            switch purpose {
            case .switchTo:
                return PolarL10n.string("apple_settings.profileLockSubtitle", defaultValue: "This profile is locked with a 4-digit PIN.")
            case .edit:
                return isGuardian
                    ? PolarL10n.format("apple_settings.verifyPinEditGuardian", defaultValue: "Enter %1$@'s PIN to edit \"%2$@\".", guardProfile.name, targetName)
                    : PolarL10n.format("apple_settings.verifyPinEditSelf", defaultValue: "Enter %1$@'s PIN before editing this profile.", targetName)
            case .delete:
                return isGuardian
                    ? PolarL10n.format("apple_settings.verifyPinDeleteGuardian", defaultValue: "Enter %1$@'s PIN to delete \"%2$@\".", guardProfile.name, targetName)
                    : PolarL10n.format("apple_settings.verifyPinDeleteSelf", defaultValue: "Enter %1$@'s PIN before deleting this profile.", targetName)
            case .create:
                return PolarL10n.format("apple_settings.verifyPinCreateSubtitle", defaultValue: "Enter %1$@'s PIN before adding a new profile.", guardProfile.name)
            case .signOut:
                return PolarL10n.format("apple_settings.verifyPinSignOutSubtitle", defaultValue: "Enter %1$@'s PIN to sign out of this account.", guardProfile.name)
            }
        }
    }

    private var needsPostSignInPinLock: Bool {
        guard postSignInSelection, !postSignInPinVerified else { return false }
        return model.activeProfile?.hasPin == true
    }

    private var isRegularWidth: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    private var sheetBackground: Color {
        colorScheme == .dark ? PolarColors.sheet : PolarColors.canvas
    }

    private var cardSurface: Color {
        colorScheme == .dark ? Color(polarHex: "#242427") : PolarColors.surface
    }

    private var activeProfileForHero: AccountProfile? {
        guard model.accountStatus.signedIn else { return nil }
        return model.activeProfile ?? model.accountStatus.profiles.first
    }

    private var otherProfiles: [AccountProfile] {
        guard model.accountStatus.signedIn else { return [] }
        guard let heroId = activeProfileForHero?.id else { return model.accountStatus.profiles }
        return model.accountStatus.profiles.filter { $0.id != heroId }
    }

    private var appVersionLabel: String {
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.25.0"
        let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "1"
        return PolarL10n.format("apple_settings.versionColonWithBuild", defaultValue: "Version: %1$@ (%2$@)", version, build)
    }

    private func finishDismiss() {
        if let onCompleted {
            onCompleted()
        } else {
            dismiss()
        }
    }

    private func guardProfileForManagement(of profile: AccountProfile) -> AccountProfile? {
        ProfileGuardPolicy.guardProfileForManagement(
            of: profile,
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        )
    }

    private func requestCreateProfile() {
        errorMessage = nil
        if let guardProf = ProfileGuardPolicy.guardProfileForCreation(
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        ) {
            pinGate = PinGateRequest(guardProfile: guardProf, targetProfile: nil, purpose: .create)
        } else {
            creatingProfile = true
        }
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                topBar

                ScrollView(showsIndicators: false) {
                    VStack(spacing: isCompactHeight ? 14 : 22) {
                        if needsPostSignInPinLock {
                            PolarNoticeCard(
                                icon: "lock.fill",
                                title: PolarL10n.string("apple_settings.chooseProfileTitle", defaultValue: "Choose Your Profile"),
                                message: PolarL10n.string("apple_settings.chooseProfileMessage", defaultValue: "Select an unlocked profile or enter a 4-digit PIN to continue."),
                                tint: PolarColors.ink
                            )
                        }

                        activeHeroCard

                        if model.accountStatus.signedIn {
                            if !otherProfiles.isEmpty || model.accountStatus.profiles.count < 5 {
                                otherProfilesStrip
                            }

                            if !model.accountStatus.profiles.isEmpty && !needsPostSignInPinLock {
                                manageProfilesPill
                            }

                            if managing && !needsPostSignInPinLock {
                                Toggle(
                                    PolarL10n.string("apple_settings.chooseProfileOnLaunch", defaultValue: "Choose Profile on Launch"),
                                    isOn: Binding(
                                        get: { model.chooseProfileOnLaunch },
                                        set: { newValue in
                                            PolarHaptics.selection()
                                            model.chooseProfileOnLaunch = newValue
                                        }
                                    )
                                )
                                .tint(accent)
                                .font(.polar(.subheadline))
                                .foregroundStyle(PolarColors.ink)
                                .padding(.horizontal, 16)
                                .padding(.vertical, 12)
                                .background(cardSurface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                                .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .top)))
                                .accessibilityIdentifier("profiles.chooseOnLaunch")
                            }

                            if !managing && !model.library.isEmpty && model.accountStatus.activeSpace == "local" {
                                Toggle(
                                    PolarL10n.string("apple_settings.copyGuestLibraryToggle", defaultValue: "Copy guest library into selected profile"),
                                    isOn: $importLocalOnSwitch
                                )
                                    .tint(accent)
                                    .font(.polar(.subheadline))
                                    .foregroundStyle(PolarColors.ink)
                                    .padding(.horizontal, 16)
                                    .padding(.vertical, 12)
                                    .background(cardSurface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                            }
                        }

                        if let errorMessage {
                            errorBanner(errorMessage)
                        }

                        if !postSignInSelection {
                            menuActionRows
                            Text(appVersionLabel)
                                .font(.polar(13, weight: .regular).monospacedDigit())
                                .foregroundStyle(PolarColors.inkTertiary)
                                .padding(.top, 2)
                        }
                    }
                    .frame(maxWidth: isRegularWidth ? 520 : .infinity)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 16)
                    .padding(.top, isCompactHeight ? 4 : 8)
                    .padding(.bottom, isCompactHeight ? 18 : 28)
                }
                .id(polarL10n.layoutDirection)
            }
            .background(sheetBackground.ignoresSafeArea())
            .toolbar(.hidden, for: .navigationBar)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .interactiveDismissDisabled(needsPostSignInPinLock)
            .task(id: "\(model.accountStatus.profiles.map { "\($0.id)|\($0.avatar)|\($0.name)" }.joined(separator: ","))|\(colorScheme == .light ? "L" : "D")|\(isRegularWidth)") {
                switchCoordinator?.prewarm(
                    profiles: model.accountStatus.profiles.map { (id: $0.id, name: $0.name, avatar: $0.avatar) },
                    scheme: colorScheme,
                    scale: displayScale,
                    isRegularWidth: isRegularWidth
                )
            }
            .sheet(isPresented: $creatingProfile) {
                ProfileEditorSheet(model: model, existing: nil)
                    .polarPreferences(model.appearancePreferences)
                    .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                    .tint(PolarColors.ink)
            }
            .sheet(item: $editingProfile) { profile in
                ProfileEditorSheet(model: model, existing: profile)
                    .polarPreferences(model.appearancePreferences)
                    .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                    .tint(PolarColors.ink)
            }
            .sheet(isPresented: $showingWatchParty) {
                WatchPartySheetView(
                    model: model,
                    onRequestShellModalDismiss: { finishDismiss() },
                    embeddedInProfileSheet: true
                )
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .sheet(item: $pinGate, onDismiss: {
                guard let verified = deferredPinGate else { return }
                deferredPinGate = nil
                switch verified.request.purpose {
                case .switchTo:
                    if let target = verified.request.targetProfile {
                        Task { await choose(target, verifiedPin: verified.pin, source: nil, dismissPinSheetUnderCover: false) }
                    }
                case .edit:
                    editingProfile = verified.request.targetProfile
                case .delete:
                    profileToDelete = verified.request.targetProfile
                case .create:
                    creatingProfile = true
                case .signOut:
                    confirmingSignOut = true
                }
            }) { request in
                ProfilePinEntrySheet(
                    profile: request.guardProfile,
                    model: model,
                    title: request.title,
                    subtitle: request.subtitle,
                    onVerified: { pin in
                        deferredPinGate = VerifiedPinGate(request: request, pin: pin)
                        pinGate = nil
                    },
                    onVerifiedWithAnchor: request.purpose == .switchTo ? { pin, avatarFrame in
                        guard let target = request.targetProfile else {
                            deferredPinGate = VerifiedPinGate(request: request, pin: pin)
                            pinGate = nil
                            return
                        }
                        if switchCoordinator != nil {
                            let source = avatarFrame.map {
                                ProfileSwitchCoordinator.SourceAnchor(frame: $0, cornerRatio: 0.5)
                            }
                            Task {
                                await choose(
                                    target,
                                    verifiedPin: pin,
                                    source: source,
                                    dismissPinSheetUnderCover: true
                                )
                            }
                        } else {
                            deferredPinGate = VerifiedPinGate(request: request, pin: pin)
                            pinGate = nil
                        }
                    } : nil
                )
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .confirmationDialog(
                PolarL10n.format(
                    "apple_settings.deleteProfileConfirmTitle",
                    defaultValue: "Delete \"%1$@\"?",
                    profileToDelete?.name ?? PolarL10n.string("apple_settings.profileFallbackName", defaultValue: "Profile")
                ),
                isPresented: Binding(
                    get: { profileToDelete != nil },
                    set: { if !$0 { profileToDelete = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_settings.deleteProfileAction", defaultValue: "Delete Profile"), role: .destructive) {
                    if let target = profileToDelete {
                        Task { await remove(target) }
                    }
                    profileToDelete = nil
                }
                Button(L10n.Common.cancel, role: .cancel) { profileToDelete = nil }
            } message: {
                Text(
                    PolarL10n.format(
                        "apple_settings.deleteProfileConfirmMessage",
                        defaultValue: "This permanently removes \"%1$@\" and its watch history. This can't be undone.",
                        profileToDelete?.name ?? PolarL10n.string("apple_settings.thisProfile", defaultValue: "this profile")
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.string("apple_settings.signOutConfirmTitle", defaultValue: "Sign Out of Polarity?"),
                isPresented: $confirmingSignOut,
                titleVisibility: .visible
            ) {
                Button(L10n.Account.signOut, role: .destructive) {
                    Task {
                        busy = true
                        await model.signOut(flushFirst: true)
                        busy = false
                        finishDismiss()
                    }
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_settings.signOutSwitcherMessage",
                        defaultValue: "Your local guest library stays on this device. Synced profiles and lists remain safely stored in your account."
                    )
                )
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.large])
        .presentationDragIndicator(.hidden)
        .presentationBackground(sheetBackground)
    }

    // MARK: - Top Bar

    private var topBar: some View {
        ZStack {
            Text(managing ? L10n.Profile.manageProfiles : L10n.Nav.profiles)
                .font(.polar(18, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .accessibilityAddTraits(.isHeader)

            HStack {
                if needsPostSignInPinLock {
                    Button(L10n.Account.signOut) {
                        Task {
                            busy = true
                            await model.signOut(flushFirst: false)
                            busy = false
                            finishDismiss()
                        }
                    }
                    .font(.polar(15, weight: .medium))
                    .foregroundStyle(PolarColors.ink)
                    .disabled(busy)
                }

                Spacer()

                if !needsPostSignInPinLock {
                    Button {
                        finishDismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.polar(15, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .frame(width: 38, height: 38)
                            .polarGlass(in: Circle(), interactive: true)
                            .frame(width: 44, height: 44)
                            .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.Common.close)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, isCompactHeight ? 8 : 14)
        .padding(.bottom, isCompactHeight ? 4 : 8)
    }

    // MARK: - Active Profile Hero Card

    @ViewBuilder
    private var activeHeroCard: some View {
        if let active = activeProfileForHero {
            let isKids = active.viewingLimit == 10 && active.hideUnrated
            let mustVerifyPin = active.hasPin && postSignInSelection && !postSignInPinVerified

            ZStack(alignment: isCompactHeight ? .trailing : .topTrailing) {
                Button {
                    if managing {
                        requestEdit(active)
                    } else if mustVerifyPin {
                        errorMessage = nil
                        pinGate = PinGateRequest(guardProfile: active, targetProfile: active, purpose: .switchTo)
                    } else if postSignInSelection {
                        Task { await choose(active, verifiedPin: nil) }
                    } else {
                        requestEdit(active)
                    }
                } label: {
                    if isCompactHeight {
                        HStack(spacing: 14) {
                            ZStack {
                                ProfileAvatarView(
                                    avatarID: active.avatar,
                                    name: active.name,
                                    size: 56,
                                    showBorder: false,
                                    cornerRadius: 12
                                )
                                if managing {
                                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                                        .fill(Color.black.opacity(0.32))
                                        .frame(width: 56, height: 56)
                                    Image(systemName: "pencil")
                                        .font(.polar(16, weight: .semibold))
                                        .foregroundStyle(.white)
                                        .frame(width: 30, height: 30)
                                        .background(Color.black.opacity(0.62), in: Circle())
                                        .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                                }
                            }

                            VStack(alignment: .leading, spacing: 4) {
                                Text(active.name)
                                    .font(.polar(20, weight: .bold))
                                    .foregroundStyle(PolarColors.ink)
                                    .lineLimit(1)

                                if isKids {
                                    Text(PolarL10n.string("apple_settings.kidsLimitBadge", defaultValue: "Kids · 10+"))
                                        .font(.polar(.caption2, weight: .semibold))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .padding(.horizontal, 8)
                                        .padding(.vertical, 2)
                                        .background(PolarColors.fill3, in: Capsule())
                                } else if let limit = active.viewingLimit {
                                    Text(PolarL10n.format("apple_settings.agesLimitShort", defaultValue: "Ages %1$lld+", Int64(limit)))
                                        .font(.polar(.caption2, weight: .medium))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                }
                            }

                            Spacer(minLength: 0)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, 12)
                        .padding(.leading, 14)
                        .padding(.trailing, !needsPostSignInPinLock ? 56 : 14)
                        .background(cardSurface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    } else {
                        VStack(spacing: 10) {
                            ZStack {
                                ProfileAvatarView(
                                    avatarID: active.avatar,
                                    name: active.name,
                                    size: 84,
                                    showBorder: false,
                                    cornerRadius: 16
                                )
                                if managing {
                                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                                        .fill(Color.black.opacity(0.32))
                                        .frame(width: 84, height: 84)
                                    Image(systemName: "pencil")
                                        .font(.polar(18, weight: .semibold))
                                        .foregroundStyle(.white)
                                        .frame(width: 38, height: 38)
                                        .background(Color.black.opacity(0.62), in: Circle())
                                        .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                                }
                            }

                            Text(active.name)
                                .font(.polar(23, weight: .bold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)

                            if isKids {
                                Text(PolarL10n.string("apple_settings.kidsLimitBadge", defaultValue: "Kids · 10+"))
                                    .font(.polar(.caption2, weight: .semibold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 2)
                                    .background(PolarColors.fill3, in: Capsule())
                            } else if let limit = active.viewingLimit {
                                Text(PolarL10n.format("apple_settings.agesLimitShort", defaultValue: "Ages %1$lld+", Int64(limit)))
                                    .font(.polar(.caption2, weight: .medium))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 22)
                        .padding(.horizontal, 16)
                        .background(cardSurface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    }
                }
                .buttonStyle(.plain)
                .disabled(busy)
                .accessibilityLabel(tileAccessibilityLabel(active, isActive: !postSignInSelection))
                .contextMenu {
                    Button {
                        requestEdit(active)
                    } label: {
                        Label(PolarL10n.string("apple_settings.editProfileAction", defaultValue: "Edit Profile"), systemImage: "pencil")
                    }
                    if model.accountStatus.profiles.count > 1 {
                        Button(role: .destructive) {
                            requestDelete(active)
                        } label: {
                            Label(PolarL10n.string("apple_settings.deleteProfileAction", defaultValue: "Delete Profile"), systemImage: "trash")
                        }
                    }
                }

                if !needsPostSignInPinLock {
                    Button {
                        requestEdit(active)
                    } label: {
                        Image(systemName: "pencil")
                            .font(.polar(18, weight: .medium))
                            .foregroundStyle(PolarColors.ink)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .disabled(busy)
                    .padding(.top, isCompactHeight ? 0 : 6)
                    .padding(.trailing, isCompactHeight ? 8 : 6)
                    .accessibilityLabel(
                        PolarL10n.format("apple_settings.editNamedProfileAccessibility", defaultValue: "Edit %1$@", active.name)
                    )
                }
            }
        } else {
            // Signed-out Guest hero card (matching Netflix Guest card style)
            Button {
                finishDismiss()
                model.showingSignIn = true
            } label: {
                if isCompactHeight {
                    HStack(spacing: 14) {
                        ProfileAvatarView(
                            avatarID: "guest",
                            name: L10n.Account.guestMode,
                            size: 56,
                            showBorder: false,
                            cornerRadius: 12
                        )

                        VStack(alignment: .leading, spacing: 3) {
                            Text(L10n.Account.guestMode)
                                .font(.polar(20, weight: .bold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)

                            Text(PolarL10n.string("apple_settings.guestSyncSubtitle", defaultValue: "Sign in to sync profiles, library & progress"))
                                .font(.polar(13, weight: .regular))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .multilineTextAlignment(.leading)
                        }

                        Spacer(minLength: 0)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 12)
                    .padding(.horizontal, 14)
                    .background(cardSurface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                } else {
                    VStack(spacing: 10) {
                        ProfileAvatarView(
                            avatarID: "guest",
                            name: L10n.Account.guestMode,
                            size: 84,
                            showBorder: false,
                            cornerRadius: 16
                        )

                        Text(L10n.Account.guestMode)
                            .font(.polar(23, weight: .bold))
                            .foregroundStyle(PolarColors.ink)

                        Text(PolarL10n.string("apple_settings.guestSyncSubtitle", defaultValue: "Sign in to sync profiles, library & progress"))
                            .font(.polar(13, weight: .regular))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 22)
                    .padding(.horizontal, 16)
                    .background(cardSurface, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                }
            }
            .buttonStyle(.plain)
            .accessibilityLabel(PolarL10n.string("apple_settings.guestProfileTapAccessibility", defaultValue: "Guest profile, tap to sign in"))
        }
    }

    // MARK: - Other Profiles + Add Profile Row

    private var otherProfilesRowContent: some View {
        HStack(alignment: .top, spacing: 18) {
            ForEach(otherProfiles, id: \.id) { profile in
                otherProfileTile(profile)
            }

            if model.accountStatus.profiles.count < 5 {
                Button {
                    requestCreateProfile()
                } label: {
                    VStack(spacing: 8) {
                        ZStack {
                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                .fill(cardSurface)
                                .frame(width: 64, height: 64)
                            Image(systemName: "plus")
                                .font(.polar(24, weight: .regular))
                                .foregroundStyle(PolarColors.ink)
                        }
                        Text(L10n.Profile.addProfile)
                            .font(.polar(13, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .lineLimit(1)
                    }
                    .frame(minWidth: 68)
                }
                .buttonStyle(PolarIconPressStyle())
                .disabled(busy)
                .accessibilityLabel(L10n.Profile.addProfile)
            }
        }
        .padding(.horizontal, 4)
    }

    private var otherProfilesStrip: some View {
        ViewThatFits(in: .horizontal) {
            otherProfilesRowContent
                .frame(maxWidth: .infinity, alignment: .center)

            ScrollView(.horizontal, showsIndicators: false) {
                otherProfilesRowContent
            }
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        }
    }

    private func otherProfileTile(_ profile: AccountProfile) -> some View {
        let mustVerifyPin = profile.hasPin
        let isHandedOff = switchCoordinator?.handoffProfileID == profile.id

        return Button {
            if managing {
                requestEdit(profile)
            } else if mustVerifyPin {
                errorMessage = nil
                pinGate = PinGateRequest(guardProfile: profile, targetProfile: profile, purpose: .switchTo)
            } else {
                let source = tileAvatarFrames[profile.id].map {
                    ProfileSwitchCoordinator.SourceAnchor(frame: $0, cornerRatio: 0.1875)
                }
                Task { await choose(profile, verifiedPin: nil, source: source, dismissPinSheetUnderCover: false) }
            }
        } label: {
            VStack(spacing: 8) {
                ZStack(alignment: .bottomTrailing) {
                    ProfileAvatarView(
                        avatarID: profile.avatar,
                        name: profile.name,
                        size: 64,
                        showBorder: false,
                        cornerRadius: 12
                    )
                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { rect in
                        if rect.width > 4, rect.height > 4 {
                            tileAvatarFrames[profile.id] = rect
                        }
                    }
                    .opacity(isHandedOff ? 0 : 1)
                    .animation(nil, value: isHandedOff)

                    if managing {
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .fill(Color.black.opacity(0.35))
                            .frame(width: 64, height: 64)
                            .overlay(
                                Image(systemName: "pencil")
                                    .font(.polar(16, weight: .semibold))
                                    .foregroundStyle(.white)
                                    .frame(width: 32, height: 32)
                                    .background(Color.black.opacity(0.62), in: Circle())
                                    .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                            )
                    } else if profile.hasPin && !isHandedOff {
                        Image(systemName: "lock.fill")
                            .font(.polar(10, weight: .bold))
                            .foregroundStyle(.white)
                            .frame(width: 20, height: 20)
                            .background(Color.black.opacity(0.75), in: Circle())
                            .offset(x: 3, y: 3)
                    }
                }

                Text(profile.name)
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                    .frame(maxWidth: 74)
            }
            .frame(minWidth: 68)
        }
        .buttonStyle(PolarIconPressStyle())
        .disabled(busy || (switchCoordinator?.isActive == true))
        .simultaneousGesture(
            DragGesture(minimumDistance: 0)
                .onChanged { _ in PolarHaptics.prepareSelection() }
        )
        .accessibilityLabel(tileAccessibilityLabel(profile, isActive: false))
        .contextMenu {
            Button {
                requestEdit(profile)
            } label: {
                Label(PolarL10n.string("apple_settings.editProfileAction", defaultValue: "Edit Profile"), systemImage: "pencil")
            }
            if model.accountStatus.profiles.count > 1 {
                Button(role: .destructive) {
                    requestDelete(profile)
                } label: {
                    Label(PolarL10n.string("apple_settings.deleteProfileAction", defaultValue: "Delete Profile"), systemImage: "trash")
                }
            }
        }
    }

    private var manageProfilesPill: some View {
        Button {
            withAnimation(reduceMotion ? nil : PolarMotion.ui) {
                managing.toggle()
            }
            feedbackCount += 1
        } label: {
            Text(managing ? L10n.Common.done : L10n.Profile.manageProfiles)
                .font(.polar(15, weight: .semibold))
                .foregroundStyle(managing ? PolarColors.pillInk : PolarColors.ink)
                .padding(.horizontal, 24)
                .frame(minWidth: 96, minHeight: 40)
                .background(managing ? PolarColors.pillLight : PolarColors.fill3, in: Capsule())
                .contentShape(Capsule())
                .animation(reduceMotion ? nil : PolarMotion.ui, value: managing)
        }
        .buttonStyle(PolarPressStyle())
        .disabled(busy)
    }

    // MARK: - Stacked Menu Rows (Matching Netflix Sheet)

    private var menuActionRows: some View {
        VStack(spacing: 10) {
            profileMenuRow(
                icon: "gearshape",
                title: PolarL10n.string("apple_settings.appSettingsRow", defaultValue: "App Settings"),
                accessibilityID: "profiles.appSettings"
            ) {
                finishDismiss()
                model.showingSettings = true
            }

            if model.accountStatus.signedIn {
                profileMenuRow(
                    icon: "person",
                    title: L10n.Settings.Section.account,
                    showWarningDot: model.accountStatus.hasUnopenedSecrets,
                    accessibilityID: "profiles.account"
                ) {
                    finishDismiss()
                    model.pendingSettingsRoute = "account"
                    model.showingSettings = true
                }
            }

            profileMenuRow(
                icon: "person.2",
                title: L10n.Social.watchParty,
                accessibilityID: "profiles.watchParty"
            ) {
                showingWatchParty = true
            }

            if model.accountStatus.signedIn {
                profileMenuRow(
                    icon: "rectangle.portrait.and.arrow.right",
                    title: L10n.Account.signOut,
                    accessibilityID: "profiles.signOut"
                ) {
                    requestSignOut()
                }
            } else {
                profileMenuRow(
                    icon: "person.crop.circle.badge.plus",
                    title: L10n.Account.signIn,
                    accessibilityID: "profiles.signIn"
                ) {
                    finishDismiss()
                    model.showingSignIn = true
                }
            }
        }
        .padding(.top, 2)
    }

    private func profileMenuRow(
        icon: String,
        title: String,
        showWarningDot: Bool = false,
        accessibilityID: String,
        action: @escaping () -> Void
    ) -> some View {
        Button {
            PolarHaptics.selection()
            action()
        } label: {
            HStack(spacing: 14) {
                Image(systemName: icon)
                    .font(.polar(19, weight: .regular))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 24, alignment: .center)

                Text(title)
                    .font(.polar(16, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)

                Spacer()

                if showWarningDot {
                    Circle()
                        .fill(PolarColors.warning)
                        .frame(width: 8, height: 8)
                }

                Image(systemName: "chevron.forward")
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(.horizontal, 16)
            .frame(maxWidth: .infinity, minHeight: 54)
            .background(cardSurface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
        .buttonStyle(PolarPressStyle(scale: 0.99, pressedOpacity: 0.82))
        .disabled(busy)
        .accessibilityIdentifier(accessibilityID)
    }

    private func errorBanner(_ message: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(PolarColors.danger)
            Text(message)
                .font(.polar(.caption))
                .foregroundStyle(PolarColors.danger)
            Spacer()
            Button {
                self.errorMessage = nil
            } label: {
                Image(systemName: "xmark")
                    .font(.polar(.caption2, weight: .bold))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .frame(width: 44, height: 44)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(PolarL10n.string("apple_settings.dismissError", defaultValue: "Dismiss Error"))
        }
        .padding(.leading, 14)
        .padding(.trailing, 4)
        .padding(.vertical, 4)
        .background(PolarColors.danger.opacity(0.14), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func requestEdit(_ profile: AccountProfile) {
        errorMessage = nil
        if let guardProf = guardProfileForManagement(of: profile) {
            pinGate = PinGateRequest(guardProfile: guardProf, targetProfile: profile, purpose: .edit)
        } else {
            editingProfile = profile
        }
    }

    private func requestDelete(_ profile: AccountProfile) {
        errorMessage = nil
        if let guardProf = guardProfileForManagement(of: profile) {
            pinGate = PinGateRequest(guardProfile: guardProf, targetProfile: profile, purpose: .delete)
        } else {
            profileToDelete = profile
        }
    }

    private func requestSignOut() {
        errorMessage = nil
        if ViewingLimit.active(for: model).isRestricted {
            if let guardProf = ProfileGuardPolicy.guardProfileForAccountManage(
                profiles: model.accountStatus.profiles,
                activeProfile: model.activeProfile
            ) {
                pinGate = PinGateRequest(guardProfile: guardProf, targetProfile: model.activeProfile, purpose: .signOut)
            } else {
                PolarHaptics.error()
                errorMessage = PolarL10n.string(
                    "apple_settings.signOutRestrictedNoGuardianError",
                    defaultValue: "Sign Out requires a Guardian PIN on an unrestricted profile. Switch to an unrestricted profile to sign out."
                )
            }
        } else {
            confirmingSignOut = true
        }
    }

    private func tileAccessibilityLabel(_ profile: AccountProfile, isActive: Bool) -> String {
        var parts = [
            managing
                ? PolarL10n.format("apple_settings.editNamedProfileAccessibility", defaultValue: "Edit %1$@", profile.name)
                : profile.name
        ]
        if isActive {
            parts.append(PolarL10n.string("apple_settings.activeProfileAccessibility", defaultValue: "Active profile"))
        }
        if profile.hasPin {
            parts.append(PolarL10n.string("apple_settings.pinProtectedAccessibility", defaultValue: "PIN protected"))
        }
        if let limit = profile.viewingLimit {
            parts.append(PolarL10n.format("apple_settings.agesAndUpAccessibility", defaultValue: "Ages %1$lld and up", Int64(limit)))
        }
        return parts.joined(separator: ", ")
    }

    private func choose(
        _ profile: AccountProfile,
        verifiedPin: String?,
        source: ProfileSwitchCoordinator.SourceAnchor? = nil,
        dismissPinSheetUnderCover: Bool = false
    ) async {
        // Already active profile needs no switch unless post-sign-in handoff just verified PIN.
        if profile.id == model.accountStatus.activeProfileId {
            if postSignInSelection {
                if profile.hasPin && verifiedPin == nil {
                    pinGate = PinGateRequest(guardProfile: profile, targetProfile: profile, purpose: .switchTo)
                    return
                }
                postSignInPinVerified = true
                if let switchCoordinator {
                    busy = true
                    errorMessage = nil
                    switchCoordinator.begin(
                        profileID: profile.id,
                        profileName: profile.name,
                        avatarID: profile.avatar,
                        model: model,
                        source: source,
                        importLocal: importLocalOnSwitch,
                        pin: verifiedPin,
                        scheme: colorScheme,
                        reduced: reduceMotion,
                        displayScale: displayScale,
                        isRegularWidth: isRegularWidth,
                        targetTab: { model.selectedTab },
                        underCover: {
                            if dismissPinSheetUnderCover {
                                pinGate = nil
                            }
                            if drawer?.isPresented == true {
                                drawer?.finishClose()
                            }
                            finishDismiss()
                            busy = false
                        },
                        failed: { message in
                            if dismissPinSheetUnderCover {
                                pinGate = nil
                            }
                            errorMessage = message
                            busy = false
                        }
                    )
                    return
                }
                PolarHaptics.success()
            }
            finishDismiss()
            return
        }

        if let switchCoordinator {
            busy = true
            errorMessage = nil
            switchCoordinator.begin(
                profileID: profile.id,
                profileName: profile.name,
                avatarID: profile.avatar,
                model: model,
                source: source,
                importLocal: importLocalOnSwitch,
                pin: verifiedPin,
                scheme: colorScheme,
                reduced: reduceMotion,
                displayScale: displayScale,
                isRegularWidth: isRegularWidth,
                targetTab: { model.selectedTab },
                underCover: {
                    if dismissPinSheetUnderCover {
                        pinGate = nil
                    }
                    postSignInPinVerified = true
                    if drawer?.isPresented == true {
                        drawer?.finishClose()
                    }
                    finishDismiss()
                    busy = false
                },
                failed: { message in
                    if dismissPinSheetUnderCover {
                        pinGate = nil
                    }
                    errorMessage = message
                    busy = false
                }
            )
            return
        }

        busy = true
        errorMessage = nil
        do {
            try await model.selectProfile(id: profile.id, importLocal: importLocalOnSwitch, pin: verifiedPin)
            postSignInPinVerified = true
            feedbackCount += 1
            PolarHaptics.success()
            finishDismiss()
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }

    private func remove(_ profile: AccountProfile) async {
        busy = true
        errorMessage = nil
        do {
            try await model.deleteProfile(id: profile.id)
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }
}

extension AccountProfile: @retroactive Identifiable {}

// MARK: - 4-Digit Profile PIN Entry Sheet (Shared by Profile Switcher, Account, and Settings ManageGate)

struct ProfilePinEntrySheet: View {
    let profile: AccountProfile
    @Bindable var model: AppModel
    var title: String? = nil
    var subtitle: String? = nil
    let onVerified: (String) -> Void
    /// Optional switch-curtain callback receiving both the verified PIN and the global frame of the
    /// circular avatar in this PIN sheet so the switch stage can launch immediately without dismissal lag.
    var onVerifiedWithAnchor: ((String, CGRect?) -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.motionReduced) private var reduceMotion
    @State private var digits = ""
    @State private var errorMessage: String?
    @State private var lockoutSecondsRemaining = 0
    @State private var hapticCount = 0
    @State private var verifying = false
    @State private var verifyTask: Task<Void, Never>?
    @State private var headerAvatarFrame: CGRect?

    private var effectiveTitle: String {
        title ?? PolarL10n.string("apple_settings.profileLockTitle", defaultValue: "Profile Lock")
    }

    private var effectiveSubtitle: String {
        subtitle ?? PolarL10n.string("apple_settings.profileLockSubtitle", defaultValue: "This profile is locked with a 4-digit PIN.")
    }

    private let rows: [[String]] = [
        ["1", "2", "3"],
        ["4", "5", "6"],
        ["7", "8", "9"],
        ["", "0", "delete"],
    ]

    private var isLockedOut: Bool {
        lockoutSecondsRemaining > 0
    }

    private var lockoutBannerMessage: String {
        let totalSeconds = max(1, lockoutSecondsRemaining)
        if totalSeconds < 60 {
            return PolarL10n.format(
                "apple_settings.pinTryAgainSeconds",
                defaultValue: totalSeconds == 1 ? "Try again in %1$lld second." : "Try again in %1$lld seconds.",
                Int64(totalSeconds)
            )
        }
        let minutes = Int(ceil(Double(totalSeconds) / 60.0))
        return PolarL10n.format(
            "apple_settings.pinTryAgainMinutes",
            defaultValue: minutes == 1 ? "Try again in %1$lld minute." : "Try again in %1$lld minutes.",
            Int64(minutes)
        )
    }

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    var body: some View {
        VStack(spacing: 0) {
            pinHeaderBar

            GeometryReader { geo in
                ScrollView(showsIndicators: false) {
                    Group {
                        if isCompactHeight {
                            HStack(alignment: .center, spacing: 24) {
                                VStack(spacing: 12) {
                                    pinEntryHeader(avatarSize: 52, compact: true)
                                    pinEntryDotsAndStatus
                                }
                                .frame(maxWidth: 300)

                                pinEntryKeypad(buttonSize: 54, rowSpacing: 10, columnSpacing: 14)
                            }
                            .padding(.horizontal, 24)
                            .padding(.vertical, 8)
                        } else {
                            VStack(spacing: 24) {
                                Spacer(minLength: 8)
                                pinEntryHeader(avatarSize: 72, compact: false)
                                pinEntryDotsAndStatus
                                pinEntryKeypad(buttonSize: 72, rowSpacing: 14, columnSpacing: 22)
                                Spacer(minLength: 16)
                            }
                            .padding(.horizontal, 24)
                            .padding(.bottom, 12)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .frame(minHeight: geo.size.height)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PolarColors.sheet.ignoresSafeArea())
        .sensoryFeedback(.selection, trigger: hapticCount)
        .tint(PolarColors.ink)
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
        .onAppear {
            syncLockoutState()
        }
        .onChange(of: model.pinLimiter.record(for: profile.id)) { _, _ in
            syncLockoutState()
        }
        .task(id: isLockedOut) {
            guard isLockedOut else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                if Task.isCancelled { break }
                syncLockoutState()
                if !isLockedOut { break }
            }
        }
        .onDisappear {
            verifyTask?.cancel()
            verifyTask = nil
        }
    }

    private func pinEntryHeader(avatarSize: CGFloat, compact: Bool) -> some View {
        let titleStyle: Font.TextStyle = compact ? .headline : .title3
        let subtitleStyle: Font.TextStyle = compact ? .footnote : .subheadline
        return VStack(spacing: compact ? 8 : 12) {
            ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: avatarSize, showBorder: false)
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { rect in
                    if rect.width > 4, rect.height > 4 {
                        headerAvatarFrame = rect
                    }
                }
            Text(L10n.Profile.Pin.enter(name: profile.name))
                .font(.polar(titleStyle, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .multilineTextAlignment(.center)
            Text(effectiveSubtitle)
                .font(.polar(subtitleStyle))
                .foregroundStyle(PolarColors.inkSecondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private var pinEntryDotsAndStatus: some View {
        if isLockedOut {
            PolarNoticeCard(
                icon: "lock.slash.fill",
                title: PolarL10n.string("apple_settings.tooManyAttemptsTitle", defaultValue: "Too Many Attempts"),
                message: lockoutBannerMessage,
                tint: PolarColors.warning
            )
            .accessibilityLabel(
                PolarL10n.format("apple_settings.tooManyAttemptsAccessibility", defaultValue: "Too many attempts. %1$@", lockoutBannerMessage)
            )
        } else {
            VStack(spacing: isCompactHeight ? 8 : 12) {
                HStack(spacing: 18) {
                    ForEach(0..<4, id: \.self) { index in
                        let filled = index < digits.count
                        Circle()
                            .fill(filled ? PolarColors.ink : PolarColors.surfaceElevated)
                            .frame(width: 15, height: 15)
                            .overlay(
                                Circle()
                                    .strokeBorder(
                                        errorMessage != nil
                                            ? PolarColors.danger
                                            : (filled ? PolarColors.ink : PolarColors.hairlineStrong),
                                        lineWidth: 1.5
                                    )
                            )
                            .scaleEffect(filled && !reduceMotion ? 1.08 : 1.0)
                            .animation(reduceMotion ? nil : .spring(duration: 0.16, bounce: 0.2), value: filled)
                    }
                }
                .environment(\.layoutDirection, .leftToRight)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(
                    PolarL10n.format("apple_settings.pinDigitsEnteredAccessibility", defaultValue: "%1$lld of 4 digits entered", Int64(digits.count))
                )
                .padding(.vertical, 2)

                ZStack {
                    if verifying {
                        HStack(spacing: 6) {
                            ProgressView()
                                .tint(PolarColors.ink)
                                .controlSize(.small)
                            Text(PolarL10n.string("apple_settings.verifyingPin", defaultValue: "Verifying PIN…"))
                                .font(.polar(.caption, weight: .medium))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    } else if let errorMessage {
                        Text(errorMessage)
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(PolarColors.danger)
                            .multilineTextAlignment(.center)
                    }
                }
                .frame(minHeight: 20)
            }
        }
    }

    private func pinEntryKeypad(buttonSize: CGFloat, rowSpacing: CGFloat, columnSpacing: CGFloat) -> some View {
        VStack(spacing: rowSpacing) {
            ForEach(rows, id: \.self) { row in
                HStack(spacing: columnSpacing) {
                    ForEach(row, id: \.self) { key in
                        keypadButton(for: key, size: buttonSize)
                    }
                }
            }
        }
        .environment(\.layoutDirection, .leftToRight)
        .opacity(isLockedOut ? 0.38 : 1.0)
    }

    private var pinHeaderBar: some View {
        ZStack {
            Text(effectiveTitle)
                .font(.polar(17, weight: .semibold))
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)
                .padding(.horizontal, 56)

            HStack {
                Button {
                    dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: 38, height: 38)
                        .polarGlass(in: Circle(), interactive: true)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L10n.Common.cancel)

                Spacer()
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, isCompactHeight ? 8 : 16)
        .padding(.bottom, isCompactHeight ? 4 : 8)
    }

    @ViewBuilder
    private func keypadButton(for key: String, size: CGFloat = 72) -> some View {
        let isCompactKey = size < 64
        let deleteStyle: Font.TextStyle = isCompactKey ? .body : .title3
        let digitStyle: Font.TextStyle = isCompactKey ? .title3 : .title2
        if key.isEmpty {
            Color.clear
                .frame(width: size, height: size)
        } else if key == "delete" {
            Button {
                guard !verifying, !isLockedOut else { return }
                if !digits.isEmpty {
                    digits.removeLast()
                    errorMessage = nil
                    hapticCount += 1
                }
            } label: {
                Image(systemName: "delete.left")
                    .font(.polar(deleteStyle, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: size, height: size)
                    .background(PolarColors.fill2, in: Circle())
            }
            .buttonStyle(PolarPressStyle())
            .disabled(digits.isEmpty || verifying || isLockedOut)
            .accessibilityLabel(PolarL10n.string("apple_settings.deleteDigitAccessibility", defaultValue: "Delete Digit"))
        } else {
            Button {
                appendDigit(key)
            } label: {
                Text(key)
                    .font(.polar(digitStyle, weight: .semibold).monospacedDigit())
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: size, height: size)
                    .background(PolarColors.fill3, in: Circle())
            }
            .buttonStyle(PolarPressStyle())
            .disabled(verifying || isLockedOut)
            .accessibilityLabel(key)
        }
    }

    private func syncLockoutState() {
        let remaining = model.pinLimiter.remainingLockoutSeconds(for: profile.id)
        let rounded = remaining > 0 ? max(1, Int(ceil(remaining))) : 0
        if lockoutSecondsRemaining != rounded {
            lockoutSecondsRemaining = rounded
        }
        if rounded > 0 {
            digits = ""
            errorMessage = nil
        }
    }

    private func appendDigit(_ digit: String) {
        syncLockoutState()
        guard !verifying, !isLockedOut, digits.count < 4 else { return }
        errorMessage = nil
        digits.append(digit)
        hapticCount += 1

        if digits.count == 4 {
            let candidate = digits
            let profileId = profile.id

            guard isValidProfilePin(pin: candidate) else {
                PolarHaptics.error()
                errorMessage = PolarL10n.string("apple_settings.enterValidPin", defaultValue: "Enter a valid 4-digit PIN.")
                digits = ""
                return
            }

            if model.pinLimiter.isLockedOut(for: profileId) {
                syncLockoutState()
                return
            }

            verifying = true
            verifyTask?.cancel()
            verifyTask = Task {
                let valid = await model.verifyProfilePinAsync(profileId: profileId, pin: candidate)
                guard !Task.isCancelled else { return }
                verifying = false
                if valid {
                    model.pinLimiter.clear(for: profileId)
                    if let onVerifiedWithAnchor {
                        onVerifiedWithAnchor(candidate, headerAvatarFrame)
                    } else {
                        PolarHaptics.success()
                        onVerified(candidate)
                    }
                } else {
                    let record = model.pinLimiter.recordFailure(for: profileId)
                    PolarHaptics.error()
                    digits = ""
                    syncLockoutState()
                    if !isLockedOut {
                        let remainingFree = max(0, PinAttemptLimiter.freeTries - record.fails)
                        if remainingFree > 0 {
                            errorMessage = PolarL10n.format(
                                "apple_settings.pinTriesLeft",
                                defaultValue: remainingFree == 1
                                    ? "Incorrect PIN. %1$lld try left before cooldown."
                                    : "Incorrect PIN. %1$lld tries left before cooldown.",
                                Int64(remainingFree)
                            )
                        } else {
                            errorMessage = PolarL10n.string("apple_settings.incorrectPinTryAgain", defaultValue: "Incorrect PIN. Try again.")
                        }
                    }
                }
            }
        }
    }
}

// MARK: - 4-Digit Profile PIN Setup Sheet (2-step Enter + Confirm)

private struct ProfilePinSetupSheet: View {
    let profile: AccountProfile
    let isChanging: Bool
    let onSavePin: (String) async -> String?

    @Environment(\.dismiss) private var dismiss
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.motionReduced) private var reduceMotion
    @State private var firstPin: String?
    @State private var digits = ""
    @State private var saving = false
    @State private var errorMessage: String?
    @State private var hapticCount = 0

    private let rows: [[String]] = [
        ["1", "2", "3"],
        ["4", "5", "6"],
        ["7", "8", "9"],
        ["", "0", "delete"],
    ]

    private var heading: String {
        if firstPin == nil {
            return isChanging
                ? PolarL10n.string("apple_settings.chooseNewPinTitle", defaultValue: "Choose a New PIN")
                : PolarL10n.string("apple_settings.createPinTitle", defaultValue: "Create a 4-Digit PIN")
        }
        return PolarL10n.string("apple_settings.confirmPinTitle", defaultValue: "Confirm PIN")
    }

    private var caption: String {
        if firstPin == nil {
            return PolarL10n.format("apple_settings.pinAskedOnSwitchCaption", defaultValue: "Asked whenever someone switches to %1$@.", profile.name)
        }
        return PolarL10n.string("apple_settings.reenterPinCaption", defaultValue: "Re-enter the same 4 digits to confirm.")
    }

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    var body: some View {
        VStack(spacing: 0) {
            setupHeaderBar

            GeometryReader { geo in
                ScrollView(showsIndicators: false) {
                    Group {
                        if isCompactHeight {
                            HStack(alignment: .center, spacing: 24) {
                                VStack(spacing: 12) {
                                    pinSetupHeader(avatarSize: 52, compact: true)
                                    pinSetupDotsAndStatus
                                }
                                .frame(maxWidth: 300)

                                pinSetupKeypad(buttonSize: 54, rowSpacing: 10, columnSpacing: 14)
                            }
                            .padding(.horizontal, 24)
                            .padding(.vertical, 8)
                        } else {
                            VStack(spacing: 24) {
                                Spacer(minLength: 8)
                                pinSetupHeader(avatarSize: 72, compact: false)
                                pinSetupDotsAndStatus
                                pinSetupKeypad(buttonSize: 72, rowSpacing: 14, columnSpacing: 22)
                                Spacer(minLength: 16)
                            }
                            .padding(.horizontal, 24)
                            .padding(.bottom, 12)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .frame(minHeight: geo.size.height)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PolarColors.sheet.ignoresSafeArea())
        .sensoryFeedback(.selection, trigger: hapticCount)
        .tint(PolarColors.ink)
        .presentationDetents([.large])
        .presentationDragIndicator(.visible)
        .presentationBackground(PolarColors.sheet)
    }

    private func pinSetupHeader(avatarSize: CGFloat, compact: Bool) -> some View {
        let titleStyle: Font.TextStyle = compact ? .headline : .title3
        let captionStyle: Font.TextStyle = compact ? .footnote : .subheadline
        return VStack(spacing: compact ? 8 : 12) {
            ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: avatarSize, showBorder: false)
            Text(heading)
                .font(.polar(titleStyle, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .multilineTextAlignment(.center)
            Text(caption)
                .font(.polar(captionStyle))
                .foregroundStyle(PolarColors.inkSecondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var pinSetupDotsAndStatus: some View {
        VStack(spacing: isCompactHeight ? 8 : 12) {
            HStack(spacing: 18) {
                ForEach(0..<4, id: \.self) { index in
                    let filled = index < digits.count
                    Circle()
                        .fill(filled ? PolarColors.ink : PolarColors.surfaceElevated)
                        .frame(width: 15, height: 15)
                        .overlay(
                            Circle()
                                .strokeBorder(
                                    errorMessage != nil
                                        ? PolarColors.danger
                                        : (filled ? PolarColors.ink : PolarColors.hairlineStrong),
                                    lineWidth: 1.5
                                )
                        )
                        .scaleEffect(filled && !reduceMotion ? 1.08 : 1.0)
                        .animation(reduceMotion ? nil : .spring(duration: 0.16, bounce: 0.2), value: filled)
                }
            }
            .environment(\.layoutDirection, .leftToRight)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(
                PolarL10n.format("apple_settings.pinDigitsEnteredAccessibility", defaultValue: "%1$lld of 4 digits entered", Int64(digits.count))
            )
            .padding(.vertical, 2)

            ZStack {
                if saving {
                    HStack(spacing: 6) {
                        ProgressView()
                            .tint(PolarColors.ink)
                            .controlSize(.small)
                        Text(PolarL10n.string("apple_settings.savingPin", defaultValue: "Saving PIN…"))
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                } else if let errorMessage {
                    Text(errorMessage)
                        .font(.polar(.caption, weight: .medium))
                        .foregroundStyle(PolarColors.danger)
                        .multilineTextAlignment(.center)
                }
            }
            .frame(minHeight: 20)
        }
    }

    private func pinSetupKeypad(buttonSize: CGFloat, rowSpacing: CGFloat, columnSpacing: CGFloat) -> some View {
        VStack(spacing: rowSpacing) {
            ForEach(rows, id: \.self) { row in
                HStack(spacing: columnSpacing) {
                    ForEach(row, id: \.self) { key in
                        keypadButton(for: key, size: buttonSize)
                    }
                }
            }
        }
        .environment(\.layoutDirection, .leftToRight)
        .disabled(saving)
    }

    private var setupHeaderBar: some View {
        ZStack {
            Text(isChanging ? PolarL10n.string("apple_settings.changePinTitle", defaultValue: "Change PIN") : L10n.Profile.Pin.set)
                .font(.polar(17, weight: .semibold))
                .foregroundStyle(PolarColors.ink)
                .lineLimit(1)
                .padding(.horizontal, 84)

            HStack {
                Button {
                    dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: 38, height: 38)
                        .polarGlass(in: Circle(), interactive: true)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(saving)
                .accessibilityLabel(L10n.Common.cancel)

                Spacer()

                if firstPin != nil {
                    Button {
                        firstPin = nil
                        digits = ""
                        errorMessage = nil
                    } label: {
                        Text(PolarL10n.string("apple_settings.startOverAction", defaultValue: "Start Over"))
                            .font(.polar(14, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(PolarColors.fill3, in: Capsule())
                    }
                    .buttonStyle(PolarPressStyle())
                    .disabled(saving)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, isCompactHeight ? 8 : 16)
        .padding(.bottom, isCompactHeight ? 4 : 8)
    }

    @ViewBuilder
    private func keypadButton(for key: String, size: CGFloat = 72) -> some View {
        let isCompactKey = size < 64
        let deleteStyle: Font.TextStyle = isCompactKey ? .body : .title3
        let digitStyle: Font.TextStyle = isCompactKey ? .title3 : .title2
        if key.isEmpty {
            Color.clear.frame(width: size, height: size)
        } else if key == "delete" {
            Button {
                if !digits.isEmpty {
                    digits.removeLast()
                    errorMessage = nil
                    hapticCount += 1
                }
            } label: {
                Image(systemName: "delete.left")
                    .font(.polar(deleteStyle, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: size, height: size)
                    .background(PolarColors.fill2, in: Circle())
            }
            .buttonStyle(PolarPressStyle())
            .disabled(digits.isEmpty)
            .accessibilityLabel(PolarL10n.string("apple_settings.deleteDigitAccessibility", defaultValue: "Delete Digit"))
        } else {
            Button {
                appendDigit(key)
            } label: {
                Text(key)
                    .font(.polar(digitStyle, weight: .semibold).monospacedDigit())
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: size, height: size)
                    .background(PolarColors.fill3, in: Circle())
            }
            .buttonStyle(PolarPressStyle())
            .accessibilityLabel(key)
        }
    }

    private func appendDigit(_ digit: String) {
        guard digits.count < 4, !saving else { return }
        errorMessage = nil
        digits.append(digit)
        hapticCount += 1

        guard digits.count == 4 else { return }
        guard isValidProfilePin(pin: digits) else {
            PolarHaptics.error()
            errorMessage = L10n.Errors.invalidPin
            digits = ""
            return
        }

        if let first = firstPin {
            if digits == first {
                let confirmed = digits
                saving = true
                Task {
                    if let err = await onSavePin(confirmed) {
                        PolarHaptics.error()
                        errorMessage = err
                        digits = ""
                        firstPin = nil
                        saving = false
                    } else {
                        PolarHaptics.success()
                        dismiss()
                    }
                }
            } else {
                PolarHaptics.error()
                errorMessage = PolarL10n.string("apple_settings.pinsDidNotMatch", defaultValue: "PINs didn't match. Try again.")
                digits = ""
                firstPin = nil
            }
        } else {
            firstPin = digits
            digits = ""
        }
    }
}

// MARK: - Profile Editor Sheet (Netflix-inspired Native Layout)

struct ProfileEditorSheet: View {
    @Bindable var model: AppModel
    let existing: AccountProfile?

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.polarAccent) private var accent
    @Environment(\.polarL10n) private var polarL10n

    @State private var name: String = ""
    @State private var selectedAvatar: String = "aurora"
    @State private var busy = false
    @State private var lockBusy = false
    @State private var errorMessage: String?
    @State private var lockNotice: String?
    @State private var showingAvatarPicker = false
    @State private var showingViewingRestrictions = false
    @State private var showingProfileLock = false
    @State private var showingDisplayLanguage = false
    @State private var showingAudioSubtitles = false
    @State private var confirmingDelete = false
    @State private var confirmingRemovePin = false
    @State private var pinSetupTarget: AccountProfile?
    @State private var pendingPinVerification: PendingPinVerification?
    @State private var deferredVerifiedPinAction: VerifiedPinAction?
    @State private var feedbackCount = 0

    private struct VerifiedPinAction {
        let kind: PendingPinVerification.Kind
        let profile: AccountProfile
    }

    private struct PendingLockChange {
        let viewingLimit: UInt8?
        let hideUnrated: Bool
        let notice: String?
    }

    /// Non-optional sheet payload capturing `guardProfile` and `targetProfile` up front so SwiftUI
    /// can never present a blank sheet without a Cancel button.
    private struct PendingPinVerification: Identifiable {
        enum Kind {
            case changePin
            case removePin
            case updateRestrictions(PendingLockChange)
        }
        let id = UUID()
        let kind: Kind
        let targetProfile: AccountProfile
        let guardProfile: AccountProfile

        var subtitle: String {
            let isGuardian = guardProfile.id != targetProfile.id
            switch kind {
            case .changePin:
                return PolarL10n.string("apple_settings.enterCurrentPinChange", defaultValue: "Enter the current 4-digit PIN before setting a new one.")
            case .removePin:
                return PolarL10n.string("apple_settings.enterCurrentPinRemove", defaultValue: "Enter the current 4-digit PIN to remove the lock.")
            case .updateRestrictions:
                return isGuardian
                    ? PolarL10n.format(
                        "apple_settings.enterGuardianPinLoosenRestrictions",
                        defaultValue: "Enter %1$@'s PIN to loosen viewing restrictions on %2$@.",
                        guardProfile.name,
                        targetProfile.name
                    )
                    : PolarL10n.format(
                        "apple_settings.enterSelfPinLoosenRestrictions",
                        defaultValue: "Enter %1$@'s PIN to loosen viewing restrictions.",
                        targetProfile.name
                    )
            }
        }
    }

    private var viewingLimitChoices: [(value: UInt8, label: String)] {
        [
            (0, PolarL10n.string("apple_settings.noRestrictions", defaultValue: "No Restrictions")),
            (7, PolarL10n.format("apple_settings.upToAgeLimit", defaultValue: "Up to %1$lld+", Int64(7))),
            (10, PolarL10n.string("apple_settings.upTo10Kids", defaultValue: "Up to 10+ (Kids)")),
            (13, PolarL10n.format("apple_settings.upToAgeLimit", defaultValue: "Up to %1$lld+", Int64(13))),
            (16, PolarL10n.format("apple_settings.upToAgeLimit", defaultValue: "Up to %1$lld+", Int64(16))),
            (18, PolarL10n.format("apple_settings.upToAgeLimit", defaultValue: "Up to %1$lld+", Int64(18))),
        ]
    }

    private let allAvatars = avatarOptions()

    private var sheetBackground: Color {
        colorScheme == .dark ? PolarColors.sheet : PolarColors.canvas
    }

    private var cardSurface: Color {
        colorScheme == .dark ? Color(polarHex: "#242427") : PolarColors.surface
    }

    private var liveProfile: AccountProfile? {
        guard let existing else { return nil }
        return model.accountStatus.profiles.first(where: { $0.id == existing.id }) ?? existing
    }

    private var isEditingActiveProfile: Bool {
        guard let existing else { return false }
        return existing.id == model.accountStatus.activeProfileId
    }

    private var takenAvatars: Set<String> {
        Set(
            model.accountStatus.profiles
                .filter { $0.id != existing?.id }
                .map(\.avatar)
        )
    }

    private var trimmedName: String {
        String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(40))
    }

    private func viewingRestrictionsSubtitle(for current: AccountProfile) -> String {
        if current.viewingLimit == 10 && current.hideUnrated {
            return PolarL10n.string("apple_settings.kidsUpTo10Subtitle", defaultValue: "Kids · Up to 10+")
        }
        if let limit = current.viewingLimit {
            return current.hideUnrated
                ? PolarL10n.format("apple_settings.upToAgeHideUnrated", defaultValue: "Up to %1$lld+ · Hide unrated", Int64(limit))
                : PolarL10n.format("apple_settings.upToAgeLimit", defaultValue: "Up to %1$lld+", Int64(limit))
        }
        return PolarL10n.string("apple_settings.noRestrictionsLower", defaultValue: "No restrictions")
    }

    private var systemResolvedLanguageName: String {
        let code = PolarL10n.resolveCode(for: "")
        return PolarInterfaceLanguage.language(for: code)?.nativeName ?? "English"
    }

    private var displayLanguageLabel: String {
        let setting = model.settings.displayLanguage.trimmingCharacters(in: .whitespacesAndNewlines)
        if setting.isEmpty {
            return L10n.Settings.DisplayLanguage.systemDefaultWithName(language: systemResolvedLanguageName)
        }
        let resolved = PolarL10n.resolveCode(for: setting)
        return PolarInterfaceLanguage.language(for: resolved)?.nativeName ?? setting
    }

    private func mediaLanguageLabel(for raw: String, emptyLabel: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return emptyLabel }
        if trimmed == "original" {
            return PolarL10n.string("apple_settings.originalLanguage", defaultValue: "Original Language")
        }
        return SettingsLanguages.name(trimmed)
    }

    private var audioSubtitlesLabel: String {
        let audio = mediaLanguageLabel(for: model.settings.audioLanguage, emptyLabel: L10n.Common.default)
        let subs = mediaLanguageLabel(for: model.settings.subtitleLanguage, emptyLabel: L10n.Common.off)
        if audio == subs { return audio }
        return "\(audio) · \(subs)"
    }

    private func pinGuardProfile(for current: AccountProfile) -> AccountProfile? {
        ProfileGuardPolicy.guardProfileForManagement(
            of: current,
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        )
    }

    private func isLooseningRestrictions(
        current: AccountProfile,
        nextLimit: UInt8?,
        nextHideUnrated: Bool
    ) -> Bool {
        if let curLimit = current.viewingLimit {
            guard let nextLimit else { return true }
            if nextLimit > curLimit { return true }
            if current.hideUnrated && !nextHideUnrated { return true }
        }
        return false
    }

    private func requestRestrictionChange(
        current: AccountProfile,
        nextLimit: UInt8?,
        nextHideUnrated: Bool,
        notice: String? = nil
    ) {
        if isLooseningRestrictions(current: current, nextLimit: nextLimit, nextHideUnrated: nextHideUnrated),
           let guardProf = pinGuardProfile(for: current) {
            pendingPinVerification = PendingPinVerification(
                kind: .updateRestrictions(
                    PendingLockChange(viewingLimit: nextLimit, hideUnrated: nextHideUnrated, notice: notice)
                ),
                targetProfile: current,
                guardProfile: guardProf
            )
        } else {
            Task {
                await applyLockUpdate(
                    profile: current,
                    pin: .keep,
                    viewingLimit: nextLimit,
                    hideUnrated: nextHideUnrated,
                    notice: notice
                )
            }
        }
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                editorTopBar

                ScrollView(showsIndicators: false) {
                    VStack(spacing: 20) {
                        avatarPickerTrigger
                        profileNameField
                        if existing != nil {
                            editorSettingsCards
                        }

                        if let errorMessage {
                            HStack(spacing: 8) {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .foregroundStyle(PolarColors.danger)
                                Text(errorMessage)
                                    .font(.polar(.caption))
                                    .foregroundStyle(PolarColors.danger)
                                Spacer()
                            }
                            .padding(12)
                            .background(PolarColors.danger.opacity(0.14), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        }

                        if existing != nil, model.accountStatus.profiles.count > 1 {
                            Button(role: .destructive) {
                                confirmingDelete = true
                            } label: {
                                HStack(spacing: 14) {
                                    Image(systemName: "trash")
                                        .font(.polar(18, weight: .regular))
                                        .foregroundStyle(PolarColors.danger)
                                        .frame(width: 24, alignment: .center)
                                    Text(PolarL10n.string("apple_settings.deleteProfileAction", defaultValue: "Delete Profile"))
                                        .font(.polar(16, weight: .semibold))
                                        .foregroundStyle(PolarColors.danger)
                                    Spacer()
                                }
                                .padding(.horizontal, 16)
                                .frame(maxWidth: .infinity, minHeight: 54)
                                .background(
                                    PolarColors.danger.opacity(colorScheme == .dark ? 0.14 : 0.10),
                                    in: RoundedRectangle(cornerRadius: 12, style: .continuous)
                                )
                                .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                            }
                            .buttonStyle(PolarPressStyle(scale: 0.99, pressedOpacity: 0.82))
                            .disabled(busy)
                            .padding(.top, 4)
                        }
                    }
                    .frame(maxWidth: (horizontalSizeClass == .regular && verticalSizeClass != .compact) ? 520 : .infinity)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, 16)
                    .padding(.top, 10)
                    .padding(.bottom, 32)
                }
                .scrollDismissesKeyboard(.interactively)
                .id(polarL10n.layoutDirection)
            }
            .background(sheetBackground.ignoresSafeArea())
            .toolbar(.hidden, for: .navigationBar)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .navigationDestination(isPresented: $showingViewingRestrictions) {
                if let current = liveProfile {
                    viewingRestrictionsDestination(for: current)
                }
            }
            .navigationDestination(isPresented: $showingProfileLock) {
                if let current = liveProfile {
                    profileLockDestination(for: current)
                }
            }
            .navigationDestination(isPresented: $showingDisplayLanguage) {
                displayLanguageDestination
            }
            .navigationDestination(isPresented: $showingAudioSubtitles) {
                audioSubtitlesDestination
            }
            .sheet(isPresented: $showingAvatarPicker) {
                AvatarIconPickerSheet(
                    selectedAvatar: $selectedAvatar,
                    allAvatars: allAvatars,
                    takenAvatars: takenAvatars,
                    profileName: trimmedName.isEmpty ? "P" : trimmedName
                )
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .confirmationDialog(
                PolarL10n.format(
                    "apple_settings.deleteProfileConfirmTitle",
                    defaultValue: "Delete \"%1$@\"?",
                    existing?.name ?? PolarL10n.string("apple_settings.profileFallbackName", defaultValue: "Profile")
                ),
                isPresented: $confirmingDelete,
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_settings.deleteProfileAction", defaultValue: "Delete Profile"), role: .destructive) {
                    if let existing {
                        Task { await delete(existing) }
                    }
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            } message: {
                Text(
                    PolarL10n.format(
                        "apple_settings.deleteProfileConfirmMessage",
                        defaultValue: "This permanently removes \"%1$@\" and its watch history. This can't be undone.",
                        existing?.name ?? PolarL10n.string("apple_settings.thisProfile", defaultValue: "this profile")
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.string("apple_settings.removeProfilePinConfirmTitle", defaultValue: "Remove Profile PIN?"),
                isPresented: $confirmingRemovePin,
                titleVisibility: .visible
            ) {
                Button(L10n.Profile.Pin.remove, role: .destructive) {
                    if let current = liveProfile {
                        Task {
                            await applyLockUpdate(
                                profile: current,
                                pin: .clear,
                                viewingLimit: current.viewingLimit,
                                hideUnrated: current.hideUnrated,
                                notice: PolarL10n.string("apple_settings.profilePinRemovedNotice", defaultValue: "Profile PIN removed.")
                            )
                        }
                    }
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            } message: {
                Text(
                    PolarL10n.format(
                        "apple_settings.removeProfilePinConfirmMessage",
                        defaultValue: "Anyone on this account will be able to open \"%1$@\" without entering a PIN.",
                        liveProfile?.name ?? PolarL10n.string("apple_settings.thisProfile", defaultValue: "this profile")
                    )
                )
            }
            .sheet(item: $pendingPinVerification, onDismiss: {
                guard let verified = deferredVerifiedPinAction else { return }
                deferredVerifiedPinAction = nil
                switch verified.kind {
                case .changePin:
                    pinSetupTarget = verified.profile
                case .removePin:
                    confirmingRemovePin = true
                case let .updateRestrictions(change):
                    Task {
                        await applyLockUpdate(
                            profile: verified.profile,
                            pin: .keep,
                            viewingLimit: change.viewingLimit,
                            hideUnrated: change.hideUnrated,
                            notice: change.notice
                        )
                    }
                }
            }) { payload in
                ProfilePinEntrySheet(
                    profile: payload.guardProfile,
                    model: model,
                    title: PolarL10n.string("apple_settings.verifyPinTitle", defaultValue: "Verify PIN"),
                    subtitle: payload.subtitle,
                    onVerified: { _ in
                        deferredVerifiedPinAction = VerifiedPinAction(
                            kind: payload.kind,
                            profile: payload.targetProfile
                        )
                        pendingPinVerification = nil
                    }
                )
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .sheet(item: $pinSetupTarget) { target in
                ProfilePinSetupSheet(
                    profile: target,
                    isChanging: target.hasPin,
                    onSavePin: { newPin in
                        await applyLockUpdateReturningError(
                            profile: target,
                            pin: .set(pin: newPin),
                            viewingLimit: target.viewingLimit,
                            hideUnrated: target.hideUnrated,
                            notice: target.hasPin
                                ? PolarL10n.format("apple_settings.pinUpdatedNotice", defaultValue: "PIN updated for %1$@.", target.name)
                                : PolarL10n.format("apple_settings.pinEnabledNotice", defaultValue: "PIN enabled for %1$@.", target.name)
                        )
                    }
                )
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .onAppear {
                if let existing {
                    name = existing.name
                    selectedAvatar = existing.avatar
                } else {
                    let taken = Set(model.accountStatus.profiles.map(\.avatar))
                    selectedAvatar = allAvatars.first { !taken.contains($0.id) }?.id ?? "aurora"
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.large])
        .presentationDragIndicator(.hidden)
        .presentationBackground(sheetBackground)
    }

    // MARK: - Top Bar (Matching Netflix Edit Profile)

    private var editorTopBar: some View {
        ZStack {
            Text(
                existing == nil
                    ? PolarL10n.string("apple_settings.newProfileTitle", defaultValue: "New Profile")
                    : PolarL10n.string("apple_settings.editProfileAction", defaultValue: "Edit Profile")
            )
                .font(.polar(18, weight: .bold))
                .foregroundStyle(PolarColors.ink)
                .accessibilityAddTraits(.isHeader)

            HStack {
                Button {
                    dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.polar(15, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .frame(width: 38, height: 38)
                        .polarGlass(in: Circle(), interactive: true)
                        .frame(width: 44, height: 44)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .disabled(busy)
                .accessibilityLabel(L10n.Common.cancel)

                Spacer()

                Button {
                    Task { await save() }
                } label: {
                    Group {
                        if busy {
                            ProgressView()
                                .controlSize(.small)
                                .tint(PolarColors.pillInk)
                        } else {
                            Image(systemName: "checkmark")
                                .font(.polar(17, weight: .bold))
                                .foregroundStyle(PolarColors.pillInk)
                        }
                    }
                    .frame(width: 40, height: 40)
                    .background(PolarColors.pillLight, in: Circle())
                    .frame(width: 44, height: 44)
                    .contentShape(Circle())
                }
                .buttonStyle(PolarPressStyle())
                .disabled(busy || trimmedName.isEmpty)
                .opacity((busy || trimmedName.isEmpty) ? 0.45 : 1.0)
                .accessibilityLabel(
                    existing == nil
                        ? PolarL10n.string("apple_settings.createProfileAccessibility", defaultValue: "Create Profile")
                        : PolarL10n.string("apple_settings.saveProfileAccessibility", defaultValue: "Save Profile")
                )
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .padding(.bottom, 8)
    }

    // MARK: - Avatar Picker Trigger & Outlined Profile Name Box

    private var avatarPickerTrigger: some View {
        Button {
            PolarHaptics.selection()
            showingAvatarPicker = true
        } label: {
            ZStack(alignment: .bottomTrailing) {
                ProfileAvatarView(
                    avatarID: selectedAvatar,
                    name: trimmedName.isEmpty ? "P" : trimmedName,
                    size: 96,
                    showBorder: false,
                    cornerRadius: 16
                )

                Image(systemName: "pencil")
                    .font(.polar(14, weight: .semibold))
                    .foregroundStyle(PolarColors.pillInk)
                    .frame(width: 32, height: 32)
                    .background(PolarColors.pillLight, in: Circle())
                    .shadow(color: Color.black.opacity(0.28), radius: 6, y: 2)
                    .offset(x: 6, y: 6)
            }
        }
        .buttonStyle(PolarIconPressStyle())
        .padding(.top, 4)
        .padding(.bottom, 6)
        .accessibilityLabel(PolarL10n.string("apple_settings.chooseProfileIconAccessibility", defaultValue: "Choose profile icon"))
    }

    private var profileNameField: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(PolarL10n.string("apple_settings.profileNameLabel", defaultValue: "Profile Name"))
                .font(.polar(12, weight: .medium))
                .foregroundStyle(PolarColors.inkSecondary)

            TextField(PolarL10n.string("apple_settings.enterNamePlaceholder", defaultValue: "Enter name"), text: $name)
                .font(.polar(17, weight: .medium))
                .foregroundStyle(PolarColors.ink)
                .autocorrectionDisabled()
                .submitLabel(.done)
                .onChange(of: name) { _, next in
                    if next.count > 40 {
                        name = String(next.prefix(40))
                    }
                }
                .onSubmit {
                    if !busy && !trimmedName.isEmpty {
                        Task { await save() }
                    }
                }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(colorScheme == .dark ? Color.white.opacity(0.03) : PolarColors.surface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(PolarColors.hairlineStrong, lineWidth: 1)
        )
        .padding(.horizontal, 24)
    }

    // MARK: - Stacked Settings Cards

    private var editorSettingsCards: some View {
        VStack(spacing: 10) {
            if let current = liveProfile {
                editorActionCard(
                    icon: "exclamationmark.octagon",
                    title: PolarL10n.string("apple_settings.viewingRestrictionsTitle", defaultValue: "Viewing Restrictions"),
                    subtitle: viewingRestrictionsSubtitle(for: current)
                ) {
                    showingViewingRestrictions = true
                }

                editorActionCard(
                    icon: "lock",
                    title: PolarL10n.string("apple_settings.profileLockTitle", defaultValue: "Profile Lock"),
                    subtitle: current.hasPin
                        ? PolarL10n.string("apple_settings.pinEnabledSubtitle", defaultValue: "4-digit PIN enabled")
                        : PolarL10n.string("apple_settings.pinDisabledSubtitle", defaultValue: "Add a 4-digit PIN to this profile")
                ) {
                    if current.hasPin {
                        showingProfileLock = true
                    } else {
                        pinSetupTarget = current
                    }
                }
            }

            if existing != nil && isEditingActiveProfile {
                editorActionCard(
                    icon: "character.bubble",
                    title: L10n.Settings.DisplayLanguage.title,
                    subtitle: displayLanguageLabel
                ) {
                    showingDisplayLanguage = true
                }

                editorActionCard(
                    icon: "captions.bubble",
                    title: L10n.Settings.Section.subtitles,
                    subtitle: audioSubtitlesLabel
                ) {
                    showingAudioSubtitles = true
                }

                editorToggleCard(
                    icon: "play.rectangle.on.rectangle",
                    title: PolarL10n.string("apple_settings.autoplayNextEpisode", defaultValue: "Autoplay Next Episode"),
                    isOn: Binding(
                        get: { model.settings.autoplayNext },
                        set: { next in
                            var updated = model.settings
                            updated.autoplayNext = next
                            model.saveSettings(updated)
                        }
                    )
                )

                editorToggleCard(
                    icon: "play.circle",
                    title: PolarL10n.string("apple_settings.autoplayPreviews", defaultValue: "Autoplay Previews"),
                    isOn: Binding(
                        get: { model.settings.trailerAutoplay },
                        set: { next in
                            var updated = model.settings
                            updated.trailerAutoplay = next
                            model.saveSettings(updated)
                        }
                    )
                )
            }
        }
        .padding(.top, 4)
    }

    private func editorActionCard(
        icon: String,
        title: String,
        subtitle: String,
        action: @escaping () -> Void
    ) -> some View {
        Button {
            PolarHaptics.selection()
            action()
        } label: {
            HStack(spacing: 14) {
                Image(systemName: icon)
                    .font(.polar(20, weight: .regular))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 26, alignment: .center)

                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.polar(16, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                    Text(subtitle)
                        .font(.polar(13, weight: .regular))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .lineLimit(1)
                }

                Spacer(minLength: 8)

                Image(systemName: "chevron.forward")
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(PolarColors.inkTertiary)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
            .frame(maxWidth: .infinity, minHeight: 62, alignment: .leading)
            .background(cardSurface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
        .buttonStyle(PolarPressStyle(scale: 0.99, pressedOpacity: 0.82))
        .disabled(lockBusy || busy)
    }

    private func editorToggleCard(
        icon: String,
        title: String,
        isOn: Binding<Bool>
    ) -> some View {
        HStack(spacing: 14) {
            Image(systemName: icon)
                .font(.polar(20, weight: .regular))
                .foregroundStyle(PolarColors.ink)
                .frame(width: 26, alignment: .center)

            Text(title)
                .font(.polar(16, weight: .semibold))
                .foregroundStyle(PolarColors.ink)

            Spacer(minLength: 8)

            Toggle("", isOn: isOn)
                .labelsHidden()
                .tint(accent)
                .accessibilityLabel(title)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, minHeight: 58, alignment: .leading)
        .background(cardSurface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    // MARK: - Sub-Screens (Viewing Restrictions, Profile Lock, Languages)

    private func viewingRestrictionsDestination(for current: AccountProfile) -> some View {
        let isKids = current.viewingLimit == 10 && current.hideUnrated
        let currentLimitValue = current.viewingLimit ?? 0
        let unlockedGuardian: AccountProfile? = {
            guard current.viewingLimit != nil,
                  let active = model.activeProfile,
                  active.id != current.id,
                  !active.hasPin,
                  active.viewingLimit == nil else {
                return nil
            }
            return active
        }()

        return Form {
            Section {
                Toggle(isOn: Binding(
                    get: { isKids },
                    set: { on in
                        requestRestrictionChange(
                            current: current,
                            nextLimit: on ? 10 : nil,
                            nextHideUnrated: on,
                            notice: on
                                ? PolarL10n.string("apple_settings.kidsProfileEnabledNotice", defaultValue: "Kids profile enabled.")
                                : PolarL10n.string("apple_settings.kidsProfileDisabledNotice", defaultValue: "Kids profile turned off.")
                        )
                    }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(PolarL10n.string("apple_settings.kidsProfileToggle", defaultValue: "Kids Profile"))
                        Text(PolarL10n.string("apple_settings.kidsProfileCaption", defaultValue: "Family-friendly titles (up to 10+) and hides unrated"))
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
                .tint(accent)
                .disabled(lockBusy || busy)

                Picker(PolarL10n.string("apple_settings.maturityRatingLabel", defaultValue: "Maturity Rating"), selection: Binding(
                    get: { currentLimitValue },
                    set: { nextVal in
                        let limit: UInt8? = nextVal == 0 ? nil : nextVal
                        let hide = limit != nil ? current.hideUnrated : false
                        requestRestrictionChange(
                            current: current,
                            nextLimit: limit,
                            nextHideUnrated: hide
                        )
                    }
                )) {
                    ForEach(viewingLimitChoices, id: \.value) { choice in
                        Text(choice.label).tag(choice.value)
                    }
                }
                .disabled(lockBusy || busy)

                if current.viewingLimit != nil {
                    Toggle(isOn: Binding(
                        get: { current.hideUnrated },
                        set: { nextHide in
                            requestRestrictionChange(
                                current: current,
                                nextLimit: current.viewingLimit,
                                nextHideUnrated: nextHide
                            )
                        }
                    )) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(PolarL10n.string("apple_settings.hideUnratedTitles", defaultValue: "Hide Unrated Titles"))
                            Text(PolarL10n.string("apple_settings.hideUnratedCaption", defaultValue: "Exclude titles without an age rating"))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                    .tint(accent)
                    .disabled(lockBusy || busy)
                }

                if let lockNotice {
                    Label(lockNotice, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.good)
                }
            } footer: {
                Text(PolarL10n.string("apple_settings.viewingRestrictionsFooter", defaultValue: "Changes to viewing restrictions save immediately and sync across your devices."))
            }
            .polarGroupedRow()

            if let guardian = unlockedGuardian {
                Section {
                    VStack(alignment: .leading, spacing: 10) {
                        PolarNoticeCard(
                            icon: "shield.lefthalf.filled",
                            title: PolarL10n.string("apple_settings.protectThisLimitTitle", defaultValue: "Protect This Limit"),
                            message: PolarL10n.format(
                                "apple_settings.protectThisLimitMessage",
                                defaultValue: "Set a PIN on %1$@'s profile so nobody can switch away and change viewing restrictions.",
                                guardian.name
                            )
                        )
                        Button {
                            pinSetupTarget = guardian
                        } label: {
                            Text(PolarL10n.format("apple_settings.setPinForNameAction", defaultValue: "Set a PIN for %1$@", guardian.name))
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(PolarPrimaryPillButtonStyle())
                        .disabled(lockBusy || busy)
                    }
                    .padding(.vertical, 4)
                }
                .polarGroupedRow()
            }
        }
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(PolarL10n.string("apple_settings.viewingRestrictionsTitle", defaultValue: "Viewing Restrictions"))
        .navigationBarTitleDisplayMode(.inline)
    }

    private func profileLockDestination(for current: AccountProfile) -> some View {
        Form {
            Section {
                if current.hasPin {
                    Button {
                        if let guardProf = pinGuardProfile(for: current) {
                            pendingPinVerification = PendingPinVerification(
                                kind: .changePin,
                                targetProfile: current,
                                guardProfile: guardProf
                            )
                        } else {
                            pinSetupTarget = current
                        }
                    } label: {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("lock.rotation")
                            Text(PolarL10n.string("apple_settings.change4DigitPin", defaultValue: "Change 4-Digit PIN"))
                                .foregroundStyle(PolarColors.ink)
                            Spacer()
                            if lockBusy {
                                ProgressView().controlSize(.small)
                            }
                        }
                    }
                    .disabled(lockBusy || busy)

                    Button(role: .destructive) {
                        if let guardProf = pinGuardProfile(for: current) {
                            pendingPinVerification = PendingPinVerification(
                                kind: .removePin,
                                targetProfile: current,
                                guardProfile: guardProf
                            )
                        } else {
                            confirmingRemovePin = true
                        }
                    } label: {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("lock.open", tint: PolarColors.danger)
                            Text(L10n.Profile.Pin.remove)
                        }
                    }
                    .disabled(lockBusy || busy)
                } else {
                    Button {
                        pinSetupTarget = current
                    } label: {
                        HStack(spacing: 12) {
                            PolarMonochromeIconTile("lock.fill")
                            Text(PolarL10n.string("apple_settings.set4DigitPin", defaultValue: "Set 4-Digit PIN"))
                                .foregroundStyle(PolarColors.ink)
                            Spacer()
                        }
                    }
                    .disabled(lockBusy || busy)
                }

                if let lockNotice {
                    Label(lockNotice, systemImage: "checkmark.circle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.good)
                }
            } footer: {
                Text(
                    PolarL10n.format(
                        "apple_settings.profileLockFooter",
                        defaultValue: "Require a 4-digit PIN whenever someone switches to %1$@.",
                        current.name
                    )
                )
            }
            .polarGroupedRow()
        }
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(PolarL10n.string("apple_settings.profileLockTitle", defaultValue: "Profile Lock"))
        .navigationBarTitleDisplayMode(.inline)
    }

    private var displayLanguageDestination: some View {
        let currentSetting = model.settings.displayLanguage.trimmingCharacters(in: .whitespacesAndNewlines)
        let selectedCode = currentSetting.isEmpty ? "" : PolarL10n.resolveCode(for: currentSetting)
        return Form {
            Section {
                Button {
                    model.setDisplayLanguage("")
                    feedbackCount += 1
                } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L10n.Settings.DisplayLanguage.systemDefault)
                                .foregroundStyle(PolarColors.ink)
                            Text(systemResolvedLanguageName)
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        Spacer()
                        if selectedCode.isEmpty {
                            Image(systemName: "checkmark")
                                .font(.polar(14, weight: .bold))
                                .foregroundStyle(accent)
                        }
                    }
                }

                ForEach(PolarInterfaceLanguage.supported) { language in
                    let isSelected = !selectedCode.isEmpty && selectedCode == language.code
                    Button {
                        model.setDisplayLanguage(language.code)
                        feedbackCount += 1
                    } label: {
                        HStack {
                            Text(language.nativeName)
                                .foregroundStyle(PolarColors.ink)
                            Spacer()
                            if isSelected {
                                Image(systemName: "checkmark")
                                    .font(.polar(14, weight: .bold))
                                    .foregroundStyle(accent)
                            }
                        }
                    }
                }
            } footer: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(L10n.Settings.DisplayLanguage.caption)
                    Text(L10n.Settings.DisplayLanguage.syncNote)
                }
            }
            .polarGroupedRow()
        }
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(L10n.Settings.DisplayLanguage.title)
        .navigationBarTitleDisplayMode(.inline)
    }

    private var audioSubtitlesDestination: some View {
        let audioChoices = SettingsLanguages.choices(current: model.settings.audioLanguage, none: L10n.Common.default)
        let subtitleChoices = SettingsLanguages.choices(current: model.settings.subtitleLanguage, none: L10n.Common.off)
        return Form {
            Section {
                Picker(PolarL10n.string("apple_settings.preferredAudioLabel", defaultValue: "Preferred Audio"), selection: Binding(
                    get: { model.settings.audioLanguage },
                    set: { next in
                        var updated = model.settings
                        updated.audioLanguage = next
                        model.saveSettings(updated)
                    }
                )) {
                    ForEach(audioChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }

                Picker(PolarL10n.string("apple_settings.preferredSubtitlesLabel", defaultValue: "Preferred Subtitles"), selection: Binding(
                    get: { model.settings.subtitleLanguage },
                    set: { next in
                        var updated = model.settings
                        updated.subtitleLanguage = next
                        model.saveSettings(updated)
                    }
                )) {
                    ForEach(subtitleChoices, id: \.0) { code, label in
                        Text(label).tag(code)
                    }
                }
            } footer: {
                Text(PolarL10n.string("apple_settings.audioSubtitlesProfileFooter", defaultValue: "Automatically selects matching audio and subtitle tracks when available."))
            }
            .polarGroupedRow()
        }
        .polarGroupedList()
        .id(polarL10n.layoutDirection)
        .navigationTitle(L10n.Settings.Section.subtitles)
        .navigationBarTitleDisplayMode(.inline)
    }

    // MARK: - Persistence Actions

    private func applyLockUpdate(
        profile: AccountProfile,
        pin: ProfilePinUpdate,
        viewingLimit: UInt8?,
        hideUnrated: Bool,
        notice: String? = nil
    ) async {
        _ = await applyLockUpdateReturningError(
            profile: profile,
            pin: pin,
            viewingLimit: viewingLimit,
            hideUnrated: hideUnrated,
            notice: notice
        )
    }

    private func applyLockUpdateReturningError(
        profile: AccountProfile,
        pin: ProfilePinUpdate,
        viewingLimit: UInt8?,
        hideUnrated: Bool,
        notice: String? = nil
    ) async -> String? {
        lockBusy = true
        errorMessage = nil
        lockNotice = nil
        do {
            _ = try await model.updateProfileLock(
                id: profile.id,
                pin: pin,
                viewingLimit: viewingLimit,
                hideUnrated: hideUnrated
            )
            lockNotice = notice
            feedbackCount += 1
            lockBusy = false
            return nil
        } catch {
            let msg = CoreDiagnostics.redact(error.localizedDescription)
            errorMessage = msg
            lockBusy = false
            return msg
        }
    }

    private func save() async {
        let finalName = trimmedName
        guard !finalName.isEmpty else { return }
        busy = true
        errorMessage = nil
        do {
            if let existing {
                _ = try await model.updateProfile(id: existing.id, name: finalName, avatar: selectedAvatar)
            } else {
                _ = try await model.createProfile(name: finalName, avatar: selectedAvatar)
            }
            feedbackCount += 1
            PolarHaptics.success()
            dismiss()
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }

    private func delete(_ profile: AccountProfile) async {
        busy = true
        errorMessage = nil
        do {
            try await model.deleteProfile(id: profile.id)
            feedbackCount += 1
            dismiss()
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }
}

// MARK: - Dedicated Choose Profile Icon Sheet

private struct AvatarIconPickerSheet: View {
    @Binding var selectedAvatar: String
    let allAvatars: [AvatarOption]
    let takenAvatars: Set<String>
    let profileName: String

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    @State private var feedbackCount = 0

    private var groups: [(id: String, title: String)] {
        [
            ("abstract", PolarL10n.string("apple_settings.avatarGroupAbstract", defaultValue: "Abstract")),
            ("people", PolarL10n.string("apple_settings.avatarGroupPeople", defaultValue: "People")),
            ("friends", L10n.Social.friends),
        ]
    }

    private var sheetBackground: Color {
        colorScheme == .dark ? PolarColors.sheet : PolarColors.canvas
    }

    private var cardSurface: Color {
        colorScheme == .dark ? Color(polarHex: "#242427") : PolarColors.surface
    }

    var body: some View {
        NavigationStack {
            ScrollView(showsIndicators: false) {
                VStack(alignment: .leading, spacing: 20) {
                    ForEach(groups, id: \.id) { group in
                        let items = allAvatars.filter { $0.group == group.id }
                        VStack(alignment: .leading, spacing: 10) {
                            Text(group.title)
                                .font(.polar(14, weight: .semibold))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .padding(.horizontal, 4)

                            LazyVGrid(
                                columns: [GridItem(.adaptive(minimum: 72), spacing: 12)],
                                spacing: 14
                            ) {
                                ForEach(items, id: \.id) { opt in
                                    let isSelected = selectedAvatar == opt.id
                                    let isTaken = takenAvatars.contains(opt.id)
                                    Button {
                                        selectedAvatar = opt.id
                                        feedbackCount += 1
                                        dismiss()
                                    } label: {
                                        VStack(spacing: 4) {
                                            ZStack(alignment: .bottomTrailing) {
                                                ProfileAvatarView(
                                                    avatarID: opt.id,
                                                    name: profileName,
                                                    size: 64,
                                                    showBorder: isSelected,
                                                    cornerRadius: 14
                                                )
                                                if isSelected {
                                                    Image(systemName: "checkmark.circle.fill")
                                                        .font(.polar(18))
                                                        .foregroundStyle(PolarColors.pillInk, PolarColors.pillLight)
                                                        .offset(x: 3, y: 3)
                                                }
                                            }
                                            if isTaken && !isSelected {
                                                Text(PolarL10n.string("apple_settings.avatarInUse", defaultValue: "In use"))
                                                    .font(.polar(10, weight: .medium))
                                                    .foregroundStyle(PolarColors.inkSecondary)
                                            }
                                        }
                                        .frame(minWidth: 44, minHeight: 64)
                                    }
                                    .buttonStyle(PolarIconPressStyle())
                                    .accessibilityLabel(
                                        isTaken
                                            ? PolarL10n.format("apple_settings.avatarInUseAccessibility", defaultValue: "%1$@ avatar, in use by another profile", opt.id.capitalized)
                                            : PolarL10n.format("apple_settings.avatarAccessibility", defaultValue: "%1$@ avatar", opt.id.capitalized)
                                    )
                                    .accessibilityAddTraits(isSelected ? .isSelected : [])
                                }
                            }
                            .padding(14)
                            .background(cardSurface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 14)
            }
            .background(sheetBackground.ignoresSafeArea())
            .navigationTitle(PolarL10n.string("apple_settings.chooseIconTitle", defaultValue: "Choose Icon"))
            .navigationBarTitleDisplayMode(.inline)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.Common.cancel) { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
        .presentationBackground(sheetBackground)
    }
}
