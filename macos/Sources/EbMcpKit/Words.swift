import Foundation

/// The app's short texts that depend on numbers or time, the same as the Vue app writes them (`src/lib`).
public enum Words {
    /// "net", "12 min", "2 u", "2 u 30 min" (`since` in accounts.ts).
    public static func since(_ milliseconds: UInt64, now: UInt64) -> String {
        let minutes = now > milliseconds ? (now - milliseconds) / 60_000 : 0
        if minutes < 1 { return "net" }
        let hours = minutes / 60
        let rest = minutes % 60
        if hours == 0 { return "\(rest) min" }
        return rest == 0 ? "\(hours) u" : "\(hours) u \(rest) min"
    }

    /// "Zojuist ingelogd", "12 min ingelogd" (`sessionAge` in accounts.ts).
    public static func sessionAge(startedAt: UInt64, now: UInt64) -> String {
        now < startedAt + 60_000 ? "Zojuist ingelogd" : "\(since(startedAt, now: now)) ingelogd"
    }

    /// A title in at most `most` signs, where that can be done: a name of somebody else, between « and », is shortened in its
    /// middle. Both its signs always stay, so its words never pass for ours (docs/APPROVAL.md). Our own words stay whole.
    public static func fit(_ title: String, _ most: Int) -> String {
        guard title.count > most else { return title }
        // Ours, theirs, ours, ...: what is odd stands between the signs.
        var parts: [Substring] = []
        var rest = title[...]
        while let open = rest.firstIndex(of: "«"), let close = rest[open...].firstIndex(of: "»") {
            parts += [rest[...open], rest[rest.index(after: open)..<close]]
            rest = rest[close...]
        }
        parts.append(rest)
        let names = parts.indices.filter { $0 % 2 == 1 }
        guard let longest = names.map({ parts[$0].count }).max(), longest > leastName else { return title }
        func short(_ name: Substring, _ length: Int) -> String {
            guard name.count > length else { return String(name) }
            return name.prefix(length / 2) + "…" + name.suffix(length - 1 - length / 2)
        }
        var fitted = title
        for length in stride(from: longest - 1, through: leastName, by: -1) {
            fitted = parts.indices.map { $0 % 2 == 1 ? short(parts[$0], length) : String(parts[$0]) }.joined()
            if fitted.count <= most { break }
        }
        return fitted
    }

    /// What is left where even the shortest names do not fit: the title up to a name, the longest first. It stops before the «,
    /// never inside a name: "Factuur «2026-0141» mailen naar …", "Factuur …".
    public static func heads(_ title: String) -> [String] {
        title.indices.filter { title[$0] == "«" }.reversed()
            .map { title[..<$0].trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
            .map { $0 + " …" }
    }

    /// Of a name at least this much stays: "admi…e.nl".
    static let leastName = 9

    /// A sentence that ends in a name: "B.V." brings its own full stop, so it never becomes "B.V..".
    public static func stop(_ sentence: String) -> String { sentence.hasSuffix(".") ? sentence : sentence + "." }

    /// "1.234.567", as Dutch writes it.
    public static func number(_ value: UInt32) -> String {
        value.formatted(.number.locale(Locale(identifier: "nl_NL")))
    }

    /// "1 wijziging wacht op je akkoord" (`waitingText` in approvals.ts).
    public static func waiting(_ count: Int) -> String {
        count == 1 ? "1 wijziging wacht op je akkoord" : "\(count) wijzigingen wachten op je akkoord"
    }

    /// What stopping EB MCP now costs: calls that still run fail, and changes that wait can only be approved when it runs again (`quitWarning`).
    public static func quitWarning(running: UInt64, waiting: Int) -> String {
        var parts: [String] = []
        if running > 0 {
            let one = running == 1
            parts.append("\(one ? "Er loopt nog 1 aanroep" : "Er lopen nog \(running) aanroepen") van een AI-client; die \(one ? "krijgt" : "krijgen") dan een fout.")
        }
        if waiting > 0 {
            let one = waiting == 1
            parts.append("\(Words.waiting(waiting)); die \(one ? "blijft" : "blijven") wachten tot EB MCP weer draait.")
        }
        parts.append("EB MCP vergeet alle sessies.")
        return parts.joined(separator: " ")
    }

    /// What restarting into an update costs, as the Vue app's update question says it.
    public static func restartWarning(signedIn labels: [String]) -> String {
        guard !labels.isEmpty else { return "EB MCP start daarna opnieuw. Lopende aanroepen maken eerst af." }
        let names = labels.count == 1 ? labels[0] : labels.dropLast().joined(separator: ", ") + " en " + labels[labels.count - 1]
        return "\(names) \(labels.count == 1 ? "wordt" : "worden") uitgelogd in EB MCP. Na de herstart log je opnieuw in; tot dan horen AI-clients dat ze even moeten wachten."
    }

    /// The line under EB MCP in the menu bar panel: "Niet ingelogd", "1 sessie · De Korenbloem", "3 sessies".
    public static func sessions(_ labels: [String]) -> String {
        switch labels.count {
        case 0: "Niet ingelogd"
        case 1: "1 sessie · \(labels[0])"
        default: "\(labels.count) sessies"
        }
    }

    /// The line under an account in the panel: its administration once signed in, else how it signs in.
    public static func accountLine(_ view: AccountView) -> String {
        let account = view.account
        if let session = view.session {
            if session.expired { return "Sessie verlopen" }
            return session.administration ?? account.administration ?? account.username
        }
        switch account.store {
        case .onePassword: return "\(account.username.isEmpty ? account.label : account.username) · 1Password"
        case .system: return "\(account.username) · Sleutelhanger"
        }
    }

    /// The letters in an account's avatar (`initials` in accounts.ts): the first letters of the first two words,
    /// or the first two letters of a single word. "De Korenbloem" gives "DK", "Groenrijk" gives "GR".
    public static func initials(_ label: String) -> String {
        let words = label.split(whereSeparator: \.isWhitespace)
        guard let first = words.first else { return "" }
        let second = words.count > 1 ? words[1].first : first.dropFirst().first
        return (String(first.prefix(1)) + (second.map { String($0) } ?? "")).uppercased()
    }
}

/// Milliseconds since 1970, as the core counts time.
public func nowMilliseconds() -> UInt64 {
    UInt64(Date().timeIntervalSince1970 * 1000)
}

/// The text to show for an error of the core: its own Dutch message, never the type's debug description.
public func message(of error: any Error) -> String {
    switch error {
    case let error as EbError:
        switch error {
        case let .Failed(message): message
        case .NotInDemo: "Dit werkt niet in de demo."
        }
    case let error as OpListError: AccountTexts.opError(error)
    default: error.localizedDescription
    }
}
