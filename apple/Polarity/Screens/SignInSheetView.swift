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

    @Bindable var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.motionReduced) private var reduceMotion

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
    @State private var pollTask: Task<Void, Never>?

    // Optional custom server configuration sheet (for dev/self-hosted builds)
    @State private var showingServerSheet = false
    @State private var customURL = ""
    @State private var customKey = ""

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

    private var accentGradient: LinearGradient {
        LinearGradient(
            colors: [
                Color(red: 0.30, green: 0.28, blue: 0.78),
                PolarColors.accent,
                Color(red: 0.68, green: 0.50, blue: 0.96),
            ],
            startPoint: .leading,
            endPoint: .trailing
        )
    }

    var body: some View {
        ZStack {
            // Flat canvas + 8x8 Bayer ordered-dithered chromatic horizon drape
            Color(red: 0.04, green: 0.04, blue: 0.05)
                .ignoresSafeArea()

            SignInDitherBackdrop()
                .ignoresSafeArea()

            VStack(spacing: 0) {
                // Top navigation row: Back chevron on later steps, quiet Close top-right
                HStack {
                    if step != .email {
                        Button {
                            go(to: .email)
                        } label: {
                            Image(systemName: "chevron.left")
                                .font(.polar(17, weight: .semibold))
                                .foregroundStyle(.white.opacity(0.65))
                                .frame(width: 40, height: 40)
                                .background(Color.white.opacity(0.06), in: Circle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Back")
                        .transition(.opacity)
                    } else {
                        Color.clear.frame(width: 40, height: 40)
                    }

                    Spacer()

                    Button {
                        cleanup()
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.polar(15, weight: .semibold))
                            .foregroundStyle(.white.opacity(0.6))
                            .frame(width: 36, height: 36)
                            .background(Color.white.opacity(0.06), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Close")
                }
                .padding(.horizontal, 18)
                .padding(.top, 12)

                Spacer(minLength: 16)

                // Centered Step Stage with Linear `settle` transition (0.98 -> 1.0)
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
                VStack(spacing: 18) {
                    if step == .email {
                        Button {
                            go(to: .device)
                            startDeviceCode()
                        } label: {
                            HStack(spacing: 7) {
                                Image(systemName: "desktopcomputer")
                                    .font(.polar(14, weight: .medium))
                                Text("Sign In with Another Device")
                                    .font(.polar(14, weight: .medium))
                            }
                            .foregroundStyle(.white.opacity(0.8))
                            .padding(.horizontal, 16)
                            .frame(height: 40)
                            .background(Color.white.opacity(0.07), in: Capsule())
                            .overlay(Capsule().strokeBorder(Color.white.opacity(0.12), lineWidth: 0.75))
                        }
                        .buttonStyle(.plain)
                        .disabled(busy)
                        .transition(.opacity)
                    }

                    HStack(spacing: 8) {
                        Button("Continue Without an Account") {
                            cleanup()
                            dismiss()
                        }
                        if !model.accountStatus.configured {
                            Text("·").foregroundStyle(.white.opacity(0.3))
                            Button("Server Setup") {
                                showingServerSheet = true
                            }
                        }
                    }
                    .font(.polar(13, weight: .medium))
                    .foregroundStyle(.white.opacity(0.45))
                }
                .padding(.bottom, 22)
            }
        }
        .sheet(isPresented: $showingServerSheet) {
            serverSetupSheet
                .presentationDetents([.medium])
                .preferredColorScheme(.dark)
                .tint(PolarColors.accent)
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
            if let path = Bundle.main.path(forResource: "polarity-white", ofType: "png"),
               let img = UIImage(contentsOfFile: path) {
                Image(uiImage: img)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .frame(height: 40)
            } else {
                Text("Polarity")
                    .font(.polar(28, weight: .heavy))
                    .tracking(-0.8)
                    .foregroundStyle(.white)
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
                .fill(PolarColors.accent.opacity(0.18))
                .frame(width: 56, height: 56)
            Image(systemName: systemName)
                .font(.polar(23, weight: .medium))
                .foregroundStyle(Color(red: 0.72, green: 0.66, blue: 1.0))
        }
    }

    // MARK: Step 1 — Email Input with In-Place Helper-to-Continue Swap

    private var emailStepView: some View {
        VStack(spacing: 0) {
            Text("Welcome to Polarity")
                .font(.polar(21, weight: .semibold))
                .tracking(-0.4)
                .foregroundStyle(.white)

            Text("Sign in or sign up to get started.")
                .font(.polar(15))
                .foregroundStyle(.white.opacity(0.52))
                .padding(.top, 6)

            // Soft rounded input with left-to-right purple gradient focus border
            TextField("Email Address", text: $email)
                .font(.polar(16))
                .foregroundStyle(.white)
                .textContentType(.emailAddress)
                .keyboardType(.emailAddress)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.continue)
                .focused($emailFocused)
                .disabled(busy)
                .padding(.horizontal, 16)
                .frame(height: 50)
                .background(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(Color.white.opacity(0.07))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(
                            emailFocused || emailIsValid
                                ? AnyShapeStyle(accentGradient)
                                : AnyShapeStyle(Color.white.opacity(0.12)),
                            lineWidth: emailFocused || emailIsValid ? 1.6 : 1.0
                        )
                )
                .onSubmit {
                    if emailIsValid && !busy {
                        Task { await sendCode() }
                    }
                }
                .onChange(of: email) { _, _ in
                    errorMessage = nil
                }
                .padding(.top, 28)

            // In-place action slot: helper note swaps smoothly for Continue button once email is valid
            ZStack {
                if emailIsValid {
                    SlotRollActionButton(label: "Continue", busy: busy, gradient: accentGradient) {
                        Task { await sendCode() }
                    }
                    .transition(
                        reduceMotion
                            ? .opacity
                            : .asymmetric(
                                insertion: .opacity.combined(with: .offset(y: 16)).combined(with: .scale(scale: 0.97)),
                                removal: .opacity.combined(with: .offset(y: 14)).combined(with: .scale(scale: 0.97))
                            )
                    )
                } else {
                    Text("We'll create an account if you don't have one yet.")
                        .font(.polar(13.5))
                        .foregroundStyle(.white.opacity(0.45))
                        .multilineTextAlignment(.center)
                        .transition(
                            reduceMotion
                                ? .opacity
                                : .opacity.combined(with: .offset(y: -8))
                        )
                }
            }
            .frame(height: 50)
            .padding(.top, 14)
            .animation(.spring(duration: 0.32, bounce: 0.0), value: emailIsValid)

            if let errorMessage {
                errorBanner(errorMessage)
            }
        }
        .onAppear {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                emailFocused = true
            }
        }
    }

    // MARK: Step 2 — Animated Family-Style 6-Digit OTP Input

    private var otpStepView: some View {
        VStack(spacing: 0) {
            Text("We've emailed you a verification code")
                .font(.polar(20, weight: .semibold))
                .tracking(-0.3)
                .foregroundStyle(.white)
                .multilineTextAlignment(.center)

            Text("Please enter the code we sent to \(email.trimmingCharacters(in: .whitespacesAndNewlines)).")
                .font(.polar(14.5))
                .foregroundStyle(.white.opacity(0.55))
                .multilineTextAlignment(.center)
                .padding(.top, 6)

            PolarCodeInput(
                code: $code,
                wrong: wrongCode,
                refusedNonce: refusedNonce,
                disabled: busy,
                ringGradient: accentGradient,
                onChanged: {
                    errorMessage = nil
                    if wrongCode { wrongCode = false }
                },
                onComplete: { fullCode in
                    Task { await verifyCode(fullCode) }
                }
            )
            .padding(.top, 28)

            // Resend countdown line
            HStack(spacing: 4) {
                Text("Didn't receive a code?")
                    .foregroundStyle(.white.opacity(0.48))
                if resendCountdown > 0 {
                    Text("Resend in \(resendCountdown)s")
                        .foregroundStyle(.white.opacity(0.65))
                        .monospacedDigit()
                } else {
                    Button("Resend") {
                        Task { await sendCode() }
                    }
                    .fontWeight(.semibold)
                    .foregroundStyle(.white)
                    .disabled(busy)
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
            .animation(.spring(duration: 0.38, bounce: 0.4), value: wrongCode)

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
                .foregroundStyle(.white)

            Text("On a signed-in device, open Settings → Account → Sign In a TV and enter this code.")
                .font(.polar(14.5))
                .foregroundStyle(.white.opacity(0.54))
                .multilineTextAlignment(.center)
                .padding(.top, 6)

            Group {
                if let req = tvRequest {
                    Text(req.formattedCode)
                        .font(.system(size: 36, weight: .bold, design: .monospaced))
                        .tracking(3)
                        .foregroundStyle(.white)
                        .textSelection(.enabled)
                        .padding(.vertical, 22)

                    HStack(spacing: 8) {
                        ProgressView().tint(.white.opacity(0.7)).controlSize(.small)
                        Text("Waiting for approval…")
                            .font(.polar(13.5))
                            .foregroundStyle(.white.opacity(0.55))
                    }
                } else if busy {
                    Text("········")
                        .font(.system(size: 36, weight: .bold, design: .monospaced))
                        .tracking(3)
                        .foregroundStyle(.white.opacity(0.3))
                        .padding(.vertical, 22)
                } else {
                    SlotRollActionButton(label: "Get a New Code", busy: false, gradient: accentGradient) {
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
                    TextField("https://your-project.supabase.co", text: $customURL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                    SecureField("Publishable Key", text: $customKey)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                } header: {
                    Text("Account Server")
                } footer: {
                    Text("This build has no baked account server URL. Enter your Polarity Supabase server to sign in.")
                }

                Section {
                    Button("Save Server") {
                        if model.configureAccount(url: customURL, publishableKey: customKey) {
                            errorMessage = nil
                            showingServerSheet = false
                        } else {
                            errorMessage = "Enter a valid HTTPS server URL and publishable key."
                        }
                    }
                    .fontWeight(.semibold)
                    .disabled(customURL.trimmingCharacters(in: .whitespaces).isEmpty || customKey.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
            .navigationTitle("Server Setup")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { showingServerSheet = false }
                }
            }
        }
    }

    // MARK: Actions

    private func go(to next: Step) {
        pollTask?.cancel()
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

    private func sendCode() async {
        guard model.accountStatus.configured else {
            errorMessage = "Configure an account server first (tap Server Setup below)."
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
            errorMessage = "Configure an account server first (tap Server Setup below)."
            return
        }
        pollTask?.cancel()
        busy = true
        errorMessage = nil
        pollTask = Task {
            do {
                let req = try await model.startTvSignIn()
                tvRequest = req
                busy = false

                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(3))
                    if Task.isCancelled { return }
                    let nowMs = UInt64(Date().timeIntervalSince1970 * 1000)
                    if nowMs > req.expiresAtMs + 6000 {
                        errorMessage = "That code has expired."
                        tvRequest = nil
                        return
                    }
                    guard let claim = try? await model.claimTvSignIn(poll: req.poll) else { continue }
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
                        return
                    case .expired:
                        errorMessage = "That code has expired."
                        tvRequest = nil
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
        countdownTask?.cancel()
    }
}

// MARK: - Slot-Roll Action Button (`SignInFrame.tsx`)

private struct SlotRollActionButton: View {
    let label: String
    let busy: Bool
    let gradient: LinearGradient
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            ZStack {
                if busy {
                    ProgressView()
                        .tint(.white)
                        .transition(.asymmetric(insertion: .move(edge: .top).combined(with: .opacity), removal: .move(edge: .top).combined(with: .opacity)))
                } else {
                    Text(label)
                        .font(.polar(16, weight: .semibold))
                        .foregroundStyle(.white)
                        .transition(.asymmetric(insertion: .move(edge: .bottom).combined(with: .opacity), removal: .move(edge: .bottom).combined(with: .opacity)))
                }
            }
            .frame(maxWidth: .infinity)
            .frame(height: 50)
            .background(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(gradient)
            )
            .clipped()
            .animation(.easeOut(duration: 0.16), value: busy)
        }
        .buttonStyle(.plain)
        .disabled(busy)
    }
}

// MARK: - Animated Family-Style 6-Digit OTP Input (`src/components/ui/CodeInput.tsx`)

private struct PolarCodeInput: View {
    @Binding var code: String
    let wrong: Bool
    let refusedNonce: Int
    let disabled: Bool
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
                        return
                    }
                    previousLength = oldValue.count
                    onChanged()
                    if filtered.count == cellCount && oldValue.count < cellCount {
                        onComplete(filtered)
                    }
                }

            HStack(spacing: 8) {
                ForEach(0..<cellCount, id: \.self) { index in
                    if index == 3 {
                        RoundedRectangle(cornerRadius: 1)
                            .fill(Color.white.opacity(0.45))
                            .frame(width: 10, height: 2)
                    }

                    let digit: Character? = index < digits.count ? digits[index] : nil
                    ZStack {
                        RoundedRectangle(cornerRadius: 13, style: .continuous)
                            .fill(
                                wrong && digit != nil
                                    ? Color(red: 1.0, green: 0.18, blue: 0.33).opacity(0.18)
                                    : Color.white.opacity(0.08)
                            )

                        // Rolling digit / placeholder 0
                        ZStack {
                            if let digit {
                                Text(String(digit))
                                    .font(.polar(21, weight: .semibold).monospacedDigit())
                                    .foregroundStyle(.white)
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
                                    .foregroundStyle(.white.opacity(0.16))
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
            .animation(.spring(response: 0.24, dampingFraction: 0.68), value: activeIndex)
            .opacity(disabled ? 0.55 : 1.0)
            .modifier(HorizontalShakeEffect(animatableData: shakePhase))
            .contentShape(Rectangle())
            .onTapGesture {
                isFocused = true
            }
        }
        .onAppear {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                isFocused = true
            }
        }
        .onChange(of: refusedNonce) { _, _ in
            guard !reduceMotion else { return }
            withAnimation(.easeOut(duration: 0.38)) {
                shakePhase += 1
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
    @State private var ditherImage: UIImage?

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .top) {
                LinearGradient(
                    colors: [
                        PolarColors.accent.opacity(0.22),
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
            .task(id: "\(Int(geo.size.width))x\(Int(geo.size.height))") {
                let w = max(1, Int(ceil(geo.size.width / 2.0)))
                let h = max(1, Int(ceil(geo.size.height / 2.0)))
                ditherImage = await Task.detached(priority: .utility) {
                    Self.renderBayerHorizon(width: w, height: h)
                }.value
            }
        }
        .allowsHitTesting(false)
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

    nonisolated private static func renderBayerHorizon(width w: Int, height h: Int) -> UIImage? {
        let clampedW = min(w, 420)
        let clampedH = min(h, 640)
        var pixels = [UInt8](repeating: 0, count: clampedW * clampedH * 4)

        let bgR = 10.0, bgG = 10.0, bgB = 13.0
        let cDeep = (0.30, 0.28, 0.78)
        let cMain = (0.42, 0.40, 0.94)
        let cSoft = (0.68, 0.50, 0.96)
        let peak = 0.34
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
