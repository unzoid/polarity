import Foundation
import PolarKit
import SwiftUI
import UIKit

// MARK: - Keyboard Layout Persistence

/// Persisted on-screen keyboard layout matching desktop TV mode (`polar.tvKeyboardLayout`),
/// defaulting to `.abc` on tvOS.
enum TVKeyboardLayout: String, CaseIterable, Sendable {
    case abc
    case qwerty

    var switchButtonLabel: String {
        switch self {
        case .abc: return "QWERTY"
        case .qwerty: return "ABC"
        }
    }

    var toggled: TVKeyboardLayout {
        switch self {
        case .abc: return .qwerty
        case .qwerty: return .abc
        }
    }
}

// MARK: - Borderless Search / Text Field (Underline Rule Only)

/// Borderless tvOS text input field matching desktop `.tv-search-field`:
/// - Height `58pt`, `29pt` semibold `ink` text, blinking `3×32` caret (`steps(1)`, 1.1s period)
/// - `2pt` bottom underline rule ONLY (`white@0.24` resting, `ink` when focused — zero box/stroke)
/// - Selecting opens a hidden UIKit system keyboard bridge for Siri dictation / iPhone Remote typing.
struct TVSearchField: View {
    @Binding var text: String
    var placeholder: String = L10n.Nav.search
    var isSecure: Bool = false
    var isActiveCaret: Bool = true
    var onSubmit: (() -> Void)? = nil
    var onOpenSystemKeyboard: (() -> Void)? = nil

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var isFocused: Bool
    @State private var caretVisible: Bool = true
    @State private var presentingSystemKeyboard: Bool = false

    private let caretAnchorID = "tv-search-field-caret"

    init(
        text: Binding<String>,
        placeholder: String = L10n.Nav.search,
        isSecure: Bool = false,
        isActiveCaret: Bool = true,
        onSubmit: (() -> Void)? = nil,
        onOpenSystemKeyboard: (() -> Void)? = nil
    ) {
        self._text = text
        self.placeholder = placeholder
        self.isSecure = isSecure
        self.isActiveCaret = isActiveCaret
        self.onSubmit = onSubmit
        self.onOpenSystemKeyboard = onOpenSystemKeyboard
    }

    private var displayedText: String {
        if isSecure {
            return String(repeating: "•", count: text.count)
        }
        return text
    }

    var body: some View {
        Button {
            onOpenSystemKeyboard?()
            presentingSystemKeyboard = true
        } label: {
            VStack(spacing: 0) {
                ScrollViewReader { proxy in
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 2) {
                            if text.isEmpty {
                                caretView
                                    .id(caretAnchorID)
                                Text(placeholder)
                                    .font(.polar(29, weight: .semibold, relativeTo: .title3))
                                    .foregroundStyle(TVTheme.ink3)
                                    .lineLimit(1)
                            } else {
                                Text(displayedText)
                                    .font(.polar(29, weight: .semibold, relativeTo: .title3))
                                    .foregroundStyle(TVTheme.ink)
                                    .lineLimit(1)
                                caretView
                                    .id(caretAnchorID)
                            }
                        }
                        .frame(minHeight: 56, alignment: .leading)
                        .padding(.horizontal, 4)
                    }
                    .scrollDisabled(true)
                    .onChange(of: text) { _, _ in
                        caretVisible = true
                        proxy.scrollTo(caretAnchorID, anchor: .trailing)
                    }
                }

                // 2pt bottom underline rule only (never a box or stroke)
                Rectangle()
                    .fill(isFocused ? TVTheme.ink : Color.white.opacity(0.24))
                    .frame(height: 2)
                    .animation(reduceMotion ? nil : TVTheme.focus, value: isFocused)
            }
            .frame(maxWidth: .infinity, minHeight: 58, maxHeight: 58, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(TVSearchFieldButtonStyle())
        .focused($isFocused)
        .background {
            if presentingSystemKeyboard {
                TVSystemKeyboardBridge(
                    text: $text,
                    placeholder: placeholder,
                    isSecure: isSecure,
                    isPresented: $presentingSystemKeyboard,
                    onSubmit: onSubmit
                )
                .frame(width: 1, height: 1)
                .opacity(0.001)
                .accessibilityHidden(true)
            }
        }
        .task(id: "\(reduceMotion)|\(isActiveCaret)") {
            guard isActiveCaret else {
                caretVisible = false
                return
            }
            if reduceMotion {
                caretVisible = true
                return
            }
            caretVisible = true
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 550_000_000)
                guard !Task.isCancelled else { break }
                caretVisible.toggle()
            }
        }
        .accessibilityLabel(placeholder)
        .accessibilityValue(isSecure ? "" : text)
    }

    private var caretView: some View {
        Rectangle()
            .fill(TVTheme.ink)
            .frame(width: 3, height: 32)
            .opacity(caretVisible ? 1 : 0)
            .accessibilityHidden(true)
    }
}

