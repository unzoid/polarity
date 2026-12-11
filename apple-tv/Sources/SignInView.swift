import CoreImage
import CoreImage.CIFilterBuiltins
import PolarKit
import SwiftUI
import UIKit

// MARK: - QR Code Renderer

/// Cached CoreImage QR renderer for Polarity's living-room TV pairing deep link.
@MainActor
private enum TVQRCodeRenderer {
    private static let context = CIContext()
    private static var cachedPayload: String?
    private static var cachedImage: UIImage?

    static func image(for payload: String) -> UIImage? {
        if cachedPayload == payload, let cachedImage {
            return cachedImage
        }
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(payload.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage else { return nil }
        let scale: CGFloat = 12
        let scaled = output.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        guard let cgImage = context.createCGImage(scaled, from: scaled.extent) else { return nil }
        let rendered = UIImage(cgImage: cgImage)
        cachedPayload = payload
        cachedImage = rendered
        return rendered
    }
}

// MARK: - Sign-In Screen

/// Living-room sign-in screen:
/// Pure `#000000` canvas + subtle neutral bottom-right horizon glow, anchored by `PolarFullLogo`,
/// borderless QR + monospaced pairing code layout, and vertical `TVPillButtonStyle` action stack.
struct SignInView: View {
    @EnvironmentObject private var account: Account

    private enum SignInFocus: Hashable {
        case primary
        case secondary
    }

    @FocusState private var focus: SignInFocus?
    @Namespace private var signInScope

    private var headlineText: String {
        PolarL10n.string("apple_player.tvSignInTitle", defaultValue: "Sign in to Polarity")
    }

    private var subtitleText: String {
        switch account.state {
        case .waiting:
            return PolarL10n.string(
                "apple_player.tvSignInCodePrompt",
                defaultValue: "Scan the QR code or enter this code in Polarity."
            )
        case .requesting:
            return PolarL10n.string(
                "apple_player.tvGettingCode",
                defaultValue: "Getting a code…"
            )
        default:
            return account.isConfigured
                ? PolarL10n.string(
                    "apple_player.tvSyncTagline",
                    defaultValue: "Sync your library, profiles, and add-ons."
                )
                : PolarL10n.string(
                    "apple_player.tvLocalMode",
                    defaultValue: "Local mode"
                )
        }
    }

    private var exitCommandHandler: (() -> Void)? {
        switch account.state {
        case .waiting, .requesting:
            return { account.showSignIn() }
        default:
            return nil
        }
    }

    var body: some View {
        ZStack {
            neutralHorizonBackground

            VStack(spacing: 0) {
                PolarFullLogo(height: 36, color: TVTheme.ink)
                    .accessibilityHidden(true)

                Text(headlineText)
                    .font(.polar(42, weight: .bold, relativeTo: .largeTitle))
                    .tracking(-0.8)
                    .foregroundStyle(TVTheme.ink)
                    .multilineTextAlignment(.center)
                    .padding(.top, 24)
                    .accessibilityAddTraits(.isHeader)

                Text(subtitleText)
                    .font(.polar(22, weight: .regular, relativeTo: .body))
                    .foregroundStyle(TVTheme.ink2)
                    .multilineTextAlignment(.center)
                    .lineLimit(2)
                    .frame(maxWidth: 840)
                    .padding(.top, 10)

                stateContent
                    .padding(.top, 44)
            }
            .frame(maxWidth: 1040)
            .padding(.horizontal, TVTheme.inset)
            .padding(.vertical, 36)
        }
        .ignoresSafeArea()
        .focusScope(signInScope)
        .onAppear {
            focus = .primary
        }
        .onChange(of: account.state) { _, _ in
            focus = .primary
        }
        .onExitCommand(perform: exitCommandHandler)
    }

    private var neutralHorizonBackground: some View {
        ZStack {
            TVTheme.canvas
            RadialGradient(
                colors: [TVTheme.ink.opacity(0.06), .clear],
                center: UnitPoint(x: 0.82, y: 1.05),
                startRadius: 0,
                endRadius: 1100
            )
            RadialGradient(
                colors: [TVTheme.ink.opacity(0.03), .clear],
                center: UnitPoint(x: 0.50, y: 1.20),
                startRadius: 0,
                endRadius: 900
            )
        }
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private var stateContent: some View {
        switch account.state {
        case let .waiting(code, expires):
            waitingContent(code: code, expires: expires)
        case .requesting:
            requestingContent
        default:
            welcomeContent
        }
    }

    private func waitingContent(code: String, expires: Date) -> some View {
        let deepLink = Account.tvSignInDeepLink(for: code)

        return VStack(spacing: 36) {
            HStack(alignment: .center, spacing: 56) {
                ZStack {
                    RoundedRectangle(cornerRadius: 22, style: .continuous)
                        .fill(Color.white)
                        .frame(width: 296, height: 296)

                    if let qrImage = TVQRCodeRenderer.image(for: deepLink) {
                        Image(uiImage: qrImage)
                            .interpolation(.none)
                            .resizable()
                            .scaledToFit()
                            .frame(width: 252, height: 252)
                            .accessibilityLabel(L10n.Account.Auth.qrAria(code: code))
                    } else {
                        Image(systemName: "qrcode")
                            .font(.system(size: 110, weight: .regular))
                            .foregroundStyle(Color.black)
                    }
                }

                VStack(alignment: .leading, spacing: 16) {
                    Text(code)
                        .font(.system(size: 64, weight: .semibold, design: .monospaced))
                        .tracking(12)
                        .foregroundStyle(TVTheme.ink)
                        .lineLimit(1)
                        .minimumScaleFactor(0.80)
                        .environment(\.layoutDirection, .leftToRight)
                        .accessibilityLabel(code.map(String.init).joined(separator: " "))

                    TimelineView(.periodic(from: .now, by: 1.0)) { timeline in
                        let remaining = max(0, Int(expires.timeIntervalSince(timeline.date).rounded(.up)))
                        let minutes = remaining / 60
                        let seconds = remaining % 60
                        let countdown = String(format: "%d:%02d", minutes, seconds)
                        let untilTime = expires.formatted(
                            Date.FormatStyle(
                                date: .omitted,
                                time: .shortened,
                                locale: PolarL10n.shared.locale
                            )
                        )
                        Text(
                            PolarL10n.format(
                                "apple_player.tvCodeExpiresIn",
                                defaultValue: "Expires in %1$@ · valid until %2$@",
                                countdown,
                                untilTime
                            )
                        )
                        .font(.polar(19, weight: .regular, relativeTo: .callout).monospacedDigit())
                        .foregroundStyle(TVTheme.ink3)
                        .lineLimit(1)
                    }
                }
            }

            VStack(spacing: 12) {
                Button {
                    account.signIn()
                } label: {
                    Text(PolarL10n.string("apple_player.tvGetNewCode", defaultValue: "Get a New Code"))
                }
                .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 440, height: 56))
                .focused($focus, equals: .primary)
                .prefersDefaultFocus(true, in: signInScope)

                Button {
                    account.skip()
                } label: {
                    Text(PolarL10n.string("apple_player.notNow", defaultValue: "Not Now"))
                }
                .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 440, height: 56))
                .focused($focus, equals: .secondary)
            }
            .padding(.horizontal, 24)
            .focusSection()
        }
    }

    private var requestingContent: some View {
        VStack(spacing: 36) {
            ProgressView()
                .tint(TVTheme.ink)
                .scaleEffect(1.2)

            Button {
                account.skip()
            } label: {
                Text(PolarL10n.string("apple_player.notNow", defaultValue: "Not Now"))
            }
            .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 440, height: 56))
            .focused($focus, equals: .primary)
            .prefersDefaultFocus(true, in: signInScope)
            .padding(.horizontal, 24)
            .focusSection()
        }
    }

    private var welcomeContent: some View {
        VStack(spacing: 36) {
            if case let .signedOut(problem?) = account.state, !problem.isEmpty {
                Text(problem)
                    .font(.polar(21, weight: .semibold, relativeTo: .callout))
                    .foregroundStyle(PolarColors.danger)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 840)
            }

            VStack(spacing: 12) {
                if account.isConfigured {
                    Button {
                        account.signIn()
                    } label: {
                        Text(PolarL10n.string("apple_player.tvSignInWithCode", defaultValue: "Sign In with a Code"))
                    }
                    .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 440, height: 56))
                    .focused($focus, equals: .primary)
                    .prefersDefaultFocus(true, in: signInScope)

                    Button {
                        account.skip()
                    } label: {
                        Text(PolarL10n.string("apple_player.notNow", defaultValue: "Not Now"))
                    }
                    .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 440, height: 56))
                    .focused($focus, equals: .secondary)
                } else {
                    Button {
                        account.skip()
                    } label: {
                        Text(L10n.Account.continueAsGuest)
                    }
                    .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 440, height: 56))
                    .focused($focus, equals: .primary)
                    .prefersDefaultFocus(true, in: signInScope)
                }
            }
            .padding(.horizontal, 24)
            .focusSection()
        }
    }
}

// MARK: - Profile Switcher ("Who's Watching?")

private struct PinTarget: Identifiable {
    let profile: AccountProfile
    var id: String { profile.id }
}

private enum ProfileEditorMode: Identifiable {
    case create
    case edit(AccountProfile)

    var id: String {
        switch self {
        case .create: return "create"
        case let .edit(profile): return "edit:\(profile.id)"
        }
    }
}

/// Full-screen living-room profile picker:
/// - Pure `#000000` canvas + bottom-right avatar-tinted radial horizon glow (`0.65s` crossfade).
/// - Top-left `PolarFullLogo(height: 36)` and `Who's watching?` header.
/// - Vertical left avatar column (`124→168` expansion, docked at `y = 300`) with generous top mask
///   headroom (`y = 196..244`, `56pt` clear space above docked row) and full-screen `TVPanel` overlays.
struct ProfilesView: View {
    let profiles: [AccountProfile]

    private enum ProfileFocusTarget: Hashable {
        case avatar(String)
        case edit(String)
        case addProfile
    }

    @EnvironmentObject private var account: Account
    @EnvironmentObject private var router: TVRouter
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var pinTarget: PinTarget?
    @State private var editorMode: ProfileEditorMode?
    @State private var expandedRowID: String?
    @State private var scrolledRowID: String?
    @FocusState private var focusTarget: ProfileFocusTarget?
    @Namespace private var profilesScope

    private static let addRowID = "__add_profile__"
    private static let dockTopY: CGFloat = 300
    private static let avatarColumnCenterX: CGFloat = 272
    private static let expandedAvatarSize: CGFloat = 168
    private static let restingAvatarSize: CGFloat = 124

    private var displayedProfiles: [AccountProfile] {
        let live = account.latestProfiles
        return live.isEmpty ? profiles : live
    }

    private var canAddProfile: Bool {
        account.signedIn && displayedProfiles.count < 8
    }

