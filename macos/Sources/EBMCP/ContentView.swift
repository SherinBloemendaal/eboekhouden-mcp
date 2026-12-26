import AppKit
import EbMcpKit
import SwiftUI

/// The main window: the system's own sidebar with the screens, and the chosen screen beside it.
struct ContentView: View {
    @Bindable var app: AppModel
    @Environment(\.openSettings) private var openSettings
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        NavigationSplitView {
            Sidebar(app: app)
                // No wider: in the smallest window the answers of Akkoord keep 200 points beside the queue.
                .navigationSplitViewColumnWidth(min: 190, ideal: 220, max: 240)
        } detail: {
            ZStack {
                ScreenView(app: app, screen: app.screen ?? .dashboard)
                    .id(app.screen)
                    .transition(.opacity)
            }
            .animation(.easeOut(duration: 0.15), value: app.screen)
            .notices(app)
        }
        .measuresSheetRoom()
        .onAppear {
            // `--pane settings` opens Instellingen at launch, for screenshots of the demo.
            if Launch.firstPane == "settings" {
                openSettings()
                // Instellingen is what is captured: it keeps the focus once the main window is up as well.
                Task {
                    try? await Task.sleep(for: .seconds(1))
                    NSApp.windows.first { $0.title == "Instellingen" }?.makeKeyAndOrderFront(nil)
                }
            }
            // `--demo --show-panel` opens the menu bar panel in a window, for screenshots.
            if Launch.showsPanelWindow {
                openWindow(id: "panel")
                // The panel is what is captured, so it takes the focus from the main window once it is there.
                Task {
                    try? await Task.sleep(for: .seconds(1))
                    NSApp.windows.first { $0.title == "Menubalk" }?.makeKeyAndOrderFront(nil)
                }
            }
        }
    }
}

private struct Sidebar: View {
    @Bindable var app: AppModel

    var body: some View {
        List(selection: $app.screen) {
            // One group, so no header: Seine's headers name groups, never the app.
            ForEach(Screen.allCases) { screen in
                Label(screen.title, systemImage: screen.symbol)
                    .badge(badge(screen))
                    .tag(screen)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            VStack(alignment: .leading, spacing: 0) {
                ServerLine(server: app.server)
                    .padding(.horizontal, 18)
                    .padding(.bottom, 2)
                settingsRow
            }
        }
    }

    private var settingsRow: some View {
            SettingsLink {
                Label {
                    Text("Instellingen")
                } icon: {
                    // The sidebar tints its rows' symbols and draws them a size up, in a column of their own; this row
                    // is outside the list, so it asks for the same.
                    Image(systemName: "gearshape")
                        .font(.system(size: 16))
                        .foregroundStyle(.tint)
                        .frame(width: 20)
                }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(.rect)
            }
            // The same size as the rows above, built as Seine builds its footer row.
            .buttonStyle(SidebarFootButtonStyle())
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
    }

    /// Akkoord carries the count of changes that wait.
    private func badge(_ screen: Screen) -> Int {
        screen == .approvals ? app.approvals.count : 0
    }
}

/// Whether the MCP server runs, with its address or the error that stopped it, as a plain row in the sidebar's foot.
private struct ServerLine: View {
    let server: ServerInfo

    var body: some View {
        HStack(spacing: 6) {
            StatusDot(tone: server.running ? .on : .bad)
            Text(server.running ? "MCP actief" : "MCP staat uit").fixedSize()
            Text(server.error ?? hostPort(server.url))
                .font(.caption.monospaced())
                .foregroundStyle(server.error == nil ? AnyShapeStyle(.secondary) : AnyShapeStyle(StatusColor.bad.color))
                .lineLimit(1)
                .truncationMode(.tail)
        }
        .font(.caption)
        .help(server.error ?? server.url)
        .accessibilityElement(children: .combine)
        .animation(.easeOut(duration: 0.2), value: server.running)
    }
}

/// "127.0.0.1:47831" from the server's address (`hostPort` in server.ts).
func hostPort(_ url: String) -> String {
    guard let parts = URLComponents(string: url), let host = parts.host else { return url }
    return parts.port.map { "\(host):\($0)" } ?? host
}

/// The Instellingen row under the list: a hover that fades in and out, like a sidebar row.
private struct SidebarFootButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Hovering { hovering in
            configuration.label
                .padding(.horizontal, 8)
                .frame(height: 28)
                .background(.fill.tertiary.opacity(hovering || configuration.isPressed ? 1 : 0), in: .rect(cornerRadius: 6))
        }
    }
}

/// The chosen screen. One that is not built yet shows its title and nothing else.
struct ScreenView: View {
    let app: AppModel
    let screen: Screen

    var body: some View {
        switch screen {
        case .dashboard:
            DashboardView(app: app)
        case .accounts:
            AccountsView(app: app)
        case .approvals:
            ApprovalsView(app: app)
        case .requests:
            RequestsView(app: app)
        case .connect:
            ConnectView(app: app)
        }
    }
}