/// Removes tvOS's system button highlight plate on `TVSearchField` so focus is shown
/// cleanly by the 2pt bottom underline rule alone.
private struct TVSearchFieldButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .opacity(configuration.isPressed ? 0.82 : 1.0)
            .focusEffectDisabled()
    }
}

// MARK: - Hidden System Keyboard Bridge (Siri Dictation & Remote Typing)

/// Invisible `UITextField` bridge mounted strictly while the user selects `TVSearchField`.
/// Calling `becomeFirstResponder()` launches tvOS's native dictation and iPhone Remote keyboard
/// without ever showing a visible system white text box in the layout.
private struct TVSystemKeyboardBridge: UIViewRepresentable {
    @Binding var text: String
    let placeholder: String
    let isSecure: Bool
    @Binding var isPresented: Bool
    let onSubmit: (() -> Void)?

    func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    func makeUIView(context: Context) -> UITextField {
        let field = UITextField(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
        field.alpha = 0.01
        field.text = text
        field.placeholder = placeholder
        field.isSecureTextEntry = isSecure
        field.autocorrectionType = .no
        field.autocapitalizationType = .none
        field.returnKeyType = .search
        field.delegate = context.coordinator
        field.addTarget(
            context.coordinator,
            action: #selector(Coordinator.editingChanged(_:)),
            for: .editingChanged
        )
        return field
    }

    func updateUIView(_ uiView: UITextField, context: Context) {
        context.coordinator.parent = self
        if uiView.text != text {
            uiView.text = text
        }
        uiView.placeholder = placeholder
        uiView.isSecureTextEntry = isSecure

        if isPresented, !context.coordinator.didRequestFocus {
            context.coordinator.didRequestFocus = true
            DispatchQueue.main.async {
                guard uiView.window != nil else { return }
                uiView.becomeFirstResponder()
            }
        }
    }

    @MainActor
    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: TVSystemKeyboardBridge
        var didRequestFocus: Bool = false

        init(parent: TVSystemKeyboardBridge) {
            self.parent = parent
        }

        @objc func editingChanged(_ sender: UITextField) {
            let next = sender.text ?? ""
            if parent.text != next {
                parent.text = next
            }
        }

        func textFieldDidEndEditing(_ textField: UITextField, reason: UITextField.DidEndEditingReason) {
            let next = textField.text ?? ""
            if parent.text != next {
                parent.text = next
            }
            parent.isPresented = false
            if reason == .committed {
                parent.onSubmit?()
            }
        }

        func textFieldShouldReturn(_ textField: UITextField) -> Bool {
            textField.resignFirstResponder()
            return true
        }
    }
}

// MARK: - On-Screen Keyboard (Port of src/tv/TvKeyboard.tsx)

/// Borderless 10-foot on-screen keyboard supporting ABC (6 columns, 54pt tall) and QWERTY
/// (10 columns, 48pt tall) layouts persisted under `polar.tvKeyboardLayout`.
struct TVKeyboard: View {
    private static let abcKeys: [String] = Array("abcdefghijklmnopqrstuvwxyz1234567890'-").map(String.init)
    private static let qwertyKeys: [String] = Array("1234567890qwertyuiopasdfghjkl'zxcvbnm-").map(String.init)
    private static let urlExtraKeys: [String] = [":", "/", "."]

    @Binding var text: String
    var maxLength: Int = 60
    var allowCaps: Bool = false
    var urlMode: Bool = false
    var onSubmit: (() -> Void)? = nil

    @AppStorage("polar.tvKeyboardLayout") private var layoutRaw: String = TVKeyboardLayout.abc.rawValue
    @State private var shiftToggled: Bool = false
    @State private var suppressDeleteTapUntil: Date = .distantPast
    @Namespace private var keyboardScope

    init(
        text: Binding<String>,
        maxLength: Int = 60,
        allowCaps: Bool = false,
        urlMode: Bool = false,
        onSubmit: (() -> Void)? = nil
    ) {
        self._text = text
        self.maxLength = maxLength
        self.allowCaps = allowCaps
        self.urlMode = urlMode
        self.onSubmit = onSubmit
    }

    private var layout: TVKeyboardLayout {
        TVKeyboardLayout(rawValue: layoutRaw) ?? .abc
    }

    private var isUppercase: Bool {
        guard allowCaps else { return false }
        let autoCap = text.isEmpty || text.hasSuffix(" ")
        return autoCap != shiftToggled
    }

    private var keys: [String] {
        let base = layout == .qwerty ? Self.qwertyKeys : Self.abcKeys
        return urlMode ? (base + Self.urlExtraKeys) : base
    }

    private var defaultKey: String {
        layout == .qwerty ? "q" : "a"
    }

    private var gridColumns: [GridItem] {
        let count = layout == .qwerty ? 10 : 6
        let minWidth: CGFloat = layout == .qwerty ? 34 : 56
        return Array(
            repeating: GridItem(.flexible(minimum: minWidth), spacing: 8),
            count: count
        )
    }

