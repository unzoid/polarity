import PolarFFI
import PolarKit
import SwiftUI
import UIKit

/// Full-screen cold-launch profile picker ("Choose Your Profile") shown beneath Polarity's
/// launch intro when the device-local "Choose Profile on Launch" setting is enabled.
/// Renders immediately from the cached `LaunchProfileRoster` on frame 1 and reconciles seamlessly
/// to live `AccountProfile` records once Rust core bootstrap finishes.
struct StartupProfilePickerView: View {
    @Bindable var model: AppModel
    let coordinator: ProfileSwitchCoordinator
    let onDismissDrawer: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.displayScale) private var displayScale
    @Environment(\.motionReduced) private var reduceMotion

    @State private var managing = false
    @State private var busy = false
    @State private var errorMessage: String?
    @State private var feedbackCount = 0
    @State private var tileAvatarFrames: [String: CGRect] = [:]

    @State private var editingProfile: AccountProfile?
    @State private var creatingProfile = false
    @State private var profileToDelete: AccountProfile?
    @State private var pinGate: PickerPinRequest?
    @State private var deferredPinGate: VerifiedPickerPin?

    private struct PickerProfileItem: Identifiable, Equatable {
        let id: String
        let name: String
        let avatar: String
        let hasPin: Bool
        let viewingLimit: UInt8?
        let liveProfile: AccountProfile?
    }

    private struct PickerPinRequest: Identifiable {
        enum Purpose: Hashable {
            case switchTo
            case edit
            case delete
            case create
        }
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
            }
        }
    }

    private struct VerifiedPickerPin {
        let request: PickerPinRequest
        let pin: String
    }

    private var isRegularWidth: Bool {
        horizontalSizeClass == .regular && verticalSizeClass != .compact
    }

    private var isCompactLandscape: Bool {
        !isRegularWidth && verticalSizeClass == .compact
    }

    private var displayedItems: [PickerProfileItem] {
        if !model.accountStatus.profiles.isEmpty {
            return model.accountStatus.profiles.map {
                PickerProfileItem(
                    id: $0.id,
                    name: $0.name,
                    avatar: $0.avatar,
                    hasPin: $0.hasPin,
                    viewingLimit: $0.viewingLimit,
                    liveProfile: $0
                )
            }
        }
        return model.cachedLaunchRoster.map {
            PickerProfileItem(
                id: $0.id,
                name: $0.name,
                avatar: $0.avatar,
                hasPin: $0.hasPin,
                viewingLimit: nil,
                liveProfile: nil
            )
        }
    }

    private var hasLiveProfiles: Bool {
        !model.accountStatus.profiles.isEmpty && model.client != nil
    }

    private var showAddTile: Bool {
        managing && hasLiveProfiles && displayedItems.count < 5
    }

    private var avatarSide: CGFloat {
        if isRegularWidth { return 128 }
        if isCompactLandscape { return 80 }
        let totalSlots = displayedItems.count + (showAddTile ? 1 : 0)
        return totalSlots >= 5 ? 84 : 96
    }

    private var avatarRadius: CGFloat {
        avatarSide * 0.1875
    }

    private var titleSize: CGFloat {
        if isRegularWidth { return 34 }
        if isCompactLandscape { return 22 }
        return 28
    }

    private var gridSpacing: CGFloat {
        isRegularWidth ? 40 : 28
    }

    private var prewarmKey: String {
        let ids = displayedItems.map { "\($0.id)|\($0.avatar)|\($0.name)" }.joined(separator: ",")
        return "\(ids)|\(colorScheme == .light ? "L" : "D")|\(isRegularWidth)"
    }

    private var cardSurface: Color {
        colorScheme == .dark ? Color(polarHex: "#242427") : PolarColors.surface
    }

    private var rows: [[GridSlot]] {
        var slots: [GridSlot] = displayedItems.map { .profile($0) }
        if showAddTile {
            slots.append(.addProfile)
        }
        if isRegularWidth || isCompactLandscape {
            return slots.isEmpty ? [] : [slots]
        }
        switch slots.count {
        case 0: return []
        case 1, 2: return [slots]
        case 3: return [Array(slots.prefix(2)), Array(slots.dropFirst(2))]
        case 4: return [Array(slots.prefix(2)), Array(slots.dropFirst(2))]
        default: return [Array(slots.prefix(3)), Array(slots.dropFirst(3))]
        }
    }

    private enum GridSlot: Identifiable {
        case profile(PickerProfileItem)
        case addProfile

        var id: String {
            switch self {
            case let .profile(item): item.id
            case .addProfile: "add-profile-slot"
            }
        }
    }

    var body: some View {
        GeometryReader { geo in
            let safeTop = geo.safeAreaInsets.top
            let safeBottom = geo.safeAreaInsets.bottom
            let showsWordmark = !isCompactLandscape && (isRegularWidth || geo.size.height + safeTop + safeBottom >= 480)
            let wordmarkBottomY = showsWordmark ? (StartupPickerMetrics.wordmarkTopInset + StartupPickerMetrics.wordmarkHeight) : 0

            ZStack(alignment: .top) {
                PolarHorizonGlow(animated: true, intensity: PolarHorizonGlow.stageIntensity)

                if showsWordmark {
                    PolarWordmark(height: StartupPickerMetrics.wordmarkHeight)
                        .padding(.top, StartupPickerMetrics.wordmarkTopInset)
                        .accessibilityHidden(true)
                }

                VStack(spacing: 0) {
                    Spacer(minLength: wordmarkBottomY + (isCompactLandscape ? 12 : 24))

                    VStack(spacing: 0) {
                        Text(PolarL10n.string("apple_settings.chooseProfileTitle", defaultValue: "Choose Your Profile"))
                            .font(.polar(titleSize, weight: .bold, relativeTo: .title))
                            .tracking(PolarL10n.isArabicScriptActive ? 0 : -0.3)
                            .foregroundStyle(PolarColors.ink)
                            .multilineTextAlignment(.center)
                            .lineLimit(2)
                            .padding(.horizontal, 24)
                            .accessibilityAddTraits(.isHeader)

                        Spacer().frame(height: isCompactLandscape ? 20 : 32)

                        VStack(spacing: gridSpacing) {
                            ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                                HStack(alignment: .top, spacing: gridSpacing) {
                                    ForEach(row) { slot in
                                        switch slot {
                                        case let .profile(item):
                                            profileTile(item)
                                        case .addProfile:
                                            addProfileTile
                                        }
                                    }
                                }
                            }
                        }
                        .padding(.horizontal, 20)
                        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.gentle, value: displayedItems)
                        .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.ui, value: managing)

                        if let errorMessage {
                            errorBanner(errorMessage)
                                .padding(.top, 20)
                                .padding(.horizontal, 24)
                        }

                        if hasLiveProfiles {
                            Spacer().frame(height: isCompactLandscape ? 20 : 36)
                            manageProfilesPill
                        }
                    }

                    Spacer(minLength: max(24, safeBottom > 0 ? 24 : 28))
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(PolarColors.canvas.ignoresSafeArea())
        .accessibilityAddTraits(.isModal)
        .sensoryFeedback(.selection, trigger: feedbackCount)
        .task(id: prewarmKey) {
            coordinator.prewarm(
                profiles: displayedItems.map { (id: $0.id, name: $0.name, avatar: $0.avatar) },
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
        .sheet(item: $pinGate, onDismiss: {
            guard let verified = deferredPinGate else { return }
            deferredPinGate = nil
            switch verified.request.purpose {
            case .switchTo:
                break
            case .edit:
                editingProfile = verified.request.targetProfile
            case .delete:
                profileToDelete = verified.request.targetProfile
            case .create:
                creatingProfile = true
            }
        }) { request in
            ProfilePinEntrySheet(
                profile: request.guardProfile,
                model: model,
                title: request.title,
                subtitle: request.subtitle,
                onVerified: { pin in
                    if request.purpose != .switchTo {
                        deferredPinGate = VerifiedPickerPin(request: request, pin: pin)
                        pinGate = nil
                    }
                },
                onVerifiedWithAnchor: request.purpose == .switchTo ? { pin, avatarFrame in
                    guard let target = request.targetProfile else { return }
                    let source = avatarFrame.map {
                        ProfileSwitchCoordinator.SourceAnchor(frame: $0, cornerRatio: 0.5)
                    }
                    startProfileSwitch(
                        profileID: target.id,
                        profileName: target.name,
                        avatarID: target.avatar,
                        source: source,
                        verifiedPin: pin,
                        dismissPinSheetUnderCover: true
                    )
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
            if let target = profileToDelete {
                Button(PolarL10n.string("apple_settings.deleteProfileAction", defaultValue: "Delete Profile"), role: .destructive) {
                    Task { await remove(target) }
                }
            }
            Button(L10n.Common.cancel, role: .cancel) { profileToDelete = nil }
        } message: {
            Text(PolarL10n.string("apple_settings.deleteProfileConfirmMessage", defaultValue: "This removes this profile's library, progress, and settings from your account."))
        }
    }

    // MARK: - Tiles

    private func profileTile(_ item: PickerProfileItem) -> some View {
        let isHandedOff = coordinator.handoffProfileID == item.id
        return Button {
            handleTileTap(item)
        } label: {
            VStack(spacing: 10) {
                ZStack(alignment: .bottomTrailing) {
                    ProfileAvatarView(
                        avatarID: item.avatar,
                        name: item.name,
                        size: avatarSide,
                        showBorder: false,
                        cornerRadius: avatarRadius
                    )
                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { rect in
                        if rect.width > 4, rect.height > 4 {
                            tileAvatarFrames[item.id] = rect
                        }
                    }
                    .opacity(isHandedOff ? 0 : 1)
                    .animation(nil, value: isHandedOff)

                    if managing {
                        RoundedRectangle(cornerRadius: avatarRadius, style: .continuous)
                            .fill(Color.black.opacity(0.35))
                            .frame(width: avatarSide, height: avatarSide)
                            .overlay(
                                Image(systemName: "pencil")
                                    .font(.polar(16, weight: .semibold))
                                    .foregroundStyle(.white)
                                    .frame(width: 32, height: 32)
                                    .background(Color.black.opacity(0.62), in: Circle())
                                    .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                            )
                    } else if item.hasPin && !isHandedOff {
                        Image(systemName: "lock.fill")
                            .font(.polar(11, weight: .bold))
                            .foregroundStyle(.white)
                            .frame(width: 24, height: 24)
                            .background(Color.black.opacity(0.75), in: Circle())
                            .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                            .offset(x: 4, y: 4)
                    }
                }

                Text(item.name)
                    .font(.polar(15, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                    .frame(maxWidth: max(avatarSide + 16, 112))
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(PolarCardPressStyle(scale: 0.96))
        .hoverEffect(.lift)
        .disabled(busy || coordinator.isActive)
        .accessibilityLabel(tileAccessibilityLabel(item))
        .simultaneousGesture(
            DragGesture(minimumDistance: 0)
                .onChanged { _ in PolarHaptics.prepareSelection() }
        )
        .contextMenu {
            if let live = item.liveProfile {
                Button {
                    requestEdit(live)
                } label: {
                    Label(PolarL10n.string("apple_settings.editProfileAction", defaultValue: "Edit Profile"), systemImage: "pencil")
                }
                if model.accountStatus.profiles.count > 1 {
                    Button(role: .destructive) {
                        requestDelete(live)
                    } label: {
                        Label(PolarL10n.string("apple_settings.deleteProfileAction", defaultValue: "Delete Profile"), systemImage: "trash")
                    }
                }
            }
        }
    }

    private var addProfileTile: some View {
        Button {
            requestCreateProfile()
        } label: {
            VStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: avatarRadius, style: .continuous)
                        .fill(cardSurface)
                        .frame(width: avatarSide, height: avatarSide)
                    Image(systemName: "plus")
                        .font(.polar(avatarSide * 0.34, weight: .regular))
                        .foregroundStyle(PolarColors.ink)
                }

                Text(L10n.Profile.addProfile)
                    .font(.polar(15, weight: .medium))
                    .foregroundStyle(PolarColors.inkSecondary)
                    .lineLimit(1)
                    .frame(maxWidth: max(avatarSide + 16, 112))
            }
        }
        .buttonStyle(PolarCardPressStyle(scale: 0.96))
        .hoverEffect(.lift)
        .disabled(busy || coordinator.isActive)
        .accessibilityLabel(L10n.Profile.addProfile)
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
        .disabled(busy || coordinator.isActive)
        .accessibilityIdentifier("startupPicker.manageProfiles")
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
                errorMessage = nil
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
        .frame(maxWidth: 420)
    }

    // MARK: - Actions

    private func tileAccessibilityLabel(_ item: PickerProfileItem) -> String {
        var parts = [
            managing
                ? PolarL10n.format("apple_settings.editNamedProfileAccessibility", defaultValue: "Edit %1$@", item.name)
                : item.name
        ]
        if item.hasPin {
            parts.append(PolarL10n.string("apple_settings.pinProtectedAccessibility", defaultValue: "PIN protected"))
        }
        if let limit = item.viewingLimit {
            parts.append(PolarL10n.format("apple_settings.agesAndUpAccessibility", defaultValue: "Ages %1$lld and up", Int64(limit)))
        }
        return parts.joined(separator: ", ")
    }

    private func handleTileTap(_ item: PickerProfileItem) {
        errorMessage = nil
        if managing {
            guard let live = item.liveProfile else { return }
            requestEdit(live)
            return
        }
        // PIN is ALWAYS required on the startup picker, even for the last-active profile.
        if item.hasPin {
            let pinProfile = item.liveProfile ?? AccountProfile(
                id: item.id,
                name: item.name,
                avatar: item.avatar,
                position: 0,
                hasPin: true,
                viewingLimit: nil,
                hideUnrated: false
            )
            pinGate = PickerPinRequest(guardProfile: pinProfile, targetProfile: pinProfile, purpose: .switchTo)
            return
        }

        let source = tileAvatarFrames[item.id].map {
            ProfileSwitchCoordinator.SourceAnchor(frame: $0, cornerRatio: 0.1875)
        }
        startProfileSwitch(
            profileID: item.id,
            profileName: item.name,
            avatarID: item.avatar,
            source: source,
            verifiedPin: nil,
            dismissPinSheetUnderCover: false
        )
    }

    private func startProfileSwitch(
        profileID: String,
        profileName: String,
        avatarID: String,
        source: ProfileSwitchCoordinator.SourceAnchor?,
        verifiedPin: String?,
        dismissPinSheetUnderCover: Bool
    ) {
        busy = true
        errorMessage = nil
        coordinator.begin(
            profileID: profileID,
            profileName: profileName,
            avatarID: avatarID,
            model: model,
            source: source,
            importLocal: false,
            pin: verifiedPin,
            scheme: colorScheme,
            reduced: reduceMotion,
            displayScale: displayScale,
            isRegularWidth: isRegularWidth,
            targetTab: { .home },
            underCover: {
                if dismissPinSheetUnderCover {
                    pinGate = nil
                }
                onDismissDrawer()
                model.selectedTab = .home
                model.resolveLaunchProfileGate()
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
    }

    private func requestCreateProfile() {
        errorMessage = nil
        if let guardProf = ProfileGuardPolicy.guardProfileForCreation(
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        ) {
            pinGate = PickerPinRequest(guardProfile: guardProf, targetProfile: nil, purpose: .create)
        } else {
            creatingProfile = true
        }
    }

    private func requestEdit(_ profile: AccountProfile) {
        errorMessage = nil
        if let guardProf = ProfileGuardPolicy.guardProfileForManagement(
            of: profile,
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        ) {
            pinGate = PickerPinRequest(guardProfile: guardProf, targetProfile: profile, purpose: .edit)
        } else {
            editingProfile = profile
        }
    }

    private func requestDelete(_ profile: AccountProfile) {
        errorMessage = nil
        if let guardProf = ProfileGuardPolicy.guardProfileForManagement(
            of: profile,
            profiles: model.accountStatus.profiles,
            activeProfile: model.activeProfile
        ) {
            pinGate = PickerPinRequest(guardProfile: guardProf, targetProfile: profile, purpose: .delete)
        } else {
            profileToDelete = profile
        }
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
