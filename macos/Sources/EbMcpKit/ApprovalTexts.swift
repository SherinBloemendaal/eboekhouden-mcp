import Foundation

/// How a status reads: running, done, wrong, unsure, set aside, or sent back.
public enum StatusTone: Sendable { case running, ok, bad, warn, off, back }

/// The texts of Akkoord.
public enum ApprovalTexts {
    public static let statuses: [(status: ApprovalStatus, label: String, tone: StatusTone)] = [
        (.waiting, "Wacht", .running),
        (.running, "Bezig", .running),
        (.done, "Uitgevoerd", .ok),
        (.failed, "Mislukt", .bad),
        (.unknown, "Onbekend", .warn),
        (.refused, "Geweigerd", .off),
        (.lapsed, "Vervallen", .off),
        (.withdrawn, "Ingetrokken", .off),
        (.returned, "Teruggestuurd", .back),
    ]

    /// The status of a record as its chip shows it: a change that is done but left a part undone says so.
    public static func status(_ record: ApprovalRecord) -> (label: String, tone: StatusTone) {
        if record.status == .done, record.note != nil { return ("Deels uitgevoerd", .warn) }
        let found = statuses.first { $0.status == record.status }
        return (found?.label ?? "", found?.tone ?? .off)
    }

    public static func decision(_ decision: Decision?, bulk: Bool) -> String {
        switch decision {
        case .approved: bulk ? "Goedgekeurd · Alles goedkeuren" : "Goedgekeurd"
        case .refused: bulk ? "Geweigerd · Alles weigeren" : "Geweigerd"
        case .auto: "Zonder akkoord: dit account boekt direct"
        case .lapsed: "Niet beantwoord"
        case .withdrawn: "Ingetrokken door de AI-client"
        case .returned: "Teruggestuurd naar de AI-client"
        case nil: "Nog niet beantwoord"
        }
    }

    /// A line that EB MCP itself puts above a proposal, since something is off: "Let op, veranderd".
    public static func isWarning(_ label: String) -> Bool { label.hasPrefix("Let op, ") || label == "Nog niet verstuurd" }

    public static func warnings(_ proposal: Proposal) -> [ProposalLine] { proposal.lines.filter { isWarning($0.label) } }

    /// The proposals Alles goedkeuren names: each one with a warning, first and however many there are, and then others up to
    /// `most`.
    public static func namedInAll(_ proposals: [Proposal], most: Int) -> [Proposal] {
        let warned = proposals.filter { !warnings($0).isEmpty }
        let others = proposals.filter { warnings($0).isEmpty }
        return warned + others.prefix(max(0, most - warned.count))
    }

    /// Whether Leegmaken takes it away: not what waits, runs, or has an unknown outcome.
    public static func isOver(_ status: ApprovalStatus) -> Bool {
        switch status {
        case .waiting, .running, .unknown: false
        default: true
        }
    }

    /// The outcome in words, for the detail of a record.
    public static func outcome(_ record: ApprovalRecord) -> (tone: StatusTone, text: String) {
        switch record.status {
        case .waiting: return (.running, "Wacht op je akkoord.")
        case .running: return (.running, "EB MCP voert deze wijziging nu uit in e-Boekhouden.")
        case .done: return record.note.map { (.warn, $0) } ?? (.ok, "Uitgevoerd in e-Boekhouden.")
        case .failed: return (.bad, record.forgotten ? "Mislukt." : "Mislukt: \(record.error ?? "e-Boekhouden gaf geen reden.")")
        case .unknown:
            return (.warn, record.note ?? "Of dit in e-Boekhouden is uitgevoerd, is niet zeker. Kijk daar eerst voordat je het opnieuw laat proberen.")
        case .refused: return (.off, record.error ?? "Geweigerd. Er is niets gewijzigd in e-Boekhouden.")
        case .withdrawn: return (.off, record.error ?? "Ingetrokken door de AI-client. Er is niets gewijzigd in e-Boekhouden.")
        case .returned: return (.back, "Teruggestuurd naar \(record.proposal.client.isEmpty ? "de AI-client" : record.proposal.client). Er is niets gewijzigd in e-Boekhouden.")
        case .lapsed:
            if record.decision == .lapsed || record.decision == nil {
                return (.off, record.error ?? "Vervallen zonder antwoord. Er is niets gewijzigd in e-Boekhouden.")
            }
            return (.bad, record.error ?? "EB MCP is gestopt terwijl deze wijziging liep. Kijk in e-Boekhouden wat er al is doorgevoerd.")
        }
    }

