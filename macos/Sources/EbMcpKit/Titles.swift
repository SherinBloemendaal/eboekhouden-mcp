/// The title of a change where there is no room for all of it. A name of somebody else stands between « and » and is what is
/// shortened, in its middle, so both signs stay and its words never pass for ours (docs/APPROVAL.md). Where even the shortest
/// name does not fit, the title stops before it, with "…". Our own words are only ever cut at the end of a title without room
/// for them, and then nothing of a name stands behind them.
public enum Titles {
    /// What to try, the whole title first and then ever shorter. `last` is for when none of these fit.
    public static func shorter(_ title: String) -> [String] {
        let parts = split(title)
        let longest = parts.filter(\.theirs).map(\.text.count).max() ?? 0
        let lengths = [96, 80, 66, 56, 48, 42, 36, 31, 27, 23, 20, 17, 14, 12, 10, 8, least].filter { $0 < longest }
        let names = lengths.map { length in
            parts.map { $0.theirs ? short($0.text, length) : $0.text }.joined()
        }
        return [title] + names + heads(parts)
    }

    /// Our own words up to the first name: cutting these at the end loses no sign. "…" where a name comes first.
    public static func last(_ title: String) -> String {
        let parts = split(title)
        guard parts.contains(where: \.theirs) else { return title }
        return heads(parts).last { !$0.unicodeScalars.contains("«") } ?? "…"
    }

    /// Of a name at least this much stays: "ad…nl".
    static let least = 5

    private struct Part {
        var text: String
        /// Between « and », without the signs: those are ours.
        let theirs: Bool
    }

    /// By code point, as `ApprovalTexts.split`: a mark or a letter beside a sign can make one letter with it, and a sign that is
    /// not seen would hide our own words behind a name.
    private static func split(_ title: String) -> [Part] {
        var parts: [Part] = []
        var rest = title.unicodeScalars[...]
        while let open = rest.firstIndex(of: "«"), let close = rest[open...].firstIndex(of: "»") {
            parts.append(Part(text: String(rest[...open]), theirs: false))
            parts.append(Part(text: String(rest[rest.index(after: open)..<close]), theirs: true))
            rest = rest[close...]
        }
        parts.append(Part(text: String(rest), theirs: false))
        return parts
    }

    private static func short(_ name: String, _ length: Int) -> String {
        guard name.count > length else { return name }
        return name.prefix(length / 2) + "…" + name.suffix(length - 1 - length / 2)
    }

    /// The title up to each name, the longest first: "Factuur «2026-0141» mailen naar …", "Factuur …".
    private static func heads(_ parts: [Part]) -> [String] {
        parts.indices.filter { parts[$0].theirs }.reversed().compactMap { index in
            // Without the « that belongs to the name, and the space before it.
            var head = parts[..<index].map(\.text).joined().unicodeScalars
            head.removeLast()
            while head.last == " " { head.removeLast() }
            return head.isEmpty ? nil : String(head) + " …"
        }
    }
}
