import EbMcpKit
import SwiftUI

/// The main window: the system's own sidebar with the screens, and the chosen screen beside it.
struct ContentView: View {
    @Bindable var app: AppModel
    @Environment(\.openSettings) private var openSettings

    var body: some View {
        NavigationSplitView {
            Sidebar(app: app)
                .navigationSplitViewColumnWidth(min: 190, ideal: 220, max: 300)
        } detail: {
            ZStack {
                ScreenView(app: app, screen: app.screen ?? .dashboard)
                    .id(app.screen)
                    .transition(.opacity)
            }
            .animation(.easeOut(duration: 0.15), value: app.screen)
            .notices(app)
        }
        .onAppear {
            // `--pane settings` opens Instellingen at launch, for screenshots of the demo.
            if Launch.firstPane == "settings" { openSettings() }
        }
    }
}

private struct Sidebar: View {
    @Bindable var app: AppModel

    var body: some View {
        List(selection: $app.screen) {
            Section("EB MCP") {
                ForEach(Screen.allCases) { screen in
                    Label(screen.title, systemImage: screen.symbol)
                        .badge(badge(screen))
                        .tag(screen)
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            SettingsLink {
                Label {
                    Text("Instellingen")
                } icon: {
                    // The sidebar tints its rows' symbols; this row is outside the list, so it asks for the same.
                    Image(systemName: "gearshape").foregroundStyle(.tint)
                }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(.rect)
            }
            .buttonStyle(SidebarFootButtonStyle())
            .padding(.horizontal, 10)
            .padding(.bottom, 10)
        }
    }

    /// Akkoord carries the count of changes that wait.
    private func badge(_ screen: Screen) -> Int {
        screen == .approvals ? app.approvals.count : 0
    }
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
