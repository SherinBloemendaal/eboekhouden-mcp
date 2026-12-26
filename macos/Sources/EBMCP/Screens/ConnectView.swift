import AppKit
import EbMcpKit
import SwiftUI

/// The names and words of the MCP clients, as `src/lib/connect.ts` has them.
enum Clients {
    static func name(_ client: McpClient) -> String {
        switch client {
        case .claude: "Claude"
        case .claudeCode: "Claude Code"
        case .cursor: "Cursor"
        case .codex: "Codex"
        }
    }

    /// The server's name in each client's config. Claude Code and Codex only take letters, digits, - and _.
    static func server(_ client: McpClient) -> String {
        switch client {
        case .claude, .cursor: "e-Boekhouden MCP"
        case .claudeCode, .codex: "e-boekhouden"
        }
    }

    /// Clients that start the bridge, so their config holds no token.
    static func usesBridge(_ client: McpClient) -> Bool {
        client == .claude || client == .codex
    }

    static func state(_ state: LinkState) -> String {
        switch state {
        case .notLinked: "Niet gekoppeld"
        case .linked: "Gekoppeld"
        case .stale: "Oud token · opnieuw schrijven"
        case .broken: "Bestand is kapot"
        }
    }

    /// What the user does after linking, in the banner.
    static func after(_ client: McpClient) -> String {
        switch client {
        case .claude: "Start Claude opnieuw om e-Boekhouden MCP te zien."
        case .claudeCode: "Nieuwe Claude Code-sessies zien e-boekhouden meteen."
        case .cursor: "Cursor pakt de wijziging meestal zelf op; anders even opnieuw starten."
        case .codex: "Start Codex opnieuw om e-boekhouden te zien."
        }
    }

    /// What the user does after linking, in the sheet.
    static func restart(_ client: McpClient) -> String {
        switch client {
        case .claude: "Start Claude daarna opnieuw; Claude leest het bestand alleen bij de start."
        case .claudeCode: "Start een nieuwe Claude Code-sessie; lopende sessies zien de server pas na een herstart."
        case .cursor: "Cursor pakt de wijziging meestal zelf op."
        case .codex: "Start Codex daarna opnieuw; Codex leest config.toml alleen bij de start."
        }
    }

    static func others(_ count: Int) -> String {
        switch count {
        case 0: "geen andere servers"
        case 1: "1 andere server"
        default: "\(count) andere servers"
        }
    }

    static func masked(_ tail: String) -> String {
        tail.isEmpty ? "••••••••••••" : "••••••••••••\(tail)"
    }
}

/// Koppelen: the local MCP server, and the AI clients EB MCP writes itself into.
struct ConnectView: View {
    let app: AppModel
    @State private var clients: [ClientStatus] = []
    @State private var shownToken: String?
    @State private var copied: String?
    @State private var confirming: ConnectPreview?
    @State private var failure: ConnectTexts.Failed?
    @State private var done: McpClient?
    @State private var renewing = false
    @State private var unlinking: McpClient?
    @State private var hideToken: Task<Void, Never>?

