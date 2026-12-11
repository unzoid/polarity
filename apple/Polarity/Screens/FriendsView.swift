import PolarKit
import SwiftUI
import UIKit

/// Native Friends management screen backed by Supabase RPCs (`crates/app/src/friends.rs`).
struct FriendsView: View {
    @Bindable var model: AppModel
    @Environment(\.polarAccent) private var accent
    @Environment(\.motionReduced) private var reduceMotion

    @State private var settings: FriendSettingsInfo?
    @State private var friends: [FriendItem] = []
    @State private var loadedOnce = false
    @State private var loading = false
    @State private var errorMessage: String?
    @State private var noticeMessage: String?
    @State private var addCode = ""
    @State private var searchQuery = ""
    @State private var copiedCode = false
    @State private var copiedCodeTask: Task<Void, Never>?
    @State private var feedbackCount = 0
    @State private var lastLoadedProfileID: String?
    @State private var privacySaveTask: Task<Void, Never>?
    @State private var privacyFlushID: UInt64 = 0
    @State private var privacyRevision: UInt64 = 0

    private enum PrivacyField {
        case online
        case watching
        case joinable
    }

    // Granular busy states (per-action & per-row instead of one global lock)
    @State private var togglingFriends = false
    @State private var resettingCode = false
    @State private var sendingRequest = false
    @State private var busyRowIDs: Set<String> = []
    @State private var invitedIDs: Set<String> = []
    @State private var invitingIDs: Set<String> = []

    // Confirmation dialogs
    @State private var confirmingDisableFriends = false
    @State private var confirmingResetCode = false
    @State private var friendToRemove: FriendItem?
    @State private var friendToBlock: FriendItem?
    @State private var requestToWithdraw: FriendItem?

    private var isSignedIn: Bool {
        model.accountStatus.signedIn
    }

    private var hasActiveProfile: Bool {
        model.accountStatus.activeProfileId != nil
    }

    private var canUseFriends: Bool {
        isSignedIn && hasActiveProfile
    }

    private var canSearchFriends: Bool {
        canUseFriends && settings != nil
    }

    private var friendsTaskID: String {
        "\(isSignedIn)|\(model.accountStatus.activeProfileId ?? "")"
    }

    private var normalizedAddCode: String {
        Self.extractFriendCode(from: addCode)
    }

