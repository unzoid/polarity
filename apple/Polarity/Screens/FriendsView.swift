import PolarKit
import SwiftUI
import UIKit

/// Native Friends management screen backed by Supabase RPCs (`crates/app/src/friends.rs`).
struct FriendsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @State private var settings: FriendSettingsInfo?
    @State private var friends: [FriendItem] = []
    @State private var loadedOnce = false
    @State private var loading = false
    @State private var errorMessage: String?
    @State private var noticeMessage: String?
    @State private var addCode = ""
    @State private var searchQuery = ""
    @State private var busy = false
    @State private var copiedCode = false
    @State private var invitedIDs: Set<String> = []
    @State private var invitingIDs: Set<String> = []
    @State private var feedbackCount = 0

    // Confirmation dialogs
    @State private var confirmingResetCode = false
    @State private var friendToRemove: FriendItem?
    @State private var friendToBlock: FriendItem?
    @State private var requestToWithdraw: FriendItem?

    private var normalizedAddCode: String {
        normalizeFriendCode(input: addCode)
    }

    private var incomingRequests: [FriendItem] {
        friends.filter { $0.state == .pending && $0.incoming }
    }

    private var outgoingRequests: [FriendItem] {
        friends.filter { $0.state == .pending && !$0.incoming }
    }

    private var acceptedFriends: [FriendItem] {
        let base = friends
            .filter { $0.state == .accepted }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        let q = searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return base }
        return base.filter { $0.name.lowercased().contains(q) }
    }

    private var totalAcceptedCount: Int {
        friends.filter { $0.state == .accepted }.count
    }

    private var blockedFriends: [FriendItem] {
        friends.filter { $0.state == .blocked }
    }

    var body: some View {
        List {
            if !model.accountStatus.signedIn {
                Section {
                    PolarEmptyState(
                        icon: "person.2",
                        title: "Sign In to Use Friends",
                        message: "Friends are linked to your Polarity account and active profile.",
                        compact: true,
                        actionTitle: "Sign In",
                        actionIcon: "person.badge.key.fill"
                    ) {
                        presentFromRoot { model.showingSignIn = true }
                    }
                    .listRowBackground(Color.clear)
                }
            } else if loading && !loadedOnce {
                Section {
                    VStack(spacing: 12) {
                        ForEach(0..<3, id: \.self) { _ in
                            HStack(spacing: 12) {
                                PolarSkeleton(cornerRadius: 18)
                                    .frame(width: 36, height: 36)
                                VStack(alignment: .leading, spacing: 6) {
                                    PolarSkeleton(cornerRadius: 4)
                                        .frame(width: 140, height: 14)
                                    PolarSkeleton(cornerRadius: 4)
                                        .frame(width: 90, height: 10)
                                }
                                Spacer()
                            }
                            .padding(.vertical, 4)
                        }
                    }
                }
                .polarGroupedRow()
            } else {
                if let errorMessage {
                    Section {
                        HStack(spacing: 10) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.red)
                            Text(errorMessage)
                                .font(.polar(.caption))
                                .foregroundStyle(.red)
                            Spacer()
                            Button("Retry") {
                                Task { await load() }
                            }
                            .font(.polar(.caption, weight: .semibold))
                        }
                    }
                    .polarGroupedRow()
                }

                if let noticeMessage {
                    Section {
                        HStack(spacing: 10) {
                            Image(systemName: "checkmark.circle.fill")
                                .foregroundStyle(.green)
                            Text(noticeMessage)
                                .font(.polar(.caption))
                                .foregroundStyle(.green)
                            Spacer()
                            Button {
                                self.noticeMessage = nil
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.polar(.caption2, weight: .bold))
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Dismiss Notice")
                        }
                    }
                    .polarGroupedRow()
                }

                if let settings {
                    enabledFriendsSections(settings)
                } else {
                    disabledFriendsOnboarding
                }
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .tint(PolarColors.ink)
        .scrollDismissesKeyboard(.interactively)
        .searchable(
            text: $searchQuery,
            placement: .navigationBarDrawer(displayMode: .automatic),
            prompt: "Search friends"
        )
        .navigationTitle("Friends")
        .sensoryFeedback(.selection, trigger: feedbackCount)
        .toolbar {
            if model.accountStatus.signedIn && settings != nil {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        presentFromRoot { model.showingWatchParty = true }
                    } label: {
                        Image(systemName: model.watchParty.isInParty ? "person.2.wave.2.fill" : "person.2.wave.2")
                            .foregroundStyle(PolarColors.ink)
                    }
                    .accessibilityLabel("Watch Party")
                }
            }
        }
        .refreshable { await load() }
        .task { await load() }
        .confirmationDialog(
            "Reset Friend Code?",
            isPresented: $confirmingResetCode,
            titleVisibility: .visible
        ) {
            Button("Generate New Code", role: .destructive) {
                Task { await resetCode() }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Your current friend code will stop working immediately. Existing friends stay connected.")
        }
        .confirmationDialog(
            "Remove \(friendToRemove?.name.isEmpty == false ? friendToRemove!.name : "Friend")?",
            isPresented: Binding(
                get: { friendToRemove != nil },
                set: { if !$0 { friendToRemove = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Remove Friend", role: .destructive) {
                if let target = friendToRemove {
                    Task { await removeFriend(otherId: target.id) }
                }
                friendToRemove = nil
            }
            Button("Cancel", role: .cancel) { friendToRemove = nil }
        } message: {
            Text("You can always add them again later with their friend code.")
        }
        .confirmationDialog(
            "Block \(friendToBlock?.name.isEmpty == false ? friendToBlock!.name : "User")?",
            isPresented: Binding(
                get: { friendToBlock != nil },
                set: { if !$0 { friendToBlock = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Block User", role: .destructive) {
                if let target = friendToBlock {
                    Task { await blockFriend(otherId: target.id) }
                }
                friendToBlock = nil
            }
            Button("Cancel", role: .cancel) { friendToBlock = nil }
        } message: {
            Text("They won't be able to send you friend requests or see your activity until unblocked.")
        }
        .confirmationDialog(
            "Withdraw Friend Request?",
            isPresented: Binding(
                get: { requestToWithdraw != nil },
                set: { if !$0 { requestToWithdraw = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button("Withdraw Request", role: .destructive) {
                if let target = requestToWithdraw {
                    Task { await removeFriend(otherId: target.id) }
                }
                requestToWithdraw = nil
            }
            Button("Cancel", role: .cancel) { requestToWithdraw = nil }
        }
    }

    // MARK: - Onboarding (Friends Off)

    @ViewBuilder
    private var disabledFriendsOnboarding: some View {
        Section {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 12) {
                    Image(systemName: "person.2.fill")
                        .font(.polar(.title2))
                        .foregroundStyle(PolarColors.ink)
                    Text("Connect with Friends")
                        .font(.polar(.headline))
                }
                Text("Add friends with an 8-character friend code, share what you're watching, and invite them into Watch Parties in one tap. Off until you turn it on, for this profile only.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.secondary)

                Button {
                    Task { await toggleFriends(true) }
                } label: {
                    HStack {
                        Spacer()
                        if busy {
                            ProgressView()
                                .tint(PolarColors.pillInk)
                        } else {
                            Text("Turn On Friends")
                        }
                        Spacer()
                    }
                }
                .buttonStyle(PolarPrimaryPillButtonStyle())
                .disabled(busy)
                .padding(.top, 4)
            }
            .padding(.vertical, 6)
        } header: {
            Text("Profile Friends")
        } footer: {
            Text("You control whether friends can see when you're online, what you watch, or join your parties.")
        }
        .polarGroupedRow()
    }

    // MARK: - Active Friends Sections

    @ViewBuilder
    private func enabledFriendsSections(_ settings: FriendSettingsInfo) -> some View {
        Section {
            Toggle("Enable Friends for This Profile", isOn: Binding(
                get: { self.settings != nil },
                set: { enabled in
                    Task { await toggleFriends(enabled) }
                }
            ))
            .tint(accent)
            .disabled(busy)

            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Your Friend Code")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                    Text(settings.formattedCode)
                        .font(.polar(.title3).monospaced().weight(.bold))
                        .accessibilityLabel("Friend code \(settings.code.map(String.init).joined(separator: " "))")
                }
                Spacer()
                Button {
                    copyFriendCode(settings.formattedCode)
                } label: {
                    Label(copiedCode ? "Copied" : "Copy", systemImage: copiedCode ? "checkmark" : "doc.on.doc")
                        .font(.polar(.caption, weight: .semibold))
                }
                .buttonStyle(.bordered)
                .tint(PolarColors.ink)
                .frame(minHeight: 40)

                ShareLink(item: "Add me on Polarity with friend code \(settings.formattedCode)") {
                    Image(systemName: "square.and.arrow.up")
                        .foregroundStyle(PolarColors.pillInk)
                        .frame(width: 40, height: 36)
                        .background(PolarColors.pillLight, in: Capsule())
                }
                .buttonStyle(.plain)
                .frame(minHeight: 40)
                .accessibilityLabel("Share Friend Code")
            }
            .padding(.vertical, 4)

            Button {
                confirmingResetCode = true
            } label: {
                Label("Reset Friend Code", systemImage: "arrow.triangle.2.circlepath")
                    .foregroundStyle(PolarColors.ink)
            }
            .disabled(busy)
        } header: {
            Text("Profile Friends")
        } footer: {
            Text("Friends can see when you're online and join your Watch Parties according to your privacy toggles.")
        }
        .polarGroupedRow()

        if let party = model.watchParty.state {
            Section {
                HStack(spacing: 12) {
                    Image(systemName: "person.2.wave.2.fill")
                        .font(.polar(.title3))
                        .foregroundStyle(PolarColors.ink)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Active Watch Party · \(party.code)")
                            .font(.polar(.subheadline, weight: .semibold).monospacedDigit())
                        Text("Tap Invite next to any friend below to send them this room.")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Open") {
                        presentFromRoot { model.showingWatchParty = true }
                    }
                    .buttonStyle(.bordered)
                    .tint(PolarColors.ink)
                    .frame(minHeight: 40)
                }
            }
            .polarGroupedRow()
        }

        Section("Add a Friend") {
            HStack(spacing: 8) {
                TextField("ABCD-2345", text: $addCode)
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                    .font(.polar(.body).monospaced())
                    .submitLabel(.send)
                    .onSubmit {
                        if !busy && normalizedAddCode.count == 8 {
                            Task { await sendRequest() }
                        }
                    }

                if addCode.isEmpty {
                    Button {
                        if let pasted = UIPasteboard.general.string {
                            addCode = formatFriendCode(input: pasted)
                        }
                    } label: {
                        Image(systemName: "doc.on.clipboard")
                            .font(.polar(.subheadline))
                    }
                    .buttonStyle(.bordered)
                    .tint(PolarColors.ink)
                    .frame(minHeight: 40)
                    .accessibilityLabel("Paste Friend Code")
                }

                Button {
                    Task { await sendRequest() }
                } label: {
                    if busy {
                        ProgressView()
                            .controlSize(.small)
                    } else {
                        Text("Send")
                            .fontWeight(.semibold)
                            .foregroundStyle(PolarColors.ink)
                    }
                }
                .disabled(busy || normalizedAddCode.count != 8)
            }

            if !addCode.isEmpty && normalizedAddCode.count < 8 {
                Text("Friend codes are 8 characters (\(normalizedAddCode.count)/8).")
                    .font(.polar(.caption).monospacedDigit())
                    .foregroundStyle(.secondary)
            }
        }
        .polarGroupedRow()

        if !incomingRequests.isEmpty {
            Section("Incoming Requests (\(incomingRequests.count))") {
                ForEach(incomingRequests, id: \.id) { req in
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: req.avatar, name: req.name, size: 36)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(req.name.isEmpty ? "Polarity User" : req.name)
                                .font(.polar(.subheadline, weight: .semibold))
                                .lineLimit(1)
                            Text("Wants to be friends")
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 4)
                        Button("Decline", role: .destructive) {
                            Task { await respond(otherId: req.id, accept: false) }
                        }
                        .buttonStyle(.bordered)
                        .frame(minHeight: 40)
                        .disabled(busy)

                        Button {
                            Task { await respond(otherId: req.id, accept: true) }
                        } label: {
                            Text("Accept")
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.pillInk)
                                .padding(.horizontal, 14)
                                .frame(minHeight: 34)
                                .background(PolarColors.pillLight, in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .frame(minHeight: 40)
                        .disabled(busy)
                    }
                    .contextMenu {
                        Button(role: .destructive) {
                            friendToBlock = req
                        } label: {
                            Label("Block User", systemImage: "hand.raised")
                        }
                    }
                }
            }
            .polarGroupedRow()
        }

        Section("Friends (\(totalAcceptedCount))") {
            if totalAcceptedCount == 0 {
                Text(loading ? "Loading friends…" : "No friends yet. Share your code above, or add a friend by theirs.")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.secondary)
            } else if acceptedFriends.isEmpty {
                Text("No friends match \"\(searchQuery)\".")
                    .font(.polar(.subheadline))
                    .foregroundStyle(.secondary)
            } else {
                ForEach(acceptedFriends, id: \.id) { friend in
                    friendRow(friend)
                }
            }
        }
        .polarGroupedRow()

        if !outgoingRequests.isEmpty {
            Section("Pending Sent (\(outgoingRequests.count))") {
                ForEach(outgoingRequests, id: \.id) { req in
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: req.avatar, name: req.name, size: 34)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(req.name.isEmpty ? "Pending User" : req.name)
                                .font(.polar(.subheadline, weight: .medium))
                            Text("Request sent")
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Withdraw", role: .destructive) {
                            requestToWithdraw = req
                        }
                        .font(.polar(.caption, weight: .semibold))
                    }
                }
            }
            .polarGroupedRow()
        }

        if !blockedFriends.isEmpty {
            Section("Blocked (\(blockedFriends.count))") {
                ForEach(blockedFriends, id: \.id) { blk in
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: blk.avatar, name: blk.name, size: 32)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(blk.name.isEmpty ? blk.id : blk.name)
                                .font(.polar(.subheadline))
                            Text("Blocked")
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Unblock") {
                            Task { await unblockFriend(otherId: blk.id) }
                        }
                        .buttonStyle(.bordered)
                        .tint(PolarColors.ink)
                        .frame(minHeight: 40)
                    }
                }
            }
            .polarGroupedRow()
        }

        Section("Privacy") {
            Toggle("Show When Online", isOn: privacyBinding(\.online, settings: settings))
                .tint(accent)
            Toggle("Show What I'm Watching", isOn: privacyBinding(\.watching, settings: settings))
                .tint(accent)
            Toggle("Allow Friends to Join My Parties", isOn: privacyBinding(\.joinable, settings: settings))
                .tint(accent)
        }
        .polarGroupedRow()
    }

    private func friendRow(_ friend: FriendItem) -> some View {
        let partyCode = model.watchParty.state?.code
        let isInvited = invitedIDs.contains(friend.id)
        let isInviting = invitingIDs.contains(friend.id)

        return HStack(spacing: 10) {
            ProfileAvatarView(avatarID: friend.avatar, name: friend.name, size: 38)
            VStack(alignment: .leading, spacing: 2) {
                Text(friend.name.isEmpty ? "Friend" : friend.name)
                    .font(.polar(.subheadline, weight: .semibold))
                    .lineLimit(1)
                Text(isInvited ? "Watch party invite sent" : "Friend")
                    .font(.polar(.caption))
                    .foregroundStyle(isInvited ? PolarColors.ink : .secondary)
            }
            Spacer(minLength: 4)

            if let partyCode {
                Button {
                    Task { await invite(otherId: friend.id, partyCode: partyCode) }
                } label: {
                    Group {
                        if isInviting {
                            ProgressView()
                                .controlSize(.small)
                                .tint(PolarColors.pillInk)
                        } else {
                            Text(isInvited ? "Invited" : "Invite")
                                .font(.polar(.caption, weight: .semibold))
                        }
                    }
                    .foregroundStyle(isInvited ? PolarColors.inkSecondary : PolarColors.pillInk)
                    .padding(.horizontal, 14)
                    .frame(minHeight: 34)
                    .background(isInvited ? PolarColors.surfaceElevated : PolarColors.pillLight, in: Capsule())
                }
                .buttonStyle(.plain)
                .frame(minHeight: 40)
                .disabled(isInviting || isInvited)
            }

            Menu {
                if let partyCode {
                    Button {
                        Task { await invite(otherId: friend.id, partyCode: partyCode) }
                    } label: {
                        Label("Invite to Watch Party", systemImage: "person.2.wave.2")
                    }
                    .disabled(isInviting || isInvited)
                }
                Button(role: .destructive) {
                    friendToRemove = friend
                } label: {
                    Label("Remove Friend", systemImage: "person.badge.minus")
                }
                Button(role: .destructive) {
                    friendToBlock = friend
                } label: {
                    Label("Block User", systemImage: "hand.raised")
                }
            } label: {
                Image(systemName: "ellipsis.circle")
                    .font(.polar(.body))
                    .foregroundStyle(.secondary)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Actions for \(friend.name)")
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            Button("Remove", role: .destructive) {
                friendToRemove = friend
            }
            Button("Block") {
                friendToBlock = friend
            }
            .tint(.orange)
        }
        .contextMenu {
            if let partyCode {
                Button {
                    Task { await invite(otherId: friend.id, partyCode: partyCode) }
                } label: {
                    Label("Invite to Watch Party", systemImage: "person.2.wave.2")
                }
            }
            Button(role: .destructive) {
                friendToRemove = friend
            } label: {
                Label("Remove Friend", systemImage: "person.badge.minus")
            }
            Button(role: .destructive) {
                friendToBlock = friend
            } label: {
                Label("Block User", systemImage: "hand.raised")
            }
        }
    }

    // MARK: - Actions

    /// Dismisses the enclosing Settings sheet before presenting another root sheet (`AppShellView`)
    /// so iOS never swallows a simultaneous modal presentation.
    private func presentFromRoot(_ action: @escaping @MainActor () -> Void) {
        if model.showingSettings {
            model.showingSettings = false
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(350))
                action()
            }
        } else {
            action()
        }
    }

    private func copyFriendCode(_ formatted: String) {
        UIPasteboard.general.string = "Add me on Polarity with friend code \(formatted)"
        copiedCode = true
        feedbackCount += 1
        Task {
            try? await Task.sleep(for: .seconds(2))
            copiedCode = false
        }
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
        loadedOnce = true
        loading = false
    }

    private func toggleFriends(_ enabled: Bool) async {
        guard let client = model.client else { return }
        busy = true
        errorMessage = nil
        do {
            settings = try await client.friendsSetEnabled(enabled: enabled)
            friends = settings != nil ? (try await client.friendsList()) : []
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func resetCode() async {
        guard let client = model.client else { return }
        busy = true
        errorMessage = nil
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
            feedbackCount += 1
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
            feedbackCount += 1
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
            case .already: noticeMessage = "Already friends, or request already sent."
            case .blocked: noticeMessage = "Could not send request to that profile."
            }
            friends = try await client.friendsList()
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func respond(otherId: String, accept: Bool) async {
        guard let client = model.client else { return }
        busy = true
        errorMessage = nil
        do {
            try await client.friendsRespond(otherId: otherId, accept: accept)
            friends = try await client.friendsList()
            noticeMessage = accept ? "Friend request accepted." : "Request declined."
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func removeFriend(otherId: String) async {
        guard let client = model.client else { return }
        errorMessage = nil
        do {
            try await client.friendsRemove(otherId: otherId)
            friends = try await client.friendsList()
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func blockFriend(otherId: String) async {
        guard let client = model.client else { return }
        errorMessage = nil
        do {
            try await client.friendsBlock(otherId: otherId)
            friends = try await client.friendsList()
            noticeMessage = "User blocked."
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func unblockFriend(otherId: String) async {
        guard let client = model.client else { return }
        errorMessage = nil
        do {
            try await client.friendsUnblock(otherId: otherId)
            friends = try await client.friendsList()
            noticeMessage = "User unblocked."
            feedbackCount += 1
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func invite(otherId: String, partyCode: String) async {
        guard let client = model.client else { return }
        invitingIDs.insert(otherId)
        errorMessage = nil
        do {
            try await client.friendsInvite(otherId: otherId, partyCode: partyCode)
            invitedIDs.insert(otherId)
            noticeMessage = "Watch party invite sent."
            feedbackCount += 1
            Task {
                try? await Task.sleep(for: .seconds(4))
                invitedIDs.remove(otherId)
            }
        } catch {
            errorMessage = error.localizedDescription
        }
        invitingIDs.remove(otherId)
    }
}
