import Foundation

/// Localized errors thrown by `OAuthSessionRunner` when browser OAuth cannot start or is unsupported.
public enum OAuthSessionError: LocalizedError, Sendable {
    case cannotStartSession
    case unsupportedPlatform

    public var errorDescription: String? {
        switch self {
        case .cannotStartSession:
            PolarL10n.string("apple_settings.oauthCannotStart", defaultValue: "Couldn't open the sign-in browser.")
        case .unsupportedPlatform:
            PolarL10n.string("apple_settings.oauthUnsupported", defaultValue: "Web sign-in isn't available on this device.")
        }
    }
}

#if os(iOS)
import AuthenticationServices
import UIKit

/// Runs native `ASWebAuthenticationSession` OAuth flows for Trakt, Simkl, AniList, and MyAnimeList.
@MainActor
public final class OAuthSessionRunner: NSObject, ASWebAuthenticationPresentationContextProviding {
    public static let shared = OAuthSessionRunner()

    private var activeSession: ASWebAuthenticationSession?
    private var activeContinuation: CheckedContinuation<URL, Error>?
    private var activeSessionID: UInt64 = 0

    /// `true` while an interactive OAuth sheet is currently presented or awaiting callback.
    public var isAuthenticating: Bool {
        activeSession != nil || activeContinuation != nil
    }

    public func cancelActiveSession() {
        activeSessionID &+= 1
        let session = activeSession
        activeSession = nil
        session?.cancel()
        if let pending = activeContinuation {
            activeContinuation = nil
            pending.resume(throwing: URLError(.cancelled))
        }
    }

    /// Delivers a custom-scheme callback URL (e.g. `polarity://oauth/...`) received via `.onOpenURL`
    /// if an active OAuth session is waiting on a continuation. Returns `true` if handled.
    @discardableResult
    public func handleExternalCallback(_ url: URL) -> Bool {
        guard activeContinuation != nil else { return false }
        let sessionID = activeSessionID
        activeSession?.cancel()
        finishActiveSession(sessionID: sessionID, url: url, error: nil)
        return true
    }

    private func cancelSession(sessionID: UInt64) {
        guard sessionID == activeSessionID else { return }
        cancelActiveSession()
    }

    private func finishActiveSession(sessionID: UInt64, url: URL?, error: (any Error)?) {
        guard sessionID == activeSessionID else { return }
        activeSession = nil
        guard let continuation = activeContinuation else { return }
        activeContinuation = nil
        if let url {
            continuation.resume(returning: url)
        } else if let error {
            continuation.resume(throwing: error)
        } else {
            continuation.resume(throwing: URLError(.cancelled))
        }
    }

    public func authenticate(url: URL, callbackScheme: String) async throws -> URL {
        cancelActiveSession()
        activeSessionID &+= 1
        let sessionID = activeSessionID
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                guard self.activeSessionID == sessionID, !Task.isCancelled else {
                    continuation.resume(throwing: URLError(.cancelled))
                    return
                }
                self.activeContinuation = continuation
                let session = Self.makeSession(
                    url: url,
                    callbackScheme: callbackScheme
                ) { [weak self] callbackURL, error in
                    Task { @MainActor in
                        self?.finishActiveSession(sessionID: sessionID, url: callbackURL, error: error)
                    }
                }
                session.presentationContextProvider = self
                session.prefersEphemeralWebBrowserSession = false
                self.activeSession = session
                if !session.start() {
                    self.finishActiveSession(sessionID: sessionID, url: nil, error: OAuthSessionError.cannotStartSession)
                }
            }
        } onCancel: {
            Task { @MainActor in
                OAuthSessionRunner.shared.cancelSession(sessionID: sessionID)
            }
        }
    }

    /// Creates `ASWebAuthenticationSession` outside `@MainActor` isolation so its ObjC completion
    /// handler never inherits a Swift 6 main-actor assertion if invoked off-main.
    private nonisolated static func makeSession(
        url: URL,
        callbackScheme: String,
        completion: @escaping @Sendable (URL?, (any Error)?) -> Void
    ) -> ASWebAuthenticationSession {
        ASWebAuthenticationSession(
            url: url,
            callbackURLScheme: callbackScheme,
            completionHandler: completion
        )
    }

    public func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let activeScenes = scenes.filter { $0.activationState == .foregroundActive }
        if let window = activeScenes.flatMap(\.windows).first(where: \.isKeyWindow) {
            return window
        }
        if let window = activeScenes.first?.windows.first {
            return window
        }
        let inactiveScenes = scenes.filter { $0.activationState == .foregroundInactive }
        if let window = inactiveScenes.flatMap(\.windows).first(where: \.isKeyWindow) {
            return window
        }
        if let window = scenes.flatMap(\.windows).first(where: \.isKeyWindow) {
            return window
        }
        if let window = scenes.first?.windows.first {
            return window
        }
        return ASPresentationAnchor()
    }
}
#else
/// tvOS stub: web-browser OAuth is unavailable on tvOS; tvOS uses device-code flows instead.
@MainActor
public final class OAuthSessionRunner {
    public static let shared = OAuthSessionRunner()

    public var isAuthenticating: Bool { false }

    public func cancelActiveSession() {}

    @discardableResult
    public func handleExternalCallback(_ url: URL) -> Bool {
        _ = url
        return false
    }

    public func authenticate(url: URL, callbackScheme: String) async throws -> URL {
        _ = (url, callbackScheme)
        throw OAuthSessionError.unsupportedPlatform
    }
}
#endif
