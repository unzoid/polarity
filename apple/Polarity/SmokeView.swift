import PolarFFI
import PolarKit
import SwiftUI
import UIKit

struct SmokeView: View {
    private let externalDiagnostics: SmokeDiagnostics?
    @State private var ownedDiagnostics: SmokeDiagnostics
    private let client: PolarClient?

    @Environment(\.polarToast) private var toast
    @Environment(\.polarFontFamily) private var fontFamily
    @Environment(\.polarL10n) private var polarL10n

    private var diagnostics: SmokeDiagnostics {
        externalDiagnostics ?? ownedDiagnostics
    }

    /// Reuses an existing `SmokeDiagnostics` instance and optionally binds `AppModel.client`
    /// so Diagnostics never opens a second live `PolarClient`.
    init(diagnostics: SmokeDiagnostics, client: PolarClient? = nil) {
        self.externalDiagnostics = diagnostics
        self._ownedDiagnostics = State(initialValue: diagnostics)
        self.client = client
    }

    /// Binds directly to `model.client` off-main-actor without instantiating a second `PolarClient`.
    init(model: AppModel) {
        self.externalDiagnostics = nil
        self._ownedDiagnostics = State(initialValue: SmokeDiagnostics(client: model.client))
        self.client = model.client
    }

    private var polaritySansLoadedCount: Int {
        PolarFont.faces.filter { PolarFont.isRegistered("PolaritySans-\($0)") }.count
    }

    private var openDyslexicLoadedCount: Int {
        PolarFont.openDyslexicFaces.filter { PolarFont.isRegistered($0) }.count
    }

