import Foundation

extension StatementRow: Identifiable {
    public var id: UInt64 { line }
}

extension Ledger: Identifiable {}

/// The words and the sums of the sheet "Afschrift controleren", as the Vue app has them (lib/approvals.ts).
public enum StatementTexts {
    /// Which lines the list shows.
    public enum Tab: Hashable, Sendable, CaseIterable {
        case all, included, skipped

        public var label: String {
            switch self {
            case .all: "Alle"
            case .included: "Gaat mee"
            case .skipped: "Overgeslagen"
            }
        }
    }

    /// What a new rule looks at, in the order the picker lists them.
    public enum RuleKind: String, Hashable, Sendable, CaseIterable {
        case contains, until, from, column, amount, incoming, outgoing, cancelling

        public var label: String {
            switch self {
            case .contains: "Omschrijving bevat"
            case .until: "Datum tot en met"
            case .from: "Datum vanaf"
            case .column: "Kolom is"
            case .amount: "Bedrag is"
            case .incoming: "Bedrag bij"
            case .outgoing: "Bedrag af"
            case .cancelling: "Valt weg tegen een regel van dezelfde dag"
            }
        }
    }

    /// What the user filled in for a new rule.
    public struct Draft: Equatable, Sendable {
        public var kind: RuleKind = .contains
        public var text = ""
        /// Typed as "31-10-2026" (or "2026-10-31"); empty at first, so a date rule is not complete until filled in.
        public var date = ""
        public var column: UInt64 = 0
        public var value = ""
        public var amount = ""

        public init() {}
    }

    /// Cents as "1.234,56" or "-24,00".
    public static func euro(_ cents: Int64) -> String {
        let magnitude = cents.magnitude
        var whole = String(magnitude / 100)
        var groups: [String] = []
        while whole.count > 3 {
            groups.insert(String(whole.suffix(3)), at: 0)
            whole.removeLast(3)
        }
        groups.insert(whole, at: 0)
        let rest = magnitude % 100
        return "\(cents < 0 ? "-" : "")\(groups.joined(separator: ".")),\(rest < 10 ? "0" : "")\(rest)"
    }

    /// "2026-11-06" as "06-11-2026".
    public static func date(_ iso: String?) -> String {
        guard let iso else { return "" }
        let parts = iso.split(separator: "-")
        guard parts.count == 3 else { return iso }
        return "\(parts[2])-\(parts[1])-\(parts[0])"
    }

    /// "1 regel" or "3 regels".
    public static func lines(_ count: UInt64) -> String {
        count == 1 ? "1 regel" : "\(count) regels"
    }

    /// Why a line does not go along, in a few words.
    public static func reason(_ out: LineOut?, rules: [StatementRule]) -> String {
        switch out {
        case .beforeStart: "Voor de startregel"
        case .unreadable(let what): "Niet te lezen: \(what)"
        case .rule(let index): rules.indices.contains(Int(index)) ? rules[Int(index)].label : "Regel"
        case .user: "Zelf uitgezet"
        case nil: ""
        }
    }

    public static func isUnreadable(_ row: StatementRow) -> Bool {
        if case .unreadable = row.out { return true }
        return false
    }

    private static func isBeforeStart(_ row: StatementRow) -> Bool {
        if case .beforeStart = row.out { return true }
        return false
    }

    /// The rows the sheet lists: by tab, and by the words typed in the search field. Lines before the start line
    /// are left out of every tab.
    public static func filter(_ rows: [StatementRow], tab: Tab, query: String) -> [StatementRow] {
        let words = query.lowercased().split(whereSeparator: \.isWhitespace)
        return rows.filter { row in
            if isBeforeStart(row) { return false }
            if tab == .included && !row.included { return false }
            if tab == .skipped && row.included { return false }
            let text = row.cells.joined(separator: " ").lowercased()
            return words.allSatisfy { text.contains($0) }
        }
    }

    /// How many lines each tab holds.
    public static func count(_ totals: StatementTotals, tab: Tab) -> UInt64 {
        switch tab {
        case .all: totals.lines + totals.unreadable
        case .included: totals.included
        case .skipped: totals.skipped + totals.unreadable
        }
    }

    /// "06-11-2026 t/m 13-11-2026", or nothing when the statement has no dated line.
    public static func period(_ totals: StatementTotals) -> String? {
        guard let first = totals.first, let last = totals.last else { return nil }
        return "\(date(first)) t/m \(date(last))"
    }

    /// "-24,00" or "1.234,56" as cents, or nil when it is not an amount.
    public static func cents(_ text: String) -> Int64? {
        let cleaned = text.trimmingCharacters(in: .whitespaces)
            .replacingOccurrences(of: ".", with: "")
            .replacingOccurrences(of: ",", with: ".")
        guard !cleaned.isEmpty, let value = Double(cleaned), value.isFinite else { return nil }
        return Int64((value * 100).rounded())
    }

