import AppKit
import EbMcpKit
import SwiftUI

/// The app's own parts of the menu bar: Archief, the screens under Weergave, the main window under Venster and
/// Help. macOS gives the rest (Over, Instellingen, Wijzig, the window list) in the app's language.
struct AppCommands: Commands {
    let app: AppModel

    var body: some Commands {
        // As the Tauri app's About: a line on what EB MCP is, and its website.
        CommandGroup(replacing: .appInfo) {
            Button("Over EB MCP") { About.show() }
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
            Divider()
            SettingsLink { Text("Instellingen…") }
            Button("Zoek naar updates…") { Updater.shared.check() }
                .disabled(!Updater.shared.isRunning)
        }
        // The screens and the sidebar in one group: a group placed before .sidebar disappears once .sidebar is
        // replaced. SidebarCommands adds nothing to this menu here, so the item is the app's own, as in the Tauri menu.
        CommandGroup(replacing: .sidebar) {
            ForEach(Array(Screen.allCases.enumerated()), id: \.element) { index, screen in
                Button(screen.title) { show(screen) }
                    .keyboardShortcut(KeyEquivalent(Character(String(index + 1))))
            }
            Divider()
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

/// Over EB MCP, with the line and the website the Tauri app's About panel had.
enum About {
    static func show() {
        NSApp.activate()
        let credits = NSMutableAttributedString(
            string: "e-Boekhouden MCP: je boekhouding voor AI-clients.\n",
            attributes: [.font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize), .foregroundColor: NSColor.labelColor]
        )
        if let site = URL(string: websiteUrl()) {
            credits.append(NSAttributedString(string: site.host() ?? site.absoluteString, attributes: [
                .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize), .link: site,
            ]))
        }
        let centred = NSMutableParagraphStyle()
        centred.alignment = .center
        credits.addAttribute(.paragraphStyle, value: centred, range: NSRange(location: 0, length: credits.length))
        NSApp.orderFrontStandardAboutPanel(options: [.applicationName: "EB MCP", .credits: credits])
    }
}