    private var isRootChoosing: Bool {
        if case .choosing = account.state {
            return true
        }
        return false
    }

    private var isPanelOpen: Bool {
        pinTarget != nil || editorMode != nil
    }

    private var activeRowID: String? {
        switch focusTarget {
        case let .avatar(id), let .edit(id):
            return id
        case .addProfile:
            return Self.addRowID
        case nil:
            return expandedRowID ?? displayedProfiles.first?.id
        }
    }

    private var horizonTint: Color {
        if let rowID = activeRowID,
           let profile = displayedProfiles.first(where: { $0.id == rowID }) {
            return ProfileAvatarView.palette(for: profile.avatar).from
        }
        return TVTheme.ink
    }

    var body: some View {
        ZStack(alignment: .topLeading) {
            profileHorizonBackground

            ZStack(alignment: .topLeading) {
                if displayedProfiles.isEmpty && !canAddProfile {
                    VStack(spacing: 20) {
                        PolarFullLogo(height: 36, color: TVTheme.ink3)
                            .accessibilityHidden(true)

                        Text(L10n.Profile.profiles)
                            .font(.polar(32, weight: .bold, relativeTo: .title2))
                            .foregroundStyle(TVTheme.ink)

                        Text(
                            PolarL10n.string(
                                "apple_player.tvNoProfilesShort",
                                defaultValue: "No profiles on this account."
                            )
                        )
                        .font(TVTheme.panelSubFont)
                        .foregroundStyle(TVTheme.ink2)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    avatarColumnScroll
                }

                topLeftHeader
            }
            .tvPanelBackdrop(isPresented: isPanelOpen, reduceMotion: reduceMotion)

            if let target = pinTarget {
                TVPanel(onDismiss: {
                    let restoreID = target.profile.id
                    withAnimation(reduceMotion ? nil : TVTheme.panelOut) {
                        pinTarget = nil
                    }
                    focusTarget = .avatar(restoreID)
                }) {
                    ProfilePinPanel(
                        profile: target.profile,
                        onCancel: {
                            let restoreID = target.profile.id
                            withAnimation(reduceMotion ? nil : TVTheme.panelOut) {
                                pinTarget = nil
                            }
                            focusTarget = .avatar(restoreID)
                        },
                        onVerified: { verifiedPin in
                            withAnimation(reduceMotion ? nil : TVTheme.panelOut) {
                                pinTarget = nil
                            }
                            Task { await completeSelection(target.profile, pin: verifiedPin) }
                        }
                    )
                }
                .transition(TVPanel<EmptyView>.transition(reduceMotion: reduceMotion))
                .zIndex(20)
            }

            if let mode = editorMode {
                TVPanel(onDismiss: {
                    closeEditor(restoreProfileID: nil)
                }) {
                    TVProfileEditorPanel(
                        mode: mode,
                        canDelete: displayedProfiles.count > 1,
                        onCancel: {
                            closeEditor(restoreProfileID: nil)
                        },
                        onSaved: { savedID in
                            closeEditor(restoreProfileID: savedID)
                        },
                        onDeleted: {
                            closeEditor(restoreProfileID: displayedProfiles.first?.id)
                        }
                    )
                }
                .transition(TVPanel<EmptyView>.transition(reduceMotion: reduceMotion))
                .zIndex(25)
            }
        }
        .ignoresSafeArea()
        .toolbar(.hidden, for: .navigationBar)
        .focusScope(profilesScope)
        .onAppear {
            let initialID = account.activeProfile?.id ?? displayedProfiles.first?.id
            if expandedRowID == nil {
                expandedRowID = initialID
                scrolledRowID = initialID
            }
            if focusTarget == nil {
                if let initialID {
                    focusTarget = .avatar(initialID)
                } else if canAddProfile {
                    expandedRowID = Self.addRowID
                    scrolledRowID = Self.addRowID
                    focusTarget = .addProfile
                }
            }
            if account.signedIn {
                Task { await account.refreshProfilesSilently() }
            }
        }
        .onChange(of: displayedProfiles.map(\.id)) { _, ids in
            if expandedRowID == nil, let first = ids.first {
                expandedRowID = first
                scrolledRowID = first
                if focusTarget == nil {
                    focusTarget = .avatar(first)
                }
            }
        }
        .onChange(of: focusTarget) { _, next in
            let rowID: String?
            switch next {
            case let .avatar(id), let .edit(id):
                rowID = id
            case .addProfile:
                rowID = Self.addRowID
            case nil:
                rowID = nil
            }
            guard let rowID else { return }
            if reduceMotion {
                expandedRowID = rowID
                scrolledRowID = rowID
            } else {
                withAnimation(TVTheme.expand) {
                    expandedRowID = rowID
                    scrolledRowID = rowID
                }
            }
        }
        .onExitCommand(perform: exitCommandHandler)
    }

    private var profileHorizonBackground: some View {
        ZStack {
            TVTheme.canvas

            RadialGradient(
                colors: [horizonTint.opacity(0.28), .clear],
                center: UnitPoint(x: 0.82, y: 1.05),
                startRadius: 0,
                endRadius: 1100
            )

            RadialGradient(
                colors: [TVTheme.ink.opacity(0.04), .clear],
                center: UnitPoint(x: 0.50, y: 1.20),
                startRadius: 0,
                endRadius: 900
            )
        }
        .animation(reduceMotion ? nil : TVTheme.ambientAnimation, value: activeRowID)
        .ignoresSafeArea()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var topLeftHeader: some View {
        VStack(alignment: .leading, spacing: 0) {
            PolarFullLogo(height: 36, color: TVTheme.ink)
                .padding(.top, 52)
                .accessibilityHidden(true)

            Text(L10n.Profile.whoIsWatching)
                .font(.polar(26, weight: .semibold, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink2)
                .padding(.top, 42)
                .accessibilityAddTraits(.isHeader)

            if let notice = account.notice, !notice.isEmpty {
                Text(notice)
                    .font(.polar(19, weight: .medium, relativeTo: .callout))
                    .foregroundStyle(PolarColors.warning)
                    .lineLimit(1)
                    .frame(maxWidth: 720, alignment: .leading)
                    .padding(.top, 8)
            }
        }
        .padding(.leading, TVTheme.inset)
        .allowsHitTesting(false)
    }

    private var avatarColumnScroll: some View {
        // Avatar column center is x = 272; expanded avatar width = 168 => leading edge at x = 188.
        let leadingSlotWidth = Self.avatarColumnCenterX - (Self.expandedAvatarSize / 2)

        return ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 26) {
                ForEach(displayedProfiles, id: \.id) { profile in
                    profileRow(profile: profile, leadingSlotWidth: leadingSlotWidth)
                        .id(profile.id)
                }

                if canAddProfile {
                    addProfileRow(leadingSlotWidth: leadingSlotWidth)
                        .id(Self.addRowID)
                }
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 18)
            .scrollTargetLayout()
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .contentMargins(.top, Self.dockTopY - 18, for: .scrollContent)
        .contentMargins(.bottom, 620, for: .scrollContent)
        .scrollPosition(id: $scrolledRowID, anchor: .top)
        .scrollClipDisabled()
        .mask {
            VStack(spacing: 0) {
                Color.clear.frame(height: 196)
                LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                    .frame(height: 48)
                Color.black
            }
        }
        .focusSection()
    }

    private func profileRow(profile: AccountProfile, leadingSlotWidth: CGFloat) -> some View {
        let isRowExpanded = expandedRowID == profile.id
        let isAvatarFocused = focusTarget == .avatar(profile.id)
        let isEditFocused = focusTarget == .edit(profile.id)
        let avatarSize: CGFloat = (isRowExpanded && !reduceMotion)
            ? Self.expandedAvatarSize
            : Self.restingAvatarSize
        let cornerRadius: CGFloat = (isRowExpanded && !reduceMotion) ? 20 : 16
        let isPreferred = (account.activeProfile?.id ?? displayedProfiles.first?.id) == profile.id

        return HStack(alignment: .center, spacing: 0) {
            HStack {
                Spacer(minLength: 0)
                if account.signedIn && isRowExpanded {
                    Button {
                        withAnimation(reduceMotion ? nil : TVTheme.panelIn) {
                            editorMode = .edit(profile)
                        }
                    } label: {
                        Image(systemName: "pencil")
                            .font(.system(size: 22, weight: .semibold))
                            .foregroundStyle(isEditFocused ? TVTheme.focusInk : TVTheme.ink3)
                            .frame(width: 52, height: 52)
                            .background(Circle().fill(isEditFocused ? TVTheme.focusFill : .clear))
                    }
                    .buttonStyle(TVProfileIconButtonStyle())
                    .focused($focusTarget, equals: .edit(profile.id))
                    .accessibilityLabel(L10n.Profile.editNamed(name: profile.name))
                    .transition(.opacity)
                } else {
                    Color.clear.frame(width: 52, height: 52)
                }
            }
            .padding(.trailing, 24)
            .frame(width: max(60, leadingSlotWidth - 18))

            VStack(spacing: 8) {
                Button {
                    handleSelect(profile)
                } label: {
                    ProfileAvatarView(
                        avatarID: profile.avatar,
                        name: profile.name,
                        size: avatarSize,
                        showBorder: false,
                        cornerRadius: cornerRadius
                    )
                    .opacity(isRowExpanded ? 1.0 : 0.85)
                    .tvFocusRing(isAvatarFocused, cornerRadius: cornerRadius)
                }
                .buttonStyle(TVArtworkButtonStyle(cornerRadius: cornerRadius, lift: 1.0, showRing: false))
                .disabled(account.busy)
                .focused($focusTarget, equals: .avatar(profile.id))
                .prefersDefaultFocus(isPreferred, in: profilesScope)
                .accessibilityLabel(
                    profile.hasPin
                        ? "\(profile.name), \(L10n.Profile.locked)"
                        : profile.name
                )

                if profile.hasPin {
                    Image(systemName: "lock.fill")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(TVTheme.ink3)
                        .accessibilityHidden(true)
                }
            }
            .frame(width: Self.expandedAvatarSize)

            VStack(alignment: .leading, spacing: 6) {
                Text(profile.name)
                    .font(.polar(36, weight: .bold, relativeTo: .largeTitle))
                    .foregroundStyle(TVTheme.ink)
                    .lineLimit(1)

                if account.busy && isRowExpanded {
                    Text(L10n.Common.loading)
                        .font(.polar(19, weight: .regular, relativeTo: .callout))
                        .foregroundStyle(TVTheme.ink3)
                } else if let limit = profile.viewingLimit {
                    Text(
                        limit == 10 && profile.hideUnrated
                            ? PolarL10n.string("apple_player.tvKidsRating10Plus", defaultValue: "Kids · 10+")
                            : PolarL10n.format("apple_player.tvAgesPlus", defaultValue: "Ages %1$lld+", Int64(limit))
                    )
                    .font(.polar(19, weight: .regular, relativeTo: .callout))
                    .foregroundStyle(TVTheme.ink3)
                }
            }
            .padding(.leading, 30)
            .opacity(isRowExpanded ? 1.0 : 0.0)
            .animation(reduceMotion ? nil : TVTheme.focus, value: isRowExpanded)
            .allowsHitTesting(false)

            Spacer(minLength: 0)
        }
        .animation(reduceMotion ? nil : TVTheme.expand, value: isRowExpanded)
    }

    private func addProfileRow(leadingSlotWidth: CGFloat) -> some View {
        let isFocused = focusTarget == .addProfile
        let isExpanded = expandedRowID == Self.addRowID
        let tileSize: CGFloat = (isExpanded && !reduceMotion) ? Self.expandedAvatarSize : Self.restingAvatarSize
        let cornerRadius: CGFloat = (isExpanded && !reduceMotion) ? 20 : 16

        return HStack(alignment: .center, spacing: 0) {
            Color.clear
                .frame(width: max(60, leadingSlotWidth - 18), height: 1)

            Button {
                withAnimation(reduceMotion ? nil : TVTheme.panelIn) {
                    editorMode = .create
                }
            } label: {
                ZStack {
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .fill(TVTheme.fillRest)
                    Image(systemName: "plus")
                        .font(.system(size: 40, weight: .regular))
                        .foregroundStyle(isFocused ? TVTheme.ink : TVTheme.ink3)
                }
                .frame(width: tileSize, height: tileSize)
                .tvFocusRing(isFocused, cornerRadius: cornerRadius)
            }
            .buttonStyle(TVArtworkButtonStyle(cornerRadius: cornerRadius, lift: 1.0, showRing: false))
            .disabled(account.busy)
            .focused($focusTarget, equals: .addProfile)
            .frame(width: Self.expandedAvatarSize)
            .accessibilityLabel(L10n.Profile.addProfile)

            Text(L10n.Profile.addProfile)
                .font(.polar(36, weight: .bold, relativeTo: .largeTitle))
                .foregroundStyle(TVTheme.ink2)
                .lineLimit(1)
                .padding(.leading, 30)
                .opacity(isExpanded ? 1.0 : 0.0)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isExpanded)
                .allowsHitTesting(false)

            Spacer(minLength: 0)
        }
        .animation(reduceMotion ? nil : TVTheme.expand, value: isExpanded)
    }

    private var exitCommandHandler: (() -> Void)? {
        if isPanelOpen {
            return nil
        }
        if account.canCancelProfileChoice {
            return { account.cancelProfileChoice() }
        }
        if !isRootChoosing {
            return { dismiss() }
        }
        return nil
    }

    private func handleSelect(_ profile: AccountProfile) {
        guard !account.busy else { return }
        if profile.hasPin {
            withAnimation(reduceMotion ? nil : TVTheme.panelIn) {
                pinTarget = PinTarget(profile: profile)
            }
        } else {
            Task { await completeSelection(profile, pin: nil) }
        }
    }

    private func completeSelection(_ profile: AccountProfile, pin: String?) async {
        let wasPushed = !isRootChoosing
        await account.choose(profile, pin: pin)
        if wasPushed, account.activeProfile?.id == profile.id {
            router.popToRoot()
        }
    }

    private func closeEditor(restoreProfileID: String?) {
        withAnimation(reduceMotion ? nil : TVTheme.panelOut) {
            editorMode = nil
        }
        if let restoreProfileID {
            expandedRowID = restoreProfileID
            scrolledRowID = restoreProfileID
            focusTarget = .avatar(restoreProfileID)
        } else if let current = expandedRowID, current != Self.addRowID {
            focusTarget = .avatar(current)
        } else if let first = displayedProfiles.first?.id {
            focusTarget = .avatar(first)
        } else if canAddProfile {
            focusTarget = .addProfile
        }
    }
}

private struct TVProfileIconButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .scaleEffect(configuration.isPressed ? 0.94 : 1.0)
            .focusEffectDisabled()
    }
}

