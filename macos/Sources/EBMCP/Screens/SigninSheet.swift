import AppKit
import EbMcpKit
import SwiftUI

/// One account's sign-in in a sheet: whose it is, its steps (SigninSteps), and the buttons for what comes next.
struct SigninSheet: View {
    let app: AppModel
    let accountID: String
    let close: () -> Void
    let edit: () -> Void

    private var view: AccountView? { app.account(accountID) }
    private var step: SigninStep? { view?.signin?.step }
    private var ended: Bool { step != nil && !AccountTexts.isRunning(step) }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let view {
                Text("Inloggen bij \(view.account.label)").font(.title3.weight(.semibold))
                HStack(spacing: 10) {
                    Avatar(label: view.account.label, size: 32, muted: view.session?.expired ?? true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(view.account.label).fontWeight(.medium)
                        Text(view.account.store == .onePassword ? "1Password" : "Sleutelhanger").font(.caption).foregroundStyle(.secondary)
                    }
                }
                SigninSteps(app: app, accountID: accountID)
            }
            Spacer(minLength: 0)
            buttons
        }
        .padding(20)
        .frame(width: 460)
        .frame(minHeight: 320)
        .animation(.easeOut(duration: 0.2), value: step)
    }

    private var buttons: some View {
        HStack {
            Spacer()
            if !ended {
                Button("Annuleren") {
                    app.cancelSignIn(accountID)
                    close()
                }
                .keyboardShortcut(.cancelAction)
            } else {
                if step == .failed { Button("Gegevens wijzigen", action: edit) }
                if step != .done {
                    Button("Opnieuw") { app.signIn(accountID) }
                        .buttonStyle(.borderedProminent)
                }
                Button("Sluiten", action: close)
                    .keyboardShortcut(step == .done ? .defaultAction : .cancelAction)
            }
        }
    }
}
