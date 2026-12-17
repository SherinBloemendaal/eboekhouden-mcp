import AppKit
import EbMcpKit
import SwiftUI

/// The app's own parts of the menu bar: Archief, the screens under Weergave, the main window under Venster and
/// Help. macOS gives the rest (Over, Instellingen, Wijzig, the window list) in the app's language.
struct AppCommands: Commands {
    let app: AppModel

    var body: some Commands {
        CommandGroup(after: .appInfo) {
            Button("Zoek naar updates…") { Updater.shared.check() }
                .disabled(!Updater.shared.isRunning)
        }
        CommandGroup(replacing: .newItem) {
            Button("Account toevoegen…") {
                show(.accounts)
                app.addRequest = true
            }
                .keyboardShortcut("n")
            Divider()
            Button("Alles inloggen") {
                show(.accounts)
                Task { await app.signInAll() }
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
        // SidebarCommands adds nothing to this menu here, so the item is the app's own, as in the Tauri menu.
        CommandGroup(replacing: .sidebar) {
            Button("Zijbalk tonen of verbergen") {
                NSApp.sendAction(#selector(NSSplitViewController.toggleSidebar(_:)), to: nil, from: nil)
            }
            .keyboardShortcut("s", modifiers: [.command, .control])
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
            // Instellingen holds the diagnosis of the last sign-ins.
            SettingsLink { Text("Diagnose van het inloggen…") }
            Divider()
            Button("Meld een probleem…") { open(issuesUrl()) }
        }
    }

    private func show(_ screen: Screen) {
        app.screen = screen
        showMain()
    }

    private func showMain() {
        MainWindow.show()
    }

    private func open(_ address: String) {
        if let url = URL(string: address) { NSWorkspace.shared.open(url) }
    }
}
