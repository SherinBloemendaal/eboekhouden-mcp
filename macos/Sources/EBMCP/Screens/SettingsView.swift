import AppKit
import EbMcpKit
import ServiceManagement
import SwiftUI

/// Instellingen (Cmd+,): appearance, when sessions end, how a change that needs approval reaches the AI client,
/// and the diagnosis of the last sign-ins. Changes save at once, as in macOS settings.
struct SettingsView: View {
    enum Card { case general, view, approval, keep }

    let app: AppModel
    @State private var errors: [Card: String] = [:]
    @State private var autostart = LoginItem.isEnabled
    @State private var traces: [SigninTrace] = []
    @State private var open: String?
    @State private var firstLoad = true
    @State private var notifications: Notifier.Permission = .unknown
    /// A shorter time to keep things, until it is confirmed: what is older goes within a minute.
    @State private var shorter: Shorter?
    /// What goes for the first time, and when.
    @State private var forgetting: String?

    private struct Shorter {
        let key: WritableKeyPath<EbMcpKit.Settings, UInt32>
        let days: UInt32
        let text: String
    }

    private var settings: EbMcpKit.Settings { app.settings }

    var body: some View {
        Form {
            Section("Algemeen") {
                Toggle(isOn: Binding(get: { autostart }, set: setAutostart)) {
                    Text("Openen bij inloggen")
                    Text("EB MCP start dan op de achtergrond, alleen in de menubalk.")
                }
                Toggle(isOn: binding(\.showInDock, card: .general)) {
                    Text("Toon in Dock")
                    Text("Uit: alleen in de menubalk. Sluit je het venster, dan blijft EB MCP altijd draaien.")
                }
                error(.general)
            }

            Section {
                Picker(selection: binding(\.appearance, card: .view)) {
                    Text("Systeem").tag(Appearance.system)
                    Text("Licht").tag(Appearance.light)
                    Text("Donker").tag(Appearance.dark)
                } label: {
                    HStack(spacing: 6) {
                        Text("Weergave")
                        HelpTip(text: "Systeem volgt de instelling van je Mac.")
                    }
                }
                .pickerStyle(.segmented)
                Toggle(isOn: binding(\.keepSignedIn, card: .view)) {
                    Text("Blijf ingelogd")
                    Text(Words.whole("EB MCP houdt elke sessie op de achtergrond actief bij e-Boekhouden, ook als je lang niets doet. Uit: uitloggen na stilte."))
                }
                Picker(selection: binding(\.idleMinutes, card: .view)) {
                    Text("15 minuten").tag(UInt32(15))
                    Text("30 minuten").tag(UInt32(30))
                    Text("1 uur").tag(UInt32(60))
                    Text("4 uur").tag(UInt32(240))
                } label: {
                    HStack(spacing: 6) {
                        Text("Uitloggen na stilte")
                        HelpTip(text: Words.whole((settings.keepSignedIn
                            ? "Staat uit zolang Blijf ingelogd aan staat."
                            : "Stilte: geen aanroep van een AI-client voor dat account.")
                            + " Afsluiten vergeet altijd alle sessies; EB MCP bewaart ze nergens. Na een update log je zelf opnieuw in\(settings.keepSignedIn ? ", en ook als e-Boekhouden een sessie toch beëindigt" : "")."))
                    }
                }
                .disabled(settings.keepSignedIn)
                error(.view)
            } header: {
                Text("Weergave en sessies")
            }

            Section("Akkoord") {
                Toggle(isOn: binding(\.notifyApprovals, card: .approval)) {
                    Text("Melding bij een nieuw voorstel")
                    Text("Een melding van macOS met de wijziging en het account, als EB MCP niet voorop staat. Klik erop om het voorstel te openen.")
                }
                .onChange(of: settings.notifyApprovals) { _, on in
                    guard on else { return }
                    Task { notifications = await Notifier.shared.requestPermission() }
                }
                if settings.notifyApprovals, notifications == .denied {
                    Note(text: "macOS laat geen meldingen van EB MCP door. Wat wacht, zie je in de menubalk en op Akkoord.", tone: .warn) {
                        Button("Meldingen openen") { NSWorkspace.shared.open(Notifier.settingsURL) }
                    }
                    .transition(.opacity)
                }
                Toggle(isOn: binding(\.waitForApproval, card: .approval)) {
                    Text("Wacht op akkoord in de aanroep")
                    Text("De AI-client wacht op je antwoord en gaat daarna zelf verder. Uit: hij hoort meteen dat de wijziging wacht en vraagt de uitkomst later op.")
                }
                Picker(selection: binding(\.waitMinutes, card: .approval)) {
                    Text("1 minuut").tag(UInt32(1))
                    Text("2 minuten").tag(UInt32(2))
                    Text("5 minuten").tag(UInt32(5))
                    Text("10 minuten").tag(UInt32(10))
                } label: {
                    HStack(spacing: 6) {
                        Text("Hoogstens wachten")
                        HelpTip(text: settings.waitForApproval
                            ? "Daarna wacht de wijziging gewoon verder op Akkoord. Claude Desktop wacht hooguit 50 seconden."
                            : "Staat uit zolang Wacht op akkoord in de aanroep uit staat.")
                    }
                }
                .disabled(!settings.waitForApproval)
                error(.approval)
            }

            keepSection

            Section {
                if traces.isEmpty {
                    Text("Nog geen aanmeldingen sinds EB MCP startte.").foregroundStyle(.secondary)
                }
                ForEach(traces, id: \.key) { trace in
                    TraceRow(trace: trace, open: Binding(
                        get: { open == trace.key },
                        set: { open = $0 ? trace.key : nil }
                    ))
                }
                HStack {
                    Button { loadTraces() } label: { Label("Vernieuwen", systemImage: "arrow.clockwise") }
                    Button { openLogFolder() } label: { Label("Open logmap", systemImage: "folder") }
                }
                .controlSize(.small)
            } header: {
                HStack(spacing: 6) {
                    Text("Diagnose")
                    HelpTip(text: Words.whole("De laatste aanmeldingen, stap voor stap: wat EB MCP naar e-Boekhouden stuurde en terugkreeg. Zonder wachtwoorden, codes of tokens, dus veilig om te delen."))
                }
            }
        }
        .formStyle(.grouped)
        .frame(width: 600, height: 680)
        .navigationTitle("Instellingen")
        .animation(.easeOut(duration: 0.2), value: errors)
        .animation(.easeOut(duration: 0.2), value: traces.map(\.key))
        .animation(.easeOut(duration: 0.2), value: notifications)
        // Back from Systeeminstellingen, the note follows what was changed there.
        .task { notifications = await Notifier.shared.permission() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            Task { notifications = await Notifier.shared.permission() }
        }
        .onAppear {
            autostart = LoginItem.isEnabled
            forgetting = app.core.forgettingNotice()
            loadTraces()
        }
        .alert("Korter bewaren?", isPresented: Binding(get: { shorter != nil }, set: { if !$0 { shorter = nil } }), presenting: shorter) { choice in
            Button("Annuleren", role: .cancel) {}
            Button("Korter bewaren", role: .destructive) { keep(choice.key, choice.days) }
        } message: { choice in
            Text("\(choice.text) Dit komt niet terug.")
        }
        // A sign-in that starts or moves on, here or in the menu bar panel, shows up without Vernieuwen.
        .onChange(of: app.accounts.map(\.signingIn)) { loadTraces() }
        .task {
            // While a shown sign-in has no outcome yet, the list reloads every 2 seconds.
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                if traces.contains(where: { $0.outcome == nil }) { loadTraces() }
            }
        }
    }

    /// How long EB MCP keeps what it holds of the books.
    private var keepSection: some View {
        Section("Bewaren") {
            Picker(selection: keeping(\.historyDays, what: "Van wijzigingen ouder dan %@ gaan de namen, bedragen en teksten weg.")) {
                ForEach([30, 90, 180, 365] as [UInt32], id: \.self) { Text(Self.days($0)).tag($0) }
            } label: {
                Text("Geschiedenis van Akkoord")
                Text("Daarna gaan de namen, bedragen en teksten weg. Nummer, datum, bedrijf, soort en uitkomst blijven.")
            }
            Picker(selection: keeping(\.requestDays, what: "Verzoeken ouder dan %@ gaan weg.")) {
                ForEach([7, 14, 30, 90] as [UInt32], id: \.self) { Text(Self.days($0)).tag($0) }
            } label: {
                Text("Verzoeken")
                Text("Daarna gaan ze helemaal weg. Het dashboard telt door.")
            }
            Text("Wat nog wacht of loopt, blijft heel. Een onbekende uitkomst ook, tot je bij Akkoord meldt dat je hebt gekeken. Exports en back-ups ruimt EB MCP niet op: verwijder die zelf.")
                .font(.callout).foregroundStyle(.secondary)
            if let forgetting { Note(text: forgetting, tone: .warn) }
            error(.keep)
        }
    }

    @ViewBuilder private func error(_ card: Card) -> some View {
        if let text = errors[card] {
            Note(text: text, tone: .bad).transition(.opacity)
        }
    }

    /// A setting that saves at once; a failure shows in its own card and the switch goes back.
    private func binding<Value>(_ key: WritableKeyPath<EbMcpKit.Settings, Value>, card: Card) -> Binding<Value> {
        Binding(
            get: { app.settings[keyPath: key] },
            set: { value in
                var next = app.settings
                next[keyPath: key] = value
                errors[card] = nil
                do {
                    try app.saveSettings(next)
                } catch {
                    errors[card] = message(of: error)
                }
            }
        )
    }

    private static func days(_ days: UInt32) -> String { days == 365 ? "1 jaar" : "\(days) dagen" }

    /// How long something is kept: longer saves at once, shorter is asked first.
    private func keeping(_ key: WritableKeyPath<EbMcpKit.Settings, UInt32>, what: String) -> Binding<UInt32> {
        Binding(
            get: { app.settings[keyPath: key] },
            set: { days in
                if days < app.settings[keyPath: key] {
                    shorter = Shorter(key: key, days: days, text: what.replacingOccurrences(of: "%@", with: Self.days(days)))
                } else {
                    keep(key, days)
                }
            }
        )
    }

    private func keep(_ key: WritableKeyPath<EbMcpKit.Settings, UInt32>, _ days: UInt32) {
        binding(key, card: .keep).wrappedValue = days
        // It names the days that were chosen.
        forgetting = app.core.forgettingNotice()
    }

    private func setAutostart(_ enabled: Bool) {
        errors[.general] = nil
        do {
            autostart = try LoginItem.set(enabled)
            if enabled, LoginItem.needsApproval {
                errors[.general] = "Sta EB MCP toe bij Inloggen in Systeeminstellingen > Algemeen > Inlogonderdelen."
                SMAppServiceSettings.open()
            }
        } catch {
            autostart = LoginItem.isEnabled
            // The system's own text can be English; the reason goes to the log.
            FileHandle.standardError.write(Data("Opstarten bij inloggen: \(error)\n".utf8))
            errors[.general] = enabled
                ? "EB MCP kon zich niet aanmelden als inlogonderdeel. Probeer het opnieuw, of voeg het toe in Systeeminstellingen > Algemeen > Inlogonderdelen."
                : "EB MCP kon zich niet afmelden als inlogonderdeel. Haal het weg in Systeeminstellingen > Algemeen > Inlogonderdelen."
        }
    }

    private func loadTraces() {
        traces = app.core.signinTraces()
        // The newest one opens the first time; after that the user's choice stays, also when new ones arrive.
        if firstLoad, let first = traces.first { open = first.key }
        firstLoad = false
    }

    private func openLogFolder() {
        let folder = Launch.logFolder
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        NSWorkspace.shared.open(folder)
    }
}

/// Login Items in System Settings, where the user allows a login item macOS holds back.
enum SMAppServiceSettings {
    static func open() {
        SMAppService.openSystemSettingsLoginItems()
    }
}

extension SigninTrace {
    var key: String { "\(startedAt):\(accountId)" }
}

/// One sign-in: its account, when, how it ended, and its lines when opened.
private struct TraceRow: View {
    let trace: SigninTrace
    @Binding var open: Bool

    var body: some View {
        DisclosureGroup(isExpanded: $open.animation(.easeOut(duration: 0.2))) {
            // The same lines as the sign-in sheet shows: seconds since the start, and Kopieer diagnose.
            TraceLines(trace: trace, maxHeight: 240)
        } label: {
            HStack(spacing: 8) {
                Text(trace.label).fontWeight(.medium)
                Spacer()
                Text(ApprovalTexts.stamp(trace.startedAt)).font(.callout).foregroundStyle(.secondary)
                let outcome = AccountTexts.outcome(trace.outcome)
                Chip(outcome.text, status: outcome.tone)
            }
        }
    }
}