    private var server: ServerInfo { app.server }
    private var writes: Bool { app.accounts.contains { AccountTexts.chip($0.account.rights) != nil } }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                serverCard
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 260), spacing: 16)], spacing: 16) {
                    ForEach(clients, id: \.client) { status in
                        ClientCard(status: status, link: { openConfirm(status.client) }, unlink: { unlinking = status.client })
                    }
                    otherCard
                }
            }
            // 16 at the sides, as the banners above it.
            .padding(.horizontal, 16)
            .padding(.vertical, 20)
            .frame(maxWidth: 980, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .overlay(alignment: .bottom) {
            if let done {
                Banner(client: done)
                    .padding(20)
                    .transition(Motion.slide(.bottom))
            }
        }
        .animation(.spring(duration: 0.35), value: done)
        .navigationTitle("Koppelen")
        .onAppear(perform: load)
        .onChange(of: app.server.tokenTail) { load() }
        .sheet(item: $confirming) { preview in
            LinkSheet(app: app, preview: preview) { linked in
                confirming = nil
                switch linked {
                case .success:
                    show(done: preview.client)
                case .failure(let error):
                    failure = .init(.link, error.text)
                }
                load()
            }
        }
        .alert(failure?.title ?? "", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
            Button("OK") { failure = nil }
        } message: {
            Text(failure?.message ?? "")
        }
        .alert("Nieuw token maken?", isPresented: $renewing) {
            Button("Annuleren", role: .cancel) {}
            Button("Vernieuwen") { renew() }
        } message: {
            Text("Het huidige token werkt dan meteen niet meer. Gekoppelde clients krijgen een fout tot hun bestand opnieuw geschreven is.")
        }
        .alert(unlinking.map { "Ontkoppelen van \(Clients.name($0))?" } ?? "", isPresented: Binding(get: { unlinking != nil }, set: { if !$0 { unlinking = nil } })) {
            Button("Annuleren", role: .cancel) { unlinking = nil }
            Button("Ontkoppelen") { unlink() }
        } message: {
            Text("EB MCP haalt alleen zijn eigen regel uit het bestand, na een reservekopie.")
        }
    }

    private var serverCard: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 8) {
                    Image(systemName: "server.rack").foregroundStyle(.tint)
                    Text("Lokale MCP-server").font(.headline)
                    Spacer()
                    HStack(spacing: 5) {
                        StatusDot(tone: server.running ? .on : .bad)
                        Text(server.running ? "Actief" : "Uit")
                    }
                    .font(.callout)
                    .statusText(server.running ? .ok : .bad)
                }
                if let error = server.error {
                    Note(text: error, tone: .bad)
                }
                Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 14, verticalSpacing: 10) {
                    GridRow {
                        Text("Adres").foregroundStyle(.secondary)
                        Text(server.url).font(.body.monospaced()).textSelection(.enabled)
                        HStack {
                            Spacer()
                            CopyButton(title: "Kopiëren", copied: copied == "url") { copy(server.url, "url") }
                        }
                    }
                    GridRow {
                        Text("Token").foregroundStyle(.secondary)
                        Text(shownToken ?? Clients.masked(server.tokenTail))
                            .font(.body.monospaced()).textSelection(.enabled).lineLimit(1).truncationMode(.middle)
                            .contentTransition(.opacity)
                        // Only their signs where there is no room for their words, which stay in the tooltip and for VoiceOver.
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 6) {
                                Spacer(minLength: 0)
                                tokenButtons
                            }
                            HStack(spacing: 6) {
                                Spacer(minLength: 0)
                                tokenButtons.labelStyle(.iconOnly)
                            }
                        }
                    }
                }
                .controlSize(.small)
                Flow(spacing: 6) {
                    Chip(text: "Alleen 127.0.0.1")
                    Chip(text: "Websites geweigerd (Origin)")
                    Chip(text: writes ? "Boeken alleen waar jij het aanzet" : "Alleen lezen")
                    Chip(text: "\(server.toolCount) \(server.toolCount == 1 ? "tool" : "tools")", tone: .info)
                }
            }
            .padding(6)
        }
    }

    @ViewBuilder private var tokenButtons: some View {
        Button(shownToken == nil ? "Tonen" : "Verbergen", action: toggleToken)
        CopyButton(title: "Kopiëren", copied: copied == "token") {
            do {
                copy(try app.core.tokenReveal(), "token")
            } catch {
                failure = .init(.token, message(of: error))
            }
        }
        .help("Kopiëren")
        Button { renewing = true } label: { Label("Vernieuwen", systemImage: "arrow.clockwise") }
            .help("Vernieuwen")
    }

    private var otherCard: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    Image(systemName: "powerplug")
                        .frame(width: 34, height: 34)
                        .foregroundStyle(.secondary)
                        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(.secondary.opacity(0.5), style: StrokeStyle(lineWidth: 1, dash: [3])))
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Andere client").fontWeight(.semibold)
                        Text("Zelf instellen").font(.callout).foregroundStyle(.secondary)
                    }
                }
                Text("Elke client die MCP over HTTP spreekt: gebruik het adres hierboven en stuur het token mee als `Authorization: Bearer`.")
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                CopyButton(title: "Kopieer instellingen", copied: copied == "other") {
                    do {
                        copy(try app.core.otherClientSettings(), "other")
                    } catch {
                        failure = .init(.copy, message(of: error))
                    }
                }
            }
            .frame(maxWidth: .infinity, minHeight: 150, alignment: .topLeading)
            .padding(6)
        }
    }

    private func load() {
        clients = app.core.clientsStatus()
    }

    private func copy(_ text: String, _ what: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        withAnimation { copied = what }
        Task {
            try? await Task.sleep(for: .seconds(1.6))
            withAnimation { if copied == what { copied = nil } }
        }
    }

    /// Shows the token for 15 seconds at most.
    private func toggleToken() {
        hideToken?.cancel()
        if shownToken != nil {
            withAnimation { shownToken = nil }
            return
        }
        do {
            let token = try app.core.tokenReveal()
            withAnimation { shownToken = token }
            hideToken = Task {
                try? await Task.sleep(for: .seconds(15))
                guard !Task.isCancelled else { return }
                withAnimation { shownToken = nil }
            }
        } catch {
            failure = .init(.token, message(of: error))
        }
    }

    private func openConfirm(_ client: McpClient) {
        do {
            confirming = try app.core.connectPreview(client: client)
        } catch {
            failure = .init(.link, message(of: error))
        }
    }

    private func show(done client: McpClient) {
        done = client
        Task {
            try? await Task.sleep(for: .seconds(6))
            if done == client { done = nil }
        }
    }

    private func unlink() {
        guard let client = unlinking else { return }
        unlinking = nil
        do {
            try app.core.connectUnlink(client: client)
        } catch {
            failure = .init(.unlink, message(of: error))
        }
        load()
    }

    private func renew() {
        shownToken = nil
        do {
            _ = try app.core.tokenRenew()
        } catch {
            failure = .init(.renew, message(of: error))
        }
        app.reload()
        load()
    }
}

