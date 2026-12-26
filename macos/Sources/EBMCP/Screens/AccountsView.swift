import EbMcpKit
import SwiftUI

/// Accounts: every e-Boekhouden account with where its password is and how its session stands, and the sheets to
/// add, change, remove and follow a sign-in.
struct AccountsView: View {
    @Bindable var app: AppModel
    @State private var selection: String?
    @State private var editing: AccountView?
    @State private var adding = false
    @State private var removing = RemoveConfirm()
    @State private var watching: String?
    @State private var startingAll = false
    /// Nothing until it is measured.
    @State private var width: CGFloat = 0
    /// How much room the table has. Each has its own column widths, that do not change while a table stands there: it moves its
    /// heads along then, and leaves the rows where they were.
    private enum Room { case narrow, normal, wide }
    private var room: Room { width == 0 ? .normal : width < 940 ? .narrow : width < 1150 ? .normal : .wide }
    /// Less than all columns need: the password then stands below the administration, and what an AI client may do below the name, so
    /// the session and the buttons stay in sight.
    private var narrow: Bool { room == .narrow }

    var body: some View {
        Group {
            if app.accounts.isEmpty {
                ContentUnavailableView {
                    Label("Nog geen accounts", systemImage: "person.2")
                } description: {
                    Text(Words.whole("Voeg een account toe met je gegevens uit 1Password of de sleutelhanger. EB MCP logt daarmee zelf in bij e-Boekhouden, op de achtergrond."))
                } actions: {
                    Button("Account toevoegen") { adding = true }
                        .buttonStyle(.borderedProminent)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .transition(.opacity)
            } else {
                table
                    .safeAreaInset(edge: .top, spacing: 0) { failures }
                    .safeAreaInset(edge: .bottom, spacing: 0) { cards }
                .transition(.opacity)
            }
        }
        .animation(.easeOut(duration: 0.2), value: app.accounts.isEmpty)
        .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
        .navigationTitle("Accounts")
        .toolbar {
            if app.accounts.count > 1 {
                Button {
                    startAll()
                } label: {
                    BusyLabel(title: "Alles inloggen", busy: startingAll || allSigningIn, inToolbar: true)
                }
                .disabled(signedOut.isEmpty || allSigningIn || startingAll)
                .help(signedOut.isEmpty ? "Alle accounts zijn ingelogd" : "Logt alle accounts in die niet ingelogd zijn, een paar tegelijk")
            }
            if !app.accounts.isEmpty {
                Button("Account toevoegen", systemImage: "plus") { adding = true }
                    .labelStyle(.titleAndIcon)
            }
        }
        .sheet(isPresented: $adding) {
            AccountForm(app: app, account: nil) { adding = false }
        }
        .sheet(item: editingBinding) { view in
            AccountForm(app: app, account: view) { editing = nil } remove: {
                editing = nil
                removing.ask(view.account.id)
            }
        }
        .sheet(item: watchingBinding) { view in
            SigninSheet(app: app, accountID: view.account.id) {
                watching = nil
            } edit: {
                watching = nil
                editing = app.account(view.account.id)
            }
        }
        // A sheet, not an alert: an alert closes on its button, and a failed remove must stay open with its error.
        .sheet(isPresented: removingShown) {
            if let id = removing.id, let view = app.account(id) {
                RemoveDialog(view: view, error: removing.error, busy: removing.busy) {
                    removing.close()
                } remove: {
                    remove()
                }
            }
        }
        .onChange(of: app.addRequest) { _, asked in
            guard asked else { return }
            adding = true
            app.addRequest = false
        }
        .onAppear {
            if app.addRequest {
                adding = true
                app.addRequest = false
            }
        }
        .onChange(of: codeAskedBy) { _, id in
            // A two-step code needs the user at once: its steps open.
            if let id, watching == nil { watching = id }
        }
    }

    // MARK: The table

    private var table: some View {
        Table(app.accounts, selection: $selection) {
            TableColumn("Account") { view in
                HStack(spacing: 10) {
                    Avatar(label: view.account.label, muted: view.session?.expired ?? true)
                    VStack(alignment: .leading, spacing: narrow ? 2 : 1) {
                        let layout = narrow ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(spacing: 6))
                        layout {
                            Text(view.account.label).fontWeight(.medium).lineLimit(1).help(view.account.label)
                            if let chip = AccountTexts.chip(view.account.rights) {
                                // Whole beside a long name: what an AI client may do here counts more than the end of the name.
                                Chip(text: chip.label, tone: chip.warns ? .warn : .info)
                                    .fixedSize()
                                    .help(AccountTexts.summary(view.account.rights))
                            }
                        }
                        Text(userLine(view.account)).font(.caption).foregroundStyle(.secondary).lineLimit(1).help(userLine(view.account))
                    }
                }
                .padding(.vertical, 4)
            }
            // A new table begins at its ideal widths and does not shrink from there, so together they are never more than there is. In a
            // normal window the other columns do not grow: the administration name, that tells accounts apart, gets the spare room.
            .width(min: narrow ? 156 : 260, ideal: narrow ? 156 : room == .wide ? 266 : 260, max: room == .normal ? 260 : .infinity)
            TableColumn("Administratie") { view in
                VStack(alignment: .leading, spacing: 2) {
                    Text(view.account.administration ?? "Na eerste keer inloggen")
                        .foregroundStyle(view.account.administration == nil ? .secondary : .primary)
                        .lineLimit(1)
                        .help(view.account.administration ?? "")
                    if narrow { PasswordPlace(account: view.account) }
                }
            }
            .width(min: narrow ? 92 : 150, ideal: narrow ? 92 : room == .wide ? 250 : 150)
            if !narrow {
                TableColumn("Wachtwoord") { view in
                    PasswordPlace(account: view.account)
                }
                .width(min: 150, ideal: 150, max: room == .wide ? .infinity : 150)
            }
            TableColumn("Sessie") { view in
                SessionCell(app: app, view: view) { watching = view.account.id }
            }
            // "Bezig met inloggen…" and "Wacht op zijn beurt…" whole.
            .width(min: 162, ideal: 162, max: room == .wide ? .infinity : 162)
            TableColumn("") { view in
                RowActions(app: app, view: view) {
                    editing = view
                } remove: {
                    removing.ask(view.account.id)
                }
            }
            // As wide as its buttons: the room it had beyond them goes to the administration name.
            .width(112)
        }
        .contextMenu(forSelectionType: String.self) { ids in
            if let id = ids.first, let view = app.account(id) {
                Button("Bewerken…") { editing = view }
                Button("Verwijderen…", role: .destructive) { removing.ask(view.account.id) }
            }
        } primaryAction: { ids in
            if let id = ids.first { editing = app.account(id) }
        }
        // A new table for each: the one that stood there keeps the widths and the row heights it had.
        .id(room)
    }

