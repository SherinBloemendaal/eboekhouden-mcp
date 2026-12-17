import EbMcpKit
import Foundation
import ServiceManagement

/// Openen bij inloggen: the launch agent in the bundle, registered with the system.
enum LoginItem {
    private static var service: SMAppService {
        SMAppService.agent(plistName: "\(Launch.bundleIdentifier).autostart.plist")
    }

    static var isEnabled: Bool { service.status == .enabled }

    /// Turns it on or off and says how it stands after; macOS may first ask the user in System Settings.
    static func set(_ enabled: Bool) throws -> Bool {
        if enabled {
            try service.register()
        } else {
            try service.unregister()
        }
        return isEnabled
    }

    /// Whether macOS waits for the user to allow it under Login Items in System Settings.
    static var needsApproval: Bool { service.status == .requiresApproval }

    /// Replaces the Tauri app's login item for this bundle (TauriLoginItem) by this app's own, so Openen bij inloggen
    /// stays on after the switch and nothing starts a program that is gone. Runs at every start; does nothing once done.
    static func takeOverFromTauri() {
        let file = TauriLoginItem.url(home: FileManager.default.homeDirectoryForCurrentUser)
        guard let data = try? Data(contentsOf: file),
              let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any],
              TauriLoginItem.belongs(plist, toBundleAt: Bundle.main.bundlePath)
        else { return }
        do {
            if !isEnabled { _ = try set(true) }
        } catch {
            // Without its own item the old one stays: better than none. The next start tries again.
            NSLog("EB MCP could not register its login item: \(error.localizedDescription)")
            return
        }
        do {
            try FileManager.default.removeItem(at: file)
        } catch {
            NSLog("EB MCP could not remove the Tauri app's login item: \(error.localizedDescription)")
        }
    }
}