extension ConnectPreview: Identifiable {
    public var id: McpClient { client }
}

/// A failure as text, to carry through a Result.
struct Failure: Error {
    let text: String
}

/// A copy button that says Gekopieerd for a moment.
struct CopyButton: View {
    let title: String
    let copied: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Label(copied ? "Gekopieerd" : title, systemImage: copied ? "checkmark" : "doc.on.doc")
                .contentTransition(.opacity)
        }
    }
}

/// The logo of a client. Marks from Lobe Icons (MIT, @lobehub/icons-static-svg 1.102.0), as in the Tauri app.
struct ClientLogo: View {
    let client: McpClient

    var body: some View {
        Group {
            if let image = Self.image(client) {
                Image(nsImage: image).resizable().scaledToFit().frame(width: client == .codex ? 34 : 22, height: client == .codex ? 34 : 22)
            }
        }
        .frame(width: 34, height: 34)
        .background(client == .codex ? AnyShapeStyle(.clear) : AnyShapeStyle(.fill.tertiary), in: .rect(cornerRadius: 8))
        .accessibilityHidden(true)
    }

    private static var cache: [McpClient: NSImage] = [:]

    static func image(_ client: McpClient) -> NSImage? {
        if let image = cache[client] { return image }
        let name = switch client {
        case .claude: "client-claude"
        case .claudeCode: "client-claudeCode"
        case .cursor: "client-cursor"
        case .codex: "client-codex"
        }
        guard let url = Bundle.module.url(forResource: name, withExtension: "svg"), let image = NSImage(contentsOf: url) else { return nil }
        // Cursor's mark is one colour: it follows the text colour in light and dark.
        image.isTemplate = client == .cursor
        cache[client] = image
        return image
    }
}

private struct ClientCard: View {
    let status: ClientStatus
    let link: () -> Void
    let unlink: () -> Void

    var body: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 10) {
                    ClientLogo(client: status.client)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(Clients.name(status.client)).fontWeight(.semibold)
                        HStack(spacing: 5) {
                            StatusDot(tone: dot)
                            Text(Clients.state(status.state))
                        }
                        .font(.callout)
                        .foregroundStyle(status.state == .linked ? AnyShapeStyle(.primary) : status.state == .notLinked ? AnyShapeStyle(.secondary) : AnyShapeStyle((status.state == .stale ? StatusColor.warn : .bad).color))
                    }
                }
                Text(status.path)
                    .font(.caption.monospaced()).foregroundStyle(.secondary)
                    .lineLimit(1).truncationMode(.middle).help(status.path)
                if let error = status.error {
                    Text(error).font(.callout).statusText(.bad).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
                HStack(spacing: 8) {
                    switch status.state {
                    case .notLinked:
                        Button(action: link) { Label("Koppelen", systemImage: "powerplug") }
                            .buttonStyle(.borderedProminent)
                    case .broken:
                        // A file EB MCP cannot read is not written over: its error says what to fix by hand.
                        EmptyView()
                    case .stale:
                        Button(action: link) { Label("Opnieuw schrijven", systemImage: "arrow.clockwise") }
                            .buttonStyle(.borderedProminent)
                        Button("Ontkoppelen", action: unlink)
                    case .linked:
                        Button(action: link) { Label("Opnieuw schrijven", systemImage: "arrow.clockwise") }
                        Button("Ontkoppelen", action: unlink)
                    }
                }
            }
            .frame(maxWidth: .infinity, minHeight: 150, alignment: .topLeading)
            .padding(6)
        }
    }

    private var dot: StatusDot.Tone {
        switch status.state {
        case .linked: .on
        case .notLinked: .off
        case .stale: .warn
        case .broken: .bad
        }
    }
}

private struct Banner: View {
    let client: McpClient

