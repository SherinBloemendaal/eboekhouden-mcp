import EbMcpKit
import SwiftUI

/// Add or change an account. Passwords go straight to the Keychain; the app keeps none.
struct AccountForm: View {
    let app: AppModel
    let account: AccountView?
    let close: () -> Void
    var remove: (() -> Void)?

    @State private var label: String
    @State private var store: CredentialStore
    @State private var opRef: String
    @State private var opTitle: String?
    @State private var opVault: String?
    @State private var pickedUser: String?
    @State private var username: String
    @State private var password = ""
    @State private var showsPassword = false
    @State private var rights: Rights
    /// The account as this form opened with it. `account` goes on changing, also by what another program sets.
    @State private var opened: AccountInput?
    @State private var opMode: OpMode
    @State private var pickerOpen = false
    @State private var error: String?
    @State private var busy = false

    enum OpMode { case card, picker, manual }

    init(app: AppModel, account: AccountView?, close: @escaping () -> Void, remove: (() -> Void)? = nil) {
        self.app = app
        self.account = account
        self.close = close
        self.remove = remove
        let current = account?.account
        _label = State(initialValue: current?.label ?? "")
        _store = State(initialValue: current?.store ?? .onePassword)
        _opRef = State(initialValue: current?.opRef ?? "")
        _opTitle = State(initialValue: current?.opTitle)
        _opVault = State(initialValue: current?.opVault)
        _pickedUser = State(initialValue: current?.store == .onePassword && current?.username.isEmpty == false ? current?.username : nil)
        _username = State(initialValue: current?.store == .system ? current!.username : "")
        _rights = State(initialValue: current?.rights ?? AccountTexts.presets[0].rights)
        _opened = State(initialValue: current.map {
            AccountInput(
                label: $0.label,
                username: $0.username,
                store: $0.store,
                opRef: $0.opRef,
                opTitle: $0.opTitle,
                opVault: $0.opVault,
                rights: $0.rights
            )
        })
        _opMode = State(initialValue: current?.opRef == nil ? .picker : .card)
    }

    private var editing: Bool { account != nil }
    private var signedIn: Bool { account?.session.map { !$0.expired } ?? false }

    var body: some View {
        VStack(spacing: 0) {
            header
            Form {
                signInSection
                rightsSection
            }
            .formStyle(.grouped)
            .animation(.easeOut(duration: 0.2), value: store)
            .animation(.easeOut(duration: 0.2), value: opMode)
            // Above the buttons and not in the form: that scrolls, and at its end the reason stood out of sight.
            if let error {
                Note(text: error).padding(.horizontal, 20).padding(.top, 8).transition(.opacity)
            }
            footer
        }
        .animation(.easeOut(duration: 0.2), value: error)
        .sheetSize(CGSize(width: 620, height: 680))
    }