    var body: some View {
        List {
            if let error = diagnostics.loadError {
                Section {
                    PolarErrorState(
                        title: PolarL10n.string("apple_diagnostics.unavailableTitle", defaultValue: "Diagnostics Unavailable"),
                        message: CoreDiagnostics.redact(error),
                        retryTitle: L10n.Common.tryAgain,
                        isRetrying: diagnostics.isLoading,
                        onRetry: {
                            diagnostics.refresh(client: client)
                        },
                        compact: true
                    )
                    .accessibilityIdentifier("smoke.error")
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_diagnostics.startupErrorHeader", defaultValue: "Startup Error"))
                }
            } else if let snapshot = diagnostics.snapshot {
                Section {
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.versionLabel", defaultValue: "Version"),
                        value: snapshot.version,
                        monospaced: true
                    )
                        .accessibilityIdentifier("smoke.core.version")
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.targetLabel", defaultValue: "Target"),
                        value: "\(snapshot.targetOS) / \(snapshot.targetArch)"
                    )
                        .accessibilityIdentifier("smoke.core.target")
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.indexSourceLabel", defaultValue: "Index Source"),
                        value: snapshot.indexSource
                    )
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.homeShelvesLabel", defaultValue: "Home Shelves"),
                        value: PolarL10n.shared.formatNumber(snapshot.shelfCount),
                        monospaced: true
                    )
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.secretsVaultLabel", defaultValue: "Secrets Vault"),
                        value: snapshot.secretsPlace
                    )
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.playerOptionsLabel", defaultValue: "Player Options"),
                        value: PolarL10n.shared.formatNumber(snapshot.playerOptionCount),
                        monospaced: true
                    )
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.cratesLabel", defaultValue: "Crates"),
                        value: snapshot.crates.joined(separator: ", ")
                    )
                        .accessibilityIdentifier("smoke.core.crates")
                    if let problem = snapshot.storageProblem, !problem.isEmpty {
                        diagnosticRow(
                            PolarL10n.string("apple_diagnostics.storageWarningLabel", defaultValue: "Storage Warning"),
                            value: PolarL10n.string("apple_diagnostics.reportedValue", defaultValue: "Reported"),
                            valueColor: PolarColors.warning
                        )
                            .accessibilityHint(PolarL10n.string("apple_diagnostics.storageIssueHint", defaultValue: "Storage issue reported"))
                        Text(CoreDiagnostics.redact(problem))
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.warning)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_diagnostics.rustCoreHeader", defaultValue: "Rust Core (UniFFI)"))
                }

                Section {
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.statusLabel", defaultValue: "Status"),
                        value: snapshot.libmpv.summary
                    )
                        .accessibilityIdentifier("smoke.mpv.status")
                    switch snapshot.libmpv {
                    case let .loaded(apiVersion, _, hasLicenseBundle):
                        diagnosticRow(
                            PolarL10n.string("apple_diagnostics.libmpvApiLabel", defaultValue: "libmpv API"),
                            value: apiVersion,
                            monospaced: true
                        )
                        diagnosticRow(
                            PolarL10n.string("apple_diagnostics.lgplNoticesLabel", defaultValue: "LGPL Notices"),
                            value: hasLicenseBundle
                                ? PolarL10n.string("apple_diagnostics.presentValue", defaultValue: "Present")
                                : PolarL10n.string("apple_diagnostics.missingValue", defaultValue: "Missing"),
                            valueColor: hasLicenseBundle ? PolarColors.good : PolarColors.warning
                        )
                    case let .unavailable(reason, fallback):
                        diagnosticRow(
                            PolarL10n.string("apple_diagnostics.fallbackLabel", defaultValue: "Fallback"),
                            value: fallback
                        )
                        Text(CoreDiagnostics.redact(reason))
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkSecondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_diagnostics.videoEngineHeader", defaultValue: "Video Engine (LGPL libmpv)"))
                }

                Section {
                    diagnosticRow(
                        "Polarity Sans",
                        value: PolarL10n.format(
                            "apple_diagnostics.fontWeightsRatio",
                            defaultValue: "%1$lld/%2$lld weights",
                            Int64(polaritySansLoadedCount),
                            Int64(PolarFont.faces.count)
                        ),
                        monospaced: true
                    )
                    diagnosticRow(
                        "OpenDyslexic",
                        value: PolarL10n.format(
                            "apple_diagnostics.fontWeightsRatio",
                            defaultValue: "%1$lld/%2$lld weights",
                            Int64(openDyslexicLoadedCount),
                            Int64(PolarFont.openDyslexicFaces.count)
                        ),
                        monospaced: true
                    )
                    diagnosticRow(
                        PolarL10n.string("apple_diagnostics.activeUiFontLabel", defaultValue: "Active UI Font"),
                        value: fontFamily == .system ? L10n.Common.system : "Polarity Sans"
                    )
                } header: {
                    PolarGroupedSectionHeader(PolarL10n.string("apple_diagnostics.typographyBundleHeader", defaultValue: "Typography & Bundle"))
                }

                Section {
                    Button {
                        UIPasteboard.general.string = redactedSummary(snapshot)
                        PolarHaptics.success()
                        toast?.show(
                            PolarL10n.string("apple_settings.diagnosticsCopiedNotice", defaultValue: "Redacted diagnostics copied to clipboard."),
                            tone: .success
                        )
                    } label: {
                        Label(
                            PolarL10n.string("apple_diagnostics.copyRedactedAction", defaultValue: "Copy Redacted Diagnostics"),
                            systemImage: "doc.on.doc"
                        )
                            .polarText(.headline)
                            .foregroundStyle(PolarColors.ink)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .frame(minHeight: 36)
                    }
                }
            } else {
                Section {
                    HStack(spacing: 12) {
                        PolarSpinner(controlSize: .regular)
                        Text(PolarL10n.string("apple_diagnostics.initializingCore", defaultValue: "Initializing Polarity Core…"))
                            .polarText(.body)
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 6)
                }
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .environment(\.layoutDirection, polarL10n.layoutDirection)
        .navigationTitle(PolarL10n.string("apple_settings.diagnosticsHeader", defaultValue: "Diagnostics"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button(PolarL10n.string("apple_settings.refreshAction", defaultValue: "Refresh")) {
                    PolarHaptics.selection()
                    diagnostics.refresh(client: client)
                }
                .foregroundStyle(PolarColors.ink)
                .disabled(diagnostics.isLoading)
            }
        }
        .refreshable {
            await diagnostics.refreshAsync(client: client)
        }
        .task {
            if let client {
                diagnostics.bind(client: client)
            }
            await diagnostics.refreshAsync(client: client)
        }
    }

    private func diagnosticRow(
        _ title: String,
        value: String,
        valueColor: Color = PolarColors.inkSecondary,
        monospaced: Bool = false
    ) -> some View {
        LabeledContent {
            let valueView = Text(value)
                .polarText(.body)
                .foregroundStyle(valueColor)
                .multilineTextAlignment(.trailing)
            if monospaced {
                valueView.monospacedDigit()
            } else {
                valueView
            }
        } label: {
            Text(title)
                .polarText(.body)
                .foregroundStyle(PolarColors.ink)
        }
    }

    /// Strict AGENTS.md Rule 7 redacted diagnostics summary (no paths, tokens, keys, emails, or LAN addresses).
    private func redactedSummary(_ snapshot: CoreSmokeSnapshot) -> String {
        let raw = [
            "Polarity iOS Diagnostics (Redacted)",
            "Core Version: \(snapshot.version)",
            "Target: \(snapshot.targetOS) / \(snapshot.targetArch)",
            "Index Source: \(snapshot.indexSource)",
            "Home Shelves: \(snapshot.shelfCount)",
            "Secrets Vault: \(snapshot.secretsPlace)",
            "Video Engine: \(snapshot.libmpv.summary)",
            "Fonts: PolaritySans \(polaritySansLoadedCount)/\(PolarFont.faces.count), OpenDyslexic \(openDyslexicLoadedCount)/\(PolarFont.openDyslexicFaces.count)",
        ].joined(separator: "\n")
        return CoreDiagnostics.redact(raw)
    }
}
