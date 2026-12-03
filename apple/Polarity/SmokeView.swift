import PolarKit
import SwiftUI
import UIKit

struct SmokeView: View {
    @Bindable var diagnostics: SmokeDiagnostics
    @Environment(\.polarToast) private var toast

    private var polaritySansLoadedCount: Int {
        PolarFont.faces.filter { PolarFont.isRegistered("PolaritySans-\($0)") }.count
    }

    private var openDyslexicLoadedCount: Int {
        PolarFont.openDyslexicFaces.filter { PolarFont.isRegistered($0) }.count
    }

    var body: some View {
        List {
            if let error = diagnostics.loadError {
                Section("Startup Error") {
                    Text(error)
                        .foregroundStyle(PolarColors.danger)
                        .accessibilityIdentifier("smoke.error")
                }
            } else if let snapshot = diagnostics.snapshot {
                Section("Rust Core (UniFFI)") {
                    LabeledContent("Version", value: snapshot.version)
                        .accessibilityIdentifier("smoke.core.version")
                    LabeledContent("Target", value: "\(snapshot.targetOS) / \(snapshot.targetArch)")
                        .accessibilityIdentifier("smoke.core.target")
                    LabeledContent("Index Source", value: snapshot.indexSource)
                    LabeledContent("Home Shelves", value: "\(snapshot.shelfCount)")
                    LabeledContent("Secrets Vault", value: snapshot.secretsPlace)
                    LabeledContent("Player Options", value: "\(snapshot.playerOptionCount)")
                    LabeledContent("Crates", value: snapshot.crates.joined(separator: ", "))
                        .accessibilityIdentifier("smoke.core.crates")
                    if let problem = snapshot.storageProblem {
                        LabeledContent("Storage Warning", value: "Reported (see logs)")
                            .foregroundStyle(PolarColors.warning)
                            .accessibilityHint(problem.isEmpty ? "" : "Storage issue reported")
                    }
                }

                Section("Video Engine (LGPL libmpv)") {
                    LabeledContent("Status", value: snapshot.libmpv.summary)
                        .accessibilityIdentifier("smoke.mpv.status")
                    switch snapshot.libmpv {
                    case let .loaded(apiVersion, _, hasLicenseBundle):
                        LabeledContent("libmpv API", value: apiVersion)
                        LabeledContent("LGPL Notices", value: hasLicenseBundle ? "Present" : "Missing")
                    case let .unavailable(reason, fallback):
                        LabeledContent("Fallback", value: fallback)
                        Text(reason)
                            .font(.polar(.footnote))
                            .foregroundStyle(.secondary)
                    }
                }

                Section("Typography & Bundle") {
                    LabeledContent("Polarity Sans", value: "\(polaritySansLoadedCount)/\(PolarFont.faces.count) weights")
                    LabeledContent("OpenDyslexic", value: "\(openDyslexicLoadedCount)/\(PolarFont.openDyslexicFaces.count) weights")
                    LabeledContent("Active UI Font", value: PolarFont.activeFamily == .system ? "System" : "Polarity Sans")
                }

                Section {
                    Button {
                        UIPasteboard.general.string = redactedSummary(snapshot)
                        PolarHaptics.success()
                        toast?.show("Redacted diagnostics copied.", tone: .success)
                    } label: {
                        Label("Copy Redacted Diagnostics", systemImage: "doc.on.doc")
                    }
                }
            } else {
                Section {
                    HStack(spacing: 12) {
                        ProgressView()
                        Text("Initializing Polarity Core…")
                            .font(.polar(.subheadline))
                            .foregroundStyle(PolarColors.inkSecondary)
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .polarGroupedList()
        .navigationTitle("Diagnostics")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("Refresh") {
                    PolarHaptics.selection()
                    diagnostics.refresh()
                }
                .foregroundStyle(PolarColors.ink)
            }
        }
        .task {
            diagnostics.refresh()
        }
    }

    /// Strict AGENTS.md Rule 10 redacted diagnostics summary (no paths, tokens, keys, emails, or LAN addresses).
    private func redactedSummary(_ snapshot: CoreSmokeSnapshot) -> String {
        [
            "Polarity iOS Diagnostics (Redacted)",
            "Core Version: \(snapshot.version)",
            "Target: \(snapshot.targetOS) / \(snapshot.targetArch)",
            "Index Source: \(snapshot.indexSource)",
            "Home Shelves: \(snapshot.shelfCount)",
            "Secrets Vault: \(snapshot.secretsPlace)",
            "Video Engine: \(snapshot.libmpv.summary)",
            "Fonts: PolaritySans \(polaritySansLoadedCount)/\(PolarFont.faces.count), OpenDyslexic \(openDyslexicLoadedCount)/\(PolarFont.openDyslexicFaces.count)",
        ].joined(separator: "\n")
    }
}
