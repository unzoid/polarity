import CoreImage
import CoreImage.CIFilterBuiltins
import PolarFFI
import PolarKit
import SwiftUI
import UIKit

/// Polarity's signature passwordless Sign-In screen (`src/screens/account/AuthScreen.tsx`,
/// `SignInFrame.tsx`, `CodeInput.tsx`, `src/styles/signin.css`, commit `09618296`):
/// - Brand Horizon backdrop (`PolarHorizonGlow`) rising from the bottom edge
/// - Template `PolarWordmark(height: 34)` morphing into monochrome ink step badges
/// - Monochrome optical-ink input focus & primary pill CTA (`PolarColors.pillLight` / `pillInk`)
/// - Family-style 6-digit OTP input (`3 - 3`) with monochrome sliding focus ring, rolling digits,
///   iOS `.oneTimeCode` AutoFill, and crimson refusal feedback on invalid codes
/// - Seamless post-sign-in handoff to `ProfileSwitcherSheet` whenever multiple profiles or a
///   PIN-locked profile exist so parental controls are never bypassed.
struct SignInSheetView: View {
    enum Step: String, Equatable {
        case email
        case code
        case device
    }

    private static let privacyURL = URL(string: "https://github.com/unzoid/polarity/blob/master/PRIVACY.md")
    private static let termsURL = URL(string: "https://github.com/unzoid/polarity/blob/master/TERMS.md")

    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.openURL) private var openURL
    @Environment(\.polarL10n) private var polarL10n

    @State private var step: Step = .email
    @State private var showingPostSignInProfiles = false
    @State private var email = ""
    @State private var code = ""
    @State private var refusedNonce = 0
    @State private var wrongCode = false
    @State private var busy = false
    @State private var errorMessage: String?
    @State private var resendCountdown = 0
    @State private var countdownTask: Task<Void, Never>?
    @State private var emailFocusTask: Task<Void, Never>?

    // Device-code sign-in state
    @State private var tvRequest: TvCodeRequest?
    @State private var deviceQRImage: UIImage?
    @State private var deviceSecondsLeft = 0
    @State private var copiedDeviceCode = false
    @State private var pollTask: Task<Void, Never>?
    @State private var deviceTimerTask: Task<Void, Never>?

    // Optional custom server configuration sheet (for dev/self-hosted builds)
    @State private var showingServerSheet = false
    @State private var customURL = ""
    @State private var customKey = ""
    @State private var serverError: String?

    @FocusState private var emailFocused: Bool

    private var emailIsValid: Bool {
        let trimmed = email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let at = trimmed.firstIndex(of: "@") else { return false }
        let local = trimmed[..<at]
        let domain = trimmed[trimmed.index(after: at)...]
        guard !local.isEmpty, let dot = domain.lastIndex(of: ".") else { return false }
        let tld = domain[domain.index(after: dot)...]
        return !domain[..<dot].isEmpty && tld.count >= 2 && !trimmed.contains(" ")
    }

    private var isLight: Bool {
        colorScheme == .light
    }

    private var isCompactHeight: Bool {
        verticalSizeClass == .compact
    }

    private var surfaceFill: Color {
        PolarColors.ink.opacity(isLight ? 0.055 : 0.065)
    }

    private var surfaceBorder: Color {
        PolarColors.ink.opacity(isLight ? 0.12 : 0.12)
    }

    /// Soft legibility lift for quiet text sitting directly on the warm horizon (Dark Mode only).
    private var horizonTextShadow: Color {
        isLight ? .clear : Color.black.opacity(0.32)
    }

    /// Quiet footer ink (`signin.css` `.si-footer`: `ink .78` dark, `ink .62` light — nudged for iOS legibility).
    private var footerInk: Color {
        PolarColors.ink.opacity(isLight ? 0.66 : 0.80)
    }

    /// Footer dot separator ink (`.si-footer-dot`).
    private var footerDotInk: Color {
        PolarColors.ink.opacity(isLight ? 0.28 : 0.36)
    }

    private var wrongTint: Color {
        isLight
            ? Color(red: 224.0 / 255.0, green: 20.0 / 255.0, blue: 62.0 / 255.0)
            : Color(red: 1.0, green: 45.0 / 255.0, blue: 85.0 / 255.0)
    }

    var body: some View {
        Group {
            if showingPostSignInProfiles {
                ProfileSwitcherSheet(
                    model: model,
                    postSignInSelection: true,
                    onCompleted: {
                        cleanup()
                        dismiss()
                    }
                )
                .transition(.opacity)
            } else {
                signInStage
                    .transition(.opacity)
            }
        }
        .animation(reduceMotion ? .easeOut(duration: 0.14) : PolarMotion.ui, value: showingPostSignInProfiles)
        .presentationDetents([.large])
        .presentationBackground(PolarColors.canvas)
    }

    private var signInStage: some View {
        ZStack {
            PolarHorizonGlow()

            // Seamless bottom atmospheric veil (`signin.css` `.si::after`): one eased edge-to-edge gradient
            // that keeps the secondary pill and footer crisp over the horizon without any floating boxes.
            if !isLight {
                VStack(spacing: 0) {
                    Spacer(minLength: 0)
                    LinearGradient(
                        stops: [
                            .init(color: .clear, location: 0.0),
                            .init(color: Color.black.opacity(0.10), location: 0.35),
                            .init(color: Color.black.opacity(0.26), location: 0.70),
                            .init(color: Color.black.opacity(0.38), location: 1.0),
                        ],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .frame(height: 240)
                }
                .ignoresSafeArea()
                .allowsHitTesting(false)
                .accessibilityHidden(true)
            }

            VStack(spacing: 0) {
                // Top navigation row: Back chevron on later steps, quiet Close top-right (44pt tap targets)
                HStack {
                    if step != .email {
                        Button {
                            go(to: .email)
                        } label: {
                            Image(systemName: "chevron.backward")
                                .font(.polar(17, weight: .semibold))
                                .foregroundStyle(PolarColors.ink.opacity(0.80))
                                .frame(width: 44, height: 44)
                                .background(surfaceFill, in: Circle())
                                .contentShape(Circle())
                        }
                        .buttonStyle(PolarIconPressStyle())
                        .accessibilityLabel(L10n.Common.back)
                        .transition(.opacity)
                    } else {
                        Color.clear.frame(width: 44, height: 44)
                    }

                    Spacer()

                    Button {
                        cleanup()
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.polar(15, weight: .semibold))
                            .foregroundStyle(PolarColors.ink.opacity(0.76))
                            .frame(width: 44, height: 44)
                            .background(surfaceFill, in: Circle())
                            .contentShape(Circle())
                    }
                    .buttonStyle(PolarIconPressStyle())
                    .accessibilityLabel(L10n.Common.close)
                }
                .padding(.horizontal, 16)
                .padding(.top, isCompactHeight ? 4 : 10)

                // Scrollable centered stage so small screens & active keyboard never clip inputs or errors
                GeometryReader { geo in
                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(spacing: 0) {
                            Spacer(minLength: isCompactHeight ? 4 : 16)

                            VStack(spacing: 0) {
                                stepBadge
                                    .frame(height: isCompactHeight ? 36 : 56)
                                    .padding(.bottom, isCompactHeight ? 8 : 18)

                                Group {
                                    switch step {
                                    case .email:
                                        emailStepView
                                    case .code:
                                        otpStepView
                                    case .device:
                                        deviceStepView
                                    }
                                }
                                .id(step)
                                .transition(
                                    reduceMotion
                                        ? .opacity
                                        : .asymmetric(
                                            insertion: .opacity.combined(with: .scale(scale: 0.97, anchor: .top)),
                                            removal: .opacity.combined(with: .scale(scale: 0.97, anchor: .top))
                                        )
                                )
                            }
                            .frame(maxWidth: (isCompactHeight && step == .device) ? 560 : 360)
                            .padding(.horizontal, 24)
                            .animation(reduceMotion ? .easeOut(duration: 0.14) : PolarMotion.ui, value: step)

                            Spacer(minLength: isCompactHeight ? 8 : 24)

                            // `signin.css` `.si-bottom`: one glass secondary pill, then a single quiet
                            // dot-separated text footer sitting directly on the horizon (no boxes).
                            VStack(spacing: 6) {
                                if step == .email {
                                    Button {
                                        emailFocused = false
                                        go(to: .device)
                                        startDeviceCode()
                                    } label: {
                                        Label(
                                            PolarL10n.string("apple_settings.signInAnotherDeviceAction", defaultValue: "Sign In with Another Device"),
                                            systemImage: "desktopcomputer"
                                        )
                                    }
                                    .buttonStyle(HorizonGlassPillStyle())
                                    .disabled(busy)
                                    .padding(.bottom, isCompactHeight ? 2 : 4)
                                    .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .bottom)))
                                }

                                signInFooter
                            }
                            .padding(.horizontal, 24)
                            .padding(.bottom, isCompactHeight ? 6 : 12)
                            .animation(reduceMotion ? .easeOut(duration: 0.14) : PolarMotion.ui, value: step)
                        }
                        .frame(maxWidth: .infinity, minHeight: geo.size.height)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    .scrollDismissesKeyboard(.interactively)
                }
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .keyboard) {
                Spacer()
                Button(L10n.Common.done) {
                    emailFocused = false
                    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                }
                .foregroundStyle(PolarColors.ink)
            }
        }
        .sheet(isPresented: $showingServerSheet) {
            serverSetupSheet
                .presentationDetents([.medium, .large])
                .presentationDragIndicator(.visible)
                .presentationBackground(PolarColors.sheet)
                .polarPreferences(model.appearancePreferences)
                .preferredColorScheme(model.appearancePreferences.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .onChange(of: showingPostSignInProfiles) { _, showing in
            if showing {
                emailFocusTask?.cancel()
                emailFocusTask = nil
            }
        }
        .onDisappear {
            cleanup()
        }
    }

    // MARK: Quiet Footer (`signin.css` `.si-footer`)

    /// `Continue Without an Account · Privacy · Terms` as one flowing row of quiet text links; wraps onto
    /// two centred lines only when the row cannot fit (narrow phones, Server Setup, large Dynamic Type).
    private var signInFooter: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 0) {
                footerPrimaryLinks
                footerDot
                footerLegalLinks
            }
            .fixedSize(horizontal: true, vertical: false)

            VStack(spacing: 0) {
                HStack(spacing: 0) { footerPrimaryLinks }
                HStack(spacing: 0) { footerLegalLinks }
            }
        }
        .font(.polar(13, weight: .medium))
        .foregroundStyle(footerInk)
        .shadow(color: horizonTextShadow, radius: 3, y: 0.5)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity)
    }

    @ViewBuilder
    private var footerPrimaryLinks: some View {
        footerLink(L10n.Account.continueAsGuest) {
            cleanup()
            dismiss()
        }
        if !model.accountStatus.configured {
            footerDot
            footerLink(PolarL10n.string("apple_settings.serverSetupTitle", defaultValue: "Server Setup")) {
                serverError = nil
                showingServerSheet = true
            }
        }
    }

    @ViewBuilder
    private var footerLegalLinks: some View {
        if let privacyURL = Self.privacyURL {
            footerLink(PolarL10n.string("apple_settings.legalPrivacyLink", defaultValue: "Privacy")) { openURL(privacyURL) }
        }
        footerDot
        if let termsURL = Self.termsURL {
            footerLink(PolarL10n.string("apple_settings.legalTermsLink", defaultValue: "Terms")) { openURL(termsURL) }
        }
    }

    private var footerDot: some View {
        Text("·")
            .foregroundStyle(footerDotInk)
            .padding(.horizontal, 2)
            .accessibilityHidden(true)
    }

    private func footerLink(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .padding(.horizontal, 6)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(PolarPressStyle(scale: 0.97, pressedOpacity: 0.6))
    }

    // MARK: Shared Step Typography (`signin.css` `.si-title` / `.si-sub`)

    private func stepTitle(_ text: String) -> some View {
        Text(text)
            .font(.polar(20, weight: .semibold))
            .tracking(PolarL10n.isArabicScriptActive ? 0 : -0.4)
            .foregroundStyle(PolarColors.ink)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .accessibilityAddTraits(.isHeader)
    }

    private func stepSubtitle(_ text: String) -> some View {
        Text(text)
            .font(.polar(isCompactHeight ? 14 : 15))
            .foregroundStyle(PolarColors.inkSecondary)
            .multilineTextAlignment(.center)
            .lineSpacing(1.5)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.top, isCompactHeight ? 3 : 6)
    }

    // MARK: Morphing Top Badge

    @ViewBuilder
    private var stepBadge: some View {
        switch step {
        case .email:
            PolarKit.PolarWordmark(height: isCompactHeight ? 24 : 34)
                .environment(\.layoutDirection, .leftToRight)
        case .code:
            circularStepIcon("envelope")
        case .device:
            circularStepIcon("desktopcomputer")
        }
    }

    private func circularStepIcon(_ systemName: String) -> some View {
        let diameter: CGFloat = isCompactHeight ? 36 : 56
        return ZStack {
            Circle()
                .fill(PolarColors.ink.opacity(0.08))
                .frame(width: diameter, height: diameter)
                .overlay(Circle().strokeBorder(PolarColors.hairline, lineWidth: 0.75))
            Image(systemName: systemName)
                .font(.polar(isCompactHeight ? 16 : 23, weight: .medium))
                .foregroundStyle(PolarColors.ink)
        }
    }

    // MARK: Step 1 — Email Input with Monochrome Focus & Primary Optical Pill

    private var emailStepView: some View {
        VStack(spacing: 0) {
            stepTitle(PolarL10n.string("apple_settings.welcomeToPolarityTitle", defaultValue: "Welcome to Polarity"))

            stepSubtitle(PolarL10n.string("apple_settings.signInSubtitle", defaultValue: "Sign in or sign up to sync My List, progress and profiles."))

            // Soft rounded input with monochrome optical-ink focus border and clear button
            HStack(spacing: 8) {
                TextField(PolarL10n.string("apple_settings.emailAddressPlaceholder", defaultValue: "Email Address"), text: $email)
                    .font(.polar(16))
                    .foregroundStyle(PolarColors.ink)
                    .tint(PolarColors.ink)
                    .textContentType(.emailAddress)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.continue)
                    .focused($emailFocused)
                    .disabled(busy)
                    .onSubmit {
                        if busy { return }
                        if emailIsValid {
                            Task { await sendCode() }
                        } else {
                            errorMessage = PolarL10n.string("apple_settings.enterValidEmailError", defaultValue: "Enter a valid email address.")
                        }
                    }
                    .onChange(of: email) { _, _ in
                        errorMessage = nil
                    }

                if !email.isEmpty && !busy {
                    Button {
                        email = ""
                        errorMessage = nil
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.polar(16, weight: .regular))
                            .foregroundStyle(PolarColors.inkTertiary)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(PolarL10n.string("apple_settings.clearEmailAccessibility", defaultValue: "Clear email"))
                }
            }
            .padding(.leading, 16)
            .padding(.trailing, !email.isEmpty && !busy ? 6 : 16)
            .frame(height: isCompactHeight ? 44 : 50)
            .background(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(emailFocused ? PolarColors.ink.opacity(isLight ? 0.035 : 0.045) : surfaceFill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .strokeBorder(
                        emailFocused ? PolarColors.ink.opacity(0.60) : surfaceBorder,
                        lineWidth: emailFocused ? 1.5 : 1.0
                    )
            )
            .padding(.top, isCompactHeight ? 14 : 28)

            // Monochrome optical-ink Continue CTA (`PolarColors.pillLight` / `pillInk`)
            SlotRollActionButton(
                label: L10n.Common.continue,
                busy: busy,
                enabled: emailIsValid
            ) {
                if emailIsValid {
                    Task { await sendCode() }
                } else {
                    errorMessage = PolarL10n.string("apple_settings.enterValidEmailError", defaultValue: "Enter a valid email address.")
                }
            }
            .padding(.top, isCompactHeight ? 10 : 14)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: emailIsValid)

            Text(PolarL10n.string("apple_settings.createAccountAutoNote", defaultValue: "We'll create an account if you don't have one yet."))
                .font(.polar(13))
                .foregroundStyle(PolarColors.inkTertiary)
                .multilineTextAlignment(.center)
                .padding(.top, isCompactHeight ? 8 : 12)

            if let errorMessage {
                errorBanner(errorMessage)
                if !model.accountStatus.configured {
                    Button(PolarL10n.string("apple_settings.openServerSetupAction", defaultValue: "Open Server Setup")) {
                        serverError = nil
                        showingServerSheet = true
                    }
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(PolarColors.ink)
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                    .padding(.top, 4)
                }
            }
        }
        .onAppear {
            emailFocusTask?.cancel()
            emailFocusTask = Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(350))
                guard !Task.isCancelled else { return }
                if step == .email && !showingPostSignInProfiles {
                    emailFocused = true
                }
            }
        }
        .onDisappear {
            emailFocusTask?.cancel()
            emailFocusTask = nil
        }
    }

    // MARK: Step 2 — Animated Family-Style 6-Digit OTP Input

    private var otpStepView: some View {
        VStack(spacing: 0) {
            stepTitle(PolarL10n.string("apple_settings.otpSentTitle", defaultValue: "We've emailed you a verification code"))

            stepSubtitle(
                PolarL10n.format(
                    "apple_settings.otpSentSubtitle",
                    defaultValue: "Please enter the code we sent to %1$@.",
                    email.trimmingCharacters(in: .whitespacesAndNewlines)
                )
            )

            PolarCodeInput(
                code: $code,
                wrong: wrongCode,
                refusedNonce: refusedNonce,
                disabled: busy,
                isLight: isLight,
                wrongColor: wrongTint,
                onChanged: {
                    guard !code.isEmpty else { return }
                    errorMessage = nil
                    if wrongCode { wrongCode = false }
                },
                onComplete: { fullCode in
                    Task { await verifyCode(fullCode) }
                }
            )
            .padding(.top, isCompactHeight ? 14 : 28)

            // Resend countdown / verifying line
            HStack(spacing: 6) {
                if busy {
                    ProgressView()
                        .tint(PolarColors.ink)
                        .controlSize(.small)
                    Text(PolarL10n.string("apple_settings.verifyingCodeStatus", defaultValue: "Verifying code…"))
                        .foregroundStyle(PolarColors.inkSecondary)
                } else {
                    Text(PolarL10n.string("apple_settings.didNotReceiveCode", defaultValue: "Didn't receive a code?"))
                        .foregroundStyle(PolarColors.inkTertiary)
                    if resendCountdown > 0 {
                        Text(PolarL10n.format("apple_settings.resendInSeconds", defaultValue: "Resend in %1$llds", Int64(resendCountdown)))
                            .foregroundStyle(PolarColors.inkSecondary)
                            .monospacedDigit()
                    } else {
                        Button(PolarL10n.string("apple_settings.resendCodeAction", defaultValue: "Resend")) {
                            Task { await sendCode() }
                        }
                        .fontWeight(.semibold)
                        .foregroundStyle(PolarColors.ink)
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                        .disabled(busy)
                    }
                }
            }
            .font(.polar(13.5))
            .padding(.top, isCompactHeight ? 10 : 22)

            // Refused code crimson pill (reserved slot so nothing shifts)
            ZStack {
                if wrongCode {
                    Text(PolarL10n.string("apple_settings.wrongOtpCodePill", defaultValue: "Oops! That's incorrect."))
                        .font(.polar(13, weight: .semibold))
                        .foregroundStyle(wrongTint)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .background(wrongTint.opacity(0.16), in: Capsule())
                        .overlay(Capsule().strokeBorder(wrongTint.opacity(0.28), lineWidth: 0.75))
                        .transition(
                            reduceMotion
                                ? .opacity
                                : .scale(scale: 0.72).combined(with: .opacity)
                        )
                }
            }
            .frame(height: isCompactHeight ? 28 : 36)
            .padding(.top, isCompactHeight ? 6 : 12)
            .animation(reduceMotion ? .easeOut(duration: 0.14) : .spring(duration: 0.38, bounce: 0.4), value: wrongCode)

            if let errorMessage {
                errorBanner(errorMessage)
            }
        }
    }

    // MARK: Step 3 — Sign In with Another Device

    private var deviceStepView: some View {
        VStack(spacing: 0) {
            stepTitle(PolarL10n.string("apple_settings.signInAnotherDeviceTitle", defaultValue: "Sign in with another device"))

            stepSubtitle(PolarL10n.string("apple_settings.signInAnotherDeviceSubtitle", defaultValue: "On a signed-in device, open Settings → Account → Sign In a TV and enter this code, or scan the QR code."))

            Group {
                if let req = tvRequest {
                    if isCompactHeight {
                        HStack(alignment: .center, spacing: 24) {
                            if let qrImage = deviceQRImage {
                                Image(uiImage: qrImage)
                                    .interpolation(.none)
                                    .resizable()
                                    .scaledToFit()
                                    .frame(width: 132, height: 132)
                                    .padding(8)
                                    .background(Color.white, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                                            .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75)
                                    )
                                    .shadow(color: Color.black.opacity(0.24), radius: 12, y: 5)
                                    .accessibilityLabel(
                                        PolarL10n.format("apple_settings.qrCodeAccessibility", defaultValue: "QR code for sign-in code %1$@", req.formattedCode)
                                    )
                            }

                            VStack(alignment: deviceQRImage != nil ? .leading : .center, spacing: 10) {
                                Text(req.formattedCode)
                                    .font(.polar(30, weight: .bold, relativeTo: .title).monospacedDigit())
                                    .tracking(2.5)
                                    .foregroundStyle(PolarColors.ink)
                                    .environment(\.layoutDirection, .leftToRight)
                                    .textSelection(.enabled)

                                Button {
                                    UIPasteboard.general.string = req.formattedCode
                                    PolarHaptics.success()
                                    copiedDeviceCode = true
                                    Task {
                                        try? await Task.sleep(for: .seconds(1.8))
                                        copiedDeviceCode = false
                                    }
                                } label: {
                                    Label(
                                        copiedDeviceCode
                                            ? L10n.Common.copied
                                            : PolarL10n.string("apple_settings.copyCodeAction", defaultValue: "Copy Code"),
                                        systemImage: copiedDeviceCode ? "checkmark" : "doc.on.doc"
                                    )
                                    .contentTransition(.symbolEffect(.replace))
                                }
                                .buttonStyle(HorizonGlassPillStyle())
                                .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: copiedDeviceCode)

                                HStack(spacing: 8) {
                                    ProgressView().tint(PolarColors.inkSecondary).controlSize(.small)
                                    Text(deviceWaitLabel)
                                        .font(.polar(13))
                                        .foregroundStyle(PolarColors.inkSecondary)
                                        .monospacedDigit()
                                        .shadow(color: horizonTextShadow, radius: 6, y: 1)
                                }
                            }
                        }
                        .padding(.top, 12)
                    } else {
                        Text(req.formattedCode)
                            .font(.polar(36, weight: .bold, relativeTo: .largeTitle).monospacedDigit())
                            .tracking(3)
                            .foregroundStyle(PolarColors.ink)
                            .environment(\.layoutDirection, .leftToRight)
                            .textSelection(.enabled)
                            .padding(.top, 20)
                            .padding(.bottom, 12)

                        if let qrImage = deviceQRImage {
                            Image(uiImage: qrImage)
                                .interpolation(.none)
                                .resizable()
                                .scaledToFit()
                                .frame(width: 148, height: 148)
                                .padding(10)
                                .background(Color.white, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                                        .strokeBorder(PolarColors.hairlineStrong, lineWidth: 0.75)
                                )
                                .shadow(color: Color.black.opacity(0.24), radius: 14, y: 6)
                                .accessibilityLabel(
                                    PolarL10n.format("apple_settings.qrCodeAccessibility", defaultValue: "QR code for sign-in code %1$@", req.formattedCode)
                                )
                                .padding(.bottom, 14)
                        }

                        Button {
                            UIPasteboard.general.string = req.formattedCode
                            PolarHaptics.success()
                            copiedDeviceCode = true
                            Task {
                                try? await Task.sleep(for: .seconds(1.8))
                                copiedDeviceCode = false
                            }
                        } label: {
                            Label(
                                copiedDeviceCode
                                    ? L10n.Common.copied
                                    : PolarL10n.string("apple_settings.copyCodeAction", defaultValue: "Copy Code"),
                                systemImage: copiedDeviceCode ? "checkmark" : "doc.on.doc"
                            )
                                .contentTransition(.symbolEffect(.replace))
                        }
                        .buttonStyle(HorizonGlassPillStyle())
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: copiedDeviceCode)
                        .padding(.bottom, 14)

                        HStack(spacing: 8) {
                            ProgressView().tint(PolarColors.inkSecondary).controlSize(.small)
                            Text(deviceWaitLabel)
                                .font(.polar(13.5))
                                .foregroundStyle(PolarColors.inkSecondary)
                                .monospacedDigit()
                                .shadow(color: horizonTextShadow, radius: 6, y: 1)
                        }
                    }
                } else if busy {
                    Text("········")
                        .font(.polar(36, weight: .bold, relativeTo: .largeTitle).monospacedDigit())
                        .tracking(3)
                        .foregroundStyle(PolarColors.inkTertiary)
                        .padding(.vertical, isCompactHeight ? 14 : 22)
                } else {
                    SlotRollActionButton(
                        label: PolarL10n.string("apple_settings.getNewCodeAction", defaultValue: "Get a New Code"),
                        busy: false
                    ) {
                        startDeviceCode()
                    }
                    .padding(.top, isCompactHeight ? 14 : 24)
                }
            }

            if let errorMessage {
                errorBanner(errorMessage)
            }
        }
    }

    private static func makeDeviceQRCode(for formattedCode: String) -> UIImage? {
        let deepLink = "polarity://tv?code=\(formattedCode)"
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(deepLink.utf8)
        filter.correctionLevel = "M"
        guard let output = filter.outputImage else { return nil }
        let scaled = output.transformed(by: CGAffineTransform(scaleX: 8, y: 8))
        let context = CIContext()
        guard let cgImage = context.createCGImage(scaled, from: scaled.extent) else { return nil }
        return UIImage(cgImage: cgImage)
    }

    private var deviceWaitLabel: String {
        guard deviceSecondsLeft > 0 else {
            return PolarL10n.string("apple_settings.waitingForApproval", defaultValue: "Waiting for approval…")
        }
        let m = deviceSecondsLeft / 60
        let s = deviceSecondsLeft % 60
        let time = String(format: "%d:%02d", m, s)
        return PolarL10n.format("apple_settings.waitingForApprovalExpires", defaultValue: "Waiting for approval · expires in %1$@", time)
    }

    private func errorBanner(_ message: String) -> some View {
        Text(message)
            .font(.polar(13, weight: .medium))
            .foregroundStyle(PolarColors.danger)
            .multilineTextAlignment(.center)
            .padding(.top, 14)
    }

    // MARK: Custom Server Sheet (Dev / Self-Hosted Builds)

    private var serverSetupSheet: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("https://account.example.com", text: $customURL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                        .onChange(of: customURL) { _, _ in serverError = nil }
                    SecureField(PolarL10n.string("apple_settings.publishableKeyPlaceholder", defaultValue: "Publishable Key"), text: $customKey)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .onChange(of: customKey) { _, _ in serverError = nil }
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_settings.accountServerHeader", defaultValue: "Account Server"))
                } footer: {
                    Text(PolarL10n.string("apple_settings.accountServerFooter", defaultValue: "This build has no baked account server URL. Enter your Polarity account server to sign in."))
                }
                .polarGroupedRow()

                if let serverError {
                    Section {
                        Label(serverError, systemImage: "exclamationmark.triangle.fill")
                            .font(.polar(.caption))
                            .foregroundStyle(PolarColors.danger)
                    }
                    .polarGroupedRow()
                }

                Section {
                    Button(PolarL10n.string("apple_settings.saveServerAction", defaultValue: "Save Server")) {
                        let urlTrimmed = customURL.trimmingCharacters(in: .whitespacesAndNewlines)
                        let keyTrimmed = customKey.trimmingCharacters(in: .whitespacesAndNewlines)
                        if model.configureAccount(url: urlTrimmed, publishableKey: keyTrimmed) {
                            serverError = nil
                            errorMessage = nil
                            showingServerSheet = false
                        } else {
                            serverError = PolarL10n.string("apple_settings.invalidServerUrlKeyError", defaultValue: "Enter a valid HTTPS server URL and publishable key.")
                        }
                    }
                    .fontWeight(.semibold)
                    .disabled(
                        customURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                            || customKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    )
                }
                .polarGroupedRow()
            }
            .polarGroupedList()
            .id(polarL10n.layoutDirection)
            .navigationTitle(PolarL10n.string("apple_settings.serverSetupTitle", defaultValue: "Server Setup"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(L10n.Common.cancel) { showingServerSheet = false }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
    }

    // MARK: Actions

    private func go(to next: Step) {
        emailFocusTask?.cancel()
        emailFocusTask = nil
        pollTask?.cancel()
        deviceTimerTask?.cancel()
        errorMessage = nil
        wrongCode = false
        step = next
    }

    private func startCountdown() {
        countdownTask?.cancel()
        resendCountdown = 60
        countdownTask = Task {
            while resendCountdown > 0 && !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                if !Task.isCancelled {
                    resendCountdown = max(0, resendCountdown - 1)
                }
            }
        }
    }

    private func startDeviceExpiryTimer(expiresAtMs: UInt64) {
        deviceTimerTask?.cancel()
        func computeLeft() -> Int {
            let nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
            guard expiresAtMs > nowMs else { return 0 }
            return Int((expiresAtMs - nowMs + 999) / 1000)
        }
        deviceSecondsLeft = computeLeft()
        deviceTimerTask = Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                if Task.isCancelled { break }
                let left = computeLeft()
                deviceSecondsLeft = left
                if left == 0 { break }
            }
        }
    }

    private func needsProfileSelection(for status: AccountStatusInfo) -> Bool {
        status.signedIn && (
            status.activeProfileId == nil
                || status.profiles.isEmpty
                || status.profiles.count > 1
                || status.profiles.contains(where: \.hasPin)
        )
    }

    private func completeSignIn(status: AccountStatusInfo) {
        cleanup()
        PolarHaptics.success()
        if needsProfileSelection(for: status) {
            showingPostSignInProfiles = true
        } else {
            dismiss()
        }
    }

    private func isWrongCodeError(_ message: String) -> Bool {
        let lower = message.lowercased()
        return lower.contains("invalid")
            || lower.contains("incorrect")
            || lower.contains("expired")
            || lower.contains("wrong")
            || lower.contains("otp")
            || lower.contains("token")
            || lower.contains("code")
    }

    private func sendCode() async {
        guard model.accountStatus.configured else {
            errorMessage = PolarL10n.string("apple_settings.configureAccountServerFirst", defaultValue: "Configure an account server first.")
            return
        }
        busy = true
        errorMessage = nil
        do {
            try await model.sendSignInCode(email: email.trimmingCharacters(in: .whitespacesAndNewlines))
            code = ""
            wrongCode = false
            startCountdown()
            if step != .code {
                go(to: .code)
            }
        } catch {
            errorMessage = CoreDiagnostics.redact(error.localizedDescription)
        }
        busy = false
    }

    private func verifyCode(_ value: String) async {
        guard !busy else { return }
        busy = true
        errorMessage = nil
        do {
            let status = try await model.verifySignInCode(
                email: email.trimmingCharacters(in: .whitespacesAndNewlines),
                code: value
            )
            completeSignIn(status: status)
        } catch {
            let rawMsg = error.localizedDescription
            if isWrongCodeError(rawMsg) {
                PolarHaptics.error()
                refusedNonce += 1
                wrongCode = true
                code = ""
            } else {
                PolarHaptics.error()
                errorMessage = CoreDiagnostics.redact(rawMsg)
            }
        }
        busy = false
    }

    private func startDeviceCode() {
        guard model.accountStatus.configured else {
            errorMessage = PolarL10n.string("apple_settings.configureAccountServerFirst", defaultValue: "Configure an account server first.")
            return
        }
        pollTask?.cancel()
        deviceTimerTask?.cancel()
        busy = true
        errorMessage = nil
        pollTask = Task {
            do {
                let req = try await model.startTvSignIn()
                guard !Task.isCancelled else {
                    busy = false
                    return
                }
                tvRequest = req
                deviceQRImage = Self.makeDeviceQRCode(for: req.formattedCode)
                startDeviceExpiryTimer(expiresAtMs: req.expiresAtMs)
                busy = false

                while !Task.isCancelled {
                    let preSleepNowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if preSleepNowMs >= req.expiresAtMs {
                        errorMessage = PolarL10n.string("apple_settings.codeExpiredError", defaultValue: "That code has expired.")
                        tvRequest = nil
                        deviceQRImage = nil
                        deviceTimerTask?.cancel()
                        return
                    }
                    try? await Task.sleep(for: .seconds(3))
                    if Task.isCancelled { return }
                    let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if nowMs >= req.expiresAtMs {
                        errorMessage = PolarL10n.string("apple_settings.codeExpiredError", defaultValue: "That code has expired.")
                        tvRequest = nil
                        deviceQRImage = nil
                        deviceTimerTask?.cancel()
                        return
                    }
                    let claim = try? await model.claimTvSignIn(poll: req.poll)
                    if Task.isCancelled { return }
                    guard let claim else { continue }
                    switch claim {
                    case .pending:
                        continue
                    case let .approved(status):
                        completeSignIn(status: status)
                        return
                    case .denied:
                        errorMessage = PolarL10n.string("apple_settings.signInDeniedOtherDeviceError", defaultValue: "The sign-in was denied on the other device.")
                        tvRequest = nil
                        deviceQRImage = nil
                        deviceTimerTask?.cancel()
                        return
                    case .expired:
                        errorMessage = PolarL10n.string("apple_settings.codeExpiredError", defaultValue: "That code has expired.")
                        tvRequest = nil
                        deviceQRImage = nil
                        deviceTimerTask?.cancel()
                        return
                    }
                }
            } catch {
                busy = false
                if !Task.isCancelled {
                    errorMessage = CoreDiagnostics.redact(error.localizedDescription)
                }
            }
        }
    }

    private func cleanup() {
        emailFocusTask?.cancel()
        emailFocusTask = nil
        pollTask?.cancel()
        deviceTimerTask?.cancel()
        countdownTask?.cancel()
    }
}

