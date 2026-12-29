import Foundation

/// One kind of change an account sets a level for, as the app names it.
public struct RightKind: Identifiable, Sendable {
    public let id: WritableKeyPath<Rights, Level> & Sendable
    public let label: String
    public let explanation: String
    /// What leaves or reaches far never goes without approval.
    public let levels: [Level]
}

/// One of the usual choices in one click.
public struct RightsPreset: Identifiable, Sendable {
    public let id: String
    public let label: String
    public let description: String
    public let rights: Rights
}

public enum AccountTexts {
    public static func label(_ level: Level) -> String {
        switch level {
        case .off: "Uit"
        case .ask: "Met akkoord"
        case .auto: "Zonder akkoord"
        }
    }

    public static let kinds: [RightKind] = [
        RightKind(id: \.change, label: "Boeken en wijzigen",
                  explanation: "Mutaties, facturen, relaties en al het andere toevoegen of wijzigen. Is terug te draaien. Een abonnement dat zichzelf mailt en de tekst van een mailsjabloon vragen altijd akkoord.",
                  levels: [.off, .ask, .auto]),
        RightKind(id: \.delete, label: "Verwijderen", explanation: "Wat weg is, komt niet terug.", levels: [.off, .ask, .auto]),
        RightKind(id: \.send, label: "Versturen",
                  explanation: "Mail, Peppol, het incasso- of betaalbestand en berichten aan de accountant. Gaat nooit zonder akkoord.",
                  levels: [.off, .ask]),
        RightKind(id: \.heavy, label: "Ingrijpend",
                  explanation: "Crediteren, in bulk factureren of boeken, afboeken, open posten verrekenen, de beginbalans, bedrijfsgegevens, de opmaak van facturen en een btw-aangifte verwerken. Gaat nooit zonder akkoord.",
                  levels: [.off, .ask]),
    ]

    private static func all(_ level: Level) -> Rights { Rights(change: level, delete: level, send: level, heavy: level) }

    public static let presets: [RightsPreset] = [
        RightsPreset(id: "off", label: "Alleen lezen", description: "AI-clients kunnen in dit account niets wijzigen.", rights: all(.off)),
        RightsPreset(id: "ask", label: "Alles met akkoord",
                     description: "Elke wijziging komt eerst bij jou in EB MCP; pas na Goedkeuren gaat hij naar e-Boekhouden.", rights: all(.ask)),
        RightsPreset(id: "auto", label: "Vrij boeken",
                     description: "AI-clients boeken en wijzigen direct. Verwijderen, versturen en wat ingrijpend is vragen nog wel je akkoord, en ook een abonnement dat zichzelf mailt en de tekst van een mailsjabloon.",
                     rights: Rights(change: .auto, delete: .ask, send: .ask, heavy: .ask)),
    ]

    /// The preset these rights are, or nil when the user set the kinds by hand.
    public static func preset(of rights: Rights) -> RightsPreset? {
        presets.first { $0.rights == rights }
    }

    /// The rights in a few words for the chip on an account; nil for read-only. `warns` when something goes without approval.
    public static func chip(_ rights: Rights) -> (label: String, warns: Bool)? {
        let levels = kinds.map { rights[keyPath: $0.id] }
        if levels.allSatisfy({ $0 == .off }) { return nil }
        let free = kinds.filter { rights[keyPath: $0.id] == .auto }
        if free.contains(where: { $0.id == \Rights.delete }) { return (free.count > 1 ? "Boekt en verwijdert zelf" : "Verwijdert zelf", true) }
        if !free.isEmpty { return ("Boekt zelf", true) }
        if rights.change == .off { return ("Beperkt met akkoord", false) }
        return ("Boekt met akkoord", false)
    }

    /// Every kind with its level: "Boeken en wijzigen: met akkoord · Verwijderen: uit · ...".
    public static func summary(_ rights: Rights) -> String {
        kinds.map { "\($0.label): \(label(rights[keyPath: $0.id]).lowercased())" }.joined(separator: " · ")
    }

    /// How the list names a 1Password item: "Kluis · Titel" when it was picked, else the reference.
    public static func opLabel(_ account: Account) -> String {
        if let title = account.opTitle { return account.opVault.map { "\($0) · \(title)" } ?? title }
        return account.opRef ?? ""
    }

    /// Every word of the query must appear in the title, username or vault; e-Boekhouden items come first.
    public static func filter(_ items: [OpItem], query: String) -> (suggested: [OpItem], other: [OpItem]) {
        let words = query.lowercased().split(whereSeparator: \.isWhitespace)
        let hits = items.filter { item in
            let text = "\(item.title) \(item.username) \(item.vault)".lowercased()
            return words.allSatisfy { text.contains($0) }
        }
        return (hits.filter(\.suggested), hits.filter { !$0.suggested })
    }

    public static func isRunning(_ step: SigninStep?) -> Bool {
        guard let step else { return false }
        return ![.done, .failed, .unknown, .cancelled].contains(step)
    }

    /// What removing an account does, as its confirmation says it.
    public static func removeText(store: CredentialStore) -> String {
        var text = "EB MCP vergeet de sessie van dit account"
        text += store == .system ? " en haalt het wachtwoord uit je sleutelhanger." : "."
        if store == .onePassword { text += " Je 1Password-item blijft staan." }
        return text + " Je account bij e-Boekhouden zelf blijft bestaan."
    }

    /// Whether a sign-in ended in a state worth a diagnosis: done, failed or unknown, not cancelled.
    public static func hasEnded(_ step: SigninStep?) -> Bool {
        guard let step else { return false }
        return [.done, .failed, .unknown].contains(step)
    }

