import AppKit

/// 1Password's consent prompt and Touch ID take the focus. Without a Dock icon EB MCP then sits behind other apps and
/// looks gone, so its open windows come back to the front, as the Tauri app does (src-tauri/src/app.rs,
/// `refocus_after_prompt`). Unless the user went on to another app meanwhile: then whatever they are typing in keeps
/// the focus.
enum Refocus {
    /// `panelSignin`: a sign-in started from the menu bar panel still runs. The prompt closed the panel (it closes
    /// when it loses the focus, as a menu does); the Tauri app kept it open during a sign-in, so it opens again to show
    /// how the sign-in goes.
    static func afterPrompt(panelSignin: Bool = false) {
        guard !staysBehind(NSWorkspace.shared.frontmostApplication?.bundleIdentifier) else { return }
        let main = NSApp.windows.first { $0.identifier?.rawValue == MainWindow.id && ($0.isVisible || $0.isMiniaturized) }
        // The menu bar panel, when open, is where the user started: it gets the focus last.
        let panel = NSApp.windows.first { $0.isVisible && String(describing: type(of: $0)).contains("MenuBarExtra") }
        if panel == nil, panelSignin, let item = statusItemButton() {
            NSApp.activate()
            item.performClick(nil)
            return
        }
        guard main != nil || panel != nil else { return }
        NSApp.activate()
        if let main {
            main.deminiaturize(nil)
            main.makeKeyAndOrderFront(nil)
        }
        panel?.makeKeyAndOrderFront(nil)
    }

    /// The button of EB MCP's menu bar item, which opens the panel as a click on it does.
    private static func statusItemButton() -> NSStatusBarButton? {
        for window in NSApp.windows where String(describing: type(of: window)).contains("NSStatusBarWindow") {
            if let button = window.contentView.flatMap(findButton) { return button }
        }
        return nil
    }

    private static func findButton(in view: NSView) -> NSStatusBarButton? {
        if let button = view as? NSStatusBarButton { return button }
        for child in view.subviews {
            if let button = findButton(in: child) { return button }
        }
        return nil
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