// MARK: - Profile PIN Entry Panel

private struct ProfilePinPanel: View {
    let profile: AccountProfile
    let onCancel: () -> Void
    let onVerified: (String) -> Void

    @EnvironmentObject private var account: Account
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @State private var digits = ""
    @State private var verifying = false
    @State private var errorMessage: String?
    @State private var verifyTask: Task<Void, Never>?
    @FocusState private var focusedKey: String?
    @Namespace private var pinScope

    private let rows: [[String]] = [
        ["1", "2", "3"],
        ["4", "5", "6"],
        ["7", "8", "9"],
        ["cancel", "0", "delete"],
    ]

    var body: some View {
        VStack(spacing: 24) {
            ProfileAvatarView(
                avatarID: profile.avatar,
                name: profile.name,
                size: 88,
                showBorder: false,
                cornerRadius: 18
            )

            Text(L10n.Profile.Pin.enter(name: profile.name))
                .font(.polar(34, weight: .bold, relativeTo: .title2))
                .foregroundStyle(TVTheme.ink)
                .multilineTextAlignment(.center)

            HStack(spacing: 26) {
                ForEach(0..<4, id: \.self) { index in
                    let filled = index < digits.count
                    Circle()
                        .fill(filled ? TVTheme.ink : Color.white.opacity(0.18))
                        .frame(width: 20, height: 20)
                        .scaleEffect(filled && !reduceMotion ? 1.12 : 1.0)
                        .animation(reduceMotion ? nil : TVTheme.focus, value: filled)
                }
            }
            .padding(.vertical, 8)
            .environment(\.layoutDirection, .leftToRight)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(
                PolarL10n.format(
                    "apple_player.tvPinDigitsEntered",
                    defaultValue: "%1$lld of 4 digits entered",
                    Int64(digits.count)
                )
            )

            Group {
                if verifying {
                    ProgressView()
                        .tint(TVTheme.ink)
                } else if let errorMessage {
                    Text(errorMessage)
                        .font(.polar(20, weight: .semibold, relativeTo: .callout))
                        .foregroundStyle(PolarColors.danger)
                } else {
                    Text(" ")
                        .font(.polar(20, weight: .regular, relativeTo: .callout))
                }
            }
            .frame(height: 28)

            VStack(spacing: 12) {
                ForEach(rows, id: \.self) { row in
                    HStack(spacing: 12) {
                        ForEach(row, id: \.self) { key in
                            keypadButton(for: key)
                                .focused($focusedKey, equals: key)
                                .prefersDefaultFocus(key == "1", in: pinScope)
                        }
                    }
                }
            }
            .padding(18)
            .environment(\.layoutDirection, .leftToRight)
            .disabled(verifying || account.busy)
            .focusSection()
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .focusScope(pinScope)
        .onAppear {
            focusedKey = "1"
        }
        .onDisappear {
            verifyTask?.cancel()
        }
    }

    @ViewBuilder
    private func keypadButton(for key: String) -> some View {
        if key == "cancel" {
            Button(action: onCancel) {
                Text(L10n.Common.cancel)
                    .font(.polar(21, weight: .semibold, relativeTo: .headline))
            }
            .buttonStyle(TVKeyButtonStyle(cornerRadius: 14))
            .frame(width: 136, height: 64)
        } else if key == "delete" {
            Button {
                if !digits.isEmpty {
                    digits.removeLast()
                    errorMessage = nil
                }
            } label: {
                Image(systemName: "delete.left")
                    .font(.system(size: 22, weight: .semibold))
            }
            .buttonStyle(TVKeyButtonStyle(cornerRadius: 14))
            .frame(width: 136, height: 64)
            .disabled(digits.isEmpty)
            .opacity(digits.isEmpty ? 0.45 : 1.0)
            .accessibilityLabel(
                PolarL10n.string("apple_player.a11yDeleteDigit", defaultValue: "Delete Digit")
            )
        } else {
            Button {
                appendDigit(key)
            } label: {
                Text(key)
                    .font(.polar(28, weight: .bold, relativeTo: .title3).monospacedDigit())
            }
            .buttonStyle(TVKeyButtonStyle(cornerRadius: 14))
            .frame(width: 136, height: 64)
        }
    }

    private func appendDigit(_ digit: String) {
        guard digits.count < 4, !verifying else { return }
        errorMessage = nil
        digits.append(digit)
        guard digits.count == 4 else { return }
        let candidate = digits
        verifying = true
        verifyTask?.cancel()
        verifyTask = Task {
            let valid = await account.verifyProfilePin(profileId: profile.id, pin: candidate)
            guard !Task.isCancelled else { return }
            if valid {
                onVerified(candidate)
            } else {
                errorMessage = PolarL10n.string(
                    "apple_player.tvIncorrectPinTryAgain",
                    defaultValue: "Incorrect PIN. Try again."
                )
                digits = ""
                verifying = false
            }
        }
    }
}

// MARK: - Add / Edit Profile Panel

private struct TVProfileEditorPanel: View {
    let mode: ProfileEditorMode
    let canDelete: Bool
    let onCancel: () -> Void
    let onSaved: (String) -> Void
    let onDeleted: () -> Void

    @EnvironmentObject private var account: Account

    @State private var name: String
    @State private var selectedAvatarID: String
    @State private var saving = false
    @State private var armedDelete = false
    @State private var errorMessage: String?
    @FocusState private var deleteFocused: Bool
    @Namespace private var editorScope

    private let options: [AvatarOption] = avatarOptions()

    init(
        mode: ProfileEditorMode,
        canDelete: Bool,
        onCancel: @escaping () -> Void,
        onSaved: @escaping (String) -> Void,
        onDeleted: @escaping () -> Void
    ) {
        self.mode = mode
        self.canDelete = canDelete
        self.onCancel = onCancel
        self.onSaved = onSaved
        self.onDeleted = onDeleted
        switch mode {
        case .create:
            _name = State(initialValue: "")
            _selectedAvatarID = State(initialValue: "aurora")
        case let .edit(profile):
            _name = State(initialValue: profile.name)
            _selectedAvatarID = State(initialValue: ProfileAvatarView.resolveAvatarID(profile.avatar))
        }
    }

    private var headingTitle: String {
        switch mode {
        case .create: return L10n.Profile.addProfile
        case .edit: return L10n.Profile.editProfile
        }
    }

