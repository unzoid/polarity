import PolarKit
import SwiftUI
import UIKit

/// Native Watch Party host/join, member roster, friend invites, Watch a Link composer,
/// rules, auto-scrolling chat, reactions, validated stream launcher, and `ShareLink` sheet.
struct WatchPartySheetView: View {
    @Bindable var model: AppModel
    var currentMedia: PartyMediaInfo?
    var currentPosition: Double = 0
    var currentPaused: Bool = false
    /// When presented from inside `PlayerView`, transitions the existing player in-place
    /// instead of stacking a second `.fullScreenCover` `PlayerView` (`APPLE-8`).
    var onSwitchToPartyMedia: ((PartyPlaybackInfo) -> Void)? = nil
    /// Live playback position getter (e.g., `controller.clock.position` in `PlayerView`) so host
    /// sync actions never send a stale sheet-open snapshot.
    var currentPositionProvider: (() -> Double)? = nil
    /// Optional hook to dismiss an enclosing `.fullScreenCover` (e.g., `PlayerView`) before
    /// `AppShellView` presents a shell modal (`Sign-In`, `Profile Switcher`, or `Settings`).
    var onRequestShellModalDismiss: (() -> Void)? = nil
    /// When presented from inside `ProfileSwitcherSheet`, matches `ProfileEditorSheet`'s integrated
    /// full-height chrome (circular `×` header, `.large` detent, hidden grabber) so Watch Party
    /// stays seamlessly inside the Profile page instead of opening as a separate half-sheet.
    var embeddedInProfileSheet: Bool = false

    private enum PendingShellModal {
        case signIn
        case profileSwitcher
        case settings
    }

