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
                        title: "Diagnostics Unavailable",
                        message: CoreDiagnostics.redact(error),
                        retryTitle: "Try Again",
                        isRetrying: diagnostics.isLoading,
                        onRetry: {
                            diagnostics.refresh(client: client)
                        },
                        compact: true
                    )
                    .accessibilityIdentifier("smoke.error")
                } header: {
                    PolarGroupedSectionHeader("Startup Error")
                }
            } else if let snapshot = diagnostics.snapshot {
                Section {
                    diagnosticRow("Version", value: snapshot.version, monospaced: true)
                        .accessibilityIdentifier("smoke.core.version")
                    diagnosticRow("Target", value: "\(snapshot.targetOS) / \(snapshot.targetArch)")
                        .accessibilityIdentifier("smoke.core.target")
                    diagnosticRow("Index Source", value: snapshot.indexSource)
                    diagnosticRow("Home Shelves", value: "\(snapshot.shelfCount)", monospaced: true)
                    diagnosticRow("Secrets Vault", value: snapshot.secretsPlace)
                    diagnosticRow("Player Options", value: "\(snapshot.playerOptionCount)", monospaced: true)
                    diagnosticRow("Crates", value: snapshot.crates.joined(separator: ", "))
                        .accessibilityIdentifier("smoke.core.crates")
                    if let problem = snapshot.storageProblem, !problem.isEmpty {
                        diagnosticRow("Storage Warning", value: "Reported", valueColor: PolarColors.warning)
                            .accessibilityHint("Storage issue reported")
                        Text(CoreDiagnostics.redact(problem))
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.warning)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } header: {
                    PolarGroupedSectionHeader("Rust Core (UniFFI)")
                }

                Section {
                    diagnosticRow("Status", value: snapshot.libmpv.summary)
                        .accessibilityIdentifier("smoke.mpv.status")
                    switch snapshot.libmpv {
                    case let .loaded(apiVersion, _, hasLicenseBundle):
                        diagnosticRow("libmpv API", value: apiVersion, monospaced: true)
                        diagnosticRow(
                            "LGPL Notices",
                            value: hasLicenseBundle ? "Present" : "Missing",
                            valueColor: hasLicenseBundle ? PolarColors.good : PolarColors.warning
                        )
                    case let .unavailable(reason, fallback):
                        diagnosticRow("Fallback", value: fallback)
                        Text(CoreDiagnostics.redact(reason))
                            .polarText(.caption)
                            .foregroundStyle(PolarColors.inkSecondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                } header: {
                    PolarGroupedSectionHeader("Video Engine (LGPL libmpv)")
                }

                Section {
                    diagnosticRow(
                        "Polarity Sans",
                        value: "\(polaritySansLoadedCount)/\(PolarFont.faces.count) weights",
                        monospaced: true
                    )
                    diagnosticRow(
                        "OpenDyslexic",
                        value: "\(openDyslexicLoadedCount)/\(PolarFont.openDyslexicFaces.count) weights",
                        monospaced: true
                    )
                    diagnosticRow(
                        "Active UI Font",
                        value: fontFamily == .system ? "System" : "Polarity Sans"
                    )
                } header: {
                    PolarGroupedSectionHeader("Typography & Bundle")
                }

                Section {
                    Button {
                        UIPasteboard.general.string = redactedSummary(snapshot)
                        PolarHaptics.success()
                        toast?.show("Redacted diagnostics copied.", tone: .success)
                    } label: {
                        Label("Copy Redacted Diagnostics", systemImage: "doc.on.doc")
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
                        Text("Initializing Polarity Core…")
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
        .navigationTitle("Diagnostics")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("Refresh") {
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