    private var trimmedName: String {
        name.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            TVPanelHeader(title: headingTitle)

            HStack(alignment: .top, spacing: 56) {
                VStack(alignment: .leading, spacing: 18) {
                    HStack(spacing: 18) {
                        ProfileAvatarView(
                            avatarID: selectedAvatarID,
                            name: trimmedName.isEmpty ? L10n.Profile.newProfile : trimmedName,
                            size: 76,
                            showBorder: false,
                            cornerRadius: 16
                        )

                        TVSearchField(
                            text: $name,
                            placeholder: L10n.Profile.nameLabel,
                            onSubmit: save
                        )
                    }

                    TVKeyboard(
                        text: $name,
                        maxLength: 32,
                        allowCaps: true,
                        onSubmit: save
                    )

                    if let errorMessage {
                        Text(errorMessage)
                            .font(.polar(20, weight: .semibold, relativeTo: .callout))
                            .foregroundStyle(PolarColors.danger)
                    }

                    VStack(alignment: .leading, spacing: 10) {
                        Button(action: save) {
                            Text(saving ? L10n.Common.loading : L10n.Common.save)
                        }
                        .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 360, height: 54, anchor: .leading))
                        .disabled(saving || trimmedName.isEmpty)

                        if case let .edit(profile) = mode, canDelete {
                            Button {
                                if armedDelete {
                                    deleteProfile(profile)
                                } else {
                                    armedDelete = true
                                }
                            } label: {
                                Text(
                                    armedDelete
                                        ? PolarL10n.format(
                                            "apple_player.tvConfirmDeleteProfile",
                                            defaultValue: "Confirm delete %1$@?",
                                            profile.name
                                        )
                                        : L10n.Profile.deleteProfile
                                )
                                .foregroundStyle(deleteFocused ? TVTheme.focusInk : PolarColors.danger)
                            }
                            .buttonStyle(TVRowButtonStyle(cornerRadius: 16, horizontalPadding: 20, verticalPadding: 12, minHeight: 54))
                            .focused($deleteFocused)
                            .onChange(of: deleteFocused) { _, focused in
                                if !focused { armedDelete = false }
                            }
                            .disabled(saving)
                        }
                    }
                    .padding(.top, 6)
                }
                .frame(width: 520)
                .padding(.vertical, 8)
                .focusSection()

                VStack(alignment: .leading, spacing: 14) {
                    Text(L10n.Profile.chooseIcon.uppercased())
                        .font(TVTheme.eyebrowFont)
                        .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
                        .foregroundStyle(TVTheme.ink3)
                        .padding(.leading, 22)

                    ScrollView(.vertical, showsIndicators: false) {
                        let cols = Array(repeating: GridItem(.fixed(104), spacing: 22), count: 6)
                        LazyVGrid(columns: cols, alignment: .leading, spacing: 22) {
                            ForEach(options, id: \.id) { option in
                                let isSelected = selectedAvatarID == option.id
                                Button {
                                    selectedAvatarID = option.id
                                } label: {
                                    ProfileAvatarView(
                                        avatarID: option.id,
                                        name: trimmedName.isEmpty ? option.id : trimmedName,
                                        size: 104,
                                        showBorder: false,
                                        cornerRadius: 18
                                    )
                                    .opacity(isSelected ? 1.0 : 0.78)
                                }
                                .buttonStyle(TVArtworkButtonStyle(cornerRadius: 18, lift: 1.08, showRing: true))
                                .accessibilityAddTraits(isSelected ? .isSelected : [])
                            }
                        }
                        .padding(.horizontal, 22)
                        .padding(.vertical, 20)
                    }
                    .contentMargins(.bottom, 48, for: .scrollContent)
                    .scrollClipDisabled()
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .focusSection()
            }
            .padding(.horizontal, TVTheme.inset)
            .padding(.bottom, 56)
        }
        .focusScope(editorScope)
    }

    private func save() {
        guard !saving else { return }
        let cleaned = trimmedName
        guard !cleaned.isEmpty else {
            errorMessage = L10n.Profile.nameRequired
            return
        }
        saving = true
        errorMessage = nil
        Task {
            defer { saving = false }
            do {
                switch mode {
                case .create:
                    let created = try await account.createProfile(name: cleaned, avatar: selectedAvatarID)
                    onSaved(created.id)
                case let .edit(profile):
                    let updated = try await account.updateProfile(
                        profileId: profile.id,
                        name: cleaned,
                        avatar: selectedAvatarID
                    )
                    onSaved(updated.id)
                }
            } catch {
                errorMessage = Account.describe(error)
            }
        }
    }

    private func deleteProfile(_ profile: AccountProfile) {
        guard !saving else { return }
        saving = true
        errorMessage = nil
        Task {
            defer { saving = false }
            do {
                try await account.deleteProfile(profileId: profile.id)
                onDeleted()
            } catch {
                armedDelete = false
                errorMessage = Account.describe(error)
            }
        }
    }
}

// MARK: - 2-Column Borderless Settings

private enum TVSettingsCategory: String, CaseIterable, Identifiable, Hashable, Sendable {
    case account
    case playback
    case subtitles
    case language
    case ratings
    case watchParty
    case addons
    case licences

    var id: String { rawValue }

    var title: String {
        switch self {
        case .account:
            return L10n.Settings.Section.account
        case .playback:
            return L10n.Settings.Section.playback
        case .subtitles:
            return L10n.Profile.audioSubtitlesTitle
        case .language:
            return L10n.Settings.DisplayLanguage.title
        case .ratings:
            return PolarL10n.string("apple_player.tvRatingsAndBrowsing", defaultValue: "Ratings & Browsing")
        case .watchParty:
            return PolarL10n.string("apple_player.tvWatchPartyTitle", defaultValue: "Watch Party")
        case .addons:
            return L10n.Settings.Section.addons
        case .licences:
            return PolarL10n.string("apple_player.tvLicencesAndAbout", defaultValue: "Licences & About")
        }
    }

    var icon: String {
        switch self {
        case .account: return "person.crop.circle"
        case .playback: return "play.circle"
        case .subtitles: return "captions.bubble"
        case .language: return "globe"
        case .ratings: return "star"
        case .watchParty: return "person.2"
        case .addons: return "puzzlepiece.extension"
        case .licences: return "doc.text"
        }
    }
}

/// 2-column living-room Settings screen:
/// Clean dark cinema canvas, left borderless fill-swap category sidebar (`~392pt` visual width)
/// paired with a live borderless right detail pane. Zero outer glass boxes, zero stroke outlines,
/// zero verbose helper captions or floating help bar.
struct AccountView: View {
    @EnvironmentObject private var account: Account
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var router: TVRouter
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private enum SidebarFocus: Hashable {
        case profile
        case category(TVSettingsCategory)
    }

    private enum DetailFocusTarget: Hashable {
        case primary(TVSettingsCategory)
        case secondary
    }

    @State private var selectedCategory: TVSettingsCategory = .account

    @State private var confirmingSignOut = false
    @State private var showingUnlockPanel = false
    @State private var passphrase = ""
    @State private var unlockError: String?
    @State private var unlocking = false

    @State private var addingAddon = false
    @State private var addonURL = ""
    @State private var installingAddon = false
    @State private var addonError: String?
    @State private var armedRemoveAddonURL: String?

    @FocusState private var sidebarFocus: SidebarFocus?
    @FocusState private var detailDefaultFocus: DetailFocusTarget?
    @Namespace private var settingsScope

    private static let paneInnerPadding: CGFloat = 20
    private static let sidebarContentWidth: CGFloat = 392

    private static let trackLanguageCodes = [
        "en", "es", "fr", "de", "it", "pt", "pt-BR", "nl", "pl", "ru", "tr", "ar", "hi", "ja", "ko", "zh",
    ]

    private static let metadataLocales = [
        "en-US", "en-GB", "es-ES", "es-MX", "fr-FR", "de-DE", "it-IT", "pt-BR", "pt-PT",
        "nl-NL", "pl-PL", "ru-RU", "tr-TR", "ar-SA", "hi-IN", "ja-JP", "ko-KR", "zh-CN", "zh-TW",
    ]

    private var activeProfile: AccountProfile? {
        account.activeProfile
    }

    private var activeProfileTitle: String {
        if let profile = activeProfile {
            return profile.name
        }
        return account.signedIn ? L10n.Settings.Section.account : L10n.Account.guestMode
    }

    private var activeProfileSubtitle: String {
        if let email = account.accountEmail, !email.isEmpty {
            return email
        }
        if case .unavailable = account.state {
            return PolarL10n.string("apple_player.tvLocalMode", defaultValue: "Local mode")
        }
        if !account.isConfigured {
            return PolarL10n.string("apple_player.tvLocalMode", defaultValue: "Local mode")
        }
        return account.signedIn
            ? PolarL10n.string("apple_player.tvSignedIn", defaultValue: "Signed in")
            : L10n.Account.notSignedIn
    }

    private var systemDefaultLanguageLabel: String {
        let resolved = PolarL10n.resolveCode(for: "")
        let name = PolarInterfaceLanguage.language(for: resolved)?.nativeName ?? "English"
        return L10n.Settings.DisplayLanguage.systemDefaultWithName(language: name)
    }

    private var appVersionText: String {
        let info = Bundle.main.infoDictionary ?? [:]
        let version = (info["CFBundleShortVersionString"] as? String) ?? "1.0"
        let build = (info["CFBundleVersion"] as? String) ?? "1"
        return "\(version) (\(build))"
    }

    // MARK: - Body

    var body: some View {
        ZStack {
            TVAmbientBackground(tint: library.ambientTint, washOpacity: 0.08)

            VStack(alignment: .leading, spacing: 0) {
                topHeader

                HStack(alignment: .top, spacing: 16) {
                    leftSidebar
                        .frame(width: Self.sidebarContentWidth + (Self.paneInnerPadding * 2))
                        .focusSection()

                    rightDetailPane
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .focusSection()
                }
                .padding(.horizontal, max(0, TVTheme.inset - Self.paneInnerPadding))
                .padding(.top, 12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }
            .tvPanelBackdrop(isPresented: showingUnlockPanel, reduceMotion: reduceMotion)

            if showingUnlockPanel {
                TVPanel(onDismiss: {
                    closeUnlockPanel()
                }) {
                    passphraseUnlockPanel
                }
                .transition(TVPanel<EmptyView>.transition(reduceMotion: reduceMotion))
                .zIndex(20)
            }
        }
        .ignoresSafeArea()
        .toolbar(.hidden, for: .navigationBar)
        .focusScope(settingsScope)
        .onAppear {
            account.refreshSecretsStatus()
            library.refreshSettings()
            if sidebarFocus == nil && detailDefaultFocus == nil {
                sidebarFocus = .category(selectedCategory)
            }
        }
        .onChange(of: sidebarFocus) { _, next in
            guard case let .category(category) = next else { return }
            selectCategory(category)
        }
        .onExitCommand(perform: exitCommandHandler)
    }

    private var exitCommandHandler: (() -> Void)? {
        if showingUnlockPanel {
            return nil
        }
        if sidebarFocus == nil {
            if selectedCategory == .addons && addingAddon {
                return {
                    addingAddon = false
                    addonError = nil
                    detailDefaultFocus = .primary(.addons)
                }
            }
            return {
                sidebarFocus = .category(selectedCategory)
            }
        }
        return {
            dismiss()
        }
    }

    // MARK: - Top Header

    private var topHeader: some View {
        HStack(alignment: .center, spacing: 16) {
            PolarFullLogo(height: 24, color: TVTheme.ink.opacity(0.90))
                .accessibilityHidden(true)

            Rectangle()
                .fill(Color.white.opacity(0.18))
                .frame(width: 1, height: 22)
                .accessibilityHidden(true)

            Text(L10n.Settings.title)
                .font(.polar(26, weight: .bold, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)

            Text("·")
                .font(.polar(24, weight: .medium, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink3)
                .accessibilityHidden(true)

            Text(selectedCategory.title)
                .font(.polar(24, weight: .medium, relativeTo: .title3))
                .foregroundStyle(TVTheme.ink2)
                .lineLimit(1)

            Spacer(minLength: 0)
        }
        .padding(.horizontal, TVTheme.inset)
        .padding(.top, 52)
        .padding(.bottom, 12)
    }

    // MARK: - Left Category Sidebar

    private var leftSidebar: some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 6) {
                TVSettingsSidebarProfileRow(
                    avatarID: activeProfile?.avatar ?? "guest",
                    title: activeProfileTitle,
                    subtitle: activeProfileSubtitle,
                    isFocused: sidebarFocus == .profile
                ) {
                    if account.signedIn {
                        router.openProfiles()
                    } else if account.isConfigured {
                        account.showSignIn()
                    } else {
                        selectCategory(.account)
                    }
                }
                .focused($sidebarFocus, equals: .profile)
                .padding(.bottom, 14)

                ForEach(TVSettingsCategory.allCases) { category in
                    TVSettingsSidebarRow(
                        icon: category.icon,
                        title: category.title,
                        isSelected: selectedCategory == category,
                        isFocused: sidebarFocus == .category(category)
                    ) {
                        selectCategory(category)
                        detailDefaultFocus = .primary(category)
                    }
                    .focused($sidebarFocus, equals: .category(category))
                    .prefersDefaultFocus(category == selectedCategory, in: settingsScope)
                }
            }
            .padding(.horizontal, Self.paneInnerPadding)
            .padding(.top, Self.paneInnerPadding)
        }
        .contentMargins(.bottom, 64, for: .scrollContent)
        .scrollClipDisabled()
        .mask(verticalPaneFadeMask)
    }

