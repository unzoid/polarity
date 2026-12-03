import PolarKit
import SwiftUI
import UIKit

/// Native Friends management screen backed by Supabase RPCs (`crates/app/src/friends.rs`).
struct FriendsView: View {
    @Bindable var model: AppModel
    @State private var settings: FriendSettingsInfo?
    @State private var friends: [FriendItem] = []
    @State private var loading = false
    @State private var errorMessage: String?
    @State private var noticeMessage: String?
    @State private var addCode = ""
    @State private var busy = false

    private var incomingRequests: [FriendItem] {
        friends.filter { $0.state == .pending && $0.incoming }
    }

    private var outgoingRequests: [FriendItem] {
        friends.filter { $0.state == .pending && !$0.incoming }
    }

    private var acceptedFriends: [FriendItem] {
        friends.filter { $0.state == .accepted }
    }

    private var blockedFriends: [FriendItem] {
        friends.filter { $0.state == .blocked }
    }

    var body: some View {
        List {
            if !model.accountStatus.signedIn {
                Section {
                    ContentUnavailableView(
                        "Sign In to Use Friends",
                        systemImage: "person.2",
                        description: Text("Friends are linked to your Polarity account and active profile.")
                    )
                }
            } else {
                if let errorMessage {
                    Section {
                        Text(errorMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                }
                if let noticeMessage {
                    Section {
                        Text(noticeMessage)
                            .font(.polar(.caption))
                            .foregroundStyle(.green)
                    }
                }

                Section {
                    Toggle("Enable Friends for This Profile", isOn: Binding(
                        get: { settings != nil },
                        set: { enabled in
                            Task { await toggleFriends(enabled) }
                        }
                    ))
                    .disabled(busy)

                    if let settings {
                        HStack {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Your Friend Code")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                                Text(settings.formattedCode)
                                    .font(.polar(.title3).monospaced().weight(.bold))
                            }
                            Spacer()
                            Button {
                                UIPasteboard.general.string = settings.formattedCode
                                noticeMessage = "Friend code copied."
                            } label: {
                                Label("Copy", systemImage: "doc.on.doc")
                                    .font(.polar(.caption, weight: .semibold))
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)

                            ShareLink(item: "Add me on Polarity with friend code \(settings.formattedCode)") {
                                Image(systemName: "square.and.arrow.up")
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.small)
                        }
                        .padding(.vertical, 4)

                        Button("Reset Friend Code") {
                            Task { await resetCode() }
                        }
                        .disabled(busy)
                    }
                } header: {
                    Text("Profile Friends")
                } footer: {
                    Text("Friends can see when you're online and join your Watch Parties according to your privacy toggles.")
                }

                if let settings {
                    Section("Privacy") {
                        Toggle("Show When Online", isOn: privacyBinding(\.online, settings: settings))
                        Toggle("Show What I'm Watching", isOn: privacyBinding(\.watching, settings: settings))
                        Toggle("Allow Friends to Join My Parties", isOn: privacyBinding(\.joinable, settings: settings))
                    }

                    Section("Add a Friend") {
                        HStack {
                            TextField("ABCD-2345", text: $addCode)
                                .textInputAutocapitalization(.characters)
                                .autocorrectionDisabled()
                                .font(.polar(.body).monospaced())
                            Button("Send") {
                                Task { await sendRequest() }
                            }
                            .disabled(busy || normalizeFriendCode(input: addCode).count != 8)
                            .fontWeight(.semibold)
                        }
                    }

                    if !incomingRequests.isEmpty {
                        Section("Incoming Requests (\(incomingRequests.count))") {
                            ForEach(incomingRequests, id: \.id) { req in
                                HStack(spacing: 10) {
                                    ProfileAvatarView(avatarID: req.avatar, name: req.name, size: 34)
                                    Text(req.name.isEmpty ? "Polarity User" : req.name)
                                        .font(.polar(.subheadline, weight: .medium))
                                    Spacer()
                                    Button("Decline", role: .destructive) {
                                        Task { await respond(otherId: req.id, accept: false) }
                                    }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                                    Button("Accept") {
                                        Task { await respond(otherId: req.id, accept: true) }
                                    }
                                    .buttonStyle(.borderedProminent)
                                    .controlSize(.small)
                                }
                            }
                        }
                    }

                    Section("Friends (\(acceptedFriends.count))") {
                        if acceptedFriends.isEmpty {
                            Text(loading ? "Loading friends…" : "No friends added yet.")
                                .foregroundStyle(.secondary)
                        } else {
                            ForEach(acceptedFriends, id: \.id) { friend in
                                HStack(spacing: 10) {
                                    ProfileAvatarView(avatarID: friend.avatar, name: friend.name, size: 36)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(friend.name.isEmpty ? "Friend" : friend.name)
                                            .font(.polar(.subheadline, weight: .semibold))
                                        Text("Accepted")
                                            .font(.polar(.caption))
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    if let partyCode = model.watchParty.state?.code {
                                        Button("Invite") {
                                            Task { await invite(otherId: friend.id, partyCode: partyCode) }
                                        }
                                        .buttonStyle(.borderedProminent)
                                        .controlSize(.small)
                                    }
                                }
                                .swipeActions {
                                    Button("Remove", role: .destructive) {
                                        Task { await removeFriend(otherId: friend.id) }
                                    }
                                    Button("Block") {
                                        Task { await blockFriend(otherId: friend.id) }
                                    }
                                    .tint(.orange)
                                }
                            }
                        }
                    }

                    if !outgoingRequests.isEmpty {
                        Section("Pending Sent (\(outgoingRequests.count))") {
                            ForEach(outgoingRequests, id: \.id) { req in
                                HStack(spacing: 10) {
                                    ProfileAvatarView(avatarID: req.avatar, name: req.name, size: 32)
                                    Text(req.name.isEmpty ? "Pending User" : req.name)
                                        .font(.polar(.subheadline))
                                    Spacer()
                                    Button("Cancel", role: .destructive) {
                                        Task { await removeFriend(otherId: req.id) }
                                    }
                                    .font(.polar(.caption))
                                }
                            }
                        }
                    }

                    if !blockedFriends.isEmpty {
                        Section("Blocked (\(blockedFriends.count))") {
                            ForEach(blockedFriends, id: \.id) { blk in
                                HStack {
                                    Text(blk.name.isEmpty ? blk.id : blk.name)
                                    Spacer()
                                    Button("Unblock") {
                                        Task { await unblockFriend(otherId: blk.id) }
                                    }
                                    .font(.polar(.caption))
                                }
                            }
                        }
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Friends")
        .refreshable { await load() }
        .task { await load() }
    }

    private func privacyBinding(_ keyPath: KeyPath<FriendSettingsInfo, Bool>, settings current: FriendSettingsInfo) -> Binding<Bool> {
        Binding(
            get: { current[keyPath: keyPath] },
            set: { newValue in
                let online = keyPath == \.online ? newValue : current.online
                let watching = keyPath == \.watching ? newValue : current.watching
                let joinable = keyPath == \.joinable ? newValue : current.joinable
                Task { await updatePrivacy(online: online, watching: watching, joinable: joinable) }
            }
        )
    }

    private func load() async {
        guard let client = model.client, model.accountStatus.signedIn else { return }
        loading = true
        errorMessage = nil
        do {
            settings = try await client.friendsSettings()
            if settings != nil {
                friends = try await client.friendsList()
            } else {
                friends = []
            }
        } catch {
            errorMessage = error.localizedDescription
        }
        loading = false
    }

    private func toggleFriends(_ enabled: Bool) async {
        guard let client = model.client else { return }
        busy = true
        errorMessage = nil
        do {
            settings = try await client.friendsSetEnabled(enabled: enabled)
            friends = settings != nil ? (try await client.friendsList()) : []
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func resetCode() async {
        guard let client = model.client else { return }
        busy = true
        do {
            let next = try await client.friendsResetCode()
            if let s = settings {
                settings = FriendSettingsInfo(
                    code: next,
                    formattedCode: formatFriendCode(input: next),
                    online: s.online,
                    watching: s.watching,
                    joinable: s.joinable
                )
            }
            noticeMessage = "Friend code updated."
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func updatePrivacy(online: Bool, watching: Bool, joinable: Bool) async {
        guard let client = model.client, let s = settings else { return }
        settings = FriendSettingsInfo(code: s.code, formattedCode: s.formattedCode, online: online, watching: watching, joinable: joinable)
        do {
            try await client.friendsSetPrivacy(online: online, watching: watching, joinable: joinable)
        } catch {
            errorMessage = error.localizedDescription
            await load()
        }
    }

    private func sendRequest() async {
        guard let client = model.client else { return }
        busy = true
        errorMessage = nil
        noticeMessage = nil
        do {
            let outcome = try await client.friendsRequest(code: addCode)
            addCode = ""
            switch outcome {
            case .sent: noticeMessage = "Friend request sent."
            case .accepted: noticeMessage = "You are now friends!"
            case .already: noticeMessage = "Already connected."
            case .blocked: noticeMessage = "Could not send request."
            }
            friends = try await client.friendsList()
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func respond(otherId: String, accept: Bool) async {
        guard let client = model.client else { return }
        busy = true
        do {
            try await client.friendsRespond(otherId: otherId, accept: accept)
            friends = try await client.friendsList()
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func removeFriend(otherId: String) async {
        guard let client = model.client else { return }
        do {
            try await client.friendsRemove(otherId: otherId)
            friends = try await client.friendsList()
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func blockFriend(otherId: String) async {
        guard let client = model.client else { return }
        do {
            try await client.friendsBlock(otherId: otherId)
            friends = try await client.friendsList()
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func unblockFriend(otherId: String) async {
        guard let client = model.client else { return }
        do {
            try await client.friendsUnblock(otherId: otherId)
            friends = try await client.friendsList()
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func invite(otherId: String, partyCode: String) async {
        guard let client = model.client else { return }
        do {
            try await client.friendsInvite(otherId: otherId, partyCode: partyCode)
            noticeMessage = "Watch party invite sent."
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