    private var cards: some View {
        HStack(alignment: .top, spacing: 12) {
            GroupBox {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Wat EB MCP bewaart").font(.headline)
                    Text("Per account alleen de naam, de gebruikersnaam of de 1Password-verwijzing, de administratienaam en waar het wachtwoord staat. Nooit een wachtwoord in de bestanden van de app. Sessies staan alleen in het geheugen en verdwijnen bij uitloggen, afsluiten of stilte.")
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(6)
            }
            GroupBox {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Sessies").font(.headline)
                    Text(Words.whole(sessionsText))
                        .foregroundStyle(.secondary)
                        .contentTransition(.opacity)
                    SettingsLink { Text("Wijzigen in Instellingen") }
                        .controlSize(.small)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(6)
            }
        }
        .padding(16)
        .background(.background)
    }

    private var sessionsText: String {
        if app.settings.keepSignedIn {
            return "Blijf ingelogd staat aan: EB MCP houdt elke sessie op de achtergrond actief bij e-Boekhouden en logt niet uit na stilte. Afsluiten vergeet altijd alle sessies; EB MCP bewaart ze nergens."
        }
        return "EB MCP vergeet de sessie van een account na \(idleText(app.settings.idleMinutes)) zonder aanroep van een AI-client; bij e-Boekhouden verloopt die daarna vanzelf. Afsluiten vergeet altijd alle sessies; EB MCP bewaart ze nergens."
    }

