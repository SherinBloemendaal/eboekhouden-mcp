import AppKit
import EbMcpKit
import SwiftUI

/// The app's own parts of the menu bar: Archief, the screens under Weergave, the main window under Venster and
/// Help. macOS gives the rest (Over, Instellingen, Wijzig, the window list) in the app's language.
struct AppCommands: Commands {
    let app: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("Account toevoegen…") { show(.accounts) }
                .keyboardShortcut("n")
            Divider()
            Button("Alles inloggen") {
                show(.accounts)
                app.signInAll()
            }
            .keyboardShortcut("i", modifiers: [.command, .shift])
            Button("Alles uitloggen") { app.signOutAll() }
                .keyboardShortcut("u", modifiers: [.command, .shift])
            Divider()
            Button("Open e-Boekhouden") { open(loginUrl()) }
                .keyboardShortcut("o", modifiers: [.command, .shift])
        }
        CommandGroup(before: .sidebar) {
            ForEach(Array(Screen.allCases.enumerated()), id: \.element) { index, screen in
                Button(screen.title) { show(screen) }
                    .keyboardShortcut(KeyEquivalent(Character(String(index + 1))))
            }
            Divider()
        }
        CommandGroup(before: .windowList) {
            Button("EB MCP") { showMain() }
                .keyboardShortcut("0")
            Divider()
        }
        CommandGroup(replacing: .help) {
            Button("Website van EB MCP") { open(websiteUrl()) }
            Button("EB MCP op GitHub") { open(sourceUrl()) }
            Divider()
            Button("Een AI-client koppelen…") { show(.connect) }
            Button("Diagnose van het inloggen…") { show(.accounts) }
            Divider()
            Button("Meld een probleem…") { open(issuesUrl()) }
        }
    }

    private func show(_ screen: Screen) {
        app.screen = screen
        showMain()
    }

    private func showMain() {
        MainWindow.openRequest = { [openWindow] in openWindow(id: MainWindow.id) }
        MainWindow.show()
    }

    private func open(_ address: String) {
        if let url = URL(string: address) { NSWorkspace.shared.open(url) }
    }
}