// MARK: - Horizon Glass Secondary Pill (`signin.css` `.si-alt-btn`)

/// The single secondary-action surface on Sign-In (`Sign In with Another Device`, `Copy Code`):
/// a 44pt glass capsule (`polarGlass` → Liquid Glass on iOS 26, material fallback earlier; one manual press
/// spring so it never double-bounces) with a whisper
/// ink tint so it reads as light glass over the horizon rather than a heavy dark scrim.
private struct HorizonGlassPillStyle: ButtonStyle {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        let isLight = colorScheme == .light
        configuration.label
            .labelStyle(HorizonPillLabelStyle())
            .font(.polar(14, weight: .medium))
            .foregroundStyle(PolarColors.ink.opacity(isLight ? 0.86 : 0.94))
            .lineLimit(1)
            .minimumScaleFactor(0.82)
            .padding(.horizontal, 18)
            .frame(minHeight: 44)
            .polarGlass(
                in: Capsule(),
                tint: isLight ? Color.white.opacity(0.42) : Color.white.opacity(0.07)
            )
            .contentShape(Capsule())
            .opacity(isEnabled ? (configuration.isPressed ? 0.86 : 1.0) : 0.5)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.97 : 1.0)
            .animation(reduceMotion ? PolarMotion.reduced : PolarMotion.press, value: configuration.isPressed)
    }
}