    /// The rule being made, or nil while it is not complete yet.
    public static func test(_ draft: Draft, calendar: Calendar = .current) -> RuleTest? {
        switch draft.kind {
        case .contains:
            let text = draft.text.trimmingCharacters(in: .whitespaces)
            return text.isEmpty ? nil : .contains(text: text)
        case .until, .from:
            guard let date = day(draft.date, calendar: calendar) else { return nil }
            return draft.kind == .until ? .until(date: date) : .from(date: date)
        case .column:
            let value = draft.value.trimmingCharacters(in: .whitespaces)
            return value.isEmpty ? nil : .column(column: draft.column, value: value)
        case .amount:
            return cents(draft.amount).map { .amount(cents: $0) }
        case .incoming: return .incoming
        case .outgoing: return .outgoing
        case .cancelling: return .cancelling
        }
    }

    /// "31-10-2026", "31-10-26" or "2026-10-31" as a day, or nil when it is not a date that exists.
    public static func day(_ text: String, calendar: Calendar = .current) -> Day? {
        let parts = text.trimmingCharacters(in: .whitespaces).split(whereSeparator: { $0 == "-" || $0 == "/" || $0 == "." }).compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        var (year, month, dayOfMonth) = parts[0] > 31 ? (parts[0], parts[1], parts[2]) : (parts[2], parts[1], parts[0])
        if year < 100 { year += 2000 }
        let components = DateComponents(year: year, month: month, day: dayOfMonth)
        guard (1...9999).contains(year), let date = calendar.date(from: components),
              calendar.dateComponents([.year, .month, .day], from: date) == DateComponents(year: year, month: month, day: dayOfMonth)
        else { return nil }
        return Day(year: Int32(year), month: UInt32(month), day: UInt32(dayOfMonth))
    }

    /// How many lines the sheet draws at a time; a long statement grows by a click.
    public static let page = 300

    /// "Toon nog 300 van 1.204": the button under a list that is not drawn whole.
    public static func more(shown: Int, of total: Int) -> String? {
        guard total > shown else { return nil }
        return "Toon nog \(min(page, total - shown)) van \(total - shown)"
    }

    /// The select-all box over the tickable lines: on, off, or mixed.
    public enum AllState: Equatable, Sendable { case on, off, mixed }

    public static func allState(_ rows: [StatementRow]) -> AllState {
        let tickable = rows.filter { !isUnreadable($0) }
        let on = tickable.filter(\.included).count
        return on == 0 ? .off : on == tickable.count ? .on : .mixed
    }

    /// Whether a line would be left out by this test: what the sheet highlights while a rule is being made.
    public static func hits(_ test: RuleTest, _ row: StatementRow) -> Bool {
        if isBeforeStart(row) || isUnreadable(row) { return false }
        switch test {
        case .contains(let text):
            let needle = text.trimmingCharacters(in: .whitespaces).lowercased()
            return !needle.isEmpty && row.description.lowercased().contains(needle)
        case .column(let column, let value):
            let wanted = value.trimmingCharacters(in: .whitespaces).lowercased()
            let cell = row.cells.indices.contains(Int(column)) ? row.cells[Int(column)] : ""
            return !wanted.isEmpty && cell.trimmingCharacters(in: .whitespaces).lowercased() == wanted
        case .until(let day): return row.date.map { $0 <= iso(day) } ?? false
        case .from(let day): return row.date.map { $0 >= iso(day) } ?? false
        case .amount(let cents): return row.cents == cents
        case .incoming: return (row.cents ?? 0) > 0
        case .outgoing: return (row.cents ?? 0) < 0
        // Pairs are worked out by EB MCP itself; nothing to highlight before the rule is there.
        case .cancelling: return false
        }
    }

    private static func iso(_ day: Day) -> String {
        String(format: "%04d-%02d-%02d", day.year, day.month, day.day)
    }

    /// What the rule being made says under its fields.
    public static func draftNote(_ draft: Draft, test: RuleTest?, hits: [StatementRow]) -> String {
        if draft.kind == .cancelling {
            return "EB MCP zoekt de paren zelf: per dag een regel bij en een regel af met hetzelfde bedrag."
        }
        guard test != nil else { return "Vul in waar de regel op let." }
        guard !hits.isEmpty else { return "Raakt 0 regels." }
        let sum = hits.reduce(Int64(0)) { $0 + ($1.cents ?? 0) }
        return "Raakt \(lines(UInt64(hits.count))), samen \(euro(sum)). Ze lichten op in de lijst."
    }

    /// The footer's second line: the period, the sum, how many are skipped and how many could not be read.
    public static func summary(_ totals: StatementTotals) -> String {
        var parts: [String] = []
        if let period = period(totals) { parts.append(period) }
        parts.append("samen \(euro(totals.cents))")
        parts.append("\(totals.skipped) overgeslagen")
        if totals.unreadable > 0 { parts.append("\(totals.unreadable) niet te lezen") }
        return parts.joined(separator: " · ")
    }

    /// The note under the rules, with the empty lines of the file when there are any.
    public static func rulesNote(empty: UInt64) -> String {
        var text = "Een regel zet zijn regels uit; een vinkje in de lijst gaat daar altijd boven."
        if empty > 0 {
            text += empty == 1 ? " 1 lege regel in het bestand telt niet mee." : " \(empty) lege regels in het bestand tellen niet mee."
        }
        return text
    }
}