    /// The seconds since the start of a sign-in, as a trace line shows them: "1,3 s".
    public static func seconds(_ ms: UInt64) -> String {
        String(format: "%.1f s", Double(ms) / 1000).replacingOccurrences(of: ".", with: ",")
    }

    /// A sign-in's diagnosis as text to paste in a bug report (`traceText`): no password, code or cookie is in it.
    public static func traceText(_ trace: SigninTrace) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "nl_NL")
        formatter.dateFormat = "d-M-yyyy, HH:mm:ss"
        let started = formatter.string(from: Date(timeIntervalSince1970: TimeInterval(trace.startedAt) / 1000))
        let head = "\(trace.label), \(started): \(trace.outcome ?? "loopt nog")"
        let lines = trace.lines.map { line -> String in
            let time = seconds(line.ms)
            return String(repeating: " ", count: max(0, 8 - time.count)) + time + "  " + line.text
        }
        return ([head] + lines).joined(separator: "\n")
    }

    /// How a sign-in ended, from the trace's outcome: running, done, failed, cancelled or an unknown failure.
    public static func outcome(_ outcome: String?) -> (text: String, tone: StatusTone) {
        guard let outcome else { return ("Loopt", .running) }
        let kind = outcome.split(separator: ":", maxSplits: 1).first.map { $0.trimmingCharacters(in: .whitespaces) } ?? ""
        switch kind {
        case "Done": return ("Gelukt", .ok)
        case "Failed": return ("Mislukt", .bad)
        case "Cancelled": return ("Geannuleerd", .off)
        default: return ("Onbekende fout", .bad)
        }
    }

    /// "14:05", as the app writes a time of day.
    public static func clock(_ milliseconds: UInt64) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "nl_NL")
        formatter.dateFormat = "HH:mm"
        return formatter.string(from: Date(timeIntervalSince1970: TimeInterval(milliseconds) / 1000))
    }

    /// The text of a 1Password list error.
    public static func opError(_ error: OpListError) -> String {
        switch error {
        case .Missing: "De 1Password-CLI (op) is niet gevonden. Installeer hem en zet in 1Password bij Instellingen, Ontwikkelaar de koppeling met de CLI aan."
        case .Locked: "1Password is vergrendeld of gaf geen toestemming. Ontgrendel 1Password en probeer opnieuw."
        case let .Other(message): message
        }
    }
}

/// One row of a sign-in's steps.
public struct SigninRow: Equatable, Sendable {
    public enum State: Sendable { case done, running, waiting, failed }
    public let label: String
    public let state: State
}

/// Follows a sign-in's steps as the core reports them: the code row only appears
/// when e-Boekhouden asked for a code.
public struct SigninProgress: Sendable {
    private static let order: [SigninStep] = [.credentials, .submit, .code, .administration]
    public private(set) var codeSeen = false
    private var lastIndex = 0
    /// Whether it saw the sign-in run. If not, nobody knows which step a failure belongs to, and none gets the blame.
    private var seen = false
    public private(set) var step: SigninStep?

    public init() {}

    public mutating func update(_ step: SigninStep?) {
        self.step = step
        guard let step else { return }
        if step == .credentials || step == .queued { codeSeen = false }
        if step == .queued { lastIndex = 0 }
        if step == .code { codeSeen = true }
        if AccountTexts.isRunning(step) {
            lastIndex = index(step)
            seen = true
        }
    }

    private func index(_ step: SigninStep) -> Int {
        if step == .submit { return codeSeen ? 2 : 1 }
        return Self.order.firstIndex(of: step) ?? lastIndex
    }

    /// The same, moved on to `step` when that is where the sign-in stands by now.
    public func at(_ step: SigninStep?) -> SigninProgress {
        guard step != self.step else { return self }
        var next = self
        next.update(step)
        return next
    }

    public func rows(onePassword: Bool, unlockName: String = "Touch ID") -> [SigninRow] {
        var labels = [
            step == .queued ? "Wachten tot een andere aanmelding klaar is"
                : onePassword ? "Gegevens uit 1Password lezen" : "\(unlockName) voor het wachtwoord",
            "Inloggen bij e-Boekhouden",
        ]
        if codeSeen { labels.append("Tweestapsverificatie") }
        labels.append("Administratie ophalen")
        let at = codeSeen ? lastIndex : (lastIndex >= 3 ? 2 : lastIndex)
        return labels.enumerated().map { i, label in
            var state: SigninRow.State = step == nil ? .waiting : i < at ? .done : i == at ? .running : .waiting
            if step == .done { state = .done }
            if step == .failed || step == .unknown {
                if !seen { state = .waiting } else if i == at { state = .failed }
            }
            if step == .cancelled && i >= at { state = .waiting }
            return SigninRow(label: label, state: state)
        }
    }
}

/// The confirmation of removing an account: it stays open with the error when removing fails, and a new
/// confirmation starts without the error of an earlier one.
public struct RemoveConfirm: Equatable, Sendable {
    public private(set) var id: String?
    public private(set) var error: String?
    public private(set) var busy = false

    public init() {}

    public mutating func ask(_ id: String) {
        self.id = id
        error = nil
        busy = false
    }

    public mutating func start() -> String? {
        guard let id, !busy else { return nil }
        busy = true
        error = nil
        return id
    }

    public mutating func failed(_ message: String) {
        busy = false
        error = message
    }

    public mutating func close() {
        id = nil
        error = nil
        busy = false
    }
}
