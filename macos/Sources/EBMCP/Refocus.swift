import AppKit

/// 1Password's consent prompt and Touch ID take the focus. Without a Dock icon EB MCP then sits behind other apps and
/// looks gone, so its open windows come back to the front, as the Tauri app does (src-tauri/src/app.rs,
/// `refocus_after_prompt`). Unless the user went on to another app meanwhile: then whatever they are typing in keeps
/// the focus.
enum Refocus {
    static func afterPrompt() {
        guard !staysBehind(NSWorkspace.shared.frontmostApplication?.bundleIdentifier) else { return }
        let main = NSApp.windows.first { $0.identifier?.rawValue == MainWindow.id && ($0.isVisible || $0.isMiniaturized) }
        // The menu bar panel, when open, is where the user started: it gets the focus last.
        let panel = NSApp.windows.first { $0.isVisible && String(describing: type(of: $0)).contains("MenuBarExtra") }
        guard main != nil || panel != nil else { return }
        NSApp.activate()
        if let main {
            main.deminiaturize(nil)
            main.makeKeyAndOrderFront(nil)
        }
        panel?.makeKeyAndOrderFront(nil)
    }

    /// Whether the app in front is one the user went to on their own: not EB MCP itself, not 1Password and not one of
    /// macOS's own agents that ask for Touch ID or a password. An unknown front app counts as ours.
    static func staysBehind(_ front: String?) -> Bool {
        guard let id = front?.lowercased() else { return false }
        let own = Bundle.main.bundleIdentifier?.lowercased()
        return id != own
            && !id.hasPrefix("com.1password.")
            && !id.hasPrefix("com.agilebits.")
            && id != "com.apple.securityagent"
            && id != "com.apple.localauthentication.uiagent"
            && id != "com.apple.coreservices.uiagent"
    }
}
