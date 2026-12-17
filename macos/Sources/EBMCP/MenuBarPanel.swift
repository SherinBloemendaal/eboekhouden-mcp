import AppKit
import EbMcpKit
import SwiftUI

/// The menu bar item: the picture of EB MCP's state, with the count of changes that wait beside it.
struct MenuBarLabel: View {
    let app: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        HStack(spacing: 3) {
            Image(nsImage: AppImages.menubar(app.look.state, frame: app.frame))
            if let title = app.look.title {
                Text(title).monospacedDigit()
            }
        }
        .accessibilityLabel(app.look.tooltip)
        .help(app.look.tooltip)
        .onAppear {
            MainWindow.openRequest = { [openWindow] in openWindow(id: MainWindow.id) }
        }
    }
}

/// The panel under the menu bar item: the accounts with their sessions, what waits, and the way into the app.
struct MenuBarPanel: View {
    @Bindable var app: AppModel
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Text("Accounts")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 16)
                .padding(.top, 4)
                .padding(.bottom, 2)
            if app.accounts.isEmpty {
                Hint(text: "Nog geen accounts. Voeg er een toe via Accounts beheren.")
            }
            ForEach(app.accounts, id: \.account.id) { view in
                AccountRow(app: app, view: view)
            }
            if app.activeSessions.isEmpty, !app.accounts.isEmpty {
                Hint(text: "AI-clients horen nu dat ze eerst moeten wachten tot je inlogt.")
                    .transition(.opacity)
            }
            if !app.approvals.isEmpty {
                PanelItem(title: Words.waiting(app.approvals.count), symbol: "exclamationmark.triangle", emphasised: true) {
                    open(.approvals)
                }
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
            Divider().padding(.vertical, 6)
            ForEach(PanelLink.all) { link in
                PanelItem(title: link.title, symbol: link.screen.symbol) { open(link.screen) }
            }
            if Updater.shared.isRunning {
                PanelItem(title: "Zoek naar updates…", symbol: "arrow.triangle.2.circlepath") {
                    dismiss()
                    Updater.shared.check()
                }
            }
            Divider().padding(.vertical, 6)
            if app.activeSessions.count > 1 {
                PanelItem(title: "Alles uitloggen", symbol: "rectangle.portrait.and.arrow.right") { app.signOutAll() }
                    .transition(.opacity)
            }
            PanelItem(title: app.isQuitting ? "Afsluiten…" : "Afsluiten", symbol: "power", busy: app.isQuitting, shortcut: "⌘Q") {
                NSApp.terminate(nil)
            }
            .keyboardShortcut("q")
        }
        .padding(.bottom, 8)
        .frame(width: 340)
        .animation(.easeOut(duration: 0.2), value: app.approvals.count)
        .animation(.easeOut(duration: 0.2), value: app.activeSessions.count)
    }

    private var header: some View {
        HStack(spacing: 10) {
            Image(nsImage: AppImages.icon)
                .resizable()
                .frame(width: 30, height: 30)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 0) {
                Text("EB MCP").font(.system(size: 14, weight: .semibold))
                Text(Words.sessions(app.activeSessions.map(\.account.label)))
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                    .contentTransition(.opacity)
            }
            Spacer(minLength: 8)
            ServerState(running: app.server.running, demo: app.isDemo)
        }
        .padding(.horizontal, 16)
        .padding(.top, 14)
        .padding(.bottom, 8)
    }

    private func open(_ screen: Screen) {
        app.screen = screen
        dismiss()
        openWindow(id: MainWindow.id)
        NSApp.activate()
    }
}

/// The panel's links into the main window.
private struct PanelLink: Identifiable {
    let screen: Screen
    let title: String
    var id: Screen { screen }

    static let all = [
        PanelLink(screen: .dashboard, title: "Dashboard"),
        PanelLink(screen: .approvals, title: "Akkoord"),
        PanelLink(screen: .requests, title: "Verzoeken"),
        PanelLink(screen: .accounts, title: "Accounts beheren"),
        PanelLink(screen: .connect, title: "Koppelen met een AI-client"),
    ]
}

/// Whether the MCP server runs: a dot and two words. The demo runs none and says so.
private struct ServerState: View {
    let running: Bool
    let demo: Bool

    var body: some View {
        HStack(spacing: 5) {
            Circle()
                .fill(running && !demo ? AnyShapeStyle(.green) : AnyShapeStyle(.secondary))
                .frame(width: 7, height: 7)
            Text(demo ? "Demo" : running ? "MCP actief" : "MCP uit")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.secondary)
        }
        .padding(.horizontal, 8)
        .frame(height: 22)
        .background(.fill.tertiary, in: .capsule)
    }
}