    // MARK: - Right Live Detail Pane

    private var rightDetailPane: some View {
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 6) {
                Text(selectedCategory.title)
                    .font(.polar(34, weight: .bold, relativeTo: .title2))
                    .tracking(-0.68)
                    .foregroundStyle(TVTheme.ink)
                    .padding(.leading, 24)
                    .padding(.bottom, 14)
                    .accessibilityAddTraits(.isHeader)

                switch selectedCategory {
                case .account:
                    accountCategoryRows
                case .playback:
                    playbackCategoryRows
                case .subtitles:
                    subtitlesCategoryRows
                case .language:
                    languageCategoryRows
                case .ratings:
                    ratingsCategoryRows
                case .watchParty:
                    watchPartyCategoryRows
                case .addons:
                    addonsCategoryRows
                case .licences:
                    licencesCategoryRows
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, Self.paneInnerPadding)
            .padding(.top, Self.paneInnerPadding)
        }
        .id(selectedCategory)
        .contentMargins(.bottom, 72, for: .scrollContent)
        .scrollClipDisabled()
        .mask(verticalPaneFadeMask)
    }

    private var verticalPaneFadeMask: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                .frame(height: 18)
            Color.black
            LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                .frame(height: 24)
        }
    }

    private func selectCategory(_ category: TVSettingsCategory) {
        guard selectedCategory != category else { return }
        confirmingSignOut = false
        addingAddon = false
        armedRemoveAddonURL = nil
        addonError = nil
        if reduceMotion {
            selectedCategory = category
        } else {
            withAnimation(TVTheme.focus) {
                selectedCategory = category
            }
        }
    }

    private func returnFocusToSidebar() {
        sidebarFocus = .category(selectedCategory)
    }

    // MARK: - Category 1: Account

    @ViewBuilder
    private var accountCategoryRows: some View {
        if let problem = library.storageProblem, !problem.isEmpty {
            Text(problem)
                .font(.polar(19, weight: .medium, relativeTo: .callout))
                .foregroundStyle(PolarColors.warning)
                .padding(.horizontal, 24)
                .padding(.bottom, 10)
        }

        if let notice = account.notice, !notice.isEmpty {
            Text(notice)
                .font(.polar(19, weight: .medium, relativeTo: .callout))
                .foregroundStyle(PolarColors.warning)
                .padding(.horizontal, 24)
                .padding(.bottom, 10)
        }

        switch account.state {
        case .unavailable:
            TVSettingsPlainInfoRow(
                title: PolarL10n.string("apple_player.tvAccountServer", defaultValue: "Account Server"),
                value: PolarL10n.string("apple_player.tvNotConfigured", defaultValue: "Not Configured")
            )
            TVSettingsPlainInfoRow(
                title: PolarL10n.string("apple_player.tvModeLabel", defaultValue: "Mode"),
                value: PolarL10n.string("apple_player.tvLocalMode", defaultValue: "Local mode")
            )

        case let .watching(profile?):
            TVSettingsPlainInfoRow(
                title: L10n.Account.email,
                value: account.accountEmail ?? PolarL10n.string("apple_player.tvSignedIn", defaultValue: "Signed in")
            )
            TVSettingsPlainInfoRow(
                title: L10n.Profile.label,
                value: profile.name
            )
            TVSettingsPlainInfoRow(
                title: PolarL10n.string("apple_player.tvLastSynced", defaultValue: "Last Synced"),
                value: formattedLastSynced
            )
            TVSettingsPlainInfoRow(
                title: PolarL10n.string("apple_player.tvSecretsSync", defaultValue: "Keys & Add-ons Sync"),
                value: secretsModeLabel
            )

            TVSettingsSectionEyebrow(title: PolarL10n.string("apple_player.tvActionsSection", defaultValue: "Actions"))

            if account.secretsLocked {
                TVSettingsNavigationRow(
                    title: PolarL10n.string("apple_player.tvUnlockSyncPassphrase", defaultValue: "Unlock Sync Passphrase"),
                    showsChevron: true,
                    accentColor: PolarColors.warning,
                    disabled: account.busy || account.syncing
                ) {
                    passphrase = ""
                    unlockError = nil
                    withAnimation(reduceMotion ? nil : TVTheme.panelIn) {
                        showingUnlockPanel = true
                    }
                }
                .focused($detailDefaultFocus, equals: .primary(.account))
            }

            TVSettingsNavigationRow(
                title: account.syncing
                    ? PolarL10n.string("apple_player.tvSyncing", defaultValue: "Syncing…")
                    : L10n.Account.syncNow,
                showsChevron: false,
                disabled: account.syncing || account.busy
            ) {
                Task { await account.syncNow() }
            }
            .focused($detailDefaultFocus, equals: account.secretsLocked ? .secondary : .primary(.account))

            TVSettingsNavigationRow(
                title: L10n.Profile.switchProfile,
                showsChevron: true,
                disabled: account.busy
            ) {
                router.openProfiles()
            }

            TVSettingsSectionEyebrow(title: L10n.Account.signOut)

            TVSettingsNavigationRow(
                title: confirmingSignOut
                    ? PolarL10n.string("apple_player.tvConfirmSignOut", defaultValue: "Confirm Sign Out")
                    : PolarL10n.string("apple_player.tvSignOutThisDevice", defaultValue: "Sign Out of This Apple TV"),
                showsChevron: false,
                accentColor: PolarColors.danger,
                disabled: account.busy,
                onBlur: {
                    confirmingSignOut = false
                }
            ) {
                if confirmingSignOut {
                    confirmingSignOut = false
                    Task { await account.signOut() }
                } else {
                    confirmingSignOut = true
                }
            }

        default:
            if account.signedIn {
                if let email = account.accountEmail, !email.isEmpty {
                    TVSettingsPlainInfoRow(
                        title: L10n.Account.email,
                        value: email
                    )
                }

                TVSettingsNavigationRow(
                    title: L10n.Profile.switchProfile,
                    showsChevron: true,
                    disabled: account.busy
                ) {
                    router.openProfiles()
                }
                .focused($detailDefaultFocus, equals: .primary(.account))

                TVSettingsNavigationRow(
                    title: confirmingSignOut
                        ? PolarL10n.string("apple_player.tvConfirmSignOut", defaultValue: "Confirm Sign Out")
                        : PolarL10n.string("apple_player.tvSignOutThisDevice", defaultValue: "Sign Out of This Apple TV"),
                    showsChevron: false,
                    accentColor: PolarColors.danger,
                    disabled: account.busy,
                    onBlur: {
                        confirmingSignOut = false
                    }
                ) {
                    if confirmingSignOut {
                        confirmingSignOut = false
                        Task { await account.signOut() }
                    } else {
                        confirmingSignOut = true
                    }
                }
            } else {
                TVSettingsPlainInfoRow(
                    title: PolarL10n.string("apple_player.tvAccountStatusLabel", defaultValue: "Account"),
                    value: account.isConfigured
                        ? L10n.Account.notSignedIn
                        : PolarL10n.string("apple_player.tvLocalMode", defaultValue: "Local mode")
                )

                if account.isConfigured {
                    TVSettingsNavigationRow(
                        title: PolarL10n.string("apple_player.tvSignInWithCode", defaultValue: "Sign In with a Code"),
                        showsChevron: true,
                        disabled: account.busy
                    ) {
                        account.showSignIn()
                    }
                    .focused($detailDefaultFocus, equals: .primary(.account))
                }
            }
        }
    }

    // MARK: - Category 2: Playback

    @ViewBuilder
    private var playbackCategoryRows: some View {
        let s = library.settings

        TVSettingsSectionEyebrow(
            title: PolarL10n.string("apple_settings.upNextAutoplayHeader", defaultValue: "Up Next & Autoplay"),
            topPadding: 6
        )

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_settings.autoplayNextEpisode", defaultValue: "Autoplay Next Episode"),
            isOn: s.autoplayNext
        ) { value in
            library.updateSettings { $0.autoplayNext = value }
        }
        .focused($detailDefaultFocus, equals: .primary(.playback))

        if s.autoplayNext {
            TVSettingsChoiceStepRow(
                title: PolarL10n.string("apple_player.tvAutoplayCountdown", defaultValue: "Up Next Countdown"),
                options: [3, 5, 8, 10, 15],
                value: s.autoplayCountdown,
                labelFor: { "\($0)s" },
                onExitLeft: returnFocusToSidebar
            ) { value in
                library.updateSettings { $0.autoplayCountdown = value }
            }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_settings.autoSkipIntros", defaultValue: "Auto-Skip Intros"),
            isOn: s.autoSkip
        ) { value in
            library.updateSettings { $0.autoSkip = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_settings.autoSkipRecaps", defaultValue: "Auto-Skip Recaps"),
            isOn: s.autoSkipRecaps
        ) { value in
            library.updateSettings { $0.autoSkipRecaps = value }
        }

        TVSettingsSectionEyebrow(
            title: PolarL10n.string("apple_settings.skipResumeHeader", defaultValue: "Resume & Seeking")
        )

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_settings.resumeWhereLeftOff", defaultValue: "Resume Where I Left Off"),
            isOn: s.resumePlayback
        ) { value in
            library.updateSettings { $0.resumePlayback = value }
        }

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvSeekStep", defaultValue: "Seek Step"),
            options: [5, 10, 15, 30],
            value: s.seekStep,
            labelFor: { "\($0)s" },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.seekStep = value }
        }

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvWatchedThreshold", defaultValue: "Mark Watched At"),
            options: [80, 85, 90, 92, 95],
            value: s.watchedThreshold,
            labelFor: { "\($0)%" },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.watchedThreshold = value }
        }

        TVSettingsSectionEyebrow(title: L10n.Settings.Section.sources)

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvAutoPickSource", defaultValue: "Auto-Pick Best Source"),
            isOn: s.autoPickSource
        ) { value in
            library.updateSettings { $0.autoPickSource = value }
        }

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvMaxResolution", defaultValue: "Maximum Resolution"),
            options: [0, 2160, 1080, 720],
            value: s.maxResolution,
            labelFor: maxResolutionLabel,
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.maxResolution = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvPreferScreenRes", defaultValue: "Prefer TV Display Resolution"),
            isOn: s.preferScreenResolution
        ) { value in
            library.updateSettings { $0.preferScreenResolution = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvHideCam", defaultValue: "Hide CAM & Telesync Releases"),
            isOn: s.hideCam
        ) { value in
            library.updateSettings { $0.hideCam = value }
        }
    }

    // MARK: - Category 3: Audio & Subtitles

    @ViewBuilder
    private var subtitlesCategoryRows: some View {
        let s = library.settings
        let trackChoices = [""] + Self.trackLanguageCodes

        TVSettingsSectionEyebrow(
            title: PolarL10n.string("apple_player.tvDefaultTracks", defaultValue: "Default Tracks"),
            topPadding: 6
        )

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvAudioLanguage", defaultValue: "Preferred Audio Language"),
            options: trackChoices,
            value: s.audioLanguage,
            labelFor: { languageLabel(for: $0, emptyTitle: L10n.Common.default) },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.audioLanguage = value }
        }
        .focused($detailDefaultFocus, equals: .primary(.subtitles))

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvSubtitleLanguage", defaultValue: "Preferred Subtitle Language"),
            options: trackChoices,
            value: s.subtitleLanguage,
            labelFor: {
                languageLabel(
                    for: $0,
                    emptyTitle: PolarL10n.string("apple_player.tvOff", defaultValue: "Off")
                )
            },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.subtitleLanguage = value }
        }

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvSubtitleMode", defaultValue: "Subtitle Mode"),
            options: ["always", "foreign"],
            value: s.subtitleMode == "foreign" ? "foreign" : "always",
            labelFor: { mode in
                mode == "foreign"
                    ? PolarL10n.string("apple_player.tvSubtitlesForeignOnly", defaultValue: "Foreign Audio Only")
                    : PolarL10n.string("apple_player.tvSubtitlesAlways", defaultValue: "Always")
            },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.subtitleMode = value }
        }

        TVSettingsSectionEyebrow(
            title: PolarL10n.string("apple_player.tvSubtitleAppearance", defaultValue: "Subtitle Appearance")
        )

        ZStack {
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(TVTheme.fillRest)
                .frame(height: 88)

            Text(
                PolarL10n.string(
                    "apple_player.tvSubtitlePreviewSample",
                    defaultValue: "The stars look different from up here."
                )
            )
            .font(.system(size: CGFloat(s.subtitleSize) * 0.26, weight: .semibold))
            .foregroundStyle(Color(polarHex: s.subtitleColor))
            .shadow(
                color: s.subtitleOutline == "none" ? .clear : Color.black.opacity(0.92),
                radius: s.subtitleOutline == "thick" ? 4 : (s.subtitleOutline == "medium" ? 2.5 : 1.5),
                y: 1
            )
            .padding(.horizontal, 16)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(Color.black.opacity(Double(s.subtitleBackground) / 100.0))
            )
        }
        .padding(.horizontal, 24)
        .padding(.bottom, 8)
        .allowsHitTesting(false)

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvSubtitleSize", defaultValue: "Text Size"),
            options: [75, 100, 125, 150],
            value: s.subtitleSize,
            labelFor: { "\($0)%" },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.subtitleSize = value }
        }

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvSubtitleColor", defaultValue: "Text Color"),
            options: ["#FFFFFF", "#FFD60A", "#64D2FF", "#E5E5EA"],
            value: s.subtitleColor.uppercased(),
            labelFor: subtitleColorLabel,
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.subtitleColor = value }
        }

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvSubtitleOutline", defaultValue: "Text Outline"),
            options: ["none", "thin", "medium", "thick"],
            value: s.subtitleOutline,
            labelFor: subtitleOutlineLabel,
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.subtitleOutline = value }
        }

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvSubtitleBackground", defaultValue: "Background Opacity"),
            options: [0, 25, 50, 75],
            value: s.subtitleBackground,
            labelFor: { level in
                level == 0
                    ? PolarL10n.string("apple_player.tvOff", defaultValue: "Off")
                    : "\(level)%"
            },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.subtitleBackground = value }
        }
    }

    // MARK: - Category 4: Display Language

    @ViewBuilder
    private var languageCategoryRows: some View {
        let s = library.settings
        let languageColumns = [
            GridItem(.flexible(), spacing: 16),
            GridItem(.flexible(), spacing: 16),
        ]

        TVSettingsSectionEyebrow(
            title: PolarL10n.string("apple_player.tvCatalogLanguage", defaultValue: "Catalog & Metadata Language"),
            topPadding: 6
        )

        TVSettingsChoiceStepRow(
            title: PolarL10n.string("apple_player.tvMetadataLocale", defaultValue: "Metadata Locale"),
            options: Self.metadataLocales,
            value: s.language,
            labelFor: { languageLabel(for: $0, emptyTitle: "English (US)") },
            onExitLeft: returnFocusToSidebar
        ) { value in
            library.updateSettings { $0.language = value }
        }
        .focused($detailDefaultFocus, equals: .primary(.language))

        TVSettingsSectionEyebrow(title: L10n.Settings.DisplayLanguage.title)

        TVSettingsSelectionRow(
            title: systemDefaultLanguageLabel,
            detail: PolarL10n.string("apple_player.tvFollowsAppleTV", defaultValue: "Apple TV"),
            isSelected: s.displayLanguage.isEmpty
        ) {
            library.setDisplayLanguage("")
        }
        .padding(.bottom, 6)

        LazyVGrid(columns: languageColumns, alignment: .leading, spacing: 12) {
            ForEach(PolarInterfaceLanguage.supported) { language in
                TVSettingsSelectionRow(
                    title: language.nativeName,
                    detail: language.nativeName == language.englishName ? nil : language.englishName,
                    isSelected: s.displayLanguage == language.code,
                    compact: true
                ) {
                    library.setDisplayLanguage(language.code)
                }
            }
        }
    }

    // MARK: - Category 5: Ratings & Browsing

    @ViewBuilder
    private var ratingsCategoryRows: some View {
        let s = library.settings

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvShowRatings", defaultValue: "Show Ratings"),
            isOn: s.ratingsEnabled
        ) { value in
            library.updateSettings { $0.ratingsEnabled = value }
        }
        .focused($detailDefaultFocus, equals: .primary(.ratings))

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvRatingsOnHero", defaultValue: "Show Ratings on Hero Banner"),
            isOn: s.ratingsOnHero
        ) { value in
            library.updateSettings { $0.ratingsOnHero = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvRatingsOnCards", defaultValue: "Show Ratings on Rail Details"),
            isOn: s.showCardRatings
        ) { value in
            library.updateSettings { $0.showCardRatings = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvShowContinueWatching", defaultValue: "Show Continue Watching Row"),
            isOn: s.showContinueWatching
        ) { value in
            library.updateSettings { $0.showContinueWatching = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvShowAnimeTab", defaultValue: "Show Anime Tab"),
            isOn: s.tmdbAnimeCatalogs
        ) { value in
            library.updateSettings { $0.tmdbAnimeCatalogs = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvTrailerAutoplay", defaultValue: "Autoplay Trailers"),
            isOn: s.trailerAutoplay
        ) { value in
            library.updateSettings { $0.trailerAutoplay = value }
        }

        TVSettingsToggleStepRow(
            title: PolarL10n.string("apple_player.tvTrailerSound", defaultValue: "Trailer Sound"),
            isOn: s.trailerSound
        ) { value in
            library.updateSettings { $0.trailerSound = value }
        }
    }

    // MARK: - Category 6: Watch Party

    @ViewBuilder
    private var watchPartyCategoryRows: some View {
        TVSettingsPlainInfoRow(
            title: PolarL10n.string("apple_player.tvWatchPartyAccountStatus", defaultValue: "Account Status"),
            value: account.signedIn
                ? PolarL10n.format("apple_player.tvSignedInAs", defaultValue: "Signed in as %1$@", activeProfileTitle)
                : L10n.Account.notSignedIn
        )

        TVSettingsPlainInfoRow(
            title: PolarL10n.string("apple_player.tvWatchPartySyncStatus", defaultValue: "Sync Status"),
            value: account.syncing
                ? PolarL10n.string("apple_player.tvSyncing", defaultValue: "Syncing…")
                : (account.signedIn
                    ? PolarL10n.string("apple_player.tvWatchPartyProgressSynced", defaultValue: "Progress Synced")
                    : L10n.Account.notSignedIn)
        )

        TVSettingsPlainInfoRow(
            title: PolarL10n.string("apple_player.tvWatchPartyRooms", defaultValue: "Rooms"),
            value: PolarL10n.string("apple_player.tvWatchPartyOtherDevices", defaultValue: "Phone, tablet, or desktop")
        )

        if !account.signedIn && account.isConfigured {
            TVSettingsSectionEyebrow(title: PolarL10n.string("apple_player.tvActionsSection", defaultValue: "Actions"))

            TVSettingsNavigationRow(
                title: PolarL10n.string("apple_player.tvSignInWithCode", defaultValue: "Sign In with a Code"),
                showsChevron: true,
                disabled: account.busy
            ) {
                account.showSignIn()
            }
            .focused($detailDefaultFocus, equals: .primary(.watchParty))
        }
    }

    // MARK: - Category 7: Add-ons

    @ViewBuilder
    private var addonsCategoryRows: some View {
        let addons = account.installedAddons

        TVSettingsNavigationRow(
            title: addingAddon
                ? L10n.Settings.Tv.Addons.hideKeyboard
                : L10n.Settings.Tv.Addons.installByUrl,
            showsChevron: true
        ) {
            addingAddon.toggle()
            addonError = nil
        }
        .focused($detailDefaultFocus, equals: .primary(.addons))

        if addingAddon {
            VStack(alignment: .leading, spacing: 16) {
                TVSearchField(
                    text: $addonURL,
                    placeholder: "https://example.com/manifest.json",
                    onSubmit: submitAddonInstall
                )

                TVKeyboard(
                    text: $addonURL,
                    maxLength: 300,
                    urlMode: true,
                    onSubmit: submitAddonInstall
                )

                TVSettingsNavigationRow(
                    title: installingAddon
                        ? PolarL10n.string("settings.addons.installing", defaultValue: "Installing…")
                        : L10n.Settings.Tv.Addons.installBtn,
                    showsChevron: false,
                    disabled: installingAddon || addonURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                ) {
                    submitAddonInstall()
                }
            }
            .padding(22)
            .background(
                RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .fill(TVTheme.fillRest)
            )
            .padding(.vertical, 8)
            .focusSection()
        }

        if let addonError, !addonError.isEmpty {
            Text(addonError)
                .font(.polar(19, weight: .semibold, relativeTo: .callout))
                .foregroundStyle(PolarColors.danger)
                .padding(.horizontal, 24)
                .padding(.vertical, 6)
        }

        if addons.isEmpty {
            TVSettingsPlainInfoRow(
                title: PolarL10n.string("apple_player.tvInstalledAddonsHeader", defaultValue: "Installed"),
                value: PolarL10n.string("apple_player.tvNoAddonsInstalled", defaultValue: "No add-ons installed")
            )
            .padding(.top, 8)
        } else {
            TVSettingsSectionEyebrow(
                title: PolarL10n.string("apple_player.tvInstalledAddonsHeader", defaultValue: "Installed")
            )

            ForEach(addons, id: \.manifestUrl) { addon in
                let isArmed = armedRemoveAddonURL == addon.manifestUrl
                let versionLabel = addon.version.isEmpty ? nil : "v\(addon.version)"

                VStack(alignment: .leading, spacing: 2) {
                    TVSettingsToggleStepRow(
                        title: addon.name,
                        detail: versionLabel,
                        isOn: !addon.disabled
                    ) { enabled in
                        addonError = nil
                        do {
                            try account.setAddonEnabled(manifestUrl: addon.manifestUrl, enabled: enabled)
                        } catch {
                            addonError = Account.describe(error)
                        }
                    }

                    TVSettingsSubActionRow(
                        title: isArmed
                            ? L10n.Settings.Tv.Addons.confirmRemove(name: addon.name)
                            : L10n.Settings.Tv.Addons.removeBtn(name: addon.name),
                        isArmed: isArmed,
                        onBlur: {
                            if armedRemoveAddonURL == addon.manifestUrl {
                                armedRemoveAddonURL = nil
                            }
                        }
                    ) {
                        if isArmed {
                            addonError = nil
                            do {
                                try account.removeAddon(manifestUrl: addon.manifestUrl)
                                armedRemoveAddonURL = nil
                            } catch {
                                addonError = Account.describe(error)
                            }
                        } else {
                            armedRemoveAddonURL = addon.manifestUrl
                        }
                    }
                }
            }
        }
    }

    private func submitAddonInstall() {
        let trimmed = addonURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !installingAddon else { return }
        installingAddon = true
        addonError = nil
        Task {
            defer { installingAddon = false }
            do {
                _ = try await account.installAddon(url: trimmed)
                addonURL = ""
                addingAddon = false
            } catch {
                addonError = Account.describe(error)
            }
        }
    }

    // MARK: - Category 8: Licences & About

    @ViewBuilder
    private var licencesCategoryRows: some View {
        TVSettingsPlainInfoRow(
            title: PolarL10n.string("apple_player.tvVersionLabel", defaultValue: "Version"),
            value: appVersionText
        )

        TVSettingsPlainInfoRow(
            title: PolarL10n.string("apple_player.tvLicencesAppCoreSection", defaultValue: "App Core"),
            value: PolarL10n.string("apple_player.tvCoreEngineValue", defaultValue: "PolarKit & Rust Core")
        )

        TVSettingsNavigationRow(
            title: PolarL10n.string("apple_player.tvLicences", defaultValue: "Licences"),
            showsChevron: true
        ) {
            router.openLicences()
        }
        .focused($detailDefaultFocus, equals: .primary(.licences))
    }

    // MARK: - Passphrase Unlock Panel

    private var passphraseUnlockPanel: some View {
        VStack(alignment: .leading, spacing: 0) {
            TVPanelHeader(
                title: PolarL10n.string(
                    "apple_player.tvUnlockSyncPassphrase",
                    defaultValue: "Unlock Sync Passphrase"
                )
            )

            VStack(alignment: .leading, spacing: 20) {
                TVSearchField(
                    text: $passphrase,
                    placeholder: PolarL10n.string("apple_player.tvPassphrasePlaceholder", defaultValue: "Passphrase"),
                    isSecure: true,
                    onSubmit: submitUnlockPassphrase
                )

                TVKeyboard(
                    text: $passphrase,
                    maxLength: 128,
                    allowCaps: true,
                    onSubmit: submitUnlockPassphrase
                )

                if let unlockError {
                    Text(unlockError)
                        .font(.polar(20, weight: .semibold, relativeTo: .callout))
                        .foregroundStyle(PolarColors.danger)
                }

                HStack(spacing: 16) {
                    Button(action: submitUnlockPassphrase) {
                        Text(
                            unlocking
                                ? PolarL10n.string("apple_player.tvUnlocking", defaultValue: "Unlocking…")
                                : PolarL10n.string("apple_player.unlock", defaultValue: "Unlock")
                        )
                    }
                    .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 300, height: 54))
                    .disabled(
                        unlocking
                            || account.busy
                            || account.syncing
                            || passphrase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    )

                    Button(action: closeUnlockPanel) {
                        Text(L10n.Common.cancel)
                    }
                    .buttonStyle(TVPillButtonStyle(kind: .action, minWidth: 200, height: 54))
                    .disabled(unlocking)
                }
                .padding(.top, 8)
            }
            .frame(maxWidth: 720, alignment: .leading)
            .padding(.horizontal, TVTheme.inset)
            .focusSection()

            Spacer(minLength: 0)
        }
    }

    private func closeUnlockPanel() {
        withAnimation(reduceMotion ? nil : TVTheme.panelOut) {
            showingUnlockPanel = false
        }
        detailDefaultFocus = .primary(.account)
    }

    private func submitUnlockPassphrase() {
        guard !unlocking, !account.busy, !account.syncing else { return }
        let candidate = passphrase
        guard !candidate.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        unlocking = true
        unlockError = nil
        Task {
            defer { unlocking = false }
            do {
                try await account.unlockPassphrase(candidate)
                closeUnlockPanel()
            } catch {
                unlockError = Account.describe(error)
            }
        }
    }

    // MARK: - Formatting Helpers

    private var formattedLastSynced: String {
        guard let date = account.lastSyncedAt else {
            return PolarL10n.string("apple_player.tvNever", defaultValue: "Not yet")
        }
        return date.formatted(
            Date.FormatStyle(date: .abbreviated, time: .shortened, locale: PolarL10n.shared.locale)
        )
    }

    private var secretsModeLabel: String {
        switch account.secretsMode {
        case .sealed:
            return PolarL10n.string("apple_player.tvSecretsEncrypted", defaultValue: "Passphrase Encrypted")
        case .locked:
            return PolarL10n.string("apple_player.tvSecretsLocked", defaultValue: "Locked")
        case .plain:
            return PolarL10n.string("apple_player.tvSecretsStandard", defaultValue: "Standard Sync")
        }
    }

    private func languageLabel(for code: String, emptyTitle: String) -> String {
        let trimmed = code.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return emptyTitle }
        let localized = PolarL10n.shared.languageDisplayName(for: trimmed)
        return localized.isEmpty ? trimmed : localized.capitalized(with: PolarL10n.shared.locale)
    }

    private func maxResolutionLabel(_ value: Int) -> String {
        switch value {
        case 2160: return "4K (2160p)"
        case 1080: return "1080p"
        case 720: return "720p"
        default: return PolarL10n.string("apple_player.tvAutoResolution", defaultValue: "Auto")
        }
    }

    private func subtitleColorLabel(_ hex: String) -> String {
        switch hex.uppercased() {
        case "#FFD60A": return PolarL10n.string("apple_player.tvColorYellow", defaultValue: "Yellow")
        case "#64D2FF": return PolarL10n.string("apple_player.tvColorCyan", defaultValue: "Cyan")
        case "#E5E5EA": return PolarL10n.string("apple_player.tvColorSilver", defaultValue: "Silver")
        default: return PolarL10n.string("apple_player.tvColorWhite", defaultValue: "White")
        }
    }

    private func subtitleOutlineLabel(_ outline: String) -> String {
        switch outline {
        case "none": return PolarL10n.string("apple_player.tvOutlineNone", defaultValue: "None")
        case "medium": return PolarL10n.string("apple_player.tvOutlineMedium", defaultValue: "Medium")
        case "thick": return PolarL10n.string("apple_player.tvOutlineThick", defaultValue: "Thick")
        default: return PolarL10n.string("apple_player.tvOutlineThin", defaultValue: "Thin")
        }
    }
}

