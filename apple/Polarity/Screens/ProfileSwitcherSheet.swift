import PolarKit
import SwiftUI

/// Native Profile Switcher & Profile Editor sheet driven by Rust `PolarClient` profiles and `avatarOptions()`.
struct ProfileSwitcherSheet: View {
    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss

    @State private var editingProfile: AccountProfile?
    @State private var creatingProfile = false
    @State private var importLocalOnSwitch = false
    @State private var busy = false
    @State private var errorMessage: String?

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
                            .foregroundStyle(.secondary)
                    }

                    LazyVGrid(columns: columns, spacing: 18) {
                        ForEach(model.accountStatus.profiles, id: \.id) { profile in
                            profileTile(profile)
                        }

                        if model.accountStatus.profiles.count < 5 {
                            Button {
                                creatingProfile = true
                            } label: {
                                VStack(spacing: 10) {
                                    ZStack {
                                        Circle()
                                            .fill(PolarColors.surfaceElevated)
                                            .frame(width: 78, height: 78)
                                            .overlay(
                                                Circle().strokeBorder(PolarColors.hairline, style: StrokeStyle(lineWidth: 1, dash: [4, 4]))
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
                                .padding(.vertical, 10)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 20)

                    if !model.library.isEmpty && model.accountStatus.activeSpace == "local" {
                        Toggle("Copy guest library into selected profile", isOn: $importLocalOnSwitch)
                            .font(.polar(.subheadline))
                            .padding(.horizontal, 20)
                    }

                    if let errorMessage {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                            .padding(.horizontal, 20)
                    }
                }
                .padding(.vertical, 20)
            }
            .background(PolarColors.canvas.ignoresSafeArea())
            .navigationTitle("Who's Watching?")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        Task { await model.refreshProfiles() }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                }
            }
            .sheet(isPresented: $creatingProfile) {
                ProfileEditorSheet(model: model, existing: nil)
                    .preferredColorScheme(.dark)
                    .tint(PolarColors.accent)
            }
            .sheet(item: $editingProfile) { profile in
                ProfileEditorSheet(model: model, existing: profile)
                    .preferredColorScheme(.dark)
                    .tint(PolarColors.accent)
            }
        }
    }

    private func profileTile(_ profile: AccountProfile) -> some View {
        let isActive = profile.id == model.accountStatus.activeProfileId
        return Button {
            Task { await choose(profile) }
        } label: {
            VStack(spacing: 10) {
                ZStack(alignment: .bottomTrailing) {
                    ProfileAvatarView(
                        avatarID: profile.avatar,
                        name: profile.name,
                        size: 78,
                        showBorder: isActive
                    )
                    if isActive {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.polar(22))
                            .foregroundStyle(.white, PolarColors.accent)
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

                if let limit = profile.viewingLimit {
                    Text("Ages \(limit)+")
                        .font(.polar(.caption2))
                        .foregroundStyle(PolarColors.inkSecondary)
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 10)
            .background(
                RoundedRectangle(cornerRadius: 16, style: .continuous)
                    .fill(isActive ? PolarColors.surfaceElevated.opacity(0.9) : Color.clear)
            )
        }
        .buttonStyle(.plain)
        .disabled(busy)
        .contextMenu {
            Button {
                editingProfile = profile
            } label: {
                Label("Edit Profile", systemImage: "pencil")
            }
            if model.accountStatus.profiles.count > 1 {
                Button(role: .destructive) {
                    Task { await remove(profile) }
                } label: {
                    Label("Delete Profile", systemImage: "trash")
                }
            }
        }
    }

    private func choose(_ profile: AccountProfile) async {
        busy = true
        errorMessage = nil
        do {
            try await model.selectProfile(id: profile.id, importLocal: importLocalOnSwitch)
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
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }
}

extension AccountProfile: @retroactive Identifiable {}

private struct ProfileEditorSheet: View {
    @Bindable var model: AppModel
    let existing: AccountProfile?
    @Environment(\.dismiss) private var dismiss

    @State private var name: String = ""
    @State private var selectedAvatar: String = "aurora"
    @State private var busy = false
    @State private var errorMessage: String?

    private let allAvatars = avatarOptions()
    private let groups: [(id: String, title: String)] = [
        ("abstract", "Abstract"),
        ("people", "People"),
        ("friends", "Friends"),
    ]

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    HStack {
                        Spacer()
                        ProfileAvatarView(
                            avatarID: selectedAvatar,
                            name: name.isEmpty ? "P" : name,
                            size: 84,
                            showBorder: true
                        )
                        Spacer()
                    }
                    .listRowBackground(Color.clear)

                    TextField("Profile Name", text: $name)
                        .autocorrectionDisabled()
                }

                ForEach(groups, id: \.id) { group in
                    let items = allAvatars.filter { $0.group == group.id }
                    Section(group.title) {
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12), count: 4), spacing: 12) {
                            ForEach(items, id: \.id) { opt in
                                Button {
                                    selectedAvatar = opt.id
                                } label: {
                                    ProfileAvatarView(
                                        avatarID: opt.id,
                                        name: name.isEmpty ? opt.id : name,
                                        size: 52,
                                        showBorder: selectedAvatar == opt.id
                                    )
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.vertical, 6)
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
            .navigationTitle(existing == nil ? "New Profile" : "Edit Profile")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(existing == nil ? "Create" : "Save") {
                        Task { await save() }
                    }
                    .disabled(busy || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .fontWeight(.semibold)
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
    }

    private func save() async {
        busy = true
        errorMessage = nil
        do {
            if let existing {
                _ = try await model.updateProfile(id: existing.id, name: name, avatar: selectedAvatar)
            } else {
                _ = try await model.createProfile(name: name, avatar: selectedAvatar)
            }
            dismiss()
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }
}