private struct HorizonPillLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 7) {
            configuration.icon
                .imageScale(.medium)
            configuration.title
        }
    }
}

// MARK: - Monochrome Optical-Ink Slot-Roll Action Button (`SignInFrame.tsx` / `signin.css`)

private struct SlotRollActionButton: View {
    let label: String
    let busy: Bool
    var enabled: Bool = true
    let action: () -> Void

    @Environment(\.motionReduced) private var reduceMotion

    var body: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    ProgressView()
                        .tint(PolarColors.pillInk)
                        .transition(
                            reduceMotion
                                ? .opacity
                                : .asymmetric(
                                    insertion: .move(edge: .top).combined(with: .opacity),
                                    removal: .move(edge: .top).combined(with: .opacity)
                                )
                        )
                } else {
                    Text(label)
                        .font(.polar(16, weight: .semibold))
                        .foregroundStyle(PolarColors.pillInk)
                        .transition(
                            reduceMotion
                                ? .opacity
                                : .asymmetric(
                                    insertion: .move(edge: .bottom).combined(with: .opacity),
                                    removal: .move(edge: .bottom).combined(with: .opacity)
                                )
                        )
                }
            }
            .frame(maxWidth: .infinity)
            .frame(height: 50)
            .background(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(PolarColors.pillLight)
            )
            .opacity(enabled || busy ? 1.0 : 0.45)
            .clipped()
            .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: busy)
        }
        .buttonStyle(.plain)
        .disabled(busy || !enabled)
    }
}

