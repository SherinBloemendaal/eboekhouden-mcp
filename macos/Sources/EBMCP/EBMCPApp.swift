import AppKit
import EbMcpKit
import SwiftUI

@main
struct EBMCPApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate

    var body: some Scene {
        Window("EB MCP", id: MainWindow.id) {
            ContentView(app: delegate.app)
                .frame(minWidth: 760, minHeight: 500)
        }
        .defaultSize(width: 1200, height: 760)
        .commands { AppCommands(app: delegate.app) }

        Settings {
            // Instellingen comes with phase 4; the window exists so Cmd+, and the sidebar link work.
            Color.clear
                .frame(width: 520, height: 360)
                .navigationTitle("Instellingen")
        }

        MenuBarExtra {
            MenuBarPanel(app: delegate.app)
        } label: {
            MenuBarLabel(app: delegate.app)
        }
        .menuBarExtraStyle(.window)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    let app: AppModel

    override init() {
        let relay = Relay()
        let core: EbMcp
        if Launch.isDemo {
            core = EbMcp.demo()
        } else {
            do {
                core = try EbMcp.live(config: Launch.liveConfig(), listener: EventRelay { event in relay.handle?(event) })
            } catch {
                // Without its folder or its core the app cannot do anything; say why and stop.
                let alert = NSAlert()
                alert.messageText = "EB MCP kon niet starten"
                alert.informativeText = error.localizedDescription
                alert.runModal()
                exit(1)
            }
        }
        app = AppModel(core: core)
        super.init()
        relay.handle = { [app] event in app.handle(event) }
    }

    func applicationWillFinishLaunching(_ notification: Notification) {
        if SingleInstance.handOverToRunningCopy() {
            exit(0)
        }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        SingleInstance.listen { MainWindow.show() }
        // EB MCP opens with its window, also when macOS restored it as closed the last time.
        Task {
            try? await Task.sleep(for: .milliseconds(300))
            MainWindow.show()
        }
    }

    /// The menu bar item keeps EB MCP running without a window: AI clients still reach it.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        // A click on the Dock icon, or a second start, brings the window forward and gives it the keyboard.
        MainWindow.show()
        return false
    }

    /// Stop EB MCP signs every session out at e-Boekhouden first, then the app stops.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !app.isQuitting else { return .terminateLater }
        Task {
            await app.shutDown()
            NSApp.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }
}

/// Carries the core's events to the model, which exists only after the core.
private final class Relay: @unchecked Sendable {
    var handle: (@MainActor (Event) -> Void)?
}

/// Brings the main window back, from the panel, a menu or a second start.
enum MainWindow {
    static let id = "main"

    static func show() {
        NSApp.activate()
        if let window = NSApp.windows.first(where: { $0.identifier?.rawValue == id }) {
            window.makeKeyAndOrderFront(nil)
        } else {
            openRequest?()
        }
    }

    /// Set by the menu bar item, which is always there and holds SwiftUI's openWindow: a closed window can only be
    /// opened that way.
    static var openRequest: (() -> Void)?
}
