import AppKit
import EbMcpKit
import SwiftUI

/// An export of Akkoord or Verzoeken: busy while it writes, then the path or what went wrong.
@Observable
final class Exporter {
    private(set) var exporting = false
    private(set) var path: String?
    private(set) var error: String?
    private(set) var revealing = false
    private(set) var revealError: String?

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

    /// Shows the export in Finder, through the core: it hands back only a path it wrote itself.
    func reveal(_ core: EbMcp) {
        guard let path, !revealing else { return }
        revealing = true
        revealError = nil
        Task {
            do {
                let checked = try await Task.detached { try core.exportPath(path: path) }.value
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: checked)])
            } catch {
                revealError = message(of: error)
            }
            revealing = false
        }
    }

    func close() {
        path = nil
        error = nil
        revealError = nil
    }
}

/// Where the export went, with a word on what it holds; or why it did not work.
struct ExportNote: View {
    let core: EbMcp
    let exporter: Exporter
    let warning: String
    /// As in `Banners`.
    var narrow = false

    var body: some View {
        VStack(spacing: 0) {
            if let path = exporter.path {
                Note(text: "Export opgeslagen in \(path). \(warning)", tone: .ok, narrow: narrow) {
                    Button { exporter.reveal(core) } label: { BusyLabel(title: "Toon in Finder", busy: exporter.revealing) }
                        .disabled(exporter.revealing)
                    Button("Sluiten") { exporter.close() }
                }
                .padding([.horizontal, .top], 16)
                .transition(Motion.slide(.top))
            }
            if let error = exporter.revealError {
                Note(text: error, tone: .bad, narrow: narrow)
                    .padding([.horizontal, .top], 16)
                    .transition(Motion.slide(.top))
            }
            if let error = exporter.error {
                Note(text: error, tone: .bad, narrow: narrow) {
                    Button("Sluiten") { exporter.close() }
                }
                .padding([.horizontal, .top], 16)
                .transition(Motion.slide(.top))
            }
        }
        .animation(.easeOut(duration: 0.2), value: exporter.path)
        .animation(.easeOut(duration: 0.2), value: exporter.error)
        .animation(.easeOut(duration: 0.2), value: exporter.revealError)
    }
}