/// One account: its avatar, name and session, and the button that signs it in or out.
private struct AccountRow: View {
    let app: AppModel
    let view: AccountView

    private var account: Account { view.account }
    private var expired: Bool { view.session?.expired ?? false }
    private var signedIn: Bool { view.session != nil && !expired }

    /// The steps show for a sign-in started here, or one that asked for a code wherever it started.
    private var showsSteps: Bool {
        view.signin != nil && (app.panelSignins.contains(account.id) || app.codeAsked.contains(account.id))
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            row
            if let error = app.accountErrors[account.id] {
                Text(error)
                    .font(.system(size: 11))
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 16)
                    .padding(.bottom, 6)
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
            if showsSteps {
                VStack(alignment: .leading, spacing: 8) {
                    SigninSteps(app: app, accountID: account.id, compact: true)
                    if !AccountTexts.isRunning(view.signin?.step) {
                        Button("Sluiten") { app.panelSignins.remove(account.id) }
                            .controlSize(.small)
                            .transition(.opacity)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.leading, 40)
                .padding(.bottom, 10)
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .animation(.easeOut(duration: 0.2), value: showsSteps)
        .animation(.easeOut(duration: 0.2), value: app.accountErrors[account.id])
    }

    private var row: some View {
        HStack(spacing: 10) {
            Avatar(label: account.label, muted: !signedIn)
            VStack(alignment: .leading, spacing: 0) {
                Text(account.label).font(.system(size: 13, weight: .medium)).lineLimit(1)
                HStack(spacing: 3) {
                    Text(Words.accountLine(view))
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .foregroundStyle(expired ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                    if signedIn, let session = view.session {
                        Text("· \(Words.sessionAge(startedAt: session.startedAt, now: app.now))")
                            .lineLimit(1)
                            .fixedSize()
                            .foregroundStyle(.secondary)
                    }
                }
                .font(.system(size: 11))
                .help(line)
            }
            Spacer(minLength: 8)
            button
        }
        .padding(.horizontal, 16)
        .frame(height: 44)
    }

    /// The whole account line, for its tooltip: a long administration name shortens in the row.
    private var line: String {
        guard signedIn, let session = view.session else { return Words.accountLine(view) }
        return "\(Words.accountLine(view)) · \(Words.sessionAge(startedAt: session.startedAt, now: app.now))"
    }

    @ViewBuilder private var button: some View {
        if view.signingIn {
            Button("Annuleren") { app.cancelSignIn(account.id) }
                .buttonStyle(.borderless)
                .controlSize(.small)
        } else if signedIn {
            Button("Uitloggen") { app.signOut(account.id) }
                .controlSize(.small)
        } else if expired {
            Button("Opnieuw inloggen") { signIn() }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
        } else {
            Button("Inloggen") { signIn() }
                .controlSize(.small)
        }
    }

    private func signIn() {
        app.panelSignins.insert(account.id)
        app.signIn(account.id)
    }
}

/// A line of advice in the panel, in the accounts' column.
private struct Hint: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 11))
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 16)
            .padding(.vertical, 4)
    }
}

/// A row of the panel that acts like a menu item: the hover fades in, and a waiting action shows a spinner.
private struct PanelItem: View {
    let title: String
    let symbol: String
    var emphasised = false
    var busy = false
    /// The key that does the same, shown at the end of the row.
    var shortcut: String?
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Hovering { hovering in
                HStack(spacing: 9) {
                    ZStack {
                        Image(systemName: symbol).opacity(busy ? 0 : 1)
                        ProgressView().controlSize(.mini).opacity(busy ? 1 : 0)
                    }
                    .frame(width: 18)
                    .foregroundStyle(emphasised ? AnyShapeStyle(.orange) : AnyShapeStyle(.tint))
                    Text(title)
                        .fontWeight(emphasised ? .medium : .regular)
                        .contentTransition(.opacity)
                    Spacer(minLength: 0)
                    if let shortcut {
                        Text(shortcut).font(.system(size: 11)).foregroundStyle(.secondary)
                    }
                }
                .padding(.horizontal, 8)
                .frame(height: 26)
                .background(.fill.tertiary.opacity(hovering ? 1 : 0), in: .rect(cornerRadius: 6))
                .contentShape(.rect)
            }
        }
        .buttonStyle(.plain)
        .disabled(busy)
        .animation(.easeOut(duration: 0.15), value: busy)
        .padding(.horizontal, 8)
    }
}
