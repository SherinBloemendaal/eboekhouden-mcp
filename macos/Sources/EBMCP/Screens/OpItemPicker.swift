import AppKit
import EbMcpKit
import SwiftUI

/// The 1Password item picker: asks `op` for the Login items once, then filters them as you type. e-Boekhouden items
/// come first. Arrows and Return pick, Escape closes the list.
struct OpItemPicker: View {
    let app: AppModel
    let current: String?
    let pick: (OpItem) -> Void
    let close: () -> Void

    @State private var items: [OpItem] = []
    @State private var loading = true
    @State private var failure: OpListError?
    @State private var query = ""
    @State private var active: String?
    @FocusState private var searching: Bool

    var body: some View {
        ZStack {
            if loading {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("1Password vraagt om toestemming…").foregroundStyle(.secondary)
                }
                .padding(24)
                .transition(.opacity)
            } else if let failure {
                errorView(failure).transition(.opacity)
            } else {
                list.transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.2), value: loading)
        .frame(width: 400)
        .task { await load() }
        .onExitCommand(perform: close)
    }

    private func errorView(_ failure: OpListError) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Note(text: AccountTexts.opError(failure), tone: .warn)
            HStack {
                if failure == .Missing {
                    Button("Installatie-uitleg", systemImage: "arrow.up.right.square") {
                        if let url = URL(string: opCliInstallUrl()) { NSWorkspace.shared.open(url) }
                    }
                }
                Button(failure == .Missing ? "Opnieuw zoeken" : "Opnieuw proberen", systemImage: "arrow.clockwise") {
                    Task { await load() }
                }
            }
            .controlSize(.small)
        }
        .padding(14)
    }

    private var groups: (suggested: [OpItem], other: [OpItem]) { AccountTexts.filter(items, query: query) }
    private var rows: [OpItem] { groups.suggested + groups.other }

    private var list: some View {
        VStack(spacing: 0) {
            TextField("Zoek in 1Password", text: $query)
                .textFieldStyle(.roundedBorder)
                .focused($searching)
                .padding(10)
                .onKeyPress(.downArrow) { move(1); return .handled }
                .onKeyPress(.upArrow) { move(-1); return .handled }
                .onSubmit {
                    if let item = rows.first(where: { $0.reference == active }) ?? rows.first { pick(item) }
                }
                .onChange(of: query) { _, _ in active = rows.first?.reference }
            ScrollViewReader { proxy in
                List(selection: $active) {
                    if !groups.suggested.isEmpty {
                        Section("Voor e-Boekhouden") { ForEach(groups.suggested, id: \.reference, content: row) }
                    }
                    if !groups.other.isEmpty {
                        Section(groups.suggested.isEmpty ? "Logins" : "Andere logins") { ForEach(groups.other, id: \.reference, content: row) }
                    }
                }
                .listStyle(.inset)
                .overlay {
                    if rows.isEmpty {
                        Text(items.isEmpty ? "Geen logins in 1Password" : "Niets gevonden voor \"\(query)\"")
                            .foregroundStyle(.secondary)
                            .transition(.opacity)
                    }
                }
                .onChange(of: active) { _, id in
                    if let id { withAnimation(.easeOut(duration: 0.15)) { proxy.scrollTo(id) } }
                }
                .contextMenu(forSelectionType: String.self) { _ in } primaryAction: { ids in
                    if let id = ids.first, let item = items.first(where: { $0.reference == id }) { pick(item) }
                }
            }
            .frame(height: 300)
            Divider()
            Text("\(rows.count) van \(items.count) logins · ↑↓ en Return om te kiezen")
                .font(.caption)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
        }
    }

    private func row(_ item: OpItem) -> some View {
        HStack(spacing: 10) {
            PickerSign(name: "key.fill")
            VStack(alignment: .leading, spacing: 1) {
                Text(item.title.isEmpty ? "Zonder titel" : item.title).lineLimit(1)
                Text(item.username.isEmpty ? "Geen gebruikersnaam" : item.username).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 6)
            if !item.vault.isEmpty { Chip(text: item.vault) }
            PickerSign(name: "checkmark")
                .opacity(item.reference == current ? 1 : 0)
        }
        .tag(item.reference)
        .id(item.reference)
    }

    private func move(_ delta: Int) {
        guard !rows.isEmpty else { return }
        let index = rows.firstIndex { $0.reference == active } ?? -delta
        active = rows[(index + delta + rows.count) % rows.count].reference
    }

    private func load() async {
        loading = true
        failure = nil
        // Listing the items may show 1Password's prompt, which takes the focus.
        defer { Refocus.afterPrompt() }
        do {
            items = try await app.core.opItems()
            active = rows.first { $0.reference == current }?.reference ?? rows.first?.reference
            loading = false
            searching = true
        } catch let error as OpListError {
            failure = error
            loading = false
        } catch {
            failure = .Other(message: message(of: error))
            loading = false
        }
    }
}

/// A sign of a row in the accent colour, and in the colour of the row on one that is chosen: blue on blue does not show.
private struct PickerSign: View {
    let name: String
    @Environment(\.backgroundProminence) private var prominence

    var body: some View {
        Image(systemName: name).foregroundStyle(prominence == .increased ? AnyShapeStyle(.primary) : AnyShapeStyle(.tint))
    }
}