    var body: some View {
        HStack(spacing: 12) {
            Image(nsImage: AppImages.icon).resizable().frame(width: 34, height: 34)
            VStack(alignment: .leading, spacing: 2) {
                Text("Gekoppeld met \(Clients.name(client))").fontWeight(.semibold)
                Text(Clients.after(client)).font(.callout).foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .glassEffect(.regular, in: .rect(cornerRadius: 14))
        .accessibilityElement(children: .combine)
    }
}

/// What linking writes into the client's settings file, before it does.
private struct LinkSheet: View {
    let app: AppModel
    let preview: ConnectPreview
    let finish: (Result<Void, Failure>) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var busy = false
    @State private var reveal = false
    @State private var token: String?
    @State private var tokenError: String?

    private var name: String { Clients.name(preview.client) }

    /// The entry as it will be written; the token shown in full only when the user asks.
    private var entry: String {
        guard reveal, let token else { return preview.entryJson }
        return preview.entryJson.replacingOccurrences(of: "••••••••••••\(token.suffix(4))", with: token)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Koppelen met \(name)").font(.title2.weight(.semibold))
                    Text("EB MCP \(preview.replaces ? "vervangt zijn eigen regel" : "voegt de server toe") in het instellingenbestand van \(name).\(preview.otherServers.isEmpty ? "" : " Je andere servers blijven staan.")")
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 8) {
                        Text(preview.path).font(.callout.monospaced()).lineLimit(1).truncationMode(.middle).help(preview.path)
                        Spacer()
                        Chip(text: preview.exists ? Clients.others(preview.otherServers.count) : "nieuw bestand")
                    }
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(preview.otherServers, id: \.self) { server in
                            Text(preview.toml != nil ? "  [mcp_servers.\(server)] …" : "  \"\(server)\": { … }")
                                .foregroundStyle(.secondary)
                        }
                        if preview.toml == nil {
                            Text("+ \"\(Clients.server(preview.client))\":").statusText(.ok)
                        }
                    }
                    .font(.system(size: 11, design: .monospaced))
                    Text(preview.toml ?? Json.pretty(entry))
                        .font(.system(size: 11, design: .monospaced))
                        .textSelection(.enabled)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(.fill.quinary, in: .rect(cornerRadius: 8))
                    if !Clients.usesBridge(preview.client) {
                        HStack(spacing: 6) {
                            Button(reveal ? "Token verbergen" : "Token tonen", action: toggleToken).controlSize(.small)
                            HelpTip(text: "Het token staat straks leesbaar in dit bestand, net als bij elke andere server.")
                        }
                        if let tokenError { Note(text: tokenError, tone: .bad) }
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(bullets, id: \.self) { line in
                            Label(line, systemImage: "circle.fill")
                                .labelStyle(BulletStyle())
                        }
                    }
                    .font(.callout)
                }
                .padding(20)
            }
            Divider()
            HStack {
                Spacer()
                Button("Annuleren") { dismiss() }.disabled(busy).keyboardShortcut(.cancelAction)
                Button(action: link) {
                    BusyLabel(title: "Koppelen", busy: busy)
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(busy)
            }
            .padding(16)
        }
        .frame(width: 640, height: 600)
    }

    private var bullets: [String] {
        var lines: [String] = []
        if preview.exists { lines.append("Eerst een reservekopie: \(preview.backup)") }
        if preview.legacy { lines.append("Een koppeling onder de oude naam eb-mcp maakt plaats voor \(Clients.server(preview.client)).") }
        if preview.client == .claude { lines.append("Claude Desktop start EB MCP via een kleine brug in de app, omdat Claude alleen lokale stdio-servers start.") }
        if preview.client == .codex { lines.append("Codex start EB MCP via een kleine brug in de app; je andere Codex-instellingen en opmerkingen blijven staan.") }
        if Clients.usesBridge(preview.client) { lines.append("Het token staat niet in dit bestand: de brug leest het uit een bestand van EB MCP dat alleen jij kunt lezen.") }
        lines.append(Clients.restart(preview.client))
        return lines
    }

    private func toggleToken() {
        tokenError = nil
        if !reveal, token == nil {
            do {
                token = try app.core.tokenReveal()
            } catch {
                // Without the token nothing is shown, and the button keeps saying Token tonen.
                tokenError = message(of: error)
                return
            }
        }
        withAnimation { reveal.toggle() }
    }

    private func link() {
        guard !busy else { return }
        busy = true
        let core = app.core
        let client = preview.client
        Task {
            do {
                try await Task.detached { try core.connectLink(client: client) }.value
                finish(.success(()))
            } catch {
                finish(.failure(Failure(text: message(of: error))))
            }
            busy = false
        }
    }
}

private struct BulletStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            configuration.icon.font(.system(size: 4)).foregroundStyle(.secondary).alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
            configuration.title.fixedSize(horizontal: false, vertical: true)
        }
    }
}
