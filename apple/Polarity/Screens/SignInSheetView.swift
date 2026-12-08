import CoreGraphics
import PolarKit
import SwiftUI
import UIKit

/// Polarity's signature passwordless Sign-In screen (`src/screens/account/AuthScreen.tsx`,
/// `SignInFrame.tsx`, `SignInArtwork.tsx`, `CodeInput.tsx`):
/// - 8×8 Bayer ordered-dithered chromatic horizon drape derived from the accent colour
/// - Polarity wordmark morphing into circular accent step badges with `settle` transitions
/// - Gradient-bordered email input with in-place helper-to-Continue spring swap & slot-roll spinner
/// - Family-style 6-digit OTP input (`3 - 3`) with sliding spring gradient ring, rolling digits,
///   iOS `.oneTimeCode` AutoFill, and shake + crimson pill refusal animation.
struct SignInSheetView: View {
    enum Step: String, Equatable {
        case email
        case code
        case device
    }

    private static let cachedWordmark: UIImage? = {
        guard let path = Bundle.main.path(forResource: "polarity-white", ofType: "png") else { return nil }
        return UIImage(contentsOfFile: path)
    }()

    private static let privacyURL = URL(string: "https://github.com/unzoid/polarity/blob/master/PRIVACY.md")
    private static let termsURL = URL(string: "https://github.com/unzoid/polarity/blob/master/TERMS.md")

    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.motionReduced) private var reduceMotion
    @Environment(\.openURL) private var openURL

    @State private var step: Step = .email
    @State private var email = ""
    @State private var code = ""
    @State private var refusedNonce = 0
    @State private var wrongCode = false
    @State private var busy = false
    @State private var errorMessage: String?
    @State private var resendCountdown = 0
    @State private var countdownTask: Task<Void, Never>?

    // Device-code sign-in state
    @State private var tvRequest: TvCodeRequest?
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

    private var accentColor: Color {
        model.settings.resolvedAccentColor
    }

    private var accentForeground: Color {
        PolarColors.accentForeground(forHex: model.settings.accentColor)
    }

    private var isLight: Bool {
        colorScheme == .light
    }

    private var inkPrimary: Color {
        isLight ? Color(red: 0.114, green: 0.114, blue: 0.122) : .white
    }

    private var surfaceFill: Color {
        isLight ? Color.black.opacity(0.06) : Color.white.opacity(0.07)
    }

    private var surfaceBorder: Color {
        isLight ? Color.black.opacity(0.12) : Color.white.opacity(0.12)
    }

    private var accentGradient: LinearGradient {
        LinearGradient(
            colors: PolarColors.accentSpectrum(forHex: model.settings.accentColor),
            startPoint: .leading,
            endPoint: .trailing
        )
    }

    var body: some View {
        ZStack {
            // Adaptive canvas + 8x8 Bayer ordered-dithered chromatic horizon drape derived from accent
            (isLight ? Color(red: 0.957, green: 0.957, blue: 0.965) : Color.black)
                .ignoresSafeArea()

            SignInDitherBackdrop(accentHex: model.settings.accentColor, isLight: isLight)
                .ignoresSafeArea()

            VStack(spacing: 0) {
                // Top navigation row: Back chevron on later steps, quiet Close top-right (44pt tap targets)
                HStack {
                    if step != .email {
                        Button {
                            go(to: .email)
                        } label: {
                            Image(systemName: "chevron.left")
                                .font(.polar(17, weight: .semibold))
                                .foregroundStyle(inkPrimary.opacity(0.72))
                                .frame(width: 44, height: 44)
                                .background(surfaceFill, in: Circle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Back")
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
                            .foregroundStyle(inkPrimary.opacity(0.68))
                            .frame(width: 44, height: 44)
                            .background(surfaceFill, in: Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Close")
                }
                .padding(.horizontal, 16)
                .padding(.top, 10)

                // Scrollable centered stage so small screens & active keyboard never clip inputs or errors
                GeometryReader { geo in
                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(spacing: 0) {
                            Spacer(minLength: 16)

                            VStack(spacing: 0) {
                                stepBadge
                                    .frame(height: 56)
                                    .padding(.bottom, 18)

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
                            .frame(maxWidth: 360)
                            .padding(.horizontal, 24)
                            .animation(.spring(duration: 0.34, bounce: 0.0), value: step)

                            Spacer(minLength: 24)

                            // Secondary sign-in capsule & quiet dot-separated footer
                            VStack(spacing: 16) {
                                if step == .email {
                                    Button {
                                        emailFocused = false
                                        go(to: .device)
                                        startDeviceCode()
                                    } label: {
                                        HStack(spacing: 7) {
                                            Image(systemName: "desktopcomputer")
                                                .font(.polar(14, weight: .medium))
                                            Text("Sign In with Another Device")
                                                .font(.polar(14, weight: .medium))
                                        }
                                        .foregroundStyle(inkPrimary.opacity(0.84))
                                        .padding(.horizontal, 16)
                                        .frame(height: 44)
                                        .background(surfaceFill, in: Capsule())
                                        .overlay(Capsule().strokeBorder(surfaceBorder, lineWidth: 0.75))
                                    }
                                    .buttonStyle(.plain)
                                    .disabled(busy)
                                    .transition(.opacity)
                                }

                                VStack(spacing: 8) {
                                    HStack(spacing: 8) {
                                        Button("Continue Without an Account") {
                                            cleanup()
                                            dismiss()
                                        }
                                        if !model.accountStatus.configured {
                                            Text("·").foregroundStyle(inkPrimary.opacity(0.3))
                                            Button("Server Setup") {
                                                serverError = nil
                                                showingServerSheet = true
                                            }
                                        }
                                    }

                                    HStack(spacing: 8) {
                                        if let privacyURL = Self.privacyURL {
                                            Button("Privacy") { openURL(privacyURL) }
                                        }
                                        Text("·").foregroundStyle(inkPrimary.opacity(0.28))
                                        if let termsURL = Self.termsURL {
                                            Button("Terms") { openURL(termsURL) }
                                        }
                                    }
                                    .font(.polar(12, weight: .medium))
                                    .foregroundStyle(inkPrimary.opacity(0.45))
                                }
                                .font(.polar(13, weight: .medium))
                                .foregroundStyle(inkPrimary.opacity(0.58))
                            }
                            .padding(.bottom, 22)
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
                Button("Done") {
                    emailFocused = false
                    UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
                }
                .foregroundStyle(PolarColors.ink)
            }
        }
        .sheet(isPresented: $showingServerSheet) {
            serverSetupSheet
                .presentationDetents([.medium])
                .preferredColorScheme(model.settings.resolvedColorScheme)
                .tint(PolarColors.ink)
        }
        .onDisappear {
            cleanup()
        }
    }

    // MARK: Morphing Top Badge

    @ViewBuilder
    private var stepBadge: some View {
        switch step {
        case .email:
            if let img = Self.cachedWordmark {
                Image(uiImage: img)
                    .renderingMode(.template)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .foregroundStyle(inkPrimary)
                    .frame(height: 40)
            } else {
                Text("Polarity")
                    .font(.polar(28, weight: .heavy))
                    .tracking(-0.8)
                    .foregroundStyle(inkPrimary)
            }
        case .code:
            circularStepIcon("envelope")
        case .device:
            circularStepIcon("desktopcomputer")
        }
    }

    private func circularStepIcon(_ systemName: String) -> some View {
        ZStack {
            Circle()
                .fill(accentColor.opacity(0.18))
                .frame(width: 56, height: 56)
            Image(systemName: systemName)
                .font(.polar(23, weight: .medium))
                .foregroundStyle(accentColor)
        }
    }

    // MARK: Step 1 — Email Input with In-Place Helper-to-Continue Swap

    private var emailStepView: some View {
        VStack(spacing: 0) {
            Text("Welcome to Polarity")
                .font(.polar(21, weight: .semibold))
                .tracking(-0.4)
                .foregroundStyle(inkPrimary)

            Text("Sign in or sign up to get started.")
                .font(.polar(15))
                .foregroundStyle(inkPrimary.opacity(0.58))
                .padding(.top, 6)

            // Soft rounded input with left-to-right gradient focus border and clear button
            HStack(spacing: 8) {
                TextField("Email Address", text: $email)
                    .font(.polar(16))
                    .foregroundStyle(inkPrimary)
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
                            errorMessage = "Enter a valid email address."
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
                            .font(.system(size: 16))
                            .foregroundStyle(inkPrimary.opacity(0.38))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Clear email")
                }
            }
            .padding(.horizontal, 16)
            .frame(height: 50)
            .background(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(surfaceFill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .strokeBorder(
                        emailFocused || emailIsValid
                            ? AnyShapeStyle(accentGradient)
                            : AnyShapeStyle(surfaceBorder),
                        lineWidth: emailFocused || emailIsValid ? 1.6 : 1.0
                    )
            )
            .padding(.top, 28)

            // Always-visible primary Continue CTA (subtle disabled state until email is valid)
            SlotRollActionButton(
                label: "Continue",
                busy: busy,
                enabled: emailIsValid,
                gradient: accentGradient,
                foreground: accentForeground,
                mutedFill: surfaceFill,
                mutedInk: inkPrimary.opacity(0.42)
            ) {
                if emailIsValid {
                    Task { await sendCode() }
                } else {
                    errorMessage = "Enter a valid email address."
                }
            }
            .padding(.top, 14)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: emailIsValid)

            Text("We'll create an account if you don't have one yet.")
                .font(.polar(13))
                .foregroundStyle(inkPrimary.opacity(0.48))
                .multilineTextAlignment(.center)
                .padding(.top, 12)

            if let errorMessage {
                errorBanner(errorMessage)
                if !model.accountStatus.configured {
                    Button("Open Server Setup") {
                        serverError = nil
                        showingServerSheet = true
                    }
                    .font(.polar(13, weight: .semibold))
                    .foregroundStyle(inkPrimary)
                    .padding(.top, 8)
                }
            }
        }
        .onAppear {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                if step == .email {
                    emailFocused = true
                }
            }
        }
    }

    // MARK: Step 2 — Animated Family-Style 6-Digit OTP Input

    private var otpStepView: some View {
        VStack(spacing: 0) {
            Text("We've emailed you a verification code")
                .font(.polar(20, weight: .semibold))
                .tracking(-0.3)
                .foregroundStyle(inkPrimary)
                .multilineTextAlignment(.center)

            Text("Please enter the code we sent to \(email.trimmingCharacters(in: .whitespacesAndNewlines)).")
                .font(.polar(14.5))
                .foregroundStyle(inkPrimary.opacity(0.58))
                .multilineTextAlignment(.center)
                .padding(.top, 6)

            PolarCodeInput(
                code: $code,
                wrong: wrongCode,
                refusedNonce: refusedNonce,
                disabled: busy,
                isLight: isLight,
                ringGradient: accentGradient,
                onChanged: {
                    guard !code.isEmpty else { return }
                    errorMessage = nil
                    if wrongCode { wrongCode = false }
                },
                onComplete: { fullCode in
                    Task { await verifyCode(fullCode) }
                }
            )
            .padding(.top, 28)

            // Resend countdown / verifying line
            HStack(spacing: 6) {
                if busy {
                    ProgressView()
                        .tint(inkPrimary.opacity(0.8))
                        .controlSize(.small)
                    Text("Verifying code…")
                        .foregroundStyle(inkPrimary.opacity(0.72))
                } else {
                    Text("Didn't receive a code?")
                        .foregroundStyle(inkPrimary.opacity(0.52))
                    if resendCountdown > 0 {
                        Text("Resend in \(resendCountdown)s")
                            .foregroundStyle(inkPrimary.opacity(0.7))
                            .monospacedDigit()
                    } else {
                        Button("Resend") {
                            Task { await sendCode() }
                        }
                        .fontWeight(.semibold)
                        .foregroundStyle(inkPrimary)
                        .disabled(busy)
                    }
                }
            }
            .font(.polar(13.5))
            .padding(.top, 22)

            // Refused code crimson pill (reserved slot so nothing shifts)
            ZStack {
                if wrongCode {
                    Text("Oops! That's incorrect.")
                        .font(.polar(13, weight: .semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .background(Color(red: 1.0, green: 0.18, blue: 0.33), in: Capsule())
                        .transition(
                            reduceMotion
                                ? .opacity
                                : .scale(scale: 0.72).combined(with: .opacity)
                        )
                }
            }
            .frame(height: 36)
            .padding(.top, 12)
            .animation(reduceMotion ? .easeOut(duration: 0.14) : .spring(duration: 0.38, bounce: 0.4), value: wrongCode)

            if let errorMessage {
                errorBanner(errorMessage)
            }
        }
    }

    // MARK: Step 3 — Sign In with Another Device

    private var deviceStepView: some View {
        VStack(spacing: 0) {
            Text("Sign in with another device")
                .font(.polar(20, weight: .semibold))
                .tracking(-0.3)
                .foregroundStyle(inkPrimary)

            Text("On a signed-in device, open Settings → Account → Sign In a TV and enter this code.")
                .font(.polar(14.5))
                .foregroundStyle(inkPrimary.opacity(0.58))
                .multilineTextAlignment(.center)
                .padding(.top, 6)

            Group {
                if let req = tvRequest {
                    Text(req.formattedCode)
                        .font(.system(size: 36, weight: .bold, design: .monospaced))
                        .tracking(3)
                        .foregroundStyle(inkPrimary)
                        .textSelection(.enabled)
                        .padding(.top, 22)
                        .padding(.bottom, 12)

                    Button {
                        UIPasteboard.general.string = req.formattedCode
                        PolarHaptics.success()
                        copiedDeviceCode = true
                        Task {
                            try? await Task.sleep(for: .seconds(1.8))
                            copiedDeviceCode = false
                        }
                    } label: {
                        Label(copiedDeviceCode ? "Copied" : "Copy Code", systemImage: copiedDeviceCode ? "checkmark" : "doc.on.doc")
                            .font(.polar(13, weight: .semibold))
                            .foregroundStyle(inkPrimary.opacity(0.88))
                            .padding(.horizontal, 16)
                            .frame(minHeight: 44)
                            .background(surfaceFill, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .padding(.bottom, 16)

                    HStack(spacing: 8) {
                        ProgressView().tint(inkPrimary.opacity(0.7)).controlSize(.small)
                        Text(deviceWaitLabel)
                            .font(.polar(13.5))
                            .foregroundStyle(inkPrimary.opacity(0.6))
                            .monospacedDigit()
                    }
                } else if busy {
                    Text("········")
                        .font(.system(size: 36, weight: .bold, design: .monospaced))
                        .tracking(3)
                        .foregroundStyle(inkPrimary.opacity(0.3))
                        .padding(.vertical, 22)
                } else {
                    SlotRollActionButton(label: "Get a New Code", busy: false, gradient: accentGradient, foreground: accentForeground) {
                        startDeviceCode()
                    }
                    .padding(.top, 24)
                }
            }

            if let errorMessage {
                errorBanner(errorMessage)
            }
        }
    }

    private var deviceWaitLabel: String {
        guard deviceSecondsLeft > 0 else { return "Waiting for approval…" }
        let m = deviceSecondsLeft / 60
        let s = deviceSecondsLeft % 60
        return String(format: "Waiting for approval · expires in %d:%02d", m, s)
    }

    private func errorBanner(_ message: String) -> some View {
        Text(message)
            .font(.polar(13, weight: .medium))
            .foregroundStyle(Color(red: 1.0, green: 0.42, blue: 0.45))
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
                    SecureField("Publishable Key", text: $customKey)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .onChange(of: customKey) { _, _ in serverError = nil }
                } header: {
                    Text("Account Server")
                } footer: {
                    Text("This build has no baked account server URL. Enter your Polarity account server to sign in.")
                }

                if let serverError {
                    Section {
                        Label(serverError, systemImage: "exclamationmark.triangle.fill")
                            .font(.polar(.caption))
                            .foregroundStyle(.red)
                    }
                }

                Section {
                    Button("Save Server") {
                        let urlTrimmed = customURL.trimmingCharacters(in: .whitespacesAndNewlines)
                        let keyTrimmed = customKey.trimmingCharacters(in: .whitespacesAndNewlines)
                        if model.configureAccount(url: urlTrimmed, publishableKey: keyTrimmed) {
                            serverError = nil
                            errorMessage = nil
                            showingServerSheet = false
                        } else {
                            serverError = "Enter a valid HTTPS server URL and publishable key."
                        }
                    }
                    .fontWeight(.semibold)
                    .disabled(
                        customURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                            || customKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    )
                }
            }
            .polarGroupedList()
            .navigationTitle("Server Setup")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { showingServerSheet = false }
                        .foregroundStyle(PolarColors.ink)
                }
            }
        }
    }

    // MARK: Actions

    private func go(to next: Step) {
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

    private func sendCode() async {
        guard model.accountStatus.configured else {
            errorMessage = "Configure an account server first."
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
            errorMessage = error.localizedDescription
        }
        busy = false
    }

    private func verifyCode(_ value: String) async {
        guard !busy else { return }
        busy = true
        errorMessage = nil
        do {
            _ = try await model.verifySignInCode(email: email.trimmingCharacters(in: .whitespacesAndNewlines), code: value)
            cleanup()
            dismiss()
        } catch {
            // Shake the OTP row, clear digits, and pop the crimson refusal pill
            refusedNonce += 1
            wrongCode = true
            code = ""
            let msg = error.localizedDescription
            if !msg.lowercased().contains("invalid") && !msg.lowercased().contains("code") && !msg.lowercased().contains("otp") {
                errorMessage = msg
            }
        }
        busy = false
    }

    private func startDeviceCode() {
        guard model.accountStatus.configured else {
            errorMessage = "Configure an account server first."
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
                startDeviceExpiryTimer(expiresAtMs: req.expiresAtMs)
                busy = false

                while !Task.isCancelled {
                    let preSleepNowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if preSleepNowMs >= req.expiresAtMs {
                        errorMessage = "That code has expired."
                        tvRequest = nil
                        deviceTimerTask?.cancel()
                        return
                    }
                    try? await Task.sleep(for: .seconds(3))
                    if Task.isCancelled { return }
                    let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
                    if nowMs >= req.expiresAtMs {
                        errorMessage = "That code has expired."
                        tvRequest = nil
                        deviceTimerTask?.cancel()
                        return
                    }
                    let claim = try? await model.claimTvSignIn(poll: req.poll)
                    if Task.isCancelled { return }
                    guard let claim else { continue }
                    switch claim {
                    case .pending:
                        continue
                    case .approved:
                        cleanup()
                        dismiss()
                        return
                    case .denied:
                        errorMessage = "The sign-in was denied on the other device."
                        tvRequest = nil
                        deviceTimerTask?.cancel()
                        return
                    case .expired:
                        errorMessage = "That code has expired."
                        tvRequest = nil
                        deviceTimerTask?.cancel()
                        return
                    }
                }
            } catch {
                busy = false
                if !Task.isCancelled {
                    errorMessage = error.localizedDescription
                }
            }
        }
    }

    private func cleanup() {
        pollTask?.cancel()
        deviceTimerTask?.cancel()
        countdownTask?.cancel()
    }
}

// MARK: - Slot-Roll Action Button (`SignInFrame.tsx`)

private struct SlotRollActionButton: View {
    let label: String
    let busy: Bool
    var enabled: Bool = true
    let gradient: LinearGradient
    let foreground: Color
    var mutedFill: Color = Color.white.opacity(0.08)
    var mutedInk: Color = Color.white.opacity(0.45)
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    ProgressView()
                        .tint(foreground)
                        .transition(.asymmetric(insertion: .move(edge: .top).combined(with: .opacity), removal: .move(edge: .top).combined(with: .opacity)))
                } else {
                    Text(label)
                        .font(.polar(16, weight: .semibold))
                        .foregroundStyle(enabled ? foreground : mutedInk)
                        .transition(.asymmetric(insertion: .move(edge: .bottom).combined(with: .opacity), removal: .move(edge: .bottom).combined(with: .opacity)))
                }
            }
            .frame(maxWidth: .infinity)
            .frame(height: 50)
            .background {
                if enabled || busy {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(gradient)
                } else {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(mutedFill)
                }
            }
            .clipped()
            .animation(.easeOut(duration: 0.16), value: busy)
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
    let ringGradient: LinearGradient
    let onChanged: () -> Void
    let onComplete: (String) -> Void

    @FocusState private var isFocused: Bool
    @State private var shakePhase: CGFloat = 0
    @State private var previousLength: Int = 0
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
            // Hidden real TextField for iOS number pad, paste, and "From Mail" OTP AutoFill
            TextField("", text: $code)
                .keyboardType(.numberPad)
                .textContentType(.oneTimeCode)
                .focused($isFocused)
                .opacity(0.01)
                .frame(width: 1, height: 1)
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
                let ink: Color = isLight ? Color(red: 0.114, green: 0.114, blue: 0.122) : .white
                ForEach(0..<cellCount, id: \.self) { index in
                    if index == 3 {
                        RoundedRectangle(cornerRadius: 1)
                            .fill(ink.opacity(0.42))
                            .frame(width: 10, height: 2)
                    }

                    let digit: Character? = index < digits.count ? digits[index] : nil
                    ZStack {
                        RoundedRectangle(cornerRadius: 13, style: .continuous)
                            .fill(
                                wrong && digit != nil
                                    ? Color(red: 1.0, green: 0.18, blue: 0.33).opacity(0.18)
                                    : (isLight ? Color.black.opacity(0.06) : Color.white.opacity(0.08))
                            )

                        // Rolling digit / placeholder 0
                        ZStack {
                            if let digit {
                                Text(String(digit))
                                    .font(.polar(21, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(ink)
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
                                    .foregroundStyle(ink.opacity(0.18))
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
                        .animation(.easeOut(duration: 0.14), value: digit)
                    }
                    .frame(width: 44, height: 50)
                    .clipped()
                    .overlay {
                        // Single sliding spring focus ring moving smoothly from cell to cell
                        if isFocused && index == activeIndex {
                            RoundedRectangle(cornerRadius: 13, style: .continuous)
                                .strokeBorder(
                                    wrong
                                        ? AnyShapeStyle(Color(red: 1.0, green: 0.18, blue: 0.33))
                                        : AnyShapeStyle(ringGradient),
                                    lineWidth: 2.0
                                )
                                .matchedGeometryEffect(id: "otp-ring", in: ringNamespace)
                        }
                    }
                }
            }
            .accessibilityHidden(true)
            .animation(.spring(response: 0.24, dampingFraction: 0.68), value: activeIndex)
            .opacity(disabled ? 0.55 : 1.0)
            .modifier(HorizontalShakeEffect(animatableData: shakePhase))
            .contentShape(Rectangle())
            .onTapGesture {
                isFocused = true
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Verification code")
        .accessibilityValue("\(code.count) of \(cellCount) digits entered")
        .onAppear {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                isFocused = true
            }
        }
        .onChange(of: refusedNonce) { _, _ in
            if !reduceMotion {
                withAnimation(.easeOut(duration: 0.38)) {
                    shakePhase += 1
                }
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
                isFocused = true
            }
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

// MARK: - 8×8 Bayer Ordered-Dithered Chromatic Horizon Artwork (`SignInArtwork.tsx`)

private struct SignInDitherBackdrop: View {
    let accentHex: String
    let isLight: Bool
    @State private var ditherImage: UIImage?

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .top) {
                LinearGradient(
                    colors: [
                        Color(polarHex: accentHex).opacity(isLight ? 0.16 : 0.22),
                        .clear,
                    ],
                    startPoint: .top,
                    endPoint: UnitPoint(x: 0.5, y: 0.32)
                )

                if let ditherImage {
                    Image(uiImage: ditherImage)
                        .interpolation(.none)
                        .resizable()
                        .frame(width: geo.size.width, height: geo.size.height)
                }
            }
            .task(id: "\(Int(geo.size.width))x\(Int(geo.size.height))-\(accentHex)-\(isLight)") {
                let w = max(1, Int(ceil(geo.size.width / 2.0)))
                let h = max(1, Int(ceil(geo.size.height / 2.0)))
                let stops = Self.rgbStops(forHex: accentHex)
                let light = isLight
                ditherImage = await Task.detached(priority: .utility) {
                    Self.renderBayerHorizon(width: w, height: h, stops: stops, isLight: light)
                }.value
            }
        }
        .allowsHitTesting(false)
    }

    private static func rgbStops(forHex hex: String) -> ((Double, Double, Double), (Double, Double, Double), (Double, Double, Double)) {
        let colors = PolarColors.accentSpectrum(forHex: hex)
        func toRGB(_ c: Color) -> (Double, Double, Double) {
            let ui = UIColor(c)
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            ui.getRed(&r, green: &g, blue: &b, alpha: &a)
            return (Double(r), Double(g), Double(b))
        }
        guard colors.count >= 3 else {
            return ((0.30, 0.28, 0.78), (0.42, 0.40, 0.94), (0.68, 0.50, 0.96))
        }
        return (toRGB(colors[0]), toRGB(colors[1]), toRGB(colors[2]))
    }

    nonisolated private static let bayer8: [Int] = [
        0, 32, 8, 40, 2, 34, 10, 42,
        48, 16, 56, 24, 50, 18, 58, 26,
        12, 44, 4, 36, 14, 46, 6, 38,
        60, 28, 52, 20, 62, 30, 54, 22,
        3, 35, 11, 43, 1, 33, 9, 41,
        51, 19, 59, 27, 49, 17, 57, 25,
        15, 47, 7, 39, 13, 45, 5, 37,
        63, 31, 55, 23, 61, 29, 53, 21,
    ]

    nonisolated private static func renderBayerHorizon(
        width w: Int,
        height h: Int,
        stops: ((Double, Double, Double), (Double, Double, Double), (Double, Double, Double)),
        isLight: Bool
    ) -> UIImage? {
        let clampedW = min(w, 420)
        let clampedH = min(h, 640)
        var pixels = [UInt8](repeating: 0, count: clampedW * clampedH * 4)

        let bgR = isLight ? 244.0 : 0.0
        let bgG = isLight ? 244.0 : 0.0
        let bgB = isLight ? 246.0 : 0.0
        let cDeep = stops.0
        let cMain = stops.1
        let cSoft = stops.2
        let peak = isLight ? 0.24 : 0.34
        let levels = 3.0

        var idx = 0
        for y in 0..<clampedH {
            let ny = clampedH > 1 ? Double(y) / Double(clampedH - 1) : 0
            let rowOff = (y & 7) << 3

            for x in 0..<clampedW {
                let nx = clampedW > 1 ? Double(x) / Double(clampedW - 1) : 0
                let edge = abs(nx - 0.5) * 2.0
                let arch = 0.21 + 0.14 * pow(edge, 1.65) + 0.025 * sin(nx * 4.8 + 0.65) + 0.014 * cos(nx * 8.5 - 0.4)
                let tTop = ny < arch ? (1.0 - ny / arch) : 0.0
                let raw = tTop > 0 ? tTop * tTop * (1.15 - 0.15 * tTop) : 0.0

                if raw <= 0 {
                    pixels[idx] = 0
                    pixels[idx + 1] = 0
                    pixels[idx + 2] = 0
                    pixels[idx + 3] = 0
                    idx += 4
                    continue
                }

                let threshold = (Double(bayer8[rowOff + (x & 7)]) + 0.5) / 64.0
                let scaled = min(1.0, max(0.0, raw)) * levels
                let base = floor(scaled)
                let frac = scaled - base
                let step = base + (frac > threshold ? 1.0 : 0.0)
                let amt = (step / levels) * peak

                if amt <= 0 {
                    pixels[idx + 3] = 0
                } else {
                    let huePos = min(1.0, max(0.0, nx * 0.82 + ny * 0.22 + 0.08 * sin(nx * 4.2 - ny * 2.5)))
                    let cr, cg, cb: Double
                    if huePos < 0.5 {
                        let t = huePos * 2.0
                        cr = cDeep.0 + (cMain.0 - cDeep.0) * t
                        cg = cDeep.1 + (cMain.1 - cDeep.1) * t
                        cb = cDeep.2 + (cMain.2 - cDeep.2) * t
                    } else {
                        let t = (huePos - 0.5) * 2.0
                        cr = cMain.0 + (cSoft.0 - cMain.0) * t
                        cg = cMain.1 + (cSoft.1 - cMain.1) * t
                        cb = cMain.2 + (cSoft.2 - cMain.2) * t
                    }
                    pixels[idx] = UInt8(min(255, max(0, bgR + (cr * 255.0 - bgR) * amt)))
                    pixels[idx + 1] = UInt8(min(255, max(0, bgG + (cg * 255.0 - bgG) * amt)))
                    pixels[idx + 2] = UInt8(min(255, max(0, bgB + (cb * 255.0 - bgB) * amt)))
                    pixels[idx + 3] = 255
                }
                idx += 4
            }
        }

        let colorSpace = CGColorSpaceCreateDeviceRGB()
        guard let provider = CGDataProvider(data: Data(pixels) as CFData),
              let cgImage = CGImage(
                width: clampedW,
                height: clampedH,
                bitsPerComponent: 8,
                bitsPerPixel: 32,
                bytesPerRow: clampedW * 4,
                space: colorSpace,
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                provider: provider,
                decode: nil,
                shouldInterpolate: false,
                intent: .defaultIntent
              ) else {
            return nil
        }
        return UIImage(cgImage: cgImage)
    }
}