    private var keyHeight: CGFloat {
        layout == .qwerty ? 48 : 54
    }

    private var functionRowHeight: CGFloat {
        54
    }

    private var characterKeyFont: Font {
        layout == .qwerty
            ? .polar(20, weight: .semibold, relativeTo: .callout)
            : TVTheme.keyFont
    }

    private var functionKeyFont: Font {
        .polar(18, weight: .semibold, relativeTo: .callout)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            functionRow
                .focusSection()

            LazyVGrid(columns: gridColumns, spacing: 8) {
                ForEach(keys, id: \.self) { rawKey in
                    let glyph = isUppercase ? rawKey.uppercased() : rawKey
                    Button {
                        append(glyph)
                    } label: {
                        Text(glyph)
                            .font(characterKeyFont)
                            .frame(maxWidth: .infinity, minHeight: keyHeight, maxHeight: keyHeight)
                    }
                    .buttonStyle(TVKeyButtonStyle(cornerRadius: 11))
                    .prefersDefaultFocus(rawKey == defaultKey, in: keyboardScope)
                    .accessibilityLabel(glyph)
                }
            }
            .focusSection()
        }
        .focusScope(keyboardScope)
    }

    // MARK: - Function Row

    private var functionRow: some View {
        HStack(spacing: 8) {
            if allowCaps {
                Button {
                    shiftToggled.toggle()
                } label: {
                    Image(systemName: isUppercase ? "shift.fill" : "shift")
                        .font(.system(size: 20, weight: .semibold))
                        .frame(maxWidth: .infinity, minHeight: functionRowHeight, maxHeight: functionRowHeight)
                }
                .buttonStyle(TVKeyButtonStyle(cornerRadius: 11))
                .accessibilityLabel(
                    PolarL10n.string("apple_player.tvKeyboardShift", defaultValue: "Shift")
                )
            }

            Button {
                append(" ")
            } label: {
                Text(PolarL10n.string("apple_player.tvKeyboardSpace", defaultValue: "Space"))
                    .font(functionKeyFont)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .frame(maxWidth: .infinity, minHeight: functionRowHeight, maxHeight: functionRowHeight)
            }
            .buttonStyle(TVKeyButtonStyle(cornerRadius: 11))

            Button {
                guard Date() >= suppressDeleteTapUntil else { return }
                eraseLastCharacter()
            } label: {
                Image(systemName: "delete.left")
                    .font(.system(size: 22, weight: .semibold))
                    .frame(maxWidth: .infinity, minHeight: functionRowHeight, maxHeight: functionRowHeight)
            }
            .buttonStyle(TVKeyButtonStyle(cornerRadius: 11))
            .simultaneousGesture(
                LongPressGesture(minimumDuration: 0.45)
                    .onEnded { _ in
                        suppressDeleteTapUntil = Date().addingTimeInterval(0.35)
                        eraseLastWord()
                    }
            )
            .accessibilityLabel(
                PolarL10n.string("apple_player.tvKeyboardDelete", defaultValue: "Delete")
            )

            Button {
                text = ""
                shiftToggled = false
            } label: {
                Text(L10n.Common.clear)
                    .font(functionKeyFont)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .frame(maxWidth: .infinity, minHeight: functionRowHeight, maxHeight: functionRowHeight)
            }
            .buttonStyle(TVKeyButtonStyle(cornerRadius: 11))

            Button {
                layoutRaw = layout.toggled.rawValue
            } label: {
                Text(layout.switchButtonLabel)
                    .font(functionKeyFont)
                    .lineLimit(1)
                    .minimumScaleFactor(0.75)
                    .frame(maxWidth: .infinity, minHeight: functionRowHeight, maxHeight: functionRowHeight)
            }
            .buttonStyle(TVKeyButtonStyle(cornerRadius: 11))
            .accessibilityLabel(
                layout == .qwerty
                    ? PolarL10n.string("apple_player.tvKeyboardSwitchABC", defaultValue: "Switch to A-Z keyboard")
                    : PolarL10n.string("apple_player.tvKeyboardSwitchQWERTY", defaultValue: "Switch to QWERTY keyboard")
            )
        }
    }

    // MARK: - Editing Actions

    private func append(_ value: String) {
        let next = text + value
        if next.count <= maxLength {
            text = next
        } else {
            text = String(next.prefix(maxLength))
        }
        shiftToggled = false
    }

    private func eraseLastCharacter() {
        guard !text.isEmpty else { return }
        text.removeLast()
    }

    private func eraseLastWord() {
        guard !text.isEmpty else { return }
        var updated = text
        while updated.last == " " {
            updated.removeLast()
        }
        if let spaceIdx = updated.lastIndex(of: " ") {
            updated = String(updated[...spaceIdx])
        } else {
            updated = ""
        }
        text = updated
    }
}
