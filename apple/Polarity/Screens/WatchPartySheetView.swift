import PolarKit
import SwiftUI
import UIKit

/// Native Watch Party host/join, member roster, rules, chat, reactions, and `ShareLink` sheet.
struct WatchPartySheetView: View {
    @Bindable var model: AppModel
    var currentMedia: PartyMediaInfo?
    var currentPosition: Double = 0
    var currentPaused: Bool = false

    @Environment(\.dismiss) private var dismiss
    @State private var codeInput = ""
    @State private var chatInput = ""
    @State private var busy = false
    @State private var copiedNotice = false

    private var party: PartySnapshot? { model.watchParty.state }

    var body: some View {
        NavigationStack {
            List {
                if let exit = model.watchParty.exitNotice {
                    Section {
                        HStack {
                            Image(systemName: "info.circle.fill")
                                .foregroundStyle(.orange)
                            Text(exit.text)
                                .font(.polar(.subheadline))
                            Spacer()
                            Button("OK") { model.watchParty.dismissExit() }
                                .font(.polar(.caption, weight: .semibold))
                        }
                    }
                }

                if let error = model.watchParty.errorMessage {
                    Section {
                        Text(error)
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                }

                if let party {
                    livePartySections(party)
                } else {
                    startOrJoinSections
                }
            }
            .listStyle(.insetGrouped)
            .navigationTitle(party.map { "Party · \($0.code)" } ?? "Watch Party")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("Done") { dismiss() }
                }
            }
            .onAppear {
                if let pending = model.pendingPartyCode {
                    codeInput = pending
                    model.pendingPartyCode = nil
                    if party == nil {
                        Task { await join() }
                    }
                }
            }
        }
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
        }

        Section {
            TextField("6-character party code", text: $codeInput)
                .textInputAutocapitalization(.characters)
                .autocorrectionDisabled()
                .font(.polar(.body).monospaced())
                .onChange(of: codeInput) { _, newValue in
                    let norm = normalizePartyCode(input: newValue)
                    if norm != newValue { codeInput = norm }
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
            .disabled(busy || codeInput.count != 6)
        } header: {
            Text("Join by Code")
        } footer: {
            Text("Enter a 6-character code from a Desktop, Android, or iOS Polarity Watch Party.")
        }
    }

    // MARK: - Active Room

    @ViewBuilder
    private func livePartySections(_ party: PartySnapshot) -> some View {
        Section {
            HStack {
                VStack(alignment: .leading, spacing: 4) {
                    Text(party.code)
                        .font(.polar(.title2).monospaced().weight(.bold))
                    HStack(spacing: 6) {
                        Circle()
                            .fill(statusColor(party.status))
                            .frame(width: 8, height: 8)
                        Text(statusLabel(party))
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer()
                Button {
                    UIPasteboard.general.string = party.code
                    copiedNotice = true
                } label: {
                    Label(copiedNotice ? "Copied" : "Copy", systemImage: copiedNotice ? "checkmark" : "doc.on.doc")
                        .font(.polar(.caption, weight: .semibold))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                ShareLink(
                    item: model.watchParty.inviteShareURL(code: party.code),
                    subject: Text("Join my Polarity Watch Party"),
                    message: Text("Join with code \(party.code)")
                ) {
                    Label("Invite", systemImage: "square.and.arrow.up")
                        .font(.polar(.caption, weight: .semibold))
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
            .padding(.vertical, 4)

            if let pb = party.playback {
                HStack {
                    Image(systemName: pb.paused || pb.held ? "pause.circle" : "play.circle.fill")
                        .foregroundStyle(PolarColors.accent)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(pb.media.label ?? pb.media.videoId)
                            .font(.polar(.subheadline, weight: .medium))
                            .lineLimit(1)
                        Text(pb.held ? "Waiting for everyone to load…" : (pb.paused ? "Paused" : "Playing in sync"))
                            .font(.polar(.caption))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Sync") {
                        model.watchParty.syncNow()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
            }

            if party.isHost {
                Button {
                    model.watchParty.syncEveryone(position: currentMedia != nil ? currentPosition : nil)
                } label: {
                    Label("Sync Everyone to Me", systemImage: "arrow.triangle.2.circlepath")
                }
            }
        } header: {
            Text("Room")
        }

        if party.isHost && !party.knockers.isEmpty {
            Section("Waiting to Join (\(party.knockers.count))") {
                ForEach(party.knockers, id: \.id) { knocker in
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: knocker.avatar, name: knocker.name, size: 32)
                        Text(knocker.name)
                            .font(.polar(.subheadline, weight: .medium))
                        Spacer()
                        Button("Deny", role: .destructive) {
                            model.watchParty.deny(memberId: knocker.id)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        Button("Admit") {
                            model.watchParty.admit(memberId: knocker.id)
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    }
                }
            }
        }

        Section("Members (\(party.members.count))") {
            ForEach(party.members, id: \.id) { member in
                HStack(spacing: 10) {
                    ProfileAvatarView(avatarID: member.avatar, name: member.name, size: 34)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(member.name)
                                .font(.polar(.subheadline, weight: .semibold))
                            if member.isHost {
                                Text("HOST")
                                    .font(.polar(.caption2, weight: .bold))
                                    .padding(.horizontal, 5)
                                    .padding(.vertical, 1)
                                    .background(PolarColors.accent.opacity(0.25), in: Capsule())
                                    .foregroundStyle(PolarColors.accent)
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
                            if let behind = member.behindSeconds {
                                Text("· \(behind)s behind")
                                    .font(.polar(.caption))
                                    .foregroundStyle(.orange)
                            }
                        }
                    }
                    Spacer()
                }
                .contextMenu {
                    if party.isHost && !member.isMe {
                        Button {
                            model.watchParty.makeHost(memberId: member.id)
                        } label: {
                            Label("Make Host", systemImage: "crown")
                        }
                        Button(role: .destructive) {
                            model.watchParty.kick(memberId: member.id)
                        } label: {
                            Label("Remove from Party", systemImage: "person.badge.minus")
                        }
                    }
                }
            }
        }

        Section("Reactions & Chat") {
            HStack(spacing: 8) {
                ForEach(partyReactions(), id: \.self) { emoji in
                    Button {
                        model.watchParty.sendReaction(emoji)
                    } label: {
                        Text(emoji)
                            .font(.polar(.title3))
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 6)
                            .background(PolarColors.surfaceElevated, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }

            if !party.chat.isEmpty {
                ForEach(party.chat.suffix(12), id: \.id) { line in
                    VStack(alignment: .leading, spacing: 2) {
                        Text(line.authorName)
                            .font(.polar(.caption2, weight: .semibold))
                            .foregroundStyle(PolarColors.accent)
                        Text(line.text)
                            .font(.polar(.subheadline))
                    }
                    .padding(.vertical, 2)
                }
            }

            HStack(spacing: 8) {
                TextField("Send a message…", text: $chatInput)
                    .submitLabel(.send)
                    .onSubmit(sendChat)
                Button("Send", action: sendChat)
                    .disabled(chatInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .fontWeight(.semibold)
            }
        }

        if party.isHost {
            Section("Host Controls") {
                Toggle("Lock Room", isOn: Binding(
                    get: { party.rules.locked },
                    set: { model.watchParty.updateRules(locked: $0) }
                ))
                Toggle("Approve New Joiners", isOn: Binding(
                    get: { party.rules.approveJoins },
                    set: { model.watchParty.updateRules(approveJoins: $0) }
                ))
                Toggle("Host-Only Playback Controls", isOn: Binding(
                    get: { party.rules.hostOnlyControl },
                    set: { model.watchParty.updateRules(hostOnlyControl: $0) }
                ))
                Toggle("Wait While Loading", isOn: Binding(
                    get: { party.rules.waitForLoading },
                    set: { model.watchParty.updateRules(waitForLoading: $0) }
                ))
                Toggle("Pause When Anyone Buffers", isOn: Binding(
                    get: { party.rules.waitForStalls },
                    set: { model.watchParty.updateRules(waitForStalls: $0) }
                ))
            }
        }

        Section {
            Toggle("Quiet Mode (Mute Notices)", isOn: Binding(
                get: { party.quiet },
                set: { model.watchParty.setQuiet($0) }
            ))

            Button("Copy Party Log") {
                UIPasteboard.general.string = model.watchParty.partyLog()
            }

            Button("Leave Party", role: .destructive) {
                model.watchParty.leaveParty()
            }

            if party.isHost {
                Button("End Party for Everyone", role: .destructive) {
                    model.watchParty.endParty()
                }
            }
        }
    }

    private func startHosting(media: PartyMediaInfo) async {
        busy = true
        _ = await model.watchParty.startParty(media: media, position: currentPosition, paused: currentPaused)
        busy = false
    }

    private func join() async {
        let code = normalizePartyCode(input: codeInput)
        guard code.count == 6 else { return }
        busy = true
        await model.watchParty.joinParty(code: code)
        busy = false
    }

    private func sendChat() {
        let text = chatInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        model.watchParty.sendChat(text)
        chatInput = ""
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
