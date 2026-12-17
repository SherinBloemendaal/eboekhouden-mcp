import AppKit
import EbMcpKit
import SwiftUI

/// An export of Akkoord or Verzoeken: busy while it writes, then the path or what went wrong.
@Observable
final class Exporter {
    private(set) var exporting = false
    private(set) var path: String?
    private(set) var error: String?

    func run(_ write: @escaping () async throws -> String) {
        guard !exporting else { return }
        exporting = true
        Task {
            do {
                path = try await write()
                error = nil
            } catch {
                path = nil
                self.error = message(of: error)
            }
            exporting = false
        }
    }

    func reveal() {
        guard let path else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
    }

    func close() {
        path = nil
        error = nil
    }
}

/// Where the export went, with a word on what it holds; or why it did not work.
struct ExportNote: View {
    let exporter: Exporter
    let warning: String

    var body: some View {
        VStack(spacing: 0) {
            if let path = exporter.path {
                Note(text: "Export opgeslagen in \(path). \(warning)", tone: .ok) {
                    Button("Toon in Finder") { exporter.reveal() }
                    Button("Sluiten") { exporter.close() }
                }
                .padding([.horizontal, .top], 16)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
            if let error = exporter.error {
                Note(text: error, tone: .bad) {
                    Button("Sluiten") { exporter.close() }
                }
                .padding([.horizontal, .top], 16)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .animation(.easeOut(duration: 0.2), value: exporter.path)
        .animation(.easeOut(duration: 0.2), value: exporter.error)
    }
}