    /// Records with this status (all when nil) whose title, account or number holds every word of the query.
    public static func filter(_ records: [ApprovalRecord], status: ApprovalStatus?, query: String) -> [ApprovalRecord] {
        let words = query.lowercased().split(whereSeparator: \.isWhitespace)
        return records.filter { record in
            if let status, record.status != status { return false }
            let text = "\(record.proposal.title) \(record.proposal.account) \(record.proposal.id)".lowercased()
            return words.allSatisfy { text.contains($0) }
        }
    }

    /// Which proposal stays chosen when the queue changes: the same one while it waits, else the one that took its place.
    public static func follow(before: [UInt64], next: [UInt64], current: UInt64?) -> UInt64? {
        guard let first = next.first else { return nil }
        if let current, next.contains(current) { return current }
        guard let current, let at = before.firstIndex(of: current) else { return first }
        let still = Set(next)
        let above = before[..<at].filter { still.contains($0) }.count
        return next[min(above, next.count - 1)]
    }

    /// "De Korenbloem, Studio Noordlicht en Groenrijk".
    public static func names(_ names: [String]) -> String {
        var unique: [String] = []
        for name in names where !unique.contains(name) { unique.append(name) }
        guard unique.count > 1 else { return unique.first ?? "" }
        return "\(unique.dropLast().joined(separator: ", ")) en \(unique.last!)"
    }

    /// "Relatie verwijderen" and "«EB MCP proef wachtrij»" from "Relatie verwijderen: «EB MCP proef wachtrij»". Only at a ": " of our own:
    /// what stands between « and » is of somebody else (words.rs), who can write one too.
    public static func split(_ title: String) -> (what: String, subject: String?) {
        // By code point: a mark behind the sign, that belongs to the name, would make another letter of it.
        let letters = title.unicodeScalars
        var theirs = false
        let colon = letters.indices.first { at in
            if letters[at] == "«" { theirs = true } else if letters[at] == "»" { theirs = false }
            return !theirs && letters[at...].starts(with: ": ".unicodeScalars)
        }
        guard let colon else { return (title, nil) }
        let what = String(letters[..<colon]).trimmingCharacters(in: .whitespaces)
        let subject = String(letters[colon...].dropFirst(2)).trimmingCharacters(in: .whitespaces)
        return what.isEmpty || subject.isEmpty ? (title, nil) : (what, subject)
    }

    /// The SF Symbol of a proposal, from its tool name, and whether it is something new (on the accent colour).
    public static func symbol(tool: String) -> (name: String, adds: Bool) {
        if tool.hasSuffix("_inlezen") { return ("checklist", true) }
        if tool.hasSuffix("_mailen") || tool.hasSuffix("_versturen") { return ("envelope", false) }
        if tool.hasSuffix("_crediteren") || tool.hasSuffix("_factureren") { return ("doc.text", false) }
        if tool.hasSuffix("_toevoegen") || tool.hasSuffix("_uploaden") { return ("plus", true) }
        if tool.hasSuffix("_wijzigen") || tool.hasSuffix("_koppelen") || tool.hasSuffix("_ontkoppelen") { return ("pencil", false) }
        if tool.hasSuffix("_verwijderen") { return ("trash", false) }
        return ("square.dashed", false)
    }

    /// "zojuist", "12 min geleden".
    public static func ago(_ milliseconds: UInt64, now: UInt64) -> String {
        let text = Words.since(milliseconds, now: now)
        return text == "net" ? "zojuist" : "\(text) geleden"
    }

