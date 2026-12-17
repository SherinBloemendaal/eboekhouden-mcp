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
}
