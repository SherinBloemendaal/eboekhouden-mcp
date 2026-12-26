/// What Koppelen says when something did not work: each action by its own name, and advice about the file only where a file of
/// a client is what is wrong.
public enum ConnectTexts {
    public enum Action: CaseIterable, Sendable { case link, unlink, token, renew, copy }

    public struct Failed: Equatable, Sendable {
        public let title: String
        public let message: String

        public init(_ action: Action, _ error: String) {
            // The core can fail after it wrote ("Het bestand is geschreven, maar ..."): only else nothing changed.
            let unchanged = error.hasPrefix("Het bestand is geschreven") ? "" : "Er is niets veranderd. "
            let file = unchanged + "Herstel het bestand of zet de reservekopie terug, en probeer het opnieuw."
            let (title, advice): (String, String?) = switch action {
            case .link: ("Koppelen lukte niet", file)
            case .unlink: ("Ontkoppelen lukte niet", file)
            case .token: ("Het token lezen lukte niet", nil)
            case .renew: ("Een nieuw token maken lukte niet", "Het huidige token blijft werken.")
            case .copy: ("Kopiëren lukte niet", nil)
            }
            self.title = title
            message = [error, advice].compactMap(\.self).joined(separator: "\n\n")
        }
    }
}
