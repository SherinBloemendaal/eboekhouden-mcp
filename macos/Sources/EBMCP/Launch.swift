import AppKit
import EbMcpKit
import Foundation

/// How this run of the app was started.
///
/// - `--demo` or `EB_MCP_DEMO=1`: invented data, no MCP server, nothing read or stored.
/// - Otherwise the live core, in a folder of this bundle's own and, in a debug build, on a port of its own,
///   so it never meets the installed EB MCP (port 47821, folder `dev.sherin.ebmcp`).
enum Launch {
    private static let arguments = ProcessInfo.processInfo.arguments
    private static let demoValue = ProcessInfo.processInfo.environment["EB_MCP_DEMO"]

    static let isDemo = arguments.contains("--demo") || demoValue != nil

    /// `--screen accounts` opens that screen first (the names of `Screen`), for screenshots and quick checks.
    static var firstScreen: Screen? {
        guard let index = arguments.firstIndex(of: "--screen"), arguments.indices.contains(index + 1) else { return nil }
        return Screen(rawValue: arguments[index + 1])
    }

    /// Demo only: a part of the first screen to open on (`--pane history`), for screenshots.
    static var firstPane: String? {
        guard isDemo, let index = arguments.firstIndex(of: "--pane"), arguments.indices.contains(index + 1) else { return nil }
        return arguments[index + 1]
    }

    /// Demo only: `--scene trouble` shows the same invented data in another state (`DemoScene`: empty, quiet, trouble, long,
    /// files), to look at the screens as they are then. docs/DESIGN.md says which scene shows what. Only an app that says of
    /// itself that it is a debug build shows them: the released app has another bundle identifier, and a binary outside an
    /// app has none.
    static var demoScene: DemoScene? {
        guard isDemo, Bundle.main.bundleIdentifier?.hasSuffix(".debug") == true, let index = arguments.firstIndex(of: "--scene"), arguments.indices.contains(index + 1) else { return nil }
        return switch arguments[index + 1] {
        case "empty": .empty
        case "quiet": .quiet
        case "trouble": .trouble
        case "long": .long
        case "files": .files
        default: nil
        }
    }

    /// Demo only: `--first-week` starts with the banner of the first week, before old contents go for the first time.
    static var showsFirstWeek: Bool { isDemo && arguments.contains("--first-week") }

    /// Demo only: `--updated` starts as after an update, with every account signed out and the banner that says so. With a number
    /// behind it only that many are, from the first on.
    static var updatedAccounts: Int? {
        guard isDemo, let index = arguments.firstIndex(of: "--updated") else { return nil }
        return arguments.indices.contains(index + 1) ? Int(arguments[index + 1]) ?? .max : .max
    }

    /// Demo only: `--changes` makes the proposal of the statement another version two seconds after the start, as an AI client can while its
    /// sheet is open. `--changes often` does it again and again, so its answers stay dim.
    static var changes: Changes? {
        guard isDemo, let index = arguments.firstIndex(of: "--changes") else { return nil }
        return arguments.indices.contains(index + 1) && arguments[index + 1] == "often" ? .often : .once
    }

    enum Changes { case once, often }

    /// Demo only: the menu bar panel also opens in an ordinary window, so it can be captured like the main window.
    static var showsPanelWindow: Bool { isDemo && arguments.contains("--show-panel") }

    /// Started at login by the launch agent: EB MCP opens in the menu bar only.
    static var isAutostart: Bool { arguments.contains("--autostart") }

    /// Where EB MCP writes its log: ~/Library/Logs/<bundle identifier>.
    static var logFolder: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appending(path: "Library/Logs", directoryHint: .isDirectory)
            .appending(path: bundleIdentifier, directoryHint: .isDirectory)
    }

    /// Sends what the core logs (it writes to stderr) to a file in the log folder, as the Tauri app did with its
    /// log plugin. A file over 5 MB moves aside to EB MCP.old.log first, so the log never grows without end.
    static func writeLogToFile() {
        let folder = logFolder
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = folder.appending(path: "EB MCP.log")
        if let size = try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize, size > 5_000_000 {
            let old = folder.appending(path: "EB MCP.old.log")
            try? FileManager.default.removeItem(at: old)
            try? FileManager.default.moveItem(at: file, to: old)
        }
        _ = freopen(file.path, "a", stderr)
        setvbuf(stderr, nil, _IOLBF, 0)
    }

    /// The port of a debug build; a release keeps the core's own (47821).
    static let debugPort: UInt16 = 47_831

    static var bundleIdentifier: String { Bundle.main.bundleIdentifier ?? "dev.sherin.ebmcp.native.debug" }

    static var isDebugBuild: Bool { bundleIdentifier.hasSuffix(".debug") }

    static func liveConfig() throws -> LiveConfig {
        let support = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        let folder = support.appending(path: bundleIdentifier, directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let downloads = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
        return LiveConfig(
            configDir: folder.path,
            downloadsDir: downloads?.path,
            port: isDebugBuild ? debugPort : defaultPort()
        )
    }
}

/// One EB MCP at a time: a second start brings the first one's window forward and stops itself.
enum SingleInstance {
    private static var showName: Notification.Name { Notification.Name("\(Launch.bundleIdentifier).show") }

    /// True when another copy of this bundle runs; that copy is asked to show its window.
    static func handOverToRunningCopy() -> Bool {
        let mine = ProcessInfo.processInfo.processIdentifier
        let others = NSRunningApplication.runningApplications(withBundleIdentifier: Launch.bundleIdentifier)
            .filter { $0.processIdentifier != mine && !$0.isTerminated }
        guard let other = others.first else { return false }
        DistributedNotificationCenter.default().postNotificationName(showName, object: nil, userInfo: nil, deliverImmediately: true)
        other.activate()
        return true
    }

    /// Shows the main window when a second start asks for it.
    static func listen(_ show: @escaping @MainActor () -> Void) {
        DistributedNotificationCenter.default().addObserver(forName: showName, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { show() }
        }
    }
}