    /// "17 dec. 14:05", or in full "17 december 2026 om 14:05:09".
    public static func stamp(_ milliseconds: UInt64, full: Bool = false) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "nl_NL")
        if full {
            formatter.dateStyle = .long
            formatter.timeStyle = .medium
        } else {
            formatter.setLocalizedDateFormatFromTemplate("d MMM HH:mm")
        }
        return formatter.string(from: Date(timeIntervalSince1970: TimeInterval(milliseconds) / 1000))
    }

    public static func changes(_ count: Int) -> String {
        count == 1 ? "1 wijziging" : "\(count) wijzigingen"
    }

    /// What VoiceOver says when another proposal, or another version of it, comes to stand above the answers.
    public static func cameToStand(_ proposal: Proposal, before: AnswerGate.Shown?) -> String {
        before?.id == proposal.id
            ? "Voorstel \(proposal.id) is intussen veranderd. Lees het opnieuw."
            : "Nu staat hier voorstel \(proposal.id): \(proposal.title)"
    }

    /// Above a remark for the AI client that was begun at an earlier version of the proposal than the one that stands there now.
    public static let changedMeanwhile = "Dit voorstel is veranderd sinds je begon te schrijven. Klopt je opmerking nog?"

    /// `written`: the version the remark was begun at. Nothing as long as there is none.
    public static func isOld(written: UInt64?, now: UInt64) -> Bool { written.map { $0 != now } ?? false }

    /// What Alles goedkeuren or Alles weigeren did with `proposals`, and which of them were left. `arrived`: how many came in while the
    /// question stood open, and were not in it.
    public static func report(
        _ result: DecideAll, of proposals: [Proposal] = [], arrived: Int = 0, approve: Bool
    ) -> (warns: Bool, text: String) {
        var parts: [String] = []
        let done = result.decided.count
        let gone = result.gone.count
        if done > 0 {
            parts.append("\(changes(done)) \(approve ? "goedgekeurd: EB MCP voert ze nu uit, de uitkomst staat in Geschiedenis." : "geweigerd.")")
        }
        if gone > 0 {
            parts.append("\(gone == 1 ? "1 wijziging was" : "\(gone) wijzigingen waren") al beantwoord, vervallen of intussen veranderd en \(gone == 1 ? "is" : "zijn") overgeslagen.")
            let left = proposals.filter { result.gone.contains($0.id) }
            if !left.isEmpty {
                let named = left.prefix(5).map { "\($0.id) (\($0.title))" }.joined(separator: ", ")
                parts.append("Overgeslagen: \(named)\(left.count > 5 ? " en nog \(left.count - 5)" : "").")
            }
        }
        if arrived > 0 {
            parts.append("\(arrived == 1 ? "1 nieuwe wijziging zat" : "\(arrived) nieuwe wijzigingen zaten") er niet bij en \(arrived == 1 ? "wacht" : "wachten") nog.")
        }
        return (gone > 0, parts.joined(separator: " "))
    }

    /// "812 B", "3,4 kB", "1,2 MB".
    public static func size(_ bytes: UInt64) -> String {
        func one(_ value: Double) -> String { String(format: "%.1f", value).replacingOccurrences(of: ".", with: ",") }
        if bytes < 1024 { return "\(bytes) B" }
        if bytes < 1024 * 1024 { return "\(one(Double(bytes) / 1024)) kB" }
        if bytes < 1024 * 1024 * 1024 { return "\(one(Double(bytes) / 1024 / 1024)) MB" }
        return "\(one(Double(bytes) / 1024 / 1024 / 1024)) GB"
    }

    /// Where a proposal asked to be opened is shown: in the queue while it waits there, else in Geschiedenis.
    /// Nil when neither has it.
    public enum Place: Equatable, Sendable { case queue, history }

    public static func place(of id: UInt64, queue: [UInt64], history: [UInt64]) -> Place? {
        if queue.contains(id) { return .queue }
        return history.contains(id) ? .history : nil
    }

}
