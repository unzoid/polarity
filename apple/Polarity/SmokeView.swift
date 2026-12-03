import PolarKit
import SwiftUI

struct SmokeView: View {
    @Bindable var diagnostics: SmokeDiagnostics

    var body: some View {
        List {
            if let error = diagnostics.loadError {
                Section("Startup Error") {
                    Text(error)
                        .foregroundStyle(.red)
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
                        LabeledContent("Storage Problem", value: problem)
                            .foregroundStyle(.orange)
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
            } else {
                Section {
                    ProgressView("Initializing Polarity Core…")
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle("Diagnostics")
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Button("Refresh") {
                    diagnostics.refresh()
                }
            }
        }
        .task {
            diagnostics.refresh()
        }
    }
}
