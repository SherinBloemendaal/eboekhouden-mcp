import AppKit
import EbMcpKit
import UserNotifications

/// "Melding bij een nieuw voorstel": a macOS notification for proposals that came up, unless EB MCP is in front
/// (then the user sees them already). A click opens the main window on Akkoord, on the proposal when there is one.
/// When notifications are not allowed, nothing happens: the count in the menu bar and the app show what waits.
@MainActor
final class Notifier: NSObject, UNUserNotificationCenterDelegate {
    static let shared = Notifier()
    private weak var app: AppModel?
    nonisolated private static let proposalKey = "proposal"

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
        if proposals.count == 1, let one = proposals.first {
            content.userInfo = [Self.proposalKey: NSNumber(value: one.id)]
        }
        let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        let center = UNUserNotificationCenter.current()
        Task {
            let granted = (try? await center.requestAuthorization(options: [.alert, .sound])) ?? false
            guard granted else { return }
            try? await center.add(request)
        }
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