// MARK: - Borderless Fill-Swap Settings Components

/// Borderless fill-swap button style that reports focus changes cleanly from `ButtonStyle`'s
/// `@Environment(\.isFocused)` so parent views can bind `.focused(...)` without conflicts.
private struct TVSettingsRowStyle: ButtonStyle {
    var cornerRadius: CGFloat = 16
    var horizontalPadding: CGFloat = 24
    var verticalPadding: CGFloat = 14
    var minHeight: CGFloat? = 62
    var unfocusedFill: Color = .clear
    var focusedFill: Color = TVTheme.focusFill
    var focusedInk: Color = TVTheme.focusInk
    var onFocusChange: ((Bool) -> Void)? = nil

    func makeBody(configuration: Configuration) -> some View {
        BodyView(
            configuration: configuration,
            cornerRadius: cornerRadius,
            horizontalPadding: horizontalPadding,
            verticalPadding: verticalPadding,
            minHeight: minHeight,
            unfocusedFill: unfocusedFill,
            focusedFill: focusedFill,
            focusedInk: focusedInk,
            onFocusChange: onFocusChange
        )
    }

    private struct BodyView: View {
        let configuration: Configuration
        let cornerRadius: CGFloat
        let horizontalPadding: CGFloat
        let verticalPadding: CGFloat
        let minHeight: CGFloat?
        let unfocusedFill: Color
        let focusedFill: Color
        let focusedInk: Color
        let onFocusChange: ((Bool) -> Void)?

        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion

