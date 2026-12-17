import AppKit
import EbMcpKit
import PDFKit
import SwiftUI

/// The file of a proposal: its name and size, a preview of a PDF or an image, and the way to open it.
struct FilePreviewView: View {
    let app: AppModel
    let id: UInt64
    let file: Attachment
    @State private var preview: FilePreview?
    @State private var error: String?
    @State private var opening: Bool?
    @State private var loading = false

    private var kind: Kind? {
        if file.kind == "application/pdf" { return .pdf }
        return file.kind?.hasPrefix("image/") == true ? .image : nil
    }

    enum Kind { case pdf, image }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: "doc").foregroundStyle(.secondary)
                Text(file.name).lineLimit(1).truncationMode(.middle).help(file.path).textSelection(.enabled)
                Text(ApprovalTexts.size(file.size)).foregroundStyle(.secondary).monospacedDigit()
                Spacer()
                // Only a PDF or an image is handed to its own app: opening anything else could run it.
                if file.openable {
                    Button { open(reveal: false) } label: { BusyLabel(title: "Openen", busy: opening == false) }
                        .disabled(opening != nil)
                }
                Button { open(reveal: true) } label: { BusyLabel(title: "Toon in Finder", busy: opening == true) }
                    .disabled(opening != nil)
            }
            .controlSize(.small)
            if preview?.changed == true {
                Note(text: "Het bestand op deze computer is gewijzigd of weg sinds het voorstel. Je ziet hier de versie van toen: die gaat na Goedkeuren naar e-Boekhouden.", tone: .warn)
                    .transition(.opacity)
            }
            if let error {
                Note(text: error, tone: .bad).transition(.opacity)
            }
            Group {
                if let data = preview?.data, kind == .image, let image = NSImage(data: data) {
                    Image(nsImage: image).resizable().scaledToFit().frame(maxHeight: 420)
                } else if let data = preview?.data, kind == .pdf, let document = PDFDocument(data: data) {
                    PdfView(document: document).frame(height: 420)
                } else if let hint {
                    Text(hint)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 80)
                }
            }
            .background(.fill.quinary, in: .rect(cornerRadius: 8))
            .clipShape(.rect(cornerRadius: 8))
            .transition(.opacity)
        }
        .animation(.easeOut(duration: 0.2), value: preview?.changed)
        .animation(.easeOut(duration: 0.2), value: error)
        .task(id: "\(id) \(file.path)") { await load() }
    }

    /// What stands in the place of the preview while there is none; nothing after a failed load (its error shows).
    private var hint: String? {
        if kind == nil {
            return "Van dit soort bestand is geen voorbeeld; \(file.openable ? "open het om het te bekijken" : "bekijk het in zijn map")."
        }
        if preview != nil {
            return "Dit voorbeeld kan hier niet worden getoond; \(file.openable ? "open het bestand om het te bekijken" : "bekijk het bestand in zijn map")."
        }
        return loading ? "Voorbeeld laden…" : nil
    }

    private func load() async {
        preview = nil
        error = nil
        guard kind != nil else { return }
        loading = true
        defer { loading = false }
        let core = app.core
        let id = id
        do {
            preview = try await Task.detached { try core.approvalFile(id: id) }.value
        } catch {
            self.error = message(of: error)
        }
    }

    /// The core checks the path and hands it back; the system opens it or shows it in Finder.
    private func open(reveal: Bool) {
        error = nil
        opening = reveal
        defer { opening = nil }
        do {
            let path = try app.core.approvalFilePath(id: id, reveal: reveal)
            let url = URL(fileURLWithPath: path)
            if reveal {
                NSWorkspace.shared.activateFileViewerSelecting([url])
            } else {
                NSWorkspace.shared.open(url)
            }
        } catch {
            self.error = message(of: error)
        }
    }
}

struct PdfView: NSViewRepresentable {
    let document: PDFDocument

    func makeNSView(context: Context) -> PDFView {
        let view = PDFView()
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.document = document
        return view
    }

    func updateNSView(_ view: PDFView, context: Context) {
        if view.document !== document { view.document = document }
    }
}