// MARK: - Animated Family-Style 6-Digit OTP Input (`src/components/ui/CodeInput.tsx`)

private struct PolarCodeInput: View {
    @Binding var code: String
    let wrong: Bool
    let refusedNonce: Int
    let disabled: Bool
    let isLight: Bool
    let wrongColor: Color
    let onChanged: () -> Void
    let onComplete: (String) -> Void

    @FocusState private var isFocused: Bool
    @State private var shakePhase: CGFloat = 0
    @State private var previousLength: Int = 0
    @State private var focusTask: Task<Void, Never>?
    @Namespace private var ringNamespace
    @Environment(\.motionReduced) private var reduceMotion

    private let cellCount = 6

    private var activeIndex: Int {
        min(code.count, cellCount - 1)
    }

    var body: some View {
        let digits = Array(code)
        let isTypingForward = code.count >= previousLength

        ZStack {
            // Hidden real TextField for iOS number pad, paste, and "From Mail" OTP AutoFill.
            // Fully invisible: clear glyphs + caret, 1pt clipped frame, and drawn *behind* the cells
            // so raw digits can never bleed through the `3 – 3` gap.
            TextField("", text: $code)
                .keyboardType(.numberPad)
                .textContentType(.oneTimeCode)
                .font(.system(size: 1))
                .foregroundStyle(.clear)
                .tint(.clear)
                .focused($isFocused)
                .frame(width: 1, height: 1)
                .clipped()
                .opacity(0.01)
                .allowsHitTesting(false)
                .disabled(disabled)
                .onChange(of: code) { oldValue, newValue in
                    let filtered = String(newValue.filter(\.isNumber).prefix(cellCount))
                    if filtered != newValue {
                        code = filtered
                        if filtered.count == cellCount {
                            onChanged()
                            onComplete(filtered)
                        }
                        return
                    }
                    previousLength = oldValue.count
                    // Skip `onChanged()` on programmatic clear-to-empty (`APPLE-11`) so wrong-code feedback stays visible.
                    if !filtered.isEmpty {
                        onChanged()
                    }
                    if filtered.count == cellCount && oldValue.count < cellCount {
                        onComplete(filtered)
                    }
                }

            HStack(spacing: 8) {
                ForEach(0..<cellCount, id: \.self) { index in
                    if index == 3 {
                        RoundedRectangle(cornerRadius: 1)
                            .fill(PolarColors.ink.opacity(0.42))
                            .frame(width: 10, height: 2)
                    }

                    let digit: Character? = index < digits.count ? digits[index] : nil
                    ZStack {
                        RoundedRectangle(cornerRadius: 13, style: .continuous)
                            .fill(
                                wrong && digit != nil
                                    ? wrongColor.opacity(0.18)
                                    : PolarColors.ink.opacity(isLight ? 0.06 : 0.08)
                            )

                        // Rolling digit / placeholder 0
                        ZStack {
                            if let digit {
                                Text(String(digit))
                                    .font(.polar(21, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(PolarColors.ink)
                                    .id("d-\(index)-\(digit)")
                                    .transition(
                                        reduceMotion
                                            ? .opacity
                                            : .asymmetric(
                                                insertion: .offset(y: isTypingForward ? 24 : -22).combined(with: .opacity),
                                                removal: .offset(y: isTypingForward ? -22 : 24).combined(with: .opacity)
                                            )
                                    )
                            } else {
                                Text("0")
                                    .font(.polar(21, weight: .medium).monospacedDigit())
                                    .foregroundStyle(PolarColors.ink.opacity(0.18))
                                    .id("ph-\(index)")
                                    .transition(
                                        reduceMotion
                                            ? .opacity
                                            : .asymmetric(
                                                insertion: .offset(y: isTypingForward ? 24 : -22).combined(with: .opacity),
                                                removal: .offset(y: isTypingForward ? -22 : 24).combined(with: .opacity)
                                            )
                                    )
                            }
                        }
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: digit)
                    }
                    .frame(width: 44, height: 50)
                    .clipped()
                    .overlay {
                        // Single monochrome optical-ink focus ring moving smoothly from cell to cell
                        if isFocused && index == activeIndex {
                            RoundedRectangle(cornerRadius: 13, style: .continuous)
                                .strokeBorder(
                                    wrong ? wrongColor : PolarColors.ink,
                                    lineWidth: 2.0
                                )
                                .matchedGeometryEffect(id: "otp-ring", in: ringNamespace)
                        }
                    }
                }
            }
            .environment(\.layoutDirection, .leftToRight)
            .accessibilityHidden(true)
            .animation(reduceMotion ? nil : .spring(response: 0.24, dampingFraction: 0.68), value: activeIndex)
            .opacity(disabled ? 0.55 : 1.0)
            .modifier(HorizontalShakeEffect(animatableData: shakePhase))
            .contentShape(Rectangle())
            .onTapGesture {
                isFocused = true
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(PolarL10n.string("apple_settings.verificationCodeAccessibility", defaultValue: "Verification code"))
        .accessibilityValue(
            PolarL10n.format(
                "apple_settings.otpDigitsEnteredAccessibility",
                defaultValue: "%1$lld of %2$lld digits entered",
                Int64(code.count),
                Int64(cellCount)
            )
        )
        .onAppear {
            scheduleFocus(delayMilliseconds: 250)
        }
        .onDisappear {
            focusTask?.cancel()
            focusTask = nil
        }
        .onChange(of: refusedNonce) { _, _ in
            if !reduceMotion {
                withAnimation(.easeOut(duration: 0.38)) {
                    shakePhase += 1
                }
            }
            scheduleFocus(delayMilliseconds: 150)
        }
    }

    private func scheduleFocus(delayMilliseconds: Int) {
        focusTask?.cancel()
        focusTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(delayMilliseconds))
            guard !Task.isCancelled, !disabled else { return }
            isFocused = true
        }
    }
}

private struct HorizontalShakeEffect: GeometryEffect {
    var animatableData: CGFloat

    func effectValue(size: CGSize) -> ProjectionTransform {
        let fraction = animatableData - floor(animatableData)
        let decay = 1.0 - fraction
        let offset = sin(fraction * .pi * 6.0) * 9.0 * decay
        return ProjectionTransform(CGAffineTransform(translationX: offset, y: 0))
    }
}
