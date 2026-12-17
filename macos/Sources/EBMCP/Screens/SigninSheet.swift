import AppKit
import EbMcpKit
import SwiftUI

/// The steps of one account's sign-in, the field for a two-step code, and the diagnosis when it went wrong.
struct SigninSheet: View {
    let app: AppModel
    let accountID: String
    let close: () -> Void
    let edit: () -> Void

    @State private var progress = SigninProgress()
    @State private var code = ""
    @State private var codeError: String?
    @State private var sending = false
    @State private var showsDetails = false
    @State private var trace: SigninTrace?

    private var view: AccountView? { app.account(accountID) }
    private var event: SigninEvent? { view?.signin }
    private var step: SigninStep? { event?.step }
    private var ended: Bool { step != nil && !AccountTexts.isRunning(step) }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            if let view {
                Text("Inloggen bij \(view.account.label)").font(.title3.weight(.semibold))
                HStack(spacing: 10) {
                    Avatar(label: view.account.label, size: 32)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(view.account.label).fontWeight(.medium)
                        Text(view.account.store == .onePassword ? "1Password" : "Sleutelhanger").font(.caption).foregroundStyle(.secondary)
                    }
                }
                steps(onePassword: view.account.store == .onePassword)
                if step == .code { codeForm.transition(.opacity.combined(with: .move(edge: .top))) }
                if let message = event?.message, step == .failed || step == .unknown {
                    VStack(alignment: .leading, spacing: 8) {
                        Note(text: message)
                        if step == .unknown {
                            Button("Open e-Boekhouden in je browser", systemImage: "arrow.up.right.square") {
                                if let url = URL(string: loginUrl()) { NSWorkspace.shared.open(url) }
                            }
                            .controlSize(.small)
                        }
                    }
                    .transition(.opacity)
                }
                if step == .done {
                    Note(text: "Ingelogd\(event?.message.map { " bij \($0)" } ?? ""). De sessie staat alleen in het geheugen van EB MCP.", tone: .ok)
                        .transition(.opacity)
                }
                if step != nil { details }
            }
            Spacer(minLength: 0)
            buttons
        }
        .padding(20)
        .frame(width: 460)
        .frame(minHeight: 320)
        .animation(.easeOut(duration: 0.2), value: step)
        .animation(.easeOut(duration: 0.2), value: showsDetails)
        .onAppear { progress.update(step) }
        .onChange(of: step) { _, step in
            progress.update(step)
            if step == .code {
                code = ""
                codeError = nil
            }
            if showsDetails { trace = app.trace(of: accountID) }
        }
        .task(id: showsDetails) {
            // While the details are open the trace is read again each second, as long as the sign-in runs.
            guard showsDetails else { return }
            trace = app.trace(of: accountID)
            while !Task.isCancelled, AccountTexts.isRunning(step) {
                try? await Task.sleep(for: .seconds(1))
                trace = app.trace(of: accountID)
            }
        }
    }

    private func steps(onePassword: Bool) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(progress.rows(onePassword: onePassword), id: \.label) { row in
                HStack(spacing: 10) {
                    mark(row.state).frame(width: 18, height: 18)
                    Text(row.label).foregroundStyle(row.state == .waiting ? .secondary : .primary)
                }
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .animation(.easeOut(duration: 0.2), value: progress.rows(onePassword: onePassword))
    }

    @ViewBuilder private func mark(_ state: SigninRow.State) -> some View {
        ZStack {
            Circle().strokeBorder(.separator, lineWidth: 1).opacity(state == .waiting ? 1 : 0)
            ProgressView().controlSize(.small).opacity(state == .running ? 1 : 0)
            Image(systemName: "checkmark.circle.fill").foregroundStyle(.green).opacity(state == .done ? 1 : 0)
            Image(systemName: "exclamationmark.circle.fill").foregroundStyle(.red).opacity(state == .failed ? 1 : 0)
        }
        .animation(.easeOut(duration: 0.15), value: state)
    }

    private var codeForm: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 4) {
                Text("Code uit je authenticator-app").fontWeight(.medium)
                HelpTip(text: "Of een back-upcode. EB MCP geeft de code door aan e-Boekhouden en bewaart hem niet.")
            }
            HStack {
                TextField("Code", text: $code, prompt: Text("000000"))
                    .labelsHidden()
                    .textContentType(.oneTimeCode)
                    .font(.body.monospaced())
                    .textFieldStyle(.roundedBorder)
                    .onChange(of: code) { _, typed in
                        // An authenticator gives 6 digits; a backup code can hold letters too, up to 12 characters.
                        let clean = String(typed.filter { $0.isASCII && ($0.isLetter || $0.isNumber) }.prefix(12))
                        if clean != typed { code = clean }
                        if clean.count == 6, clean.allSatisfy(\.isNumber) { submit() }
                    }
                    .onSubmit(submit)
                Button { submit() } label: { BusyLabel(title: "Inloggen", busy: sending) }
                    .buttonStyle(.borderedProminent)
                    .disabled(sending || code.count < 6)
            }
            if let message = codeError ?? event?.message {
                Text(message).font(.caption).foregroundStyle(.red)
            }
        }
    }

    private var details: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button(showsDetails ? "Verberg details" : "Toon details", systemImage: "list.bullet") { showsDetails.toggle() }
                .buttonStyle(.borderless)
                .controlSize(.small)
            if showsDetails {
                Group {
                    if let trace {
                        ScrollView {
                            VStack(alignment: .leading, spacing: 2) {
                                ForEach(Array(trace.lines.enumerated()), id: \.offset) { _, line in
                                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                                        Text("\(line.ms) ms").foregroundStyle(.secondary).frame(width: 64, alignment: .trailing)
                                        Text(line.text).textSelection(.enabled)
                                    }
                                }
                            }
                            .font(.caption.monospaced())
                            .frame(maxWidth: .infinity, alignment: .leading)
                        }
                        .frame(maxHeight: 180)
                    } else {
                        Text("Nog niets vastgelegd.").font(.caption).foregroundStyle(.secondary)
                    }
                }
                .padding(8)
                .background(.fill.quaternary, in: .rect(cornerRadius: 6))
                .transition(.opacity)
            }
        }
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

    private func submit() {
        guard !sending, code.count >= 6 else { return }
        sending = true
        codeError = nil
        do {
            try app.sendCode(accountID, code)
        } catch {
            codeError = message(of: error)
        }
        sending = false
    }
}
