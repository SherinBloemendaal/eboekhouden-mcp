import AppKit
import EbMcpKit
import SwiftUI

@main
struct EBMCPApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate

    var body: some Scene {
        Window("EB MCP", id: MainWindow.id) {
            ContentView(app: delegate.app)
                // Room for the sidebar, the list and an open change or call beside it, with a note above them. No
                // higher: it has to fit on a small MacBook that is set to larger text.
                .frame(minWidth: 860, minHeight: 560)
        }
        .defaultSize(width: 1200, height: 760)
        // Started at login: only the menu bar item, no window.
        .defaultLaunchBehavior(Launch.isAutostart ? .suppressed : .automatic)
        // Venster has the app's own "EB MCP" item (Cmd+0); the scene's own would be a second one.
        .commandsRemoved()
        .commands { AppCommands(app: delegate.app) }

        Settings {
            SettingsView(app: delegate.app)
        }

        // `--demo --show-panel`: the panel's content in a window of its own, for screenshots.
        Window("Menubalk", id: "panel") {
            MenuBarPanel(app: delegate.app)
        }
        .windowResizability(.contentSize)
        .defaultLaunchBehavior(.suppressed)
        .restorationBehavior(.disabled)
        // A window for screenshots only: not in the Venster menu.
        .commandsRemoved()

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
        // A second start hands over to the running copy before it starts a core of its own: two cores would fight
        // over the port and the files.
        if SingleInstance.handOverToRunningCopy() {
            exit(0)
        }
        let relay = Relay()
        let core: EbMcp
        if Launch.isDemo {
            core = Launch.demoScene.map { EbMcp.demoScene(scene: $0) } ?? EbMcp.demo()
        } else {
            Launch.writeLogToFile()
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
        app.applyLook()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        SingleInstance.listen { MainWindow.show() }
        Notifier.shared.start(app: app)
        Updater.shared.start(app: app)
        if !Launch.isDemo { LoginItem.takeOverFromTauri() }
        // Started at login, EB MCP stays in the menu bar; otherwise it opens with its window, also when macOS
        // restored it as closed the last time.
        guard !Launch.isAutostart else { return }
        Task {
            try? await Task.sleep(for: .milliseconds(300))
            MainWindow.show()
        }
    }

    /// Any way out that skipped Afsluiten (an update's relaunch, the system logging out): the request log is saved
    /// once more when it changed since the last save, as the Tauri app does on RunEvent::Exit.
    func applicationWillTerminate(_ notification: Notification) {
        app.core.saveAtExit()
    }

    /// The menu bar item keeps EB MCP running without a window: AI clients still reach it.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        // A click on the Dock icon, or a second start, brings the window forward and gives it the keyboard.
        MainWindow.show()
        return false
    }

    /// Afsluiten asks first while an AI client is waiting on a call or a change waits for approval; then EB MCP signs
    /// every session out at e-Boekhouden, and the app stops.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !app.isQuitting else { return .terminateLater }
        // Relaunching into an update: every session is signed out and the calls are done already.
        if app.isUpdating { return .terminateNow }
        let running = app.core.runningCalls()
        let waiting = app.approvals.count
        if running > 0 || waiting > 0 {
            NSApp.activate()
            let alert = NSAlert()
            alert.alertStyle = .warning
            alert.messageText = "Toch afsluiten?"
            alert.informativeText = Words.quitWarning(running: running, waiting: waiting)
            let quit = alert.addButton(withTitle: "Afsluiten")
            quit.hasDestructiveAction = true
            // Return keeps EB MCP running: stopping it is the choice that costs something.
            quit.keyEquivalent = ""
            let cancel = alert.addButton(withTitle: "Annuleren")
            cancel.keyEquivalent = "\r"
            // A button holds one key: Escape cancels too, through a monitor that lives as long as the alert.
            let escape = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                guard event.keyCode == 53, event.window == alert.window else { return event }
                cancel.performClick(nil)
                return nil
            }
            let answer = alert.runModal()
            if let escape { NSEvent.removeMonitor(escape) }
            guard answer == .alertFirstButtonReturn else { return .terminateCancel }
        }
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