    private var header: some View {
        HStack(spacing: 12) {
            Avatar(label: label.isEmpty ? "Nieuw account" : label, size: 40, muted: !signedIn)
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 6) {
                    Text(title).font(.title3.weight(.semibold)).lineLimit(1)
                    if account != nil, account?.account.administration == nil {
                        HelpTip(text: "De administratienaam volgt na de eerste keer inloggen.")
                    }
                }
                // Which account this is: its administration, once known.
                if let administration = account?.account.administration {
                    Text("Administratie \(administration)").foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer()
            if let account {
                let expired = account.session?.expired ?? false
                HStack(spacing: 5) {
                    StatusDot(tone: account.session == nil ? .off : expired ? .bad : .on)
                    Text(account.session == nil ? "Niet ingelogd" : expired ? "Sessie verlopen" : "Ingelogd")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
            }
        }
        .padding(.horizontal, 20)
        .padding(.top, 18)
        .padding(.bottom, 4)
    }

    private var title: String {
        let typed = label.trimmingCharacters(in: .whitespaces)
        if !typed.isEmpty { return editing ? "\(typed) bewerken" : typed }
        return editing ? "\(account!.account.label) bewerken" : "Account toevoegen"
    }

    // MARK: Signing in

    private var signInSection: some View {
        Section("Inloggen bij e-Boekhouden") {
            TextField("Naam in EB MCP", text: $label, prompt: Text("Studio Noord"))
                .onChange(of: label) { _, value in if value.count > 60 { label = String(value.prefix(60)) } }
            Picker(selection: $store) {
                Text("1Password").tag(CredentialStore.onePassword)
                Text("Sleutelhanger").tag(CredentialStore.system)
            } label: {
                HStack(spacing: 4) {
                    Text("Wachtwoord staat in")
                    HelpTip(text: store == .onePassword
                        ? "EB MCP bewaart alleen een op://-verwijzing en leest het item via de 1Password-CLI, alleen bij het inloggen. 1Password vraagt zelf om toestemming."
                        : "Gebruikersnaam en wachtwoord in je sleutelhanger, met Touch ID bij elk gebruik. EB MCP schrijft het wachtwoord nergens anders weg.")
                }
            }
            .pickerStyle(.segmented)
            if store == .onePassword {
                onePasswordRows
            } else {
                TextField("Gebruikersnaam of e-mailadres", text: $username)
                    .textContentType(.username)
                    .autocorrectionDisabled()
                    .transition(.opacity)
                LabeledContent("Wachtwoord") {
                    HStack {
                        Group {
                            if showsPassword {
                                TextField("Wachtwoord", text: $password, prompt: passwordPrompt)
                            } else {
                                SecureField("Wachtwoord", text: $password, prompt: passwordPrompt)
                            }
                        }
                        .labelsHidden()
                        .textContentType(.newPassword)
                        Button(showsPassword ? "Verbergen" : "Tonen") { showsPassword.toggle() }
                            .controlSize(.small)
                    }
                }
                .transition(.opacity)
            }
        }
    }

    private var passwordPrompt: Text? {
        editing && account?.account.store == .system ? Text("Leeg laten om het huidige te houden") : nil
    }

    @ViewBuilder private var onePasswordRows: some View {
        LabeledContent("1Password-item") {
            switch opMode {
            case .card:
                HStack(spacing: 10) {
                    Image(systemName: "key.fill").foregroundStyle(.tint)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(opTitle ?? opRef)
                            .font(opTitle == nil ? .body.monospaced() : .body)
                            .lineLimit(1)
                        Text(cardSub).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer(minLength: 8)
                    Button("Wijzigen") {
                        opMode = .picker
                        pickerOpen = true
                    }
                    .controlSize(.small)
                }
                .transition(.opacity)
            case .picker:
                Button("Kies uit 1Password…", systemImage: "magnifyingglass") { pickerOpen = true }
                    .transition(.opacity)
            case .manual:
                TextField("Verwijzing", text: $opRef, prompt: Text("op://Werk/e-Boekhouden Studio Noord"))
                    .labelsHidden()
                    .font(.body.monospaced())
                    .autocorrectionDisabled()
                    .onChange(of: opRef) { _, _ in
                        guard opMode == .manual else { return }
                        opTitle = nil
                        opVault = nil
                    }
                    .transition(.opacity)
            }
        }
        .popover(isPresented: $pickerOpen, arrowEdge: .trailing) {
            OpItemPicker(app: app, current: opRef.isEmpty ? nil : opRef, pick: pick) {
                pickerOpen = false
                if !opRef.isEmpty { opMode = .card }
            }
        }
        HStack {
            Spacer()
            if opMode == .manual {
                Button("Kies uit de lijst") {
                    opMode = .picker
                    pickerOpen = true
                }
            } else {
                Button("Verwijzing zelf invullen") {
                    opMode = .manual
                    pickerOpen = false
                }
            }
        }
        .buttonStyle(.link)
    }

    private var cardSub: String {
        guard opTitle != nil else { return "Zelf ingevulde verwijzing" }
        let parts = [opVault, pickedUser].compactMap { $0 }.filter { !$0.isEmpty }
        return parts.isEmpty ? "1Password" : parts.joined(separator: " · ")
    }

    private func pick(_ item: OpItem) {
        pickedUser = item.username.isEmpty ? nil : item.username
        opRef = item.reference
        opTitle = item.title.isEmpty ? nil : item.title
        opVault = item.vault.isEmpty ? nil : item.vault
        if label.trimmingCharacters(in: .whitespaces).isEmpty, !item.title.isEmpty { label = String(item.title.prefix(60)) }
        opMode = .card
        pickerOpen = false
    }

    // MARK: Rights

    private var rightsSection: some View {
        Section {
            HStack(spacing: 8) {
                ForEach(AccountTexts.presets) { preset in
                    PresetTile(preset: preset, chosen: AccountTexts.preset(of: rights)?.id == preset.id) {
                        rights = preset.rights
                    }
                }
            }
            ForEach(AccountTexts.kinds) { kind in
                // The choice in a row of its own content: a Picker that keeps its size drops below its own label.
                LabeledContent {
                    Picker(kind.label, selection: level(kind)) {
                        ForEach(kind.levels, id: \.self) { level in
                            Text(AccountTexts.label(level)).tag(level)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .fixedSize()
                } label: {
                    HStack(spacing: 4) {
                        Text(kind.label)
                            .foregroundStyle(rights[keyPath: kind.id] == .off ? .secondary : .primary)
                        HelpTip(text: kind.explanation)
                    }
                }
            }
            if rights.delete == .auto {
                Note(text: "Verwijderen zonder akkoord: een AI-client kan iets weghalen zonder dat jij het eerst ziet, en dat komt niet terug.", tone: .bad)
                    .transition(.opacity)
            }
        } header: {
            HStack {
                Text("Wat AI-clients in dit account mogen")
                Spacer()
                Text(AccountTexts.preset(of: rights)?.label ?? "Eigen instelling")
                    .foregroundStyle(.secondary)
                    .contentTransition(.opacity)
                    .animation(.easeOut(duration: 0.15), value: AccountTexts.preset(of: rights)?.id)
            }
        }
        .animation(.easeOut(duration: 0.2), value: rights.delete)
    }

    private func level(_ kind: RightKind) -> Binding<Level> {
        Binding(get: { rights[keyPath: kind.id] }, set: { rights[keyPath: kind.id] = $0 })
    }

    // MARK: Footer

    private var footer: some View {
        HStack(spacing: 10) {
            if let remove {
                Button("Account verwijderen…", role: .destructive, action: remove)
                    .buttonStyle(.link)
                    .statusText(.bad)
            }
            if let note = footNote {
                Text(note).font(.caption).foregroundStyle(.secondary).lineLimit(2).help(note)
            }
            Spacer()
            Button("Annuleren", role: .cancel, action: close)
                .keyboardShortcut(.cancelAction)
            Button { save() } label: { BusyLabel(title: "Opslaan", busy: busy) }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(busy)
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 14)
    }

    private var footNote: String? {
        if !editing { return "Opslaan logt één keer in om de gegevens te controleren en de administratienaam op te halen." }
        return signedIn ? "Wijzigingen gelden vanaf de volgende keer inloggen; de lopende sessie blijft." : nil
    }

    private func save() {
        guard !busy else { return }
        busy = true
        error = nil
        let input = AccountInput(
            label: label,
            username: store == .system ? username : (opened?.username ?? ""),
            store: store,
            opRef: store == .onePassword ? opRef : nil,
            opTitle: store == .onePassword ? opTitle : nil,
            opVault: store == .onePassword ? opVault : nil,
            rights: rights
        )
        let secret = store == .system && !password.isEmpty ? password : nil
        let id = account?.account.id
        Task {
            do {
                if let id, let opened {
                    try await app.updateAccount(id, before: opened, input, password: secret)
                } else {
                    try await app.addAccount(input, password: secret)
                }
                password = ""
                busy = false
                close()
            } catch {
                busy = false
                self.error = message(of: error)
            }
        }
    }
}

/// One of the usual choices, as a tile: its name and what it means, which is what tells the three apart.
private struct PresetTile: View {
    let preset: RightsPreset
    let chosen: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Hovering { hovering in
                VStack(alignment: .leading, spacing: 4) {
                    Text(preset.label).fontWeight(.semibold)
                    Text(Words.whole(preset.description))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }
                .padding(10)
                .frame(maxWidth: .infinity, minHeight: 92, alignment: .topLeading)
                .background(chosen ? AnyShapeStyle(.tint.opacity(0.12)) : AnyShapeStyle(.fill.quaternary.opacity(hovering ? 1 : 0.6)),
                            in: .rect(cornerRadius: 8))
                .overlay {
                    RoundedRectangle(cornerRadius: 8)
                        .strokeBorder(chosen ? AnyShapeStyle(.tint) : AnyShapeStyle(.separator), lineWidth: chosen ? 1.5 : 0.5)
                }
                .contentShape(.rect)
            }
        }
        .buttonStyle(.plain)
        .animation(.easeOut(duration: 0.15), value: chosen)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}