    // MARK: Helpers

    private func userLine(_ account: Account) -> String {
        account.store == .onePassword ? (account.username.isEmpty ? AccountTexts.opLabel(account) : account.username) : account.username
    }

    private var signedOut: [AccountView] {
        app.accounts.filter { $0.session.map(\.expired) ?? true }
    }

    private var allSigningIn: Bool {
        !signedOut.isEmpty && signedOut.allSatisfy(\.signingIn)
    }

    private var codeAskedBy: String? {
        app.accounts.first { $0.signin?.step == .code }?.account.id
    }

    /// A sign-in or sign-out that did not start, by account, until the next try.
    private var failures: some View {
        VStack(spacing: 8) {
            ForEach(app.accounts.filter { app.accountErrors[$0.account.id] != nil }, id: \.account.id) { view in
                Note(text: "\(view.account.label): \(app.accountErrors[view.account.id] ?? "")", tone: .bad)
                    .transition(Motion.slide(.top))
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, app.accountErrors.isEmpty ? 0 : 8)
        .animation(.easeOut(duration: 0.2), value: app.accountErrors)
    }

    private func startAll() {
        guard !startingAll else { return }
        startingAll = true
        Task {
            await app.signInAll()
            startingAll = false
        }
    }

    private func remove() {
        guard let id = removing.start() else { return }
        Task {
            do {
                try await app.removeAccount(id)
                removing.close()
            } catch {
                removing.failed(message(of: error))
            }
        }
    }

    private var editingBinding: Binding<AccountView?> {
        Binding(get: { editing }, set: { editing = $0 })
    }

    private var watchingBinding: Binding<AccountView?> {
        Binding(get: { watching.flatMap(app.account) }, set: { if $0 == nil { watching = nil } })
    }

    private var removingShown: Binding<Bool> {
        Binding(get: { removing.id != nil }, set: { if !$0 { removing.close() } })
    }
}

/// "30 minuten", "1 uur", "4 uur".
func idleText(_ minutes: UInt32) -> String {
    switch minutes {
    case 60: "1 uur"
    case 240: "4 uur"
    default: "\(minutes) minuten"
    }
}

/// Where an account's password is: 1Password with its item, or the keychain.
private struct PasswordPlace: View {
    let account: Account

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Chip(text: account.store == .onePassword ? "1Password" : "Sleutelhanger", tone: account.store == .onePassword ? .info : .plain)
            Text(account.store == .onePassword ? AccountTexts.opLabel(account) : "Touch ID bij elk gebruik")
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .help(account.store == .onePassword ? AccountTexts.opLabel(account) : "")
        }
    }
}

/// How an account's session stands, and under it how long it still holds or a link to the sign-in's details.
private struct SessionCell: View {
    let app: AppModel
    let view: AccountView
    let details: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            StatusDot(tone: state.tone)
            VStack(alignment: .leading, spacing: 1) {
                Text(state.text).lineLimit(1).help(state.title ?? state.text)
                ZStack(alignment: .leading) {
                    if hasDetails {
                        Button("Toon details", action: details)
                            .buttonStyle(.link)
                            .font(.caption)
                            .accessibilityLabel("Details van het inloggen bij \(view.account.label)")
                            .transition(.opacity)
                    } else if let sub = state.sub {
                        Text(sub).font(.caption).foregroundStyle(.secondary).help(state.title ?? sub)
                            .transition(.opacity)
                    }
                }
                .animation(.easeOut(duration: 0.15), value: hasDetails)
            }
        }
    }

    private var failure: String? {
        guard view.session == nil, let event = view.signin, event.step == .failed || event.step == .unknown else { return nil }
        return event.message ?? "Inloggen mislukt"
    }

    private var hasDetails: Bool { view.signingIn || failure != nil }

    private var state: (tone: StatusDot.Tone, text: String, sub: String?, title: String?) {
        if view.signingIn {
            return (.running, view.signin?.step == .queued ? "Wacht op zijn beurt…" : "Bezig met inloggen…", nil, nil)
        }
        if let session = view.session {
            if session.expired { return (.bad, "Sessie verlopen", nil, nil) }
            let valid = validity(session.lastUsedAt)
            return (.on, Words.sessionAge(startedAt: session.startedAt, now: app.now), valid.sub, valid.title)
        }
        if let failure { return (.bad, "Inloggen mislukt", nil, failure) }
        return (.off, view.account.administration == nil ? "Nog nooit ingelogd" : "Niet ingelogd", nil, nil)
    }

    /// How long a session still stands: EB MCP forgets it a set time after its last use, unless Blijf ingelogd is on.
    private func validity(_ lastUsedAt: UInt64) -> (sub: String, title: String) {
        if app.settings.keepSignedIn {
            return ("Blijft ingelogd", "Blijf ingelogd staat aan: EB MCP houdt de sessie actief tot je uitlogt of EB MCP afsluit.")
        }
        let until = lastUsedAt + UInt64(app.settings.idleMinutes) * 60_000
        let left = until < app.now + 60_000 ? "minder dan 1 min" : Words.since(app.now - (until - app.now), now: app.now)
        return ("Nog \(left) geldig",
                "EB MCP vergeet deze sessie om \(AccountTexts.clock(until)), \(idleText(app.settings.idleMinutes)) na het laatste gebruik. Elke aanroep van een AI-client zet die tijd opnieuw.")
    }
}