        var body: some View {
            configuration.label
                .foregroundStyle(isFocused ? focusedInk : TVTheme.ink)
                .padding(.horizontal, horizontalPadding)
                .padding(.vertical, verticalPadding)
                .frame(maxWidth: .infinity, minHeight: minHeight, alignment: .leading)
                .background(
                    RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                        .fill(isFocused ? focusedFill : unfocusedFill)
                )
                .scaleEffect(configuration.isPressed ? 0.99 : 1.0)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
                .focusEffectDisabled()
                .onAppear {
                    onFocusChange?(isFocused)
                }
                .onChange(of: isFocused) { _, focused in
                    onFocusChange?(focused)
                }
        }
    }
}

private struct TVSettingsSidebarProfileRow: View {
    let avatarID: String
    let title: String
    let subtitle: String
    let isFocused: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                ProfileAvatarView(
                    avatarID: avatarID,
                    name: title,
                    size: 46,
                    showBorder: false,
                    cornerRadius: 10
                )

                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.polar(21, weight: .semibold, relativeTo: .headline))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                        .lineLimit(1)

                    Text(subtitle)
                        .font(.polar(17, weight: .regular, relativeTo: .footnote))
                        .foregroundStyle(isFocused ? TVTheme.focusInk.opacity(0.65) : TVTheme.ink3)
                        .lineLimit(1)
                }

                Spacer(minLength: 6)

                Image(systemName: "chevron.right")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle((isFocused ? TVTheme.focusInk : TVTheme.ink).opacity(0.45))
            }
        }
        .buttonStyle(
            TVRowButtonStyle(
                cornerRadius: 16,
                horizontalPadding: 16,
                verticalPadding: 14,
                minHeight: 74,
                unfocusedFill: TVTheme.fillRest
            )
        )
    }
}

