import PolarKit
import SwiftUI
import UIKit

/// Native Watch Party host/join, member roster, friend invites, rules, chat, reactions,
/// stream launcher, and `ShareLink` sheet.
struct WatchPartySheetView: View {
    @Bindable var model: AppModel
    var currentMedia: PartyMediaInfo?
    var currentPosition: Double = 0
    var currentPaused: Bool = false
    /// When presented from inside `PlayerView`, transitions the existing player in-place
    /// instead of stacking a second `.fullScreenCover` `PlayerView` (`APPLE-8`).
    var onSwitchToPartyMedia: ((PartyPlaybackInfo) -> Void)? = nil

    @Environment(\.dismiss) private var dismiss
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarAccent) private var accent

    @State private var codeInput = ""
    @State private var chatInput = ""
    @State private var busy = false
    @State private var openingStream = false
    @State private var copiedNotice = false
    @State private var copiedLogNotice = false
    @State private var feedbackCount = 0

    // Stream launching from outside the player
    @State private var sourceSheetRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourceDismiss = false
    @State private var directPlaybackRequest: PlaybackSessionRequest?
    @State private var streamError: String?

    // Friends quick-invite inside an active room
    @State private var acceptedFriends: [FriendItem] = []
    @State private var loadedFriends = false
    @State private var invitingFriendIDs: Set<String> = []
    @State private var invitedFriendIDs: Set<String> = []
    @State private var friendInviteError: String?

    // Confirmation dialogs
    @State private var confirmingLeave = false
    @State private var confirmingEnd = false
    @State private var memberToKick: PartyMemberInfo?
    @State private var memberToPromote: PartyMemberInfo?

    private var party: PartySnapshot? { model.watchParty.state }

    private var normalizedCodeInput: String {
        Self.extractPartyCode(from: codeInput)
    }

    var body: some View {
        NavigationStack {
            List {
                if let exit = model.watchParty.exitNotice {
                    Section {
                        HStack(spacing: 10) {
                            Image(systemName: "info.circle.fill")
                                .foregroundStyle(.orange)
                            Text(exit.text)
                                .font(.polar(.subheadline))
                            Spacer()
                            Button("OK") { model.watchParty.dismissExit() }
                                .font(.polar(.caption, weight: .semibold))
                        }
                    }
                    .polarGroupedRow()
                }

                if let error = model.watchParty.errorMessage {
                    Section {
                        HStack(spacing: 10) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.red)
                            Text(error)
                                .font(.polar(.caption))
                                .foregroundStyle(.red)
                            Spacer()
                            Button {
                                model.watchParty.errorMessage = nil
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.polar(.caption2, weight: .bold))
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Dismiss Error")
                        }
                    }
                    .polarGroupedRow()
                }

                if let streamError {
                    Section {
                        HStack(spacing: 10) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.red)
                            Text(streamError)
                                .font(.polar(.caption))
                                .foregroundStyle(.red)
                            Spacer()
                            Button {
                                self.streamError = nil
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.polar(.caption2, weight: .bold))
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .polarGroupedRow()
                }

                if let party {
                    livePartySections(party)
                } else {
                    startOrJoinSections
                }
            }
            .listStyle(.insetGrouped)
            .polarGroupedList()
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(party.map { "Party · \($0.code)" } ?? "Watch Party")
            .navigationBarTitleDisplayMode(.inline)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(PolarColors.ink)
                }
            }
            .onAppear {
                consumePendingPartyCode()
            }
            .onChange(of: model.pendingPartyCode) { _, _ in
                consumePendingPartyCode()
            }
            .task(id: party?.code) {
                guard party != nil, model.accountStatus.signedIn, !loadedFriends else { return }
                await loadFriendsForInvite()
            }
            .confirmationDialog(
                "Leave Watch Party?",
                isPresented: $confirmingLeave,
                titleVisibility: .visible
            ) {
                Button("Leave Party", role: .destructive) {
                    model.watchParty.leaveParty()
                    feedbackCount += 1
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                if party?.isHost == true {
                    Text("You're the host. Leaving will hand host controls to another member if anyone remains.")
                } else {
                    Text("Your playback will no longer stay in sync with the room.")
                }
            }
            .confirmationDialog(
                "End Party for Everyone?",
                isPresented: $confirmingEnd,
                titleVisibility: .visible
            ) {
                Button("End Party for Everyone", role: .destructive) {
                    model.watchParty.endParty()
                    feedbackCount += 1
                }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("This closes the room immediately for all members.")
            }
            .confirmationDialog(
                "Remove \(memberToKick?.name ?? "Member")?",
                isPresented: Binding(
                    get: { memberToKick != nil },
                    set: { if !$0 { memberToKick = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button("Remove from Party", role: .destructive) {
                    if let target = memberToKick {
                        model.watchParty.kick(memberId: target.id)
                        feedbackCount += 1
                    }
                    memberToKick = nil
                }
                Button("Cancel", role: .cancel) { memberToKick = nil }
            } message: {
                Text("They will be disconnected from this Watch Party.")
            }
            .confirmationDialog(
                "Make \(memberToPromote?.name ?? "Member") the Host?",
                isPresented: Binding(
                    get: { memberToPromote != nil },
                    set: { if !$0 { memberToPromote = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button("Transfer Host Controls") {
                    if let target = memberToPromote {
                        model.watchParty.makeHost(memberId: target.id)
                        feedbackCount += 1
                    }
                    memberToPromote = nil
                }
                Button("Cancel", role: .cancel) { memberToPromote = nil }
            } message: {
                Text("They will be able to manage room rules, admit joiners, and end the party.")
            }
            .fullScreenCover(item: $sourceSheetRequest, onDismiss: {
                if openSettingsAfterSourceDismiss {
                    openSettingsAfterSourceDismiss = false
                    dismiss()
                    model.showingSettings = true
                }
            }) { req in
                SourcesOverlayView(
                    request: req,
                    model: model,
                    onRequestSettings: { openSettingsAfterSourceDismiss = true }
                )
                .polarityPreferences(model.settings)
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .fullScreenCover(item: $directPlaybackRequest) { playback in
                PlayerView(request: playback, model: model)
            }
        }
        .tint(PolarColors.ink)
    }

    // MARK: - Start / Join

    @ViewBuilder
    private var startOrJoinSections: some View {
        if let media = currentMedia {
            Section {
                Button {
                    Task { await startHosting(media: media) }
                } label: {
                    HStack {
                        Label("Start Watch Party", systemImage: "person.2.wave.2.fill")
                            .fontWeight(.semibold)
                        Spacer()
                        if busy { ProgressView() }
                    }
                }
                .disabled(busy)
            } header: {
                Text("Host Current Video")
            } footer: {
                Text("Stream URLs stay on your device. Friends match the same episode from their own add-ons and stay in sync.")
            }
            .polarGroupedRow()
        } else {
            Section {
                HStack(spacing: 12) {
                    Image(systemName: "person.2.wave.2.fill")
                        .font(.polar(.title2))
                        .foregroundStyle(PolarColors.ink)
                    VStack(alignment: .leading, spacing: 3) {
                        Text("Watch Together in Sync")
                            .font(.polar(.headline))
                        Text("Join an existing room below with a 6-character code or invite link, or start hosting from inside the video player.")
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                    }
                }
                .padding(.vertical, 4)
            }
            .polarGroupedRow()
        }

        Section {
            HStack(spacing: 8) {
                TextField("6-character code or invite link", text: $codeInput)
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                    .font(.polar(.body).monospaced())
                    .submitLabel(.join)
                    .onSubmit {
                        if !busy && normalizedCodeInput.count == 6 {
                            Task { await join() }
                        }
                    }
                    .onChange(of: codeInput) { _, newValue in
                        let extracted = Self.extractPartyCode(from: newValue)
                        if extracted != newValue && !newValue.contains("://") && !newValue.contains("/") {
                            codeInput = extracted
                        }
                    }

                if codeInput.isEmpty {
                    Button {
                        if let pasted = UIPasteboard.general.string {
                            let extracted = Self.extractPartyCode(from: pasted)
                            codeInput = extracted.isEmpty ? pasted : extracted
                        }
                    } label: {
                        Image(systemName: "doc.on.clipboard")
                            .font(.polar(.subheadline))
                    }
                    .buttonStyle(.bordered)
                    .frame(minHeight: 40)
                    .accessibilityLabel("Paste Party Code")
                }
            }

            if !normalizedCodeInput.isEmpty {
                codeTiles(normalizedCodeInput)
                    .padding(.vertical, 4)
            }

            Button {
                Task { await join() }
            } label: {
                HStack {
                    Label("Join Watch Party", systemImage: "arrow.right.circle.fill")
                        .fontWeight(.semibold)
                    Spacer()
                    if busy { ProgressView() }
                }
            }
            .disabled(busy || normalizedCodeInput.count != 6)
        } header: {
            Text("Join by Code or Link")
        } footer: {
            if !codeInput.isEmpty && normalizedCodeInput.count < 6 {
                Text("Party codes are 6 characters (\(normalizedCodeInput.count)/6).")
            } else {
                Text("Enter a 6-character code or paste a Polarity invite link from Desktop, Android, or iOS.")
            }
        }
        .polarGroupedRow()
    }

    // MARK: - Active Room

    @ViewBuilder
    private func livePartySections(_ party: PartySnapshot) -> some View {
        Section {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(statusColor(party.status))
                            .frame(width: 8, height: 8)
                        Text(statusLabel(party))
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    if party.rules.locked {
                        Label("Locked", systemImage: "lock.fill")
                            .font(.polar(.caption2, weight: .semibold))
                            .foregroundStyle(.orange)
                    }
                }

                codeTiles(party.code)
                    .accessibilityLabel("Party code \(party.code.map(String.init).joined(separator: " "))")

                HStack(spacing: 10) {
                    Button {
                        copyInvite(party)
                    } label: {
                        Label(copiedNotice ? "Copied" : "Copy Code", systemImage: copiedNotice ? "checkmark" : "doc.on.doc")
                            .font(.polar(.caption, weight: .semibold))
                            .frame(maxWidth: .infinity, minHeight: 36)
                    }
                    .buttonStyle(.bordered)
                    .tint(PolarColors.ink)

                    ShareLink(
                        item: model.watchParty.inviteShareURL(code: party.code),
                        subject: Text("Join my Polarity Watch Party"),
                        message: Text(inviteMessage(for: party))
                    ) {
                        Label("Share Invite", systemImage: "square.and.arrow.up")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                }
            }
            .padding(.vertical, 4)

            if let pb = party.playback {
                let onRoomVideo = currentMedia?.videoId == pb.media.videoId
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Image(systemName: pb.paused || pb.held ? "pause.circle.fill" : "play.circle.fill")
                            .font(.polar(.title2))
                            .foregroundStyle(PolarColors.ink)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(pb.media.label ?? pb.media.videoId)
                                .font(.polar(.subheadline, weight: .semibold))
                                .lineLimit(2)
                            HStack(spacing: 6) {
                                Text(pb.held ? "Waiting for everyone to load…" : (pb.paused ? "Paused" : "Playing in sync"))
                                    .font(.polar(.caption))
                                    .foregroundStyle(.secondary)
                                if pb.expectedPosition > 0 {
                                    Text("· \(Self.formatTimestamp(pb.expectedPosition))")
                                        .font(.polar(.caption).monospacedDigit())
                                        .foregroundStyle(.secondary)
                                }
                            }
                        }
                        Spacer(minLength: 4)
                        if onRoomVideo {
                            Button("Sync") {
                                model.watchParty.syncNow()
                                feedbackCount += 1
                            }
                            .buttonStyle(.bordered)
                            .frame(minHeight: 40)
                        }
                    }

                    if !onRoomVideo {
                        HStack(spacing: 8) {
                            Button {
                                Task { await openPartyStream(pb) }
                            } label: {
                                HStack {
                                    Spacer()
                                    if openingStream {
                                        ProgressView()
                                            .controlSize(.small)
                                            .tint(PolarColors.pillInk)
                                    } else {
                                        Label("Watch Current Stream", systemImage: "play.fill")
                                    }
                                    Spacer()
                                }
                            }
                            .buttonStyle(PolarPrimaryPillButtonStyle())
                            .disabled(openingStream)

                            if pb.media.url == nil && drawer != nil {
                                Button {
                                    openPartyTitleDetails(pb.media)
                                } label: {
                                    Image(systemName: "info.circle")
                                        .font(.polar(.body))
                                }
                                .buttonStyle(.bordered)
                                .accessibilityLabel("Open Title Details")
                            }
                        }
                    }
                }
                .padding(.vertical, 2)
            }

            if party.isHost {
                Button {
                    model.watchParty.syncEveryone(position: currentMedia != nil ? currentPosition : nil)
                    feedbackCount += 1
                } label: {
                    Label("Sync Everyone to Me", systemImage: "arrow.triangle.2.circlepath")
                }
            }
        } header: {
            Text("Room")
        }
        .polarGroupedRow()

        if party.isHost && !party.knockers.isEmpty {
            Section("Waiting to Join (\(party.knockers.count))") {
                ForEach(party.knockers, id: \.id) { knocker in
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: knocker.avatar, name: knocker.name, size: 34)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(knocker.name)
                                .font(.polar(.subheadline, weight: .semibold))
                            Text("Wants to join")
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Decline", role: .destructive) {
                            model.watchParty.deny(memberId: knocker.id)
                            feedbackCount += 1
                        }
                        .buttonStyle(.bordered)
                        .frame(minHeight: 40)
                        Button {
                            model.watchParty.admit(memberId: knocker.id)
                            feedbackCount += 1
                        } label: {
                            Text("Let In")
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.pillInk)
                                .padding(.horizontal, 14)
                                .frame(minHeight: 34)
                                .background(PolarColors.pillLight, in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .frame(minHeight: 40)
                    }
                }
            }
            .polarGroupedRow()
        }

        Section("Members (\(party.members.count))") {
            ForEach(party.members, id: \.id) { member in
                HStack(spacing: 10) {
                    ProfileAvatarView(avatarID: member.avatar, name: member.name, size: 36)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(member.name)
                                .font(.polar(.subheadline, weight: .semibold))
                            if member.isHost {
                                Text("HOST")
                                    .font(.polar(.caption2, weight: .bold))
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(PolarColors.surfaceElevated, in: Capsule())
                                    .overlay(Capsule().strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.5))
                                    .foregroundStyle(PolarColors.ink)
                            }
                            if member.isMe {
                                Text("You")
                                    .font(.polar(.caption2))
                                    .foregroundStyle(.secondary)
                            }
                        }
                        HStack(spacing: 6) {
                            Text(member.status)
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                            if let behind = member.behindSeconds, behind > 0 {
                                Text("· \(behind)s behind")
                                    .font(.polar(.caption).monospacedDigit())
                                    .foregroundStyle(.orange)
                            }
                        }
                    }
                    Spacer()

                    if isMemberBuffering(member.status) {
                        ProgressView()
                            .controlSize(.small)
                    }

                    if party.isHost && !member.isMe {
                        Menu {
                            Button {
                                memberToPromote = member
                            } label: {
                                Label("Make Host", systemImage: "crown")
                            }
                            Button(role: .destructive) {
                                memberToKick = member
                            } label: {
                                Label("Remove from Party", systemImage: "person.badge.minus")
                            }
                        } label: {
                            Image(systemName: "ellipsis.circle")
                                .font(.polar(.body))
                                .foregroundStyle(.secondary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel("Host actions for \(member.name)")
                    }
                }
                .contextMenu {
                    if party.isHost && !member.isMe {
                        Button {
                            memberToPromote = member
                        } label: {
                            Label("Make Host", systemImage: "crown")
                        }
                        Button(role: .destructive) {
                            memberToKick = member
                        } label: {
                            Label("Remove from Party", systemImage: "person.badge.minus")
                        }
                    }
                }
            }
        }
        .polarGroupedRow()

        if !party.knocking && !acceptedFriends.isEmpty {
            Section("Invite Friends") {
                if let friendInviteError {
                    Text(friendInviteError)
                        .font(.polar(.caption))
                        .foregroundStyle(.red)
                }
                ForEach(acceptedFriends, id: \.id) { friend in
                    let isInvited = invitedFriendIDs.contains(friend.id)
                    let isInviting = invitingFriendIDs.contains(friend.id)
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: friend.avatar, name: friend.name, size: 32)
                        Text(friend.name.isEmpty ? "Friend" : friend.name)
                            .font(.polar(.subheadline, weight: .medium))
                            .lineLimit(1)
                        Spacer()
                        Button {
                            Task { await inviteFriend(friend.id, partyCode: party.code) }
                        } label: {
                            if isInviting {
                                ProgressView()
                                    .controlSize(.small)
                            } else {
                                Text(isInvited ? "Invited" : "Invite")
                            }
                        }
                        .buttonStyle(.bordered)
                        .frame(minHeight: 40)
                        .disabled(isInviting || isInvited)
                    }
                }
            }
            .polarGroupedRow()
        }

        if !party.knocking {
            Section("Reactions & Chat") {
                HStack(spacing: 8) {
                    ForEach(partyReactions(), id: \.self) { emoji in
                        Button {
                            model.watchParty.sendReaction(emoji)
                            feedbackCount += 1
                        } label: {
                            Text(emoji)
                                .font(.polar(.title3))
                                .frame(maxWidth: .infinity, minHeight: 44)
                                .background(PolarColors.surfaceElevated, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("React with \(emoji)")
                    }
                }

                if !party.reactions.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(party.reactions.suffix(6), id: \.id) { reaction in
                                HStack(spacing: 4) {
                                    Text(reaction.emoji)
                                    if let who = reaction.authorName, !who.isEmpty {
                                        Text(who)
                                            .font(.polar(.caption2))
                                            .foregroundStyle(.secondary)
                                    }
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4)
                                .background(PolarColors.surfaceElevated, in: Capsule())
                            }
                        }
                    }
                }

                if !party.notes.isEmpty {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(party.notes.suffix(3), id: \.id) { note in
                            Text(note.system ? note.text : "\(note.authorName ?? "Someone") \(note.text)")
                                .font(.polar(.caption))
                                .foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 2)
                }

                if party.chat.isEmpty {
                    Text("No messages yet — send a reaction or say hi!")
                        .font(.polar(.caption))
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(party.chat.suffix(20), id: \.id) { line in
                        HStack(alignment: .top, spacing: 8) {
                            ProfileAvatarView(avatarID: line.authorAvatar, name: line.authorName, size: 24)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(line.authorName)
                                    .font(.polar(.caption2, weight: .semibold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                Text(line.text)
                                    .font(.polar(.subheadline))
                            }
                        }
                        .padding(.vertical, 2)
                    }
                }

                HStack(spacing: 8) {
                    TextField("Say something…", text: $chatInput)
                        .submitLabel(.send)
                        .onSubmit(sendChat)
                        .onChange(of: chatInput) { _, next in
                            if next.count > 240 {
                                chatInput = String(next.prefix(240))
                            }
                        }
                    Button("Send", action: sendChat)
                        .disabled(chatInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .fontWeight(.semibold)
                }
            }
            .polarGroupedRow()
        }

        if party.isHost {
            Section("Host Controls") {
                ruleToggle(
                    title: "Lock Room",
                    caption: "No new joins until you unlock the room.",
                    isOn: Binding(
                        get: { party.rules.locked },
                        set: { model.watchParty.updateRules(locked: $0) }
                    )
                )
                ruleToggle(
                    title: "Approve New Joiners",
                    caption: "New people wait until you let them in.",
                    isOn: Binding(
                        get: { party.rules.approveJoins },
                        set: { model.watchParty.updateRules(approveJoins: $0) }
                    )
                )
                ruleToggle(
                    title: "Host-Only Playback Controls",
                    caption: "Only you can play, pause, seek, or switch episodes.",
                    isOn: Binding(
                        get: { party.rules.hostOnlyControl },
                        set: { model.watchParty.updateRules(hostOnlyControl: $0) }
                    )
                )
                ruleToggle(
                    title: "Wait While Loading",
                    caption: "Hold playback while someone is still loading.",
                    isOn: Binding(
                        get: { party.rules.waitForLoading },
                        set: { model.watchParty.updateRules(waitForLoading: $0) }
                    )
                )
                ruleToggle(
                    title: "Pause When Anyone Buffers",
                    caption: "Hold playback while a member's video stalls.",
                    isOn: Binding(
                        get: { party.rules.waitForStalls },
                        set: { model.watchParty.updateRules(waitForStalls: $0) }
                    )
                )
            }
            .polarGroupedRow()
        }

        Section {
            ruleToggle(
                title: "Quiet Mode",
                caption: "Mute party chimes and join/leave notices.",
                isOn: Binding(
                    get: { party.quiet },
                    set: { model.watchParty.setQuiet($0) }
                )
            )

            Button {
                UIPasteboard.general.string = model.watchParty.partyLog()
                copiedLogNotice = true
                feedbackCount += 1
                Task {
                    try? await Task.sleep(for: .seconds(2))
                    copiedLogNotice = false
                }
            } label: {
                Label(
                    copiedLogNotice ? "Party Log Copied" : "Copy Party Log",
                    systemImage: copiedLogNotice ? "checkmark.circle.fill" : "doc.text"
                )
            }

            Button("Leave Party", role: .destructive) {
                confirmingLeave = true
            }

            if party.isHost {
                Button("End Party for Everyone", role: .destructive) {
                    confirmingEnd = true
                }
            }
        }
        .polarGroupedRow()
    }

    private func codeTiles(_ code: String) -> some View {
        let chars = Array(code.prefix(6))
        return HStack(spacing: 8) {
            ForEach(0..<6, id: \.self) { idx in
                let ch = idx < chars.count ? String(chars[idx]) : ""
                Text(ch)
                    .font(.polar(.title2, weight: .bold).monospaced())
                    .foregroundStyle(PolarColors.ink)
                    .frame(maxWidth: .infinity)
                    .frame(height: 44)
                    .background(PolarColors.surfaceElevated, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(idx < chars.count ? PolarColors.hairlineStrong : PolarColors.hairline, lineWidth: 1)
                    )
            }
        }
    }

    private func ruleToggle(title: String, caption: String, isOn: Binding<Bool>) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.polar(.subheadline))
                Text(caption)
                    .font(.polar(.caption))
                    .foregroundStyle(.secondary)
            }
        }
        .tint(accent)
    }

    // MARK: - Actions & Stream Launching

    private func startHosting(media: PartyMediaInfo) async {
        busy = true
        _ = await model.watchParty.startParty(media: media, position: currentPosition, paused: currentPaused)
        feedbackCount += 1
        busy = false
    }

    private func join() async {
        let code = normalizedCodeInput
        guard code.count == 6 else { return }
        busy = true
        await model.watchParty.joinParty(code: code)
        feedbackCount += 1
        busy = false
    }

    private func sendChat() {
        let text = chatInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        model.watchParty.sendChat(text)
        chatInput = ""
        feedbackCount += 1
    }

    private func consumePendingPartyCode() {
        guard let pending = model.pendingPartyCode else { return }
        let extracted = Self.extractPartyCode(from: pending)
        codeInput = extracted.isEmpty ? pending : extracted
        model.pendingPartyCode = nil
        if party == nil && normalizedCodeInput.count == 6 {
            Task { await join() }
        }
    }

    private func copyInvite(_ party: PartySnapshot) {
        UIPasteboard.general.string = party.code
        copiedNotice = true
        feedbackCount += 1
        Task {
            try? await Task.sleep(for: .seconds(2))
            copiedNotice = false
        }
    }

    private func inviteMessage(for party: PartySnapshot) -> String {
        let link = model.watchParty.deepLinkURL(code: party.code).absoluteString
        if let label = party.playback?.media.label?.trimmingCharacters(in: .whitespacesAndNewlines), !label.isEmpty {
            return "Watch \(label) with me on Polarity · \(link) (Party code: \(party.code))"
        }
        return "Watch with me on Polarity · \(link) (Party code: \(party.code))"
    }

    private func openPartyStream(_ pb: PartyPlaybackInfo) async {
        streamError = nil

        // Inside `PlayerView`, hand off directly to transition the existing player in-place (`APPLE-8`).
        if let onSwitchToPartyMedia {
            dismiss()
            onSwitchToPartyMedia(pb)
            return
        }

        let media = pb.media

        // Direct link Watch Party ("Watch a Link")
        if let directURL = media.url?.trimmingCharacters(in: .whitespacesAndNewlines), !directURL.isEmpty {
            let name = media.label ?? media.videoId
            let card = Card(
                id: media.metaId,
                kind: media.kind,
                name: name,
                poster: nil,
                background: nil,
                logo: nil,
                releaseInfo: nil,
                rating: nil
            )
            let source = Source(
                addon: "Watch Party",
                label: "Shared Link",
                text: name,
                url: directURL,
                headers: [],
                otherEpisode: false,
                streamJson: "{}"
            )
            directPlaybackRequest = PlaybackSessionRequest(
                card: card,
                videoId: media.videoId,
                subtitle: media.label,
                source: source,
                resumeAt: pb.expectedPosition
            )
            return
        }

        // Standard catalog movie/series Watch Party: enrich metadata if possible, then open Sources
        openingStream = true
        let parsed = Self.parseSeasonEpisode(from: media.videoId)
        var card = Card(
            id: media.metaId,
            kind: media.kind,
            name: media.label ?? media.metaId,
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        var episodes: [Episode] = []
        var episodeTitle: String?

        var season = parsed.season
        var episode = parsed.episode

        if let client = model.client,
           let detail = try? await client.meta(kind: media.kind, id: media.metaId) {
            card = detail.card
            episodes = detail.episodes
            if let matchedEp = episodes.first(where: { $0.id == media.videoId }) {
                episodeTitle = matchedEp.title
                season = season ?? matchedEp.season
                episode = episode ?? matchedEp.episode
            }
        }

        openingStream = false
        sourceSheetRequest = SourceSheetRequest(
            card: card,
            videoId: media.videoId,
            subtitle: media.label,
            season: season,
            episode: episode,
            episodeTitle: episodeTitle,
            resumeAt: pb.expectedPosition,
            episodes: episodes
        )
    }

    private func openPartyTitleDetails(_ media: PartyMediaInfo) {
        let card = Card(
            id: media.metaId,
            kind: media.kind,
            name: media.label ?? media.metaId,
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        dismiss()
        Task { @MainActor in
            drawer?.open(card: card)
        }
    }

    private func loadFriendsForInvite() async {
        guard let client = model.client else { return }
        loadedFriends = true
        do {
            if (try await client.friendsSettings()) != nil {
                let all = try await client.friendsList()
                acceptedFriends = all
                    .filter { $0.state == .accepted }
                    .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
            }
        } catch {
            // Optional convenience section — ignore silently if friends aren't configured
            acceptedFriends = []
        }
    }

    private func inviteFriend(_ friendId: String, partyCode: String) async {
        guard let client = model.client else { return }
        invitingFriendIDs.insert(friendId)
        friendInviteError = nil
        do {
            try await client.friendsInvite(otherId: friendId, partyCode: partyCode)
            invitedFriendIDs.insert(friendId)
            feedbackCount += 1
            Task {
                try? await Task.sleep(for: .seconds(4))
                invitedFriendIDs.remove(friendId)
            }
        } catch {
            friendInviteError = error.localizedDescription
        }
        invitingFriendIDs.remove(friendId)
    }

    // MARK: - Helpers

    private static let embeddedURLRegex: NSRegularExpression? = try? NSRegularExpression(
        pattern: #"(?:polarity://|https?://)[^\s)\]>\"']+"#,
        options: .caseInsensitive
    )

    private static let partyCodeTokenRegex: NSRegularExpression? = try? NSRegularExpression(
        pattern: #"(?:party\s+code|code)\s*[:=#]\s*([A-Za-z0-9-]{6,12})"#,
        options: .caseInsensitive
    )

    private static func extractCodeFromURLString(_ rawURL: String) -> String? {
        let stripped = rawURL.trimmingCharacters(in: CharacterSet(charactersIn: ".,;:!?)>]\"'"))
        guard let url = URL(string: stripped),
              url.scheme != nil,
              let comps = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return nil
        }
        if let queryCode = comps.queryItems?.first(where: {
            let name = $0.name.lowercased()
            return name == "t" || name == "code"
        })?.value {
            let norm = normalizePartyCode(input: queryCode)
            if norm.count == 6 { return norm }
        }
        let segments = url.pathComponents.filter { $0 != "/" }
        if let partyIdx = segments.firstIndex(where: { $0.lowercased() == "party" }),
           partyIdx + 1 < segments.count {
            let norm = normalizePartyCode(input: segments[partyIdx + 1])
            if norm.count == 6 { return norm }
        }
        if let last = segments.last(where: { $0.lowercased() != "party" }) {
            let norm = normalizePartyCode(input: last)
            if norm.count == 6 { return norm }
        }
        return nil
    }

    static func extractPartyCode(from raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return "" }

        // 1. Extract embedded `polarity://party/<CODE>` or `https?://.../party...` URLs from invite prose (`APPLE-7`).
        if let regex = embeddedURLRegex {
            let range = NSRange(trimmed.startIndex..., in: trimmed)
            for match in regex.matches(in: trimmed, range: range) {
                if let urlRange = Range(match.range, in: trimmed),
                   let code = extractCodeFromURLString(String(trimmed[urlRange])) {
                    return code
                }
            }
        }

        // 2. Extract explicit `(Party code: XXXXXX)` / `Party code: XXXXXX` token from prose (`APPLE-7`).
        if let regex = partyCodeTokenRegex,
           let match = regex.firstMatch(in: trimmed, range: NSRange(trimmed.startIndex..., in: trimmed)),
           let tokenRange = Range(match.range(at: 1), in: trimmed) {
            let norm = normalizePartyCode(input: String(trimmed[tokenRange]))
            if norm.count == 6 { return norm }
        }

        // 3. Handle scheme-less URLs without whitespace (e.g. `getpolar.app/party/AB23CD`).
        if !trimmed.contains(where: \.isWhitespace) && (trimmed.contains("/") || trimmed.contains("?")) {
            if let code = extractCodeFromURLString("https://\(trimmed)") {
                return code
            }
        }

        // 4. Direct raw code fallback (e.g. `AB23CD`, `ab-23-cd`).
        return normalizePartyCode(input: trimmed)
    }

    private static func parseSeasonEpisode(from videoId: String) -> (season: UInt32?, episode: UInt32?) {
        let parts = videoId.split(separator: ":")
        guard parts.count >= 3,
              let s = UInt32(parts[parts.count - 2]),
              let e = UInt32(parts[parts.count - 1]) else {
            return (nil, nil)
        }
        return (s, e)
    }

    private static func formatTimestamp(_ seconds: Double) -> String {
        let total = max(0, Int(seconds.rounded()))
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 {
            return String(format: "%d:%02d:%02d", h, m, s)
        }
        return String(format: "%d:%02d", m, s)
    }

    private func isMemberBuffering(_ status: String) -> Bool {
        let lower = status.lowercased()
        return lower.contains("load") || lower.contains("buffer") || lower.contains("wait")
    }

    private func statusColor(_ status: PartyConnectionState) -> Color {
        switch status {
        case .live: .green
        case .connecting: .orange
        case .error: .red
        }
    }

    private func statusLabel(_ party: PartySnapshot) -> String {
        if party.knocking {
            return party.rules.approveJoins ? "Waiting for host approval…" : "Joining…"
        }
        switch party.status {
        case .live: return "Connected"
        case .connecting: return "Connecting…"
        case .error: return party.error ?? "Reconnecting…"
        }
    }
}
