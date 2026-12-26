import Foundation

/// JSON as the core gave it, laid out to read. The keys are sorted, and an amount reads as it was sent: JSONSerialization
/// writes 2.35 back as 2.3500000000000001. A number can take another form (100.00 is 100.0), and one of more than some 15
/// digits is rounded, as in every reader of JSON that counts in doubles.
public enum Json {
    public static func pretty(_ text: String, indent: Int = 0) -> String {
        guard let value = parse(text) else { return text }
        return write(value, line: "\n" + String(repeating: " ", count: indent))
    }

    /// The JSON on one line, for a table cell: `{"code":"STAD01","naam":"Café Het Stadsplein"}`.
    public static func line(_ text: String) -> String {
        guard let value = parse(text) else {
            return text.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.joined(separator: " ")
        }
        return write(value, line: nil)
    }

    public static func isEmpty(_ text: String) -> Bool {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        return trimmed.isEmpty || trimmed == "null"
    }

    private static func parse(_ text: String) -> Any? {
        text.data(using: .utf8).flatMap { try? JSONSerialization.jsonObject(with: $0, options: [.fragmentsAllowed]) }
    }

    /// `line` starts each line, with its indent; nil keeps everything on one.
    private static func write(_ value: Any, line: String?) -> String {
        let inner = line.map { $0 + "  " }
        func list(_ open: String, _ items: [String], _ close: String) -> String {
            items.isEmpty ? open + close : open + (inner ?? "") + items.joined(separator: "," + (inner ?? "")) + (line ?? "") + close
        }
        switch value {
        case let object as [String: Any]:
            let colon = line == nil ? ":" : ": "
            return list("{", object.sorted { $0.key < $1.key }.map { string($0.key) + colon + write($0.value, line: inner) }, "}")
        case let array as [Any]:
            return list("[", array.map { write($0, line: inner) }, "]")
        case let text as String:
            return string(text)
        case let number as NSNumber:
            return Self.number(number)
        default:
            return "null"
        }
    }

    private static func number(_ number: NSNumber) -> String {
        if CFGetTypeID(number) == CFBooleanGetTypeID() { return number.boolValue ? "true" : "false" }
        return CFNumberIsFloatType(number) ? "\(number.doubleValue)" : number.stringValue
    }

    private static func string(_ text: String) -> String {
        (try? JSONSerialization.data(withJSONObject: text, options: [.fragmentsAllowed, .withoutEscapingSlashes]))
            .flatMap { String(data: $0, encoding: .utf8) } ?? "\"\(text)\""
    }
}
