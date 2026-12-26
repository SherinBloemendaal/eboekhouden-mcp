import Testing

@testable import EbMcpKit

@Suite struct TitleTests {
    static let mail = "Factuur «2026-0141» mailen naar «penningmeester@een-lange-naam.example»"
    /// Letters that make one with the sign beside them: a Malayalam repha before », and a skin tone, a half-width mark and an
    /// accent after «.
    static let odd = [
        "Factuur «2026-0141\u{0D4E}» mailen naar «administratie@example.nl»",
        "Relatie verwijderen: «\u{1F3FD}Drukkerij Papierwerk uit Nergenshuizen»",
        "Relatie verwijderen: «\u{FF9E}Drukkerij Papierwerk uit Nergenshuizen»",
        "Relatie verwijderen: «\u{0301}Drukkerij Papierwerk uit Nergenshuizen» en meer",
    ]

    private func signs(_ text: String) -> String {
        String(String.UnicodeScalarView(text.unicodeScalars.filter { $0 == "«" || $0 == "»" }))
    }

    /// What of a title is ours: all of it without what stands between the signs.
    private func ours(_ text: String) -> String {
        var theirs = false
        return String(String.UnicodeScalarView(text.unicodeScalars.filter { letter in
            if letter == "»" { theirs = false }
            defer { if letter == "«" { theirs = true } }
            return !theirs
        }))
    }

    @Test(arguments: [mail] + odd) func aNameKeepsBothItsSignsAndOursStaysOurs(title: String) {
        for text in Titles.shorter(title) {
            if text.hasSuffix(" …") {
                // It stopped before a name: what is left is the beginning of our words.
                #expect(ours(title).hasPrefix(ours(String(text.dropLast(2)))), "\(text)")
                #expect(["", "«»"].contains(signs(text)), "\(text)")
            } else {
                #expect(ours(text) == ours(title) && signs(text) == signs(title), "\(text)")
            }
        }
        #expect(signs(Titles.last(title)).isEmpty)
    }

    @Test func eachIsShorterThanTheOneBefore() {
        let lengths = Titles.shorter(Self.mail).map(\.count)
        #expect(lengths == lengths.sorted(by: >) && Set(lengths).count == lengths.count)
        #expect(Titles.shorter(Self.mail).first == Self.mail)
        #expect(Titles.shorter(Self.mail).suffix(3) == ["Factuur «20…41» mailen naar «pe…le»", "Factuur «2026-0141» mailen naar …", "Factuur …"])
    }

    @Test func ourOwnWordsAreNotTouched() {
        #expect(Titles.shorter("Mutatie toevoegen: Factuur ontvangen") == ["Mutatie toevoegen: Factuur ontvangen"])
        #expect(Titles.last("Mutatie toevoegen: Factuur ontvangen") == "Mutatie toevoegen: Factuur ontvangen")
        // A sign that is never closed is no name.
        #expect(Titles.shorter("Een « zonder einde, heel erg lang") == ["Een « zonder einde, heel erg lang"])
        // A name that comes first leaves nothing of ours before it.
        #expect(Titles.last("«Café Het Stadsplein» verwijderen") == "…")
        #expect(Titles.last("«Café Het Stadsplein» voor «Bakkerij De Molen»") == "…")
    }

    @Test func eachActionOfKoppelenFailsByItsOwnName() {
        #expect(Set(ConnectTexts.Action.allCases.map { ConnectTexts.Failed($0, "fout").title }).count == ConnectTexts.Action.allCases.count)
        #expect(ConnectTexts.Failed(.token, "fout").message == "fout")
        #expect(ConnectTexts.Failed(.renew, "De schijf is vol.").message == "De schijf is vol.\n\nHet huidige token blijft werken.")
        #expect(ConnectTexts.Failed(.link, "fout").message.contains("zet de reservekopie terug"))
        // The core wrote the file and says so (connect.rs): then it is not true that nothing changed.
        #expect(!ConnectTexts.Failed(.link, "Het bestand is geschreven, maar EB MCP leest de koppeling niet terug").message.contains("niets veranderd"))
    }
}
