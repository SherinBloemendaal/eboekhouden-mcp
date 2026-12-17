import Foundation

/// The login item the Tauri app made (tauri-plugin-autostart with auto-launch): ~/Library/LaunchAgents/EB MCP.plist,
/// Label "EB MCP", starting Contents/MacOS/eb-mcp --autostart inside the app's bundle. Once the native app has replaced
/// that bundle the program is gone, so the item would start nothing at the next login. The native app takes it over:
/// it registers its own login item and removes this one.
public enum TauriLoginItem {
    /// The file auto-launch writes, named after the Tauri app's product name.
    public static let fileName = "EB MCP.plist"

    public static func url(home: URL) -> URL {
        home.appending(path: "Library/LaunchAgents", directoryHint: .isDirectory).appending(path: fileName)
    }

    /// Whether `plist` is the Tauri app's login item for the bundle at `bundlePath`: only that one is taken over, never
    /// a file of the same name that starts something else.
    public static func belongs(_ plist: [String: Any], toBundleAt bundlePath: String) -> Bool {
        guard plist["Label"] as? String == "EB MCP",
              let program = (plist["ProgramArguments"] as? [String])?.first
        else { return false }
        let bundle = URL(filePath: bundlePath).standardizedFileURL.path
        return URL(filePath: program).standardizedFileURL.path == bundle + "/Contents/MacOS/eb-mcp"
    }
}