    private var isOwnFriendCode: Bool {
        guard let ownCode = settings?.code, !ownCode.isEmpty, normalizedAddCode.count == 8 else {
            return false
        }
        return normalizeFriendCode(input: ownCode) == normalizedAddCode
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

    private var removeFriendDialogTitle: String {
        if let name = friendToRemove?.name, !name.isEmpty {
            return PolarL10n.format("apple_player.confirmRemoveNamedTitle", defaultValue: "Remove %1$@?", name)
        }
        return PolarL10n.string("apple_player.confirmRemoveFriendTitle", defaultValue: "Remove Friend?")
    }

    private var blockFriendDialogTitle: String {
        if let name = friendToBlock?.name, !name.isEmpty {
            return PolarL10n.format("apple_player.confirmBlockNamedTitle", defaultValue: "Block %1$@?", name)
        }
        return PolarL10n.string("apple_player.confirmBlockUserTitle", defaultValue: "Block User?")
    }

    var body: some View {
        List {
            if !isSignedIn {
                Section {
                    PolarEmptyState(
                        icon: "person.2",
                        title: PolarL10n.string("apple_player.signInToUseFriends", defaultValue: "Sign In to Use Friends"),
                        message: PolarL10n.string(
                            "apple_player.signInToUseFriendsMessage",
                            defaultValue: "Friends are linked to your Polarity account and active profile."
                        ),
                        compact: true,
                        actionTitle: L10n.Account.signIn
                    ) {
                        model.showingSignIn = true
                    }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            } else if !hasActiveProfile {
                Section {
                    PolarEmptyState(
                        icon: "person.crop.circle",
                        title: PolarL10n.string("apple_player.selectAProfile", defaultValue: "Select a Profile"),
                        message: PolarL10n.string(
                            "apple_player.selectProfileForFriendsMessage",
                            defaultValue: "Choose an active profile to manage friends and Watch Party invites."
                        ),
                        compact: true,
                        actionTitle: PolarL10n.string("apple_player.selectProfileAction", defaultValue: "Select Profile"),
                        actionIcon: "person.2.fill"
                    ) {
                        model.showingProfileSwitcher = true
                    }
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
                    .listRowSeparator(.hidden)
                }
            } else if loading && !loadedOnce {
                Section {
                    VStack(spacing: 12) {
                        ForEach(0..<3, id: \.self) { idx in
                            let base = idx * 3
                            HStack(spacing: 12) {
                                PolarSkeleton(cornerRadius: 18, staggerIndex: base)
                                    .frame(width: 36, height: 36)
                                VStack(alignment: .leading, spacing: 6) {
                                    PolarSkeleton(cornerRadius: 0, staggerIndex: base + 1)
                                        .frame(width: 140, height: 14)
                                    PolarSkeleton(cornerRadius: 0, staggerIndex: base + 2)
                                        .frame(width: 90, height: 10)
                                }
                                Spacer()
                            }
                            .padding(.vertical, 4)
                        }
                    }
                    .accessibilityHidden(true)
                }
                .polarGroupedRow()
                .transition(.opacity)
            } else {
                if let errorMessage, !errorMessage.isEmpty {
                    noticeCardSection {
                        PolarNoticeCard(
                            icon: "exclamationmark.triangle.fill",
                            message: CoreDiagnostics.redact(errorMessage),
                            tint: PolarColors.danger
                        ) {
                            Button(L10n.Common.retry) {
                                Task { await load() }
                            }
                            .font(.polar(.caption, weight: .semibold))
                            .foregroundStyle(PolarColors.ink)
                            .buttonStyle(.plain)
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                        }
                    }
                }

                if let noticeMessage, !noticeMessage.isEmpty {
                    noticeCardSection {
                        PolarNoticeCard(
                            icon: "checkmark.circle.fill",
                            message: noticeMessage,
                            tint: PolarColors.good
                        ) {
                            Button {
                                self.noticeMessage = nil
                            } label: {
                                Image(systemName: "xmark")
                                    .font(.polar(.caption2, weight: .bold))
                                    .foregroundStyle(PolarColors.inkSecondary)
                                    .frame(width: 44, height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(PolarL10n.string("apple_player.a11yDismissNotice", defaultValue: "Dismiss Notice"))
                        }
                    }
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
        .contentMargins(.bottom, canSearchFriends ? 96 : 24, for: .scrollContent)
        .animation(PolarMotion.adaptive(PolarMotion.imageFade, reduced: reduceMotion), value: loading && !loadedOnce)
        .tint(PolarColors.ink)
        .scrollDismissesKeyboard(.interactively)
        .modifier(ConditionalSearchableModifier(
            enabled: canSearchFriends,
            text: $searchQuery,
            prompt: PolarL10n.string("apple_player.searchFriendsPlaceholder", defaultValue: "Search friends")
        ))
        .navigationTitle(L10n.Social.friends)
        .sensoryFeedback(.selection, trigger: feedbackCount)
        .toolbar {
            if canSearchFriends {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        model.showingWatchParty = true
                    } label: {
                        Image(systemName: model.watchParty.isInParty ? "person.2.wave.2.fill" : "person.2.wave.2")
                            .foregroundStyle(PolarColors.ink)
                    }
                    .accessibilityLabel(L10n.Social.watchParty)
                }
            }
        }
        .refreshable {
            await load()
        }
        .task(id: friendsTaskID) {
            resetStateForAccountChange()
            await load()
            consumePendingFriendCode()
        }
        .onAppear {
            consumePendingFriendCode()
        }
        .onDisappear {
            copiedCodeTask?.cancel()
            copiedCodeTask = nil
        }
        .onChange(of: model.pendingFriendCode) { _, _ in
            consumePendingFriendCode()
        }
        .onChange(of: canSearchFriends) { _, searchable in
            if !searchable && !searchQuery.isEmpty {
                searchQuery = ""
            }
        }
        .confirmationDialog(
            PolarL10n.string("apple_player.turnOffFriendsTitle", defaultValue: "Turn Off Friends?"),
            isPresented: $confirmingDisableFriends,
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_player.turnOffFriendsAction", defaultValue: "Turn Off Friends"), role: .destructive) {
                Task { await toggleFriends(false) }
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(
                PolarL10n.string(
                    "apple_player.turnOffFriendsMessage",
                    defaultValue: "Friends won't see your online status or Watch Parties while Friends is off for this profile."
                )
            )
        }
        .confirmationDialog(
            PolarL10n.string("apple_player.resetFriendCodeTitle", defaultValue: "Reset Friend Code?"),
            isPresented: $confirmingResetCode,
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_player.generateNewCode", defaultValue: "Generate New Code"), role: .destructive) {
                Task { await resetCode() }
            }
            Button(L10n.Common.cancel, role: .cancel) {}
        } message: {
            Text(
                PolarL10n.string(
                    "apple_player.resetFriendCodeMessage",
                    defaultValue: "Your current friend code will stop working immediately. Existing friends stay connected."
                )
            )
        }
        .confirmationDialog(
            removeFriendDialogTitle,
            isPresented: Binding(
                get: { friendToRemove != nil },
                set: { if !$0 { friendToRemove = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_player.removeFriendAction", defaultValue: "Remove Friend"), role: .destructive) {
                if let target = friendToRemove {
                    Task { await removeFriend(otherId: target.id) }
                }
                friendToRemove = nil
            }
            Button(L10n.Common.cancel, role: .cancel) { friendToRemove = nil }
        } message: {
            Text(
                PolarL10n.string(
                    "apple_player.removeFriendMessage",
                    defaultValue: "You can always add them again later with their friend code."
                )
            )
        }
        .confirmationDialog(
            blockFriendDialogTitle,
            isPresented: Binding(
                get: { friendToBlock != nil },
                set: { if !$0 { friendToBlock = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_player.blockUserAction", defaultValue: "Block User"), role: .destructive) {
                if let target = friendToBlock {
                    Task { await blockFriend(otherId: target.id) }
                }
                friendToBlock = nil
            }
            Button(L10n.Common.cancel, role: .cancel) { friendToBlock = nil }
        } message: {
            Text(
                PolarL10n.string(
                    "apple_player.blockUserMessage",
                    defaultValue: "They won't be able to send you friend requests or see your activity until unblocked."
                )
            )
        }
        .confirmationDialog(
            PolarL10n.string("apple_player.withdrawFriendRequestTitle", defaultValue: "Withdraw Friend Request?"),
            isPresented: Binding(
                get: { requestToWithdraw != nil },
                set: { if !$0 { requestToWithdraw = nil } }
            ),
            titleVisibility: .visible
        ) {
            Button(PolarL10n.string("apple_player.withdrawRequestAction", defaultValue: "Withdraw Request"), role: .destructive) {
                if let target = requestToWithdraw {
                    Task { await removeFriend(otherId: target.id) }
                }
                requestToWithdraw = nil
            }
            Button(L10n.Common.cancel, role: .cancel) { requestToWithdraw = nil }
        }
    }

    // MARK: - Onboarding (Friends Off)

    @ViewBuilder
    private var disabledFriendsOnboarding: some View {
        Section {
            PolarEmptyState(
                icon: "person.2",
                title: PolarL10n.string("apple_player.connectWithFriends", defaultValue: "Connect with Friends"),
                message: PolarL10n.string(
                    "apple_player.connectWithFriendsProfileMessage",
                    defaultValue: "Add friends with an 8-character friend code and invite them into Watch Parties in one tap. Friends is currently off for this profile — turn it on anytime."
                ),
                compact: true,
                actionTitle: togglingFriends
                    ? PolarL10n.string("apple_player.turningOn", defaultValue: "Turning On…")
                    : PolarL10n.string("apple_player.turnOnFriends", defaultValue: "Turn On Friends"),
                actionIcon: togglingFriends ? nil : "person.2.fill"
            ) {
                guard !togglingFriends else { return }
                Task { await toggleFriends(true) }
            }
            .disabled(togglingFriends)
            .listRowBackground(Color.clear)
            .listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
            .listRowSeparator(.hidden)
        } footer: {
            Text(
                PolarL10n.string(
                    "apple_player.friendsPrivacyOnboardingFooter",
                    defaultValue: "You control whether friends can see when you're online, what you watch, or join your parties."
                )
            )
                .foregroundStyle(PolarColors.inkSecondary)
        }
    }

    // MARK: - Active Friends Sections

    @ViewBuilder
    private func enabledFriendsSections(_ settings: FriendSettingsInfo) -> some View {
        Section {
            Toggle(
                PolarL10n.string("apple_player.enableFriendsForProfile", defaultValue: "Enable Friends for This Profile"),
                isOn: Binding(
                    get: { self.settings != nil },
                    set: { enabled in
                        if enabled {
                            Task { await toggleFriends(true) }
                        } else {
                            confirmingDisableFriends = true
                        }
                    }
                )
            )
            .tint(accent)
            .disabled(togglingFriends)

            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(PolarL10n.string("apple_player.yourFriendCode", defaultValue: "Your Friend Code"))
                        .font(.polar(.caption))
                        .foregroundStyle(PolarColors.inkSecondary)
                    Text(settings.formattedCode)
                        .font(.polar(.title3).monospaced().weight(.bold))
                        .foregroundStyle(PolarColors.ink)
                        .environment(\.layoutDirection, .leftToRight)
                        .accessibilityLabel(
                            PolarL10n.format(
                                "apple_player.a11yFriendCode",
                                defaultValue: "Friend code %1$@",
                                settings.code.map(String.init).joined(separator: " ")
                            )
                        )
                }
                Spacer()
                Button {
                    copyFriendCode(settings.formattedCode)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: copiedCode ? "checkmark" : "doc.on.doc")
                        Text(copiedCode ? L10n.Common.copied : L10n.Common.copy)
                    }
                    .font(.polar(.caption, weight: .semibold))
                }
                .buttonStyle(.bordered)
                .tint(PolarColors.ink)
                .frame(minWidth: 44, minHeight: 44)

                ShareLink(item: Self.friendShareItem(for: settings.formattedCode)) {
                    Image(systemName: "square.and.arrow.up")
                        .foregroundStyle(PolarColors.pillInk)
                        .frame(width: 44, height: 36)
                        .background(PolarColors.pillLight, in: Capsule())
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(PolarL10n.string("apple_player.a11yShareFriendCode", defaultValue: "Share Friend Code"))
            }
            .padding(.vertical, 4)
            .alignmentGuide(.listRowSeparatorLeading) { dimensions in
                dimensions[.leading]
            }

            Button {
                confirmingResetCode = true
            } label: {
                HStack {
                    Label(
                        PolarL10n.string("apple_player.resetFriendCodeAction", defaultValue: "Reset Friend Code"),
                        systemImage: "arrow.triangle.2.circlepath"
                    )
                        .foregroundStyle(PolarColors.ink)
                    Spacer()
                    if resettingCode {
                        ProgressView()
                            .controlSize(.small)
                            .tint(PolarColors.ink)
                    }
                }
            }
            .alignmentGuide(.listRowSeparatorLeading) { dimensions in
                dimensions[.leading]
            }
            .disabled(resettingCode || togglingFriends)
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_player.sectionProfileFriends", defaultValue: "Profile Friends"))
        } footer: {
            Text(
                PolarL10n.string(
                    "apple_player.profileFriendsFooter",
                    defaultValue: "Friends can see when you're online and join your Watch Parties according to your privacy toggles."
                )
            )
                .foregroundStyle(PolarColors.inkSecondary)
        }
        .polarGroupedRow()

        if let party = model.watchParty.state {
            noticeCardSection {
                PolarNoticeCard(
                    icon: "person.2.wave.2.fill",
                    title: PolarL10n.format("apple_player.activeWatchPartyTitle", defaultValue: "Active Watch Party · %1$@", party.code),
                    message: PolarL10n.string(
                        "apple_player.activeWatchPartyHint",
                        defaultValue: "Tap Invite next to any friend below to send them this room."
                    ),
                    tint: PolarColors.ink
                ) {
                    Button(PolarL10n.string("apple_player.openAction", defaultValue: "Open")) {
                        model.showingWatchParty = true
                    }
                    .buttonStyle(.bordered)
                    .tint(PolarColors.ink)
                    .frame(minWidth: 44, minHeight: 44)
                }
            }
        }

        Section {
            HStack(spacing: 8) {
                TextField(PolarL10n.string("apple_player.codeOrInviteLinkPlaceholder", defaultValue: "Code or invite link"), text: $addCode)
                    .textInputAutocapitalization(.characters)
                    .autocorrectionDisabled()
                    .font(addCode.isEmpty ? .polar(.body) : .polar(.body).monospacedDigit())
                    .foregroundStyle(PolarColors.ink)
                    .submitLabel(.send)
                    .onSubmit {
                        if !sendingRequest && normalizedAddCode.count == 8 {
                            Task { await sendRequest() }
                        }
                    }
                    .onChange(of: addCode) { _, newValue in
                        if newValue.contains("://") || newValue.contains(where: \.isWhitespace) || newValue.count > 9 {
                            let extracted = Self.extractFriendCode(from: newValue)
                            if extracted.count == 8 {
                                let formatted = formatFriendCode(input: extracted)
                                if formatted != newValue {
                                    addCode = formatted
                                }
                            }
                        }
                    }

                if addCode.isEmpty {
                    PolarPasteButton(
                        compact: true,
                        accessibilityLabel: PolarL10n.string("apple_player.a11yPasteFriendCode", defaultValue: "Paste Friend Code")
                    ) {
                        pasteFriendCode()
                    }
                }

                Button {
                    Task { await sendRequest() }
                } label: {
                    if sendingRequest {
                        ProgressView()
                            .controlSize(.small)
                            .tint(PolarColors.ink)
                    } else {
                        Text(PolarL10n.string("apple_player.send", defaultValue: "Send"))
                            .font(.polar(.subheadline, weight: .semibold))
                            .foregroundStyle(
                                (normalizedAddCode.count == 8 && !isOwnFriendCode)
                                    ? PolarColors.ink
                                    : PolarColors.inkTertiary
                            )
                    }
                }
                .buttonStyle(.plain)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
                .disabled(sendingRequest || normalizedAddCode.count != 8 || isOwnFriendCode)
            }

            if isOwnFriendCode {
                Text(
                    PolarL10n.string(
                        "apple_player.ownFriendCodeHint",
                        defaultValue: "That's your own friend code. Share it with a friend so they can add you."
                    )
                )
                    .font(.polar(.caption))
                    .foregroundStyle(PolarColors.warning)
            } else if !addCode.isEmpty && normalizedAddCode.count < 8 {
                Text(
                    PolarL10n.format(
                        "apple_player.friendCodeLengthProgress",
                        defaultValue: "Friend codes are 8 characters (%1$lld/8).",
                        Int64(normalizedAddCode.count)
                    )
                )
                    .font(.polar(.caption).monospacedDigit())
                    .foregroundStyle(PolarColors.inkSecondary)
            }
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_player.addAFriend", defaultValue: "Add a Friend"))
        }
        .polarGroupedRow()

        if !incomingRequests.isEmpty {
            Section {
                ForEach(incomingRequests, id: \.id) { req in
                    let rowBusy = busyRowIDs.contains(req.id)
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: req.avatar, name: req.name, size: 36)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(req.name.isEmpty ? PolarL10n.string("apple_player.polarityUserFallback", defaultValue: "Polarity User") : req.name)
                                .font(.polar(.subheadline, weight: .semibold))
                                .foregroundStyle(PolarColors.ink)
                                .lineLimit(1)
                            Text(PolarL10n.string("apple_player.wantsToBeFriends", defaultValue: "Wants to be friends"))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        Spacer(minLength: 4)
                        if rowBusy {
                            ProgressView()
                                .controlSize(.small)
                                .tint(PolarColors.ink)
                                .frame(minWidth: 44, minHeight: 44)
                        } else {
                            Button(PolarL10n.string("apple_player.decline", defaultValue: "Decline"), role: .destructive) {
                                Task { await respond(otherId: req.id, accept: false) }
                            }
                            .buttonStyle(.bordered)
                            .frame(minHeight: 44)

                            Button {
                                Task { await respond(otherId: req.id, accept: true) }
                            } label: {
                                Text(PolarL10n.string("apple_player.accept", defaultValue: "Accept"))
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
                    .contextMenu {
                        Button(role: .destructive) {
                            friendToBlock = req
                        } label: {
                            Label(PolarL10n.string("apple_player.blockUserAction", defaultValue: "Block User"), systemImage: "hand.raised")
                        }
                        .disabled(rowBusy)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(
                    PolarL10n.format("apple_player.incomingRequestsCount", defaultValue: "Incoming Requests (%1$lld)", Int64(incomingRequests.count))
                )
            }
            .polarGroupedRow()
        }

        Section {
            if totalAcceptedCount == 0 {
                Text(
                    loading
                        ? PolarL10n.string("apple_player.loadingFriends", defaultValue: "Loading friends…")
                        : PolarL10n.string(
                            "apple_player.noFriendsYet",
                            defaultValue: "No friends yet. Share your code above, or add a friend by theirs."
                        )
                )
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
            } else if acceptedFriends.isEmpty {
                Text(PolarL10n.format("apple_player.noFriendsMatch", defaultValue: "No friends match \"%1$@\".", searchQuery))
                    .font(.polar(.subheadline))
                    .foregroundStyle(PolarColors.inkSecondary)
            } else {
                ForEach(acceptedFriends, id: \.id) { friend in
                    friendRow(friend)
                }
            }
        } header: {
            PolarGroupedSectionHeader(
                PolarL10n.format("apple_player.friendsCountHeader", defaultValue: "Friends (%1$lld)", Int64(totalAcceptedCount))
            )
        }
        .polarGroupedRow()

        if !outgoingRequests.isEmpty {
            Section {
                ForEach(outgoingRequests, id: \.id) { req in
                    let rowBusy = busyRowIDs.contains(req.id)
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: req.avatar, name: req.name, size: 34)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(req.name.isEmpty ? PolarL10n.string("apple_player.pendingUserFallback", defaultValue: "Pending User") : req.name)
                                .font(.polar(.subheadline, weight: .medium))
                                .foregroundStyle(PolarColors.ink)
                            Text(PolarL10n.string("apple_player.requestSentLabel", defaultValue: "Request sent"))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        Spacer()
                        if rowBusy {
                            ProgressView()
                                .controlSize(.small)
                                .tint(PolarColors.ink)
                        } else {
                            Button(PolarL10n.string("apple_player.withdrawAction", defaultValue: "Withdraw"), role: .destructive) {
                                requestToWithdraw = req
                            }
                            .font(.polar(.caption, weight: .semibold))
                            .frame(minWidth: 44, minHeight: 44)
                            .contentShape(Rectangle())
                        }
                    }
                }
            } header: {
                PolarGroupedSectionHeader(
                    PolarL10n.format("apple_player.pendingSentCount", defaultValue: "Pending Sent (%1$lld)", Int64(outgoingRequests.count))
                )
            }
            .polarGroupedRow()
        }

        if !blockedFriends.isEmpty {
            Section {
                ForEach(blockedFriends, id: \.id) { blk in
                    let rowBusy = busyRowIDs.contains(blk.id)
                    HStack(spacing: 10) {
                        ProfileAvatarView(avatarID: blk.avatar, name: blk.name, size: 32)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(blk.name.isEmpty ? blk.id : blk.name)
                                .font(.polar(.subheadline))
                                .foregroundStyle(PolarColors.ink)
                            Text(PolarL10n.string("apple_player.blockedLabel", defaultValue: "Blocked"))
                                .font(.polar(.caption))
                                .foregroundStyle(PolarColors.inkSecondary)
                        }
                        Spacer()
                        Button {
                            Task { await unblockFriend(otherId: blk.id) }
                        } label: {
                            if rowBusy {
                                ProgressView()
                                    .controlSize(.small)
                                    .tint(PolarColors.ink)
                            } else {
                                Text(PolarL10n.string("apple_player.unblockAction", defaultValue: "Unblock"))
                            }
                        }
                        .buttonStyle(.bordered)
                        .tint(PolarColors.ink)
                        .frame(minWidth: 44, minHeight: 44)
                        .disabled(rowBusy)
                    }
                }
            } header: {
                PolarGroupedSectionHeader(
                    PolarL10n.format("apple_player.blockedCountHeader", defaultValue: "Blocked (%1$lld)", Int64(blockedFriends.count))
                )
            }
            .polarGroupedRow()
        }

        Section {
            Toggle(
                PolarL10n.string("apple_player.privacyShowOnline", defaultValue: "Show When Online"),
                isOn: privacyBinding(.online)
            )
                .tint(accent)
            Toggle(
                PolarL10n.string("apple_player.privacyShowWatching", defaultValue: "Show What I'm Watching"),
                isOn: privacyBinding(.watching)
            )
                .tint(accent)
            Toggle(
                PolarL10n.string("apple_player.privacyAllowJoinParties", defaultValue: "Allow Friends to Join My Parties"),
                isOn: privacyBinding(.joinable)
            )
                .tint(accent)
        } header: {
            PolarGroupedSectionHeader(PolarL10n.string("apple_player.sectionPrivacy", defaultValue: "Privacy"))
        }
        .polarGroupedRow()
    }

    private func friendRow(_ friend: FriendItem) -> some View {
        let partyCode = model.watchParty.state?.code
        let isInvited = invitedIDs.contains(friend.id)
        let isInviting = invitingIDs.contains(friend.id)
        let rowBusy = busyRowIDs.contains(friend.id)

        return HStack(spacing: 10) {
            ProfileAvatarView(avatarID: friend.avatar, name: friend.name, size: 38)
            VStack(alignment: .leading, spacing: 2) {
                Text(friend.name.isEmpty ? PolarL10n.string("apple_player.friendFallback", defaultValue: "Friend") : friend.name)
                    .font(.polar(.subheadline, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .lineLimit(1)
                Text(
                    isInvited
                        ? PolarL10n.string("apple_player.watchPartyInviteSentRow", defaultValue: "Watch party invite sent")
                        : PolarL10n.string("apple_player.friendFallback", defaultValue: "Friend")
                )
                    .font(.polar(.caption))
                    .foregroundStyle(isInvited ? PolarColors.ink : PolarColors.inkSecondary)
            }
            Spacer(minLength: 4)

            if rowBusy {
                ProgressView()
                    .controlSize(.small)
                    .tint(PolarColors.ink)
                    .frame(width: 44, height: 44)
            } else {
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
                                Text(
                                    isInvited
                                        ? PolarL10n.string("apple_player.invited", defaultValue: "Invited")
                                        : PolarL10n.string("apple_player.invite", defaultValue: "Invite")
                                )
                                    .font(.polar(.caption, weight: .semibold))
                            }
                        }
                        .foregroundStyle(isInvited ? PolarColors.inkSecondary : PolarColors.pillInk)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 34)
                        .background(isInvited ? PolarColors.surfaceElevated : PolarColors.pillLight, in: Capsule())
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(isInviting || isInvited)
                }

                Menu {
                    if let partyCode {
                        Button {
                            Task { await invite(otherId: friend.id, partyCode: partyCode) }
                        } label: {
                            Label(
                                PolarL10n.string("apple_player.inviteToWatchParty", defaultValue: "Invite to Watch Party"),
                                systemImage: "person.2.wave.2"
                            )
                        }
                        .disabled(isInviting || isInvited)
                    }
                    Button(role: .destructive) {
                        friendToRemove = friend
                    } label: {
                        Label(
                            PolarL10n.string("apple_player.removeFriendAction", defaultValue: "Remove Friend"),
                            systemImage: "person.badge.minus"
                        )
                    }
                    Button(role: .destructive) {
                        friendToBlock = friend
                    } label: {
                        Label(
                            PolarL10n.string("apple_player.blockUserAction", defaultValue: "Block User"),
                            systemImage: "hand.raised"
                        )
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                        .font(.polar(.body))
                        .foregroundStyle(PolarColors.inkSecondary)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel(PolarL10n.format("apple_player.a11yActionsForFriend", defaultValue: "Actions for %1$@", friend.name))
            }
        }
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            if !rowBusy {
                Button(L10n.Common.remove, role: .destructive) {
                    friendToRemove = friend
                }
                Button(PolarL10n.string("apple_player.blockAction", defaultValue: "Block")) {
                    friendToBlock = friend
                }
                .tint(PolarColors.warning)
            }
        }
        .contextMenu {
            if !rowBusy {
                if let partyCode {
                    Button {
                        Task { await invite(otherId: friend.id, partyCode: partyCode) }
                    } label: {
                        Label(
                            PolarL10n.string("apple_player.inviteToWatchParty", defaultValue: "Invite to Watch Party"),
                            systemImage: "person.2.wave.2"
                        )
                    }
                    .disabled(isInviting || isInvited)
                }
                Button(role: .destructive) {
                    friendToRemove = friend
                } label: {
                    Label(
                        PolarL10n.string("apple_player.removeFriendAction", defaultValue: "Remove Friend"),
                        systemImage: "person.badge.minus"
                    )
                }
                Button(role: .destructive) {
                    friendToBlock = friend
                } label: {
                    Label(
                        PolarL10n.string("apple_player.blockUserAction", defaultValue: "Block User"),
                        systemImage: "hand.raised"
                    )
                }
            }
        }
    }

    @ViewBuilder
    private func noticeCardSection<Content: View>(@ViewBuilder content: () -> Content) -> some View {
        Section {
            content()
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                .listRowSeparator(.hidden)
        }
    }

    // MARK: - Actions

    private func clearBanners() {
        errorMessage = nil
        noticeMessage = nil
    }

    private func resetStateForAccountChange() {
        let currentProfileID = model.accountStatus.activeProfileId
        if let prev = lastLoadedProfileID, prev != currentProfileID {
            addCode = ""
        }
        lastLoadedProfileID = currentProfileID
        privacySaveTask?.cancel()
        privacySaveTask = nil
        privacyFlushID &+= 1
        privacyRevision &+= 1
        settings = nil
        friends = []
        loadedOnce = false
        loading = false
        errorMessage = nil
        noticeMessage = nil
        searchQuery = ""
        busyRowIDs = []
        invitedIDs = []
        invitingIDs = []
    }

    private func consumePendingFriendCode() {
        guard canUseFriends, let pending = model.pendingFriendCode else { return }
        let extracted = Self.extractFriendCode(from: pending)
        model.pendingFriendCode = nil
        if extracted.count == 8 {
            addCode = formatFriendCode(input: extracted)
        }
    }

    private func copyFriendCode(_ formatted: String) {
        UIPasteboard.general.string = formatted
        copiedCode = true
        feedbackCount += 1
        copiedCodeTask?.cancel()
        copiedCodeTask = Task {
            try? await Task.sleep(for: .seconds(2))
            guard !Task.isCancelled else { return }
            copiedCode = false
        }
    }

    private func pasteFriendCode() {
        clearBanners()
        guard let pasted = UIPasteboard.general.string,
              !pasted.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            return
        }
        let extracted = Self.extractFriendCode(from: pasted)
        if extracted.count == 8 {
            addCode = formatFriendCode(input: extracted)
        } else if !extracted.isEmpty {
            addCode = extracted
        } else {
            errorMessage = PolarL10n.string(
                "apple_player.clipboardInvalidFriendCode",
                defaultValue: "Clipboard doesn't contain a valid 8-character friend code."
            )
        }
    }

    private func privacyBinding(_ field: PrivacyField) -> Binding<Bool> {
        Binding(
            get: {
                guard let current = self.settings else { return false }
                switch field {
                case .online: return current.online
                case .watching: return current.watching
                case .joinable: return current.joinable
                }
            },
            set: { newValue in
                applyPrivacyToggle(field: field, value: newValue)
            }
        )
    }

    private func applyPrivacyToggle(field: PrivacyField, value: Bool) {
        guard let latest = settings else { return }
        clearBanners()
        let online = field == .online ? value : latest.online
        let watching = field == .watching ? value : latest.watching
        let joinable = field == .joinable ? value : latest.joinable
        settings = FriendSettingsInfo(
            code: latest.code,
            formattedCode: latest.formattedCode,
            online: online,
            watching: watching,
            joinable: joinable
        )
        privacyRevision &+= 1
        schedulePrivacyFlush()
    }

    private func schedulePrivacyFlush() {
        guard privacySaveTask == nil else { return }
        privacyFlushID &+= 1
        let myFlushID = privacyFlushID
        privacySaveTask = Task { @MainActor in
            defer {
                if privacyFlushID == myFlushID {
                    privacySaveTask = nil
                }
            }
            while !Task.isCancelled {
                let targetRevision = privacyRevision
                guard let client = model.client, let desired = settings else { return }
                do {
                    try await client.friendsSetPrivacy(
                        online: desired.online,
                        watching: desired.watching,
                        joinable: desired.joinable
                    )
                    guard !Task.isCancelled else { return }
                    if privacyRevision == targetRevision {
                        feedbackCount += 1
                        return
                    }
                    // Another toggle landed while this RPC was in flight; continue loop with latest state.
                } catch {
                    guard !Task.isCancelled else { return }
                    if privacyRevision == targetRevision {
                        errorMessage = CoreDiagnostics.redact(error.localizedDescription)
                        await load()
                        return
                    }
                    // A newer toggle supersedes the failed write; retry with latest state.
                }
            }
        }
    }

    private func load() async {
        guard let client = model.client, canUseFriends else {
            settings = nil
            friends = []
            loadedOnce = false
            loading = false
            return
        }
        loading = true
        errorMessage = nil
        do {
            let loadedSettings = try await client.friendsSettings()
            settings = loadedSettings
            if loadedSettings != nil {
                friends = try await client.friendsList()
            } else {
                friends = []
            }
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        loadedOnce = true
        loading = false
    }

    private func toggleFriends(_ enabled: Bool) async {
        guard let client = model.client, canUseFriends, !togglingFriends else { return }
        privacySaveTask?.cancel()
        privacySaveTask = nil
        privacyFlushID &+= 1
        privacyRevision &+= 1
        togglingFriends = true
        clearBanners()
        defer { togglingFriends = false }
        do {
            settings = try await client.friendsSetEnabled(enabled: enabled)
            friends = settings != nil ? (try await client.friendsList()) : []
            if !enabled {
                searchQuery = ""
            }
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func resetCode() async {
        guard let client = model.client, !resettingCode else { return }
        resettingCode = true
        clearBanners()
        defer { resettingCode = false }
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
            noticeMessage = PolarL10n.string("apple_player.friendCodeUpdated", defaultValue: "Friend code updated.")
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func sendRequest() async {
        guard let client = model.client, !sendingRequest else { return }
        clearBanners()

        let code = normalizedAddCode
        guard code.count == 8 else {
            errorMessage = PolarL10n.string("apple_player.friendCodeMustBe8Chars", defaultValue: "Friend codes are 8 characters.")
            return
        }
        if isOwnFriendCode {
            errorMessage = PolarL10n.string(
                "apple_player.ownFriendCodeError",
                defaultValue: "That's your own friend code. Share it with a friend instead."
            )
            return
        }

        sendingRequest = true
        defer { sendingRequest = false }
        do {
            let outcome = try await client.friendsRequest(code: code)
            addCode = ""
            switch outcome {
            case .sent:
                noticeMessage = PolarL10n.string("apple_player.friendRequestSent", defaultValue: "Friend request sent.")
            case .accepted:
                noticeMessage = PolarL10n.string("apple_player.nowFriends", defaultValue: "You are now friends!")
            case .already:
                noticeMessage = PolarL10n.string(
                    "apple_player.alreadyFriendsOrSent",
                    defaultValue: "Already friends, or request already sent."
                )
            case .blocked:
                noticeMessage = PolarL10n.string(
                    "apple_player.couldNotSendFriendRequest",
                    defaultValue: "Could not send request to that profile."
                )
            }
            friends = try await client.friendsList()
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func respond(otherId: String, accept: Bool) async {
        guard let client = model.client, !busyRowIDs.contains(otherId) else { return }
        busyRowIDs.insert(otherId)
        clearBanners()
        defer { busyRowIDs.remove(otherId) }
        do {
            try await client.friendsRespond(otherId: otherId, accept: accept)
            friends = try await client.friendsList()
            noticeMessage = accept
                ? PolarL10n.string("apple_player.friendRequestAccepted", defaultValue: "Friend request accepted.")
                : PolarL10n.string("apple_player.friendRequestDeclined", defaultValue: "Request declined.")
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func removeFriend(otherId: String) async {
        guard let client = model.client, !busyRowIDs.contains(otherId) else { return }
        busyRowIDs.insert(otherId)
        clearBanners()
        defer { busyRowIDs.remove(otherId) }
        do {
            try await client.friendsRemove(otherId: otherId)
            friends = try await client.friendsList()
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func blockFriend(otherId: String) async {
        guard let client = model.client, !busyRowIDs.contains(otherId) else { return }
        busyRowIDs.insert(otherId)
        clearBanners()
        defer { busyRowIDs.remove(otherId) }
        do {
            try await client.friendsBlock(otherId: otherId)
            friends = try await client.friendsList()
            noticeMessage = PolarL10n.string("apple_player.userBlocked", defaultValue: "User blocked.")
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func unblockFriend(otherId: String) async {
        guard let client = model.client, !busyRowIDs.contains(otherId) else { return }
        busyRowIDs.insert(otherId)
        clearBanners()
        defer { busyRowIDs.remove(otherId) }
        do {
            try await client.friendsUnblock(otherId: otherId)
            friends = try await client.friendsList()
            noticeMessage = PolarL10n.string("apple_player.userUnblocked", defaultValue: "User unblocked.")
            feedbackCount += 1
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    private func invite(otherId: String, partyCode: String) async {
        guard let client = model.client, !invitingIDs.contains(otherId) else { return }
        invitingIDs.insert(otherId)
        clearBanners()
        defer { invitingIDs.remove(otherId) }
        do {
            try await client.friendsInvite(otherId: otherId, partyCode: partyCode)
            invitedIDs.insert(otherId)
            noticeMessage = PolarL10n.string("apple_player.watchPartyInviteSentNotice", defaultValue: "Watch party invite sent.")
            feedbackCount += 1
            Task {
                try? await Task.sleep(for: .seconds(4))
                invitedIDs.remove(otherId)
            }
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    // MARK: - Friend Code Extraction & Sharing

    private static let embeddedFriendURLRegex: NSRegularExpression? = try? NSRegularExpression(
        pattern: #"(?:polarity://|https?://)[^\s)\]>\"']+"#,
        options: .caseInsensitive
    )

    private static let hyphenatedFriendCodeRegex: NSRegularExpression? = try? NSRegularExpression(
        pattern: #"(?<![A-Za-z0-9])([2-9A-HJ-NP-Z]{4})-([2-9A-HJ-NP-Z]{4})(?![A-Za-z0-9])"#,
        options: .caseInsensitive
    )

    private static let labeledFriendCodeRegex: NSRegularExpression? = try? NSRegularExpression(
        pattern: #"(?:friend\s+code|code)\s*[:=#]?\s*([2-9A-HJ-NP-Z]{4}-?[2-9A-HJ-NP-Z]{4})(?![A-Za-z0-9])"#,
        options: .caseInsensitive
    )

    private static let spacedFriendCodeOnlyRegex: NSRegularExpression? = try? NSRegularExpression(
        pattern: #"^([2-9A-HJ-NP-Z]{4})\s+([2-9A-HJ-NP-Z]{4})$"#,
        options: .caseInsensitive
    )

    /// Shares a clean `polarity://friend/<CODE>` deep-link URL (never prose that `normalize_friend_code` could misparse).
    static func friendShareItem(for formattedCode: String) -> URL {
        let normalized = normalizeFriendCode(input: formattedCode)
        let formatted = formatFriendCode(input: normalized)
        if !formatted.isEmpty, let url = URL(string: "polarity://friend/\(formatted)") {
            return url
        }
        if !normalized.isEmpty, let url = URL(string: "polarity://friend/\(normalized)") {
            return url
        }
        return URL(string: "polarity://friends")!
    }

    /// Extracts an 8-character friend code client-side from URLs, `XXXX-XXXX` patterns, legacy prose, or raw input,
    /// avoiding prose corruption (`"Add me on Polarity..."` -> `"ADDM-EONP"`).
    static func extractFriendCode(from raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return "" }

        let fullRange = NSRange(trimmed.startIndex..., in: trimmed)

        // 1. Embedded `polarity://friend/<CODE>` or `https://.../friend?...` URL.
        if let regex = embeddedFriendURLRegex {
            for match in regex.matches(in: trimmed, range: fullRange) {
                if let urlRange = Range(match.range, in: trimmed),
                   let code = extractCodeFromFriendURL(String(trimmed[urlRange])) {
                    return code
                }
            }
        }

        // 2. Explicit `XXXX-XXXX` pattern anywhere in the string (even inside legacy prose).
        if let regex = hyphenatedFriendCodeRegex,
           let match = regex.firstMatch(in: trimmed, range: fullRange),
           let first = Range(match.range(at: 1), in: trimmed),
           let second = Range(match.range(at: 2), in: trimmed) {
            let norm = normalizeFriendCode(input: String(trimmed[first]) + String(trimmed[second]))
            if norm.count == 8 { return norm }
        }

        // 3. Explicit `friend code <CODE>` / `code: <CODE>` token in prose.
        if let regex = labeledFriendCodeRegex,
           let match = regex.firstMatch(in: trimmed, range: fullRange),
           let tokenRange = Range(match.range(at: 1), in: trimmed) {
            let norm = normalizeFriendCode(input: String(trimmed[tokenRange]))
            if norm.count == 8 { return norm }
        }

        // 4. Two 4-character groups separated only by whitespace (e.g. `ABCD 2345`).
        if let regex = spacedFriendCodeOnlyRegex,
           let match = regex.firstMatch(in: trimmed, range: fullRange),
           let first = Range(match.range(at: 1), in: trimmed),
           let second = Range(match.range(at: 2), in: trimmed) {
            let norm = normalizeFriendCode(input: String(trimmed[first]) + String(trimmed[second]))
            if norm.count == 8 { return norm }
        }

        // 5. Scheme-less URL without whitespace (e.g. `getpolar.app/friend/ABCD-2345`).
        if !trimmed.contains(where: \.isWhitespace) && (trimmed.contains("/") || trimmed.contains("?")) {
            if let code = extractCodeFromFriendURL("https://\(trimmed)") {
                return code
            }
        }

        // 6. Multi-word text without a recognized code pattern must not be mangled into an 8-char code.
        if trimmed.contains(where: \.isWhitespace) {
            return ""
        }

        // 7. Direct raw code typing fallback (partial or complete).
        return normalizeFriendCode(input: trimmed)
    }

    private static func extractCodeFromFriendURL(_ rawURL: String) -> String? {
        let stripped = rawURL.trimmingCharacters(in: CharacterSet(charactersIn: ".,;:!?)>]\"'"))
        guard let url = URL(string: stripped),
              url.scheme != nil,
              let comps = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return nil
        }
        if let queryCode = comps.queryItems?.first(where: { $0.name.lowercased() == "code" })?.value {
            let norm = normalizeFriendCode(input: queryCode)
            if norm.count == 8 { return norm }
        }
        let segments = url.pathComponents.filter { $0 != "/" }
        if let idx = segments.firstIndex(where: {
            let lower = $0.lowercased()
            return lower == "friend" || lower == "friends"
        }), idx + 1 < segments.count {
            let norm = normalizeFriendCode(input: segments[idx + 1])
            if norm.count == 8 { return norm }
        }
        if let last = segments.last(where: {
            let lower = $0.lowercased()
            return lower != "friend" && lower != "friends"
        }) {
            let norm = normalizeFriendCode(input: last)
            if norm.count == 8 { return norm }
        }
        return nil
    }
}

private struct ConditionalSearchableModifier: ViewModifier {
    let enabled: Bool
    @Binding var text: String
    let prompt: String

    func body(content: Content) -> some View {
        if enabled {
            content.searchable(
                text: $text,
                placement: .navigationBarDrawer(displayMode: .automatic),
                prompt: prompt
            )
        } else {
            content
        }
    }
}
