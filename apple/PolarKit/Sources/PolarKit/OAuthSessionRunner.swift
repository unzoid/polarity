#if os(iOS)
import AuthenticationServices
import Foundation
import UIKit

/// Runs native `ASWebAuthenticationSession` OAuth flows for Trakt, Simkl, AniList, and MyAnimeList.
@MainActor
public final class OAuthSessionRunner: NSObject, ASWebAuthenticationPresentationContextProviding {
    public static let shared = OAuthSessionRunner()

    private var activeSession: ASWebAuthenticationSession?
    private var activeContinuation: CheckedContinuation<URL, Error>?
    private var activeSessionID: UInt64 = 0

    public func cancelActiveSession() {
        activeSessionID &+= 1
        activeSession?.cancel()
        activeSession = nil
        if let pending = activeContinuation {
            activeContinuation = nil
            pending.resume(throwing: URLError(.cancelled))
        }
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
                    self.finishActiveSession(sessionID: sessionID, url: nil, error: URLError(.cannotOpenFile))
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
import Foundation

/// tvOS stub: web-browser OAuth is unavailable on tvOS; tvOS uses device-code flows instead.
@MainActor
public final class OAuthSessionRunner {
    public static let shared = OAuthSessionRunner()

    public func cancelActiveSession() {}

    public func authenticate(url: URL, callbackScheme: String) async throws -> URL {
        _ = (url, callbackScheme)
        throw URLError(.unsupportedURL)
    }
}
#endif