private struct TVSettingsSidebarRow: View {
    let icon: String
    let title: String
    let isSelected: Bool
    let isFocused: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: icon)
                    .font(.system(size: 19, weight: .medium))
                    .foregroundStyle(
                        isFocused
                            ? TVTheme.focusInk
                            : (isSelected ? TVTheme.ink : TVTheme.ink3)
                    )
                    .frame(width: 26, alignment: .center)

                Text(title)
                    .font(.polar(21, weight: .semibold, relativeTo: .headline))
                    .foregroundStyle(
                        isFocused
                            ? TVTheme.focusInk
                            : (isSelected ? TVTheme.ink : TVTheme.ink2)
                    )
                    .lineLimit(1)

                Spacer(minLength: 0)
            }
        }
        .buttonStyle(
            TVRowButtonStyle(
                cornerRadius: 14,
                horizontalPadding: 18,
                verticalPadding: 12,
                minHeight: 56,
                unfocusedFill: isSelected ? TVTheme.fillSelected : .clear
            )
        )
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

private struct TVSettingsSectionEyebrow: View {
    let title: String
    var topPadding: CGFloat = 24

    var body: some View {
        Text(title.uppercased())
            .font(TVTheme.eyebrowFont)
            .tracking(PolarL10n.isArabicScriptActive ? 0 : 1.2)
            .foregroundStyle(TVTheme.ink3)
            .padding(.horizontal, 24)
            .padding(.top, topPadding)
            .padding(.bottom, 4)
            .accessibilityAddTraits(.isHeader)
    }
}

private struct TVSettingsPlainInfoRow: View {
    let title: String
    let value: String

    var body: some View {
        HStack(spacing: 24) {
            Text(title)
                .font(TVTheme.rowFont)
                .foregroundStyle(TVTheme.ink2)
                .lineLimit(1)

            Spacer(minLength: 16)

            Text(value)
                .font(.polar(21, weight: .medium, relativeTo: .callout))
                .foregroundStyle(TVTheme.ink3)
                .lineLimit(1)
        }
        .padding(.horizontal, 24)
        .padding(.vertical, 12)
        .accessibilityElement(children: .combine)
    }
}

private struct TVSettingsNavigationRow: View {
    let title: String
    var showsChevron: Bool = true
    var accentColor: Color? = nil
    var disabled: Bool = false
    var onBlur: (() -> Void)? = nil
    let action: () -> Void

    @State private var isFocused = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 24) {
                Text(title)
                    .font(TVTheme.rowFont)
                    .foregroundStyle(isFocused ? TVTheme.focusInk : (accentColor ?? TVTheme.ink))
                    .lineLimit(1)

                Spacer(minLength: 16)

                if showsChevron {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle((isFocused ? TVTheme.focusInk : TVTheme.ink).opacity(0.5))
                }
            }
        }
        .buttonStyle(
            TVSettingsRowStyle(
                onFocusChange: { focused in
                    isFocused = focused
                    if !focused {
                        onBlur?()
                    }
                }
            )
        )
        .disabled(disabled)
        .opacity(disabled ? 0.40 : 1.0)
    }
}

private struct TVSettingsSubActionRow: View {
    let title: String
    let isArmed: Bool
    let onBlur: () -> Void
    let action: () -> Void

    @State private var isFocused = false

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.polar(20, weight: .medium, relativeTo: .callout))
                .foregroundStyle(
                    isFocused
                        ? TVTheme.focusInk
                        : (isArmed ? PolarColors.danger : TVTheme.ink3)
                )
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.leading, 18)
        }
        .buttonStyle(
            TVSettingsRowStyle(
                cornerRadius: 14,
                horizontalPadding: 24,
                verticalPadding: 10,
                minHeight: 52,
                onFocusChange: { focused in
                    isFocused = focused
                    if !focused {
                        onBlur()
                    }
                }
            )
        )
    }
}

private struct TVSettingsSelectionRow: View {
    let title: String
    var detail: String? = nil
    let isSelected: Bool
    var compact: Bool = false
    let action: () -> Void

    @State private var isFocused = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Text(title)
                    .font(compact ? .polar(21, weight: .medium, relativeTo: .headline) : TVTheme.rowFont)
                    .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                    .lineLimit(1)

                if let detail, !detail.isEmpty {
                    Text(detail)
                        .font(compact ? .polar(17, weight: .regular, relativeTo: .footnote) : TVTheme.rowSubFont)
                        .foregroundStyle(isFocused ? TVTheme.focusInk.opacity(0.65) : TVTheme.ink3)
                        .lineLimit(1)
                }

                Spacer(minLength: 8)

                if isSelected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 18, weight: .bold))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                }
            }
        }
        .buttonStyle(
            TVSettingsRowStyle(
                cornerRadius: compact ? 14 : 16,
                horizontalPadding: compact ? 20 : 24,
                verticalPadding: compact ? 12 : 14,
                minHeight: compact ? 56 : 62,
                unfocusedFill: isSelected ? TVTheme.fillSelected : .clear,
                onFocusChange: { focused in
                    isFocused = focused
                }
            )
        )
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

private struct TVSettingsToggleStepRow: View {
    let title: String
    var detail: String? = nil
    let isOn: Bool
    let onChange: (Bool) -> Void

    @State private var isFocused = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var valueLabel: String {
        isOn
            ? PolarL10n.string("apple_player.tvOn", defaultValue: "On")
            : PolarL10n.string("apple_player.tvOff", defaultValue: "Off")
    }

    var body: some View {
        Button {
            onChange(!isOn)
        } label: {
            HStack(spacing: 20) {
                HStack(spacing: 12) {
                    Text(title)
                        .font(TVTheme.rowFont)
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                        .lineLimit(1)

                    if let detail, !detail.isEmpty {
                        Text(detail)
                            .font(TVTheme.rowSubFont)
                            .foregroundStyle(isFocused ? TVTheme.focusInk.opacity(0.60) : TVTheme.ink3)
                            .lineLimit(1)
                    }
                }

                Spacer(minLength: 16)

                HStack(spacing: 10) {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                        .opacity(isFocused ? 0.70 : 0.0)

                    Text(valueLabel)
                        .font(.polar(22, weight: .semibold, relativeTo: .headline))
                        .foregroundStyle(
                            isFocused
                                ? TVTheme.focusInk
                                : (isOn ? TVTheme.ink : TVTheme.ink3)
                        )
                        .lineLimit(1)
                        .frame(minWidth: 168, alignment: .center)

                    Image(systemName: "chevron.right")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                        .opacity(isFocused ? 0.70 : 0.0)
                }
                .environment(\.layoutDirection, .leftToRight)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
            }
        }
        .buttonStyle(
            TVSettingsRowStyle(
                onFocusChange: { focused in
                    isFocused = focused
                }
            )
        )
        .onMoveCommand { direction in
            switch direction {
            case .left, .right:
                onChange(!isOn)
            default:
                break
            }
        }
        .accessibilityValue(valueLabel)
    }
}

private struct TVSettingsChoiceStepRow<Value: Equatable>: View {
    let title: String
    let options: [Value]
    let value: Value
    let labelFor: (Value) -> String
    var onExitLeft: (() -> Void)? = nil
    let onChange: (Value) -> Void

    @State private var isFocused = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var currentIndex: Int {
        options.firstIndex(of: value) ?? 0
    }

    private var atStart: Bool {
        currentIndex <= 0
    }

    private var atEnd: Bool {
        currentIndex >= max(0, options.count - 1)
    }

    private var currentLabel: String {
        guard !options.isEmpty else { return labelFor(value) }
        return labelFor(options[currentIndex])
    }

    var body: some View {
        Button {
            step(by: 1, wrap: true)
        } label: {
            HStack(spacing: 20) {
                Text(title)
                    .font(TVTheme.rowFont)
                    .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                    .lineLimit(1)

                Spacer(minLength: 16)

                HStack(spacing: 10) {
                    Image(systemName: "chevron.left")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                        .opacity(isFocused ? (atStart ? 0.20 : 0.70) : 0.0)

                    Text(currentLabel)
                        .font(.polar(22, weight: .semibold, relativeTo: .headline))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink2)
                        .lineLimit(1)
                        .frame(minWidth: 168, alignment: .center)

                    Image(systemName: "chevron.right")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(isFocused ? TVTheme.focusInk : TVTheme.ink)
                        .opacity(isFocused ? (atEnd ? 0.20 : 0.70) : 0.0)
                }
                .environment(\.layoutDirection, .leftToRight)
                .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
            }
        }
        .buttonStyle(
            TVSettingsRowStyle(
                onFocusChange: { focused in
                    isFocused = focused
                }
            )
        )
        .onMoveCommand { direction in
            switch direction {
            case .left:
                if atStart {
                    onExitLeft?()
                } else {
                    step(by: -1, wrap: false)
                }
            case .right:
                step(by: 1, wrap: false)
            default:
                break
            }
        }
        .accessibilityValue(currentLabel)
    }

    private func step(by delta: Int, wrap: Bool) {
        guard !options.isEmpty else { return }
        let nextIndex = wrap
            ? (currentIndex + delta + options.count) % options.count
            : currentIndex + delta
        guard nextIndex >= 0, nextIndex < options.count, nextIndex != currentIndex else { return }
        onChange(options[nextIndex])
    }
}
