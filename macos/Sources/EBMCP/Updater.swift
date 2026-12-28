import AppKit
import EbMcpKit

/// Updates through Sparkle: Sparkle's own windows ask, show the release notes,
/// download, verify the EdDSA signature and relaunch. The framework is bundled by build-app.sh when
/// .sparkle holds it (node scripts/fetch-sparkle.mjs) and loaded at runtime, so a build without it, or without a feed in its
/// Info.plist (every development build), simply has no updater.
///
/// Before Sparkle relaunches into an update it asks EB MCP. Sessions live only in memory, so EB MCP signs every
/// session out at e-Boekhouden and waits for running MCP calls first. Sparkle's window already asked the user to
/// install, so EB MCP asks again only while an AI client still waits on a call: now, or when EB MCP quits.
@MainActor @Observable
final class Updater {
    static let shared = Updater()

    /// Sparkle's SPUStandardUpdaterController, which lives as long as the app.
    private var controller: NSObject?
    /// Sparkle keeps its delegate weakly.
    @ObservationIgnored private var delegate: Delegate?
    /// The block Sparkle gave to continue a relaunch it holds back.
    @ObservationIgnored private var relaunch: (() -> Void)?
    @ObservationIgnored private weak var app: AppModel?

    var isRunning: Bool { controller != nil }

    /// Loads Sparkle from the app's Frameworks folder and starts its updater, which then checks on its own schedule
    /// (SUEnableAutomaticChecks in Info.plist).
    func start(app: AppModel) {
        self.app = app
        guard controller == nil, !Launch.isDemo,
              Bundle.main.object(forInfoDictionaryKey: "SUFeedURL") is String,
              let frameworks = Bundle.main.privateFrameworksURL,
              let bundle = Bundle(url: frameworks.appending(path: "Sparkle.framework"))
        else { return }
        guard bundle.load(), let type = NSClassFromString("SPUStandardUpdaterController") as? NSObject.Type else {
            NSLog("Sparkle is bundled but could not be loaded; this build does not update itself")
            return
        }
        let delegate = Delegate(updater: self)
        // -initWithUpdaterDelegate:userDriverDelegate: is Sparkle 2's initializer that starts the updater at once.
        let select = NSSelectorFromString("initWithUpdaterDelegate:userDriverDelegate:")
        let allocated = type.perform(NSSelectorFromString("alloc")).takeUnretainedValue()
        guard let made = allocated.perform(select, with: delegate, with: nil)?.takeRetainedValue() as? NSObject else {
            NSLog("Sparkle's updater controller did not start")
            return
        }
        self.delegate = delegate
        controller = made
    }

    /// "Zoek naar updates…": with an update already downloaded and held back, asks again instead, so the update is
    /// one click away rather than downloaded twice.
    func check() {
        if relaunch != nil {
            askToRelaunch()
        } else {
            _ = controller?.perform(NSSelectorFromString("checkForUpdates:"), with: nil)
        }
    }

    /// Sparkle wants to relaunch into the update the user chose in its window. Returns whether Sparkle holds back.
    fileprivate func postpone(install: @escaping () -> Void) -> Bool {
        guard let app else { return false }
        relaunch = install
        if app.core.runningCalls() > 0 {
            askToRelaunch()
        } else {
            Task { await restartNow() }
        }
        return true
    }

    /// The update cycle stopped (an installer error, a cancelled authorization): a held relaunch cannot continue.
    fileprivate func aborted() {
        relaunch = nil
        app?.updateWaiting = false
        app?.isLeaving = false
    }

    private func askToRelaunch() {
        guard let app else { return }
        app.updateWaiting = true
        NSApp.activate()
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "EB MCP herstarten om bij te werken?"
        alert.informativeText = Words.restartWarning(signedIn: app.activeSessions.map(\.account.label))
        alert.addButton(withTitle: "Nu herstarten")
        alert.addButton(withTitle: "Bij afsluiten")
        if alert.runModal() == .alertFirstButtonReturn {
            Task { await restartNow() }
        } else {
            // Sparkle installs the update when EB MCP quits; Zoek naar updates… asks again.
            app.updateWaiting = false
        }
    }

    /// Signs everyone out, waits for running calls, then lets Sparkle install and relaunch.
    private func restartNow() async {
        guard let app, let install = relaunch else { return }
        app.updateWaiting = false
        app.isLeaving = true
        do {
            try await app.core.prepareUpdateRestart(ready: true)
        } catch {
            try? await app.core.prepareUpdateRestart(ready: false)
            app.isLeaving = false
            app.reload()
            let alert = NSAlert(error: error)
            alert.messageText = "EB MCP kon niet herstarten"
            alert.informativeText = message(of: error)
            alert.runModal()
            return
        }
        relaunch = nil
        app.isUpdating = true
        install()
    }

    /// SPUUpdaterDelegate, answered through the Objective-C runtime: the framework is loaded only at runtime.
    private final class Delegate: NSObject {
        weak var updater: Updater?

        init(updater: Updater) {
            self.updater = updater
        }

        @objc(updater:shouldPostponeRelaunchForUpdate:untilInvokingBlock:)
        func shouldPostponeRelaunch(_ updater: NSObject, item: NSObject, until install: @escaping @convention(block) () -> Void) -> Bool {
            MainActor.assumeIsolated { self.updater?.postpone(install: install) ?? false }
        }

        @objc(updater:didAbortWithError:)
        func didAbort(_ updater: NSObject, error: NSError) {
            // "No new update was found" (SUSparkleErrorDomain 1001) ends a cycle this way too; it says nothing about an
            // update already held.
            guard !(error.domain == "SUSparkleErrorDomain" && error.code == 1001) else { return }
            MainActor.assumeIsolated { self.updater?.aborted() }
        }
    }
}
