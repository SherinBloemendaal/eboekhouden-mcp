import AppKit
import EbMcpKit
import UserNotifications

/// "Melding bij een nieuw voorstel": a macOS notification for proposals that came up, unless EB MCP is in front
/// (then the user sees them already). A click opens the main window on Akkoord, on the proposal when there is one.
/// When notifications are not allowed, nothing happens: the count in the menu bar and the app show what waits, and
/// Instellingen says so next to the setting. A notification goes away once none of its proposals waits any more.
@MainActor
final class Notifier: NSObject, UNUserNotificationCenterDelegate {
    static let shared = Notifier()
    private weak var app: AppModel?
    private var lastWaiting: Set<UInt64>?
    nonisolated private static let proposalKey = "proposal"
    nonisolated private static let proposalsKey = "proposals"

    /// Whether macOS lets EB MCP show notifications, for the note in Instellingen.
    enum Permission { case unknown, allowed, denied }

    func start(app: AppModel) {
        self.app = app
        UNUserNotificationCenter.current().delegate = self
    }

    func post(title: String, body: String, proposals: [Proposal]) {
        guard !NSApp.isActive else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        var info: [String: Any] = [Self.proposalsKey: proposals.map { NSNumber(value: $0.id) }]
        if proposals.count == 1, let one = proposals.first {
            info[Self.proposalKey] = NSNumber(value: one.id)
        }
        content.userInfo = info
        let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        let center = UNUserNotificationCenter.current()
        Task {
            let granted = (try? await center.requestAuthorization(options: [.alert, .sound])) ?? false
            guard granted else { return }
            try? await center.add(request)
        }
    }

    /// Asks macOS once, when "Melding bij een nieuw voorstel" is turned on, rather than at the first proposal.
    func requestPermission() async -> Permission {
        let granted = (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
        return granted ? .allowed : await permission()
    }

    func permission() async -> Permission {
        switch await UNUserNotificationCenter.current().notificationSettings().authorizationStatus {
        case .authorized, .provisional, .ephemeral: .allowed
        case .denied: .denied
        default: .unknown
        }
    }

    /// Takes away the notifications whose proposals were all answered or withdrawn.
    func forget(except waiting: [UInt64]) {
        let open = Set(waiting)
        // Every event reloads the model: look only when what waits changed.
        guard open != lastWaiting else { return }
        lastWaiting = open
        let center = UNUserNotificationCenter.current()
        Task {
            let stale = await center.deliveredNotifications().filter { note in
                let ids = (note.request.content.userInfo[Self.proposalsKey] as? [NSNumber])?.map(\.uint64Value) ?? []
                return !ids.isEmpty && ids.allSatisfy { !open.contains($0) }
            }
            if !stale.isEmpty { center.removeDeliveredNotifications(withIdentifiers: stale.map(\.request.identifier)) }
        }
    }

    /// Notifications of EB MCP in Systeeminstellingen.
    static var settingsURL: URL {
        URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id=\(Bundle.main.bundleIdentifier ?? "")")!
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        let id = (response.notification.request.content.userInfo[Self.proposalKey] as? NSNumber)?.uint64Value
        await MainActor.run {
            guard let app else { return }
            app.openApproval = id
            app.screen = .approvals
            MainWindow.show()
        }
    }
}