/// Sign in or out, edit and remove, at the end of a row. The icon buttons fade in on hover of the row.
private struct RowActions: View {
    let app: AppModel
    let view: AccountView
    let edit: () -> Void
    let remove: () -> Void

    private var signedIn: Bool { view.session.map { !$0.expired } ?? false }

    var body: some View {
        HStack(spacing: 6) {
            Spacer(minLength: 0)
            ZStack {
                if signedIn {
                    Button("Uitloggen") { app.signOut(view.account.id) }
                        .buttonStyle(.bordered)
                        .transition(.opacity)
                } else if view.session?.expired == true {
                    // "Sessie verlopen" stands beside it; the longer words were cut to "Opnieuw in…" here.
                    Button { app.signIn(view.account.id) } label: { BusyLabel(title: "Inloggen", busy: view.signingIn) }
                        .buttonStyle(.borderedProminent)
                        .disabled(view.signingIn)
                        .accessibilityLabel("Opnieuw inloggen bij \(view.account.label)")
                        .transition(.opacity)
                } else {
                    Button { app.signIn(view.account.id) } label: { BusyLabel(title: "Inloggen", busy: view.signingIn) }
                        .buttonStyle(.bordered)
                        .disabled(view.signingIn)
                        .transition(.opacity)
                }
            }
            .controlSize(.small)
            .animation(.easeOut(duration: 0.15), value: signedIn)
            Button("Bewerken", systemImage: "pencil", action: edit)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Bewerken")
                .accessibilityLabel("\(view.account.label) bewerken")
            Button("Verwijderen", systemImage: "trash", role: .destructive, action: remove)
                .labelStyle(.iconOnly)
                .buttonStyle(.borderless)
                .help("Verwijderen")
                .accessibilityLabel("\(view.account.label) verwijderen")
        }
    }
}

extension AccountView: Identifiable {
    public var id: String { account.id }
}

/// "X verwijderen?": what removing does, the error when it failed, and the two buttons.
private struct RemoveDialog: View {
    let view: AccountView
    let error: String?
    let busy: Bool
    let cancel: () -> Void
    let remove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.title2)
                    .foregroundStyle(.red)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 6) {
                    Text("\(view.account.label) verwijderen?").font(.headline)
                    Text(Words.whole(AccountTexts.removeText(store: view.account.store)))
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if let error {
                Note(text: error, tone: .bad).transition(.opacity)
            }
            HStack {
                Spacer()
                Button("Annuleren", action: cancel)
                    .keyboardShortcut(.cancelAction)
                    .disabled(busy)
                Button(role: .destructive, action: remove) { BusyLabel(title: "Verwijderen", busy: busy) }
                    .buttonStyle(.borderedProminent)
                    .tint(.red)
                    .disabled(busy)
            }
        }
        .padding(20)
        .frame(width: 420)
        .animation(.easeOut(duration: 0.2), value: error)
    }
}
