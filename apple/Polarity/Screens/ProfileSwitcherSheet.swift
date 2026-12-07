import PolarKit
import SwiftUI

/// Native Profile Switcher, 4-digit PIN gate, Manage Profiles mode, and Profile Editor sheet
/// driven by Rust `PolarClient` profiles and `avatarOptions()`.
struct ProfileSwitcherSheet: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.polarAccent) private var accent

    @State private var managing = false
    @State private var editingProfile: AccountProfile?
    @State private var creatingProfile = false
    @State private var pinGate: PinGateRequest?
    @State private var deferredPinGate: VerifiedPinGate?
    @State private var profileToDelete: AccountProfile?
    @State private var importLocalOnSwitch = false
    @State private var busy = false
    @State private var errorMessage: String?
    @State private var feedbackCount = 0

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
        }
        /// The profile whose PIN must be verified (the target itself, or a PIN-locked guardian for restricted/new profiles).
        let guardProfile: AccountProfile
        let targetProfile: AccountProfile?
        let purpose: Purpose

        var id: String { "\(guardProfile.id):\(targetProfile?.id ?? "new"):\(purpose)" }

        var title: String {
            switch purpose {
            case .switchTo: "Profile Lock"
            case .edit: "Verify PIN to Edit"
            case .delete: "Verify PIN to Delete"
            case .create: "Verify PIN to Add Profile"
            }
        }

        var subtitle: String {
            let targetName = targetProfile?.name ?? "this profile"
            let isGuardian = targetProfile == nil || guardProfile.id != targetProfile?.id
            switch purpose {
            case .switchTo:
                return "This profile is locked with a 4-digit PIN."
            case .edit:
                return isGuardian
                    ? "Enter \(guardProfile.name)'s PIN to edit \"\(targetName)\"."
                    : "Enter \(targetName)'s PIN before editing this profile."
            case .delete:
                return isGuardian
                    ? "Enter \(guardProfile.name)'s PIN to delete \"\(targetName)\"."
                    : "Enter \(targetName)'s PIN before deleting this profile."
            case .create:
                return "Enter \(guardProfile.name)'s PIN before adding a new profile."
            }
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

    private let columns = [
        GridItem(.flexible(), spacing: 16),
        GridItem(.flexible(), spacing: 16),
    ]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 20) {
                    if let email = model.accountStatus.email, !email.isEmpty {
                        Text(email)
                            .font(.polar(.subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }

                    if !model.accountStatus.signedIn {
                        PolarEmptyState(
                            icon: "person.crop.circle",
                            title: "Not Signed In",
                            message: "Sign in to sync profiles, watchlists, and playlists across your devices.",
                            actionTitle: "Sign In",
                            actionIcon: "person.badge.key.fill"
                        ) {
                            dismiss()
                            model.showingSignIn = true
                        }
                        .padding(.top, 16)
                    } else if model.accountStatus.profiles.isEmpty {
                        PolarEmptyState(
                            icon: "person.2",
                            title: "No Profiles Yet",
                            message: "Create your first profile to start watching and syncing.",
                            actionTitle: "Create Profile",
                            actionIcon: "plus"
                        ) {
                            creatingProfile = true
                        }
                        .padding(.top, 16)
                    } else {
                        if managing {
                            Text("Tap a profile to edit its name, icon, or delete it.")
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .multilineTextAlignment(.center)
                                .padding(.horizontal, 20)
                        }

                        LazyVGrid(columns: columns, spacing: 18) {
                            ForEach(model.accountStatus.profiles, id: \.id) { profile in
                                profileTile(profile)
                            }

                            if model.accountStatus.profiles.count < 5 {
                                Button {
                                    requestCreateProfile()
                                } label: {
                                    VStack(spacing: 10) {
                                        ZStack {
                                            Circle()
                                                .fill(PolarColors.surfaceElevated)
                                                .frame(width: 80, height: 80)
                                                .overlay(
                                                    Circle().strokeBorder(
                                                        PolarColors.hairline,
                                                        style: StrokeStyle(lineWidth: 1, dash: [4, 4])
                                                    )
                                                )
                                            Image(systemName: "plus")
                                                .font(.polar(.title2, weight: .semibold))
                                                .foregroundStyle(PolarColors.inkSecondary)
                                        }
                                        Text("Add Profile")
                                            .font(.polar(.subheadline, weight: .medium))
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 12)
                                }
                                .buttonStyle(.plain)
                                .disabled(busy)
                                .accessibilityLabel("Add Profile")
                            }
                        }
                        .padding(.horizontal, 20)

                        if !managing && !model.library.isEmpty && model.accountStatus.activeSpace == "local" {
                            Toggle("Copy guest library into selected profile", isOn: $importLocalOnSwitch)
                                .tint(accent)
                                .font(.polar(.subheadline))
                                .padding(.horizontal, 20)
                        }
                    }

                    if let errorMessage {
                        HStack(spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.red)
                            Text(errorMessage)
                                .font(.polar(.caption))
                                .foregroundStyle(.red)
                            Spacer()
                            Button {
                                self.errorMessage = nil
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.polar(.caption2, weight: .bold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Dismiss Error")
                        }
                        .padding(12)
                        .background(Color.red.opacity(0.12), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .padding(.horizontal, 20)
                    }
                }
                .padding(.vertical, 20)
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(managing ? "Manage Profiles" : "Who's Watching?")
            .navigationBarTitleDisplayMode(.inline)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
                if model.accountStatus.signedIn && !model.accountStatus.profiles.isEmpty {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button(managing ? "Finish" : "Manage") {
                            if reduceMotion {
                                managing.toggle()
                            } else {
                                withAnimation(PolarMotion.quick) { managing.toggle() }
                            }
                            feedbackCount += 1
                        }
                        .fontWeight(managing ? .semibold : .regular)
                        .foregroundStyle(PolarColors.ink)
                    }
                    ToolbarItem(placement: .topBarTrailing) {
                        Button {
                            Task { await model.refreshProfiles() }
                        } label: {
                            Image(systemName: "arrow.clockwise")
                                .foregroundStyle(PolarColors.ink)
                        }
                        .accessibilityLabel("Refresh Profiles")
                    }
                }
            }
            .sheet(isPresented: $creatingProfile) {
                ProfileEditorSheet(model: model, existing: nil)
                    .polarityPreferences(model.settings)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
                    .tint(PolarColors.ink)
            }
            .sheet(item: $editingProfile) { profile in
                ProfileEditorSheet(model: model, existing: profile)
                    .polarityPreferences(model.settings)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
                    .tint(PolarColors.ink)
            }
            .sheet(item: $pinGate, onDismiss: {
                guard let verified = deferredPinGate else { return }
                deferredPinGate = nil
                switch verified.request.purpose {
                case .switchTo:
                    if let target = verified.request.targetProfile {
                        Task { await choose(target, verifiedPin: verified.pin) }
                    }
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
                        deferredPinGate = VerifiedPinGate(request: request, pin: pin)
                        pinGate = nil
                    }
                )
                .polarityPreferences(model.settings)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .confirmationDialog(
                "Delete \"\(profileToDelete?.name ?? "Profile")\"?",
                isPresented: Binding(
                    get: { profileToDelete != nil },
                    set: { if !$0 { profileToDelete = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button("Delete Profile", role: .destructive) {
                    if let target = profileToDelete {
                        Task { await remove(target) }
                    }
                    profileToDelete = nil
                }
                Button("Cancel", role: .cancel) { profileToDelete = nil }
            } message: {
                Text("This permanently removes \"\(profileToDelete?.name ?? "this profile")\" and its watch history. This can't be undone.")
            }
        }
        .tint(PolarColors.ink)
    }

    private func profileTile(_ profile: AccountProfile) -> some View {
        let isActive = profile.id == model.accountStatus.activeProfileId
        let isKids = profile.viewingLimit == 10 && profile.hideUnrated

        return Button {
            if managing {
                requestEdit(profile)
            } else if profile.hasPin && !isActive {
                errorMessage = nil
                pinGate = PinGateRequest(guardProfile: profile, targetProfile: profile, purpose: .switchTo)
            } else {
                Task { await choose(profile, verifiedPin: nil) }
            }
        } label: {
            VStack(spacing: 10) {
                ZStack(alignment: .bottomTrailing) {
                    ProfileAvatarView(
                        avatarID: profile.avatar,
                        name: profile.name,
                        size: 80,
                        showBorder: isActive && !managing
                    )
                    .opacity(managing ? 0.85 : 1.0)

                    if managing {
                        Image(systemName: "pencil.circle.fill")
                            .font(.polar(24))
                            .foregroundStyle(PolarColors.pillInk, PolarColors.pillLight)
                            .offset(x: 2, y: 2)
                    } else if isActive {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.polar(22))
                            .foregroundStyle(PolarColors.pillInk, PolarColors.pillLight)
                            .offset(x: 2, y: 2)
                    } else if profile.hasPin {
                        Image(systemName: "lock.circle.fill")
                            .font(.polar(22))
                            .foregroundStyle(.white, .orange)
                            .offset(x: 2, y: 2)
                    }
                }

                Text(profile.name)
                    .font(.polar(.subheadline).weight(isActive ? .bold : .medium))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)

                if isKids {
                    Text("Kids · 10+")
                        .font(.polar(.caption2, weight: .semibold))
                        .foregroundStyle(PolarColors.ink)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(PolarColors.surfaceElevated, in: Capsule())
                        .overlay(Capsule().strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.5))
                } else if let limit = profile.viewingLimit {
                    Text("Ages \(limit)+")
                        .font(.polar(.caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 12)
            .background(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(isActive ? PolarColors.surfaceElevated.opacity(0.9) : PolarColors.surface.opacity(0.55))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .strokeBorder(isActive ? PolarColors.ink.opacity(0.55) : PolarColors.hairline, lineWidth: isActive ? 1.25 : 0.5)
            )
        }
        .buttonStyle(.plain)
        .disabled(busy)
        .accessibilityLabel(tileAccessibilityLabel(profile, isActive: isActive))
        .accessibilityAddTraits(isActive ? .isSelected : [])
        .contextMenu {
            Button {
                requestEdit(profile)
            } label: {
                Label("Edit Profile", systemImage: "pencil")
            }
            if model.accountStatus.profiles.count > 1 {
                Button(role: .destructive) {
                    requestDelete(profile)
                } label: {
                    Label("Delete Profile", systemImage: "trash")
                }
            }
        }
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

    private func tileAccessibilityLabel(_ profile: AccountProfile, isActive: Bool) -> String {
        var parts = [managing ? "Edit \(profile.name)" : profile.name]
        if isActive { parts.append("Active profile") }
        if profile.hasPin { parts.append("PIN protected") }
        if let limit = profile.viewingLimit { parts.append("Ages \(limit) and up") }
        return parts.joined(separator: ", ")
    }

    private func choose(_ profile: AccountProfile, verifiedPin: String?) async {
        // Already active profile needs no switch
        if profile.id == model.accountStatus.activeProfileId {
            dismiss()
            return
        }
        busy = true
        errorMessage = nil
        do {
            try await model.selectProfile(id: profile.id, importLocal: importLocalOnSwitch, pin: verifiedPin)
            feedbackCount += 1
            dismiss()
        } catch {
            errorMessage = error.localizedDescription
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
            errorMessage = error.localizedDescription
        }
        busy = false
    }
}

extension AccountProfile: @retroactive Identifiable {}

// MARK: - 4-Digit Profile PIN Entry Sheet

private struct ProfilePinEntrySheet: View {
    let profile: AccountProfile
    @Bindable var model: AppModel
    var title: String = "Profile Lock"
    var subtitle: String = "This profile is locked with a 4-digit PIN."
    let onVerified: (String) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var digits = ""
    @State private var errorMessage: String?
    @State private var attemptCount = 0
    @State private var hapticCount = 0
    @State private var verifying = false
    @State private var verifyTask: Task<Void, Never>?

    private let rows: [[String]] = [
        ["1", "2", "3"],
        ["4", "5", "6"],
        ["7", "8", "9"],
        ["", "0", "delete"],
    ]

    var body: some View {
        NavigationStack {
            VStack(spacing: 24) {
                Spacer(minLength: 12)

                VStack(spacing: 12) {
                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 72, showBorder: true)
                    Text("Enter PIN for \(profile.name)")
                        .font(.polar(.title3, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                    Text(subtitle)
                        .font(.polar(.subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .multilineTextAlignment(.center)
                }

                HStack(spacing: 16) {
                    ForEach(0..<4, id: \.self) { index in
                        let filled = index < digits.count
                        Circle()
                            .fill(filled ? PolarColors.ink : PolarColors.surfaceElevated)
                            .frame(width: 16, height: 16)
                            .overlay(
                                Circle()
                                    .strokeBorder(
                                        errorMessage != nil ? Color.red : (filled ? PolarColors.ink : PolarColors.hairline),
                                        lineWidth: 1.5
                                    )
                            )
                    }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(digits.count) of 4 digits entered")
                .padding(.vertical, 4)

                if verifying {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.small)
                        Text("Verifying PIN…")
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                } else if let errorMessage {
                    Text(errorMessage)
                        .font(.polar(.caption, weight: .medium))
                        .foregroundStyle(.red)
                } else {
                    Text(" ")
                        .font(.polar(.caption))
                }

                VStack(spacing: 14) {
                    ForEach(rows, id: \.self) { row in
                        HStack(spacing: 22) {
                            ForEach(row, id: \.self) { key in
                                keypadButton(for: key)
                            }
                        }
                    }
                }

                Spacer(minLength: 16)
            }
            .padding(.horizontal, 24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .sensoryFeedback(.selection, trigger: hapticCount)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.medium, .large])
        .onDisappear {
            verifyTask?.cancel()
            verifyTask = nil
        }
    }

    @ViewBuilder
    private func keypadButton(for key: String) -> some View {
        if key.isEmpty {
            Color.clear
                .frame(width: 72, height: 72)
        } else if key == "delete" {
            Button {
                guard !verifying else { return }
                if !digits.isEmpty {
                    digits.removeLast()
                    errorMessage = nil
                    hapticCount += 1
                }
            } label: {
                Image(systemName: "delete.left")
                    .font(.polar(.title3, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 72, height: 72)
                    .background(PolarColors.surfaceElevated.opacity(0.6), in: Circle())
            }
            .buttonStyle(.plain)
            .disabled(digits.isEmpty || verifying)
            .accessibilityLabel("Delete Digit")
        } else {
            Button {
                appendDigit(key)
            } label: {
                Text(key)
                    .font(.polar(.title2, weight: .semibold).monospacedDigit())
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 72, height: 72)
                    .background(PolarColors.surfaceElevated, in: Circle())
                    .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.5))
            }
            .buttonStyle(.plain)
            .disabled(verifying)
            .accessibilityLabel(key)
        }
    }

    private func appendDigit(_ digit: String) {
        guard !verifying, digits.count < 4 else { return }
        errorMessage = nil
        digits.append(digit)
        hapticCount += 1

        if digits.count == 4 {
            let candidate = digits
            let profileId = profile.id
            verifying = true
            verifyTask?.cancel()
            verifyTask = Task {
                let valid: Bool
                if let client = model.client {
                    valid = await client.accountVerifyProfilePinAsync(profileId: profileId, pin: candidate)
                } else {
                    valid = false
                }
                guard !Task.isCancelled else { return }
                verifying = false
                if valid {
                    onVerified(candidate)
                } else {
                    attemptCount += 1
                    errorMessage = "Incorrect PIN. Try again."
                    digits = ""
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
            return isChanging ? "Choose a New PIN" : "Create a 4-Digit PIN"
        }
        return "Confirm PIN"
    }

    private var caption: String {
        if firstPin == nil {
            return "Asked whenever someone switches to \(profile.name)."
        }
        return "Re-enter the same 4 digits to confirm."
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 24) {
                Spacer(minLength: 12)

                VStack(spacing: 12) {
                    ProfileAvatarView(avatarID: profile.avatar, name: profile.name, size: 68, showBorder: true)
                    Text(heading)
                        .font(.polar(.title3, weight: .bold))
                        .foregroundStyle(PolarColors.ink)
                    Text(caption)
                        .font(.polar(.subheadline))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .multilineTextAlignment(.center)
                }

                HStack(spacing: 16) {
                    ForEach(0..<4, id: \.self) { index in
                        let filled = index < digits.count
                        Circle()
                            .fill(filled ? PolarColors.ink : PolarColors.surfaceElevated)
                            .frame(width: 16, height: 16)
                            .overlay(
                                Circle()
                                    .strokeBorder(
                                        errorMessage != nil ? Color.red : (filled ? PolarColors.ink : PolarColors.hairline),
                                        lineWidth: 1.5
                                    )
                            )
                    }
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(digits.count) of 4 digits entered")
                .padding(.vertical, 4)

                if saving {
                    ProgressView("Saving PIN…")
                        .font(.polar(.caption))
                } else if let errorMessage {
                    Text(errorMessage)
                        .font(.polar(.caption, weight: .medium))
                        .foregroundStyle(.red)
                } else {
                    Text(" ")
                        .font(.polar(.caption))
                }

                VStack(spacing: 14) {
                    ForEach(rows, id: \.self) { row in
                        HStack(spacing: 22) {
                            ForEach(row, id: \.self) { key in
                                keypadButton(for: key)
                            }
                        }
                    }
                }
                .disabled(saving)

                Spacer(minLength: 16)
            }
            .padding(.horizontal, 24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle(isChanging ? "Change PIN" : "Set PIN")
            .navigationBarTitleDisplayMode(.inline)
            .sensoryFeedback(.selection, trigger: hapticCount)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                        .disabled(saving)
                }
                if firstPin != nil {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button("Start Over") {
                            firstPin = nil
                            digits = ""
                            errorMessage = nil
                        }
                        .foregroundStyle(PolarColors.ink)
                        .disabled(saving)
                    }
                }
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents([.medium, .large])
    }

    @ViewBuilder
    private func keypadButton(for key: String) -> some View {
        if key.isEmpty {
            Color.clear.frame(width: 72, height: 72)
        } else if key == "delete" {
            Button {
                if !digits.isEmpty {
                    digits.removeLast()
                    errorMessage = nil
                    hapticCount += 1
                }
            } label: {
                Image(systemName: "delete.left")
                    .font(.polar(.title3, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 72, height: 72)
                    .background(PolarColors.surfaceElevated.opacity(0.6), in: Circle())
            }
            .buttonStyle(.plain)
            .disabled(digits.isEmpty)
            .accessibilityLabel("Delete Digit")
        } else {
            Button {
                appendDigit(key)
            } label: {
                Text(key)
                    .font(.polar(.title2, weight: .semibold).monospacedDigit())
                    .foregroundStyle(PolarColors.ink)
                    .frame(width: 72, height: 72)
                    .background(PolarColors.surfaceElevated, in: Circle())
                    .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.5))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(key)
        }
    }

    private func appendDigit(_ digit: String) {
        guard digits.count < 4, !saving else { return }
        errorMessage = nil
        digits.append(digit)
        hapticCount += 1

        guard digits.count == 4 else { return }
        if let first = firstPin {
            if digits == first {
                let confirmed = digits
                saving = true
                Task {
                    if let err = await onSavePin(confirmed) {
                        errorMessage = err
                        digits = ""
                        firstPin = nil
                        saving = false
                    } else {
                        dismiss()
                    }
                }
            } else {
                errorMessage = "PINs didn't match. Try again."
                digits = ""
                firstPin = nil
            }
        } else {
            firstPin = digits
            digits = ""
        }
    }
}

// MARK: - Profile Editor Sheet

private struct ProfileEditorSheet: View {
    @Bindable var model: AppModel
    let existing: AccountProfile?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.polarAccent) private var accent

    @State private var name: String = ""
    @State private var selectedAvatar: String = "aurora"
    @State private var busy = false
    @State private var lockBusy = false
    @State private var errorMessage: String?
    @State private var lockNotice: String?
    @State private var confirmingDelete = false
    @State private var confirmingRemovePin = false
    @State private var showingPinSetup = false
    @State private var pendingPinAction: PendingPinAction?
    @State private var deferredVerifiedPinAction: VerifiedPinAction?
    @State private var feedbackCount = 0

    private struct VerifiedPinAction {
        let action: PendingPinAction
        let profile: AccountProfile
    }

    private struct PendingLockChange {
        let viewingLimit: UInt8?
        let hideUnrated: Bool
        let notice: String?
    }

    private enum PendingPinAction: Identifiable {
        case changePin
        case removePin
        case updateRestrictions(PendingLockChange)

        var id: String {
            switch self {
            case .changePin: "changePin"
            case .removePin: "removePin"
            case let .updateRestrictions(change): "restrictions:\(change.viewingLimit ?? 0):\(change.hideUnrated)"
            }
        }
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
           pinGuardProfile(for: current) != nil {
            pendingPinAction = .updateRestrictions(
                PendingLockChange(viewingLimit: nextLimit, hideUnrated: nextHideUnrated, notice: notice)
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

    private let viewingLimitChoices: [(value: UInt8, label: String)] = [
        (0, "No Restrictions"),
        (7, "Up to 7+"),
        (10, "Up to 10+ (Kids)"),
        (13, "Up to 13+"),
        (16, "Up to 16+"),
        (18, "Up to 18+"),
    ]

    private let allAvatars = avatarOptions()
    private let groups: [(id: String, title: String)] = [
        ("abstract", "Abstract"),
        ("people", "People"),
        ("friends", "Friends"),
    ]

    private var liveProfile: AccountProfile? {
        guard let existing else { return nil }
        return model.accountStatus.profiles.first(where: { $0.id == existing.id }) ?? existing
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

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack(spacing: 16) {
                        ProfileAvatarView(
                            avatarID: selectedAvatar,
                            name: trimmedName.isEmpty ? "P" : trimmedName,
                            size: 74,
                            showBorder: true
                        )
                        VStack(alignment: .leading, spacing: 4) {
                            Text(trimmedName.isEmpty ? "New Profile" : trimmedName)
                                .font(.polar(.title3, weight: .bold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            HStack(spacing: 6) {
                                if let existing, existing.id == model.accountStatus.activeProfileId {
                                    Text("Active Profile")
                                        .font(.polar(.caption2, weight: .semibold))
                                        .foregroundStyle(PolarColors.ink)
                                        .padding(.horizontal, 7)
                                        .padding(.vertical, 2)
                                        .background(PolarColors.surfaceElevated, in: Capsule())
                                        .overlay(Capsule().strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.5))
                                }
                                if let current = liveProfile, current.hasPin {
                                    Label("PIN Locked", systemImage: "lock.fill")
                                        .font(.polar(.caption2, weight: .semibold))
                                        .foregroundStyle(.orange)
                                }
                            }
                        }
                        Spacer()
                    }
                    .padding(.vertical, 4)

                    TextField("Profile Name", text: $name)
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

                    if name.count >= 30 {
                        Text("\(name.count)/40 characters")
                            .font(.polar(.caption2).monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                }
                .polarGroupedRow()

                if let current = liveProfile {
                    let isKids = current.viewingLimit == 10 && current.hideUnrated
                    let currentLimitValue = current.viewingLimit ?? 0
                    let needsGuardianTip = current.viewingLimit != nil
                        && model.activeProfile.map { $0.id != current.id && !$0.hasPin && $0.viewingLimit == nil } == true

                    Section {
                        Toggle(isOn: Binding(
                            get: { isKids },
                            set: { on in
                                requestRestrictionChange(
                                    current: current,
                                    nextLimit: on ? 10 : nil,
                                    nextHideUnrated: on,
                                    notice: on ? "Kids profile enabled." : "Kids profile turned off."
                                )
                            }
                        )) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Kids Profile")
                                Text("Family-friendly titles (up to 10+) and hides unrated")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .tint(accent)
                        .disabled(lockBusy || busy)

                        Picker("Viewing Restrictions", selection: Binding(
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

                        if current.viewingLimit != nil && !isKids {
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
                                    Text("Hide Unrated Titles")
                                    Text("Exclude titles without an age rating")
                                        .font(.polar(.caption))
                                        .foregroundStyle(.secondary)
                                }
                            }
                            .tint(accent)
                            .disabled(lockBusy || busy)
                        }

                        if current.hasPin {
                            Button {
                                pendingPinAction = .changePin
                            } label: {
                                HStack {
                                    Label("Change 4-Digit PIN", systemImage: "lock.rotation")
                                    Spacer()
                                    if lockBusy {
                                        ProgressView().controlSize(.small)
                                    } else {
                                        Text("Enabled")
                                            .font(.polar(.caption))
                                            .foregroundStyle(.secondary)
                                    }
                                }
                            }
                            .disabled(lockBusy || busy)

                            Button(role: .destructive) {
                                pendingPinAction = .removePin
                            } label: {
                                Label("Remove PIN", systemImage: "lock.open")
                            }
                            .disabled(lockBusy || busy)
                        } else {
                            Button {
                                showingPinSetup = true
                            } label: {
                                HStack {
                                    Label("Set 4-Digit PIN", systemImage: "lock.badge.plus")
                                    Spacer()
                                    if lockBusy {
                                        ProgressView().controlSize(.small)
                                    } else {
                                        Text("Off")
                                            .font(.polar(.caption))
                                            .foregroundStyle(.secondary)
                                    }
                                }
                            }
                            .disabled(lockBusy || busy)
                        }

                        if let lockNotice {
                            Text(lockNotice)
                                .font(.polar(.caption))
                                .foregroundStyle(.green)
                        }

                        if needsGuardianTip {
                            Label(
                                "Tip: Set a PIN on your own profile so nobody can switch away and change this limit.",
                                systemImage: "info.circle"
                            )
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                        }
                    } header: {
                        Text("Parental Controls & Lock")
                    } footer: {
                        Text("Changes to PIN lock and viewing restrictions save immediately and sync across your devices.")
                    }
                    .polarGroupedRow()
                }

                ForEach(groups, id: \.id) { group in
                    let items = allAvatars.filter { $0.group == group.id }
                    Section(group.title) {
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12), count: 4), spacing: 14) {
                            ForEach(items, id: \.id) { opt in
                                let isSelected = selectedAvatar == opt.id
                                let isTaken = takenAvatars.contains(opt.id)
                                Button {
                                    selectedAvatar = opt.id
                                    feedbackCount += 1
                                } label: {
                                    VStack(spacing: 4) {
                                        ZStack(alignment: .bottomTrailing) {
                                            ProfileAvatarView(
                                                avatarID: opt.id,
                                                name: trimmedName.isEmpty ? opt.id : trimmedName,
                                                size: 54,
                                                showBorder: isSelected
                                            )
                                            if isSelected {
                                                Image(systemName: "checkmark.circle.fill")
                                                    .font(.polar(18))
                                                    .foregroundStyle(PolarColors.pillInk, PolarColors.pillLight)
                                                    .offset(x: 2, y: 2)
                                            }
                                        }
                                        if isTaken && !isSelected {
                                            Text("In use")
                                                .font(.polar(9, weight: .medium))
                                                .foregroundStyle(PolarColors.inkSecondary)
                                        }
                                    }
                                    .frame(minWidth: 44, minHeight: 54)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("\(opt.id.capitalized) avatar\(isTaken ? ", in use by another profile" : "")")
                                .accessibilityAddTraits(isSelected ? .isSelected : [])
                            }
                        }
                        .padding(.vertical, 6)
                    }
                    .polarGroupedRow()
                }

                if existing != nil, model.accountStatus.profiles.count > 1 {
                    Section {
                        Button(role: .destructive) {
                            confirmingDelete = true
                        } label: {
                            HStack {
                                Label("Delete Profile", systemImage: "trash")
                                Spacer()
                            }
                        }
                        .disabled(busy)
                    } footer: {
                        Text("Removing this profile permanently deletes its watch history and synced lists.")
                    }
                    .polarGroupedRow()
                }

                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                    .polarGroupedRow()
                }
            }
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .navigationTitle(existing == nil ? "New Profile" : "Edit Profile")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(existing == nil ? "Create" : "Save") {
                        Task { await save() }
                    }
                    .disabled(busy || trimmedName.isEmpty)
                    .fontWeight(.semibold)
                    .foregroundStyle(PolarColors.ink)
                }
            }
            .confirmationDialog(
                "Delete \"\(existing?.name ?? "Profile")\"?",
                isPresented: $confirmingDelete,
                titleVisibility: .visible
            ) {
                Button("Delete Profile", role: .destructive) {
                    if let existing {
                        Task { await delete(existing) }
                    }
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("This permanently removes \"\(existing?.name ?? "this profile")\" and its watch history. This can't be undone.")
            }
            .confirmationDialog(
                "Remove Profile PIN?",
                isPresented: $confirmingRemovePin,
                titleVisibility: .visible
            ) {
                Button("Remove PIN", role: .destructive) {
                    if let current = liveProfile {
                        Task {
                            await applyLockUpdate(
                                profile: current,
                                pin: .clear,
                                viewingLimit: current.viewingLimit,
                                hideUnrated: current.hideUnrated,
                                notice: "Profile PIN removed."
                            )
                        }
                    }
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("Anyone on this account will be able to open \"\(liveProfile?.name ?? "this profile")\" without entering a PIN.")
            }
            .sheet(item: $pendingPinAction, onDismiss: {
                guard let verified = deferredVerifiedPinAction else { return }
                deferredVerifiedPinAction = nil
                switch verified.action {
                case .changePin:
                    showingPinSetup = true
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
            }) { action in
                if let current = liveProfile, let guardProf = pinGuardProfile(for: current) {
                    let isGuardian = guardProf.id != current.id
                    let subtitle: String = {
                        switch action {
                        case .changePin:
                            return "Enter the current 4-digit PIN before setting a new one."
                        case .removePin:
                            return "Enter the current 4-digit PIN to remove the lock."
                        case .updateRestrictions:
                            return isGuardian
                                ? "Enter \(guardProf.name)'s PIN to loosen viewing restrictions on \(current.name)."
                                : "Enter \(current.name)'s PIN to loosen viewing restrictions."
                        }
                    }()
                    ProfilePinEntrySheet(
                        profile: guardProf,
                        model: model,
                        title: "Verify PIN",
                        subtitle: subtitle,
                        onVerified: { _ in
                            deferredVerifiedPinAction = VerifiedPinAction(action: action, profile: current)
                            pendingPinAction = nil
                        }
                    )
                    .polarityPreferences(model.settings)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
                    .tint(PolarColors.ink)
                }
            }
            .sheet(isPresented: $showingPinSetup) {
                if let current = liveProfile {
                    ProfilePinSetupSheet(
                        profile: current,
                        isChanging: current.hasPin,
                        onSavePin: { newPin in
                            await applyLockUpdateReturningError(
                                profile: current,
                                pin: .set(pin: newPin),
                                viewingLimit: current.viewingLimit,
                                hideUnrated: current.hideUnrated,
                                notice: current.hasPin ? "Profile PIN updated." : "Profile PIN enabled."
                            )
                        }
                    )
                    .polarityPreferences(model.settings)
                    .preferredColorScheme(model.settings.resolvedColorScheme)
                    .tint(PolarColors.ink)
                }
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
    }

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
            let msg = error.localizedDescription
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
            dismiss()
        } catch {
            errorMessage = error.localizedDescription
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
            errorMessage = error.localizedDescription
        }
        busy = false
    }
}