    private struct PendingLinkConfirmation: Identifiable, Equatable {
        let id: String
        let playback: PartyPlaybackInfo
        let validatedURL: String
        let fromName: String?
    }

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.titleDrawer) private var drawer
    @Environment(\.polarAccent) private var accent
    @Environment(\.motionReduced) private var reduceMotion

    @State private var codeInput = ""
    @State private var linkInput = ""
    @State private var linkError: String?
    @State private var linkBusy = false
    @State private var chatInput = ""
    @State private var busy = false
    @State private var openingStream = false
    @State private var copiedNotice = false
    @State private var copiedNoticeTask: Task<Void, Never>?
    @State private var copiedLogNotice = false
    @State private var copiedLogNoticeTask: Task<Void, Never>?
    @State private var feedbackCount = 0

    // State-driven handoff to AppShellView modals when opened from a local `.sheet`
    @State private var pendingShellModal: PendingShellModal?

    // Stream launching from outside the player
    @State private var sourceSheetRequest: SourceSheetRequest?
    @State private var openSettingsAfterSourceDismiss = false
    @State private var directPlaybackRequest: PlaybackSessionRequest?
    @State private var streamError: String?
    @State private var pendingLinkConfirm: PendingLinkConfirmation?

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
    @State private var pendingRoomSwitchCode: String?

    private var party: PartySnapshot? { model.watchParty.state }

    private var isSignedIn: Bool {
        model.accountStatus.signedIn
    }

    private var hasActiveProfile: Bool {
        model.accountStatus.activeProfileId != nil
    }

    private var canUseWatchParty: Bool {
        isSignedIn && hasActiveProfile
    }

    private var normalizedCodeInput: String {
        Self.extractPartyCode(from: codeInput)
    }

    private var friendsInviteTaskID: String {
        "\(party?.code ?? "")|\(isSignedIn)|\(model.accountStatus.activeProfileId ?? "")"
    }

    private var hasPresentedChildCover: Bool {
        sourceSheetRequest != nil || directPlaybackRequest != nil
    }

    private var liveCurrentPosition: Double {
        currentPositionProvider?() ?? currentPosition
    }

    private var sheetBackground: Color {
        colorScheme == .dark ? PolarColors.sheet : PolarColors.canvas
    }

    private var embeddedCardSurface: Color {
        colorScheme == .dark ? Color(polarHex: "#242427") : PolarColors.surface
    }

    private var navTitleText: String {
        party.map { PolarL10n.format("apple_player.partyRoomNavTitle", defaultValue: "Party · %1$@", $0.code) }
            ?? L10n.Social.watchParty
    }

    private var embeddedTopBar: some View {
        ZStack {
            Text(navTitleText)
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
                .accessibilityLabel(L10n.Common.done)

                Spacer()
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .padding(.bottom, 8)
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if embeddedInProfileSheet {
                    embeddedTopBar
                }

                List {
                if let exit = model.watchParty.exitNotice {
                    noticeCardSection {
                        PolarNoticeCard(
                            icon: "info.circle.fill",
                            message: exit.text,
                            tint: PolarColors.warning
                        ) {
                            Button(L10n.Common.ok) {
                                model.watchParty.dismissExit()
                            }
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .buttonStyle(.plain)
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                        }
                    }
                }

                if let error = model.watchParty.errorMessage, !error.isEmpty {
                    noticeCardSection {
                        PolarNoticeCard(
                            icon: "exclamationmark.triangle.fill",
                            message: CoreDiagnostics.redact(error),
                            tint: PolarColors.danger
                        ) {
                            dismissNoticeButton(
                                accessibilityLabel: PolarL10n.string("apple_player.a11yDismissError", defaultValue: "Dismiss Error")
                            ) {
                                model.watchParty.errorMessage = nil
                            }
                        }
                    }
                }

                if let streamError, !streamError.isEmpty {
                    noticeCardSection {
                        PolarNoticeCard(
                            icon: "exclamationmark.triangle.fill",
                            message: CoreDiagnostics.redact(streamError),
                            tint: PolarColors.danger
                        ) {
                            dismissNoticeButton(
                                accessibilityLabel: PolarL10n.string("apple_player.a11yDismissStreamError", defaultValue: "Dismiss Stream Error")
                            ) {
                                self.streamError = nil
                            }
                        }
                    }
                }

                if let party {
                    livePartySections(party)
                } else if !isSignedIn {
                    signedOutGateSection
                } else if !hasActiveProfile {
                    selectProfileGateSection
                } else {
                    startOrJoinSections
                }
            }
            .listStyle(.insetGrouped)
            .listSectionSpacing(.compact)
            .scrollContentBackground(.hidden)
            .background((embeddedInProfileSheet ? sheetBackground : PolarColors.canvas).ignoresSafeArea())
            .listRowBackground(embeddedInProfileSheet ? embeddedCardSurface : PolarColors.surface)
            .listRowSeparatorTint(PolarColors.hairline)
            .environment(\.defaultMinListRowHeight, 44)
            .contentMargins(.bottom, 28, for: .scrollContent)
            .scrollDismissesKeyboard(.interactively)
            }
            .background((embeddedInProfileSheet ? sheetBackground : PolarColors.sheet).ignoresSafeArea())
            .navigationTitle(embeddedInProfileSheet ? "" : navTitleText)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar(embeddedInProfileSheet ? .hidden : .visible, for: .navigationBar)
            .sensoryFeedback(.selection, trigger: feedbackCount)
            .toolbar {
                if !embeddedInProfileSheet {
                    ToolbarItem(placement: .topBarTrailing) {
                        Button(L10n.Common.done) { dismiss() }
                            .foregroundStyle(PolarColors.ink)
                    }
                }
            }
            .onAppear {
                consumePendingPartyCode()
            }
            .onDisappear {
                copiedNoticeTask?.cancel()
                copiedNoticeTask = nil
                copiedLogNoticeTask?.cancel()
                copiedLogNoticeTask = nil
                guard !hasPresentedChildCover else { return }
                if model.watchParty.state?.knocking == true {
                    model.watchParty.leaveParty()
                }
                if let nextModal = pendingShellModal {
                    pendingShellModal = nil
                    if let onRequestShellModalDismiss {
                        let appModel = model
                        onRequestShellModalDismiss()
                        Task { @MainActor in
                            try? await Task.sleep(for: .milliseconds(400))
                            Self.triggerShellModal(nextModal, on: appModel)
                        }
                    } else {
                        Self.triggerShellModal(nextModal, on: model)
                    }
                }
            }
            .onChange(of: model.pendingPartyCode) { _, _ in
                consumePendingPartyCode()
            }
            .onChange(of: canUseWatchParty) { _, ready in
                if ready {
                    consumePendingPartyCode()
                }
            }
            .onChange(of: party?.playback?.media.videoId) { _, nextVideoId in
                clearStaleLinkConfirmation(currentVideoId: nextVideoId)
            }
            .onChange(of: party?.knocking) { _, knocking in
                if knocking == true || party == nil {
                    pendingLinkConfirm = nil
                }
            }
            .onChange(of: party?.code) { _, _ in
                pendingLinkConfirm = nil
                linkError = nil
            }
            .task(id: friendsInviteTaskID) {
                invitedFriendIDs = []
                invitingFriendIDs = []
                friendInviteError = nil
                guard party != nil, canUseWatchParty else {
                    loadedFriends = false
                    acceptedFriends = []
                    return
                }
                loadedFriends = false
                await loadFriendsForInvite()
            }
            .alert(
                linkConfirmTitle,
                isPresented: Binding(
                    get: { pendingLinkConfirm != nil },
                    set: { if !$0 { pendingLinkConfirm = nil } }
                ),
                presenting: pendingLinkConfirm
            ) { pending in
                Button(L10n.Detail.play) {
                    pendingLinkConfirm = nil
                    Task {
                        await launchValidatedDirectPlayback(
                            pending.playback,
                            validatedURL: pending.validatedURL
                        )
                    }
                }
                Button(PolarL10n.string("apple_player.notNow", defaultValue: "Not Now"), role: .cancel) {
                    pendingLinkConfirm = nil
                }
            } message: { pending in
                Text(
                    PolarL10n.format(
                        "apple_player.partyLinkConfirmMessage",
                        defaultValue: "Your app opens it itself, from this address:\n\n%1$@\n\nPlay it only if you trust where it goes.",
                        pending.validatedURL
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.format("apple_player.switchToPartyTitle", defaultValue: "Switch to Party %1$@?", pendingRoomSwitchCode ?? ""),
                isPresented: Binding(
                    get: { pendingRoomSwitchCode != nil },
                    set: { if !$0 { pendingRoomSwitchCode = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_player.switchParty", defaultValue: "Switch Party"), role: .destructive) {
                    if let targetCode = pendingRoomSwitchCode {
                        pendingRoomSwitchCode = nil
                        Task { await switchRoom(to: targetCode) }
                    }
                }
                Button(PolarL10n.string("apple_player.stayHere", defaultValue: "Stay Here"), role: .cancel) {
                    pendingRoomSwitchCode = nil
                }
            } message: {
                if let currentCode = party?.code {
                    Text(
                        PolarL10n.format(
                            "apple_player.switchPartyCurrentMessage",
                            defaultValue: "You're currently in party %1$@. Switching will leave your current Watch Party.",
                            currentCode
                        )
                    )
                } else {
                    Text(
                        PolarL10n.string(
                            "apple_player.switchPartyFallbackMessage",
                            defaultValue: "Leave your current Watch Party and join this room?"
                        )
                    )
                }
            }
            .confirmationDialog(
                PolarL10n.string("apple_player.confirmLeavePartyTitle", defaultValue: "Leave Watch Party?"),
                isPresented: $confirmingLeave,
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_player.leaveParty", defaultValue: "Leave Party"), role: .destructive) {
                    model.watchParty.leaveParty()
                    feedbackCount += 1
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            } message: {
                if party?.isHost == true {
                    Text(
                        PolarL10n.string(
                            "apple_player.confirmLeavePartyHostMessage",
                            defaultValue: "You're the host. Leaving will hand host controls to another member if anyone remains."
                        )
                    )
                } else {
                    Text(
                        PolarL10n.string(
                            "apple_player.confirmLeavePartyGuestMessage",
                            defaultValue: "Your playback will no longer stay in sync with the room."
                        )
                    )
                }
            }
            .confirmationDialog(
                PolarL10n.string("apple_player.confirmEndPartyTitle", defaultValue: "End Party for Everyone?"),
                isPresented: $confirmingEnd,
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_player.endPartyForEveryone", defaultValue: "End Party for Everyone"), role: .destructive) {
                    model.watchParty.endParty()
                    feedbackCount += 1
                }
                Button(L10n.Common.cancel, role: .cancel) {}
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_player.confirmEndPartyMessage",
                        defaultValue: "This closes the room immediately for all members."
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.format(
                    "apple_player.confirmRemoveNamedTitle",
                    defaultValue: "Remove %1$@?",
                    memberToKick?.name ?? PolarL10n.string("apple_player.memberFallback", defaultValue: "Member")
                ),
                isPresented: Binding(
                    get: { memberToKick != nil },
                    set: { if !$0 { memberToKick = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_player.removeFromParty", defaultValue: "Remove from Party"), role: .destructive) {
                    if let target = memberToKick {
                        model.watchParty.kick(memberId: target.id)
                        feedbackCount += 1
                    }
                    memberToKick = nil
                }
                Button(L10n.Common.cancel, role: .cancel) { memberToKick = nil }
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_player.confirmRemoveMemberMessage",
                        defaultValue: "They will be disconnected from this Watch Party."
                    )
                )
            }
            .confirmationDialog(
                PolarL10n.format(
                    "apple_player.confirmMakeTheHostTitle",
                    defaultValue: "Make %1$@ the Host?",
                    memberToPromote?.name ?? PolarL10n.string("apple_player.memberFallback", defaultValue: "Member")
                ),
                isPresented: Binding(
                    get: { memberToPromote != nil },
                    set: { if !$0 { memberToPromote = nil } }
                ),
                titleVisibility: .visible
            ) {
                Button(PolarL10n.string("apple_player.transferHostControls", defaultValue: "Transfer Host Controls")) {
                    if let target = memberToPromote {
                        model.watchParty.makeHost(memberId: target.id)
                        feedbackCount += 1
                    }
                    memberToPromote = nil
                }
                Button(L10n.Common.cancel, role: .cancel) { memberToPromote = nil }
            } message: {
                Text(
                    PolarL10n.string(
                        "apple_player.confirmTransferHostMessage",
                        defaultValue: "They will be able to manage room rules, admit joiners, and end the party."
                    )
                )
            }
            .fullScreenCover(item: $sourceSheetRequest, onDismiss: {
                if openSettingsAfterSourceDismiss {
                    openSettingsAfterSourceDismiss = false
                    openShellModal(.settings)
                }
            }) { req in
                SourcesOverlayView(
                    request: req,
                    model: model,
                    onRequestSettings: { openSettingsAfterSourceDismiss = true }
                )
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
            }
            .fullScreenCover(item: $directPlaybackRequest) { playback in
                PlayerView(request: playback, model: model)
            }
        }
        .tint(PolarColors.ink)
        .presentationDetents(embeddedInProfileSheet ? [.large] : [.medium, .large])
        .presentationDragIndicator(embeddedInProfileSheet ? .hidden : .visible)
        .presentationBackground(embeddedInProfileSheet ? sheetBackground : PolarColors.sheet)
    }

    // MARK: - Signed-Out & Profile Gates

    @ViewBuilder
    private var signedOutGateSection: some View {
        if let pending = pendingInviteCodePreview {
            noticeCardSection {
                PolarNoticeCard(
                    icon: "person.2.wave.2",
                    title: PolarL10n.string("apple_player.partyInviteReady", defaultValue: "Party Invite Ready"),
                    message: PolarL10n.format("apple_player.signInToJoinParty", defaultValue: "Sign in to join Watch Party %1$@.", pending),
                    tint: PolarColors.ink
                )
            }
        }

        Section {
            PolarEmptyState(
                icon: "person.2.wave.2",
                title: PolarL10n.string("apple_player.signInToUseWatchParty", defaultValue: "Sign In to Use Watch Party"),
                message: PolarL10n.string(
                    "apple_player.signInToUseWatchPartyMessage",
                    defaultValue: "Watch together in sync with friends from another Polarity device. Sign in to start or join a room."
                ),
                compact: true,
                actionTitle: L10n.Account.signIn
            ) {
                openShellModal(.signIn)
            }
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
            .listRowSeparator(.hidden)
        }
    }

    @ViewBuilder
    private var selectProfileGateSection: some View {
        if let pending = pendingInviteCodePreview {
            noticeCardSection {
                PolarNoticeCard(
                    icon: "person.2.wave.2",
                    title: PolarL10n.string("apple_player.partyInviteReady", defaultValue: "Party Invite Ready"),
                    message: PolarL10n.format("apple_player.selectProfileToJoinParty", defaultValue: "Select a profile to join Watch Party %1$@.", pending),
                    tint: PolarColors.ink
                )
            }
        }

        Section {
            PolarEmptyState(
                icon: "person.crop.circle",
                title: PolarL10n.string("apple_player.selectAProfile", defaultValue: "Select a Profile"),
                message: PolarL10n.string(
                    "apple_player.selectProfileForWatchPartyMessage",
                    defaultValue: "Choose an active profile to start or join a Watch Party."
                ),
                compact: true,
                actionTitle: PolarL10n.string("apple_player.selectProfileAction", defaultValue: "Select Profile"),
                actionIcon: "person.2.fill"
            ) {
                openShellModal(.profileSwitcher)
            }
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
            .listRowSeparator(.hidden)
        }
    }

    private var pendingInviteCodePreview: String? {
        if let pending = model.pendingPartyCode {
            let code = Self.extractPartyCode(from: pending)
            if code.count == 6 { return code }
        }
        return normalizedCodeInput.count == 6 ? normalizedCodeInput : nil
    }

    // MARK: - Start / Join

    @ViewBuilder
    private var startOrJoinSections: some View {
        if let media = currentMedia {
            Section {
                VStack(alignment: .leading, spacing: 12) {
                    if let label = media.label, !label.isEmpty {
                        Text(label)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(2)
                    }
                    Button {
                        Task { await startHosting(media: media) }
                    } label: {
                        HStack(spacing: 8) {
                            Spacer()
                            if busy {
                                ProgressView()
                                    .controlSize(.small)
                                    .tint(PolarColors.ink)
                            } else {
                                Image(systemName: "person.2.wave.2.fill")
                                Text(L10n.Social.startWatchParty)
                            }
                            Spacer()
                        }
                    }
                    .buttonStyle(WatchPartyPrimaryPillButtonStyle())
                    .disabled(busy)
                }
                .padding(.vertical, 4)
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_player.hostCurrentVideo", defaultValue: "Host Current Video"))
            } footer: {
                Text(
                    PolarL10n.string(
                        "apple_player.hostCurrentVideoFooter",
                        defaultValue: "Stream URLs stay on your device. Friends match the same title from their own add-ons and stay in sync."
                    )
                )
                    .foregroundStyle(PolarColors.inkSecondary)
            }
            .polarGroupedRow()
        } else {
            noticeCardSection {
                PolarNoticeCard(
                    icon: "person.2.wave.2.fill",
                    title: PolarL10n.string("apple_player.watchTogetherInSync", defaultValue: "Watch Together in Sync"),
                    message: PolarL10n.string(
                        "apple_player.watchTogetherInSyncMessage",
                        defaultValue: "Join an existing room below with a 6-character code or invite link, watch a link together, or start hosting from a title or the player."
                    ),
                    tint: PolarColors.ink
                )
            }
        }

        Section {
            HStack(spacing: 8) {
                TextField(PolarL10n.string("apple_player.codeOrInviteLinkPlaceholder", defaultValue: "Code or invite link"), text: $codeInput)
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                    .font(.polar(.body))
                    .foregroundStyle(PolarColors.ink)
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
                    PolarPasteButton(
                        accessibilityLabel: PolarL10n.string("apple_player.a11yPastePartyCode", defaultValue: "Paste Party Code")
                    ) {
                        if let pasted = UIPasteboard.general.string {
                            let extracted = Self.extractPartyCode(from: pasted)
                            codeInput = extracted.isEmpty ? pasted : extracted
                        }
                    }
                }
            }
            .polarGroupedRow()

            if !normalizedCodeInput.isEmpty {
                codeTiles(normalizedCodeInput)
                    .padding(.vertical, 4)
                    .polarGroupedRow()
            }

            Button {
                Task { await join() }
            } label: {
                HStack(spacing: 8) {
                    Spacer()
                    if busy {
                        ProgressView()
                            .controlSize(.small)
                            .tint(PolarColors.ink)
                    } else {
                        Image(systemName: "arrow.forward.circle.fill")
                        Text(L10n.Social.joinWatchParty)
                    }
                    Spacer()
                }
            }
            .buttonStyle(WatchPartyPrimaryPillButtonStyle())
            .disabled(busy || normalizedCodeInput.count != 6)
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets(top: 10, leading: 0, bottom: 2, trailing: 0))
            .listRowSeparator(.hidden)
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_player.joinByCodeOrLink", defaultValue: "Join by Code or Link"))
        } footer: {
            if !codeInput.isEmpty && normalizedCodeInput.count < 6 {
                Text(
                    PolarL10n.format(
                        "apple_player.partyCodeLengthProgress",
                        defaultValue: "Party codes are 6 characters (%1$lld/6).",
                        Int64(normalizedCodeInput.count)
                    )
                )
                    .font(.polar(.caption).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            } else {
                Text(
                    PolarL10n.string(
                        "apple_player.joinByCodeFooter",
                        defaultValue: "Enter a 6-character code or paste a Polarity invite link from another Polarity device."
                    )
                )
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }

        watchALinkSection(inActiveRoom: false)
    }

    // MARK: - Watch a Link Composer

    @ViewBuilder
    private func watchALinkSection(inActiveRoom: Bool) -> some View {
        let trimmedLink = linkInput.trimmingCharacters(in: .whitespacesAndNewlines)
        Section {
            HStack(spacing: 8) {
                TextField(
                    PolarL10n.string("apple_player.watchLinkPlaceholder", defaultValue: "Video or stream URL (https://…)"),
                    text: $linkInput
                )
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.URL)
                    .font(.polar(.body))
                    .foregroundStyle(PolarColors.ink)
                    .submitLabel(.go)
                    .onSubmit {
                        if !linkBusy && !trimmedLink.isEmpty {
                            Task { await submitWatchLink() }
                        }
                    }
                    .onChange(of: linkInput) { _, _ in
                        if linkError != nil { linkError = nil }
                    }

                if linkInput.isEmpty {
                    PolarPasteButton(
                        compact: true,
                        accessibilityLabel: PolarL10n.string("apple_player.a11yPasteVideoLink", defaultValue: "Paste Video Link")
                    ) {
                        if let pasted = UIPasteboard.general.string?.trimmingCharacters(in: .whitespacesAndNewlines),
                           !pasted.isEmpty {
                            linkInput = pasted
                        }
                    }
                }

                Button {
                    Task { await submitWatchLink() }
                } label: {
                    if linkBusy {
                        ProgressView()
                            .controlSize(.small)
                            .tint(PolarColors.ink)
                    } else {
                        Text(
                            inActiveRoom
                                ? PolarL10n.string("apple_player.putOnAction", defaultValue: "Put On")
                                : PolarL10n.string("apple_player.watchAction", defaultValue: "Watch")
                        )
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(trimmedLink.isEmpty ? PolarColors.inkTertiary : PolarColors.ink)
                    }
                }
                .buttonStyle(.plain)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
                .disabled(linkBusy || trimmedLink.isEmpty)
            }

            if let linkError, !linkError.isEmpty {
                HStack(alignment: .top, spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.danger)
                        .padding(.top, 2)
                    Text(CoreDiagnostics.redact(linkError))
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.danger)
                }
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_player.watchALink", defaultValue: "Watch a Link"))
        } footer: {
            Text(
                inActiveRoom
                    ? PolarL10n.string(
                        "apple_player.watchALinkInRoomFooter",
                        defaultValue: "Share a direct https:// video or stream link with the room. Other viewers confirm the full address before playing."
                    )
                    : PolarL10n.string(
                        "apple_player.watchALinkStartFooter",
                        defaultValue: "Start a Watch Party from a direct https:// video or stream link. Everyone confirms the address before opening it."
                    )
            )
            .foregroundStyle(PolarColors.inkSecondary)
        }
        .polarGroupedRow()
    }

    // MARK: - Active Room

    @ViewBuilder
    private func livePartySections(_ party: PartySnapshot) -> some View {
        if let roomError = party.error, !roomError.isEmpty {
            noticeCardSection {
                PolarNoticeCard(
                    icon: "wifi.exclamationmark",
                    message: CoreDiagnostics.redact(roomError),
                    tint: PolarColors.warning
                )
            }
        }

        Section {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    HStack(spacing: 6) {
                        Circle()
                            .fill(statusColor(party))
                            .frame(width: 8, height: 8)
                        Text(statusLabel(party))
                            .font(.polar(.caption, weight: .medium))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    Spacer()
                    if party.rules.locked {
                        Label(PolarL10n.string("apple_player.roomLockedBadge", defaultValue: "Locked"), systemImage: "lock.fill")
                            .font(.polar(.caption2, weight: .semibold))
                            .foregroundStyle(PolarColors.warning)
                    }
                }

                codeTiles(party.code)
                    .accessibilityLabel(
                        PolarL10n.format(
                            "apple_player.a11yPartyCode",
                            defaultValue: "Party code %1$@",
                            party.code.map(String.init).joined(separator: " ")
                        )
                    )

                HStack(spacing: 10) {
                    Button {
                        copyInvite(party)
                    } label: {
                        Label(
                            copiedNotice
                                ? L10n.Common.copied
                                : PolarL10n.string("apple_player.copyCode", defaultValue: "Copy Code"),
                            systemImage: copiedNotice ? "checkmark" : "doc.on.doc"
                        )
                            .font(.polar(.caption, weight: .semibold))
                            .frame(maxWidth: .infinity, minHeight: 44)
                    }
                    .buttonStyle(.bordered)
                    .tint(PolarColors.ink)

                    ShareLink(
                        item: model.watchParty.inviteShareURL(code: party.code),
                        subject: Text(PolarL10n.string("apple_player.sharePartySubject", defaultValue: "Join my Polarity Watch Party")),
                        message: Text(inviteMessage(for: party))
                    ) {
                        Label(PolarL10n.string("apple_player.shareInvite", defaultValue: "Share Invite"), systemImage: "square.and.arrow.up")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(PolarPrimaryPillButtonStyle())
                }
            }
            .padding(.vertical, 4)

            if let pb = party.playback, !party.knocking {
                let onRoomVideo = model.watchParty.isPlayerAttached(to: pb.media.videoId)
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        Image(systemName: pb.paused || pb.held ? "pause.circle.fill" : "play.circle.fill")
                            .font(.polar(.title2))
                            .foregroundStyle(PolarColors.ink)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(pb.media.label ?? pb.media.videoId)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(2)
                            TimelineView(.periodic(from: .now, by: pb.paused || pb.held ? 60 : 1)) { context in
                                let position = model.watchParty.estimatedRoomPosition(at: context.date) ?? pb.expectedPosition
                                HStack(spacing: 6) {
                                    Text(
                                        pb.held
                                            ? PolarL10n.string("apple_player.waitingForEveryoneToLoad", defaultValue: "Waiting for everyone to load…")
                                            : (
                                                pb.paused
                                                    ? PolarL10n.string("apple_player.memberStatusPaused", defaultValue: "Paused")
                                                    : PolarL10n.string("apple_player.playingInSync", defaultValue: "Playing in sync")
                                            )
                                    )
                                        .font(.polar(.caption))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                    if position > 0 {
                                        Text("· \(Self.formatTimestamp(position))")
                                            .font(.polar(.caption).monospacedDigit())
                                            .foregroundStyle(PolarColors.inkSecondary)
                                    }
                                }
                            }
                        }
                        Spacer(minLength: 4)
                        if onRoomVideo {
                            Button(PolarL10n.string("apple_player.syncAction", defaultValue: "Sync")) {
                                model.watchParty.syncNow()
                                feedbackCount += 1
                            }
                            .buttonStyle(.bordered)
                            .tint(PolarColors.ink)
                            .frame(minWidth: 44, minHeight: 44)
                        }
                    }

                    if !onRoomVideo {
                        HStack(spacing: 8) {
                            Button {
                                Task { await openPartyStream(pb) }
                            } label: {
                                HStack(spacing: 8) {
                                    Spacer()
                                    if openingStream {
                                        ProgressView()
                                            .controlSize(.small)
                                            .tint(PolarColors.ink)
                                    } else {
                                        Label(
                                            PolarL10n.string("apple_player.watchCurrentStream", defaultValue: "Watch Current Stream"),
                                            systemImage: "play.fill"
                                        )
                                    }
                                    Spacer()
                                }
                            }
                            .buttonStyle(WatchPartyPrimaryPillButtonStyle())
                            .disabled(openingStream)

                            if pb.media.url == nil && drawer != nil {
                                Button {
                                    openPartyTitleDetails(pb.media)
                                } label: {
                                    Image(systemName: "info.circle")
                                        .font(.polar(.body))
                                        .foregroundStyle(PolarColors.ink)
                                }
                                .buttonStyle(.bordered)
                                .tint(PolarColors.ink)
                                .frame(minHeight: 44)
                                .accessibilityLabel(PolarL10n.string("apple_player.a11yOpenTitleDetails", defaultValue: "Open Title Details"))
                            }
                        }
                    }
                }
                .padding(.vertical, 2)
            }

            if party.isHost {
                Button {
                    let pos = model.watchParty.isPlayerAttached ? liveCurrentPosition : nil
                    model.watchParty.syncEveryone(position: pos)
                    feedbackCount += 1
                } label: {
                    Label(
                        PolarL10n.string("apple_player.syncEveryoneToMe", defaultValue: "Sync Everyone to Me"),
                        systemImage: "arrow.triangle.2.circlepath"
                    )
                        .foregroundStyle(PolarColors.ink)
                }
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_player.sectionRoom", defaultValue: "Room"))
        }
        .polarGroupedRow()

        if !party.knocking && (party.isHost || !party.rules.hostOnlyControl) {
            watchALinkSection(inActiveRoom: true)
        }

        if party.isHost && !party.knockers.isEmpty {
            Section {
                ForEach(party.knockers, id: \.id) { knocker in
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: knocker.avatar, name: knocker.name, size: 34)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(knocker.name)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                            Text(PolarL10n.string("apple_player.wantsToJoin", defaultValue: "Wants to join"))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        Spacer()
                        Button(PolarL10n.string("apple_player.decline", defaultValue: "Decline"), role: .destructive) {
                            model.watchParty.deny(memberId: knocker.id)
                            feedbackCount += 1
                        }
                        .buttonStyle(.bordered)
                        .frame(minHeight: 44)
                        Button {
                            model.watchParty.admit(memberId: knocker.id)
                            feedbackCount += 1
                        } label: {
                            Text(PolarL10n.string("apple_player.letIn", defaultValue: "Let In"))
                                .font(.polar(.caption, weight: .semibold))
                                .foregroundStyle(PolarColors.pillInk)
                                .padding(.horizontal, 14)
                                .frame(minHeight: 34)
                                .background(PolarColors.pillLight, in: Capsule())
                                .frame(minHeight: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(
                    PolarL10n.format("apple_player.waitingToJoinCount", defaultValue: "Waiting to Join (%1$lld)", Int64(party.knockers.count))
                )
            }
            .polarGroupedRow()
        }

        Section {
            ForEach(party.members, id: \.id) { member in
                let disconnected = isMemberDisconnected(member)
                let localizedStatus = WatchPartySession.localizedMemberStatus(member.status)
                HStack(spacing: 10) {
                    ProfileAvatarView(avatarID: member.avatar, name: member.name, size: 36)
                        .opacity(disconnected ? 0.55 : 1.0)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(member.name)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(disconnected ? PolarColors.inkSecondary : PolarColors.ink)
                            if member.isHost {
                                Text(PolarL10n.string("apple_player.hostBadge", defaultValue: "Host"))
                                    .font(.polar(.caption2, weight: .bold))
                                    .textCase(PolarL10n.isArabicScriptActive ? nil : .uppercase)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(PolarColors.surfaceElevated, in: Capsule())
                                    .overlay(Capsule().strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.5))
                                    .foregroundStyle(PolarColors.ink)
                            }
                            if member.isMe {
                                Text(PolarL10n.string("apple_player.you", defaultValue: "You"))
                                    .font(.polar(.caption2))
                                    .foregroundStyle(PolarColors.inkSecondary)
                            }
                        }
                        HStack(spacing: 6) {
                            Text(localizedStatus)
                                .font(.polar(.caption))
                                .foregroundStyle(disconnected ? PolarColors.inkTertiary : PolarColors.inkSecondary)
                            if !disconnected, let behind = member.behindSeconds, behind > 0 {
                                Text(PolarL10n.format("apple_player.secondsBehindShort", defaultValue: "· %1$llds behind", Int64(behind)))
                                    .font(.polar(.caption).monospacedDigit())
                                    .foregroundStyle(PolarColors.warning)
                            }
                        }
                    }
                    Spacer()

                    if !disconnected && isMemberBuffering(member.status) {
                        ProgressView()
                            .controlSize(.small)
                            .tint(PolarColors.ink)
                    }

                    if party.isHost && !member.isMe {
                        Menu {
                            if !disconnected {
                                Button {
                                    memberToPromote = member
                                } label: {
                                    Label(PolarL10n.string("apple_player.makeHost", defaultValue: "Make Host"), systemImage: "crown")
                                }
                            }
                            Button(role: .destructive) {
                                memberToKick = member
                            } label: {
                                Label(PolarL10n.string("apple_player.removeFromParty", defaultValue: "Remove from Party"), systemImage: "person.badge.minus")
                            }
                        } label: {
                            Image(systemName: "ellipsis.circle")
                                .font(.polar(.body))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .frame(width: 44, height: 44)
                                .contentShape(Rectangle())
                        }
                        .accessibilityLabel(
                            PolarL10n.format("apple_player.a11yHostActionsForMember", defaultValue: "Host actions for %1$@", member.name)
                        )
                    }
                }
                .contextMenu {
                    if party.isHost && !member.isMe {
                        if !disconnected {
                            Button {
                                memberToPromote = member
                            } label: {
                                Label(PolarL10n.string("apple_player.makeHost", defaultValue: "Make Host"), systemImage: "crown")
                            }
                        }
                        Button(role: .destructive) {
                            memberToKick = member
                        } label: {
                            Label(PolarL10n.string("apple_player.removeFromParty", defaultValue: "Remove from Party"), systemImage: "person.badge.minus")
                        }
                    }
                }
            }
        } header: {
            PolarGroupedSectionHeader(
                PolarL10n.format("apple_player.membersCountHeader", defaultValue: "Members (%1$lld)", Int64(party.members.count))
            )
        }
        .polarGroupedRow()

        if !party.knocking && !acceptedFriends.isEmpty {
            Section {
                if let friendInviteError, !friendInviteError.isEmpty {
                    Text(CoreDiagnostics.redact(friendInviteError))
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.danger)
                }
                ForEach(acceptedFriends, id: \.id) { friend in
                    let isInvited = invitedFriendIDs.contains(friend.id)
                    let isInviting = invitingFriendIDs.contains(friend.id)
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: friend.avatar, name: friend.name, size: 32)
                        Text(friend.name.isEmpty ? PolarL10n.string("apple_player.friendFallback", defaultValue: "Friend") : friend.name)
                            .font(.polar(.subheadline, weight: .medium))
                            .foregroundStyle(PolarColors.ink)
                            .lineLimit(1)
                        Spacer()
                        Button {
                            Task { await inviteFriend(friend.id, partyCode: party.code) }
                        } label: {
                            if isInviting {
                                ProgressView()
                                    .controlSize(.small)
                                    .tint(PolarColors.ink)
                            } else {
                                Text(
                                    isInvited
                                        ? PolarL10n.string("apple_player.invited", defaultValue: "Invited")
                                        : PolarL10n.string("apple_player.invite", defaultValue: "Invite")
                                )
                            }
                        }
                        .buttonStyle(.bordered)
                        .tint(PolarColors.ink)
                        .frame(minWidth: 44, minHeight: 44)
                        .disabled(isInviting || isInvited)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_player.inviteFriends", defaultValue: "Invite Friends"))
            }
            .polarGroupedRow()
        }

        if !party.knocking {
            Section {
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
                        .accessibilityLabel(PolarL10n.format("apple_player.a11yReactWithEmoji", defaultValue: "React with %1$@", emoji))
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
                                            .foregroundStyle(PolarColors.inkSecondary)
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
                            Text(
                                note.system
                                    ? note.text
                                    : "\(note.authorName ?? PolarL10n.string("apple_player.someone", defaultValue: "Someone")) \(note.text)"
                            )
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                    }
                    .padding(.vertical, 2)
                }

                chatHistoryView(party.chat)

                VStack(alignment: .trailing, spacing: 4) {
                    HStack(spacing: 8) {
                        TextField(PolarL10n.string("apple_player.saySomethingPlaceholder", defaultValue: "Say something…"), text: $chatInput)
                            .font(.polar(.body))
                            .foregroundStyle(PolarColors.ink)
                            .submitLabel(.send)
                            .onSubmit(sendChat)
                            .onChange(of: chatInput) { _, next in
                                if next.count > 240 {
                                    chatInput = String(next.prefix(240))
                                }
                            }
                        Button(PolarL10n.string("apple_player.send", defaultValue: "Send"), action: sendChat)
                            .disabled(chatInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(
                                chatInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                    ? PolarColors.inkTertiary
                                    : PolarColors.ink
                            )
                            .buttonStyle(.plain)
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    if chatInput.count >= 200 {
                        Text("\(chatInput.count)/240")
                            .font(.polar(.caption2).monospacedDigit())
                            .foregroundStyle(chatInput.count >= 240 ? PolarColors.warning : PolarColors.inkTertiary)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_player.reactionsAndChat", defaultValue: "Reactions & Chat"))
            }
            .polarGroupedRow()
        }

        if party.isHost {
            Section {
                ruleToggle(
                    title: PolarL10n.string("apple_player.ruleLockRoom", defaultValue: "Lock Room"),
                    caption: PolarL10n.string("apple_player.ruleLockRoomCaption", defaultValue: "No new joins until you unlock the room."),
                    isOn: Binding(
                        get: { party.rules.locked },
                        set: { model.watchParty.updateRules(locked: $0) }
                    )
                )
                ruleToggle(
                    title: PolarL10n.string("apple_player.ruleApproveJoiners", defaultValue: "Approve New Joiners"),
                    caption: PolarL10n.string("apple_player.ruleApproveJoinersCaption", defaultValue: "New people wait until you let them in."),
                    isOn: Binding(
                        get: { party.rules.approveJoins },
                        set: { model.watchParty.updateRules(approveJoins: $0) }
                    )
                )
                ruleToggle(
                    title: PolarL10n.string("apple_player.ruleHostOnlyControls", defaultValue: "Host-Only Playback Controls"),
                    caption: PolarL10n.string(
                        "apple_player.ruleHostOnlyControlsCaption",
                        defaultValue: "Only you can play, pause, seek, or switch episodes."
                    ),
                    isOn: Binding(
                        get: { party.rules.hostOnlyControl },
                        set: { model.watchParty.updateRules(hostOnlyControl: $0) }
                    )
                )
                ruleToggle(
                    title: PolarL10n.string("apple_player.ruleWaitWhileLoading", defaultValue: "Wait While Loading"),
                    caption: PolarL10n.string(
                        "apple_player.ruleWaitWhileLoadingCaption",
                        defaultValue: "Hold playback while someone is still loading."
                    ),
                    isOn: Binding(
                        get: { party.rules.waitForLoading },
                        set: { model.watchParty.updateRules(waitForLoading: $0) }
                    )
                )
                ruleToggle(
                    title: PolarL10n.string("apple_player.rulePauseWhenBuffering", defaultValue: "Pause When Anyone Buffers"),
                    caption: PolarL10n.string(
                        "apple_player.rulePauseWhenBufferingCaption",
                        defaultValue: "Hold playback while a member's video stalls."
                    ),
                    isOn: Binding(
                        get: { party.rules.waitForStalls },
                        set: { model.watchParty.updateRules(waitForStalls: $0) }
                    )
                )
            } header: {
                PolarGroupedSectionHeader(PolarL10n.string("apple_player.sectionHostControls", defaultValue: "Host Controls"))
            }
            .polarGroupedRow()
        }

        Section {
            ruleToggle(
                title: PolarL10n.string("apple_player.ruleQuietMode", defaultValue: "Quiet Mode"),
                caption: PolarL10n.string("apple_player.ruleQuietModeCaption", defaultValue: "Mute party chimes and join/leave notices."),
                isOn: Binding(
                    get: { party.quiet },
                    set: { model.watchParty.setQuiet($0) }
                )
            )

            Button {
                UIPasteboard.general.string = model.watchParty.partyLog()
                copiedLogNotice = true
                feedbackCount += 1
                copiedLogNoticeTask?.cancel()
                copiedLogNoticeTask = Task {
                    try? await Task.sleep(for: .seconds(2))
                    guard !Task.isCancelled else { return }
                    copiedLogNotice = false
                }
            } label: {
                Label(
                    copiedLogNotice
                        ? PolarL10n.string("apple_player.partyLogCopied", defaultValue: "Party Log Copied")
                        : PolarL10n.string("apple_player.copyPartyLog", defaultValue: "Copy Party Log"),
                    systemImage: copiedLogNotice ? "checkmark.circle.fill" : "doc.text"
                )
                .foregroundStyle(PolarColors.ink)
            }

            Button(PolarL10n.string("apple_player.leaveParty", defaultValue: "Leave Party"), role: .destructive) {
                confirmingLeave = true
            }

            if party.isHost {
                Button(PolarL10n.string("apple_player.endPartyForEveryone", defaultValue: "End Party for Everyone"), role: .destructive) {
                    confirmingEnd = true
                }
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_player.sectionRoomOptions", defaultValue: "Room Options"))
        }
        .polarGroupedRow()
    }

    @ViewBuilder
    private func chatHistoryView(_ chat: [PartyChatInfo]) -> some View {
        let recentChat = Array(chat.suffix(30))
        if recentChat.isEmpty {
            Text(PolarL10n.string("apple_player.noMessagesSayHi", defaultValue: "No messages yet — send a reaction or say hi!"))
                .font(.polar(.caption))
                .foregroundStyle(PolarColors.inkSecondary)
        } else {
            let needsScroll = recentChat.count > 3
                || recentChat.reduce(0) { $0 + $1.text.count } > 220
            if needsScroll {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 8) {
                            ForEach(recentChat, id: \.id) { line in
                                chatMessageRow(line)
                                    .id(line.id)
                            }
                        }
                        .padding(.vertical, 2)
                    }
                    .frame(height: verticalSizeClass == .compact ? 116 : 200)
                    .onAppear {
                        if let lastID = recentChat.last?.id {
                            proxy.scrollTo(lastID, anchor: .bottom)
                        }
                    }
                    .onChange(of: recentChat.last?.id) { _, lastID in
                        guard let lastID else { return }
                        if reduceMotion {
                            proxy.scrollTo(lastID, anchor: .bottom)
                        } else {
                            withAnimation(PolarMotion.ui) {
                                proxy.scrollTo(lastID, anchor: .bottom)
                            }
                        }
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(recentChat, id: \.id) { line in
                        chatMessageRow(line)
                    }
                }
                .padding(.vertical, 2)
            }
        }
    }

    private func chatMessageRow(_ line: PartyChatInfo) -> some View {
        HStack(alignment: .top, spacing: 8) {
            ProfileAvatarView(avatarID: line.authorAvatar, name: line.authorName, size: 24)
            VStack(alignment: .leading, spacing: 2) {
                Text(line.authorName)
                    .font(.polar(.caption2, weight: .semibold))
                    .foregroundStyle(PolarColors.inkSecondary)
                Text(line.text)
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func noticeCardSection<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        Section {
            content()
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
                .listRowSeparator(.hidden)
        }
    }

    private func dismissNoticeButton(accessibilityLabel: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: "xmark")
                .font(.polar(.caption2, weight: .bold))
                .foregroundStyle(PolarColors.inkSecondary)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(accessibilityLabel)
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
        // Keep 6-character room code tiles strictly left-to-right under RTL locales.
        .environment(\.layoutDirection, .leftToRight)
    }

    private func ruleToggle(title: String, caption: String, isOn: Binding<Bool>) -> some View {
        Toggle(isOn: isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.ink)
                Text(caption)
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        }
        .tint(accent)
    }

    private var linkConfirmTitle: String {
        if let from = pendingLinkConfirm?.fromName, !from.isEmpty {
            return PolarL10n.format("apple_player.partyMemberPutLink", defaultValue: "%1$@ put on a link", from)
        }
        return PolarL10n.string("apple_player.partyPutLink", defaultValue: "The party put on a link")
    }

    // MARK: - Modal Handoff

    private func openShellModal(_ target: PendingShellModal) {
        if embeddedInProfileSheet && target == .profileSwitcher {
            dismiss()
            return
        }
        if model.showingWatchParty {
            // AppShellView's unified RootModal coordinator cleanly dismisses Watch Party and queues `target`.
            Self.triggerShellModal(target, on: model)
        } else {
            // Presented from a local `.sheet` (ProfileSwitcherSheet / TitleDetailView / PlayerView): dismiss first,
            // then dismiss enclosing modal/cover (if any) and trigger in `.onDisappear`.
            pendingShellModal = target
            dismiss()
        }
    }

    @MainActor
    private static func triggerShellModal(_ target: PendingShellModal, on model: AppModel) {
        switch target {
        case .signIn:
            model.showingSignIn = true
        case .profileSwitcher:
            model.showingProfileSwitcher = true
        case .settings:
            model.showingSettings = true
        }
    }

    // MARK: - Actions & Stream Launching

    private func startHosting(media: PartyMediaInfo) async {
        guard canUseWatchParty else { return }
        busy = true
        streamError = nil
        _ = await model.watchParty.startParty(media: media, position: liveCurrentPosition, paused: currentPaused)
        feedbackCount += 1
        busy = false
    }

    private func join() async {
        guard canUseWatchParty else { return }
        let code = normalizedCodeInput
        guard code.count == 6 else { return }
        busy = true
        streamError = nil
        await model.watchParty.joinParty(code: code)
        feedbackCount += 1
        busy = false
    }

    private func switchRoom(to code: String) async {
        guard canUseWatchParty else { return }
        busy = true
        streamError = nil
        model.watchParty.leaveParty()
        await model.watchParty.joinParty(code: code)
        feedbackCount += 1
        busy = false
    }

    private func submitWatchLink() async {
        guard canUseWatchParty, !linkBusy else { return }
        let checked = checkPartyLink(input: linkInput)
        guard checked.ok else {
            linkError = CoreDiagnostics.redact(checked.urlOrReason)
            return
        }
        let validatedURL = checked.urlOrReason

        let viewing = ViewingLimit.active(for: model)
        if viewing.isRestricted && viewing.hideUnrated {
            linkError = ViewingLimit.notice
            return
        }

        linkBusy = true
        linkError = nil
        streamError = nil

        let media = Self.makeLinkMedia(validatedURL: validatedURL)
        if let activeParty = party {
            if activeParty.knocking {
                linkError = PolarL10n.string(
                    "apple_player.joiningPartyTryAgain",
                    defaultValue: "You're joining a watch party. Try again once you're in."
                )
                linkBusy = false
                return
            }
            if activeParty.rules.hostOnlyControl && !activeParty.isHost {
                linkError = PolarL10n.string(
                    "apple_player.hostOnlyControlError",
                    defaultValue: "Only the host controls playback in this party."
                )
                linkBusy = false
                return
            }
            model.watchParty.notifyMediaChanged(media: media, position: 0, paused: false)
            linkInput = ""
            feedbackCount += 1
        } else {
            let startedCode = await model.watchParty.startParty(media: media, position: 0, paused: false)
            if startedCode != nil {
                linkInput = ""
                feedbackCount += 1
            } else if let err = model.watchParty.errorMessage, !err.isEmpty {
                linkError = CoreDiagnostics.redact(err)
            }
        }
        linkBusy = false
    }

    private func sendChat() {
        let trimmed = chatInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        model.watchParty.sendChat(String(trimmed.prefix(240)))
        chatInput = ""
        feedbackCount += 1
    }

    private func consumePendingPartyCode() {
        guard let pending = model.pendingPartyCode else { return }
        let extracted = Self.extractPartyCode(from: pending)
        let targetCode = extracted.count == 6 ? extracted : ""

        // Keep `pendingPartyCode` intact until the user signs in and picks a profile.
        guard canUseWatchParty else {
            if !targetCode.isEmpty {
                codeInput = targetCode
            }
            return
        }

        model.pendingPartyCode = nil
        guard !targetCode.isEmpty else {
            codeInput = pending
            return
        }

        if let currentParty = party {
            if currentParty.code != targetCode {
                pendingRoomSwitchCode = targetCode
            }
            return
        }

        codeInput = targetCode
        Task { await join() }
    }

    private func copyInvite(_ party: PartySnapshot) {
        UIPasteboard.general.string = party.code
        copiedNotice = true
        feedbackCount += 1
        copiedNoticeTask?.cancel()
        copiedNoticeTask = Task {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            copiedNotice = false
        }
    }

    private func inviteMessage(for party: PartySnapshot) -> String {
        let link = model.watchParty.deepLinkURL(code: party.code).absoluteString
        if let label = party.playback?.media.label?.trimmingCharacters(in: .whitespacesAndNewlines), !label.isEmpty {
            return PolarL10n.format(
                "apple_player.sharePartyWithTitle",
                defaultValue: "Watch %1$@ with me on Polarity · %2$@ (Party code: %3$@)",
                label,
                link,
                party.code
            )
        }
        return PolarL10n.format(
            "apple_player.sharePartyGeneric",
            defaultValue: "Watch with me on Polarity · %1$@ (Party code: %2$@)",
            link,
            party.code
        )
    }

    private func clearStaleLinkConfirmation(currentVideoId: String?) {
        guard let pending = pendingLinkConfirm else { return }
        if currentVideoId == nil || pending.playback.media.videoId != currentVideoId {
            pendingLinkConfirm = nil
        }
    }

    private func openPartyStream(_ pb: PartyPlaybackInfo) async {
        streamError = nil
        let media = pb.media

        // Direct link Watch Party ("Watch a Link"): validate via `checkPartyLink`, enforce `ViewingLimit`,
        // and require explicit full-URL `LinkConfirm` consent whenever another member chose the link.
        if let directURL = media.url?.trimmingCharacters(in: .whitespacesAndNewlines), !directURL.isEmpty {
            let checked = checkPartyLink(input: directURL)
            guard checked.ok else {
                streamError = CoreDiagnostics.redact(checked.urlOrReason)
                return
            }
            let validatedURL = checked.urlOrReason

            let viewing = ViewingLimit.active(for: model)
            if viewing.isRestricted {
                openingStream = true
                let probeCard = Card(
                    id: media.metaId.hasPrefix("local:") ? "" : media.metaId,
                    kind: media.kind,
                    name: media.label ?? media.videoId,
                    poster: nil,
                    background: nil,
                    logo: nil,
                    releaseInfo: nil,
                    rating: nil
                )
                let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                    probeCard,
                    limit: viewing,
                    client: model.client,
                    allowNetworkRatings: true
                )
                openingStream = false
                guard allowed else {
                    streamError = ViewingLimit.notice
                    return
                }
            }

            if let activeParty = party, pb.by != activeParty.me {
                let senderName = activeParty.members.first(where: { $0.id == pb.by })?.name
                pendingLinkConfirm = PendingLinkConfirmation(
                    id: "\(pb.version)|\(media.videoId)|\(validatedURL)",
                    playback: pb,
                    validatedURL: validatedURL,
                    fromName: senderName
                )
                return
            }

            await launchValidatedDirectPlayback(pb, validatedURL: validatedURL)
            return
        }

        // Inside `PlayerView`, hand off directly to transition the existing player in-place (`APPLE-8`).
        if let onSwitchToPartyMedia {
            dismiss()
            onSwitchToPartyMedia(pb)
            return
        }

        // Standard catalog movie/series Watch Party: enrich metadata + anime identity, enforce ViewingLimit,
        // and open Sources with `autoStart: model.settings.autoPickSource` and `isAnime`.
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
        var isAnime = false

        if let client = model.client {
            async let animeIdentityTask = client.animeShowInfo(id: media.metaId)
            async let metaTask = try? client.meta(kind: media.kind, id: media.metaId)
            let (identity, detail) = await (animeIdentityTask, metaTask)
            isAnime = identity.isAnime
            if let detail {
                card = detail.card
                episodes = detail.episodes
                if let matchedEp = episodes.first(where: { $0.id == media.videoId }) {
                    episodeTitle = matchedEp.title
                    season = season ?? matchedEp.season
                    episode = episode ?? matchedEp.episode
                }
            }
        }

        let viewing = ViewingLimit.active(for: model)
        if viewing.isRestricted {
            let allowed = await ViewingLimitCertificationResolver.shared.isCardAllowed(
                card,
                limit: viewing,
                client: model.client,
                allowNetworkRatings: true
            )
            if !allowed {
                openingStream = false
                streamError = ViewingLimit.notice
                return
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
            episodes: episodes,
            isAnime: isAnime,
            autoStart: model.settings.autoPickSource
        )
    }

    private func launchValidatedDirectPlayback(_ pb: PartyPlaybackInfo, validatedURL: String) async {
        var sanitizedMedia = pb.media
        sanitizedMedia.url = validatedURL
        let sanitizedPlayback = PartyPlaybackInfo(
            version: pb.version,
            by: pb.by,
            media: sanitizedMedia,
            paused: pb.paused,
            held: pb.held,
            position: pb.position,
            expectedPosition: pb.expectedPosition
        )

        if let onSwitchToPartyMedia {
            dismiss()
            onSwitchToPartyMedia(sanitizedPlayback)
            return
        }

        let name = sanitizedMedia.label ?? sanitizedMedia.videoId
        let card = Card(
            id: sanitizedMedia.metaId,
            kind: sanitizedMedia.kind,
            name: name,
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        let source = Source(
            addon: "Watch Party",
            label: PolarL10n.string("apple_player.sharedLink", defaultValue: "Shared Link"),
            text: name,
            url: validatedURL,
            headers: [],
            otherEpisode: false,
            streamJson: "{}"
        )
        directPlaybackRequest = PlaybackSessionRequest(
            card: card,
            videoId: sanitizedMedia.videoId,
            subtitle: sanitizedMedia.label,
            source: source,
            resumeAt: pb.expectedPosition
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
        guard let client = model.client, canUseWatchParty else {
            loadedFriends = false
            acceptedFriends = []
            return
        }
        do {
            if (try await client.friendsSettings()) != nil {
                let all = try await client.friendsList()
                acceptedFriends = all
                    .filter { $0.state == .accepted }
                    .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
            } else {
                acceptedFriends = []
            }
            loadedFriends = true
        } catch {
            loadedFriends = false
            acceptedFriends = []
        }
    }

    private func inviteFriend(_ friendId: String, partyCode: String) async {
        guard let client = model.client, !invitingFriendIDs.contains(friendId) else { return }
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
            friendInviteError = CoreDiagnostics.redact(error.localizedDescription)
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

    private static let youtubeHosts: Set<String> = [
        "youtu.be",
        "www.youtu.be",
        "youtube.com",
        "www.youtube.com",
        "m.youtube.com",
        "youtube-nocookie.com",
        "www.youtube-nocookie.com",
    ]

    /// Constructs a `PartyMediaInfo` matching Rust `polar_party::links::link_media`
    /// and Desktop `src/lib/party/links.ts::linkMedia` (dual 32-bit FNV-1a over UTF-16).
    static func makeLinkMedia(validatedURL: String) -> PartyMediaInfo {
        var a: UInt32 = 0x811c_9dc5
        var b: UInt32 = 0x0100_0193
        for unit in validatedURL.utf16 {
            let c = UInt32(unit)
            a = (a ^ c) &* 0x0100_0193
            b = (b ^ c) &* 0x811c_9dc5
        }
        let id = String(format: "link:%08x%08x", a, b)
        let label = partyLinkLabel(for: validatedURL)
        return PartyMediaInfo(
            kind: "movie",
            metaId: id,
            videoId: id,
            label: label,
            releaseHint: nil,
            url: validatedURL
        )
    }

    private static func partyLinkLabel(for urlString: String) -> String {
        guard let url = URL(string: urlString), let rawHost = url.host else {
            return urlString
        }
        let lowerHost = rawHost.lowercased()
        if youtubeHosts.contains(lowerHost) {
            return PolarL10n.string("apple_player.youtubeVideo", defaultValue: "YouTube video")
        }
        let host = if let port = url.port {
            "\(rawHost):\(port)"
        } else {
            rawHost
        }
        let segments = url.pathComponents.filter { $0 != "/" && !$0.isEmpty }
        if let last = segments.last {
            let decoded = last.removingPercentEncoding ?? last
            if !decoded.isEmpty {
                return "\(host) · \(decoded)"
            }
        }
        return host
    }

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

    private func isMemberDisconnected(_ member: PartyMemberInfo) -> Bool {
        member.status.caseInsensitiveCompare("Disconnected") == .orderedSame
    }

    private func statusColor(_ party: PartySnapshot) -> Color {
        if party.knocking {
            return PolarColors.warning
        }
        switch party.status {
        case .live: return PolarColors.online
        case .connecting: return PolarColors.warning
        case .error: return PolarColors.danger
        }
    }

    private func statusLabel(_ party: PartySnapshot) -> String {
        if party.knocking {
            return party.rules.approveJoins
                ? PolarL10n.string("apple_player.waitingForHostApproval", defaultValue: "Waiting for host approval…")
                : PolarL10n.string("apple_player.joining", defaultValue: "Joining…")
        }
        switch party.status {
        case .live: return PolarL10n.string("apple_player.connected", defaultValue: "Connected")
        case .connecting: return PolarL10n.string("apple_player.connecting", defaultValue: "Connecting…")
        case .error:
            return party.error.map { CoreDiagnostics.redact($0) }
                ?? PolarL10n.string("apple_player.reconnecting", defaultValue: "Reconnecting…")
        }
    }
}

/// Full-width primary capsule pill CTA (`PolarColors.pillLight`, `44pt` min height, bold)
/// with clean adaptive disabled tokens (`PolarColors.fill3` + `PolarColors.inkTertiary`)
/// that remain crisp in both Dark Mode and Light Mode without compounding opacity.
private struct WatchPartyPrimaryPillButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.motionReduced) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.polar(.subheadline, weight: .bold))
            .foregroundStyle(isEnabled ? PolarColors.pillInk : PolarColors.inkTertiary)
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, minHeight: 44)
            .background(isEnabled ? PolarColors.pillLight : PolarColors.fill3, in: Capsule())
            .opacity(isEnabled && configuration.isPressed ? 0.88 : 1.0)
            .scaleEffect(!reduceMotion && isEnabled && configuration.isPressed ? 0.97 : 1.0)
            .animation(reduceMotion ? nil : PolarMotion.press, value: configuration.isPressed)
    }
}
